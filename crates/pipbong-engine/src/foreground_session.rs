//! Foreground notification order and gate composition.
//! The real window hook, profile install, and workflow engine stay in C++.
//! This decides which notice wins, when the hotkey latch resets, and which wait may launch.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pipbong_policy::{
    allows_prepared_launch, CaptureTargetScope, FeatureGateOptions, FeatureRunMode, ProfileBindings,
};

use crate::trigger_monitor::TriggerPhase;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundState {
    pub hwnd: u64,
    pub title: String,
    pub process_path: String,
    pub monotonic_seq: u64,
    pub pipbong: bool,
    pub shell: bool,
}

impl Default for ForegroundState {
    fn default() -> Self {
        Self {
            hwnd: 0,
            title: String::new(),
            process_path: String::new(),
            monotonic_seq: 0,
            pipbong: false,
            shell: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub switching: bool,
    pub pipeline: bool,
    pub history_busy: bool,
    pub run_without: bool,
    pub shutdown: bool,
    pub deferred: String,
    pub last_linked: String,
    pub restore_recent: bool,
}

impl Default for SessionSnapshot {
    fn default() -> Self {
        Self {
            switching: false,
            pipeline: false,
            history_busy: false,
            run_without: false,
            shutdown: true,
            deferred: String::new(),
            last_linked: String::new(),
            restore_recent: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub valid: bool,
    pub pipbong: bool,
    pub shell: bool,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionGate {
    Binding,
    Profile,
    MainOrSub,
    Run,
    Scoped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundFeature {
    pub run_mode: FeatureRunMode,
    pub trigger_without_foreground: bool,
    pub require_scoped_foreground: bool,
    pub scope: CaptureTargetScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedGate {
    pub bindings: ProfileBindings,
    pub resolved_profile: String,
    pub trigger_background: bool,
    pub feature: Option<FeatureGateOptions>,
}

#[derive(Clone)]
pub struct Ports {
    pub resolve: Arc<dyn Fn(&ForegroundState) -> String + Send + Sync>,
    pub read_window: Arc<dyn Fn(u64, bool) -> WindowInfo + Send + Sync>,
    pub gate: Arc<dyn Fn(SessionGate, &OwnedGate) -> bool + Send + Sync>,
}

#[derive(Clone)]
pub struct Host {
    pub snapshot: Arc<dyn Fn() -> SessionSnapshot + Send + Sync>,
    pub foreground: Arc<dyn Fn() -> ForegroundState + Send + Sync>,
    pub modifier_held: Arc<dyn Fn() -> bool + Send + Sync>,
    pub synchronize: Arc<dyn Fn() + Send + Sync>,
    pub flush_deferred: Arc<dyn Fn() + Send + Sync>,
    pub reconcile: Arc<dyn Fn() + Send + Sync>,
    pub resume: Arc<dyn Fn() + Send + Sync>,
    pub ensure_triggers: Arc<dyn Fn() + Send + Sync>,
    pub update_details: Arc<dyn Fn() + Send + Sync>,
    pub reset_latch: Arc<dyn Fn() + Send + Sync>,
    pub sync_desktop: Arc<dyn Fn() + Send + Sync>,
    pub apply_switch: Arc<dyn Fn(&ForegroundState) + Send + Sync>,
    pub capture_hints: Arc<dyn Fn(u64, &str) + Send + Sync>,
}

#[derive(Clone)]
pub struct ProfilePort {
    pub active: Arc<dyn Fn() -> String + Send + Sync>,
    pub exists: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub is_default: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub profile_for_path: Arc<dyn Fn(&str) -> String + Send + Sync>,
}

#[derive(Clone)]
pub struct TargetPort {
    pub bindings: Arc<dyn Fn(&str) -> ProfileBindings + Send + Sync>,
    pub background_visible: Arc<dyn Fn(CaptureTargetScope, &str) -> bool + Send + Sync>,
    pub adopt: Arc<dyn Fn() -> bool + Send + Sync>,
    pub sync: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedWaitSession {
    pub waiting: bool,
    pub awaiting_roi: bool,
    pub user_stop: bool,
    pub engine_running: bool,
    pub mode: FeatureRunMode,
    pub phase: TriggerPhase,
    pub hold_active: bool,
    pub monitor_ready: bool,
    pub iteration: i64,
}

enum Job {
    Post,
    Changed(ForegroundState),
}

pub struct ForegroundSession {
    alive: AtomicBool,
    stopped: AtomicBool,
    allow_automatic: AtomicBool,
    timer_queued: AtomicBool,
    reading_desktop: AtomicBool,
    manual_seq: AtomicU64,
    last_latch: AtomicU64,
    timers: usize,
    queue: Mutex<VecDeque<Job>>,
    host: Mutex<Host>,
    ports: Ports,
    profiles: ProfilePort,
    targets: TargetPort,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl ForegroundSession {
    pub fn new(ports: Ports, host: Host, profiles: ProfilePort, targets: TargetPort) -> Arc<Self> {
        Arc::new(Self {
            alive: AtomicBool::new(true),
            stopped: AtomicBool::new(false),
            allow_automatic: AtomicBool::new(false),
            timer_queued: AtomicBool::new(false),
            reading_desktop: AtomicBool::new(false),
            manual_seq: AtomicU64::new(0),
            last_latch: AtomicU64::new(0),
            timers: 1,
            queue: Mutex::new(VecDeque::new()),
            host: Mutex::new(host),
            ports,
            profiles,
            targets,
        })
    }

    pub fn owned_timer_count(&self) -> usize {
        self.timers
    }

    pub fn set_host(&self, host: Host) {
        *locked(&self.host) = host;
    }

    pub fn abandon(&self) {
        self.alive.store(false, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.timer_queued.store(false, Ordering::Relaxed);
        self.last_latch.store(0, Ordering::Relaxed);
        locked(&self.queue).clear();
    }

    pub fn post_switch(&self, automatic: bool) {
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        if self.timer_queued.load(Ordering::Relaxed) {
            let allow = self.allow_automatic.load(Ordering::Relaxed);
            self.allow_automatic
                .store(allow && automatic, Ordering::Relaxed);
        } else {
            self.allow_automatic.store(automatic, Ordering::Relaxed);
            self.timer_queued.store(true, Ordering::Relaxed);
            locked(&self.queue).push_back(Job::Post);
        }
    }

    pub fn queue_changed(&self, state: ForegroundState) {
        if self.alive() {
            locked(&self.queue).push_back(Job::Changed(state));
        }
    }

    pub fn drain(self: &Arc<Self>) {
        loop {
            let job = locked(&self.queue).pop_front();
            let Some(job) = job else { break };
            if !self.alive() {
                break;
            }
            match job {
                Job::Post => self.fire_post(),
                Job::Changed(state) => self.changed(&state),
            }
        }
    }

    pub fn changed(&self, notification: &ForegroundState) {
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        self.callback(|host| Arc::clone(&host.synchronize))();
        if !self.alive() || self.blocked_history() {
            return;
        }
        if self.reading_desktop.load(Ordering::Relaxed) {
            return;
        }
        let mut state = notification.clone();
        let live = self.foreground();
        if state.monotonic_seq != 0 && live.monotonic_seq > state.monotonic_seq {
            state = live;
        }
        let manual_seq = self.manual_seq.load(Ordering::Relaxed);
        let manual = manual_seq != 0 && state.monotonic_seq == manual_seq;
        if state.monotonic_seq >= manual_seq {
            self.manual_seq.store(0, Ordering::Relaxed);
        }
        if manual {
            self.reset_latch_for(state.hwnd);
            if self.alive() {
                self.finish_gate();
            }
            return;
        }
        let snap = self.snapshot();
        if !snap.switching
            && !snap.pipeline
            && state.hwnd != 0
            && !state.pipbong
            && !state.shell
            && snap.deferred.is_empty()
        {
            let profile = (self.ports.resolve)(&state);
            if !self.alive() {
                return;
            }
            if profile == (self.profiles.active)() {
                let hints = self.callback(|host| Arc::clone(&host.capture_hints));
                hints(state.hwnd, &state.title);
                if !self.alive() {
                    return;
                }
                self.reset_latch_for(state.hwnd);
                if self.alive() {
                    self.finish_gate();
                }
                return;
            }
        }
        self.apply_switch(&state);
        if !self.alive() {
            return;
        }
        if !state.pipbong {
            if !(self.targets.adopt)() {
                (self.targets.sync)();
            }
            if !self.alive() {
                return;
            }
            self.reset_latch_for(state.hwnd);
        } else {
            self.last_latch.store(0, Ordering::Relaxed);
        }
        if !self.alive() {
            return;
        }
        let after = self.snapshot();
        if !after.switching && !after.pipeline {
            self.finish_gate();
        }
    }

    pub fn apply_switch(&self, state: &ForegroundState) {
        let value = self.snapshot();
        if value.shutdown || value.history_busy {
            return;
        }
        self.callback(|host| Arc::clone(&host.apply_switch))(state);
    }

    pub fn alt_released(&self) {
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        self.callback(|host| Arc::clone(&host.flush_deferred))();
        if self.alive() {
            self.callback(|host| Arc::clone(&host.reset_latch))();
        }
    }

    pub fn finish_gate(&self) {
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        self.callback(|host| Arc::clone(&host.synchronize))();
        if !self.alive() {
            return;
        }
        let value = self.snapshot();
        if value.shutdown || value.switching || value.pipeline || value.history_busy {
            return;
        }
        if !self.callback(|host| Arc::clone(&host.modifier_held))() {
            self.callback(|host| Arc::clone(&host.flush_deferred))();
        }
        if !self.alive() {
            return;
        }
        let value = self.snapshot();
        if value.shutdown || value.switching || value.pipeline || value.history_busy {
            return;
        }
        self.callback(|host| Arc::clone(&host.reconcile))();
        if !self.alive() {
            return;
        }
        self.callback(|host| Arc::clone(&host.resume))();
        if !self.alive() {
            return;
        }
        self.callback(|host| Arc::clone(&host.ensure_triggers))();
        if !self.alive() {
            return;
        }
        self.callback(|host| Arc::clone(&host.update_details))();
    }

    pub fn reset_latch_for(&self, hwnd: u64) {
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        let window = (self.ports.read_window)(hwnd, false);
        if !window.valid || window.pipbong || window.shell {
            if hwnd == 0 || window.pipbong {
                self.last_latch.store(0, Ordering::Relaxed);
            }
            return;
        }
        if !self.evaluate(SessionGate::MainOrSub, None, "")
            && !self.evaluate(SessionGate::Profile, None, "")
        {
            return;
        }
        if hwnd == self.last_latch.load(Ordering::Relaxed) {
            return;
        }
        self.last_latch.store(hwnd, Ordering::Relaxed);
        self.callback(|host| Arc::clone(&host.reset_latch))();
    }

    pub fn gate_input(&self, feature: Option<&ForegroundFeature>, id: &str) -> OwnedGate {
        let bindings = (self.targets.bindings)(id);
        let foreground = self.foreground();
        let resolved_profile = if foreground.hwnd != 0 && !foreground.pipbong && !foreground.shell {
            (self.ports.resolve)(&foreground)
        } else {
            String::new()
        };
        let options = feature.map(feature_options);
        let trigger_background = feature.is_some_and(|item| self.background_gate(item, id));
        OwnedGate {
            bindings,
            resolved_profile,
            trigger_background,
            feature: options,
        }
    }

    pub fn run_gate(&self, feature: Option<&ForegroundFeature>) -> bool {
        self.evaluate(SessionGate::Run, feature, "")
    }

    pub fn session_gate(&self, profile_id: &str, feature: Option<&ForegroundFeature>) -> bool {
        let state = self.snapshot();
        if state.shutdown
            || state.switching
            || state.pipeline
            || state.history_busy
            || (!profile_id.is_empty() && !(self.profiles.exists)(profile_id))
        {
            return false;
        }
        if !profile_id.is_empty() && profile_id != (self.profiles.active)() {
            return true;
        }
        self.run_gate(feature)
    }

    pub fn profile_for_window(&self, hwnd: u64) -> String {
        let window = (self.ports.read_window)(hwnd, true);
        if window.valid && !window.path.is_empty() {
            (self.profiles.profile_for_path)(&window.path)
        } else {
            String::new()
        }
    }

    fn fire_post(&self) {
        self.timer_queued.store(false, Ordering::Relaxed);
        if !self.alive() || self.snapshot().shutdown {
            return;
        }
        if self.allow_automatic.load(Ordering::Relaxed) {
            self.manual_seq.store(0, Ordering::Relaxed);
            let foreground = self.foreground();
            self.apply_switch(&foreground);
        } else {
            self.reading_desktop.store(true, Ordering::Relaxed);
            self.callback(|host| Arc::clone(&host.sync_desktop))();
            if !self.alive() {
                return;
            }
            self.reading_desktop.store(false, Ordering::Relaxed);
            let seq = self.foreground().monotonic_seq;
            self.manual_seq.store(seq, Ordering::Relaxed);
        }
        if self.alive() {
            self.finish_gate();
        }
    }

    fn evaluate(&self, gate: SessionGate, feature: Option<&ForegroundFeature>, id: &str) -> bool {
        let state = self.snapshot();
        if state.shutdown || state.switching || state.pipeline || state.history_busy {
            return false;
        }
        let owned = self.gate_input(feature, id);
        (self.ports.gate)(gate, &owned)
    }

    fn background_gate(&self, feature: &ForegroundFeature, id: &str) -> bool {
        if feature.run_mode != FeatureRunMode::Trigger || !feature.trigger_without_foreground {
            return false;
        }
        if self.snapshot().run_without {
            return true;
        }
        let owner = if id.is_empty() {
            (self.profiles.active)()
        } else {
            id.to_string()
        };
        if !(self.profiles.exists)(&owner) || (self.profiles.is_default)(&owner) {
            return false;
        }
        (self.targets.background_visible)(feature.scope, &owner)
    }

    fn snapshot(&self) -> SessionSnapshot {
        let mut value = self.callback(|host| Arc::clone(&host.snapshot))();
        if self.stopped.load(Ordering::Relaxed) {
            value.shutdown = true;
        }
        value
    }

    fn foreground(&self) -> ForegroundState {
        self.callback(|host| Arc::clone(&host.foreground))()
    }

    fn blocked_history(&self) -> bool {
        let value = self.snapshot();
        value.shutdown || value.history_busy
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    fn callback<T>(&self, pick: impl FnOnce(&Host) -> T) -> T {
        pick(&locked(&self.host))
    }
}

fn feature_options(feature: &ForegroundFeature) -> FeatureGateOptions {
    FeatureGateOptions {
        run_mode: feature.run_mode,
        trigger_run_without_target_foreground: feature.trigger_without_foreground,
        require_scoped_target_foreground: feature.require_scoped_foreground,
        capture_target_scope: feature.scope,
    }
}

pub fn resume_scoped_waits(
    sessions: &mut [ScopedWaitSession],
    has_feature: impl Fn(&ScopedWaitSession) -> bool,
    gate: impl Fn(&ScopedWaitSession) -> bool,
    hold_down: impl Fn(&ScopedWaitSession) -> bool,
    mut launch_monitor: impl FnMut(&ScopedWaitSession, bool),
    mut launch_workflow: impl FnMut(&ScopedWaitSession, bool),
) -> bool {
    let mut still_waiting = false;
    for session in sessions {
        if !allows_prepared_launch(session.awaiting_roi) || !session.waiting {
            continue;
        }
        if session.user_stop || !has_feature(session) {
            session.waiting = false;
            continue;
        }
        if !gate(session) {
            still_waiting = true;
            continue;
        }
        session.waiting = false;
        if session.engine_running {
            continue;
        }
        if session.mode == FeatureRunMode::Trigger {
            if session.phase == TriggerPhase::Cooldown
                || session.phase == TriggerPhase::RunningAction
            {
                continue;
            }
            let first = !session.monitor_ready;
            launch_monitor(session, first);
            continue;
        }
        if session.mode == FeatureRunMode::Hold && (!session.hold_active || !hold_down(session)) {
            continue;
        }
        let repeat = session.iteration > 0;
        launch_workflow(session, repeat);
    }
    still_waiting
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, Weak};

    use super::*;

    struct Win {
        path: String,
        visible: bool,
    }

    struct World {
        active: String,
        owner_alive: bool,
        state: SessionSnapshot,
        fg: ForegroundState,
        windows: HashMap<u64, Win>,
        hints: i32,
        switches: i32,
        latches: i32,
        reconcile: i32,
        resume_count: i32,
        flush: i32,
        desktop: i32,
        details: i32,
        gate_calls: i32,
        modifier: bool,
        allowed: bool,
        order: Vec<String>,
        last_switch: ForegroundState,
        last_options: Option<FeatureGateOptions>,
    }

    fn lock(world: &Mutex<World>) -> std::sync::MutexGuard<'_, World> {
        world.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    impl World {
        fn new() -> Self {
            let mut windows = HashMap::new();
            windows.insert(
                1,
                Win {
                    path: "main.exe".into(),
                    visible: true,
                },
            );
            windows.insert(
                2,
                Win {
                    path: "sub.exe".into(),
                    visible: true,
                },
            );
            windows.insert(
                3,
                Win {
                    path: "other.exe".into(),
                    visible: true,
                },
            );
            Self {
                active: "owner".into(),
                owner_alive: true,
                state: SessionSnapshot {
                    shutdown: false,
                    ..SessionSnapshot::default()
                },
                fg: ForegroundState {
                    hwnd: 1,
                    title: "Main".into(),
                    process_path: "main.exe".into(),
                    monotonic_seq: 1,
                    ..ForegroundState::default()
                },
                windows,
                hints: 0,
                switches: 0,
                latches: 0,
                reconcile: 0,
                resume_count: 0,
                flush: 0,
                desktop: 0,
                details: 0,
                gate_calls: 0,
                modifier: false,
                allowed: true,
                order: Vec::new(),
                last_switch: ForegroundState::default(),
                last_options: None,
            }
        }

        fn exists(&self, id: &str) -> bool {
            (id == "owner" && self.owner_alive) || id == "other"
        }

        fn profile_for_path(&self, path: &str) -> String {
            match path {
                "main.exe" | "sub.exe" if self.owner_alive => "owner".into(),
                "other.exe" => "other".into(),
                _ => String::new(),
            }
        }

        fn bindings(&self, requested: &str) -> ProfileBindings {
            let id = if requested.is_empty() {
                self.active.clone()
            } else {
                requested.to_string()
            };
            let exists = self.exists(&id);
            if !exists {
                return ProfileBindings {
                    active_profile_id: id,
                    active_is_default: true,
                    ..ProfileBindings::default()
                };
            }
            if id == "owner" {
                ProfileBindings {
                    active_profile_id: id,
                    active_is_default: false,
                    main_binding: "Main".into(),
                    sub_binding: "Sub".into(),
                    main_process_path: "main.exe".into(),
                    sub_process_path: "sub.exe".into(),
                }
            } else {
                ProfileBindings {
                    active_profile_id: id,
                    active_is_default: false,
                    main_binding: "Other".into(),
                    sub_binding: String::new(),
                    main_process_path: "other.exe".into(),
                    sub_process_path: String::new(),
                }
            }
        }

        fn background_visible(&self, scope: CaptureTargetScope, id: &str) -> bool {
            let bindings = self.bindings(id);
            if bindings.active_is_default {
                return false;
            }
            let path = match scope {
                CaptureTargetScope::SubOnly => bindings.sub_process_path,
                CaptureTargetScope::MainOnly => bindings.main_process_path,
                CaptureTargetScope::Auto => {
                    if bindings.main_process_path.is_empty() {
                        bindings.sub_process_path
                    } else {
                        bindings.main_process_path
                    }
                }
            };
            !path.is_empty()
                && self
                    .windows
                    .values()
                    .any(|window| window.visible && window.path.eq_ignore_ascii_case(&path))
        }
    }

    fn fail(label: &str) -> bool {
        eprintln!("Foreground session FAILED: {label}");
        false
    }

    fn host_for(world: &Arc<Mutex<World>>) -> Host {
        let snapshot_world = Arc::clone(world);
        let foreground_world = Arc::clone(world);
        let modifier_world = Arc::clone(world);
        let sync_world = Arc::clone(world);
        let flush_world = Arc::clone(world);
        let reconcile_world = Arc::clone(world);
        let resume_world = Arc::clone(world);
        let ensure_world = Arc::clone(world);
        let details_world = Arc::clone(world);
        let latch_world = Arc::clone(world);
        let desktop_world = Arc::clone(world);
        let apply_world = Arc::clone(world);
        let hints_world = Arc::clone(world);
        Host {
            snapshot: Arc::new(move || lock(&snapshot_world).state.clone()),
            foreground: Arc::new(move || lock(&foreground_world).fg.clone()),
            modifier_held: Arc::new(move || lock(&modifier_world).modifier),
            synchronize: Arc::new(move || {
                let mut world = lock(&sync_world);
                world.order.push("sync".into());
            }),
            flush_deferred: Arc::new(move || {
                let mut world = lock(&flush_world);
                world.flush += 1;
                world.order.push("flush".into());
            }),
            reconcile: Arc::new(move || {
                let mut world = lock(&reconcile_world);
                world.reconcile += 1;
                world.order.push("reconcile".into());
            }),
            resume: Arc::new(move || {
                let mut world = lock(&resume_world);
                world.resume_count += 1;
                world.order.push("resume".into());
            }),
            ensure_triggers: Arc::new(move || {
                lock(&ensure_world).order.push("ensure".into());
            }),
            update_details: Arc::new(move || {
                let mut world = lock(&details_world);
                world.details += 1;
                world.order.push("details".into());
            }),
            reset_latch: Arc::new(move || {
                lock(&latch_world).latches += 1;
            }),
            sync_desktop: Arc::new(move || {
                lock(&desktop_world).desktop += 1;
            }),
            apply_switch: Arc::new(move |state| {
                let mut world = lock(&apply_world);
                world.switches += 1;
                world.last_switch = state.clone();
            }),
            capture_hints: Arc::new(move |_, _| {
                lock(&hints_world).hints += 1;
            }),
        }
    }

    fn open(world: &Arc<Mutex<World>>) -> Arc<ForegroundSession> {
        let resolve_world = Arc::clone(world);
        let read_world = Arc::clone(world);
        let gate_world = Arc::clone(world);
        let active_world = Arc::clone(world);
        let exists_world = Arc::clone(world);
        let path_world = Arc::clone(world);
        let bindings_world = Arc::clone(world);
        let visible_world = Arc::clone(world);
        let ports = Ports {
            resolve: Arc::new(move |state| {
                lock(&resolve_world).profile_for_path(&state.process_path)
            }),
            read_window: Arc::new(move |hwnd, full| {
                let world = lock(&read_world);
                let pipbong = hwnd == 9;
                let shell = hwnd == 8;
                if let Some(window) = world.windows.get(&hwnd) {
                    WindowInfo {
                        valid: true,
                        pipbong,
                        shell,
                        path: if full {
                            window.path.clone()
                        } else {
                            String::new()
                        },
                    }
                } else {
                    WindowInfo {
                        valid: false,
                        pipbong,
                        shell,
                        path: String::new(),
                    }
                }
            }),
            gate: Arc::new(move |_gate, owned| {
                let mut world = lock(&gate_world);
                world.gate_calls += 1;
                world.last_options = owned.feature.clone();
                world.allowed
            }),
        };
        let profiles = ProfilePort {
            active: Arc::new(move || lock(&active_world).active.clone()),
            exists: Arc::new(move |id| lock(&exists_world).exists(id)),
            is_default: Arc::new(|_id| false),
            profile_for_path: Arc::new(move |path| lock(&path_world).profile_for_path(path)),
        };
        let targets = TargetPort {
            bindings: Arc::new(move |id| lock(&bindings_world).bindings(id)),
            background_visible: Arc::new(move |scope, id| {
                lock(&visible_world).background_visible(scope, id)
            }),
            adopt: Arc::new(|| false),
            sync: Arc::new(|| {}),
        };
        let session = ForegroundSession::new(ports, host_for(world), profiles, targets);
        session
    }

    fn notifications() -> bool {
        let world = Arc::new(Mutex::new(World::new()));
        let session = open(&world);
        let fg = lock(&world).fg.clone();
        session.changed(&fg);
        session.changed(&fg);
        {
            let world = lock(&world);
            if world.hints != 2 || world.switches != 0 || world.latches != 1 || world.reconcile != 2
            {
                return fail("same-profile fast path resets latch once per HWND and finishes gate");
            }
        }
        {
            let mut world = lock(&world);
            world.fg.hwnd = 2;
            world.fg.title = "Sub".into();
            world.fg.process_path = "sub.exe".into();
            world.fg.monotonic_seq += 1;
        }
        let fg = lock(&world).fg.clone();
        session.changed(&fg);
        {
            let world = lock(&world);
            if world.latches != 2 || world.hints != 3 {
                return fail(
                    "same-profile main-to-sub foreground change cannot bypass latch reset",
                );
            }
        }
        session.reset_latch_for(9);
        session.reset_latch_for(8);
        session.reset_latch_for(2);
        if lock(&world).latches != 3 {
            return fail(
                "PIPBONG clears prior latch identity; transient shell never resets a feature latch",
            );
        }
        lock(&world).allowed = false;
        session.reset_latch_for(3);
        if lock(&world).latches != 3 {
            return fail("foreign/unmatched window cannot reset registered feature latch");
        }
        let before = {
            let mut world = lock(&world);
            world.state.history_busy = true;
            world.hints + world.switches + world.reconcile
        };
        let fg = lock(&world).fg.clone();
        session.changed(&fg);
        {
            let world = lock(&world);
            if before != world.hints + world.switches + world.reconcile {
                return fail(
                    "history transaction exports worker state without mutating foreground routing",
                );
            }
        }
        {
            let mut world = lock(&world);
            world.state.history_busy = false;
            world.fg.hwnd = 3;
            world.fg.title = "Other".into();
            world.fg.process_path = "other.exe".into();
            world.fg.monotonic_seq = 10;
        }
        let stale = ForegroundState {
            hwnd: 1,
            title: "Main".into(),
            process_path: "main.exe".into(),
            monotonic_seq: 1,
            ..ForegroundState::default()
        };
        session.changed(&stale);
        let world = lock(&world);
        if world.switches == 1
            && world.last_switch.monotonic_seq == 10
            && world.last_switch.process_path == "other.exe"
        {
            true
        } else {
            fail("newer cached foreground supersedes a stale queued notification")
        }
    }

    fn scheduling() -> bool {
        let world = Arc::new(Mutex::new(World::new()));
        let session = open(&world);
        let mut host = host_for(&world);
        let desktop_world = Arc::clone(&world);
        let weak: Weak<ForegroundSession> = Arc::downgrade(&session);
        host.sync_desktop = Arc::new(move || {
            let notification = {
                let mut world = lock(&desktop_world);
                world.desktop += 1;
                world.fg.hwnd = 3;
                world.fg.title = "Other".into();
                world.fg.process_path = "other.exe".into();
                world.fg.monotonic_seq += 1;
                world.fg.clone()
            };
            if let Some(session) = weak.upgrade() {
                session.changed(&notification);
                session.queue_changed(notification);
            }
        });
        session.set_host(host);
        for _ in 0..20 {
            session.post_switch(true);
        }
        session.post_switch(false);
        session.post_switch(true);
        session.drain();
        session.drain();
        {
            let world = lock(&world);
            if world.desktop != 1 || world.switches != 0 || session.owned_timer_count() != 1 {
                return fail(
                    "manual completion dominates automatic burst and synchronous/queued desktop-read signals using one owned timer",
                );
            }
        }
        session.post_switch(true);
        session.drain();
        if lock(&world).switches != 1 {
            return fail("a later independent automatic request is retained");
        }
        let mut host = host_for(&world);
        let flush_world = Arc::clone(&world);
        host.flush_deferred = Arc::new(move || {
            let mut world = lock(&flush_world);
            world.flush += 1;
            world.state.pipeline = true;
        });
        session.set_host(host);
        let old_resume = lock(&world).resume_count;
        session.finish_gate();
        {
            let world = lock(&world);
            if world.resume_count != old_resume || !world.state.pipeline {
                return fail(
                    "flush starting a profile pipeline cancels immediate reconciliation/resume",
                );
            }
        }
        lock(&world).state.pipeline = false;
        session.set_host(host_for(&world));
        lock(&world).order.clear();
        session.finish_gate();
        if lock(&world).order != ["sync", "flush", "reconcile", "resume", "ensure", "details"] {
            return fail("idle finish order exports gates before resuming and details");
        }
        lock(&world).modifier = true;
        let old_flush = lock(&world).flush;
        session.finish_gate();
        if lock(&world).flush != old_flush {
            return fail("modifier-held finish does not flush deferred profile switch");
        }
        session.alt_released();
        if lock(&world).flush != old_flush + 1 {
            return fail("Alt release explicitly flushes deferred transition");
        }
        session.post_switch(true);
        let old_switches = lock(&world).switches;
        session.stop();
        session.drain();
        if lock(&world).switches != old_switches {
            return fail("shutdown cancels queued foreground reconciliation");
        }

        let world = Arc::new(Mutex::new(World::new()));
        let session = open(&world);
        let slot = Arc::new(Mutex::new(Some(Arc::clone(&session))));
        let mut host = host_for(&world);
        let drop_slot = Arc::clone(&slot);
        let weak = Arc::downgrade(&session);
        host.sync_desktop = Arc::new(move || {
            if let Some(session) = weak.upgrade() {
                session.abandon();
            }
            drop_slot
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .take();
        });
        session.set_host(host);
        session.post_switch(false);
        session.drain();
        let owned = slot
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .is_none();
        let world = lock(&world);
        if owned && world.reconcile == 0 && world.details == 0 {
            true
        } else {
            fail("owner deletion during queued desktop sync drops remaining callbacks")
        }
    }

    fn composition() -> bool {
        let world = Arc::new(Mutex::new(World::new()));
        let session = open(&world);
        lock(&world).active = "other".into();
        let feature = ForegroundFeature {
            run_mode: FeatureRunMode::Trigger,
            trigger_without_foreground: true,
            require_scoped_foreground: true,
            scope: CaptureTargetScope::SubOnly,
        };
        let input = session.gate_input(Some(&feature), "owner");
        if input.bindings.active_profile_id != "owner"
            || input.bindings.main_process_path != "main.exe"
            || input.bindings.sub_process_path != "sub.exe"
            || input.resolved_profile != "owner"
            || !input.trigger_background
        {
            return fail(
                "gate composition uses requested owner's titles/processes/background visibility while another profile is active",
            );
        }
        let ran = session.run_gate(Some(&feature));
        let options = lock(&world).last_options.clone();
        if !ran
            || options.as_ref().map(|item| item.run_mode) != Some(FeatureRunMode::Trigger)
            || options.as_ref().map(|item| item.capture_target_scope)
                != Some(CaptureTargetScope::SubOnly)
            || !options
                .as_ref()
                .is_some_and(|item| item.require_scoped_target_foreground)
        {
            return fail("feature options are composed and evaluated synchronously");
        }
        lock(&world).allowed = false;
        let calls = lock(&world).gate_calls;
        if !session.session_gate("owner", Some(&feature)) || lock(&world).gate_calls != calls {
            return fail(
                "existing concurrent background-profile session policy stays independent of active foreground gate",
            );
        }
        lock(&world).state.pipeline = true;
        if session.session_gate("owner", Some(&feature)) || session.run_gate(Some(&feature)) {
            return fail("profile install blocks session resume including background owner");
        }
        {
            let mut world = lock(&world);
            world.state.pipeline = false;
            world.state.history_busy = true;
        }
        if session.session_gate("owner", Some(&feature)) {
            return fail("history transaction blocks pending foreground resume");
        }
        lock(&world).state.history_busy = false;
        if session.profile_for_window(1) != "owner" || !session.profile_for_window(99).is_empty() {
            return fail("validated HWND process lookup maps to owner or no profile");
        }
        lock(&world).owner_alive = false;
        if session.session_gate("owner", Some(&feature)) {
            return fail("deleted background owner cannot bypass gate");
        }
        true
    }

    fn stopped_resume() -> bool {
        let mut sessions = vec![ScopedWaitSession {
            waiting: true,
            awaiting_roi: false,
            user_stop: true,
            engine_running: false,
            mode: FeatureRunMode::RepeatCount,
            phase: TriggerPhase::None,
            hold_active: false,
            monitor_ready: false,
            iteration: 0,
        }];
        let mut launches = 0;
        resume_scoped_waits(
            &mut sessions,
            |_| true,
            |_| true,
            |_| true,
            |_, _| {},
            |_, _| launches += 1,
        );
        if launches == 0 && !sessions[0].waiting {
            true
        } else {
            fail("queued resume never relaunches explicitly stopped session")
        }
    }

    #[test]
    fn foreground_session_matches_scripted_probe() {
        assert!(notifications() && scheduling() && composition() && stopped_resume());
    }
}
