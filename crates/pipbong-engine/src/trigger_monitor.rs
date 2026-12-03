//! Persisted trigger-watch restore, prune, and monitor restart.
//! The host still owns the timer, the settings file, and the workflow engine.
//! This decides which saved watches start again and which idle monitors relaunch.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use pipbong_model::{Block, Project};
use pipbong_policy::{allows_prepared_launch, FeatureRunMode};

pub const SAVE_WARNING: &str =
    "트리거 감시 상태를 저장하지 못했어요. 저장 위치와 파일 권한을 확인해 주세요.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerPhase {
    None,
    Monitoring,
    RunningAction,
    Cooldown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchSession {
    pub feature_id: String,
    pub profile_id: String,
    pub repeat_session: bool,
    pub running_mode: FeatureRunMode,
    pub phase: TriggerPhase,
    pub waiting_for_scoped_target: bool,
    pub awaiting_first_template_roi: bool,
    pub user_stop_requested: bool,
    pub has_engine: bool,
    pub engine_running: bool,
    pub object_epoch: u64,
    pub context_epoch: u64,
}

impl WatchSession {
    pub fn monitoring(feature_id: impl Into<String>, profile_id: impl Into<String>) -> Self {
        Self {
            feature_id: feature_id.into(),
            profile_id: profile_id.into(),
            repeat_session: true,
            running_mode: FeatureRunMode::Trigger,
            phase: TriggerPhase::Monitoring,
            waiting_for_scoped_target: false,
            awaiting_first_template_roi: false,
            user_stop_requested: false,
            has_engine: false,
            engine_running: false,
            object_epoch: 1,
            context_epoch: 1,
        }
    }
}

#[derive(Clone, Debug)]
struct Workspace {
    token: u64,
    owner: String,
    generation: u64,
    blocked: bool,
}

struct Inner {
    suppressed: bool,
    busy: bool,
    stopped: bool,
    ensure_deferred: bool,
    pending_restore: bool,
    pending_ensure: bool,
}

struct ArmedStore {
    profiles: BTreeSet<String>,
    armed: BTreeMap<String, Vec<String>>,
    fail_writes: bool,
}

impl ArmedStore {
    fn ids(&self, owner: &str) -> Vec<String> {
        self.armed.get(owner).cloned().unwrap_or_default()
    }

    fn set_ids(&mut self, owner: &str, ids: &[String]) -> bool {
        let current = self.ids(owner);
        if current == ids {
            return true;
        }
        if self.fail_writes {
            return false;
        }
        self.armed.insert(owner.to_string(), ids.to_vec());
        true
    }

    fn update(&mut self, owner: &str, id: &str, armed: bool) -> bool {
        if owner.is_empty() || id.is_empty() {
            return false;
        }
        let mut ids = self.ids(owner);
        if armed {
            if !ids.iter().any(|entry| entry == id) {
                ids.push(id.to_string());
            }
        } else {
            ids.retain(|entry| entry != id);
        }
        self.set_ids(owner, &ids)
    }
}

struct Hooks {
    prepare: Option<Rc<dyn Fn(&TriggerMonitor)>>,
    resume: Option<Rc<dyn Fn(&TriggerMonitor)>>,
    start: Option<Rc<dyn Fn(&TriggerMonitor, &str)>>,
    stop: Option<Rc<dyn Fn(&TriggerMonitor, &str)>>,
    warning: Option<Rc<dyn Fn(&TriggerMonitor, &str)>>,
    sessions: Option<Rc<dyn Fn(&TriggerMonitor) -> Vec<String>>>,
    active: Option<Rc<dyn Fn(&WatchSession) -> bool>>,
    running: Option<Rc<dyn Fn(&TriggerMonitor, &str) -> bool>>,
    may_continue: Option<Rc<dyn Fn(&WatchSession) -> bool>>,
    ensure_engine: Option<Rc<dyn Fn(&TriggerMonitor, &str)>>,
    launch: Option<Rc<dyn Fn(&TriggerMonitor, &str)>>,
    feature: Option<Rc<dyn Fn(&TriggerMonitor, &WatchSession) -> bool>>,
}

pub struct TriggerMonitor {
    inner: RefCell<Inner>,
    store: RefCell<ArmedStore>,
    project: RefCell<Project>,
    sessions: RefCell<BTreeMap<String, WatchSession>>,
    hooks: RefCell<Hooks>,
    alive: Cell<bool>,
    storage_ready: Cell<bool>,
    token: Cell<u64>,
    generation: Cell<u64>,
    blocked: Cell<bool>,
    owner: RefCell<String>,
    active: RefCell<String>,
}

struct RestoreGuard<'a> {
    monitor: &'a TriggerMonitor,
    previous: bool,
}

impl Drop for RestoreGuard<'_> {
    fn drop(&mut self) {
        if !self.monitor.alive.get() {
            return;
        }
        let deferred = {
            let mut inner = self.monitor.inner.borrow_mut();
            inner.suppressed = self.previous;
            inner.busy = false;
            let deferred = inner.ensure_deferred;
            inner.ensure_deferred = false;
            deferred
        };
        if deferred {
            self.monitor.schedule_ensure();
        }
    }
}

impl TriggerMonitor {
    pub fn new(owner: impl Into<String>) -> Self {
        let owner = owner.into();
        let mut profiles = BTreeSet::new();
        profiles.insert(owner.clone());
        Self {
            inner: RefCell::new(Inner {
                suppressed: false,
                busy: false,
                stopped: false,
                ensure_deferred: false,
                pending_restore: false,
                pending_ensure: false,
            }),
            store: RefCell::new(ArmedStore {
                profiles,
                armed: BTreeMap::new(),
                fail_writes: false,
            }),
            project: RefCell::new(Project::new()),
            sessions: RefCell::new(BTreeMap::new()),
            hooks: RefCell::new(Hooks {
                prepare: None,
                resume: None,
                start: None,
                stop: None,
                warning: None,
                sessions: None,
                active: None,
                running: None,
                may_continue: None,
                ensure_engine: None,
                launch: None,
                feature: None,
            }),
            alive: Cell::new(true),
            storage_ready: Cell::new(true),
            token: Cell::new(1),
            generation: Cell::new(1),
            blocked: Cell::new(false),
            owner: RefCell::new(owner.clone()),
            active: RefCell::new(owner),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.get()
    }

    pub fn retire(&self) {
        self.alive.set(false);
        self.inner.borrow_mut().stopped = true;
    }

    pub fn suppressed(&self) -> bool {
        self.inner.borrow().suppressed
    }

    pub fn add_profile(&self, id: impl Into<String>) {
        self.store.borrow_mut().profiles.insert(id.into());
    }

    pub fn set_project(&self, project: Project) {
        *self.project.borrow_mut() = project;
    }

    pub fn with_project_mut(&self, update: impl FnOnce(&mut Project)) {
        update(&mut self.project.borrow_mut());
    }

    pub fn set_generation(&self, generation: u64) {
        self.generation.set(generation);
    }

    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub fn set_fail_writes(&self, fail: bool) {
        self.store.borrow_mut().fail_writes = fail;
    }

    pub fn set_armed(&self, owner: &str, ids: &[&str]) {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_string()).collect();
        let mut store = self.store.borrow_mut();
        store.fail_writes = false;
        let saved = store.set_ids(owner, &ids);
        debug_assert!(saved);
    }

    pub fn armed(&self, owner: &str) -> Vec<String> {
        self.store.borrow().ids(owner)
    }

    pub fn insert_session(&self, id: impl Into<String>, session: WatchSession) {
        self.sessions.borrow_mut().insert(id.into(), session);
    }

    pub fn update_session(&self, id: &str, update: impl FnOnce(&mut WatchSession)) {
        if let Some(session) = self.sessions.borrow_mut().get_mut(id) {
            update(session);
        }
    }

    pub fn session_ids(&self) -> Vec<String> {
        self.sessions.borrow().keys().cloned().collect()
    }

    pub fn on_prepare(&self, hook: impl Fn(&TriggerMonitor) + 'static) {
        self.hooks.borrow_mut().prepare = Some(Rc::new(hook));
    }

    pub fn on_resume(&self, hook: impl Fn(&TriggerMonitor) + 'static) {
        self.hooks.borrow_mut().resume = Some(Rc::new(hook));
    }

    pub fn on_start(&self, hook: impl Fn(&TriggerMonitor, &str) + 'static) {
        self.hooks.borrow_mut().start = Some(Rc::new(hook));
    }

    pub fn on_stop(&self, hook: impl Fn(&TriggerMonitor, &str) + 'static) {
        self.hooks.borrow_mut().stop = Some(Rc::new(hook));
    }

    pub fn on_warning(&self, hook: impl Fn(&TriggerMonitor, &str) + 'static) {
        self.hooks.borrow_mut().warning = Some(Rc::new(hook));
    }

    pub fn on_sessions(&self, hook: impl Fn(&TriggerMonitor) -> Vec<String> + 'static) {
        self.hooks.borrow_mut().sessions = Some(Rc::new(hook));
    }

    pub fn on_active(&self, hook: impl Fn(&WatchSession) -> bool + 'static) {
        self.hooks.borrow_mut().active = Some(Rc::new(hook));
    }

    pub fn on_running(&self, hook: impl Fn(&TriggerMonitor, &str) -> bool + 'static) {
        self.hooks.borrow_mut().running = Some(Rc::new(hook));
    }

    pub fn on_may_continue(&self, hook: impl Fn(&WatchSession) -> bool + 'static) {
        self.hooks.borrow_mut().may_continue = Some(Rc::new(hook));
    }

    pub fn on_ensure_engine(&self, hook: impl Fn(&TriggerMonitor, &str) + 'static) {
        self.hooks.borrow_mut().ensure_engine = Some(Rc::new(hook));
    }

    pub fn on_launch(&self, hook: impl Fn(&TriggerMonitor, &str) + 'static) {
        self.hooks.borrow_mut().launch = Some(Rc::new(hook));
    }

    pub fn on_feature(&self, hook: impl Fn(&TriggerMonitor, &WatchSession) -> bool + 'static) {
        self.hooks.borrow_mut().feature = Some(Rc::new(hook));
    }

    pub fn schedule_restore(&self) {
        let mut inner = self.inner.borrow_mut();
        if !inner.stopped && !inner.pending_restore {
            inner.pending_restore = true;
        }
    }

    pub fn schedule_ensure(&self) {
        let mut inner = self.inner.borrow_mut();
        if !inner.stopped && !inner.pending_ensure {
            inner.pending_ensure = true;
        }
    }

    pub fn stop(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.stopped = true;
        inner.pending_restore = false;
        inner.pending_ensure = false;
    }

    pub fn pump(&self) {
        let restore = {
            let mut inner = self.inner.borrow_mut();
            if inner.stopped {
                return;
            }
            let pending = inner.pending_restore;
            inner.pending_restore = false;
            pending
        };
        if restore {
            self.restore();
        }
        let ensure = {
            let mut inner = self.inner.borrow_mut();
            if inner.stopped {
                return;
            }
            let pending = inner.pending_ensure;
            inner.pending_ensure = false;
            pending
        };
        if ensure {
            self.ensure();
        }
    }

    pub fn persist(&self, id: &str, armed: bool) -> bool {
        {
            let inner = self.inner.borrow();
            if inner.stopped || inner.suppressed || id.is_empty() {
                return true;
            }
        }
        let owner = {
            let sessions = self.sessions.borrow();
            sessions
                .get(id)
                .map(|session| session.profile_id.clone())
                .filter(|profile| !profile.is_empty())
                .unwrap_or_else(|| self.active.borrow().clone())
        };
        if !self.store.borrow().profiles.contains(&owner) {
            return true;
        }
        let saved = self.store.borrow_mut().update(&owner, id, armed);
        if !saved {
            self.call_warning(SAVE_WARNING);
        }
        saved
    }

    pub fn restore(&self) -> bool {
        self.filter(true)
    }

    pub fn prune(&self) -> bool {
        self.filter(false)
    }

    pub fn ensure(&self) {
        if self.inner.borrow().stopped || !self.storage_ready.get() {
            return;
        }
        if self.inner.borrow().busy {
            self.inner.borrow_mut().ensure_deferred = true;
            return;
        }
        if self.workspace().blocked {
            return;
        }
        let ids = self.listed_sessions();
        for id in ids {
            if !self.alive.get() || self.inner.borrow().stopped || self.workspace().blocked {
                return;
            }
            let Some(session) = self.sessions.borrow().get(&id).cloned() else {
                continue;
            };
            if !ready_to_launch(&session) {
                continue;
            }
            if !self.feature_present(&session) || !self.may_continue(&session) {
                continue;
            }
            if session.has_engine && session.engine_running {
                continue;
            }
            let before_object = session.object_epoch;
            let before_context = session.context_epoch;
            let before_owner = session.profile_id.clone();
            if !session.has_engine {
                self.call_ensure_engine(&id);
            }
            if !self.alive.get() || self.inner.borrow().stopped || self.workspace().blocked {
                return;
            }
            let Some(session) = self.sessions.borrow().get(&id).cloned() else {
                continue;
            };
            if session.object_epoch != before_object
                || session.context_epoch != before_context
                || session.profile_id != before_owner
                || !ready_to_launch(&session)
            {
                continue;
            }
            if self.feature_present(&session) && session.has_engine && !session.engine_running {
                self.call_launch(&id);
            }
        }
    }

    fn filter(&self, restoring: bool) -> bool {
        {
            let inner = self.inner.borrow();
            if inner.stopped || inner.busy || !self.storage_ready.get() {
                return false;
            }
        }
        let source = self.workspace();
        if !self.current(&source) {
            return false;
        }
        let previous = {
            let mut inner = self.inner.borrow_mut();
            let previous = inner.suppressed;
            inner.busy = true;
            inner.suppressed = true;
            previous
        };
        let _guard = RestoreGuard {
            monitor: self,
            previous,
        };
        if restoring {
            self.call_prepare();
        }
        if !self.alive.get() || !self.current(&source) {
            return false;
        }
        let armed = self.store.borrow().ids(&source.owner);
        if armed.is_empty() {
            return true;
        }
        let mut kept = Vec::new();
        for id in &armed {
            if !self.alive.get() || !self.current(&source) {
                return false;
            }
            if self.store.borrow().ids(&source.owner) != armed {
                return false;
            }
            if !self.eligible(id) {
                if !restoring {
                    self.stop_owned(id, &source.owner);
                }
                continue;
            }
            kept.push(id.clone());
            if !restoring
                || self.foreign(id, &source.owner)
                || self.session_is_active(id)
                || self.is_running(id)
            {
                continue;
            }
            self.call_start(id);
        }
        if !self.alive.get() || !self.current(&source) {
            return false;
        }
        if self.store.borrow().ids(&source.owner) != armed {
            return false;
        }
        kept.retain(|id| self.eligible(id));
        if kept != armed && !self.store.borrow_mut().set_ids(&source.owner, &kept) {
            self.call_warning(SAVE_WARNING);
            return false;
        }
        if restoring {
            self.call_resume();
        }
        true
    }

    fn workspace(&self) -> Workspace {
        Workspace {
            token: self.token.get(),
            owner: self.owner.borrow().clone(),
            generation: self.generation.get(),
            blocked: self.blocked.get(),
        }
    }

    fn current(&self, source: &Workspace) -> bool {
        if !self.alive.get() || self.inner.borrow().stopped || !self.storage_ready.get() {
            return false;
        }
        let now = self.workspace();
        !now.blocked
            && source.token != 0
            && now.token == source.token
            && now.owner == source.owner
            && now.generation == source.generation
            && self.active.borrow().as_str() == source.owner
    }

    fn eligible(&self, id: &str) -> bool {
        let project = self.project.borrow();
        let Some(feature) = project.feature_by_id(id) else {
            return false;
        };
        feature.enabled()
            && feature.run_mode() == FeatureRunMode::Trigger
            && feature
                .workflow()
                .blocks
                .iter()
                .any(|block| matches!(block, Block::ImageFind(_)))
    }

    fn foreign(&self, id: &str, owner: &str) -> bool {
        self.sessions
            .borrow()
            .get(id)
            .is_some_and(|session| !session.profile_id.is_empty() && session.profile_id != owner)
    }

    fn stop_owned(&self, id: &str, owner: &str) {
        let owned =
            self.sessions.borrow().get(id).is_some_and(|session| {
                session.profile_id.is_empty() || session.profile_id == owner
            });
        if owned && self.is_running(id) {
            self.call_stop(id);
        }
    }

    fn session_is_active(&self, id: &str) -> bool {
        let Some(session) = self.sessions.borrow().get(id).cloned() else {
            return false;
        };
        let hook = self.hooks.borrow().active.clone();
        hook.as_ref()
            .map(|hook| hook(&session))
            .unwrap_or(session.repeat_session)
    }

    fn is_running(&self, id: &str) -> bool {
        let hook = self.hooks.borrow().running.clone();
        if let Some(hook) = hook {
            return hook(self, id);
        }
        self.sessions
            .borrow()
            .get(id)
            .is_some_and(|session| session.repeat_session)
    }

    fn listed_sessions(&self) -> Vec<String> {
        let hook = self.hooks.borrow().sessions.clone();
        if let Some(hook) = hook {
            return hook(self);
        }
        self.session_ids()
    }

    fn feature_present(&self, session: &WatchSession) -> bool {
        let hook = self.hooks.borrow().feature.clone();
        if let Some(hook) = hook {
            return hook(self, session);
        }
        self.project
            .borrow()
            .feature_by_id(&session.feature_id)
            .is_some()
    }

    fn may_continue(&self, session: &WatchSession) -> bool {
        let hook = self.hooks.borrow().may_continue.clone();
        hook.as_ref().map(|hook| hook(session)).unwrap_or(true)
    }

    fn call_prepare(&self) {
        let hook = self.hooks.borrow().prepare.clone();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    fn call_resume(&self) {
        let hook = self.hooks.borrow().resume.clone();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    fn call_start(&self, id: &str) {
        let hook = self.hooks.borrow().start.clone();
        if let Some(hook) = hook {
            hook(self, id);
        }
    }

    fn call_stop(&self, id: &str) {
        let hook = self.hooks.borrow().stop.clone();
        if let Some(hook) = hook {
            hook(self, id);
        }
    }

    fn call_warning(&self, message: &str) {
        let hook = self.hooks.borrow().warning.clone();
        if let Some(hook) = hook {
            hook(self, message);
        }
    }

    fn call_ensure_engine(&self, id: &str) {
        let hook = self.hooks.borrow().ensure_engine.clone();
        if let Some(hook) = hook {
            hook(self, id);
        }
    }

    fn call_launch(&self, id: &str) {
        let hook = self.hooks.borrow().launch.clone();
        if let Some(hook) = hook {
            hook(self, id);
        }
    }
}

fn ready_to_launch(session: &WatchSession) -> bool {
    session.running_mode == FeatureRunMode::Trigger
        && session.phase == TriggerPhase::Monitoring
        && !session.waiting_for_scoped_target
        && allows_prepared_launch(session.awaiting_first_template_roi)
        && !session.user_stop_requested
        && session.repeat_session
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipbong_model::{Block, ImageFindBlock, Project};
    use std::cell::Cell;
    use std::rc::Rc;

    fn trigger_project() -> Project {
        let mut project = Project::new();
        for id in ["a", "b", "disabled", "empty", "wrong"] {
            let index = project.add_feature_with_id(id, id);
            let feature = project.feature_at_mut(index).unwrap();
            feature.set_run_mode(FeatureRunMode::Trigger);
            if id != "empty" {
                feature
                    .workflow_mut()
                    .blocks
                    .push(Block::ImageFind(ImageFindBlock::default()));
            }
            if id == "disabled" {
                feature.set_enabled(false);
            }
            if id == "wrong" {
                feature.set_run_mode(FeatureRunMode::RepeatCount);
            }
        }
        project
    }

    struct Counts {
        starts: Cell<i32>,
        stops: Cell<i32>,
        prepares: Cell<i32>,
        resumes: Cell<i32>,
        warnings: Cell<i32>,
        scans: Cell<i32>,
        created: Cell<i32>,
        launches: Cell<i32>,
    }

    fn counts() -> Rc<Counts> {
        Rc::new(Counts {
            starts: Cell::new(0),
            stops: Cell::new(0),
            prepares: Cell::new(0),
            resumes: Cell::new(0),
            warnings: Cell::new(0),
            scans: Cell::new(0),
            created: Cell::new(0),
            launches: Cell::new(0),
        })
    }

    fn wire(monitor: &TriggerMonitor, counts: &Rc<Counts>) {
        let prepares = Rc::clone(counts);
        monitor.on_prepare(move |monitor| {
            prepares.prepares.set(prepares.prepares.get() + 1);
            monitor.ensure();
        });
        let resumes = Rc::clone(counts);
        monitor.on_resume(move |_| {
            resumes.resumes.set(resumes.resumes.get() + 1);
        });
        let warnings = Rc::clone(counts);
        monitor.on_warning(move |_, message| {
            assert_eq!(message, SAVE_WARNING);
            warnings.warnings.set(warnings.warnings.get() + 1);
        });
        let scans = Rc::clone(counts);
        monitor.on_sessions(move |monitor| {
            scans.scans.set(scans.scans.get() + 1);
            monitor.session_ids()
        });
        monitor.on_active(|session| session.repeat_session);
        monitor.on_running(|monitor, id| {
            monitor
                .sessions
                .borrow()
                .get(id)
                .is_some_and(|session| session.repeat_session)
        });
        monitor.on_may_continue(|_| true);
        let created = Rc::clone(counts);
        monitor.on_ensure_engine(move |monitor, id| {
            created.created.set(created.created.get() + 1);
            monitor.update_session(id, |session| session.has_engine = true);
        });
        let launches = Rc::clone(counts);
        monitor.on_launch(move |monitor, id| {
            launches.launches.set(launches.launches.get() + 1);
            monitor.update_session(id, |session| session.engine_running = true);
        });
    }

    #[test]
    fn a_saved_watch_restarts_only_a_live_trigger() {
        let monitor = TriggerMonitor::new("owner");
        monitor.set_project(trigger_project());
        let counts = counts();
        wire(&monitor, &counts);
        let starts = Rc::clone(&counts);
        monitor.on_start(move |monitor, id| {
            starts.starts.set(starts.starts.get() + 1);
            assert!(monitor.suppressed());
            assert!(monitor.persist(id, false));
        });
        monitor.set_armed(
            "owner",
            &["a", "b", "disabled", "empty", "wrong", "missing"],
        );
        assert!(monitor.restore());
        assert_eq!(counts.starts.get(), 2);
        assert_eq!(counts.resumes.get(), 1);
        assert_eq!(counts.warnings.get(), 0);
        assert!(!monitor.suppressed());
        assert_eq!(
            monitor.armed("owner"),
            vec!["a".to_string(), "b".to_string()]
        );
        monitor.pump();
        assert_eq!(counts.scans.get(), 1);
    }

    #[test]
    fn another_profile_keeps_its_watch_and_a_failed_save_keeps_the_list() {
        let monitor = TriggerMonitor::new("owner");
        monitor.add_profile("other");
        monitor.set_project(trigger_project());
        let counts = counts();
        wire(&monitor, &counts);
        let starts = Rc::clone(&counts);
        monitor.on_start(move |monitor, id| {
            starts.starts.set(starts.starts.get() + 1);
            assert!(monitor.persist(id, false));
        });
        let stops = Rc::clone(&counts);
        monitor.on_stop(move |monitor, id| {
            stops.stops.set(stops.stops.get() + 1);
            assert!(monitor.persist(id, false));
            monitor.sessions.borrow_mut().remove(id);
        });
        monitor.set_armed(
            "owner",
            &["a", "b", "disabled", "empty", "wrong", "missing"],
        );
        assert!(monitor.restore());
        let started = counts.starts.get();
        monitor.insert_session("a", WatchSession::monitoring("a", "other"));
        monitor.set_armed("other", &["a"]);
        monitor.set_armed("owner", &["a"]);
        assert!(monitor.restore());
        assert_eq!(counts.starts.get(), started);

        monitor.with_project_mut(|project| {
            let index = (0..project.feature_count())
                .find(|index| project.feature_at(*index).unwrap().id() == "a")
                .unwrap();
            project.feature_at_mut(index).unwrap().set_enabled(false);
        });
        assert!(monitor.prune());
        assert_eq!(counts.stops.get(), 0);
        assert!(monitor.armed("owner").is_empty());
        assert_eq!(monitor.armed("other"), vec!["a".to_string()]);
        assert!(monitor.persist("a", false));
        assert!(monitor.armed("other").is_empty());

        monitor.update_session("a", |session| session.profile_id = "owner".to_string());
        monitor.set_armed("owner", &["a"]);
        assert!(monitor.prune());
        assert_eq!(counts.stops.get(), 1);
        assert!(monitor.armed("owner").is_empty());

        monitor.with_project_mut(|project| {
            let index = (0..project.feature_count())
                .find(|index| project.feature_at(*index).unwrap().id() == "a")
                .unwrap();
            project.feature_at_mut(index).unwrap().set_enabled(true);
        });
        monitor.set_armed(
            "owner",
            &["a", "b", "disabled", "empty", "wrong", "missing"],
        );
        let generation_hook_starts = counts.starts.get();
        let prepares = Rc::clone(&counts);
        monitor.on_prepare(move |monitor| {
            prepares.prepares.set(prepares.prepares.get() + 1);
            monitor.ensure();
            monitor.set_generation(monitor.generation() + 1);
        });
        assert!(!monitor.restore());
        assert_eq!(counts.starts.get(), generation_hook_starts);
        assert!(!monitor.suppressed());
        assert_eq!(
            monitor.armed("owner"),
            vec![
                "a".to_string(),
                "b".to_string(),
                "disabled".to_string(),
                "empty".to_string(),
                "wrong".to_string(),
                "missing".to_string()
            ]
        );

        let prepares = Rc::clone(&counts);
        monitor.on_prepare(move |monitor| {
            prepares.prepares.set(prepares.prepares.get() + 1);
            monitor.ensure();
        });
        let before = counts.starts.get();
        let starts = Rc::clone(&counts);
        monitor.on_start(move |monitor, id| {
            starts.starts.set(starts.starts.get() + 1);
            monitor.set_generation(monitor.generation() + 1);
            let _ = id;
        });
        assert!(!monitor.restore());
        assert_eq!(counts.starts.get(), before + 1);
        assert!(!monitor.suppressed());

        let before = counts.starts.get();
        let starts = Rc::clone(&counts);
        monitor.on_start(move |monitor, _id| {
            starts.starts.set(starts.starts.get() + 1);
            monitor.set_armed("owner", &["b"]);
        });
        assert!(!monitor.restore());
        assert_eq!(counts.starts.get(), before + 1);
        assert_eq!(monitor.armed("owner"), vec!["b".to_string()]);

        let starts = Rc::clone(&counts);
        let warnings = Rc::clone(&counts);
        monitor.on_start(move |monitor, _id| {
            starts.starts.set(starts.starts.get() + 1);
            if monitor.restore() {
                warnings.warnings.set(warnings.warnings.get() + 1);
            }
        });
        monitor.set_armed(
            "owner",
            &["a", "b", "disabled", "empty", "wrong", "missing"],
        );
        assert!(monitor.restore());
        assert_eq!(counts.warnings.get(), 0);
        assert!(!monitor.suppressed());

        monitor.set_armed("owner", &["missing"]);
        monitor.set_fail_writes(true);
        assert!(!monitor.prune());
        assert_eq!(counts.warnings.get(), 1);
        assert_eq!(monitor.armed("owner"), vec!["missing".to_string()]);
        assert!(!monitor.suppressed());
        monitor.set_fail_writes(false);
        assert!(monitor.prune());
        assert!(monitor.armed("owner").is_empty());
    }

    #[test]
    fn a_stopped_monitor_restarts_unless_the_run_was_replaced() {
        let monitor = TriggerMonitor::new("owner");
        monitor.set_project(trigger_project());
        let counts = counts();
        wire(&monitor, &counts);
        monitor.insert_session("a", WatchSession::monitoring("a", "owner"));
        monitor.ensure();
        monitor.ensure();
        assert_eq!(counts.created.get(), 1);
        assert_eq!(counts.launches.get(), 1);

        monitor.update_session("a", |session| {
            session.engine_running = false;
            session.has_engine = false;
            session.waiting_for_scoped_target = true;
        });
        monitor.ensure();
        assert_eq!(counts.created.get(), 1);

        monitor.update_session("a", |session| session.waiting_for_scoped_target = false);
        let created = Rc::clone(&counts);
        monitor.on_ensure_engine(move |monitor, id| {
            created.created.set(created.created.get() + 1);
            monitor.update_session(id, |session| {
                session.has_engine = true;
                session.context_epoch += 1;
            });
        });
        monitor.ensure();
        assert_eq!(counts.created.get(), 2);
        assert_eq!(counts.launches.get(), 1);

        monitor.sessions.borrow_mut().clear();
        monitor.set_armed("owner", &["b"]);
        let scheduled = counts.prepares.get();
        monitor.schedule_restore();
        monitor.schedule_restore();
        monitor.pump();
        assert_eq!(counts.prepares.get(), scheduled + 1);

        monitor.schedule_restore();
        monitor.schedule_ensure();
        monitor.stop();
        monitor.pump();
        assert_eq!(counts.prepares.get(), scheduled + 1);

        let dying = TriggerMonitor::new("owner");
        dying.set_project(trigger_project());
        dying.on_prepare(|monitor| monitor.retire());
        assert!(!dying.restore());
        assert!(!dying.is_alive());
    }
}
