//! Which window a run captures. Behavior matches `CaptureTargetController`.
//! Enumerating real windows and writing the shared capture target stay with the host.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use pipbong_policy::{
    prefer_sub_title, should_adopt_capture_target, CaptureTargetScope, FeatureRunMode,
    ProfileBindings, SessionRunPolicyInput, TriggerSessionPhase,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureWindow {
    pub hwnd: u64,
    pub title: String,
    pub path: String,
    pub process_id: u32,
    pub visible: bool,
    pub minimized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptureSelection {
    pub title: String,
    pub path: String,
    pub hwnd: u64,
    pub sub: bool,
    pub foreground: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureApplied {
    pub bindings: ProfileBindings,
    pub target: CaptureSelection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureProfile {
    pub id: String,
    pub is_default: bool,
    pub main_title: String,
    pub sub_title: String,
    pub main_process: String,
    pub sub_process: String,
    pub run_without_target: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileCatalog {
    pub active_id: String,
    pub active_run_without_target: bool,
    pub profiles: Vec<CaptureProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptureForeground {
    pub hwnd: u64,
    pub title: String,
    pub pipbong: bool,
    pub shell_transient: bool,
}

#[derive(Clone)]
pub struct CapturePorts {
    pub read: Rc<dyn Fn(u64) -> Option<CaptureWindow>>,
    pub find: Rc<dyn Fn(&str, &str) -> Option<CaptureWindow>>,
    pub apply: Rc<dyn Fn(&CaptureApplied)>,
}

#[derive(Clone, Default)]
pub struct CaptureHost {
    pub main_title: Option<Rc<dyn Fn() -> String>>,
    pub foreground: Option<Rc<dyn Fn() -> CaptureForeground>>,
    pub foreground_allowed: Option<Rc<dyn Fn(&str) -> bool>>,
    pub may_apply: Option<Rc<dyn Fn() -> bool>>,
    pub feature: Option<Rc<dyn Fn(&CaptureSession) -> Option<CaptureFeature>>>,
    pub remember: Option<Rc<dyn Fn(u64, &str)>>,
    pub monitor_changed: Option<Rc<dyn Fn()>>,
    pub session_changed: Option<Rc<dyn Fn(&CaptureSession)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureFeature {
    pub scope: CaptureTargetScope,
    pub run_mode: FeatureRunMode,
    pub trigger_without_foreground: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureSession {
    pub profile_id: String,
    pub running_mode: FeatureRunMode,
    pub trigger_phase: TriggerSessionPhase,
    pub locked_title: String,
    pub locked_path: String,
    pub has_context: bool,
    pub context_title: String,
    pub context_path: String,
    pub engine_running: bool,
    pub hold_lane: bool,
}

pub struct CaptureTarget {
    catalog: Rc<RefCell<ProfileCatalog>>,
    ports: CapturePorts,
    host: RefCell<CaptureHost>,
    sessions: RefCell<Option<Rc<RefCell<HashMap<String, CaptureSession>>>>>,
}

struct RefreshEffects {
    changed: bool,
    watch: bool,
}

pub fn process_path_for_title(
    main_title: &str,
    sub_title: &str,
    main_path: &str,
    sub_path: &str,
    scope: CaptureTargetScope,
    target_title: &str,
) -> String {
    let title = target_title.trim();
    let main = main_title.trim();
    let sub = sub_title.trim();
    if scope == CaptureTargetScope::Auto && !main.is_empty() && eq_ci(title, main) {
        return main_path.to_string();
    }
    if scope == CaptureTargetScope::Auto && !sub.is_empty() && eq_ci(title, sub) {
        return sub_path.to_string();
    }
    if scope == CaptureTargetScope::Auto
        && !main.is_empty()
        && !sub.is_empty()
        && contains_ci(title, main)
        && contains_ci(title, sub)
    {
        return if utf16_len(sub) > utf16_len(main) {
            sub_path.to_string()
        } else {
            main_path.to_string()
        };
    }
    let sub_role = scope == CaptureTargetScope::SubOnly
        || (scope == CaptureTargetScope::Auto
            && !sub_title.is_empty()
            && contains_ci(target_title, sub_title));
    if sub_role {
        sub_path.to_string()
    } else {
        main_path.to_string()
    }
}

impl CaptureTarget {
    pub fn new(catalog: Rc<RefCell<ProfileCatalog>>, ports: CapturePorts) -> Self {
        Self {
            catalog,
            ports,
            host: RefCell::new(CaptureHost::default()),
            sessions: RefCell::new(None),
        }
    }

    pub fn set_host(&self, host: CaptureHost) {
        *self.host.borrow_mut() = host;
    }

    pub fn set_sessions(&self, sessions: Rc<RefCell<HashMap<String, CaptureSession>>>) {
        *self.sessions.borrow_mut() = Some(sessions);
    }

    pub fn bindings(&self, profile_id: &str) -> ProfileBindings {
        let (requested, is_active, stored) = {
            let catalog = self.catalog.borrow();
            let requested = if profile_id.is_empty() {
                catalog.active_id.clone()
            } else {
                profile_id.to_string()
            };
            let stored = catalog
                .profiles
                .iter()
                .find(|profile| profile.id == requested)
                .cloned();
            let is_active = requested == catalog.active_id;
            (requested, is_active, stored)
        };
        let active_is_default = stored
            .as_ref()
            .map(|profile| profile.is_default)
            .unwrap_or(true);
        if active_is_default {
            return ProfileBindings {
                active_profile_id: requested,
                active_is_default: true,
                main_binding: String::new(),
                sub_binding: String::new(),
                main_process_path: String::new(),
                sub_process_path: String::new(),
            };
        }
        let stored = stored.expect("non-default profile");
        let main_title = self.host.borrow().main_title.clone();
        let main_binding = if is_active {
            if let Some(title) = main_title {
                title().trim().to_string()
            } else {
                stored.main_title.trim().to_string()
            }
        } else {
            stored.main_title.trim().to_string()
        };
        ProfileBindings {
            active_profile_id: requested,
            active_is_default: false,
            main_binding,
            sub_binding: stored.sub_title.trim().to_string(),
            main_process_path: stored.main_process.clone(),
            sub_process_path: stored.sub_process.clone(),
        }
    }

    pub fn effective(&self) -> String {
        let value = self.bindings("");
        if let Some(chosen) = self.foreground(&value) {
            return chosen.title;
        }
        if value.main_binding.is_empty() {
            value.sub_binding
        } else {
            value.main_binding
        }
    }

    pub fn lookup(&self) -> String {
        let value = self.bindings("");
        if value.main_binding.is_empty() {
            value.sub_binding
        } else {
            value.main_binding
        }
    }

    pub fn resolve(&self, scope: CaptureTargetScope, background: bool, profile_id: &str) -> String {
        self.choose(scope, background, profile_id).title
    }

    pub fn choose(
        &self,
        scope: CaptureTargetScope,
        background: bool,
        profile_id: &str,
    ) -> CaptureSelection {
        let value = self.bindings(profile_id);
        if value.active_is_default {
            return CaptureSelection::default();
        }
        if scope == CaptureTargetScope::MainOnly {
            return selected(&value, false, 0, false);
        }
        if scope == CaptureTargetScope::SubOnly {
            return selected(&value, true, 0, false);
        }
        let without = self.run_without(&value.active_profile_id);
        let allowed = self.host.borrow().foreground_allowed.clone();
        if !without && !background {
            if let Some(allowed) = allowed {
                if !allowed(&value.active_profile_id) {
                    return CaptureSelection::default();
                }
            }
        }
        if let Some(chosen) = self.foreground(&value) {
            return chosen;
        }
        if let Some(window) = self.visible(&value.main_binding, &value.main_process_path, false) {
            return selected(&value, false, window.hwnd, false);
        }
        if let Some(window) = self.visible(&value.sub_binding, &value.sub_process_path, false) {
            return selected(&value, true, window.hwnd, false);
        }
        CaptureSelection::default()
    }

    pub fn background_visible(&self, scope: CaptureTargetScope, profile_id: &str) -> bool {
        let chosen = self.choose(scope, true, profile_id);
        self.visible(&chosen.title, &chosen.path, false).is_some()
    }

    pub fn adopt_foreground(&self) -> bool {
        let value = self.bindings("");
        let Some(chosen) = self.foreground(&value) else {
            return false;
        };
        self.apply(&value, &chosen);
        self.remember_foreground(chosen.hwnd);
        self.refresh_monitors();
        true
    }

    pub fn apply_title(&self, title: &str) {
        let value = self.bindings("");
        let mut chosen = CaptureSelection::default();
        chosen.title = if value.active_is_default {
            String::new()
        } else {
            title.to_string()
        };
        chosen.path = path_for_title(&value, CaptureTargetScope::Auto, &chosen.title);
        if let Some(window) = self.visible(&chosen.title, &chosen.path, true) {
            chosen.hwnd = window.hwnd;
        }
        self.apply(&value, &chosen);
    }

    pub fn sync(&self) {
        let value = self.bindings("");
        let chosen = if let Some(chosen) = self.foreground(&value) {
            chosen
        } else {
            let mut fallback = CaptureSelection::default();
            fallback.title = self.resolve(CaptureTargetScope::Auto, false, "");
            if fallback.title.is_empty() {
                fallback.title = self.lookup();
            }
            fallback.path = path_for_title(&value, CaptureTargetScope::Auto, &fallback.title);
            if let Some(window) = self.visible(&fallback.title, &fallback.path, true) {
                fallback.hwnd = window.hwnd;
            }
            fallback
        };
        let foreground = chosen.foreground;
        let hwnd = chosen.hwnd;
        self.apply(&value, &chosen);
        if foreground {
            self.remember_foreground(hwnd);
        }
        self.refresh_monitors();
    }

    pub fn refresh_session(&self, session: &mut CaptureSession, feature: &CaptureFeature) -> bool {
        let effects = self.mutate(session, feature);
        self.publish(session, &effects);
        effects.changed
    }

    pub fn session_title_for_run(&self, session: &mut CaptureSession, refresh: bool) -> String {
        if !refresh && !session.locked_title.is_empty() {
            return session.locked_title.clone();
        }
        let feature = {
            let callback = self.host.borrow().feature.clone();
            callback.and_then(|callback| callback(session))
        };
        self.session_title(session, feature.as_ref(), refresh)
    }

    pub fn session_title(
        &self,
        session: &mut CaptureSession,
        feature: Option<&CaptureFeature>,
        refresh: bool,
    ) -> String {
        if let Some(feature) = feature {
            if refresh {
                self.refresh_session(session, feature);
            }
        }
        if !session.locked_title.is_empty() {
            return session.locked_title.clone();
        }
        let Some(feature) = feature else {
            return String::new();
        };
        let background =
            feature.run_mode == FeatureRunMode::Trigger && feature.trigger_without_foreground;
        self.resolve(feature.scope, background, &session.profile_id)
    }

    fn run_without(&self, profile_id: &str) -> bool {
        let catalog = self.catalog.borrow();
        if profile_id == catalog.active_id {
            return catalog.active_run_without_target;
        }
        catalog
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .map(|profile| profile.run_without_target)
            .unwrap_or(false)
    }

    fn foreground(&self, value: &ProfileBindings) -> Option<CaptureSelection> {
        if value.active_is_default {
            return None;
        }
        let foreground = self.host.borrow().foreground.clone()?;
        let state = foreground();
        if state.pipbong || state.shell_transient || state.hwnd == 0 {
            return None;
        }
        let live = (self.ports.read)(state.hwnd)?;
        let role = classify(value, &live)?;
        Some(selected(value, role, live.hwnd, true))
    }

    fn visible(&self, title: &str, path: &str, allow_minimized: bool) -> Option<CaptureWindow> {
        if title.is_empty() {
            return None;
        }
        let window = (self.ports.find)(title, path)?;
        if window.hwnd == 0 || !window.visible || (!allow_minimized && window.minimized) {
            return None;
        }
        if !path.is_empty() && !eq_ci(path, &window.path) {
            return None;
        }
        if path.is_empty() && !contains_ci(&window.title, title) {
            return None;
        }
        Some(window)
    }

    fn apply(&self, value: &ProfileBindings, chosen: &CaptureSelection) {
        if !self.may_apply() {
            return;
        }
        (self.ports.apply)(&CaptureApplied {
            bindings: value.clone(),
            target: chosen.clone(),
        });
    }

    fn may_apply(&self) -> bool {
        let callback = self.host.borrow().may_apply.clone();
        match callback {
            None => true,
            Some(callback) => callback(),
        }
    }

    fn remember_foreground(&self, hwnd: u64) {
        let (remember, foreground) = {
            let host = self.host.borrow();
            (host.remember.clone(), host.foreground.clone())
        };
        let (Some(remember), Some(foreground)) = (remember, foreground) else {
            return;
        };
        let state = foreground();
        remember(hwnd, &state.title);
    }

    fn mutate(&self, session: &mut CaptureSession, feature: &CaptureFeature) -> RefreshEffects {
        let value = self.bindings(&session.profile_id);
        let watch = session.running_mode == FeatureRunMode::Trigger
            && session.trigger_phase == TriggerSessionPhase::Monitoring;
        let candidate = self.choose(
            feature.scope,
            watch && feature.trigger_without_foreground,
            &value.active_profile_id,
        );
        if candidate.title.is_empty() {
            return RefreshEffects {
                changed: false,
                watch,
            };
        }
        let locked_path = if session.locked_path.is_empty() {
            path_for_title(&value, feature.scope, &session.locked_title)
        } else {
            session.locked_path.clone()
        };
        let missing = !session.locked_title.is_empty()
            && self
                .visible(&session.locked_title, &locked_path, true)
                .is_none();
        let input = SessionRunPolicyInput {
            running_mode: session.running_mode,
            trigger_phase: session.trigger_phase,
            engine_running: session.engine_running || session.hold_lane,
            ..SessionRunPolicyInput::default()
        };
        if feature.scope != CaptureTargetScope::Auto && !session.locked_title.is_empty() {
            return RefreshEffects {
                changed: false,
                watch,
            };
        }
        let differs =
            session.locked_title != candidate.title || session.locked_path != candidate.path;
        if !should_adopt_capture_target(&input, session.locked_title.is_empty(), missing, differs)
            || !differs
        {
            return RefreshEffects {
                changed: false,
                watch,
            };
        }
        session.locked_title = candidate.title;
        session.locked_path = candidate.path;
        if session.has_context {
            session.context_title = session.locked_title.clone();
            session.context_path = session.locked_path.clone();
        }
        RefreshEffects {
            changed: true,
            watch,
        }
    }

    fn publish(&self, session: &CaptureSession, effects: &RefreshEffects) {
        if !effects.changed {
            return;
        }
        let (session_changed, monitor_changed) = {
            let host = self.host.borrow();
            (host.session_changed.clone(), host.monitor_changed.clone())
        };
        if let Some(callback) = session_changed {
            callback(session);
        }
        if effects.watch {
            if let Some(callback) = monitor_changed {
                callback();
            }
        }
    }

    fn refresh_monitors(&self) {
        let Some(sessions) = self.sessions.borrow().clone() else {
            return;
        };
        let ids: Vec<String> = sessions
            .borrow()
            .iter()
            .filter(|(_, session)| {
                session.running_mode == FeatureRunMode::Trigger
                    && session.trigger_phase == TriggerSessionPhase::Monitoring
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(mut session) = sessions.borrow().get(&id).cloned() else {
                continue;
            };
            let feature = {
                let callback = self.host.borrow().feature.clone();
                callback.and_then(|callback| callback(&session))
            };
            let Some(feature) = feature else {
                continue;
            };
            let effects = self.mutate(&mut session, &feature);
            sessions.borrow_mut().insert(id, session.clone());
            self.publish(&session, &effects);
        }
    }
}

fn selected(value: &ProfileBindings, sub: bool, hwnd: u64, foreground: bool) -> CaptureSelection {
    CaptureSelection {
        title: if sub {
            value.sub_binding.clone()
        } else {
            value.main_binding.clone()
        },
        path: if sub {
            value.sub_process_path.clone()
        } else {
            value.main_process_path.clone()
        },
        hwnd,
        sub,
        foreground,
    }
}

fn classify(value: &ProfileBindings, window: &CaptureWindow) -> Option<bool> {
    if window.hwnd == 0 || !window.visible || window.minimized {
        return None;
    }
    let matches = |title: &str, path: &str| {
        !title.is_empty()
            && if path.is_empty() {
                contains_ci(&window.title, title)
            } else {
                eq_ci(path, &window.path)
            }
    };
    let main = matches(&value.main_binding, &value.main_process_path);
    let sub = matches(&value.sub_binding, &value.sub_process_path);
    if !main && !sub {
        return None;
    }
    if main && sub {
        return Some(prefer_sub_title(
            &window.title,
            &value.main_binding,
            &value.sub_binding,
        ));
    }
    Some(sub)
}

fn path_for_title(value: &ProfileBindings, scope: CaptureTargetScope, title: &str) -> String {
    process_path_for_title(
        &value.main_binding,
        &value.sub_binding,
        &value.main_process_path,
        &value.sub_process_path,
        scope,
        title,
    )
}

fn eq_ci(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipbong_policy::{heal_profile_bindings, ForegroundSnapshot, LinkedProfile};

    struct Fix {
        windows: HashMap<u64, CaptureWindow>,
        fg: CaptureForeground,
        main: String,
        allowed: bool,
        write: bool,
        wrong_lookup: bool,
        applies: i32,
        notifications: i32,
        last: Option<CaptureApplied>,
    }

    fn window(
        hwnd: u64,
        title: &str,
        path: &str,
        process_id: u32,
        minimized: bool,
    ) -> CaptureWindow {
        CaptureWindow {
            hwnd,
            title: title.to_string(),
            path: path.to_string(),
            process_id,
            visible: true,
            minimized,
        }
    }

    fn expect(value: bool, message: &str) {
        if !value {
            panic!("Capture target FAILED: {message}");
        }
    }

    fn profile(
        id: &str,
        main_title: &str,
        main_path: &str,
        sub_title: &str,
        sub_path: &str,
    ) -> CaptureProfile {
        CaptureProfile {
            id: id.to_string(),
            is_default: false,
            main_title: main_title.to_string(),
            sub_title: sub_title.to_string(),
            main_process: main_path.to_string(),
            sub_process: sub_path.to_string(),
            run_without_target: false,
        }
    }

    #[test]
    fn capture_target_matches_scripted_windows() {
        let catalog = Rc::new(RefCell::new(ProfileCatalog {
            active_id: "default".to_string(),
            active_run_without_target: false,
            profiles: vec![CaptureProfile {
                id: "default".to_string(),
                is_default: true,
                main_title: String::new(),
                sub_title: String::new(),
                main_process: String::new(),
                sub_process: String::new(),
                run_without_target: false,
            }],
        }));
        let fix = Rc::new(RefCell::new(Fix {
            windows: HashMap::new(),
            fg: CaptureForeground::default(),
            main: "GameWindow".to_string(),
            allowed: true,
            write: true,
            wrong_lookup: false,
            applies: 0,
            notifications: 0,
            last: None,
        }));
        {
            let mut fix = fix.borrow_mut();
            fix.windows
                .insert(1, window(1, "GameWindow", "main.exe", 11, false));
            fix.windows
                .insert(2, window(2, "Game", "sub.exe", 22, false));
            fix.windows
                .insert(3, window(3, "GameWindow", "wrong.exe", 33, false));
            fix.fg.hwnd = 1;
        }
        let ports = {
            let read_fix = Rc::clone(&fix);
            let find_fix = Rc::clone(&fix);
            let apply_fix = Rc::clone(&fix);
            CapturePorts {
                read: Rc::new(move |hwnd| read_fix.borrow().windows.get(&hwnd).cloned()),
                find: Rc::new(move |title, path| {
                    let fix = find_fix.borrow();
                    if fix.wrong_lookup {
                        return fix.windows.get(&3).cloned();
                    }
                    fix.windows
                        .values()
                        .find(|window| {
                            let title_ok = if path.is_empty() {
                                contains_ci(&window.title, title)
                            } else {
                                eq_ci(&window.path, path)
                            };
                            title_ok && window.visible
                        })
                        .cloned()
                }),
                apply: Rc::new(move |applied| {
                    let mut fix = apply_fix.borrow_mut();
                    fix.applies += 1;
                    fix.last = Some(applied.clone());
                }),
            }
        };
        let controller = CaptureTarget::new(Rc::clone(&catalog), ports);
        let host_for = |fix: &Rc<RefCell<Fix>>| {
            let main = Rc::clone(fix);
            let fg = Rc::clone(fix);
            let allowed = Rc::clone(fix);
            let write = Rc::clone(fix);
            let changed = Rc::clone(fix);
            CaptureHost {
                main_title: Some(Rc::new(move || main.borrow().main.clone())),
                foreground: Some(Rc::new(move || fg.borrow().fg.clone())),
                foreground_allowed: Some(Rc::new(move |_| allowed.borrow().allowed)),
                may_apply: Some(Rc::new(move || write.borrow().write)),
                monitor_changed: Some(Rc::new(move || {
                    changed.borrow_mut().notifications += 1;
                })),
                ..CaptureHost::default()
            }
        };
        controller.set_host(host_for(&fix));
        expect(
            controller
                .choose(CaptureTargetScope::Auto, false, "")
                .title
                .is_empty()
                && controller.bindings("").main_binding.is_empty(),
            "global profile never acquires an ambient target",
        );
        catalog.borrow_mut().profiles.push(profile(
            "owner",
            "GameWindow",
            "main.exe",
            "Game",
            "sub.exe",
        ));
        catalog
            .borrow_mut()
            .profiles
            .push(profile("other", "", "", "", ""));
        catalog.borrow_mut().active_id = "owner".to_string();
        let chosen = controller.choose(CaptureTargetScope::Auto, false, "");
        expect(
            chosen.title == "GameWindow" && chosen.path == "main.exe" && !chosen.sub,
            "main title containing sub text retains main executable",
        );
        expect(
            process_path_for_title(
                "GameWindow",
                "Game",
                "main.exe",
                "sub.exe",
                CaptureTargetScope::Auto,
                "GameWindow",
            ) == "main.exe"
                && process_path_for_title(
                    "GameWindow",
                    "Game",
                    "main.exe",
                    "sub.exe",
                    CaptureTargetScope::Auto,
                    " gameWINDOW ",
                ) == "main.exe"
                && process_path_for_title(
                    "GameWindow",
                    "Game",
                    "main.exe",
                    "sub.exe",
                    CaptureTargetScope::Auto,
                    "GameWindow - client",
                ) == "main.exe",
            "legacy title-to-path routing prefers exact/specific main binding over shorter sub text",
        );
        fix.borrow_mut().fg.hwnd = 3;
        fix.borrow_mut().allowed = false;
        expect(
            controller
                .choose(CaptureTargetScope::Auto, false, "")
                .title
                .is_empty()
                && controller.choose(CaptureTargetScope::Auto, true, "").path == "main.exe",
            "wrong foreground blocks normal auto but explicit background mode finds constrained visible target",
        );
        fix.borrow_mut().wrong_lookup = true;
        expect(
            !controller.background_visible(CaptureTargetScope::MainOnly, ""),
            "background visibility cannot accept another program sharing its title",
        );
        fix.borrow_mut().wrong_lookup = false;
        fix.borrow_mut().allowed = true;
        fix.borrow_mut().fg.hwnd = 0;
        fix.borrow_mut().windows.get_mut(&1).unwrap().minimized = true;
        expect(
            controller.choose(CaptureTargetScope::Auto, false, "").path == "sub.exe",
            "minimized main yields to visible sub",
        );
        fix.borrow_mut().windows.get_mut(&1).unwrap().minimized = false;
        fix.borrow_mut().write = false;
        controller.sync();
        expect(
            fix.borrow().applies == 0,
            "capture owner guard blocks global writes",
        );
        fix.borrow_mut().write = true;
        controller.sync();
        expect(
            fix.borrow()
                .last
                .as_ref()
                .map(|applied| applied.target.path.as_str())
                == Some("main.exe"),
            "idle capture applies coherent title/process",
        );
        fix.borrow_mut().windows.remove(&1);
        fix.borrow_mut().windows.remove(&2);
        controller.apply_title("GameWindow");
        expect(
            fix.borrow()
                .last
                .as_ref()
                .map(|applied| applied.target.hwnd)
                == Some(0),
            "unresolved target explicitly clears stale HWND",
        );

        fix.borrow_mut().main = "Same".to_string();
        {
            let mut catalog = catalog.borrow_mut();
            let owner = catalog
                .profiles
                .iter_mut()
                .find(|profile| profile.id == "owner")
                .unwrap();
            owner.main_title = "Same".to_string();
            owner.main_process = "main.exe".to_string();
            owner.sub_title = "Same".to_string();
            owner.sub_process = "sub.exe".to_string();
        }
        fix.borrow_mut()
            .windows
            .insert(1, window(1, "Same", "main.exe", 11, false));
        fix.borrow_mut()
            .windows
            .insert(2, window(2, "Same", "sub.exe", 22, false));
        fix.borrow_mut().fg.hwnd = 2;
        let chosen = controller.choose(CaptureTargetScope::Auto, false, "");
        expect(
            chosen.title == "Same" && chosen.path == "sub.exe" && chosen.sub,
            "identical titles carry the selected executable rather than re-inferring it",
        );
        let feature = Rc::new(RefCell::new(CaptureFeature {
            scope: CaptureTargetScope::Auto,
            run_mode: FeatureRunMode::Trigger,
            trigger_without_foreground: true,
        }));
        let mut session = CaptureSession {
            profile_id: "owner".to_string(),
            running_mode: FeatureRunMode::Trigger,
            trigger_phase: TriggerSessionPhase::Monitoring,
            locked_title: "Same".to_string(),
            locked_path: "main.exe".to_string(),
            has_context: true,
            context_title: "Same".to_string(),
            context_path: "main.exe".to_string(),
            engine_running: false,
            hold_lane: false,
        };
        expect(
            controller.refresh_session(&mut session, &feature.borrow())
                && session.context_title == "Same"
                && session.context_path == "sub.exe",
            "same-title trigger migration atomically updates its executable",
        );
        {
            let mut catalog = catalog.borrow_mut();
            let other = catalog
                .profiles
                .iter_mut()
                .find(|profile| profile.id == "other")
                .unwrap();
            other.main_title = "Second".to_string();
            other.main_process = "second.exe".to_string();
            catalog.active_id = "other".to_string();
        }
        fix.borrow_mut().main = "Second".to_string();
        fix.borrow_mut()
            .windows
            .insert(4, window(4, "Second", "second.exe", 44, false));
        fix.borrow_mut().fg.hwnd = 1;
        let sessions = Rc::new(RefCell::new(HashMap::from([(
            "watch".to_string(),
            session,
        )])));
        let feature_cb = Rc::clone(&feature);
        let mut host = host_for(&fix);
        host.feature = Some(Rc::new(move |_| Some(feature_cb.borrow().clone())));
        controller.set_host(host);
        controller.set_sessions(Rc::clone(&sessions));
        fix.borrow_mut().write = false;
        let old_applies = fix.borrow().applies;
        let old_notifications = fix.borrow().notifications;
        controller.sync();
        expect(
            sessions.borrow().get("watch").unwrap().locked_path == "main.exe"
                && fix.borrow().applies == old_applies
                && fix.borrow().notifications == old_notifications + 1,
            "background owner session uses its own main/sub settings while active profile differs; global capture remains unchanged",
        );
        {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            running.running_mode = FeatureRunMode::RepeatCount;
            feature.borrow_mut().run_mode = FeatureRunMode::RepeatCount;
            running.engine_running = true;
        }
        fix.borrow_mut().windows.remove(&1);
        fix.borrow_mut().fg.hwnd = 2;
        let stable = {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            !controller.refresh_session(running, &feature.borrow())
                && running.locked_path == "main.exe"
        };
        {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            running.engine_running = false;
        }
        let adopted = {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            controller.refresh_session(running, &feature.borrow())
                && running.context_path == "sub.exe"
        };
        expect(
            stable && adopted,
            "live normal engine stays locked; idle missing-target adoption updates its context coherently",
        );
        {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            running.running_mode = FeatureRunMode::Trigger;
            running.trigger_phase = TriggerSessionPhase::RunningAction;
            feature.borrow_mut().run_mode = FeatureRunMode::Trigger;
        }
        fix.borrow_mut()
            .windows
            .insert(1, window(1, "Same", "main.exe", 11, false));
        fix.borrow_mut().windows.remove(&2);
        fix.borrow_mut().fg.hwnd = 1;
        {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            expect(
                !controller.refresh_session(running, &feature.borrow()) && running.locked_path == "sub.exe",
                "queued trigger action stays locked even if its prior window disappears before engine launch",
            );
        }
        catalog
            .borrow_mut()
            .profiles
            .retain(|profile| profile.id != "owner");
        {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            expect(
                !controller.refresh_session(running, &feature.borrow())
                    && running.locked_path == "sub.exe",
                "deleted owner cannot fall back to active-profile target",
            );
        }
        let missing = CaptureSession {
            profile_id: "owner".to_string(),
            running_mode: FeatureRunMode::RepeatCount,
            trigger_phase: TriggerSessionPhase::None,
            locked_title: String::new(),
            locked_path: String::new(),
            has_context: false,
            context_title: String::new(),
            context_path: String::new(),
            engine_running: false,
            hold_lane: false,
        };
        let lookups = Rc::new(RefCell::new(0));
        let feature_cb = Rc::clone(&feature);
        let lookups_cb = Rc::clone(&lookups);
        let mut fast_host = host_for(&fix);
        fast_host.feature = Some(Rc::new(move |_| {
            *lookups_cb.borrow_mut() += 1;
            Some(feature_cb.borrow().clone())
        }));
        controller.set_host(fast_host);
        let locked = {
            let mut running = sessions.borrow_mut();
            let running = running.get_mut("watch").unwrap();
            let title = controller.session_title_for_run(running, false);
            title == running.locked_title && *lookups.borrow() == 0
        };
        expect(
            locked,
            "locked-title repeat lookup returns without loading or searching owner model",
        );
        let mut missing_feature = missing.clone();
        let mut missing_none = missing;
        expect(
            controller
                .session_title(&mut missing_feature, Some(&feature.borrow()), false)
                .is_empty()
                && controller
                    .session_title(&mut missing_none, None, false)
                    .is_empty(),
            "uninitialized missing-owner title lookup cannot inherit active-profile target",
        );

        let mut linked = vec![
            LinkedProfile {
                id: "unlinked".to_string(),
                is_default: false,
                main_title: "Game".to_string(),
                sub_title: "Game Launcher".to_string(),
                main_process: String::new(),
                sub_process: String::new(),
            },
            LinkedProfile {
                id: "known".to_string(),
                is_default: false,
                main_title: String::new(),
                sub_title: String::new(),
                main_process: String::new(),
                sub_process: String::new(),
            },
        ];
        heal_profile_bindings(
            &mut linked,
            &ForegroundSnapshot {
                root_hwnd: 99,
                title: "Game Launcher".to_string(),
                process_path: "new-launcher.exe".to_string(),
                ..ForegroundSnapshot::default()
            },
        );
        expect(
            linked[0].main_process.is_empty() && linked[0].sub_process == "new-launcher.exe",
            "unknown metadata learns the more specific sub binding without overwriting main",
        );
        linked[0].main_title = "Shared".to_string();
        linked[0].sub_title.clear();
        linked[0].sub_process.clear();
        linked[1].main_title = "Shared".to_string();
        linked[1].main_process = "owned.exe".to_string();
        heal_profile_bindings(
            &mut linked,
            &ForegroundSnapshot {
                root_hwnd: 99,
                title: "Shared".to_string(),
                process_path: "owned.exe".to_string(),
                ..ForegroundSnapshot::default()
            },
        );
        expect(
            linked[0].main_process.is_empty() && linked[1].main_process == "owned.exe",
            "unknown binding cannot learn an executable already owned by another profile",
        );
    }
}
