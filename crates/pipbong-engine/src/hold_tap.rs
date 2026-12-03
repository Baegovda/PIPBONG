//! Hold-tap launch and completion. The host still owns the tap thread.
//! A later loop uses the binding copied at the start. A late completion cannot
//! finish a replacement. A failed or replaced start stops only the token just
//! returned.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use pipbong_model::{Block, Feature};
use pipbong_policy::{
    allows_prepared_launch, should_continue_session, FeatureRunMode, SessionRunPolicyInput,
    TriggerSessionPhase,
};

pub const CONFIG_CHANGED: &str = "연타 실행 구성이 변경되었습니다";
pub const START_FAILED: &str = "연타를 시작할 수 없습니다";

pub type Reader = Rc<dyn Fn() -> bool>;

#[derive(Debug, Clone)]
pub struct TapSession {
    pub feature_id: String,
    pub profile_id: String,
    pub object_epoch: u64,
    pub context_epoch: u64,
    pub engine_epoch: u64,
    pub generation: u64,
    pub token: u64,
    pub lane_active: bool,
    pub hold_run_active: bool,
    pub repeat_session: bool,
    pub user_stop: bool,
    pub awaiting_roi: bool,
    pub fast_path: bool,
    pub hotkey_launched: bool,
    pub start_ui_done: bool,
    pub context_stopped: bool,
}

#[derive(Clone)]
struct Identity {
    id: String,
    owner: String,
    object_epoch: u64,
    context_epoch: u64,
    engine_epoch: u64,
    generation: u64,
    token: u64,
}

struct Lane {
    identity: Identity,
    reader: Option<Reader>,
}

struct Hooks {
    feature: Option<Rc<dyn Fn(&str, &str) -> Option<Feature>>>,
    hold_reader: Option<Rc<dyn Fn(&str) -> Option<Reader>>>,
    defer_foreground: Option<Rc<dyn Fn() -> bool>>,
    sync_context: Option<Rc<dyn Fn()>>,
    apply_policies: Option<Rc<dyn Fn()>>,
    sync_interrupt: Option<Rc<dyn Fn()>>,
    synchronize: Option<Rc<dyn Fn()>>,
    active_owner: Option<Rc<dyn Fn(&str) -> bool>>,
    displayed: Option<Rc<dyn Fn(&str) -> bool>>,
    log_details: Option<Rc<dyn Fn(&str) -> bool>>,
    select: Option<Rc<dyn Fn()>>,
    decorate: Option<Rc<dyn Fn(Rc<dyn Fn() -> bool>)>>,
    log_start: Option<Rc<dyn Fn()>>,
    persist: Option<Rc<dyn Fn()>>,
    refresh: Option<Rc<dyn Fn()>>,
    schedule_start: Option<Rc<dyn Fn(&str)>>,
    schedule_end: Option<Rc<dyn Fn(&str)>>,
    defer_stopped: Option<Rc<dyn Fn() -> bool>>,
    finish: Option<Rc<dyn Fn(&str, bool, &str, bool)>>,
    start: Option<Rc<dyn Fn(&str, i32, i64, Reader) -> u64>>,
    stop: Option<Rc<dyn Fn(&str, u64)>>,
}

struct Core {
    alive: Cell<bool>,
    sessions: RefCell<BTreeMap<String, TapSession>>,
    lanes: RefCell<BTreeMap<String, Lane>>,
    prepared: RefCell<BTreeMap<String, Lane>>,
    starts: RefCell<BTreeMap<String, Identity>>,
    ends: RefCell<BTreeMap<String, Identity>>,
    hooks: RefCell<Hooks>,
}

pub struct HoldTap {
    core: Rc<Core>,
}

impl HoldTap {
    pub fn new() -> Self {
        Self {
            core: Rc::new(Core {
                alive: Cell::new(true),
                sessions: RefCell::new(BTreeMap::new()),
                lanes: RefCell::new(BTreeMap::new()),
                prepared: RefCell::new(BTreeMap::new()),
                starts: RefCell::new(BTreeMap::new()),
                ends: RefCell::new(BTreeMap::new()),
                hooks: RefCell::new(Hooks::empty()),
            }),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.core.alive.get()
    }

    pub fn mark_destroyed(&self) {
        self.core.alive.set(false);
    }

    pub fn set_hooks(&self, hooks: HookSet) {
        *self.core.hooks.borrow_mut() = hooks.into_hooks();
    }

    pub fn insert_session(&self, session: TapSession) {
        self.core
            .sessions
            .borrow_mut()
            .insert(session.feature_id.clone(), session);
    }

    pub fn session(&self, id: &str) -> Option<TapSession> {
        self.core.sessions.borrow().get(id).cloned()
    }

    pub fn update_session(&self, id: &str, edit: impl FnOnce(&mut TapSession)) -> bool {
        let mut sessions = self.core.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(id) else {
            return false;
        };
        edit(session);
        true
    }

    pub fn launch(&self, id: &str, key: i32) {
        let Some(session) = self.session(id) else {
            return;
        };
        let identity = Identity::from(&session);
        if !self.current(&identity, true, true) || session.lane_active || session.user_stop {
            return;
        }
        let reader = match self.prepared_reader(&identity) {
            Some(reader) => reader,
            None => self.hold_reader(id),
        };
        if !self.current(&identity, true, true) {
            return;
        }
        self.core.prepared.borrow_mut().insert(
            id.to_string(),
            Lane {
                identity,
                reader: reader.clone(),
            },
        );
        self.launch_prepared(id, key, reader);
    }

    pub fn finished(&self, id: &str, token: u64, success: bool, message: &str) {
        let lane = {
            let mut lanes = self.core.lanes.borrow_mut();
            let Some(existing) = lanes.get(id) else {
                return;
            };
            if existing.identity.token != token {
                return;
            }
            lanes.remove(id).unwrap()
        };
        let mut identity = lane.identity;
        // A user stop advances repeat generation. This lane still owns teardown.
        // Another lane or context with the same id never does.
        if !self.current(&identity, false, true) {
            return;
        }
        self.edit(&identity, false, true, |session| {
            session.lane_active = false;
            session.token = 0;
        });
        if let Some(session) = self.session(id) {
            identity.token = 0;
            identity.generation = session.generation;
        }
        self.call_sync();
        if !self.current(&identity, true, true) {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        if session.user_stop {
            let defer = self.hook_bool(|hooks| hooks.defer_stopped.clone());
            if defer.is_some_and(|hook| hook()) && self.current(&identity, true, true) {
                self.schedule_end(id);
                return;
            }
            if self.current(&identity, true, true) {
                self.finish_host(id, success, message, false);
            }
            return;
        }
        let feature = self.feature_of(&identity, true, true);
        let held = lane.reader.as_ref().is_some_and(|reader| reader());
        if !self.current(&identity, true, true) {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        let again = self.feature_of(&identity, true, true);
        let same_feature = feature.as_ref().map(Feature::id) == again.as_ref().map(Feature::id);
        if feature.is_some()
            && same_feature
            && !session.user_stop
            && should_continue_session(&policy_of(&session), held)
        {
            if let Some(feature) = again.as_ref() {
                if let Some(owned) = tap_virtual_key(feature) {
                    self.launch_prepared(id, owned, lane.reader);
                    return;
                }
            }
        }
        if self.current(&identity, true, true) {
            self.finish_host(id, success, message, false);
        }
    }

    pub fn queue_started(&self, id: &str) {
        let Some(session) = self.session(id) else {
            return;
        };
        let identity = Identity::from(&session);
        if !self.current(&identity, true, true) {
            return;
        }
        self.core
            .starts
            .borrow_mut()
            .insert(id.to_string(), identity);
        self.schedule_start(id);
    }

    pub fn present_starts(&self, ids: &[String]) {
        let mut selected = false;
        let mut logged = false;
        for id in ids {
            if !self.is_alive() {
                return;
            }
            let identity = {
                let mut starts = self.core.starts.borrow_mut();
                let Some(identity) = starts.remove(id) else {
                    continue;
                };
                identity
            };
            if !self.current(&identity, true, false) {
                continue;
            }
            let user_stopped = self.session(id).is_some_and(|session| session.user_stop);
            if user_stopped {
                continue;
            }
            let feature = self.feature_of(&identity, true, false);
            let owner = self
                .session(id)
                .map(|session| session.profile_id)
                .unwrap_or_default();
            let active = self.hook_profile(|hooks| hooks.active_owner.clone(), &owner);
            if !selected && feature.is_some() && active {
                if let Some(select) = self.hook_unit(|hooks| hooks.select.clone()) {
                    select();
                }
                selected = true;
            }
            if !self.current(&identity, true, false)
                || self.session(id).is_some_and(|session| session.user_stop)
            {
                continue;
            }
            let displayed = self.hook_profile(|hooks| hooks.displayed.clone(), &owner);
            if displayed {
                if let Some(decorate) = self.hook_decorate() {
                    let current = self.current_probe(identity.clone());
                    decorate(current);
                }
            }
            if !self.current(&identity, true, false)
                || self.session(id).is_some_and(|session| session.user_stop)
            {
                continue;
            }
            let details = self.hook_profile(|hooks| hooks.log_details.clone(), &owner);
            if !logged && details {
                if let Some(log_start) = self.hook_unit(|hooks| hooks.log_start.clone()) {
                    log_start();
                }
                logged = true;
            }
        }
        if !self.is_alive() {
            return;
        }
        if selected {
            if let Some(persist) = self.hook_unit(|hooks| hooks.persist.clone()) {
                persist();
            }
        }
        if self.is_alive() {
            if let Some(refresh) = self.hook_unit(|hooks| hooks.refresh.clone()) {
                refresh();
            }
        }
    }

    pub fn remember_end(&self, id: &str) {
        let Some(session) = self.session(id) else {
            return;
        };
        let identity = Identity::from(&session);
        if self.current(&identity, true, true) {
            self.core.ends.borrow_mut().insert(id.to_string(), identity);
        }
    }

    pub fn finish_pending(&self, id: &str) {
        let identity = {
            let mut ends = self.core.ends.borrow_mut();
            let Some(identity) = ends.remove(id) else {
                return;
            };
            identity
        };
        if !self.current(&identity, true, true) {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        if session.hold_run_active || session.lane_active {
            return;
        }
        self.finish_host(id, true, "", true);
    }

    pub fn retire(&self, id: &str) {
        let Some(session) = self.session(id) else {
            return;
        };
        let identity = Identity::from(&session);
        let matches = |stored: &Identity| {
            stored.object_epoch == identity.object_epoch
                && stored.owner == identity.owner
                && stored.context_epoch == identity.context_epoch
        };
        if self
            .core
            .lanes
            .borrow()
            .get(id)
            .is_some_and(|lane| matches(&lane.identity))
        {
            self.core.lanes.borrow_mut().remove(id);
        }
        if self
            .core
            .prepared
            .borrow()
            .get(id)
            .is_some_and(|lane| matches(&lane.identity))
        {
            self.core.prepared.borrow_mut().remove(id);
        }
        if self
            .core
            .starts
            .borrow()
            .get(id)
            .is_some_and(|stored| matches(stored))
        {
            self.core.starts.borrow_mut().remove(id);
        }
        if self
            .core
            .ends
            .borrow()
            .get(id)
            .is_some_and(|stored| matches(stored))
        {
            self.core.ends.borrow_mut().remove(id);
        }
    }

    fn launch_prepared(&self, id: &str, key: i32, reader: Option<Reader>) {
        let start = self.hook_start();
        let stop = self.hook_stop();
        let Some(session) = self.session(id) else {
            return;
        };
        let mut identity = Identity::from(&session);
        let feature = self.feature_of(&identity, true, true);
        if !self.current(&identity, true, true) || feature.is_none() {
            return;
        }
        let Some(feature) = feature else {
            return;
        };
        if !allows_prepared_launch(session.awaiting_roi) || session.lane_active || session.user_stop
        {
            return;
        }
        let owned = tap_virtual_key(&feature);
        if !session.fast_path || owned != Some(key) || start.is_none() {
            self.finish_host(id, false, CONFIG_CHANGED, false);
            return;
        }
        let interval = feature.loop_interval_ms();
        if let Some(defer) = self.hook_bool(|hooks| hooks.defer_foreground.clone()) {
            let deferred = defer();
            if !self.current(&identity, true, true) || deferred {
                return;
            }
        }
        if self.feature_of(&identity, true, true).is_none() {
            return;
        }
        if let Some(sync) = self.hook_unit(|hooks| hooks.sync_context.clone()) {
            sync();
        }
        if self.feature_of(&identity, true, true).is_none() {
            return;
        }
        if let Some(apply) = self.hook_unit(|hooks| hooks.apply_policies.clone()) {
            apply();
        }
        if self.feature_of(&identity, true, true).is_none() {
            return;
        }
        if let Some(interrupt) = self.hook_unit(|hooks| hooks.sync_interrupt.clone()) {
            interrupt();
        }
        if self.feature_of(&identity, true, true).is_none() {
            return;
        }
        if !self.edit(&identity, true, true, |session| session.lane_active = true) {
            return;
        }
        let wrapped = wrap_reader(
            Rc::clone(&self.core),
            id,
            identity.context_epoch,
            reader.clone(),
        );
        let Some(start) = start else {
            return;
        };
        let token = start(id, key, interval, wrapped);
        if !self.current(&identity, true, true) {
            if token != 0 {
                if let Some(stop) = stop {
                    stop(id, token);
                }
            }
            return;
        }
        identity.token = token;
        self.edit(&identity, true, false, |session| session.token = token);
        if token == 0 {
            self.edit(&identity, true, false, |session| {
                session.lane_active = false
            });
            self.finish_host(id, false, START_FAILED, false);
            return;
        }
        self.core.prepared.borrow_mut().remove(id);
        self.core.lanes.borrow_mut().insert(
            id.to_string(),
            Lane {
                identity: identity.clone(),
                reader,
            },
        );
        self.call_sync();
        if !self.current(&identity, true, true) {
            return;
        }
        let Some(session) = self.session(id) else {
            return;
        };
        if session.hotkey_launched {
            if !session.start_ui_done {
                self.edit(&identity, true, true, |session| {
                    session.start_ui_done = true
                });
                self.queue_started(id);
            }
        } else {
            self.core
                .starts
                .borrow_mut()
                .insert(id.to_string(), identity);
            self.present_starts(&[id.to_string()]);
        }
    }

    fn prepared_reader(&self, identity: &Identity) -> Option<Option<Reader>> {
        let prepared = self.core.prepared.borrow();
        let Some(lane) = prepared.get(&identity.id) else {
            return None;
        };
        let stored = lane.identity.clone();
        let reader = lane.reader.clone();
        drop(prepared);
        self.current(&stored, true, true).then_some(reader)
    }

    fn hold_reader(&self, id: &str) -> Option<Reader> {
        let hook = self.core.hooks.borrow().hold_reader.clone()?;
        hook(id)
    }

    fn current(&self, identity: &Identity, check_generation: bool, check_token: bool) -> bool {
        if !self.is_alive() {
            return false;
        }
        let sessions = self.core.sessions.borrow();
        let Some(session) = sessions.get(&identity.id) else {
            return false;
        };
        same(session, identity, check_generation, check_token)
    }

    fn feature_of(
        &self,
        identity: &Identity,
        check_generation: bool,
        check_token: bool,
    ) -> Option<Feature> {
        if !self.current(identity, check_generation, check_token) {
            return None;
        }
        let session = self.session(&identity.id)?;
        let hook = self.core.hooks.borrow().feature.clone()?;
        let feature = hook(&session.profile_id, &session.feature_id)?;
        self.current(identity, check_generation, check_token)
            .then_some(feature)
    }

    fn edit(
        &self,
        identity: &Identity,
        check_generation: bool,
        check_token: bool,
        edit: impl FnOnce(&mut TapSession),
    ) -> bool {
        if !self.current(identity, check_generation, check_token) {
            return false;
        }
        let mut sessions = self.core.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(&identity.id) else {
            return false;
        };
        if !same(session, identity, check_generation, check_token) {
            return false;
        }
        edit(session);
        true
    }

    fn current_probe(&self, identity: Identity) -> Rc<dyn Fn() -> bool> {
        let core = Rc::clone(&self.core);
        Rc::new(move || {
            if !core.alive.get() {
                return false;
            }
            let sessions = core.sessions.borrow();
            let Some(session) = sessions.get(&identity.id) else {
                return false;
            };
            same(session, &identity, true, false)
        })
    }

    fn call_sync(&self) {
        if let Some(sync) = self.hook_unit(|hooks| hooks.synchronize.clone()) {
            sync();
        }
    }

    fn schedule_start(&self, id: &str) {
        if let Some(schedule) = self.hook_text(|hooks| hooks.schedule_start.clone()) {
            schedule(id);
        }
    }

    fn schedule_end(&self, id: &str) {
        if let Some(schedule) = self.hook_text(|hooks| hooks.schedule_end.clone()) {
            schedule(id);
        }
    }

    fn finish_host(&self, id: &str, success: bool, message: &str, user_stop: bool) {
        if let Some(finish) = self.hook_finish() {
            finish(id, success, message, user_stop);
        }
    }

    fn hook_start(&self) -> Option<Rc<dyn Fn(&str, i32, i64, Reader) -> u64>> {
        self.core.hooks.borrow().start.clone()
    }

    fn hook_stop(&self) -> Option<Rc<dyn Fn(&str, u64)>> {
        self.core.hooks.borrow().stop.clone()
    }

    fn hook_finish(&self) -> Option<Rc<dyn Fn(&str, bool, &str, bool)>> {
        self.core.hooks.borrow().finish.clone()
    }

    fn hook_decorate(&self) -> Option<Rc<dyn Fn(Rc<dyn Fn() -> bool>)>> {
        self.core.hooks.borrow().decorate.clone()
    }

    fn hook_unit(&self, pick: impl FnOnce(&Hooks) -> Option<Rc<dyn Fn()>>) -> Option<Rc<dyn Fn()>> {
        pick(&self.core.hooks.borrow())
    }

    fn hook_bool(
        &self,
        pick: impl FnOnce(&Hooks) -> Option<Rc<dyn Fn() -> bool>>,
    ) -> Option<Rc<dyn Fn() -> bool>> {
        pick(&self.core.hooks.borrow())
    }

    fn hook_text(
        &self,
        pick: impl FnOnce(&Hooks) -> Option<Rc<dyn Fn(&str)>>,
    ) -> Option<Rc<dyn Fn(&str)>> {
        pick(&self.core.hooks.borrow())
    }

    fn hook_profile(
        &self,
        pick: impl FnOnce(&Hooks) -> Option<Rc<dyn Fn(&str) -> bool>>,
        profile: &str,
    ) -> bool {
        pick(&self.core.hooks.borrow()).is_some_and(|hook| hook(profile))
    }
}

impl Default for HoldTap {
    fn default() -> Self {
        Self::new()
    }
}

pub fn tap_virtual_key(feature: &Feature) -> Option<i32> {
    if feature.run_mode() != FeatureRunMode::Hold || !feature.workflow().loop_regions.is_empty() {
        return None;
    }
    let blocks = &feature.workflow().blocks;
    if blocks.len() != 1 {
        return None;
    }
    let Block::KeyPress(key) = &blocks[0] else {
        return None;
    };
    if !key.use_main_key
        || key.action != "Tap"
        || modifier_active(&key.ctrl_action)
        || modifier_active(&key.alt_action)
        || modifier_active(&key.shift_action)
    {
        return None;
    }
    i32::try_from(key.virtual_key).ok()
}

fn modifier_active(action: &str) -> bool {
    !action.is_empty() && action != "None"
}

fn wrap_reader(core: Rc<Core>, id: &str, context_epoch: u64, reader: Option<Reader>) -> Reader {
    let id = id.to_string();
    Rc::new(move || {
        let sessions = core.sessions.borrow();
        let Some(session) = sessions.get(&id) else {
            return false;
        };
        session.context_epoch == context_epoch
            && !session.context_stopped
            && reader.as_ref().is_some_and(|read| read())
    })
}

fn same(
    session: &TapSession,
    identity: &Identity,
    check_generation: bool,
    check_token: bool,
) -> bool {
    session.object_epoch == identity.object_epoch
        && session.profile_id == identity.owner
        && session.context_epoch == identity.context_epoch
        && session.engine_epoch == identity.engine_epoch
        && (!check_token || session.token == identity.token)
        && (!check_generation || session.generation == identity.generation)
}

fn policy_of(session: &TapSession) -> SessionRunPolicyInput {
    SessionRunPolicyInput {
        running_mode: FeatureRunMode::Hold,
        trigger_phase: TriggerSessionPhase::None,
        repeat_session: session.repeat_session,
        hold_run_active: session.hold_run_active,
        repeat_remaining: 0,
        engine_running: session.lane_active,
        lock_mouse_during_first_loop_count: 0,
        early_loop_mouse_lock_released: false,
        run_loop_number: 0,
        session_iteration: 0,
    }
}

impl Identity {
    fn from(session: &TapSession) -> Self {
        Self {
            id: session.feature_id.clone(),
            owner: session.profile_id.clone(),
            object_epoch: session.object_epoch,
            context_epoch: session.context_epoch,
            engine_epoch: session.engine_epoch,
            generation: session.generation,
            token: session.token,
        }
    }
}

pub struct HookSet {
    pub feature: Rc<dyn Fn(&str, &str) -> Option<Feature>>,
    pub hold_reader: Rc<dyn Fn(&str) -> Option<Reader>>,
    pub defer_foreground: Rc<dyn Fn() -> bool>,
    pub sync_context: Rc<dyn Fn()>,
    pub synchronize: Rc<dyn Fn()>,
    pub active_owner: Rc<dyn Fn(&str) -> bool>,
    pub displayed: Rc<dyn Fn(&str) -> bool>,
    pub log_details: Rc<dyn Fn(&str) -> bool>,
    pub select: Rc<dyn Fn()>,
    pub decorate: Rc<dyn Fn(Rc<dyn Fn() -> bool>)>,
    pub log_start: Rc<dyn Fn()>,
    pub persist: Rc<dyn Fn()>,
    pub refresh: Rc<dyn Fn()>,
    pub schedule_start: Rc<dyn Fn(&str)>,
    pub schedule_end: Rc<dyn Fn(&str)>,
    pub defer_stopped: Rc<dyn Fn() -> bool>,
    pub finish: Rc<dyn Fn(&str, bool, &str, bool)>,
    pub start: Rc<dyn Fn(&str, i32, i64, Reader) -> u64>,
    pub stop: Rc<dyn Fn(&str, u64)>,
}

impl HookSet {
    fn into_hooks(self) -> Hooks {
        Hooks {
            feature: Some(self.feature),
            hold_reader: Some(self.hold_reader),
            defer_foreground: Some(self.defer_foreground),
            sync_context: Some(self.sync_context),
            apply_policies: None,
            sync_interrupt: None,
            synchronize: Some(self.synchronize),
            active_owner: Some(self.active_owner),
            displayed: Some(self.displayed),
            log_details: Some(self.log_details),
            select: Some(self.select),
            decorate: Some(self.decorate),
            log_start: Some(self.log_start),
            persist: Some(self.persist),
            refresh: Some(self.refresh),
            schedule_start: Some(self.schedule_start),
            schedule_end: Some(self.schedule_end),
            defer_stopped: Some(self.defer_stopped),
            finish: Some(self.finish),
            start: Some(self.start),
            stop: Some(self.stop),
        }
    }
}

impl Hooks {
    fn empty() -> Self {
        Self {
            feature: None,
            hold_reader: None,
            defer_foreground: None,
            sync_context: None,
            apply_policies: None,
            sync_interrupt: None,
            synchronize: None,
            active_owner: None,
            displayed: None,
            log_details: None,
            select: None,
            decorate: None,
            log_start: None,
            persist: None,
            refresh: None,
            schedule_start: None,
            schedule_end: None,
            defer_stopped: None,
            finish: None,
            start: None,
            stop: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipbong_model::{Block, KeyPressBlock, Project};

    struct World {
        tap: HoldTap,
        projects: RefCell<BTreeMap<String, Project>>,
        epoch: Cell<u64>,
        held: RefCell<Rc<Cell<bool>>>,
        next_token: Cell<u64>,
        starts: Cell<i32>,
        finishes: Cell<i32>,
        selected: Cell<i32>,
        decorated: Cell<i32>,
        logs: Cell<i32>,
        refreshes: Cell<i32>,
        deferred: Cell<bool>,
        defer_stopped: Cell<bool>,
        fail_start: Cell<bool>,
        empty_reader: Cell<bool>,
        stopped: RefCell<Vec<u64>>,
        pending_start: RefCell<Vec<String>>,
        pending_end: RefCell<Vec<String>>,
        worker: RefCell<Option<Reader>>,
        prepare: RefCell<Option<Rc<dyn Fn()>>>,
        select_extra: RefCell<Option<Rc<dyn Fn()>>>,
        decorate_extra: RefCell<Option<Rc<dyn Fn()>>>,
        log_extra: RefCell<Option<Rc<dyn Fn()>>>,
        start_extra: RefCell<Option<Rc<dyn Fn()>>>,
        synchronize_extra: RefCell<Option<Rc<dyn Fn()>>>,
    }

    fn add_tap(project: &mut Project, id: &str, name: &str) {
        let index = project.add_feature_with_id(id, name);
        let feature = project.feature_at_mut(index).unwrap();
        feature.set_run_mode(FeatureRunMode::Hold);
        feature
            .workflow_mut()
            .blocks
            .push(Block::KeyPress(KeyPressBlock {
                virtual_key: i64::from(b'A'),
                action: "Tap".into(),
                use_main_key: true,
                ctrl_action: String::new(),
                alt_action: String::new(),
                shift_action: String::new(),
            }));
    }

    impl World {
        fn new() -> Rc<Self> {
            let mut active = Project::new();
            let mut background = Project::new();
            add_tap(&mut active, "run", "tap");
            add_tap(&mut background, "run", "background tap");
            let mut projects = BTreeMap::new();
            projects.insert("active".into(), active);
            projects.insert("background".into(), background);
            let world = Rc::new(Self {
                tap: HoldTap::new(),
                projects: RefCell::new(projects),
                epoch: Cell::new(0),
                held: RefCell::new(Rc::new(Cell::new(true))),
                next_token: Cell::new(0),
                starts: Cell::new(0),
                finishes: Cell::new(0),
                selected: Cell::new(0),
                decorated: Cell::new(0),
                logs: Cell::new(0),
                refreshes: Cell::new(0),
                deferred: Cell::new(false),
                defer_stopped: Cell::new(false),
                fail_start: Cell::new(false),
                empty_reader: Cell::new(false),
                stopped: RefCell::new(Vec::new()),
                pending_start: RefCell::new(Vec::new()),
                pending_end: RefCell::new(Vec::new()),
                worker: RefCell::new(None),
                prepare: RefCell::new(None),
                select_extra: RefCell::new(None),
                decorate_extra: RefCell::new(None),
                log_extra: RefCell::new(None),
                start_extra: RefCell::new(None),
                synchronize_extra: RefCell::new(None),
            });
            world.install();
            world
        }

        fn install(self: &Rc<Self>) {
            let world = Rc::clone(self);
            let feature_world = Rc::clone(self);
            let reader_world = Rc::clone(self);
            let defer_world = Rc::clone(self);
            let sync_world = Rc::clone(self);
            let synchronize_world = Rc::clone(self);
            let select_world = Rc::clone(self);
            let decorate_world = Rc::clone(self);
            let log_world = Rc::clone(self);
            let persist_world = Rc::clone(self);
            let refresh_world = Rc::clone(self);
            let schedule_start_world = Rc::clone(self);
            let schedule_end_world = Rc::clone(self);
            let defer_stopped_world = Rc::clone(self);
            let finish_world = Rc::clone(self);
            let start_world = Rc::clone(self);
            let stop_world = Rc::clone(self);
            world.tap.set_hooks(HookSet {
                feature: Rc::new(move |profile, id| {
                    feature_world
                        .projects
                        .borrow()
                        .get(profile)
                        .and_then(|project| project.feature_by_id(id).cloned())
                }),
                hold_reader: Rc::new(move |_| {
                    if reader_world.empty_reader.get() {
                        return None;
                    }
                    let held = Rc::clone(&reader_world.held.borrow());
                    Some(Rc::new(move || held.get()) as Reader)
                }),
                defer_foreground: Rc::new(move || defer_world.deferred.get()),
                sync_context: Rc::new(move || {
                    if let Some(prepare) = sync_world.prepare.borrow().clone() {
                        prepare();
                    }
                }),
                synchronize: Rc::new(move || {
                    if let Some(extra) = synchronize_world.synchronize_extra.borrow().clone() {
                        extra();
                    }
                }),
                active_owner: Rc::new(|profile| profile == "active"),
                displayed: Rc::new(|profile| profile == "active"),
                log_details: Rc::new(|_| true),
                select: Rc::new(move || {
                    select_world.selected.set(select_world.selected.get() + 1);
                    if let Some(extra) = select_world.select_extra.borrow().clone() {
                        extra();
                    }
                }),
                decorate: Rc::new(move |current| {
                    decorate_world
                        .decorated
                        .set(decorate_world.decorated.get() + 1);
                    if let Some(extra) = decorate_world.decorate_extra.borrow().clone() {
                        extra();
                    }
                    if current() {
                        decorate_world.selected.set(decorate_world.selected.get());
                    }
                }),
                log_start: Rc::new(move || {
                    log_world.logs.set(log_world.logs.get() + 1);
                    if let Some(extra) = log_world.log_extra.borrow().clone() {
                        extra();
                    }
                }),
                persist: Rc::new(move || {
                    persist_world.selected.set(persist_world.selected.get());
                }),
                refresh: Rc::new(move || {
                    refresh_world
                        .refreshes
                        .set(refresh_world.refreshes.get() + 1);
                }),
                schedule_start: Rc::new(move |id| {
                    schedule_start_world
                        .pending_start
                        .borrow_mut()
                        .push(id.to_string());
                }),
                schedule_end: Rc::new(move |id| {
                    schedule_end_world
                        .pending_end
                        .borrow_mut()
                        .push(id.to_string());
                }),
                defer_stopped: Rc::new(move || defer_stopped_world.defer_stopped.get()),
                finish: Rc::new(move |id, _, _, _| {
                    finish_world.finishes.set(finish_world.finishes.get() + 1);
                    finish_world.tap.core.sessions.borrow_mut().remove(id);
                }),
                start: Rc::new(move |_, _, _, reader| {
                    start_world.starts.set(start_world.starts.get() + 1);
                    *start_world.worker.borrow_mut() = Some(reader);
                    let token = if start_world.fail_start.get() {
                        0
                    } else {
                        let token = start_world.next_token.get() + 1;
                        start_world.next_token.set(token);
                        token
                    };
                    if let Some(extra) = start_world.start_extra.borrow().clone() {
                        extra();
                    }
                    token
                }),
                stop: Rc::new(move |_, token| stop_world.stopped.borrow_mut().push(token)),
            });
        }

        fn make(self: &Rc<Self>, profile: &str) {
            self.tap.core.sessions.borrow_mut().remove("run");
            let epoch = self.epoch.get() + 1;
            self.epoch.set(epoch);
            self.tap.insert_session(TapSession {
                feature_id: "run".into(),
                profile_id: profile.into(),
                object_epoch: epoch,
                context_epoch: epoch,
                engine_epoch: 0,
                generation: 0,
                token: 0,
                lane_active: false,
                hold_run_active: true,
                repeat_session: true,
                user_stop: false,
                awaiting_roi: false,
                fast_path: true,
                hotkey_launched: true,
                start_ui_done: false,
                context_stopped: false,
            });
        }

        fn launch(self: &Rc<Self>) {
            self.tap.launch("run", i32::from(b'A'));
        }

        fn find(&self) -> Option<TapSession> {
            self.tap.session("run")
        }
    }

    fn check(condition: bool, label: &str) {
        assert!(condition, "Hold tap session FAILED: {label}");
    }

    #[test]
    fn a_hold_tap_keeps_its_copied_binding_and_a_late_finish_cannot_replace_it() {
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let first = world.find().unwrap().token;
            let old = world.find().unwrap().context_epoch;
            world.make("active");
            world.launch();
            let second = world.find().unwrap().token;
            world.tap.finished("run", first, true, "late");
            let session = world.find().unwrap();
            check(
                first != second
                    && world.finishes.get() == 0
                    && session.lane_active
                    && session.context_epoch != old,
                "old completion cannot finish same-ID replacement",
            );
            world.held.borrow().set(false);
            world.tap.finished("run", second, true, "done");
            check(
                world.find().is_none() && world.finishes.get() == 1,
                "owned release finishes once",
            );
            world.tap.finished("run", second, true, "duplicate");
            check(world.finishes.get() == 1, "duplicate completion");
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let first = world.find().unwrap().token;
            *world.held.borrow_mut() = Rc::new(Cell::new(false));
            world.tap.finished("run", first, true, "iteration");
            let session = world.find();
            check(
                session.is_some() && world.starts.get() == 2 && session.unwrap().token != first,
                "frozen binding continuation",
            );
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.selected.get() == 1 && world.logs.get() == 1,
                "one session start survives lane relaunch",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.empty_reader.set(true);
            world.launch();
            let worker = world.worker.borrow().clone().unwrap();
            check(
                !worker(),
                "empty binding fails closed without bad_function_call",
            );
            let token = world.find().unwrap().token;
            world.tap.finished("run", token, true, "");
            check(world.finishes.get() == 1, "empty reader terminal");
        }
        {
            let world = World::new();
            world.make("active");
            world
                .tap
                .update_session("run", |session| session.awaiting_roi = true);
            world.launch();
            check(world.starts.get() == 0, "ROI gate");
            world
                .tap
                .update_session("run", |session| session.awaiting_roi = false);
            world.deferred.set(true);
            world.launch();
            check(world.starts.get() == 0, "foreground defer");
            *world.held.borrow_mut() = Rc::new(Cell::new(false));
            world.deferred.set(false);
            world.launch();
            world.launch();
            let worker = world.worker.borrow().clone().unwrap();
            check(
                world.starts.get() == 1 && worker(),
                "duplicate launch / prepared binding survives foreground defer",
            );
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.selected.get() == 1 && world.decorated.get() == 1 && world.logs.get() == 1,
                "normal deferred UI",
            );
        }
        {
            let world = World::new();
            world.make("background");
            world.launch();
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.selected.get() == 0 && world.decorated.get() == 0 && world.logs.get() == 1,
                "background collision never selects active same ID",
            );
        }
        {
            let world = World::new();
            world.make("active");
            let replacement = Rc::clone(&world);
            world
                .prepare
                .replace(Some(Rc::new(move || replacement.make("active"))));
            world.launch();
            check(
                world.starts.get() == 0 && !world.find().unwrap().lane_active,
                "prepare replacement",
            );
        }
        {
            let world = World::new();
            world.make("active");
            let replacement = Rc::clone(&world);
            world
                .start_extra
                .replace(Some(Rc::new(move || replacement.make("active"))));
            world.launch();
            check(
                *world.stopped.borrow() == vec![1]
                    && !world.find().unwrap().lane_active
                    && world.pending_start.borrow().is_empty(),
                "start replacement stops only orphaned token",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.fail_start.set(true);
            world.launch();
            check(
                world.find().is_none()
                    && world.finishes.get() == 1
                    && world.pending_start.borrow().is_empty(),
                "failed backend start cleanup",
            );
        }
        {
            let world = World::new();
            world.make("active");
            let destruction = Rc::clone(&world);
            world.start_extra.replace(Some(Rc::new(move || {
                destruction.tap.mark_destroyed();
            })));
            world.launch();
            check(
                !world.tap.is_alive()
                    && *world.stopped.borrow() == vec![1]
                    && world.pending_start.borrow().is_empty(),
                "controller deletion inside backend start stops returned token safely",
            );
        }
        {
            let world = World::new();
            world.make("active");
            let replacement = Rc::clone(&world);
            world
                .synchronize_extra
                .replace(Some(Rc::new(move || replacement.make("active"))));
            world.launch();
            check(
                !world.find().unwrap().lane_active && world.pending_start.borrow().is_empty(),
                "worker-state callback replacement cannot publish successor UI",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let replacement = Rc::clone(&world);
            world
                .select_extra
                .replace(Some(Rc::new(move || replacement.make("active"))));
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.decorated.get() == 0 && world.logs.get() == 0,
                "selection callback replaces run",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let replacement = Rc::clone(&world);
            world
                .decorate_extra
                .replace(Some(Rc::new(move || replacement.make("active"))));
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.logs.get() == 0 && world.decorated.get() == 1,
                "decoration replacement suppresses stale log",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let destruction = Rc::clone(&world);
            world.log_extra.replace(Some(Rc::new(move || {
                destruction.tap.mark_destroyed();
            })));
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                !world.tap.is_alive() && world.logs.get() == 1 && world.refreshes.get() == 0,
                "controller deletion during UI publication",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world
                .tap
                .update_session("run", |session| session.hold_run_active = false);
            world.tap.remember_end("run");
            world
                .tap
                .update_session("run", |session| session.generation += 1);
            world.tap.finish_pending("run");
            check(
                world.find().is_some() && world.finishes.get() == 0,
                "same-context generation protects pending end",
            );
            world.tap.remember_end("run");
            world.tap.update_session("run", |session| {
                session.lane_active = true;
                session.token = 88;
            });
            world.tap.finish_pending("run");
            check(
                world.find().is_some() && world.finishes.get() == 0,
                "new lane protects pending end",
            );
            world.tap.update_session("run", |session| {
                session.lane_active = false;
                session.token = 0;
            });
            world.tap.remember_end("run");
            world.tap.finish_pending("run");
            check(
                world.find().is_none() && world.finishes.get() == 1,
                "owned pending end",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            let token = world.find().unwrap().token;
            world.tap.update_session("run", |session| {
                session.user_stop = true;
                session.hold_run_active = false;
                session.generation += 1;
            });
            world.defer_stopped.set(true);
            world.tap.finished("run", token, true, "");
            check(
                world.find().is_some() && *world.pending_end.borrow() == vec!["run".to_string()],
                "own user stop completion accepts generation change",
            );
            world.tap.remember_end("run");
            world.make("active");
            world.tap.finish_pending("run");
            check(
                world.find().is_some() && world.finishes.get() == 0,
                "pending end context replacement",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.launch();
            world.make("active");
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.selected.get() == 0 && world.logs.get() == 0 && world.decorated.get() == 0,
                "pending UI owner replacement",
            );
        }
        {
            let world = World::new();
            world.make("active");
            world.tap.update_session("run", |session| {
                session.fast_path = false;
                session.engine_epoch = 1;
            });
            world.tap.queue_started("run");
            world
                .tap
                .update_session("run", |session| session.generation += 1);
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(
                world.selected.get() == 0 && world.logs.get() == 0,
                "nonfast Hold UI generation identity",
            );
            world.tap.queue_started("run");
            let pending = world.pending_start.borrow().clone();
            world.tap.present_starts(&pending);
            check(world.logs.get() == 1, "nonfast Hold owned UI");
        }
    }
}
