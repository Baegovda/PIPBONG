//! Toggle and hold hotkey dispatch. The host still owns the real hook, the
//! foreground read, and the workflow worker. This decides whether the same
//! document may start, whether a remembered hold is still valid, and which
//! session a release is allowed to stop.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use pipbong_model::Project;
use pipbong_policy::{is_mouse_virtual_key, FeatureRunMode};

pub const KEYBOARD_HOOK_WARNING: &str = "키보드 단축키를 등록하지 못했습니다. 백업 방식으로 다시 시도합니다. 계속 안 되면 관리자 권한으로 실행하거나 보안 프로그램 예외를 확인하세요.";
pub const MOUSE_HOOK_WARNING: &str =
    "마우스 단축키를 등록하지 못했습니다. 마우스 단축키가 동작하지 않을 수 있습니다.";

pub fn registration_failure(name: &str) -> String {
    format!("단축키 등록 실패 ({name}) — 다른 프로그램이 사용 중이거나 권한이 부족할 수 있습니다.")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyBlock {
    None,
    Unavailable,
    Editor,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyGate {
    pub unavailable: bool,
    pub editor: bool,
    pub target_required: bool,
    pub profile_matches: bool,
    pub background_allowed: bool,
    pub own_window: bool,
}

impl Default for HotkeyGate {
    fn default() -> Self {
        Self {
            unavailable: true,
            editor: false,
            target_required: false,
            profile_matches: true,
            background_allowed: false,
            own_window: false,
        }
    }
}

pub fn hotkey_block(gate: &HotkeyGate) -> HotkeyBlock {
    if gate.unavailable {
        return HotkeyBlock::Unavailable;
    }
    if gate.editor {
        return HotkeyBlock::Editor;
    }
    if gate.target_required && !gate.profile_matches && !gate.background_allowed {
        return HotkeyBlock::Target;
    }
    if gate.own_window {
        HotkeyBlock::Target
    } else {
        HotkeyBlock::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTicket {
    pub token: u64,
    pub owner: String,
    pub generation: u64,
}

impl Default for DocumentTicket {
    fn default() -> Self {
        Self {
            token: 0,
            owner: String::new(),
            generation: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldSession {
    pub running_mode: FeatureRunMode,
    pub hold_run_active: bool,
    pub hold_key_tap_lane_active: bool,
    pub repeat_session: bool,
    pub hold_repeat_generation: u64,
    pub user_stop_requested: bool,
    pub has_engine: bool,
    pub engine_running: bool,
    pub context_epoch: u64,
    pub object_epoch: u64,
    pub engine_epoch: u64,
    pub profile_id: String,
}

impl Default for HoldSession {
    fn default() -> Self {
        Self {
            running_mode: FeatureRunMode::RepeatCount,
            hold_run_active: false,
            hold_key_tap_lane_active: false,
            repeat_session: false,
            hold_repeat_generation: 0,
            user_stop_requested: false,
            has_engine: false,
            engine_running: false,
            context_epoch: 1,
            object_epoch: 1,
            engine_epoch: 0,
            profile_id: "owner".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationReport {
    pub keyboard_hook: bool,
    pub mouse_hook: bool,
    pub failed_names: Vec<String>,
}

#[derive(Clone, Copy)]
struct FeatureView {
    enabled: bool,
    run_mode: FeatureRunMode,
}

struct Snapshot {
    object_epoch: u64,
    context_epoch: u64,
    engine_epoch: u64,
    has_engine: bool,
    profile_id: String,
    generation: u64,
}

struct State {
    alive: bool,
    ticket: DocumentTicket,
    projects: BTreeMap<u64, Project>,
    gate: HotkeyGate,
    running: bool,
    hold_blocked: bool,
    session_visible: bool,
    session: HoldSession,
    pending: BTreeMap<String, DocumentTicket>,
    depth: i32,
    drains: i32,
    starts: i32,
    stops: i32,
    queued: i32,
    canceled: i32,
    finished: i32,
    released: i32,
    lanes: i32,
    repeats: i32,
    denied: HotkeyBlock,
    warnings: i32,
    errors: i32,
    pruned: i32,
    logs: Vec<(bool, String)>,
}

struct Hooks {
    foreground: Option<Rc<dyn Fn(&HotkeyDispatch)>>,
    release: Option<Rc<dyn Fn(&HotkeyDispatch)>>,
    register: Option<Rc<dyn Fn(&HotkeyDispatch) -> RegistrationReport>>,
}

pub struct HotkeyDispatch {
    state: RefCell<State>,
    hooks: RefCell<Hooks>,
}

struct Burst<'a> {
    dispatch: &'a HotkeyDispatch,
}

impl Drop for Burst<'_> {
    fn drop(&mut self) {
        if !self.dispatch.is_alive() {
            return;
        }
        let mut state = self.dispatch.state.borrow_mut();
        state.depth -= 1;
        state.drains += 1;
    }
}

impl HotkeyDispatch {
    pub fn new() -> Self {
        Self {
            state: RefCell::new(State {
                alive: true,
                ticket: DocumentTicket {
                    token: 1,
                    owner: "owner".to_string(),
                    generation: 1,
                },
                projects: BTreeMap::new(),
                gate: HotkeyGate {
                    unavailable: false,
                    ..HotkeyGate::default()
                },
                running: false,
                hold_blocked: false,
                session_visible: false,
                session: HoldSession::default(),
                pending: BTreeMap::new(),
                depth: 0,
                drains: 0,
                starts: 0,
                stops: 0,
                queued: 0,
                canceled: 0,
                finished: 0,
                released: 0,
                lanes: 0,
                repeats: 0,
                denied: HotkeyBlock::None,
                warnings: 0,
                errors: 0,
                pruned: 0,
                logs: Vec::new(),
            }),
            hooks: RefCell::new(Hooks {
                foreground: None,
                release: None,
                register: None,
            }),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.state.borrow().alive
    }

    pub fn retire(&self) {
        self.state.borrow_mut().alive = false;
    }

    pub fn insert_project(&self, token: u64, project: Project) {
        self.state.borrow_mut().projects.insert(token, project);
    }

    pub fn with_project_mut(&self, token: u64, update: impl FnOnce(&mut Project)) {
        let mut state = self.state.borrow_mut();
        if let Some(project) = state.projects.get_mut(&token) {
            update(project);
        }
    }

    pub fn set_ticket(&self, ticket: DocumentTicket) {
        self.state.borrow_mut().ticket = ticket;
    }

    pub fn ticket(&self) -> DocumentTicket {
        self.state.borrow().ticket.clone()
    }

    pub fn set_gate(&self, gate: HotkeyGate) {
        self.state.borrow_mut().gate = gate;
    }

    pub fn set_running(&self, running: bool) {
        self.state.borrow_mut().running = running;
    }

    pub fn set_hold_blocked(&self, blocked: bool) {
        self.state.borrow_mut().hold_blocked = blocked;
    }

    pub fn set_session_visible(&self, visible: bool) {
        self.state.borrow_mut().session_visible = visible;
    }

    pub fn session(&self) -> HoldSession {
        self.state.borrow().session.clone()
    }

    pub fn update_session(&self, update: impl FnOnce(&mut HoldSession)) {
        update(&mut self.state.borrow_mut().session);
    }

    pub fn set_foreground_hook(&self, hook: impl Fn(&HotkeyDispatch) + 'static) {
        self.hooks.borrow_mut().foreground = Some(Rc::new(hook));
    }

    pub fn clear_foreground_hook(&self) {
        self.hooks.borrow_mut().foreground = None;
    }

    pub fn set_release_hook(&self, hook: impl Fn(&HotkeyDispatch) + 'static) {
        self.hooks.borrow_mut().release = Some(Rc::new(hook));
    }

    pub fn set_register_hook(
        &self,
        hook: impl Fn(&HotkeyDispatch) -> RegistrationReport + 'static,
    ) {
        self.hooks.borrow_mut().register = Some(Rc::new(hook));
    }

    pub fn starts(&self) -> i32 {
        self.state.borrow().starts
    }
    pub fn stops(&self) -> i32 {
        self.state.borrow().stops
    }
    pub fn queued(&self) -> i32 {
        self.state.borrow().queued
    }
    pub fn canceled(&self) -> i32 {
        self.state.borrow().canceled
    }
    pub fn finished(&self) -> i32 {
        self.state.borrow().finished
    }
    pub fn released(&self) -> i32 {
        self.state.borrow().released
    }
    pub fn lanes(&self) -> i32 {
        self.state.borrow().lanes
    }
    pub fn repeats(&self) -> i32 {
        self.state.borrow().repeats
    }
    pub fn depth(&self) -> i32 {
        self.state.borrow().depth
    }
    pub fn drains(&self) -> i32 {
        self.state.borrow().drains
    }
    pub fn denied(&self) -> HotkeyBlock {
        self.state.borrow().denied
    }
    pub fn warnings(&self) -> i32 {
        self.state.borrow().warnings
    }
    pub fn errors(&self) -> i32 {
        self.state.borrow().errors
    }
    pub fn pruned(&self) -> i32 {
        self.state.borrow().pruned
    }
    pub fn logs(&self) -> Vec<(bool, String)> {
        self.state.borrow().logs.clone()
    }

    pub fn triggered(&self, id: &str) {
        if !self.is_alive() {
            return;
        }
        let source = self.ticket();
        let Some(selected) = self.feature(source.token, id) else {
            return;
        };
        if !selected.enabled {
            return;
        }
        let denied = hotkey_block(&self.gate());
        if !self.is_alive() {
            return;
        }
        if denied != HotkeyBlock::None {
            self.note_blocked(denied);
            return;
        }
        if !self.same(&source) {
            return;
        }
        let Some(selected) = self.feature(source.token, id) else {
            return;
        };
        if !selected.enabled || selected.run_mode == FeatureRunMode::Hold {
            return;
        }
        if self.state.borrow().running {
            self.state.borrow_mut().stops += 1;
            return;
        }
        self.call_foreground();
        if !self.is_alive() || !self.same(&source) {
            return;
        }
        let current = self.ticket();
        let Some(selected) = self.feature(current.token, id) else {
            return;
        };
        if !selected.enabled || selected.run_mode == FeatureRunMode::Hold {
            return;
        }
        let denied = hotkey_block(&self.gate());
        if !self.is_alive() || !self.same(&source) {
            return;
        }
        if denied != HotkeyBlock::None {
            self.note_blocked(denied);
            return;
        }
        self.state.borrow_mut().starts += 1;
    }

    pub fn hold_started(&self, id: &str) {
        let _burst = self.begin_burst();
        if !self.is_alive() {
            return;
        }
        let source = self.ticket();
        let Some(selected) = self.feature(source.token, id) else {
            return;
        };
        if !selected.enabled {
            return;
        }
        let denied = hotkey_block(&self.gate());
        if !self.is_alive() {
            return;
        }
        if denied != HotkeyBlock::None {
            self.note_blocked(denied);
            return;
        }
        if !self.same(&source) {
            return;
        }
        let Some(selected) = self.feature(source.token, id) else {
            return;
        };
        if !selected.enabled || selected.run_mode != FeatureRunMode::Hold {
            return;
        }
        let visible = self.state.borrow().session_visible;
        if visible {
            let restart = {
                let state = self.state.borrow();
                state.session.hold_run_active
                    && !state.session.hold_key_tap_lane_active
                    && (!state.session.has_engine || !state.session.engine_running)
            };
            if self.state.borrow().session.hold_run_active {
                if restart {
                    let mut state = self.state.borrow_mut();
                    state.session.repeat_session = true;
                    state.repeats += 1;
                }
                return;
            }
            if self.state.borrow().hold_blocked {
                return;
            }
            self.state.borrow_mut().session_visible = false;
            if !self.is_alive() {
                return;
            }
        }
        if !self.same(&source) {
            return;
        }
        let mut state = self.state.borrow_mut();
        state.pending.insert(id.to_string(), source);
        state.queued += 1;
    }

    pub fn hold_ended(&self, id: &str) {
        let _burst = self.begin_burst();
        if !self.is_alive() {
            return;
        }
        self.state.borrow_mut().pending.remove(id);
        self.state.borrow_mut().canceled += 1;
        if !self.is_alive() {
            return;
        }
        if !self.session_is_hold() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.session.hold_repeat_generation =
                state.session.hold_repeat_generation.wrapping_add(1);
            if !state.session.hold_run_active {
                return;
            }
            state.session.hold_run_active = false;
            state.session.repeat_session = false;
        }
        let snapshot = self.snapshot();
        self.call_release();
        if !self.is_alive() || !self.session_matches(&snapshot) {
            return;
        }
        if self.state.borrow().session.hold_key_tap_lane_active {
            let mut state = self.state.borrow_mut();
            state.session.user_stop_requested = true;
            state.lanes += 1;
            return;
        }
        let engine_running = {
            let state = self.state.borrow();
            state.session.has_engine && state.session.engine_running
        };
        if engine_running {
            let mut state = self.state.borrow_mut();
            state.session.user_stop_requested = true;
            state.session.engine_running = false;
            return;
        }
        let mut state = self.state.borrow_mut();
        state.session.user_stop_requested = false;
        state.finished += 1;
    }

    pub fn sync(&self) {
        if !self.is_alive() {
            return;
        }
        let source = self.ticket();
        if source.token == 0 || self.hooks.borrow().register.is_none() {
            return;
        }
        let (keyboard, mouse) = self.hotkey_kinds(source.token);
        let report = self.call_register();
        if !self.is_alive() || !self.same(&source) {
            return;
        }
        if !report.keyboard_hook && keyboard {
            self.log(KEYBOARD_HOOK_WARNING, false);
        }
        if !self.is_alive() {
            return;
        }
        if !report.mouse_hook && mouse {
            self.log(MOUSE_HOOK_WARNING, false);
        }
        for name in &report.failed_names {
            if !self.is_alive() {
                return;
            }
            self.log(&registration_failure(name), true);
        }
        if self.is_alive() && self.same(&source) {
            self.state.borrow_mut().pruned += 1;
        }
    }

    pub fn accept_queued_start(&self, id: &str) -> bool {
        let Some(saved) = self.state.borrow_mut().pending.remove(id) else {
            return false;
        };
        if saved != self.ticket() {
            return false;
        }
        let Some(selected) = self.feature(saved.token, id) else {
            return false;
        };
        if !selected.enabled || selected.run_mode != FeatureRunMode::Hold {
            return false;
        }
        let denied = hotkey_block(&self.gate());
        if !self.is_alive() || self.ticket() != saved {
            return false;
        }
        if denied != HotkeyBlock::None {
            self.note_blocked(denied);
            return false;
        }
        true
    }

    pub fn visible_queued_starts(&self) -> Vec<String> {
        if !self.is_alive() {
            return Vec::new();
        }
        let current = self.ticket();
        let pending: Vec<(String, DocumentTicket)> = self
            .state
            .borrow()
            .pending
            .iter()
            .map(|(id, ticket)| (id.clone(), ticket.clone()))
            .collect();
        let mut result = Vec::new();
        for (id, ticket) in pending {
            if ticket != current {
                continue;
            }
            let Some(feature) = self.feature(current.token, &id) else {
                continue;
            };
            if feature.enabled && feature.run_mode == FeatureRunMode::Hold {
                result.push(id);
            }
        }
        result
    }

    fn begin_burst(&self) -> Burst<'_> {
        self.state.borrow_mut().depth += 1;
        Burst { dispatch: self }
    }

    fn gate(&self) -> HotkeyGate {
        self.state.borrow().gate
    }

    fn same(&self, source: &DocumentTicket) -> bool {
        &self.state.borrow().ticket == source
    }

    fn feature(&self, token: u64, id: &str) -> Option<FeatureView> {
        let state = self.state.borrow();
        let project = state.projects.get(&token)?;
        let feature = project.feature_by_id(id)?;
        Some(FeatureView {
            enabled: feature.enabled(),
            run_mode: feature.run_mode(),
        })
    }

    fn note_blocked(&self, denied: HotkeyBlock) {
        self.state.borrow_mut().denied = denied;
    }

    fn session_is_hold(&self) -> bool {
        let state = self.state.borrow();
        state.session_visible && state.session.running_mode == FeatureRunMode::Hold
    }

    fn snapshot(&self) -> Snapshot {
        let state = self.state.borrow();
        Snapshot {
            object_epoch: state.session.object_epoch,
            context_epoch: state.session.context_epoch,
            engine_epoch: state.session.engine_epoch,
            has_engine: state.session.has_engine,
            profile_id: state.session.profile_id.clone(),
            generation: state.session.hold_repeat_generation,
        }
    }

    fn session_matches(&self, snapshot: &Snapshot) -> bool {
        let state = self.state.borrow();
        state.session_visible
            && state.session.object_epoch == snapshot.object_epoch
            && state.session.running_mode == FeatureRunMode::Hold
            && state.session.context_epoch == snapshot.context_epoch
            && state.session.engine_epoch == snapshot.engine_epoch
            && state.session.has_engine == snapshot.has_engine
            && state.session.profile_id == snapshot.profile_id
            && state.session.hold_repeat_generation == snapshot.generation
            && !state.session.hold_run_active
    }

    fn hotkey_kinds(&self, token: u64) -> (bool, bool) {
        let state = self.state.borrow();
        let Some(project) = state.projects.get(&token) else {
            return (false, false);
        };
        let mut keyboard = false;
        let mut mouse = false;
        for index in 0..project.feature_count() {
            let Some(feature) = project.feature_at(index) else {
                continue;
            };
            let vk = feature.hotkey_virtual_key();
            if vk == 0 {
                continue;
            }
            if is_mouse_virtual_key(vk as i32) {
                mouse = true;
            } else {
                keyboard = true;
            }
        }
        (keyboard, mouse)
    }

    fn call_foreground(&self) {
        let hook = self.hooks.borrow().foreground.clone();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    fn call_release(&self) {
        self.state.borrow_mut().released += 1;
        let hook = self.hooks.borrow().release.clone();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    fn call_register(&self) -> RegistrationReport {
        let hook = self.hooks.borrow().register.clone();
        if let Some(hook) = hook {
            hook(self)
        } else {
            RegistrationReport {
                keyboard_hook: true,
                mouse_hook: true,
                failed_names: Vec::new(),
            }
        }
    }

    fn log(&self, text: &str, error: bool) {
        let mut state = self.state.borrow_mut();
        if error {
            state.errors += 1;
        } else {
            state.warnings += 1;
        }
        state.logs.push((error, text.to_string()));
    }
}

impl Default for HotkeyDispatch {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_with(id: &str, name: &str) -> Project {
        let mut project = Project::new();
        project.add_feature_with_id(id, name);
        project
    }

    #[test]
    fn a_toggle_stays_on_its_document_and_a_hold_release_stops_only_that_session() {
        let dispatch = HotkeyDispatch::new();
        dispatch.insert_project(1, project_with("same", "first"));
        dispatch.insert_project(2, project_with("same", "second"));
        dispatch.triggered("missing");
        dispatch.with_project_mut(1, |project| {
            project.feature_at_mut(0).unwrap().set_enabled(false);
        });
        dispatch.triggered("same");
        dispatch.with_project_mut(1, |project| {
            project.feature_at_mut(0).unwrap().set_enabled(true);
        });
        assert_eq!(dispatch.starts(), 0, "missing or disabled");

        dispatch.triggered("same");
        dispatch.set_running(true);
        dispatch.triggered("same");
        dispatch.set_running(false);
        assert_eq!(dispatch.starts(), 1);
        assert_eq!(dispatch.stops(), 1, "toggle start and stop");

        dispatch.set_gate(HotkeyGate {
            unavailable: false,
            editor: true,
            ..HotkeyGate::default()
        });
        dispatch.triggered("same");
        assert_eq!(dispatch.denied(), HotkeyBlock::Editor);
        assert_eq!(dispatch.starts(), 1, "editor feedback");

        dispatch.set_gate(HotkeyGate {
            unavailable: false,
            target_required: true,
            profile_matches: false,
            ..HotkeyGate::default()
        });
        dispatch.triggered("same");
        assert_eq!(dispatch.denied(), HotkeyBlock::Target);
        assert_eq!(dispatch.starts(), 1, "target mismatch");

        dispatch.set_gate(HotkeyGate {
            unavailable: false,
            target_required: true,
            profile_matches: false,
            background_allowed: true,
            ..HotkeyGate::default()
        });
        dispatch.triggered("same");
        dispatch.set_gate(HotkeyGate {
            unavailable: false,
            target_required: true,
            profile_matches: false,
            background_allowed: true,
            own_window: true,
            ..HotkeyGate::default()
        });
        dispatch.triggered("same");
        assert_eq!(dispatch.starts(), 2, "background still rejects own window");

        dispatch.set_gate(HotkeyGate {
            unavailable: false,
            ..HotkeyGate::default()
        });
        dispatch.set_foreground_hook(|dispatch| {
            dispatch.set_ticket(DocumentTicket {
                token: 2,
                owner: "other".to_string(),
                generation: 2,
            });
        });
        dispatch.triggered("same");
        assert_eq!(dispatch.starts(), 2, "replaced document is not started");

        dispatch.set_ticket(DocumentTicket {
            token: 1,
            owner: "owner".to_string(),
            generation: 1,
        });
        dispatch.set_foreground_hook(|dispatch| {
            let mut ticket = dispatch.ticket();
            ticket.generation += 1;
            dispatch.set_ticket(ticket);
        });
        dispatch.triggered("same");
        assert_eq!(dispatch.starts(), 2, "same feature with a new generation");

        dispatch.clear_foreground_hook();
        dispatch.set_ticket(DocumentTicket {
            token: 1,
            owner: "owner".to_string(),
            generation: 1,
        });
        dispatch.with_project_mut(1, |project| {
            project
                .feature_at_mut(0)
                .unwrap()
                .set_run_mode(FeatureRunMode::Hold);
        });
        dispatch.triggered("same");
        dispatch.hold_started("same");
        assert_eq!(dispatch.visible_queued_starts(), vec!["same".to_string()]);
        assert_eq!(dispatch.visible_queued_starts(), vec!["same".to_string()]);
        assert_eq!(dispatch.starts(), 2);
        assert_eq!(dispatch.queued(), 1);
        assert_eq!(dispatch.depth(), 0);
        assert!(dispatch.accept_queued_start("same"));
        assert!(!dispatch.accept_queued_start("same"));

        dispatch.hold_started("same");
        let mut ticket = dispatch.ticket();
        ticket.generation += 1;
        dispatch.set_ticket(ticket);
        assert!(dispatch.visible_queued_starts().is_empty());
        assert!(!dispatch.accept_queued_start("same"));

        dispatch.hold_started("same");
        dispatch.hold_ended("same");
        assert!(!dispatch.accept_queued_start("same"));
        assert_eq!(dispatch.canceled(), 1, "release cancels the pending start");

        dispatch.set_session_visible(true);
        dispatch.update_session(|session| {
            session.running_mode = FeatureRunMode::Hold;
            session.hold_run_active = true;
        });
        dispatch.hold_started("same");
        assert_eq!(dispatch.repeats(), 1);
        assert!(dispatch.session().repeat_session, "idle hold restarts");

        dispatch.update_session(|session| session.hold_run_active = false);
        dispatch.set_hold_blocked(true);
        let before = dispatch.queued();
        dispatch.hold_started("same");
        assert_eq!(dispatch.queued(), before, "a blocked hold does not queue");

        dispatch.set_hold_blocked(false);
        dispatch.update_session(|session| {
            session.hold_run_active = true;
            session.hold_key_tap_lane_active = true;
        });
        dispatch.set_session_visible(true);
        dispatch.hold_ended("same");
        let session = dispatch.session();
        assert_eq!(dispatch.lanes(), 1);
        assert!(session.user_stop_requested);
        assert!(!session.hold_run_active);
        assert!(!session.repeat_session, "lane release");

        dispatch.update_session(|session| {
            session.hold_key_tap_lane_active = false;
            session.hold_run_active = true;
            session.user_stop_requested = false;
        });
        dispatch.hold_ended("same");
        assert_eq!(dispatch.finished(), 1);
        assert_eq!(dispatch.released(), 2);
        assert!(
            !dispatch.session().user_stop_requested,
            "idle release schedules finish"
        );

        dispatch.update_session(|session| session.hold_run_active = true);
        dispatch.set_release_hook(|dispatch| {
            dispatch.update_session(|session| {
                session.context_epoch += 1;
                session.hold_run_active = true;
            });
        });
        dispatch.hold_ended("same");
        assert_eq!(dispatch.finished(), 1);
        assert!(
            dispatch.session().hold_run_active,
            "replaced context stays running"
        );

        dispatch.set_release_hook(|_| {});
        dispatch.update_session(|session| {
            session.hold_run_active = true;
            session.has_engine = true;
            session.engine_running = true;
            session.engine_epoch = 1;
            session.context_epoch = 1;
        });
        dispatch.hold_ended("same");
        assert!(dispatch.session().user_stop_requested);
        assert!(!dispatch.session().engine_running);
        assert_eq!(dispatch.finished(), 1);
        assert_eq!(dispatch.depth(), 0);
        assert!(dispatch.drains() > 0, "a running worker is stopped");

        dispatch.with_project_mut(1, |project| {
            project
                .feature_at_mut(0)
                .unwrap()
                .set_hotkey(i64::from(b'A'), false, false, false);
            let index = project.add_feature_with_id("mouse", "mouse");
            project
                .feature_at_mut(index)
                .unwrap()
                .set_hotkey(0x05, false, false, false);
        });
        dispatch.set_register_hook(|_| RegistrationReport {
            keyboard_hook: false,
            mouse_hook: false,
            failed_names: vec!["first".to_string()],
        });
        dispatch.sync();
        assert_eq!(dispatch.warnings(), 2);
        assert_eq!(dispatch.errors(), 1);
        assert_eq!(dispatch.pruned(), 1);
        let logs = dispatch.logs();
        assert_eq!(logs[0], (false, KEYBOARD_HOOK_WARNING.to_string()));
        assert_eq!(logs[1], (false, MOUSE_HOOK_WARNING.to_string()));
        assert_eq!(logs[2], (true, registration_failure("first")));

        dispatch.set_register_hook(|dispatch| {
            let mut ticket = dispatch.ticket();
            ticket.generation += 1;
            dispatch.set_ticket(ticket);
            RegistrationReport {
                keyboard_hook: false,
                mouse_hook: false,
                failed_names: vec!["stale".to_string()],
            }
        });
        dispatch.sync();
        assert_eq!(dispatch.warnings(), 2);
        assert_eq!(dispatch.errors(), 1);
        assert_eq!(dispatch.pruned(), 1, "a changed document does not log");

        dispatch.with_project_mut(1, |project| {
            project
                .feature_at_mut(0)
                .unwrap()
                .set_run_mode(FeatureRunMode::RepeatCount);
        });
        dispatch.set_ticket(DocumentTicket {
            token: 1,
            owner: "owner".to_string(),
            generation: dispatch.ticket().generation,
        });
        dispatch.set_foreground_hook(|dispatch| dispatch.retire());
        dispatch.triggered("same");
        assert!(!dispatch.is_alive());
        assert_eq!(dispatch.starts(), 2, "a retired controller does not start");
    }
}
