//! Profile choice for the foreground window. Behavior matches
//! `ProfileForegroundResolver` on Windows. The host supplies the visible windows.

use crate::prefer_sub_title;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchKind {
    ForegroundHwnd,
    ProcessPath,
    TitleBinding,
    #[default]
    DefaultFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedProfile {
    pub id: String,
    pub is_default: bool,
    pub main_title: String,
    pub sub_title: String,
    pub main_process: String,
    pub sub_process: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForegroundSnapshot {
    pub root_hwnd: u64,
    pub title: String,
    pub process_path: String,
    pub pipbong: bool,
    pub shell_transient: bool,
    pub monotonic_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveResult {
    pub profile_id: String,
    pub match_kind: MatchKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingHeal {
    pub profile_id: String,
    pub sub: bool,
    pub title: String,
    pub process_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopWindow {
    pub title: String,
    pub process_path: String,
    pub root_hwnd: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Desktop {
    pub windows: Vec<DesktopWindow>,
}

impl Desktop {
    pub fn visible_root(&self, binding: &str, process_path: &str) -> u64 {
        if binding.is_empty() {
            return 0;
        }
        self.windows
            .iter()
            .find(|window| {
                window.title.contains(binding)
                    && (process_path.is_empty() || path_eq(&window.process_path, process_path))
            })
            .map(|window| window.root_hwnd)
            .unwrap_or(0)
    }
}

pub fn resolve_foreground_profile(
    profiles: &[LinkedProfile],
    state: &ForegroundSnapshot,
    desktop: &Desktop,
) -> ResolveResult {
    let fallback = default_id(profiles);
    if state.root_hwnd == 0 || state.pipbong || state.shell_transient {
        return ResolveResult {
            profile_id: fallback,
            match_kind: MatchKind::DefaultFallback,
        };
    }
    let by_hwnd = profile_id_for_foreground_hwnd(profiles, state.root_hwnd, desktop);
    if !by_hwnd.is_empty() && !is_default(profiles, &by_hwnd) {
        return ResolveResult {
            profile_id: by_hwnd,
            match_kind: MatchKind::ForegroundHwnd,
        };
    }
    let by_process = profile_id_for_process_path(profiles, &state.process_path);
    if !by_process.is_empty() && !is_default(profiles, &by_process) {
        return ResolveResult {
            profile_id: by_process,
            match_kind: MatchKind::ProcessPath,
        };
    }
    let by_title = profile_id_for_title_binding(profiles, &state.title, &state.process_path);
    if !by_title.is_empty() && !is_default(profiles, &by_title) {
        return ResolveResult {
            profile_id: by_title,
            match_kind: MatchKind::TitleBinding,
        };
    }
    ResolveResult {
        profile_id: if fallback.is_empty() {
            default_id(profiles)
        } else {
            fallback
        },
        match_kind: MatchKind::DefaultFallback,
    }
}

pub fn profile_id_for_process_path(profiles: &[LinkedProfile], process_path: &str) -> String {
    if process_path.is_empty() {
        return String::new();
    }
    let mut best_id = String::new();
    let mut best_score = 0;
    for profile in profiles.iter().filter(|profile| !profile.is_default) {
        let score = score_process(&profile.main_process, &profile.main_title, process_path).max(
            score_process(&profile.sub_process, &profile.sub_title, process_path),
        );
        if score > best_score {
            best_score = score;
            best_id = profile.id.clone();
        }
    }
    best_id
}

pub fn profile_id_for_foreground_hwnd(
    profiles: &[LinkedProfile],
    foreground_root: u64,
    desktop: &Desktop,
) -> String {
    if foreground_root == 0 {
        return String::new();
    }
    let mut best_id = String::new();
    let mut best_score = 0;
    for profile in profiles.iter().filter(|profile| !profile.is_default) {
        let score = score_hwnd(
            &profile.main_title,
            &profile.main_process,
            foreground_root,
            desktop,
        )
        .max(score_hwnd(
            &profile.sub_title,
            &profile.sub_process,
            foreground_root,
            desktop,
        ));
        if score > best_score {
            best_score = score;
            best_id = profile.id.clone();
        }
    }
    best_id
}

pub fn profile_id_for_title_binding(
    profiles: &[LinkedProfile],
    foreground_title: &str,
    process_path: &str,
) -> String {
    let trimmed = foreground_title.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut best_id = String::new();
    let mut best_length = 0;
    for profile in profiles.iter().filter(|profile| !profile.is_default) {
        consider_title(
            profiles,
            profile,
            &profile.main_title,
            &profile.main_process,
            trimmed,
            process_path,
            &mut best_length,
            &mut best_id,
        );
        consider_title(
            profiles,
            profile,
            &profile.sub_title,
            &profile.sub_process,
            trimmed,
            process_path,
            &mut best_length,
            &mut best_id,
        );
    }
    best_id
}

pub fn heal_profile_bindings(
    profiles: &mut [LinkedProfile],
    state: &ForegroundSnapshot,
) -> Vec<BindingHeal> {
    if state.root_hwnd == 0
        || state.pipbong
        || state.shell_transient
        || state.process_path.is_empty()
    {
        return Vec::new();
    }
    let mut heals = Vec::new();
    for index in 0..profiles.len() {
        if profiles[index].is_default {
            continue;
        }
        let main_title = profiles[index].main_title.trim().to_string();
        let sub_title = profiles[index].sub_title.trim().to_string();
        let sub = prefer_sub_title(&state.title, &main_title, &sub_title);
        let title = if sub { sub_title } else { main_title };
        if title.is_empty()
            || !contains_ci(&state.title, &title)
            || process_owned_by_other(profiles, &state.process_path, &profiles[index].id)
        {
            continue;
        }
        let stored = if sub {
            &profiles[index].sub_process
        } else {
            &profiles[index].main_process
        };
        if !stored.is_empty() {
            continue;
        }
        if sub {
            profiles[index].sub_process = state.process_path.clone();
        } else {
            profiles[index].main_process = state.process_path.clone();
        }
        heals.push(BindingHeal {
            profile_id: profiles[index].id.clone(),
            sub,
            title,
            process_path: state.process_path.clone(),
        });
    }
    heals
}

fn score_process(stored: &str, binding: &str, process_path: &str) -> usize {
    if stored.is_empty() || !path_eq(stored, process_path) {
        return 0;
    }
    if binding.is_empty() {
        1
    } else {
        utf16_len(binding)
    }
}

fn score_hwnd(binding: &str, process_path: &str, foreground_root: u64, desktop: &Desktop) -> usize {
    if binding.is_empty() {
        return 0;
    }
    let root = desktop.visible_root(binding, process_path);
    if root == 0 || root != foreground_root {
        return 0;
    }
    utf16_len(binding.trim())
}

fn consider_title(
    profiles: &[LinkedProfile],
    profile: &LinkedProfile,
    binding: &str,
    linked_process: &str,
    foreground_title: &str,
    process_path: &str,
    best_length: &mut usize,
    best_id: &mut String,
) {
    if binding.is_empty() {
        return;
    }
    let length = utf16_len(binding);
    if !contains_ci(foreground_title, binding) || length <= *best_length {
        return;
    }
    if !linked_process.is_empty() && process_path.is_empty() {
        return;
    }
    if !process_path.is_empty() {
        if !linked_process.is_empty() {
            if !path_eq(process_path, linked_process) {
                return;
            }
        } else if process_owned_by_other(profiles, process_path, &profile.id) {
            return;
        }
    }
    *best_length = length;
    *best_id = profile.id.clone();
}

fn process_owned_by_other(profiles: &[LinkedProfile], process_path: &str, skip_id: &str) -> bool {
    if process_path.is_empty() {
        return false;
    }
    profiles.iter().any(|profile| {
        !profile.is_default
            && profile.id != skip_id
            && ((!profile.main_process.is_empty() && path_eq(&profile.main_process, process_path))
                || (!profile.sub_process.is_empty() && path_eq(&profile.sub_process, process_path)))
    })
}

fn default_id(profiles: &[LinkedProfile]) -> String {
    profiles
        .iter()
        .find(|profile| profile.is_default)
        .map(|profile| profile.id.clone())
        .unwrap_or_default()
}

fn is_default(profiles: &[LinkedProfile], id: &str) -> bool {
    profiles
        .iter()
        .any(|profile| profile.id == id && profile.is_default)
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

    fn profile(
        id: &str,
        main_title: &str,
        main_process: &str,
        sub_title: &str,
        sub_process: &str,
    ) -> LinkedProfile {
        LinkedProfile {
            id: id.to_string(),
            is_default: false,
            main_title: main_title.to_string(),
            sub_title: sub_title.to_string(),
            main_process: main_process.to_string(),
            sub_process: sub_process.to_string(),
        }
    }

    fn with_default(mut profiles: Vec<LinkedProfile>) -> Vec<LinkedProfile> {
        profiles.insert(
            0,
            LinkedProfile {
                id: "default".to_string(),
                is_default: true,
                main_title: String::new(),
                sub_title: String::new(),
                main_process: String::new(),
                sub_process: String::new(),
            },
        );
        profiles
    }

    #[test]
    fn this_app_and_the_shell_stay_on_the_default_profile() {
        let profiles = with_default(vec![profile("game", "Game", "", "", "")]);
        let desktop = Desktop {
            windows: vec![DesktopWindow {
                title: "Game".to_string(),
                process_path: String::new(),
                root_hwnd: 4,
            }],
        };
        for state in [
            ForegroundSnapshot {
                pipbong: true,
                root_hwnd: 4,
                title: "Game".to_string(),
                ..ForegroundSnapshot::default()
            },
            ForegroundSnapshot {
                shell_transient: true,
                root_hwnd: 4,
                title: "Game".to_string(),
                ..ForegroundSnapshot::default()
            },
            ForegroundSnapshot {
                title: "Game".to_string(),
                ..ForegroundSnapshot::default()
            },
        ] {
            let resolved = resolve_foreground_profile(&profiles, &state, &desktop);
            assert_eq!(resolved.profile_id, "default");
            assert_eq!(resolved.match_kind, MatchKind::DefaultFallback);
        }
    }

    #[test]
    fn the_visible_window_root_wins_before_the_process_path() {
        let profiles = with_default(vec![
            profile("short", "Game", "C:/Games/Client.exe", "", ""),
            profile("long", "Game Client", "C:/Games/Client.exe", "", ""),
        ]);
        let desktop = Desktop {
            windows: vec![DesktopWindow {
                title: "Game Client".to_string(),
                process_path: "C:/Games/Client.exe".to_string(),
                root_hwnd: 9,
            }],
        };
        let state = ForegroundSnapshot {
            root_hwnd: 9,
            title: "Game Client".to_string(),
            process_path: "C:/Games/Client.exe".to_string(),
            ..ForegroundSnapshot::default()
        };
        let resolved = resolve_foreground_profile(&profiles, &state, &desktop);
        assert_eq!(resolved.profile_id, "long");
        assert_eq!(resolved.match_kind, MatchKind::ForegroundHwnd);
    }

    #[test]
    fn a_process_match_is_used_when_no_window_root_agrees() {
        let profiles = with_default(vec![
            profile("early", "", "C:/Games/Client.exe", "", ""),
            profile("later", "Client", "c:/games/client.exe", "", ""),
        ]);
        let state = ForegroundSnapshot {
            root_hwnd: 3,
            process_path: "C:/GAMES/CLIENT.EXE".to_string(),
            ..ForegroundSnapshot::default()
        };
        let resolved = resolve_foreground_profile(&profiles, &state, &Desktop::default());
        assert_eq!(resolved.profile_id, "later");
        assert_eq!(resolved.match_kind, MatchKind::ProcessPath);
    }

    #[test]
    fn a_title_match_refuses_another_profiles_process_and_a_missing_process() {
        let profiles = with_default(vec![
            profile("owner", "Other", "C:/Games/Client.exe", "", ""),
            profile("open", "Launcher", "", "", ""),
            profile("bound", "Client", "C:/Games/Client.exe", "", ""),
        ]);
        assert_eq!(
            profile_id_for_title_binding(&profiles, "Launcher", "C:/Games/Client.exe"),
            ""
        );
        assert_eq!(profile_id_for_title_binding(&profiles, "Client", ""), "");
        assert_eq!(
            profile_id_for_title_binding(&profiles, "Client", "C:/Games/Client.exe"),
            "bound"
        );
        let state = ForegroundSnapshot {
            root_hwnd: 2,
            title: "game".to_string(),
            ..ForegroundSnapshot::default()
        };
        let profiles = with_default(vec![profile("game", "Game", "", "", "")]);
        let resolved = resolve_foreground_profile(
            &profiles,
            &state,
            &Desktop {
                windows: vec![DesktopWindow {
                    title: "game".to_string(),
                    process_path: String::new(),
                    root_hwnd: 2,
                }],
            },
        );
        assert_eq!(resolved.profile_id, "game");
        assert_eq!(resolved.match_kind, MatchKind::TitleBinding);
    }

    #[test]
    fn healing_fills_only_an_empty_path_and_the_preferred_role() {
        let mut profiles = with_default(vec![
            profile("game", "Game", "", "Launcher", ""),
            profile("other", "Game", "", "", ""),
        ]);
        let state = ForegroundSnapshot {
            root_hwnd: 5,
            title: "Game Launcher".to_string(),
            process_path: "C:/Games/Launcher.exe".to_string(),
            ..ForegroundSnapshot::default()
        };
        let heals = heal_profile_bindings(&mut profiles, &state);
        assert_eq!(
            heals,
            vec![BindingHeal {
                profile_id: "game".to_string(),
                sub: true,
                title: "Launcher".to_string(),
                process_path: "C:/Games/Launcher.exe".to_string(),
            }]
        );
        assert_eq!(profiles[1].sub_process, "C:/Games/Launcher.exe");
        assert!(profiles[1].main_process.is_empty());
        assert!(profiles[2].main_process.is_empty());

        profiles[1].sub_process.clear();
        profiles[1].main_process = "C:/Already.exe".to_string();
        let state = ForegroundSnapshot {
            root_hwnd: 5,
            title: "Game".to_string(),
            process_path: "C:/Games/Client.exe".to_string(),
            ..ForegroundSnapshot::default()
        };
        let heals = heal_profile_bindings(&mut profiles, &state);
        assert_eq!(profiles[1].main_process, "C:/Already.exe");
        assert_eq!(
            heals,
            vec![BindingHeal {
                profile_id: "other".to_string(),
                sub: false,
                title: "Game".to_string(),
                process_path: "C:/Games/Client.exe".to_string(),
            }]
        );
    }
}
