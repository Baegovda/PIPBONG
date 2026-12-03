//! When an automatic profile change waits. Behavior matches
//! `ProfileSwitchCoordinator` on Windows. The host supplies the clock, the
//! window list, and whether the switch itself succeeds.

use crate::{
    heal_profile_bindings, resolve_foreground_profile, Desktop, ForegroundSnapshot, LinkedProfile,
};

pub const MIN_AUTO_SWITCH_MS: i64 = 200;
pub const FOREGROUND_STABILITY_MS: i64 = 320;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SwitchMemory {
    pub deferred_profile_id: String,
    pub last_linked_profile_id: String,
    pub last_automatic_at: Option<i64>,
    pub recent_default_at: Option<i64>,
    pub last_foreground_seq: u64,
    pub foreground_changed_at: Option<i64>,
    pub flush_due_at: Option<i64>,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchGates {
    pub workspace_pinned: bool,
    pub switching: bool,
    pub pipeline_active: bool,
    pub trigger_monitoring: bool,
    pub modifier_held: bool,
    pub list_drag: bool,
    pub desktop_shell: bool,
    pub execute_succeeds: bool,
    pub deferred_during_execute: Option<String>,
}

impl Default for SwitchGates {
    fn default() -> Self {
        Self {
            workspace_pinned: false,
            switching: false,
            pipeline_active: false,
            trigger_monitoring: false,
            modifier_held: false,
            list_drag: false,
            desktop_shell: false,
            execute_succeeds: true,
            deferred_during_execute: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchEffect {
    PruneAbandonedEngines,
    FocusPipbong,
    CaptureHints { hwnd: u64, title: String },
    ScheduleFlush { delay_ms: i64 },
    Execute { profile_id: String },
}

pub fn commit_manual_profile_switch(memory: &mut SwitchMemory, profile_id: &str, is_default: bool) {
    memory.deferred_profile_id.clear();
    if is_default {
        memory.last_linked_profile_id.clear();
        memory.recent_default_at = None;
    } else {
        memory.last_linked_profile_id = profile_id.to_string();
    }
}

pub fn should_restore_linked_profile(memory: &SwitchMemory, window_ms: i64) -> bool {
    memory
        .recent_default_at
        .map(|at| memory.now_ms - at < window_ms)
        .unwrap_or(false)
}

pub fn mark_automatic_profile_switch(memory: &mut SwitchMemory) {
    memory.last_automatic_at = Some(memory.now_ms);
}

pub fn apply_foreground_profile(
    profiles: &mut [LinkedProfile],
    desktop: &Desktop,
    state: &ForegroundSnapshot,
    active_profile_id: &str,
    gates: &SwitchGates,
    memory: &mut SwitchMemory,
) -> Vec<SwitchEffect> {
    let mut effects = Vec::new();
    if gates.workspace_pinned {
        if !state.pipbong && !state.shell_transient {
            let resolved = resolve_foreground_profile(profiles, state, desktop);
            if !resolved.profile_id.is_empty() && resolved.profile_id != active_profile_id {
                memory.deferred_profile_id = resolved.profile_id;
            }
        }
        if !memory.deferred_profile_id.is_empty() {
            schedule(memory, &mut effects, 400);
        }
        return effects;
    }
    if gates.switching || gates.pipeline_active {
        return effects;
    }
    effects.push(SwitchEffect::PruneAbandonedEngines);
    observe(memory, state);
    if state.pipbong {
        effects.push(SwitchEffect::FocusPipbong);
        return effects;
    }
    if state.root_hwnd != 0 && state.shell_transient && !gates.desktop_shell {
        return effects;
    }
    heal_profile_bindings(profiles, state);
    let resolved = resolve_foreground_profile(profiles, state, desktop);
    effects.push(SwitchEffect::CaptureHints {
        hwnd: state.root_hwnd,
        title: state.title.clone(),
    });
    if resolved.profile_id.is_empty() || resolved.profile_id == active_profile_id {
        return effects;
    }
    if gates.trigger_monitoring {
        memory.deferred_profile_id = resolved.profile_id;
        return effects;
    }
    if gates.modifier_held {
        if !profile_is_default(profiles, &resolved.profile_id) {
            memory.deferred_profile_id = resolved.profile_id;
        }
        return effects;
    }
    if gates.list_drag {
        memory.deferred_profile_id = resolved.profile_id;
        schedule(memory, &mut effects, 50);
        return effects;
    }
    if let Some(elapsed) = elapsed(memory.last_automatic_at, memory.now_ms) {
        if elapsed < MIN_AUTO_SWITCH_MS {
            memory.deferred_profile_id = resolved.profile_id.clone();
            schedule(memory, &mut effects, MIN_AUTO_SWITCH_MS - elapsed);
            return effects;
        }
    }
    if !stable(memory, FOREGROUND_STABILITY_MS) {
        let waited = elapsed(memory.foreground_changed_at, memory.now_ms).unwrap_or(0);
        memory.deferred_profile_id = resolved.profile_id;
        schedule(memory, &mut effects, FOREGROUND_STABILITY_MS - waited + 15);
        return effects;
    }
    if profile_is_default(profiles, &resolved.profile_id) {
        memory.recent_default_at = Some(memory.now_ms);
    } else {
        memory.recent_default_at = None;
        memory.last_linked_profile_id = resolved.profile_id.clone();
    }
    effects.push(SwitchEffect::Execute {
        profile_id: resolved.profile_id.clone(),
    });
    if gates.execute_succeeds {
        memory.last_automatic_at = Some(memory.now_ms);
    } else {
        memory.deferred_profile_id = resolved.profile_id;
    }
    effects
}

pub fn flush_deferred_profile(
    profiles: &[LinkedProfile],
    desktop: &Desktop,
    state: &ForegroundSnapshot,
    active_profile_id: &str,
    gates: &SwitchGates,
    memory: &mut SwitchMemory,
) -> Vec<SwitchEffect> {
    let mut effects = Vec::new();
    if memory.deferred_profile_id.is_empty() {
        return effects;
    }
    if gates.workspace_pinned {
        schedule(memory, &mut effects, 400);
        return effects;
    }
    if gates.trigger_monitoring {
        schedule(memory, &mut effects, 300);
        return effects;
    }
    if gates.switching || gates.pipeline_active {
        return effects;
    }
    if state.pipbong {
        memory.deferred_profile_id.clear();
        return effects;
    }
    if gates.modifier_held || (state.shell_transient && !gates.desktop_shell) {
        schedule(memory, &mut effects, 100);
        return effects;
    }
    observe(memory, state);
    memory.deferred_profile_id = resolve_foreground_profile(profiles, state, desktop).profile_id;
    if !stable(memory, FOREGROUND_STABILITY_MS) {
        let waited = elapsed(memory.foreground_changed_at, memory.now_ms).unwrap_or(0);
        schedule(memory, &mut effects, FOREGROUND_STABILITY_MS - waited + 15);
        return effects;
    }
    let profile_id = memory.deferred_profile_id.clone();
    if profile_id == active_profile_id {
        memory.deferred_profile_id.clear();
        return effects;
    }
    if gates.list_drag {
        schedule(memory, &mut effects, 50);
        return effects;
    }
    effects.push(SwitchEffect::Execute {
        profile_id: profile_id.clone(),
    });
    if gates.execute_succeeds {
        let after = gates
            .deferred_during_execute
            .clone()
            .unwrap_or_else(|| profile_id.clone());
        if after == profile_id {
            memory.deferred_profile_id.clear();
        } else {
            memory.deferred_profile_id = after;
        }
    } else {
        memory.deferred_profile_id = profile_id;
    }
    effects
}

fn observe(memory: &mut SwitchMemory, state: &ForegroundSnapshot) {
    if state.monotonic_seq != memory.last_foreground_seq {
        memory.last_foreground_seq = state.monotonic_seq;
        memory.foreground_changed_at = Some(memory.now_ms);
    }
}

fn stable(memory: &SwitchMemory, required_ms: i64) -> bool {
    match memory.foreground_changed_at {
        None => true,
        Some(at) => memory.now_ms - at >= required_ms,
    }
}

fn elapsed(started: Option<i64>, now: i64) -> Option<i64> {
    started.map(|at| now - at)
}

fn schedule(memory: &mut SwitchMemory, effects: &mut Vec<SwitchEffect>, delay_ms: i64) {
    let delay = delay_ms.max(1);
    let restart = match memory.flush_due_at {
        None => true,
        Some(due) if due <= memory.now_ms => true,
        Some(due) => due - memory.now_ms > delay,
    };
    if restart {
        memory.flush_due_at = Some(memory.now_ms + delay);
        effects.push(SwitchEffect::ScheduleFlush { delay_ms: delay });
    }
}

fn profile_is_default(profiles: &[LinkedProfile], id: &str) -> bool {
    profiles
        .iter()
        .any(|profile| profile.id == id && profile.is_default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(id: &str) -> LinkedProfile {
        LinkedProfile {
            id: id.to_string(),
            is_default: false,
            main_title: "Game".to_string(),
            sub_title: String::new(),
            main_process: String::new(),
            sub_process: String::new(),
        }
    }

    fn profiles() -> Vec<LinkedProfile> {
        vec![
            LinkedProfile {
                id: "default".to_string(),
                is_default: true,
                main_title: String::new(),
                sub_title: String::new(),
                main_process: String::new(),
                sub_process: String::new(),
            },
            linked("game"),
        ]
    }

    fn game() -> ForegroundSnapshot {
        ForegroundSnapshot {
            root_hwnd: 4,
            title: "Game".to_string(),
            monotonic_seq: 1,
            ..ForegroundSnapshot::default()
        }
    }

    #[test]
    fn a_pinned_workspace_remembers_the_profile_and_waits() {
        let mut profiles = profiles();
        let mut memory = SwitchMemory::default();
        let gates = SwitchGates {
            workspace_pinned: true,
            ..SwitchGates::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &game(),
            "default",
            &gates,
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "game");
        assert_eq!(effects, vec![SwitchEffect::ScheduleFlush { delay_ms: 400 }]);
        assert!(profiles[1].main_process.is_empty());
    }

    #[test]
    fn this_app_focuses_itself_and_a_picker_does_not_switch() {
        let mut profiles = profiles();
        let mut memory = SwitchMemory::default();
        let pipbong = ForegroundSnapshot {
            pipbong: true,
            root_hwnd: 8,
            monotonic_seq: 2,
            ..ForegroundSnapshot::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &pipbong,
            "game",
            &SwitchGates::default(),
            &mut memory,
        );
        assert_eq!(
            effects,
            vec![
                SwitchEffect::PruneAbandonedEngines,
                SwitchEffect::FocusPipbong
            ]
        );
        assert_eq!(memory.last_foreground_seq, 2);

        let picker = ForegroundSnapshot {
            shell_transient: true,
            root_hwnd: 9,
            monotonic_seq: 3,
            ..ForegroundSnapshot::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &picker,
            "game",
            &SwitchGates::default(),
            &mut memory,
        );
        assert_eq!(effects, vec![SwitchEffect::PruneAbandonedEngines]);
        assert!(profiles[1].main_process.is_empty());

        let desktop = ForegroundSnapshot {
            shell_transient: true,
            root_hwnd: 9,
            monotonic_seq: 3,
            title: "Game".to_string(),
            ..ForegroundSnapshot::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &desktop,
            "game",
            &SwitchGates {
                desktop_shell: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::CaptureHints {
            hwnd: 9,
            title: "Game".to_string()
        }));
        assert_eq!(memory.deferred_profile_id, "default");
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, SwitchEffect::Execute { .. })));
    }

    #[test]
    fn monitoring_modifier_and_drag_wait_without_switching() {
        let mut profiles = profiles();
        let state = game();
        let mut memory = SwitchMemory {
            now_ms: 1_000,
            ..SwitchMemory::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &state,
            "default",
            &SwitchGates {
                trigger_monitoring: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::PruneAbandonedEngines));
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, SwitchEffect::Execute { .. })));
        assert_eq!(memory.deferred_profile_id, "game");
        assert_eq!(memory.flush_due_at, None);

        memory.deferred_profile_id.clear();
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &state,
            "default",
            &SwitchGates {
                modifier_held: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "game");
        assert!(effects.iter().all(|effect| !matches!(
            effect,
            SwitchEffect::ScheduleFlush { .. } | SwitchEffect::Execute { .. }
        )));

        memory.deferred_profile_id = "old".to_string();
        apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &ForegroundSnapshot {
                root_hwnd: 1,
                monotonic_seq: 1,
                ..ForegroundSnapshot::default()
            },
            "game",
            &SwitchGates {
                modifier_held: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "old");

        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &state,
            "default",
            &SwitchGates {
                list_drag: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "game");
        assert!(effects.contains(&SwitchEffect::ScheduleFlush { delay_ms: 50 }));
    }

    #[test]
    fn a_new_window_waits_for_a_quiet_moment_and_then_switches() {
        let mut profiles = profiles();
        let mut memory = SwitchMemory {
            now_ms: 5_000,
            ..SwitchMemory::default()
        };
        let state = game();
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &state,
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "game");
        assert!(effects.contains(&SwitchEffect::ScheduleFlush { delay_ms: 335 }));
        assert!(!effects
            .iter()
            .any(|effect| matches!(effect, SwitchEffect::Execute { .. })));

        memory.now_ms += 320;
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &state,
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::Execute {
            profile_id: "game".to_string()
        }));
        assert_eq!(memory.last_linked_profile_id, "game");
        assert_eq!(memory.last_automatic_at, Some(memory.now_ms));
        assert_eq!(memory.recent_default_at, None);
        assert_eq!(profiles[1].main_process, "");
    }

    #[test]
    fn a_recent_switch_and_a_failed_switch_stay_deferred() {
        let mut profiles = profiles();
        let mut memory = SwitchMemory {
            now_ms: 800,
            last_automatic_at: Some(700),
            last_foreground_seq: 1,
            foreground_changed_at: Some(0),
            ..SwitchMemory::default()
        };
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert_eq!(memory.deferred_profile_id, "game");
        assert!(effects.contains(&SwitchEffect::ScheduleFlush { delay_ms: 100 }));

        memory.last_automatic_at = None;
        memory.flush_due_at = None;
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates {
                execute_succeeds: false,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::Execute {
            profile_id: "game".to_string()
        }));
        assert_eq!(memory.deferred_profile_id, "game");
        assert_eq!(memory.last_linked_profile_id, "game");
        assert_eq!(memory.last_automatic_at, None);

        memory.last_automatic_at = Some(memory.now_ms - 199);
        memory.flush_due_at = None;
        let effects = apply_foreground_profile(
            &mut profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::ScheduleFlush { delay_ms: 1 }));
    }

    #[test]
    fn flushing_rereads_the_window_and_drops_this_apps_request() {
        let profiles = profiles();
        let mut memory = SwitchMemory {
            deferred_profile_id: "game".to_string(),
            now_ms: 2_000,
            last_foreground_seq: 1,
            foreground_changed_at: Some(0),
            ..SwitchMemory::default()
        };
        let effects = flush_deferred_profile(
            &profiles,
            &Desktop::default(),
            &ForegroundSnapshot {
                pipbong: true,
                root_hwnd: 8,
                ..ForegroundSnapshot::default()
            },
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert!(effects.is_empty());
        assert!(memory.deferred_profile_id.is_empty());

        memory.deferred_profile_id = "game".to_string();
        memory.last_foreground_seq = 1;
        memory.foreground_changed_at = Some(0);
        let effects = flush_deferred_profile(
            &profiles,
            &Desktop::default(),
            &game(),
            "game",
            &SwitchGates::default(),
            &mut memory,
        );
        assert!(effects.is_empty());
        assert!(memory.deferred_profile_id.is_empty());

        memory.deferred_profile_id = "default".to_string();
        memory.flush_due_at = Some(2_400);
        let effects = flush_deferred_profile(
            &profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates {
                modifier_held: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert_eq!(effects, vec![SwitchEffect::ScheduleFlush { delay_ms: 100 }]);
        assert_eq!(memory.flush_due_at, Some(2_100));
        assert_eq!(memory.deferred_profile_id, "default");

        memory.flush_due_at = Some(2_020);
        let effects = flush_deferred_profile(
            &profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates {
                modifier_held: true,
                ..SwitchGates::default()
            },
            &mut memory,
        );
        assert!(effects.is_empty());
        assert_eq!(memory.flush_due_at, Some(2_020));

        memory.flush_due_at = None;
        let effects = flush_deferred_profile(
            &profiles,
            &Desktop::default(),
            &game(),
            "default",
            &SwitchGates::default(),
            &mut memory,
        );
        assert!(effects.contains(&SwitchEffect::Execute {
            profile_id: "game".to_string()
        }));
        assert!(memory.deferred_profile_id.is_empty());
    }

    #[test]
    fn a_manual_default_choice_forgets_the_linked_profile() {
        let mut memory = SwitchMemory {
            deferred_profile_id: "game".to_string(),
            last_linked_profile_id: "game".to_string(),
            recent_default_at: Some(10),
            now_ms: 30,
            ..SwitchMemory::default()
        };
        assert!(should_restore_linked_profile(&memory, 25));
        commit_manual_profile_switch(&mut memory, "default", true);
        assert!(memory.deferred_profile_id.is_empty());
        assert!(memory.last_linked_profile_id.is_empty());
        assert!(!should_restore_linked_profile(&memory, 25));
        commit_manual_profile_switch(&mut memory, "game", false);
        assert_eq!(memory.last_linked_profile_id, "game");
    }
}
