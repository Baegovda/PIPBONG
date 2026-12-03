//! Temporary pauses while one feature runs ahead of the others.
//! The host still owns the cursor and the session list. This does not move the
//! real pointer or call into a window.

use crate::context::RunContext;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

/// Cursor and UI callbacks. A callback may stop this controller before it returns.
pub struct PreemptPorts<'a> {
    pub cursor: Option<&'a dyn Fn() -> Option<(i32, i32)>>,
    pub move_cursor: Option<&'a dyn Fn((i32, i32))>,
    pub log: Option<&'a dyn Fn(&str, &str, bool)>,
    pub reconcile: Option<&'a dyn Fn()>,
    pub changed: Option<&'a dyn Fn()>,
}

#[allow(dead_code)]
struct Snapshot {
    feature_id: String,
    profile_id: String,
    context: Weak<RefCell<RunContext>>,
    paused_by_trigger: bool,
    released_mouse_lock: bool,
}

#[allow(dead_code)]
struct Session {
    feature_id: String,
    profile_id: String,
    context: Option<Rc<RefCell<RunContext>>>,
    user_stop_requested: bool,
    feature_lock: bool,
    preempt_token: u64,
    released_own_lock: bool,
    preempted: Vec<Snapshot>,
}

struct Claim {
    context: Weak<RefCell<RunContext>>,
    owners: usize,
    pause: u64,
    profile: String,
}

struct Frame {
    cursor: Option<(i32, i32)>,
    finished: bool,
}

struct Release {
    context: Rc<RefCell<RunContext>>,
    pause: u64,
    id: String,
    owner: String,
}

/// Remembers which runs this trigger paused, and which cursor to put back.
pub struct PreemptController {
    sessions: RefCell<BTreeMap<String, Session>>,
    claims: RefCell<Vec<Claim>>,
    frames: RefCell<BTreeMap<u64, Frame>>,
    next: Cell<u64>,
    stopped: Cell<bool>,
}

impl PreemptController {
    pub fn new() -> Self {
        Self {
            sessions: RefCell::new(BTreeMap::new()),
            claims: RefCell::new(Vec::new()),
            frames: RefCell::new(BTreeMap::new()),
            next: Cell::new(0),
            stopped: Cell::new(false),
        }
    }

    /// Add a run with no context yet. The id is also the feature id.
    pub fn add(&self, id: &str) {
        self.sessions.borrow_mut().insert(
            id.to_string(),
            Session {
                feature_id: id.to_string(),
                profile_id: "owner".to_string(),
                context: None,
                user_stop_requested: false,
                feature_lock: false,
                preempt_token: 0,
                released_own_lock: false,
                preempted: Vec::new(),
            },
        );
    }

    /// Attach a fresh context, or return the one already attached.
    pub fn ensure_context(&self, id: &str) -> Rc<RefCell<RunContext>> {
        let mut sessions = self.sessions.borrow_mut();
        let session = sessions.get_mut(id).expect("session");
        if let Some(context) = &session.context {
            return Rc::clone(context);
        }
        let context = Rc::new(RefCell::new(RunContext::default()));
        session.context = Some(Rc::clone(&context));
        context
    }

    pub fn context(&self, id: &str) -> Option<Rc<RefCell<RunContext>>> {
        self.sessions
            .borrow()
            .get(id)
            .and_then(|session| session.context.clone())
    }

    pub fn set_context(&self, id: &str, context: Option<Rc<RefCell<RunContext>>>) {
        if let Some(session) = self.sessions.borrow_mut().get_mut(id) {
            session.context = context;
        }
    }

    pub fn set_profile(&self, id: &str, profile: &str) {
        if let Some(session) = self.sessions.borrow_mut().get_mut(id) {
            session.profile_id = profile.to_string();
        }
    }

    pub fn paused(&self, id: &str) -> bool {
        self.context(id)
            .is_some_and(|context| context.borrow().paused)
    }

    pub fn preempt_token(&self, id: &str) -> u64 {
        self.sessions
            .borrow()
            .get(id)
            .map(|session| session.preempt_token)
            .unwrap_or(0)
    }

    /// Pause every other live run. A second call for the same trigger does nothing.
    pub fn pause(&self, trigger_id: &str, ports: &PreemptPorts<'_>) {
        if self.stopped.get() {
            return;
        }
        let already = self
            .sessions
            .borrow()
            .get(trigger_id)
            .is_some_and(|session| session.preempt_token != 0);
        if already {
            return;
        }
        self.detach_incoming(trigger_id);
        {
            let mut sessions = self.sessions.borrow_mut();
            if let Some(trigger) = sessions.get_mut(trigger_id) {
                trigger.preempted.clear();
                trigger.released_own_lock = false;
            } else {
                return;
            }
        }
        let ids: Vec<String> = self.sessions.borrow().keys().cloned().collect();
        let mut notices = Vec::new();
        for id in ids {
            if id == trigger_id {
                continue;
            }
            let (context, profile, locked) = {
                let sessions = self.sessions.borrow();
                let Some(session) = sessions.get(&id) else {
                    continue;
                };
                if session.user_stop_requested {
                    continue;
                }
                let Some(context) = session.context.clone() else {
                    continue;
                };
                (context, session.profile_id.clone(), session.feature_lock)
            };
            if context.borrow().stop {
                continue;
            }
            let mut owned = self.claim_index(&context).is_some();
            if let Some(token) = context.borrow_mut().pause_if_running() {
                let mut claims = self.claims.borrow_mut();
                if !owned {
                    claims.push(Claim {
                        context: Rc::downgrade(&context),
                        owners: 0,
                        pause: token,
                        profile: profile.clone(),
                    });
                }
                if let Some(index) = claims
                    .iter()
                    .position(|claim| weak_is(&claim.context, &context))
                {
                    claims[index].pause = token;
                }
                owned = true;
            }
            if owned {
                let mut claims = self.claims.borrow_mut();
                if let Some(index) = claims
                    .iter()
                    .position(|claim| weak_is(&claim.context, &context))
                {
                    claims[index].owners += 1;
                }
            }
            if !owned && !locked {
                continue;
            }
            {
                let mut sessions = self.sessions.borrow_mut();
                if let Some(trigger) = sessions.get_mut(trigger_id) {
                    trigger.preempted.push(Snapshot {
                        feature_id: id.clone(),
                        profile_id: profile,
                        context: Rc::downgrade(&context),
                        paused_by_trigger: owned,
                        released_mouse_lock: locked,
                    });
                }
            }
            notices.push(id);
        }
        let count = self
            .sessions
            .borrow()
            .get(trigger_id)
            .map(|session| session.preempted.len())
            .unwrap_or(0);
        if count == 0 {
            return;
        }
        let mut token = self.next.get().wrapping_add(1);
        if token == 0 {
            token = token.wrapping_add(1);
        }
        self.next.set(token);
        {
            let mut sessions = self.sessions.borrow_mut();
            let trigger = sessions.get_mut(trigger_id).expect("trigger");
            trigger.preempt_token = token;
            trigger.released_own_lock = trigger.feature_lock;
        }
        self.frames.borrow_mut().insert(
            token,
            Frame {
                cursor: None,
                finished: false,
            },
        );
        let point = ports.cursor.and_then(|read| read());
        if self.stopped.get() || !self.active(token) {
            return;
        }
        if let Some(frame) = self.frames.borrow_mut().get_mut(&token) {
            frame.cursor = point;
        }
        for peer in &notices {
            if let Some(log) = ports.log {
                log(peer, "다른 기능 실행을 잠시 멈춤", false);
            }
            if self.stopped.get() || !self.active(token) {
                return;
            }
        }
        if let Some(reconcile) = ports.reconcile {
            reconcile();
        }
        if self.stopped.get() || !self.active(token) {
            return;
        }
        if let Some(log) = ports.log {
            log(
                trigger_id,
                &format!("다른 기능 {count}개를 잠시 멈춤"),
                false,
            );
        }
        if !self.stopped.get() {
            if let Some(changed) = ports.changed {
                changed();
            }
        }
    }

    /// Release this trigger's pauses. The cursor unwinds only through finished frames.
    pub fn resume(&self, trigger_id: &str, ports: &PreemptPorts<'_>) {
        let (token, snapshots) = {
            let mut sessions = self.sessions.borrow_mut();
            let Some(trigger) = sessions.get_mut(trigger_id) else {
                return;
            };
            let token = trigger.preempt_token;
            if token == 0 {
                return;
            }
            let snapshots = std::mem::take(&mut trigger.preempted);
            trigger.preempt_token = 0;
            trigger.released_own_lock = false;
            (token, snapshots)
        };
        if self.stopped.get() {
            return;
        }
        let mut releases = Vec::new();
        for snapshot in snapshots {
            if !snapshot.paused_by_trigger {
                continue;
            }
            let mut claims = self.claims.borrow_mut();
            let Some(index) = claims
                .iter()
                .position(|claim| Weak::ptr_eq(&claim.context, &snapshot.context))
            else {
                continue;
            };
            if claims[index].owners == 0 {
                claims[index].owners = usize::MAX;
            } else {
                claims[index].owners -= 1;
            }
            if claims[index].owners != 0 {
                continue;
            }
            let pause = claims[index].pause;
            let Some(context) = snapshot.context.upgrade() else {
                claims.remove(index);
                continue;
            };
            releases.push(Release {
                context,
                pause,
                id: snapshot.feature_id,
                owner: snapshot.profile_id,
            });
        }
        let restore = {
            let mut frames = self.frames.borrow_mut();
            if let Some(frame) = frames.get_mut(&token) {
                frame.finished = true;
            }
            let mut restore = None;
            while frames
                .values()
                .next_back()
                .is_some_and(|frame| frame.finished)
            {
                if let Some((_, frame)) = frames.pop_last() {
                    if frame.cursor.is_some() {
                        restore = frame.cursor;
                    }
                }
            }
            restore
        };
        if let (Some(point), Some(move_cursor)) = (restore, ports.move_cursor) {
            move_cursor(point);
        }
        if self.stopped.get() {
            return;
        }
        for release in releases {
            {
                let mut claims = self.claims.borrow_mut();
                let Some(index) = claims
                    .iter()
                    .position(|claim| weak_is(&claim.context, &release.context))
                else {
                    continue;
                };
                if claims[index].owners != 0 || claims[index].pause != release.pause {
                    continue;
                }
                claims.remove(index);
            }
            let (same_owner, user_stop) = {
                let sessions = self.sessions.borrow();
                let Some(peer) = sessions.get(&release.id) else {
                    continue;
                };
                let same = peer
                    .context
                    .as_ref()
                    .is_some_and(|context| Rc::ptr_eq(context, &release.context));
                (
                    same && peer.profile_id == release.owner,
                    peer.user_stop_requested,
                )
            };
            if !same_owner || user_stop || release.context.borrow().stop {
                continue;
            }
            if release
                .context
                .borrow_mut()
                .resume_if_pause_unchanged(release.pause)
            {
                if let Some(log) = ports.log {
                    log(&release.id, "일시정지했던 기능을 다시 실행합니다", true);
                }
            }
            if self.stopped.get() {
                return;
            }
        }
        if let Some(reconcile) = ports.reconcile {
            reconcile();
        }
        if self.stopped.get() {
            return;
        }
        if let Some(changed) = ports.changed {
            changed();
        }
    }

    /// Release every pause this controller still owns. The cursor stays where it is.
    pub fn shutdown(&self) {
        if self.stopped.get() {
            return;
        }
        self.stopped.set(true);
        let claims = std::mem::take(&mut *self.claims.borrow_mut());
        for claim in claims {
            let Some(context) = claim.context.upgrade() else {
                continue;
            };
            if context.borrow().stop {
                continue;
            }
            let matches = {
                let sessions = self.sessions.borrow();
                sessions.values().any(|session| {
                    session
                        .context
                        .as_ref()
                        .is_some_and(|current| Rc::ptr_eq(current, &context))
                        && session.profile_id == claim.profile
                        && !session.user_stop_requested
                })
            };
            if matches {
                context.borrow_mut().resume_if_pause_unchanged(claim.pause);
            }
        }
        self.frames.borrow_mut().clear();
        for session in self.sessions.borrow_mut().values_mut() {
            session.preempted.clear();
            session.preempt_token = 0;
            session.released_own_lock = false;
        }
    }

    fn active(&self, token: u64) -> bool {
        self.frames
            .borrow()
            .get(&token)
            .is_some_and(|frame| !frame.finished)
    }

    fn claim_index(&self, context: &Rc<RefCell<RunContext>>) -> Option<usize> {
        self.claims
            .borrow()
            .iter()
            .position(|claim| weak_is(&claim.context, context))
    }

    fn detach_incoming(&self, trigger_id: &str) {
        let (context, profile) = {
            let sessions = self.sessions.borrow();
            let Some(trigger) = sessions.get(trigger_id) else {
                return;
            };
            let Some(context) = trigger.context.clone() else {
                return;
            };
            (context, trigger.profile_id.clone())
        };
        let claim = {
            let mut claims = self.claims.borrow_mut();
            let Some(index) = claims
                .iter()
                .position(|claim| weak_is(&claim.context, &context))
            else {
                return;
            };
            claims.remove(index)
        };
        {
            let mut sessions = self.sessions.borrow_mut();
            for session in sessions.values_mut() {
                for snapshot in &mut session.preempted {
                    if weak_is(&snapshot.context, &context) {
                        snapshot.paused_by_trigger = false;
                    }
                }
            }
        }
        if claim.profile == profile {
            context.borrow_mut().resume_if_pause_unchanged(claim.pause);
        }
    }
}

fn weak_is(weak: &Weak<RefCell<RunContext>>, strong: &Rc<RefCell<RunContext>>) -> bool {
    weak.upgrade()
        .is_some_and(|context| Rc::ptr_eq(&context, strong))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell as StdRefCell;

    struct Recorder {
        reads: Cell<i32>,
        moves: StdRefCell<Vec<(i32, i32)>>,
        moved_while_paused: Cell<bool>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                reads: Cell::new(0),
                moves: StdRefCell::new(Vec::new()),
                moved_while_paused: Cell::new(true),
            }
        }
    }

    fn with_ports(
        controller: &PreemptController,
        recorder: &Recorder,
        body: impl Fn(&PreemptPorts<'_>),
    ) {
        let cursor = || -> Option<(i32, i32)> {
            let read = recorder.reads.get() + 1;
            recorder.reads.set(read);
            Some((read * 10, read * 20))
        };
        let move_cursor = |point: (i32, i32)| {
            recorder.moves.borrow_mut().push(point);
            recorder
                .moved_while_paused
                .set(recorder.moved_while_paused.get() && controller.paused("peer"));
        };
        let ports = PreemptPorts {
            cursor: Some(&cursor),
            move_cursor: Some(&move_cursor),
            log: None,
            reconcile: None,
            changed: None,
        };
        body(&ports);
    }

    #[test]
    fn a_second_pause_does_not_read_the_cursor_again() {
        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("manual");
        controller
            .ensure_context("manual")
            .borrow_mut()
            .set_paused(true);
        controller.add("one");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            controller.pause("one", ports);
            assert!(peer.borrow().paused);
            assert_eq!(recorder.reads.get(), 1);
            controller.resume("one", ports);
            controller.resume("one", ports);
        });
        assert!(!peer.borrow().paused);
        assert!(controller.paused("manual"));
        assert_eq!(recorder.moves.borrow().as_slice(), &[(10, 20)]);
        assert!(recorder.moved_while_paused.get());
    }

    #[test]
    fn a_replaced_context_or_a_later_pause_stays_paused() {
        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            let replacement = Rc::new(RefCell::new(RunContext::default()));
            replacement.borrow_mut().set_paused(true);
            controller.set_context("peer", Some(Rc::clone(&replacement)));
            controller.resume("one", ports);
            assert!(replacement.borrow().paused);

            controller.set_context("peer", Some(Rc::clone(&peer)));
            peer.borrow_mut().set_paused(false);
            controller.pause("one", ports);
            peer.borrow_mut().set_paused(true);
            controller.resume("one", ports);
            assert!(peer.borrow().paused);

            peer.borrow_mut().set_paused(false);
            controller.pause("one", ports);
            controller.set_profile("peer", "new owner");
            controller.resume("one", ports);
            assert!(peer.borrow().paused);
        });
    }

    #[test]
    fn overlapping_pauses_unwind_the_cursor_in_frame_order() {
        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        controller.add("two");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            controller.pause("two", ports);
            controller.resume("one", ports);
            assert!(peer.borrow().paused);
            assert!(recorder.moves.borrow().is_empty());
            controller.resume("two", ports);
            assert!(!peer.borrow().paused);
            assert_eq!(recorder.moves.borrow().as_slice(), &[(10, 20)]);
        });

        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        controller.add("two");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            controller.pause("two", ports);
            controller.resume("two", ports);
            assert!(peer.borrow().paused);
            assert_eq!(recorder.moves.borrow().as_slice(), &[(20, 40)]);
            controller.resume("one", ports);
            assert!(!peer.borrow().paused);
            assert_eq!(recorder.moves.borrow().as_slice(), &[(20, 40), (10, 20)]);
        });
    }

    #[test]
    fn a_newer_trigger_does_not_stay_paused_by_the_older_one() {
        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        let one = controller.ensure_context("one");
        controller.add("two");
        let two = controller.ensure_context("two");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            assert!(two.borrow().paused);
            controller.pause("two", ports);
            assert!(!two.borrow().paused);
            assert!(one.borrow().paused);
            controller.resume("two", ports);
            assert!(!one.borrow().paused);
            assert!(peer.borrow().paused);
            two.borrow_mut().set_paused(true);
            controller.resume("one", ports);
            assert!(!peer.borrow().paused);
            assert!(two.borrow().paused);
        });
    }

    #[test]
    fn shutdown_releases_the_pause_without_moving_the_cursor() {
        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        let recorder = Recorder::new();
        with_ports(&controller, &recorder, |ports| {
            controller.pause("one", ports);
            controller.shutdown();
            controller.pause("one", ports);
        });
        assert!(!peer.borrow().paused);
        assert_eq!(controller.preempt_token("one"), 0);
        assert!(recorder.moves.borrow().is_empty());

        let controller = PreemptController::new();
        controller.add("peer");
        let peer = controller.ensure_context("peer");
        controller.add("one");
        let recorder = Recorder::new();
        let cursor = || -> Option<(i32, i32)> {
            controller.shutdown();
            Some((1, 2))
        };
        let ignore_move = |_: (i32, i32)| {
            recorder.moves.borrow_mut().push((9, 9));
        };
        let ports = PreemptPorts {
            cursor: Some(&cursor),
            move_cursor: Some(&ignore_move),
            log: None,
            reconcile: None,
            changed: None,
        };
        controller.pause("one", &ports);
        assert!(!peer.borrow().paused);
        assert_eq!(controller.preempt_token("one"), 0);
        assert!(recorder.moves.borrow().is_empty());
    }
}
