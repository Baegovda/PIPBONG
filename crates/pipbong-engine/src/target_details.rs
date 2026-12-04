//! Scripted target-window detail selection.
//! Real window enumeration and the foreground read stay in C++.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
#[cfg(test)]
use std::rc::Weak;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailBindings {
    pub main_title: String,
    pub main_process_path: String,
    pub sub_title: String,
    pub sub_process_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailRequest {
    pub bindings: DetailBindings,
    pub profile_id: String,
    pub global_default: bool,
    pub capture_owned_by_session: bool,
    pub allow_idle_updates: bool,
    pub defer_profile_refresh: bool,
    pub revision: i32,
    pub foreground: u64,
    pub pipbong_foreground: bool,
    pub remembered: u64,
    pub hint: u64,
}

impl Default for DetailRequest {
    fn default() -> Self {
        Self {
            bindings: DetailBindings::default(),
            profile_id: String::new(),
            global_default: true,
            capture_owned_by_session: false,
            allow_idle_updates: true,
            defer_profile_refresh: false,
            revision: 0,
            foreground: 0,
            pipbong_foreground: false,
            remembered: 0,
            hint: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WindowInfo {
    pub hwnd_value: u64,
    pub title: String,
    pub class_name: String,
    pub process_path: String,
    pub visible: bool,
    pub minimized: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub client_width: i32,
    pub client_height: i32,
    pub monitor_number: i32,
    pub monitor_width: i32,
    pub monitor_height: i32,
    pub monitor_dpi: i32,
    pub found: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DetailData {
    pub hwnd_text: String,
    pub title: String,
    pub class_name: String,
    pub process_name: String,
    pub process_path: String,
    pub state_text: String,
    pub frame_bounds: String,
    pub client_size: String,
    pub monitor: String,
    pub sub_target: bool,
    pub minimized: bool,
    pub visible: bool,
    pub monitor_dpi: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailState {
    GlobalDefault,
    #[default]
    Unbound,
    Stored,
    Live,
}

#[derive(Clone, Debug, Default)]
pub struct DetailResult {
    pub state: DetailState,
    pub hwnd: u64,
    pub sub_target: bool,
    pub stored_title: String,
    pub stored_process_path: String,
    pub info: WindowInfo,
    pub data: DetailData,
}

#[derive(Clone, Default)]
pub struct DetailHost {
    pub synchronize_idle_capture: Option<Rc<dyn Fn()>>,
    pub apply_idle_target: Option<Rc<dyn Fn(u64, bool)>>,
    pub update_process_path: Option<Rc<dyn Fn(&str, &str, &str, bool) -> bool>>,
    pub refresh_profiles: Option<Rc<dyn Fn()>>,
    pub workflow_scale_changed: Option<Rc<dyn Fn()>>,
    pub current: Option<Rc<dyn Fn(&DetailRequest) -> bool>>,
}

#[derive(Clone, Default)]
pub struct DetailPorts {
    pub exists: Option<Rc<dyn Fn(u64) -> bool>>,
    pub read: Option<Rc<dyn Fn(u64) -> Option<WindowInfo>>>,
    pub find_visible: Option<Rc<dyn Fn(&str, &str) -> u64>>,
    pub matches_scope: Option<Rc<dyn Fn(&str, u64, &DetailBindings, bool) -> bool>>,
}

struct Inner {
    host: DetailHost,
    ports: DetailPorts,
    refreshing: bool,
    client_width: i32,
    client_height: i32,
}

#[cfg(test)]
struct Link {
    state: Weak<RefCell<Inner>>,
    alive: Weak<Cell<bool>>,
}

#[cfg(test)]
impl Link {
    fn upgrade(&self) -> Option<TargetWindowDetails> {
        Some(TargetWindowDetails {
            state: self.state.upgrade()?,
            alive: self.alive.upgrade()?,
            owner: false,
        })
    }
}

pub struct TargetWindowDetails {
    state: Rc<RefCell<Inner>>,
    alive: Rc<Cell<bool>>,
    owner: bool,
}

impl Clone for TargetWindowDetails {
    fn clone(&self) -> Self {
        Self {
            state: Rc::clone(&self.state),
            alive: Rc::clone(&self.alive),
            owner: false,
        }
    }
}

impl Drop for TargetWindowDetails {
    fn drop(&mut self) {
        if self.owner {
            self.alive.set(false);
        }
    }
}

impl TargetWindowDetails {
    pub fn new(ports: DetailPorts) -> Self {
        Self {
            state: Rc::new(RefCell::new(Inner {
                host: DetailHost::default(),
                ports,
                refreshing: false,
                client_width: 0,
                client_height: 0,
            })),
            alive: Rc::new(Cell::new(true)),
            owner: true,
        }
    }

    pub fn set_host(&self, host: DetailHost) {
        self.state.borrow_mut().host = host;
    }

    #[cfg(test)]
    fn downgrade(&self) -> Link {
        Link {
            state: Rc::downgrade(&self.state),
            alive: Rc::downgrade(&self.alive),
        }
    }

    pub fn refresh(&self, request: &DetailRequest) -> DetailResult {
        {
            let mut inner = self.state.borrow_mut();
            if inner.refreshing {
                return DetailResult::default();
            }
            inner.refreshing = true;
        }
        let result = self.refresh_body(request);
        if self.alive.get() {
            self.state.borrow_mut().refreshing = false;
        }
        result
    }

    fn current_ok(&self, host: &DetailHost, expected: &DetailRequest) -> bool {
        if !self.alive.get() {
            return false;
        }
        let current = host
            .current
            .as_ref()
            .map(|current| current(expected))
            .unwrap_or(true);
        current && self.alive.get()
    }

    fn refresh_body(&self, request: &DetailRequest) -> DetailResult {
        let (host, ports) = {
            let inner = self.state.borrow();
            (inner.host.clone(), inner.ports.clone())
        };
        let mut expected = request.clone();
        if !self.current_ok(&host, &expected) {
            return DetailResult::default();
        }
        if request.global_default {
            let mut result = DetailResult::default();
            result.state = DetailState::GlobalDefault;
            return result;
        }
        let bindings = &request.bindings;
        if bindings.main_title.is_empty() && bindings.sub_title.is_empty() {
            return DetailResult::default();
        }
        let mut result = DetailResult {
            state: DetailState::Stored,
            sub_target: bindings.main_title.is_empty(),
            ..DetailResult::default()
        };
        if result.sub_target {
            result.stored_title = bindings.sub_title.clone();
            result.stored_process_path = bindings.sub_process_path.clone();
        } else {
            result.stored_title = bindings.main_title.clone();
            result.stored_process_path = bindings.main_process_path.clone();
        }
        let may_update = !request.capture_owned_by_session && request.allow_idle_updates;
        if may_update {
            if let Some(sync) = host.synchronize_idle_capture.clone() {
                sync();
            }
        }
        if !self.current_ok(&host, &expected) {
            return result;
        }
        let mut snaps: HashMap<u64, Option<WindowInfo>> = HashMap::new();
        let mut selected = false;
        if !request.pipbong_foreground {
            selected = self.accept(
                &host,
                &ports,
                request,
                &expected,
                &mut snaps,
                &mut result,
                request.foreground,
                false,
            );
        }
        if !selected && request.pipbong_foreground {
            selected = self.accept(
                &host,
                &ports,
                request,
                &expected,
                &mut snaps,
                &mut result,
                request.remembered,
                false,
            );
        }
        if !selected {
            selected = self.accept(
                &host,
                &ports,
                request,
                &expected,
                &mut snaps,
                &mut result,
                request.hint,
                false,
            );
        }
        if !selected && ports.find_visible.is_some() {
            let main = self.lookup(
                &host,
                &ports,
                &expected,
                &bindings.main_title,
                &bindings.main_process_path,
            );
            let sub = self.lookup(
                &host,
                &ports,
                &expected,
                &bindings.sub_title,
                &bindings.sub_process_path,
            );
            let main_info = if self
                .classify(&host, &ports, request, &expected, &mut snaps, main)
                .is_some()
            {
                self.read_info(&host, &ports, &expected, &mut snaps, main)
            } else {
                None
            };
            let sub_info = if self
                .classify(&host, &ports, request, &expected, &mut snaps, sub)
                .is_some()
            {
                self.read_info(&host, &ports, &expected, &mut snaps, sub)
            } else {
                None
            };
            let mut main_hwnd = main;
            let mut sub_hwnd = sub;
            if main_info.as_ref().is_none_or(|info| !info.visible) {
                main_hwnd = 0;
            }
            if sub_info.as_ref().is_none_or(|info| !info.visible) {
                sub_hwnd = 0;
            }
            let mut preferred = if sub_hwnd != 0 { sub_hwnd } else { main_hwnd };
            if main_hwnd != 0 && sub_hwnd != 0 && main_hwnd != sub_hwnd {
                if let (Some(main_info), Some(sub_info)) = (main_info, sub_info) {
                    if main_info.minimized != sub_info.minimized {
                        preferred = if main_info.minimized {
                            sub_hwnd
                        } else {
                            main_hwnd
                        };
                    } else if request.remembered == main_hwnd || request.remembered == sub_hwnd {
                        preferred = request.remembered;
                    }
                }
            }
            selected = self.accept(
                &host,
                &ports,
                request,
                &expected,
                &mut snaps,
                &mut result,
                preferred,
                true,
            );
        }
        if !selected {
            selected = self.accept(
                &host,
                &ports,
                request,
                &expected,
                &mut snaps,
                &mut result,
                request.remembered,
                false,
            );
        }
        if !selected || !self.current_ok(&host, &expected) {
            return result;
        }
        result.data = format_window_info(&result.info, result.sub_target);
        if may_update {
            if let Some(apply) = host.apply_idle_target.clone() {
                apply(result.hwnd, result.sub_target);
            }
            if !self.current_ok(&host, &expected) {
                return result;
            }
            let path = result.info.process_path.clone();
            let (old_path, title) = if result.sub_target {
                (
                    bindings.sub_process_path.clone(),
                    bindings.sub_title.clone(),
                )
            } else {
                (
                    bindings.main_process_path.clone(),
                    bindings.main_title.clone(),
                )
            };
            if !path.is_empty() && !path.eq_ignore_ascii_case(&old_path) {
                if let Some(update) = host.update_process_path.clone() {
                    let saved = update(&request.profile_id, &title, &path, result.sub_target);
                    if saved {
                        if result.sub_target {
                            expected.bindings.sub_process_path = path;
                        } else {
                            expected.bindings.main_process_path = path;
                        }
                    }
                    if !self.current_ok(&host, &expected) {
                        return result;
                    }
                    if saved && !result.sub_target && !request.defer_profile_refresh {
                        if let Some(refresh) = host.refresh_profiles.clone() {
                            refresh();
                        }
                    }
                    if !self.current_ok(&host, &expected) {
                        return result;
                    }
                }
            }
        }
        if !self.current_ok(&host, &expected) {
            return result;
        }
        let client_width = result.info.client_width;
        let client_height = result.info.client_height;
        let (previous_width, previous_height) = {
            let inner = self.state.borrow();
            (inner.client_width, inner.client_height)
        };
        if client_width > 0
            && client_height > 0
            && (client_width != previous_width || client_height != previous_height)
        {
            {
                let mut inner = self.state.borrow_mut();
                inner.client_width = client_width;
                inner.client_height = client_height;
            }
            if let Some(scale) = host.workflow_scale_changed.clone() {
                scale();
            }
        }
        result
    }

    fn lookup(
        &self,
        host: &DetailHost,
        ports: &DetailPorts,
        expected: &DetailRequest,
        title: &str,
        path: &str,
    ) -> u64 {
        if title.is_empty() || !self.current_ok(host, expected) {
            return 0;
        }
        let Some(find) = ports.find_visible.clone() else {
            return 0;
        };
        let found = find(title, path);
        if self.current_ok(host, expected) {
            found
        } else {
            0
        }
    }

    fn read_info(
        &self,
        host: &DetailHost,
        ports: &DetailPorts,
        expected: &DetailRequest,
        snaps: &mut HashMap<u64, Option<WindowInfo>>,
        hwnd: u64,
    ) -> Option<WindowInfo> {
        if !self.current_ok(host, expected) || hwnd == 0 {
            return None;
        }
        if let Some(cached) = snaps.get(&hwnd) {
            return cached.clone();
        }
        snaps.insert(hwnd, None);
        let exists = ports.exists.clone();
        let read = ports.read.clone();
        let present = exists.as_ref().map(|exists| exists(hwnd)).unwrap_or(false);
        if present && self.current_ok(host, expected) {
            if let Some(read) = read {
                if let Some(info) = read(hwnd) {
                    if self.current_ok(host, expected) {
                        snaps.insert(hwnd, Some(info));
                    }
                }
            }
        }
        snaps.get(&hwnd).cloned().flatten()
    }

    fn classify(
        &self,
        host: &DetailHost,
        ports: &DetailPorts,
        request: &DetailRequest,
        expected: &DetailRequest,
        snaps: &mut HashMap<u64, Option<WindowInfo>>,
        hwnd: u64,
    ) -> Option<bool> {
        let info = self.read_info(host, ports, expected, snaps, hwnd)?;
        let matches = ports.matches_scope.clone()?;
        let title = info.title.trim().to_string();
        let path = info.process_path;
        for sub in [true, false] {
            let binding = if sub {
                &request.bindings.sub_title
            } else {
                &request.bindings.main_title
            };
            let configured = if sub {
                &request.bindings.sub_process_path
            } else {
                &request.bindings.main_process_path
            };
            if binding.is_empty()
                || (!configured.is_empty() && !path.eq_ignore_ascii_case(configured))
            {
                continue;
            }
            if self.current_ok(host, expected)
                && matches(&title, hwnd, &request.bindings, sub)
                && self.current_ok(host, expected)
            {
                return Some(sub);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn accept(
        &self,
        host: &DetailHost,
        ports: &DetailPorts,
        request: &DetailRequest,
        expected: &DetailRequest,
        snaps: &mut HashMap<u64, Option<WindowInfo>>,
        result: &mut DetailResult,
        hwnd: u64,
        require_visible: bool,
    ) -> bool {
        let Some(role) = self.classify(host, ports, request, expected, snaps, hwnd) else {
            return false;
        };
        let Some(info) = self.read_info(host, ports, expected, snaps, hwnd) else {
            return false;
        };
        if require_visible && !info.visible {
            return false;
        }
        result.hwnd = hwnd;
        result.sub_target = role;
        result.info = info;
        result.state = DetailState::Live;
        true
    }
}

fn format_window_info(info: &WindowInfo, sub_target: bool) -> DetailData {
    let slash = info.process_path.rfind('\\');
    let process_name = if let Some(slash) = slash {
        info.process_path[slash + 1..].to_string()
    } else if info.process_path.is_empty() {
        "알 수 없음".to_string()
    } else {
        info.process_path.clone()
    };
    let state_text = if info.minimized {
        "● 최소화"
    } else if info.visible {
        "● 표시"
    } else {
        "● 숨김"
    };
    let monitor = if info.monitor_number > 0 && info.monitor_width > 0 && info.monitor_height > 0 {
        if info.monitor_dpi > 0 {
            let scale = (f64::from(info.monitor_dpi) * 100.0 / 96.0).round() as i32;
            format!(
                "{}번 · {}×{} · {}%",
                info.monitor_number, info.monitor_width, info.monitor_height, scale
            )
        } else {
            format!(
                "{}번 · {}×{}",
                info.monitor_number, info.monitor_width, info.monitor_height
            )
        }
    } else {
        "알 수 없음".to_string()
    };
    DetailData {
        hwnd_text: format!("0x{:x}", info.hwnd_value),
        title: if info.title.is_empty() {
            "(제목 없음)".to_string()
        } else {
            info.title.clone()
        },
        class_name: if info.class_name.is_empty() {
            "(없음)".to_string()
        } else {
            info.class_name.clone()
        },
        process_name,
        process_path: info.process_path.clone(),
        state_text: state_text.to_string(),
        frame_bounds: format!("{}×{} @ ({}, {})", info.width, info.height, info.x, info.y),
        client_size: format!("{}×{} px", info.client_width, info.client_height),
        monitor,
        sub_target,
        minimized: info.minimized,
        visible: info.visible,
        monitor_dpi: info.monitor_dpi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(message: &str) -> bool {
        eprintln!("Target details FAILED: {message}");
        false
    }

    struct Graph {
        windows: Rc<RefCell<HashMap<u64, WindowInfo>>>,
        reads: Rc<RefCell<HashMap<u64, i32>>>,
        idle: Rc<Cell<i32>>,
        applied: Rc<Cell<i32>>,
        saved: Rc<Cell<i32>>,
        lists: Rc<Cell<i32>>,
        scaled: Rc<Cell<i32>>,
        save_success: Rc<Cell<bool>>,
        main: Rc<Cell<u64>>,
        sub: Rc<Cell<u64>>,
    }

    impl Graph {
        fn new() -> Self {
            Self {
                windows: Rc::new(RefCell::new(HashMap::new())),
                reads: Rc::new(RefCell::new(HashMap::new())),
                idle: Rc::new(Cell::new(0)),
                applied: Rc::new(Cell::new(0)),
                saved: Rc::new(Cell::new(0)),
                lists: Rc::new(Cell::new(0)),
                scaled: Rc::new(Cell::new(0)),
                save_success: Rc::new(Cell::new(true)),
                main: Rc::new(Cell::new(0)),
                sub: Rc::new(Cell::new(0)),
            }
        }

        fn add(&self, hwnd: u64, title: &str, path: &str) {
            self.windows.borrow_mut().insert(
                hwnd,
                WindowInfo {
                    hwnd_value: hwnd,
                    title: format!("{title} live"),
                    class_name: format!("{title}Class"),
                    process_path: path.to_string(),
                    visible: true,
                    minimized: false,
                    x: -1904,
                    y: -1064,
                    width: 1280,
                    height: 720,
                    client_width: 1200,
                    client_height: 680,
                    monitor_number: 2,
                    monitor_width: 1920,
                    monitor_height: 1080,
                    monitor_dpi: 120,
                    found: true,
                },
            );
        }

        fn host(&self) -> DetailHost {
            let idle = Rc::clone(&self.idle);
            let applied = Rc::clone(&self.applied);
            let saved = Rc::clone(&self.saved);
            let lists = Rc::clone(&self.lists);
            let scaled = Rc::clone(&self.scaled);
            let save_success = Rc::clone(&self.save_success);
            DetailHost {
                synchronize_idle_capture: Some(Rc::new(move || idle.set(idle.get() + 1))),
                apply_idle_target: Some(Rc::new(move |_, _| applied.set(applied.get() + 1))),
                update_process_path: Some(Rc::new(move |_, _, _, _| {
                    saved.set(saved.get() + 1);
                    save_success.get()
                })),
                refresh_profiles: Some(Rc::new(move || lists.set(lists.get() + 1))),
                workflow_scale_changed: Some(Rc::new(move || scaled.set(scaled.get() + 1))),
                current: None,
            }
        }

        fn ports(&self) -> DetailPorts {
            let windows = Rc::clone(&self.windows);
            let reads = Rc::clone(&self.reads);
            let main = Rc::clone(&self.main);
            let sub = Rc::clone(&self.sub);
            let exists_windows = Rc::clone(&self.windows);
            let scope_windows = Rc::clone(&self.windows);
            DetailPorts {
                exists: Some(Rc::new(move |hwnd| {
                    exists_windows.borrow().contains_key(&hwnd)
                })),
                read: Some(Rc::new(move |hwnd| {
                    *reads.borrow_mut().entry(hwnd).or_insert(0) += 1;
                    let info = windows.borrow().get(&hwnd).cloned()?;
                    info.found.then_some(info)
                })),
                find_visible: Some(Rc::new(move |title, _| {
                    if title == "Game" {
                        main.get()
                    } else {
                        sub.get()
                    }
                })),
                matches_scope: Some(Rc::new(move |title, hwnd, bindings, sub_role| {
                    let binding = if sub_role {
                        &bindings.sub_title
                    } else {
                        &bindings.main_title
                    };
                    let path = if sub_role {
                        &bindings.sub_process_path
                    } else {
                        &bindings.main_process_path
                    };
                    if binding.is_empty() {
                        return false;
                    }
                    let window_path = scope_windows
                        .borrow()
                        .get(&hwnd)
                        .map(|info| info.process_path.clone())
                        .unwrap_or_default();
                    title.to_lowercase().contains(&binding.to_lowercase())
                        || (!path.is_empty() && window_path.eq_ignore_ascii_case(path))
                })),
            }
        }

        fn reads(&self, hwnd: u64) -> i32 {
            self.reads.borrow().get(&hwnd).copied().unwrap_or(0)
        }
    }

    fn probe() -> bool {
        let graph = Graph::new();
        let details = TargetWindowDetails::new(graph.ports());
        details.set_host(graph.host());
        let request = DetailRequest::default();
        let result = details.refresh(&request);
        if result.state != DetailState::GlobalDefault
            || !graph.reads.borrow().is_empty()
            || graph.idle.get() != 0
        {
            return fail("global profile performs no native reads or capture synchronization");
        }

        let mut request = DetailRequest {
            global_default: false,
            ..DetailRequest::default()
        };
        let result = details.refresh(&request);
        if result.state != DetailState::Unbound
            || !graph.reads.borrow().is_empty()
            || graph.idle.get() != 0
        {
            return fail("unbound profile cannot adopt ambient windows");
        }

        let original = DetailBindings {
            main_title: "Game".to_string(),
            main_process_path: r"C:\game.exe".to_string(),
            sub_title: "Launcher".to_string(),
            sub_process_path: r"C:\launcher.exe".to_string(),
        };
        request.bindings = original.clone();
        request.foreground = 1;
        request.profile_id = "profile-one".to_string();
        graph.add(1, "Game", r"C:\game.exe");
        graph.add(2, "Launcher", r"C:\launcher.exe");
        graph.add(3, "Game", r"C:\other.exe");
        graph.add(4, "Game", "");
        graph.main.set(1);
        graph.sub.set(2);
        let result = details.refresh(&request);
        if result.state != DetailState::Live
            || result.hwnd != 1
            || result.sub_target
            || result.data.frame_bounds != "1280×720 @ (-1904, -1064)"
            || result.data.monitor != "2번 · 1920×1080 · 125%"
            || result.data.process_name != "game.exe"
            || graph.idle.get() != 1
            || graph.applied.get() != 1
            || graph.saved.get() != 0
            || graph.scaled.get() != 1
            || graph.reads(1) != 1
        {
            return fail(
                "live main selection, formatting, one read per HWND and initial scale update",
            );
        }
        let _ = details.refresh(&request);
        if graph.scaled.get() != 1 {
            return fail("unchanged client size does not refresh editor");
        }

        request.pipbong_foreground = true;
        request.foreground = 0;
        request.remembered = 3;
        graph.main.set(1);
        graph.sub.set(0);
        let result = details.refresh(&request);
        if result.hwnd != 1 {
            return fail(
                "remembered same-title wrong process is rejected after profile change/reuse",
            );
        }
        graph.main.set(0);
        let result = details.refresh(&request);
        if result.state != DetailState::Stored
            || result.stored_title != "Game"
            || result.stored_process_path != r"C:\game.exe"
        {
            return fail("stale remembered handle cannot replace saved binding");
        }
        request.remembered = 4;
        request.hint = 3;
        graph.main.set(3);
        let result = details.refresh(&request);
        if result.state != DetailState::Stored {
            return fail(
                "unreadable configured process, wrong-process hint and invalid lookup are rejected",
            );
        }
        request.remembered = 2;
        request.hint = 0;
        graph.main.set(0);
        let result = details.refresh(&request);
        if result.state != DetailState::Live || !result.sub_target || !result.data.sub_target {
            return fail("remembered window role is reclassified against current bindings");
        }
        request.pipbong_foreground = false;
        request.remembered = 0;
        graph.main.set(1);
        graph.sub.set(2);
        graph.windows.borrow_mut().get_mut(&1).unwrap().minimized = true;
        let result = details.refresh(&request);
        if result.hwnd != 2 {
            return fail("visible non-minimized target wins fallback");
        }
        graph.windows.borrow_mut().get_mut(&1).unwrap().minimized = false;
        request.remembered = 1;
        let result = details.refresh(&request);
        if result.hwnd != 1 {
            return fail("remembered current target breaks equivalent fallback tie");
        }
        request.remembered = 0;
        graph.windows.borrow_mut().get_mut(&2).unwrap().visible = false;
        let result = details.refresh(&request);
        if result.hwnd != 1 {
            return fail("hidden enumerated window is rejected");
        }
        graph.windows.borrow_mut().get_mut(&2).unwrap().visible = true;
        request.foreground = 1;
        request.capture_owned_by_session = true;
        request.bindings.main_process_path.clear();
        let idle = graph.idle.get();
        let applied = graph.applied.get();
        let saved = graph.saved.get();
        let result = details.refresh(&request);
        if result.state != DetailState::Live
            || graph.idle.get() != idle
            || graph.applied.get() != applied
            || graph.saved.get() != saved
        {
            return fail(
                "running capture owner blocks every idle capture mutation and binding save",
            );
        }
        request.capture_owned_by_session = false;
        request.allow_idle_updates = false;
        let result = details.refresh(&request);
        if result.state != DetailState::Live
            || graph.idle.get() != idle
            || graph.applied.get() != applied
            || graph.saved.get() != saved
        {
            return fail("workspace transaction gate preserves read-only detail rendering without idle writes");
        }
        request.allow_idle_updates = true;
        let result = details.refresh(&request);
        if result.state != DetailState::Live
            || graph.saved.get() != saved + 1
            || graph.lists.get() != 1
        {
            return fail("missing process path can be learned for an existing binding while idle");
        }
        request.defer_profile_refresh = true;
        let _ = details.refresh(&request);
        if graph.lists.get() != 1 {
            return fail("deferred profile pipeline suppresses list refresh");
        }
        request.defer_profile_refresh = false;
        graph.save_success.set(false);
        let _ = details.refresh(&request);
        if graph.lists.get() != 1 {
            return fail("failed binding save does not report profile list refresh");
        }
        request.bindings = original.clone();
        request.foreground = 1;
        graph.windows.borrow_mut().get_mut(&1).unwrap().process_path = r"c:\GAME.exe".to_string();
        let saved = graph.saved.get();
        let result = details.refresh(&request);
        if result.state != DetailState::Live || graph.saved.get() != saved {
            return fail("process paths compare case insensitively");
        }
        graph.windows.borrow_mut().get_mut(&1).unwrap().found = false;
        graph.main.set(0);
        graph.sub.set(0);
        let result = details.refresh(&request);
        if result.state != DetailState::Stored {
            return fail("window disappearing or unreadable between ticks retains saved display");
        }

        for phase in 0..6 {
            let slot: Rc<RefCell<Option<TargetWindowDetails>>> = Rc::new(RefCell::new(None));
            let reached = Rc::new(Cell::new(false));
            let after = Rc::new(Cell::new(0));
            let visit: Rc<dyn Fn(i32)> = Rc::new({
                let slot = Rc::clone(&slot);
                let reached = Rc::clone(&reached);
                let after = Rc::clone(&after);
                move |step: i32| {
                    let empty = slot.borrow().is_none();
                    if empty {
                        after.set(after.get() + 1);
                    }
                    if step == phase {
                        reached.set(true);
                        slot.borrow_mut().take();
                    }
                }
            });
            let source = DetailRequest {
                global_default: false,
                profile_id: "owned".to_string(),
                foreground: 1,
                allow_idle_updates: true,
                bindings: DetailBindings {
                    main_title: "Game".to_string(),
                    ..DetailBindings::default()
                },
                ..DetailRequest::default()
            };
            let owned = Graph::new();
            owned.add(1, "Game", r"C:\game.exe");
            owned.main.set(1);
            let mut ports = owned.ports();
            let base = ports.read.clone().expect("read");
            let visit_read = Rc::clone(&visit);
            ports.read = Some(Rc::new(move |hwnd| {
                let info = base(hwnd);
                visit_read(1);
                info
            }));
            let owner = TargetWindowDetails::new(ports);
            let visit_sync = Rc::clone(&visit);
            let visit_apply = Rc::clone(&visit);
            let visit_save = Rc::clone(&visit);
            let visit_list = Rc::clone(&visit);
            let visit_scale = Rc::clone(&visit);
            owner.set_host(DetailHost {
                synchronize_idle_capture: Some(Rc::new(move || visit_sync(0))),
                apply_idle_target: Some(Rc::new(move |_, _| visit_apply(2))),
                update_process_path: Some(Rc::new(move |_, _, _, _| {
                    visit_save(3);
                    true
                })),
                refresh_profiles: Some(Rc::new(move || visit_list(4))),
                workflow_scale_changed: Some(Rc::new(move || visit_scale(5))),
                current: None,
            });
            let running = owner.clone();
            *slot.borrow_mut() = Some(owner);
            let _ = running.refresh(&source);
            if !reached.get() || slot.borrow().is_some() || after.get() != 0 {
                return fail(
                    "controller destruction in idle/read/apply/save/list/scale callback stops all later callbacks",
                );
            }
        }

        let link_graph = Graph::new();
        link_graph.add(1, "Game", r"C:\game.exe");
        link_graph.main.set(1);
        let nested = TargetWindowDetails::new(link_graph.ports());
        let link = nested.downgrade();
        let now = Rc::new(RefCell::new(DetailRequest {
            global_default: false,
            profile_id: "one".to_string(),
            foreground: 1,
            revision: 1,
            bindings: DetailBindings {
                main_title: "Game".to_string(),
                ..DetailBindings::default()
            },
            ..DetailRequest::default()
        }));
        let idle = Rc::clone(&link_graph.idle);
        let now_sync = Rc::clone(&now);
        let now_current = Rc::clone(&now);
        nested.set_host(DetailHost {
            synchronize_idle_capture: Some(Rc::new(move || {
                idle.set(idle.get() + 1);
                if let Some(again) = link.upgrade() {
                    let source = now_sync.borrow().clone();
                    let _ = again.refresh(&source);
                }
                now_sync.borrow_mut().revision = 2;
            })),
            current: Some(Rc::new(move |expected| {
                let now = now_current.borrow();
                expected.profile_id == now.profile_id
                    && expected.revision == now.revision
                    && expected.bindings.main_process_path == now.bindings.main_process_path
            })),
            ..link_graph.host()
        });
        let source = now.borrow().clone();
        let result = nested.refresh(&source);
        if link_graph.idle.get() != 1
            || !link_graph.reads.borrow().is_empty()
            || link_graph.applied.get() != 0
            || link_graph.saved.get() != 0
        {
            return fail(
                "nested refresh is coalesced and source replacement prevents later reads/writes",
            );
        }
        let _ = result;

        *now.borrow_mut() = source.clone();
        let idle = Rc::clone(&link_graph.idle);
        let saved = Rc::clone(&link_graph.saved);
        let now_save = Rc::clone(&now);
        let now_current = Rc::clone(&now);
        nested.set_host(DetailHost {
            synchronize_idle_capture: Some(Rc::new(move || idle.set(idle.get() + 1))),
            update_process_path: Some(Rc::new(move |_, _, path, _| {
                saved.set(saved.get() + 1);
                now_save.borrow_mut().bindings.main_process_path = path.to_string();
                true
            })),
            current: Some(Rc::new(move |expected| {
                let now = now_current.borrow();
                expected.profile_id == now.profile_id
                    && expected.revision == now.revision
                    && expected.bindings.main_process_path == now.bindings.main_process_path
            })),
            ..link_graph.host()
        });
        let _ = nested.refresh(&source);
        if link_graph.saved.get() != 1
            || link_graph.lists.get() != 1
            || link_graph.scaled.get() != 1
        {
            return fail("own successful process-path healing updates expected source before list/scale callbacks");
        }
        true
    }

    #[test]
    fn target_details_matches_scripted_probe() {
        assert!(probe());
    }
}
