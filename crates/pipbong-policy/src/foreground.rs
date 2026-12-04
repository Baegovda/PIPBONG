//! Foreground run gate. Behavior matches `ForegroundRunGate` on Windows.
//! Window enumeration and process lookup stay with the host.

use crate::FeatureRunMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureTargetScope {
    #[default]
    Auto,
    MainOnly,
    SubOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForegroundWindow {
    pub hwnd: u64,
    pub title: String,
    pub pipbong: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileBindings {
    pub active_profile_id: String,
    pub active_is_default: bool,
    pub main_binding: String,
    pub sub_binding: String,
    pub main_process_path: String,
    pub sub_process_path: String,
}

impl Default for ProfileBindings {
    fn default() -> Self {
        Self {
            active_profile_id: String::new(),
            active_is_default: true,
            main_binding: String::new(),
            sub_binding: String::new(),
            main_process_path: String::new(),
            sub_process_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureGateOptions {
    pub run_mode: FeatureRunMode,
    pub trigger_run_without_target_foreground: bool,
    pub require_scoped_target_foreground: bool,
    pub capture_target_scope: CaptureTargetScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateInput<'a> {
    pub foreground: ForegroundWindow,
    pub bindings: ProfileBindings,
    pub foreground_resolved_profile_id: String,
    pub foreground_resolved_is_default: bool,
    pub run_without_target_window: bool,
    pub trigger_background_visible: bool,
    pub feature: Option<&'a FeatureGateOptions>,
}

impl<'a> Default for GateInput<'a> {
    fn default() -> Self {
        Self {
            foreground: ForegroundWindow::default(),
            bindings: ProfileBindings::default(),
            foreground_resolved_profile_id: String::new(),
            foreground_resolved_is_default: false,
            run_without_target_window: false,
            trigger_background_visible: false,
            feature: None,
        }
    }
}

pub trait WindowQuery {
    fn is_open(&self, hwnd: u64) -> bool;
    fn process_path(&self, hwnd: u64) -> Option<&str>;
    fn visible_hwnd(&self, binding: &str, process_path: &str) -> u64;
}

#[derive(Debug, Clone, Default)]
pub struct ScriptedWindows {
    pub closed: Vec<u64>,
    pub paths: Vec<(u64, String)>,
    pub visible: Vec<(String, String, u64)>,
}

impl WindowQuery for ScriptedWindows {
    fn is_open(&self, hwnd: u64) -> bool {
        hwnd != 0 && !self.closed.contains(&hwnd)
    }

    fn process_path(&self, hwnd: u64) -> Option<&str> {
        self.paths
            .iter()
            .find(|(id, _)| *id == hwnd)
            .map(|(_, path)| path.as_str())
    }

    fn visible_hwnd(&self, binding: &str, process_path: &str) -> u64 {
        if binding.is_empty() {
            return 0;
        }
        self.visible
            .iter()
            .find(|(title, path, _)| {
                contains_ci(title, binding)
                    && (process_path.is_empty() || path_eq(path, process_path))
            })
            .map(|(_, _, hwnd)| *hwnd)
            .unwrap_or(0)
    }
}

pub fn prefer_sub_title(title: &str, main: &str, sub: &str) -> bool {
    !sub.is_empty()
        && contains_ci(title, sub)
        && (main.is_empty() || !contains_ci(title, main) || utf16_len(sub) >= utf16_len(main))
}

pub fn active_profile_foreground_binding_matches(
    input: &GateInput<'_>,
    windows: &impl WindowQuery,
) -> bool {
    if input.bindings.active_is_default {
        return false;
    }
    let hwnd = input.foreground.hwnd;
    if hwnd == 0 {
        return false;
    }
    if hwnd_matches_linked_process(
        hwnd,
        &input.bindings.main_process_path,
        &input.bindings.sub_process_path,
        windows,
    ) {
        return true;
    }
    title_binding_match(input, windows)
}

pub fn profile_main_or_sub_foreground_active(
    input: &GateInput<'_>,
    windows: &impl WindowQuery,
) -> bool {
    let hwnd = input.foreground.hwnd;
    if hwnd == 0 {
        return false;
    }
    if hwnd_matches_linked_process(
        hwnd,
        &input.bindings.main_process_path,
        &input.bindings.sub_process_path,
        windows,
    ) {
        return true;
    }
    if input.foreground.title.is_empty() {
        return false;
    }
    if input.bindings.main_binding.is_empty() && input.bindings.sub_binding.is_empty() {
        return true;
    }
    title_binding_match(input, windows)
}

pub fn foreground_profile_matches_active(
    input: &GateInput<'_>,
    windows: &impl WindowQuery,
) -> bool {
    if !input.bindings.active_is_default
        && active_profile_foreground_binding_matches(input, windows)
    {
        return true;
    }
    if profile_main_or_sub_foreground_active(input, windows) {
        return true;
    }
    if input.foreground_resolved_profile_id.is_empty() {
        return false;
    }
    if input.foreground_resolved_is_default {
        return input.bindings.active_is_default;
    }
    input.foreground_resolved_profile_id == input.bindings.active_profile_id
}

pub fn scoped_target_foreground_active(input: &GateInput<'_>, windows: &impl WindowQuery) -> bool {
    let Some(feature) = input.feature else {
        return true;
    };
    if !feature.require_scoped_target_foreground {
        return true;
    }
    if feature.capture_target_scope == CaptureTargetScope::Auto {
        return true;
    }
    let hwnd = input.foreground.hwnd;
    if hwnd == 0 || input.foreground.pipbong {
        return false;
    }
    match feature.capture_target_scope {
        CaptureTargetScope::SubOnly => matches_scoped_sub(input, windows),
        CaptureTargetScope::MainOnly => matches_scoped_main(input, windows),
        CaptureTargetScope::Auto => true,
    }
}

pub fn run_foreground_gate_active(input: &GateInput<'_>, windows: &impl WindowQuery) -> bool {
    if let Some(feature) = input.feature {
        if feature.run_mode == FeatureRunMode::Trigger
            && feature.trigger_run_without_target_foreground
        {
            if input.run_without_target_window {
                return true;
            }
            if input.bindings.active_is_default {
                return false;
            }
            if input.trigger_background_visible {
                return true;
            }
        }
    }
    if input.run_without_target_window {
        return true;
    }
    if !foreground_profile_matches_active(input, windows) {
        return false;
    }
    if input.bindings.active_is_default {
        return true;
    }
    if input.bindings.main_binding.is_empty() && input.bindings.sub_binding.is_empty() {
        return true;
    }
    if let Some(feature) = input.feature {
        if feature.require_scoped_target_foreground
            && feature.capture_target_scope != CaptureTargetScope::Auto
        {
            return scoped_target_foreground_active(input, windows);
        }
    }
    true
}

fn title_binding_match(input: &GateInput<'_>, windows: &impl WindowQuery) -> bool {
    if input.foreground.title.is_empty() {
        return false;
    }
    let main_hit = !input.bindings.main_binding.is_empty()
        && contains_ci(&input.foreground.title, &input.bindings.main_binding);
    let sub_hit = !input.bindings.sub_binding.is_empty()
        && contains_ci(&input.foreground.title, &input.bindings.sub_binding);
    if !main_hit && !sub_hit {
        return false;
    }
    if main_hit && sub_hit {
        return matches_scoped_main(input, windows) || matches_scoped_sub(input, windows);
    }
    if sub_hit {
        return matches_scoped_sub(input, windows);
    }
    matches_scoped_main(input, windows)
}

fn hwnd_matches_linked_process(
    hwnd: u64,
    main_process_path: &str,
    sub_process_path: &str,
    windows: &impl WindowQuery,
) -> bool {
    if hwnd == 0 || !windows.is_open(hwnd) {
        return false;
    }
    let Some(process_path) = windows.process_path(hwnd) else {
        return false;
    };
    if process_path.is_empty() {
        return false;
    }
    (!main_process_path.is_empty() && path_eq(process_path, main_process_path))
        || (!sub_process_path.is_empty() && path_eq(process_path, sub_process_path))
}

fn matches_scoped_sub(input: &GateInput<'_>, windows: &impl WindowQuery) -> bool {
    if input.bindings.sub_binding.is_empty() || input.foreground.hwnd == 0 {
        return false;
    }
    if !input.bindings.sub_process_path.is_empty() {
        return hwnd_matches_linked_process(
            input.foreground.hwnd,
            "",
            &input.bindings.sub_process_path,
            windows,
        );
    }
    if input.foreground.title.is_empty()
        || !contains_ci(&input.foreground.title, &input.bindings.sub_binding)
    {
        return false;
    }
    if input.bindings.main_binding.is_empty()
        || !contains_ci(&input.foreground.title, &input.bindings.main_binding)
    {
        return true;
    }
    let main_hwnd = windows.visible_hwnd(
        &input.bindings.main_binding,
        &input.bindings.main_process_path,
    );
    let sub_hwnd = windows.visible_hwnd(
        &input.bindings.sub_binding,
        &input.bindings.sub_process_path,
    );
    let foreground = input.foreground.hwnd;
    if main_hwnd != 0 && sub_hwnd != 0 && main_hwnd == sub_hwnd {
        return true;
    }
    if main_hwnd != 0 && foreground == main_hwnd && main_hwnd != sub_hwnd {
        return false;
    }
    if sub_hwnd != 0 && foreground == sub_hwnd {
        return true;
    }
    if main_hwnd != 0 && foreground == main_hwnd && main_hwnd != sub_hwnd {
        return false;
    }
    if utf16_len(&input.bindings.sub_binding) > utf16_len(&input.bindings.main_binding) {
        return true;
    }
    main_hwnd == 0 || foreground != main_hwnd
}

fn matches_scoped_main(input: &GateInput<'_>, windows: &impl WindowQuery) -> bool {
    if input.bindings.main_binding.is_empty() || input.foreground.hwnd == 0 {
        return false;
    }
    if !input.bindings.main_process_path.is_empty() {
        return hwnd_matches_linked_process(
            input.foreground.hwnd,
            &input.bindings.main_process_path,
            "",
            windows,
        );
    }
    if input.foreground.title.is_empty()
        || !contains_ci(&input.foreground.title, &input.bindings.main_binding)
    {
        return false;
    }
    if input.bindings.sub_binding.is_empty() {
        let main_hwnd = windows.visible_hwnd(
            &input.bindings.main_binding,
            &input.bindings.main_process_path,
        );
        return main_hwnd != 0 && input.foreground.hwnd == main_hwnd;
    }
    if !contains_ci(&input.foreground.title, &input.bindings.sub_binding) {
        return true;
    }
    let main_hwnd = windows.visible_hwnd(
        &input.bindings.main_binding,
        &input.bindings.main_process_path,
    );
    let sub_hwnd = windows.visible_hwnd(
        &input.bindings.sub_binding,
        &input.bindings.sub_process_path,
    );
    let foreground = input.foreground.hwnd;
    if main_hwnd != 0 && sub_hwnd != 0 && main_hwnd == sub_hwnd {
        return true;
    }
    if sub_hwnd != 0 && foreground == sub_hwnd && sub_hwnd != main_hwnd {
        return false;
    }
    if main_hwnd != 0 && foreground == main_hwnd {
        return true;
    }
    if sub_hwnd != 0 && foreground == sub_hwnd && sub_hwnd != main_hwnd {
        return false;
    }
    if utf16_len(&input.bindings.main_binding) > utf16_len(&input.bindings.sub_binding) {
        return true;
    }
    sub_hwnd == 0 || foreground != sub_hwnd
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn path_eq(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger_background() -> FeatureGateOptions {
        FeatureGateOptions {
            run_mode: FeatureRunMode::Trigger,
            trigger_run_without_target_foreground: true,
            require_scoped_target_foreground: false,
            capture_target_scope: CaptureTargetScope::Auto,
        }
    }

    #[test]
    fn recorded_gate_scenarios_keep_the_headless_results() {
        let windows = ScriptedWindows::default();
        let mut input = GateInput {
            run_without_target_window: true,
            ..GateInput::default()
        };
        assert!(run_foreground_gate_active(&input, &windows));

        input.run_without_target_window = false;
        input.bindings.active_is_default = true;
        input.foreground_resolved_profile_id = "default".to_string();
        input.foreground_resolved_is_default = true;
        assert!(foreground_profile_matches_active(&input, &windows));

        input.bindings.active_is_default = false;
        input.bindings.active_profile_id = "linked".to_string();
        input.foreground_resolved_profile_id = "linked".to_string();
        input.foreground_resolved_is_default = false;
        assert!(foreground_profile_matches_active(&input, &windows));

        let trigger = trigger_background();
        input.feature = Some(&trigger);
        input.trigger_background_visible = true;
        assert!(run_foreground_gate_active(&input, &windows));

        input.feature = None;
        input.foreground.hwnd = 0;
        assert!(!active_profile_foreground_binding_matches(&input, &windows));
    }

    #[test]
    fn a_default_profile_trigger_does_not_pass_just_because_the_target_is_visible() {
        let windows = ScriptedWindows::default();
        let trigger = trigger_background();
        let input = GateInput {
            bindings: ProfileBindings {
                active_is_default: true,
                ..ProfileBindings::default()
            },
            trigger_background_visible: true,
            feature: Some(&trigger),
            ..GateInput::default()
        };
        assert!(!run_foreground_gate_active(&input, &windows));
    }

    #[test]
    fn a_matching_process_allows_an_empty_window_title() {
        let windows = ScriptedWindows {
            paths: vec![(7, "C:/Games/Client.exe".to_string())],
            ..ScriptedWindows::default()
        };
        let input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 7,
                title: String::new(),
                pipbong: false,
            },
            bindings: ProfileBindings {
                active_is_default: false,
                active_profile_id: "linked".to_string(),
                main_process_path: "c:/games/client.exe".to_string(),
                ..ProfileBindings::default()
            },
            ..GateInput::default()
        };
        assert!(active_profile_foreground_binding_matches(&input, &windows));
        assert!(run_foreground_gate_active(&input, &windows));
    }

    #[test]
    fn a_configured_process_rejects_a_title_that_only_looks_right() {
        let windows = ScriptedWindows {
            paths: vec![(7, "C:/Other/Client.exe".to_string())],
            ..ScriptedWindows::default()
        };
        let input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 7,
                title: "Game Client".to_string(),
                pipbong: false,
            },
            bindings: ProfileBindings {
                active_is_default: false,
                main_binding: "Game".to_string(),
                main_process_path: "C:/Games/Client.exe".to_string(),
                ..ProfileBindings::default()
            },
            ..GateInput::default()
        };
        assert!(!matches_scoped_main(&input, &windows));
    }

    #[test]
    fn the_main_window_is_not_treated_as_the_sub_target() {
        let windows = ScriptedWindows {
            visible: vec![
                ("Game Client".to_string(), String::new(), 4),
                ("Launcher".to_string(), String::new(), 9),
            ],
            ..ScriptedWindows::default()
        };
        let input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 4,
                title: "Game Client Launcher".to_string(),
                pipbong: false,
            },
            bindings: ProfileBindings {
                active_is_default: false,
                main_binding: "Game Client".to_string(),
                sub_binding: "Launcher".to_string(),
                ..ProfileBindings::default()
            },
            ..GateInput::default()
        };
        assert!(!matches_scoped_sub(&input, &windows));
        assert!(matches_scoped_main(&input, &windows));
    }

    #[test]
    fn a_longer_sub_title_wins_when_neither_window_can_be_found() {
        let windows = ScriptedWindows::default();
        let input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 3,
                title: "Game Launcher".to_string(),
                pipbong: false,
            },
            bindings: ProfileBindings {
                main_binding: "Game".to_string(),
                sub_binding: "Launcher".to_string(),
                ..ProfileBindings::default()
            },
            ..GateInput::default()
        };
        assert!(matches_scoped_sub(&input, &windows));
        assert!(prefer_sub_title("Game Launcher", "Game", "Launcher"));
        assert!(!prefer_sub_title("Game", "Game", ""));
    }

    #[test]
    fn a_scoped_main_feature_rejects_this_app_and_a_different_window() {
        let windows = ScriptedWindows {
            visible: vec![("Game".to_string(), String::new(), 4)],
            ..ScriptedWindows::default()
        };
        let feature = FeatureGateOptions {
            run_mode: FeatureRunMode::RepeatCount,
            trigger_run_without_target_foreground: false,
            require_scoped_target_foreground: true,
            capture_target_scope: CaptureTargetScope::MainOnly,
        };
        let mut input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 4,
                title: "Game".to_string(),
                pipbong: true,
            },
            bindings: ProfileBindings {
                active_is_default: false,
                active_profile_id: "linked".to_string(),
                main_binding: "Game".to_string(),
                ..ProfileBindings::default()
            },
            foreground_resolved_profile_id: "linked".to_string(),
            feature: Some(&feature),
            ..GateInput::default()
        };
        assert!(!scoped_target_foreground_active(&input, &windows));
        assert!(!run_foreground_gate_active(&input, &windows));

        input.foreground.pipbong = false;
        input.foreground.hwnd = 8;
        assert!(!run_foreground_gate_active(&input, &windows));

        input.foreground.hwnd = 4;
        assert!(run_foreground_gate_active(&input, &windows));
    }

    #[test]
    fn a_closed_window_does_not_match_by_its_old_process() {
        let windows = ScriptedWindows {
            closed: vec![7],
            paths: vec![(7, "C:/Games/Client.exe".to_string())],
            ..ScriptedWindows::default()
        };
        let input = GateInput {
            foreground: ForegroundWindow {
                hwnd: 7,
                title: String::new(),
                pipbong: false,
            },
            bindings: ProfileBindings {
                active_is_default: false,
                main_process_path: "C:/Games/Client.exe".to_string(),
                ..ProfileBindings::default()
            },
            ..GateInput::default()
        };
        assert!(!active_profile_foreground_binding_matches(&input, &windows));
    }
}
