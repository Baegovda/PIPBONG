//! One recorded worker for every hold-tap lane.
//!
//! The host advances the clock and calls [`TapMux::pump`]. There is no thread,
//! sleep, or key injection. A tap is a virtual key and the lane token that was
//! current when that pump decided to fire it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::context::RunContext;
use crate::platform::ModifierDown;

pub const STOPPED: &str = "중지됨";
pub const DONE: &str = "완료";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapFinish {
    pub feature_id: String,
    pub token: u64,
    pub success: bool,
    pub message: String,
}

struct Lane {
    token: u64,
    virtual_key: i32,
    interval_ms: i64,
    should_continue: Rc<dyn Fn() -> bool>,
    context: Rc<RefCell<RunContext>>,
    next_fire: Option<i64>,
}

struct Ready {
    feature_id: String,
    token: u64,
    virtual_key: i32,
    context: Rc<RefCell<RunContext>>,
}

struct State {
    lanes: BTreeMap<String, Lane>,
    retired: Vec<Rc<RefCell<RunContext>>>,
    next_token: u64,
    taps: Vec<(i32, u64)>,
    finishes: Vec<TapFinish>,
}

pub struct TapMux {
    state: RefCell<State>,
    on_tap: RefCell<Option<Rc<dyn Fn(&TapMux, i32)>>>,
}

impl TapMux {
    pub fn new() -> Self {
        Self {
            state: RefCell::new(State {
                lanes: BTreeMap::new(),
                retired: Vec::new(),
                next_token: 0,
                taps: Vec::new(),
                finishes: Vec::new(),
            }),
            on_tap: RefCell::new(None),
        }
    }

    pub fn set_on_tap(&self, hook: Rc<dyn Fn(&TapMux, i32)>) {
        *self.on_tap.borrow_mut() = Some(hook);
    }

    pub fn is_lane_active(&self, feature_id: &str) -> bool {
        self.state.borrow().lanes.contains_key(feature_id)
    }

    pub fn taps(&self) -> Vec<(i32, u64)> {
        self.state.borrow().taps.clone()
    }

    pub fn finishes(&self) -> Vec<TapFinish> {
        self.state.borrow().finishes.clone()
    }

    /// Start or replace the lane for `feature_id`. Returns 0 when the id or key is empty.
    /// A different context already on that id is stopped and cleaned on a later pump.
    pub fn start_lane(
        &self,
        feature_id: &str,
        virtual_key: i32,
        interval_ms: i64,
        should_continue: Rc<dyn Fn() -> bool>,
        context: Rc<RefCell<RunContext>>,
    ) -> u64 {
        if feature_id.is_empty() || virtual_key == 0 {
            return 0;
        }
        let previous = {
            let mut state = self.state.borrow_mut();
            state.lanes.remove(feature_id)
        };
        if let Some(previous) = previous {
            if !Rc::ptr_eq(&previous.context, &context) {
                previous.context.borrow_mut().request_stop();
                self.state.borrow_mut().retired.push(previous.context);
            }
        }
        {
            let mut run = context.borrow_mut();
            run.reset_stop(false);
            run.begin_input_session(ModifierDown::default());
        }
        let mut state = self.state.borrow_mut();
        state.next_token = state.next_token.wrapping_add(1);
        if state.next_token == 0 {
            state.next_token = state.next_token.wrapping_add(1);
        }
        let token = state.next_token;
        state.lanes.insert(
            feature_id.to_string(),
            Lane {
                token,
                virtual_key,
                interval_ms,
                should_continue,
                context,
                next_fire: None,
            },
        );
        token
    }

    pub fn stop_lane(&self, feature_id: &str) {
        self.request_stop(feature_id, None);
    }

    pub fn stop_lane_if_token(&self, feature_id: &str, token: u64) {
        self.request_stop(feature_id, Some(token));
    }

    pub fn stop_all(&self) {
        let contexts: Vec<_> = self
            .state
            .borrow()
            .lanes
            .values()
            .map(|lane| Rc::clone(&lane.context))
            .collect();
        for context in contexts {
            context.borrow_mut().request_stop();
        }
    }

    fn request_stop(&self, feature_id: &str, token: Option<u64>) {
        let context = {
            let state = self.state.borrow();
            let lane = match state.lanes.get(feature_id) {
                Some(lane) => lane,
                None => return,
            };
            if token.is_some() && token != Some(lane.token) {
                return;
            }
            Rc::clone(&lane.context)
        };
        context.borrow_mut().request_stop();
    }

    /// One worker pass at `now_ms`. Due taps are recorded, then the hook runs.
    /// A hook that replaces the lane cannot tap the successor until the next pass.
    pub fn pump(&self, now_ms: i64) {
        let mut ready = Vec::new();
        let mut finishing = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            let current: Vec<_> = state
                .lanes
                .iter()
                .map(|(id, lane)| (id.clone(), Rc::clone(&lane.context)))
                .collect();
            let retired = std::mem::take(&mut state.retired);
            for context in retired {
                let reused = current.iter().any(|(_, live)| Rc::ptr_eq(live, &context));
                if !reused {
                    let mut run = context.borrow_mut();
                    run.release_tracked_input();
                    run.end_input_session();
                }
            }
            let ids: Vec<String> = state.lanes.keys().cloned().collect();
            for id in ids {
                let decision = {
                    let lane = state.lanes.get(&id).expect("lane");
                    if lane.context.borrow().should_stop() {
                        Some((false, STOPPED.to_string()))
                    } else if !(lane.should_continue)() {
                        Some((true, DONE.to_string()))
                    } else {
                        None
                    }
                };
                if let Some((success, message)) = decision {
                    if let Some(lane) = state.lanes.get(&id) {
                        finishing.push((
                            id,
                            lane.token,
                            Rc::clone(&lane.context),
                            success,
                            message,
                        ));
                    }
                    continue;
                }
                let paused = state
                    .lanes
                    .get(&id)
                    .map(|lane| lane.context.borrow().paused)
                    .unwrap_or(true);
                if paused {
                    continue;
                }
                let due = state
                    .lanes
                    .get(&id)
                    .map(|lane| lane.next_fire.map(|at| now_ms >= at).unwrap_or(true))
                    .unwrap_or(false);
                if !due {
                    continue;
                }
                if let Some(lane) = state.lanes.get_mut(&id) {
                    lane.next_fire = if lane.interval_ms > 0 {
                        Some(now_ms.saturating_add(lane.interval_ms))
                    } else {
                        None
                    };
                    ready.push(Ready {
                        feature_id: id,
                        token: lane.token,
                        virtual_key: lane.virtual_key,
                        context: Rc::clone(&lane.context),
                    });
                }
            }
        }
        for (id, token, context, success, message) in finishing {
            self.finish_lane(&id, token, &context, success, message);
        }
        let hook = self.on_tap.borrow().clone();
        for job in ready {
            if !self.token_matches(&job.feature_id, job.token) {
                continue;
            }
            if job.context.borrow().should_stop() {
                self.finish_lane(
                    &job.feature_id,
                    job.token,
                    &job.context,
                    false,
                    STOPPED.into(),
                );
                continue;
            }
            if job.context.borrow().paused {
                continue;
            }
            self.state
                .borrow_mut()
                .taps
                .push((job.virtual_key, job.token));
            if let Some(hook) = hook.as_ref() {
                hook(self, job.virtual_key);
            }
            if self.token_matches(&job.feature_id, job.token) {
                job.context.borrow_mut().release_tracked_input();
            }
            if self.token_matches(&job.feature_id, job.token) && job.context.borrow().should_stop()
            {
                self.finish_lane(
                    &job.feature_id,
                    job.token,
                    &job.context,
                    false,
                    STOPPED.into(),
                );
            }
        }
    }

    fn token_matches(&self, feature_id: &str, token: u64) -> bool {
        self.state
            .borrow()
            .lanes
            .get(feature_id)
            .map(|lane| lane.token == token)
            .unwrap_or(false)
    }

    fn finish_lane(
        &self,
        feature_id: &str,
        token: u64,
        context: &Rc<RefCell<RunContext>>,
        success: bool,
        message: String,
    ) {
        let current = self
            .state
            .borrow()
            .lanes
            .get(feature_id)
            .map(|lane| lane.token);
        if current != Some(token) {
            return;
        }
        self.state.borrow_mut().lanes.remove(feature_id);
        {
            let mut run = context.borrow_mut();
            run.release_tracked_input();
            run.end_input_session();
        }
        self.state.borrow_mut().finishes.push(TapFinish {
            feature_id: feature_id.to_string(),
            token,
            success,
            message,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_replaced_lane_keeps_the_new_token_and_a_pause_does_not_stall_its_peer() {
        let mux = TapMux::new();
        let old = Rc::new(RefCell::new(RunContext::default()));
        let next = Rc::new(RefCell::new(RunContext::default()));
        let first = Rc::new(Cell::new(0u64));
        let second = Rc::new(Cell::new(0u64));
        let replaced = Rc::new(Cell::new(false));
        let held = Rc::new(Cell::new(true));
        let b_taps = Rc::new(Cell::new(0));
        let next_for_start = Rc::clone(&next);
        let held_for_start = Rc::clone(&held);
        let first_for_hook = Rc::clone(&first);
        let second_for_hook = Rc::clone(&second);
        let replaced_for_hook = Rc::clone(&replaced);
        let b_for_hook = Rc::clone(&b_taps);
        mux.set_on_tap(Rc::new(move |mux, key| {
            if key == b'A' as i32 && !replaced_for_hook.get() {
                replaced_for_hook.set(true);
                let held = Rc::clone(&held_for_start);
                let token = mux.start_lane(
                    "same",
                    b'B' as i32,
                    1,
                    Rc::new(move || held.get()),
                    Rc::clone(&next_for_start),
                );
                second_for_hook.set(token);
                mux.stop_lane_if_token("same", first_for_hook.get());
            } else if key == b'B' as i32 {
                b_for_hook.set(b_for_hook.get() + 1);
            }
        }));
        let first_token = mux.start_lane("same", b'A' as i32, 1, Rc::new(|| true), Rc::clone(&old));
        first.set(first_token);
        assert_ne!(first_token, 0);
        assert_eq!(
            mux.start_lane("", 1, 1, Rc::new(|| true), Rc::clone(&old)),
            0
        );

        mux.pump(0);
        assert!(replaced.get());
        assert!(old.borrow().should_stop());
        assert!(!next.borrow().should_stop());
        assert!(!next.borrow().paused);
        assert!(mux.is_lane_active("same"));
        assert_eq!(mux.taps(), vec![(b'A' as i32, first_token)]);
        assert!(mux.finishes().is_empty());

        let mut now = 1;
        while b_taps.get() < 4 && now < 20 {
            mux.pump(now);
            now += 1;
        }
        assert!(b_taps.get() >= 4);
        assert!(mux.is_lane_active("same"));
        held.set(false);
        mux.pump(now);
        assert!(!mux.is_lane_active("same"));
        let done = mux.finishes();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].token, second.get());
        assert!(done[0].success);
        assert_eq!(done[0].message, DONE);

        let paused_ctx = Rc::new(RefCell::new(RunContext::default()));
        let peer = Rc::new(RefCell::new(RunContext::default()));
        let lease = paused_ctx.borrow_mut().pause_if_running().expect("lease");
        let hold_taps = Rc::new(Cell::new(0));
        let peer_taps = Rc::new(Cell::new(0));
        let hold_down = Rc::new(Cell::new(true));
        let peer_down = Rc::new(Cell::new(true));
        let hold_count = Rc::clone(&hold_taps);
        let peer_count = Rc::clone(&peer_taps);
        let later = TapMux::new();
        later.set_on_tap(Rc::new(move |_mux, key| {
            if key == b'A' as i32 {
                hold_count.set(hold_count.get() + 1);
            } else if key == b'B' as i32 {
                peer_count.set(peer_count.get() + 1);
            }
        }));
        let hold_reader = Rc::clone(&hold_down);
        let peer_reader = Rc::clone(&peer_down);
        later.start_lane(
            "paused",
            b'A' as i32,
            3,
            Rc::new(move || hold_reader.get()),
            Rc::clone(&paused_ctx),
        );
        later.start_lane(
            "other",
            b'B' as i32,
            2,
            Rc::new(move || peer_reader.get()),
            Rc::clone(&peer),
        );
        for tick in 0..12 {
            later.pump(tick);
        }
        assert_eq!(hold_taps.get(), 0);
        assert!(peer_taps.get() >= 5);
        assert!(paused_ctx.borrow().paused);

        assert!(paused_ctx.borrow_mut().resume_if_pause_unchanged(lease));
        for tick in 12..30 {
            later.pump(tick);
        }
        assert!(hold_taps.get() >= 4);
        let frozen = hold_taps.get();
        let before_peer = peer_taps.get();
        let again = paused_ctx.borrow_mut().pause_if_running().expect("again");
        for tick in 30..48 {
            later.pump(tick);
        }
        assert_eq!(hold_taps.get(), frozen);
        assert!(peer_taps.get() >= before_peer + 5);
        peer_down.set(false);
        later.pump(48);
        assert!(!later.is_lane_active("other"));
        hold_down.set(false);
        later.pump(49);
        assert!(!later.is_lane_active("paused"));
        assert_eq!(hold_taps.get(), frozen);
        assert!(paused_ctx.borrow_mut().resume_if_pause_unchanged(again));
        assert!(!paused_ctx.borrow().paused);
        assert_eq!(hold_taps.get(), frozen);
    }
}
