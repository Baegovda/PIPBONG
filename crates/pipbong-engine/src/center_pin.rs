//! Center-pin placement and scheduling, recorded without moving a real window.
//! The visible frame keeps its gap from the raw window. A failed save, a running
//! burst, or a changed document does not apply the correction.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PinRect {
    fn valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

/// Physical-pixel correction. `None` means already inside the two-pixel tolerance,
/// or the rectangles cannot be placed in a 32-bit window position.
pub fn placement(
    frame: PinRect,
    raw: PinRect,
    monitor: PinRect,
    force: bool,
) -> Option<(i32, i32)> {
    if !frame.valid() || !raw.valid() || !monitor.valid() {
        return None;
    }
    let x = i64::from(monitor.x) + (i64::from(monitor.width) - i64::from(frame.width)) / 2;
    let y = i64::from(monitor.y) + (i64::from(monitor.height) - i64::from(frame.height)) / 2;
    if !force && (i64::from(frame.x) - x).abs() <= 2 && (i64::from(frame.y) - y).abs() <= 2 {
        return None;
    }
    let raw_x = x - (i64::from(frame.x) - i64::from(raw.x));
    let raw_y = y - (i64::from(frame.y) - i64::from(raw.y));
    if raw_x < i64::from(i32::MIN)
        || raw_x > i64::from(i32::MAX)
        || raw_y < i64::from(i32::MIN)
        || raw_y > i64::from(i32::MAX)
    {
        return None;
    }
    Some((raw_x as i32, raw_y as i32))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinRole {
    Main,
    Sub,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinSnapshot {
    pub profile_id: String,
    pub main_title: String,
    pub sub_title: String,
    pub main_path: String,
    pub sub_path: String,
    pub generation: u64,
    pub global_default: bool,
    pub main: bool,
    pub sub: bool,
    pub blocked: bool,
    pub movement_allowed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinWindow {
    pub hwnd: u64,
    pub process_path: String,
    pub process_id: u32,
    pub visible: bool,
    pub minimized: bool,
}

pub struct PinPorts {
    pub resolve: Arc<dyn Fn(&str, &str) -> Option<PinWindow> + Send + Sync>,
    pub move_window: Arc<dyn Fn(&PinWindow, bool) -> bool + Send + Sync>,
}

pub struct PinHost {
    pub snapshot: Option<Arc<dyn Fn() -> PinSnapshot + Send + Sync>>,
    pub save: Option<Arc<dyn Fn(&PinSnapshot, bool, bool) -> String + Send + Sync>>,
    pub view: Option<Arc<dyn Fn(bool, bool) + Send + Sync>>,
    pub changed: Option<Arc<dyn Fn() + Send + Sync>>,
    pub status: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub warning: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

impl Default for PinHost {
    fn default() -> Self {
        Self {
            snapshot: None,
            save: None,
            view: None,
            changed: None,
            status: None,
            warning: None,
        }
    }
}

struct Inner {
    alive: bool,
    ticking: bool,
    periodic: bool,
    queued: bool,
    profile_id: String,
    generation: u64,
    force_mask: u32,
}

pub struct CenterPin {
    inner: Mutex<Inner>,
    ports: PinPorts,
    host: Mutex<PinHost>,
}

struct TickGuard<'a>(&'a CenterPin);

impl Drop for TickGuard<'_> {
    fn drop(&mut self) {
        self.0
            .inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .ticking = false;
    }
}

impl CenterPin {
    pub fn new(ports: PinPorts) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                alive: true,
                ticking: false,
                periodic: false,
                queued: false,
                profile_id: String::new(),
                generation: 0,
                force_mask: 0,
            }),
            ports,
            host: Mutex::new(PinHost::default()),
        })
    }

    pub fn set_host(&self, host: PinHost) {
        *self.host.lock().unwrap_or_else(|p| p.into_inner()) = host;
    }

    pub fn abandon(&self) {
        self.lock().alive = false;
    }

    pub fn timer_count(&self) -> usize {
        2
    }

    pub fn repeating_timer_active(&self) -> bool {
        self.lock().periodic
    }

    pub fn queued_timer_active(&self) -> bool {
        self.lock().queued
    }

    pub fn stop_repeating_timers(&self) {
        self.lock().periodic = false;
    }

    pub fn drain_queued(&self) {
        if self.lock().queued {
            self.tick();
        }
    }

    pub fn stop(&self) {
        let mut inner = self.lock();
        inner.periodic = false;
        inner.queued = false;
        inner.force_mask = 0;
    }

    pub fn reconcile(&self) {
        let Some(state) = self.snapshot() else {
            self.stop();
            return;
        };
        self.remember(&state);
        self.view(
            !state.global_default && state.main,
            !state.global_default && state.sub,
        );
        if state.global_default || (!state.main && !state.sub) {
            self.stop();
            return;
        }
        if !self.lock().periodic {
            self.lock().periodic = true;
        }
        if !self.lock().queued {
            self.lock().queued = true;
        }
    }

    pub fn toggle(&self, role: PinRole, checked: bool) {
        let Some(before) = self.snapshot() else {
            return;
        };
        if before.global_default || before.blocked {
            self.reconcile();
            self.status("현재 편집이나 저장 작업을 마친 뒤 중앙 고정을 설정해 주세요.");
            return;
        }
        let main = if role == PinRole::Main {
            checked
        } else {
            before.main
        };
        let sub = if role == PinRole::Sub {
            checked
        } else {
            before.sub
        };
        if main == before.main && sub == before.sub {
            self.reconcile();
            return;
        }
        let error = self.save(&before, main, sub);
        if !self.lock().alive {
            return;
        }
        self.reconcile();
        if !error.is_empty() {
            self.warning(&error);
            return;
        }
        let Some(after) = self.snapshot() else {
            return;
        };
        if checked && after.profile_id == before.profile_id && after.generation == before.generation
        {
            self.lock().force_mask |= match role {
                PinRole::Main => 1,
                PinRole::Sub => 2,
            };
            if !after.movement_allowed {
                self.status("현재 기능 실행이 끝나면 중앙 고정이 적용돼요.");
            }
        }
    }

    pub fn tick(&self) {
        if self.lock().ticking || self.host_snapshot_fn().is_none() {
            return;
        }
        self.lock().queued = false;
        let Some(state) = self.snapshot() else {
            return;
        };
        self.remember(&state);
        if state.global_default || (!state.main && !state.sub) {
            self.stop();
            return;
        }
        if state.blocked || !state.movement_allowed {
            return;
        }
        self.lock().ticking = true;
        let _guard = TickGuard(self);
        let force = {
            let mut inner = self.lock();
            let force = inner.force_mask;
            inner.force_mask = 0;
            force
        };
        let resolve = Arc::clone(&self.ports.resolve);
        let mut plans: Vec<(PinWindow, bool)> = Vec::new();
        for role in 0..2u32 {
            if (role == 0 && !state.main) || (role == 1 && !state.sub) {
                continue;
            }
            let title = if role == 0 {
                &state.main_title
            } else {
                &state.sub_title
            };
            let path = if role == 0 {
                &state.main_path
            } else {
                &state.sub_path
            };
            if title.is_empty() {
                continue;
            }
            let window = resolve(title, path);
            if !self.lock().alive {
                return;
            }
            let Some(window) = window else { continue };
            if window.hwnd == 0
                || !window.visible
                || window.minimized
                || (!path.is_empty() && !path.eq_ignore_ascii_case(&window.process_path))
            {
                continue;
            }
            let role_force = force & (1 << role) != 0;
            if let Some(plan) = plans.iter_mut().find(|plan| plan.0.hwnd == window.hwnd) {
                plan.1 |= role_force;
            } else {
                plans.push((window, role_force));
            }
        }
        let move_window = Arc::clone(&self.ports.move_window);
        let mut moved = false;
        for (window, role_force) in plans {
            let Some(current) = self.snapshot() else {
                break;
            };
            if !same_scope(&state, &current) || current.blocked || !current.movement_allowed {
                break;
            }
            moved = move_window(&window, role_force) || moved;
            if !self.lock().alive {
                return;
            }
        }
        if moved {
            self.changed();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn remember(&self, state: &PinSnapshot) {
        let mut inner = self.lock();
        if state.profile_id != inner.profile_id || state.generation != inner.generation {
            inner.force_mask = 0;
        }
        inner.profile_id = state.profile_id.clone();
        inner.generation = state.generation;
        let pins = (if state.main { 1 } else { 0 }) | (if state.sub { 2 } else { 0 });
        inner.force_mask &= pins;
    }

    fn host_snapshot_fn(&self) -> Option<Arc<dyn Fn() -> PinSnapshot + Send + Sync>> {
        self.host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .snapshot
            .clone()
    }

    fn snapshot(&self) -> Option<PinSnapshot> {
        self.host_snapshot_fn().map(|snapshot| snapshot())
    }

    fn save(&self, before: &PinSnapshot, main: bool, sub: bool) -> String {
        let save = self
            .host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .save
            .clone();
        match save {
            Some(save) => save(before, main, sub),
            None => "중앙 고정 설정을 저장할 수 없어요.".to_string(),
        }
    }

    fn view(&self, main: bool, sub: bool) {
        let view = self
            .host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .view
            .clone();
        if let Some(view) = view {
            view(main, sub);
        }
    }

    fn changed(&self) {
        let changed = self
            .host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .changed
            .clone();
        if let Some(changed) = changed {
            changed();
        }
    }

    fn status(&self, text: &str) {
        let status = self
            .host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .status
            .clone();
        if let Some(status) = status {
            status(text);
        }
    }

    fn warning(&self, text: &str) {
        let warning = self
            .host
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .warning
            .clone();
        if let Some(warning) = warning {
            warning(text);
        }
    }
}

fn same_scope(a: &PinSnapshot, b: &PinSnapshot) -> bool {
    a.profile_id == b.profile_id
        && a.generation == b.generation
        && a.global_default == b.global_default
        && a.main == b.main
        && a.sub == b.sub
        && a.main_title == b.main_title
        && a.sub_title == b.sub_title
        && a.main_path == b.main_path
        && a.sub_path == b.sub_path
}

/// In-memory center-pin preference publication. A locked store stands in for a
/// settings file that cannot be replaced; it does not take a real file lock.
pub struct CenterPinPreferences {
    active: String,
    state_profile: String,
    default_id: String,
    generation: u64,
    pub may_replace: bool,
    pub may_write: bool,
    pub locked: bool,
    pub runtime_main: bool,
    pub runtime_sub: bool,
    stored: HashMap<String, (bool, bool)>,
}

impl CenterPinPreferences {
    pub fn new() -> Self {
        Self {
            active: "default".to_string(),
            state_profile: String::new(),
            default_id: "default".to_string(),
            generation: 1,
            may_replace: true,
            may_write: true,
            locked: false,
            runtime_main: false,
            runtime_sub: false,
            stored: HashMap::new(),
        }
    }

    pub fn active_id(&self) -> &str {
        &self.active
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn load_active(&mut self) -> bool {
        if !self.may_replace {
            return false;
        }
        self.state_profile = self.active.clone();
        self.generation += 1;
        true
    }

    pub fn add_profile(&mut self, id: impl Into<String>) {
        self.active = id.into();
    }

    pub fn save_center_pin(
        &mut self,
        profile: &str,
        generation: u64,
        main: bool,
        sub: bool,
    ) -> bool {
        if profile.is_empty()
            || profile != self.state_profile
            || profile != self.active
            || generation != self.generation
            || profile == self.default_id
        {
            return false;
        }
        if !self.may_replace || !self.may_write {
            return false;
        }
        if self.locked {
            return false;
        }
        self.stored.insert(profile.to_string(), (main, sub));
        self.runtime_main = main;
        self.runtime_sub = sub;
        true
    }

    pub fn saved(&self, profile: &str) -> (bool, bool) {
        self.stored.get(profile).copied().unwrap_or((false, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(value: bool, label: &str) -> bool {
        if !value {
            eprintln!("Center pin FAILED: {label}");
        }
        value
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> PinRect {
        PinRect {
            x,
            y,
            width,
            height,
        }
    }

    fn geometry() -> bool {
        let monitor = rect(-1920, -1080, 1920, 1080);
        let frame = rect(-1800, -1000, 1280, 720);
        let raw = rect(-1808, -1008, 1296, 736);
        let point = placement(frame, raw, monitor, false);
        if !check(
            point == Some((-1608, -908)),
            "negative monitor and invisible frame offset produce centered visible frame",
        ) {
            return false;
        }
        if !check(
            placement(
                rect(-1600, -900, 1280, 720),
                rect(-1608, -908, 1296, 736),
                monitor,
                false,
            )
            .is_none()
                && placement(
                    rect(-1600, -900, 1280, 720),
                    rect(-1608, -908, 1296, 736),
                    monitor,
                    true,
                ) == point,
            "already centered tolerance versus explicit force",
        ) {
            return false;
        }
        if !check(
            placement(rect(-1598, -898, 1280, 720), raw, monitor, false).is_none()
                && placement(rect(-1597, -897, 1280, 720), raw, monitor, false).is_some(),
            "two-pixel frame tolerance",
        ) {
            return false;
        }
        if !check(
            placement(rect(-1800, -1000, 1281, 721), raw, monitor, false) == Some((-1609, -909))
                && placement(rect(-1800, -1000, 2560, 1440), raw, monitor, false)
                    == Some((-2248, -1268)),
            "odd and larger-than-monitor frames preserve offsets without resizing",
        ) {
            return false;
        }
        check(
            placement(rect(0, 0, 0, 0), raw, monitor, false).is_none()
                && placement(frame, rect(0, 0, 0, 0), monitor, false).is_none()
                && placement(
                    rect(-1_000_000_000, -1_000_000_000, 100, 100),
                    rect(2_000_000_000, 2_000_000_000, 100, 100),
                    rect(1_000_000_000, 1_000_000_000, 100, 100),
                    false,
                )
                .is_none(),
            "invalid or overflowing geometry is rejected",
        )
    }

    struct Harness {
        state: PinSnapshot,
        error: String,
        main_view: bool,
        sub_view: bool,
        wrong_path: bool,
        hidden: bool,
        minimized: bool,
        duplicate: bool,
        resolves: i32,
        moves: i32,
        changes: i32,
        forced: bool,
        resolving: Option<Arc<dyn Fn() + Send + Sync>>,
        moving: Option<Arc<dyn Fn() + Send + Sync>>,
    }

    impl Harness {
        fn new() -> Arc<Mutex<Self>> {
            Arc::new(Mutex::new(Self {
                state: PinSnapshot {
                    profile_id: "one".to_string(),
                    main_title: "Main".to_string(),
                    sub_title: "Sub".to_string(),
                    main_path: "main.exe".to_string(),
                    sub_path: "sub.exe".to_string(),
                    generation: 1,
                    global_default: false,
                    main: false,
                    sub: false,
                    blocked: false,
                    movement_allowed: true,
                },
                error: String::new(),
                main_view: false,
                sub_view: false,
                wrong_path: false,
                hidden: false,
                minimized: false,
                duplicate: false,
                resolves: 0,
                moves: 0,
                changes: 0,
                forced: false,
                resolving: None,
                moving: None,
            }))
        }

        fn ports(harness: &Arc<Mutex<Self>>) -> PinPorts {
            let resolve_harness = Arc::clone(harness);
            let move_harness = Arc::clone(harness);
            PinPorts {
                resolve: Arc::new(move |title: &str, path: &str| {
                    let resolving = {
                        let mut harness = resolve_harness.lock().unwrap_or_else(|p| p.into_inner());
                        harness.resolves += 1;
                        let hwnd = if harness.duplicate || title == "Main" {
                            1
                        } else {
                            2
                        };
                        let process_path = if harness.wrong_path {
                            "wrong.exe".to_string()
                        } else {
                            path.to_string()
                        };
                        let window = PinWindow {
                            hwnd,
                            process_path,
                            process_id: 42,
                            visible: !harness.hidden,
                            minimized: harness.minimized,
                        };
                        harness
                            .resolving
                            .clone()
                            .map(|resolving| (resolving, window))
                    };
                    if let Some((resolving, window)) = resolving {
                        resolving();
                        Some(window)
                    } else {
                        let harness = resolve_harness.lock().unwrap_or_else(|p| p.into_inner());
                        let hwnd = if harness.duplicate || title == "Main" {
                            1
                        } else {
                            2
                        };
                        let process_path = if harness.wrong_path {
                            "wrong.exe".to_string()
                        } else {
                            path.to_string()
                        };
                        Some(PinWindow {
                            hwnd,
                            process_path,
                            process_id: 42,
                            visible: !harness.hidden,
                            minimized: harness.minimized,
                        })
                    }
                }),
                move_window: Arc::new(move |_window, force| {
                    let moving = {
                        let mut harness = move_harness.lock().unwrap_or_else(|p| p.into_inner());
                        harness.moves += 1;
                        harness.forced = force;
                        harness.moving.clone()
                    };
                    if let Some(moving) = moving {
                        moving();
                    }
                    true
                }),
            }
        }

        fn host(harness: &Arc<Mutex<Self>>) -> PinHost {
            let snapshot = Arc::clone(harness);
            let save = Arc::clone(harness);
            let view = Arc::clone(harness);
            let changed = Arc::clone(harness);
            PinHost {
                snapshot: Some(Arc::new(move || {
                    snapshot
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .state
                        .clone()
                })),
                save: Some(Arc::new(move |_before, main, sub| {
                    let mut harness = save.lock().unwrap_or_else(|p| p.into_inner());
                    if harness.error.is_empty() {
                        harness.state.main = main;
                        harness.state.sub = sub;
                    }
                    harness.error.clone()
                })),
                view: Some(Arc::new(move |main, sub| {
                    let mut harness = view.lock().unwrap_or_else(|p| p.into_inner());
                    harness.main_view = main;
                    harness.sub_view = sub;
                })),
                changed: Some(Arc::new(move || {
                    changed.lock().unwrap_or_else(|p| p.into_inner()).changes += 1;
                })),
                status: None,
                warning: None,
            }
        }
    }

    fn scheduling() -> bool {
        let harness = Harness::new();
        let pin = CenterPin::new(Harness::ports(&harness));
        pin.set_host(Harness::host(&harness));
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.error = "save failed".to_string();
        }
        pin.toggle(PinRole::Main, true);
        pin.tick();
        {
            let harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            if !check(
                !harness.main_view && !harness.state.main && harness.moves == 0,
                "failed preference save restores view and never moves",
            ) {
                return false;
            }
        }
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.error.clear();
            harness.state.movement_allowed = false;
        }
        pin.toggle(PinRole::Main, true);
        pin.tick();
        {
            let harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            if !check(
                harness.main_view && harness.state.main && harness.resolves == 0,
                "saving enabled preference during burst defers every native call",
            ) {
                return false;
            }
        }
        harness
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .state
            .movement_allowed = true;
        pin.tick();
        {
            let harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            if !check(
                harness.moves == 1 && harness.forced && harness.changes == 1,
                "deferred enable applies one forced correction when idle",
            ) {
                return false;
            }
        }
        for _ in 0..40 {
            pin.reconcile();
        }
        if !check(
            pin.timer_count() == 2,
            "reconcile retains only periodic and one coalesced queued timer",
        ) {
            return false;
        }
        pin.stop_repeating_timers();
        let before = harness.lock().unwrap_or_else(|p| p.into_inner()).moves;
        pin.drain_queued();
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 1,
            "forty reconcile calls yield one queued tick",
        ) {
            return false;
        }
        harness
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .state
            .blocked = true;
        pin.tick();
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 1,
            "transaction/editor gate suppresses movement",
        ) {
            return false;
        }
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.state.blocked = false;
            harness.hidden = true;
        }
        pin.tick();
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.hidden = false;
            harness.minimized = true;
        }
        pin.tick();
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.minimized = false;
            harness.wrong_path = true;
        }
        pin.tick();
        harness.lock().unwrap_or_else(|p| p.into_inner()).wrong_path = false;
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 1,
            "hidden/minimized/wrong-process candidates are ignored",
        ) {
            return false;
        }
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.state.sub = true;
            harness.state.sub_path = harness.state.main_path.clone();
            harness.duplicate = true;
        }
        pin.tick();
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 2,
            "main/sub sharing one HWND is moved once",
        ) {
            return false;
        }
        let generation = Arc::clone(&harness);
        harness.lock().unwrap_or_else(|p| p.into_inner()).resolving = Some(Arc::new(move || {
            generation
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .state
                .generation += 1;
        }));
        pin.tick();
        harness.lock().unwrap_or_else(|p| p.into_inner()).resolving = None;
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 2,
            "document change during lookup invalidates planned movement",
        ) {
            return false;
        }
        {
            let mut harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            harness.duplicate = false;
            harness.state.sub_path = "sub.exe".to_string();
        }
        let moving = Arc::clone(&harness);
        harness.lock().unwrap_or_else(|p| p.into_inner()).moving = Some(Arc::new(move || {
            moving
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .state
                .main_title = "changed".to_string();
        }));
        pin.tick();
        harness.lock().unwrap_or_else(|p| p.into_inner()).moving = None;
        if !check(
            harness.lock().unwrap_or_else(|p| p.into_inner()).moves == before + 3,
            "binding change after first move cancels remaining plan",
        ) {
            return false;
        }
        harness
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .state
            .global_default = true;
        pin.reconcile();
        {
            let harness = harness.lock().unwrap_or_else(|p| p.into_inner());
            if !check(
                !harness.main_view && !harness.sub_view,
                "global profile shows no center-pin options",
            ) {
                return false;
            }
        }
        if !check(
            !pin.repeating_timer_active() && !pin.queued_timer_active(),
            "global profile stops both timers",
        ) {
            return false;
        }

        let dead = Harness::new();
        let slot: Arc<Mutex<Option<Arc<CenterPin>>>> = Arc::new(Mutex::new(None));
        let owner = CenterPin::new(Harness::ports(&dead));
        owner.set_host(Harness::host(&dead));
        *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(Arc::clone(&owner));
        dead.lock().unwrap_or_else(|p| p.into_inner()).state.main = true;
        let retiring = Arc::clone(&slot);
        let retiring_owner = Arc::clone(&owner);
        dead.lock().unwrap_or_else(|p| p.into_inner()).resolving = Some(Arc::new(move || {
            retiring_owner.abandon();
            *retiring.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }));
        owner.tick();
        check(
            slot.lock().unwrap_or_else(|p| p.into_inner()).is_none()
                && dead.lock().unwrap_or_else(|p| p.into_inner()).moves == 0,
            "destroyed controller drops pending lookup safely",
        )
    }

    fn persistence() -> bool {
        let mut prefs = CenterPinPreferences::new();
        if !prefs.load_active() {
            eprintln!("Center pin FAILED: default preference writes are rejected");
            return false;
        }
        let default_id = prefs.active_id().to_string();
        let default_generation = prefs.generation();
        if !check(
            !prefs.save_center_pin(&default_id, default_generation, true, false),
            "default preference writes are rejected",
        ) {
            return false;
        }
        prefs.add_profile("center");
        if !prefs.load_active() {
            eprintln!("Center pin FAILED: editor/write gate blocks preference save");
            return false;
        }
        let epoch = prefs.generation();
        prefs.may_replace = false;
        prefs.may_write = false;
        if !check(
            !prefs.save_center_pin("center", epoch, true, false),
            "editor/write gate blocks preference save",
        ) {
            return false;
        }
        prefs.may_replace = true;
        prefs.may_write = true;
        prefs.locked = true;
        let saved = prefs.saved("center");
        if !check(
            !prefs.save_center_pin("center", epoch, true, false)
                && !prefs.runtime_main
                && !prefs.runtime_sub
                && saved == (false, false),
            "locked settings retain runtime/cache flags before publication",
        ) {
            return false;
        }
        prefs.locked = false;
        if !check(
            prefs.save_center_pin("center", epoch, true, true)
                && prefs.runtime_main
                && prefs.runtime_sub,
            "successful save publishes both runtime flags",
        ) {
            return false;
        }
        let fresh = prefs.saved("center");
        if !check(fresh == (true, true), "fresh manager reads saved options") {
            return false;
        }
        if !prefs.load_active()
            || !check(
                !prefs.save_center_pin("center", epoch, false, false),
                "old document epoch cannot save preferences",
            )
        {
            return false;
        }
        let generation = prefs.generation();
        check(
            prefs.save_center_pin("center", generation, false, false)
                && !prefs.runtime_main
                && !prefs.runtime_sub,
            "disable persists and publishes both flags",
        )
    }

    #[test]
    fn center_pin_matches_scripted_probe() {
        assert!(geometry() && scheduling() && persistence());
    }
}
