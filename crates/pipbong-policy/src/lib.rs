//! Session run policy. Behavior matches `SessionRunPolicy` in the C++ app.
//! The foreground gate uses the Windows rules: a linked process or a longer title decides main versus sub, a default profile does not match a binding, and a trigger that may run in the background still refuses the default profile.
//! A foreground profile is chosen by the visible window root, then the process path, then a title that is not already owned by another profile. An empty stored path can be filled from that window, and this app or the shell stays on the default profile.
//! A changed window waits until it stays still. Watching, a held Alt key, or a window being dragged only remembers the profile. This app and the task switcher do not change it.
//! A held hotkey keeps running while the hook still remembers the press. One missed key reading only starts a short recheck, and that recheck is the only path that ends the hold.
//! The same enabled hotkeys are not registered again. A hold key is watched for press and release, every other keyboard key toggles, and a mouse button stays on the mouse hook.
//! A physical key or mouse button can pause or stop a run only after it rises, and the same run ignores another one for 300 ms. A hold run ignores keys. Replacing the run drops an interruption that was already waiting.

mod foreground;
mod hotkey_latch;
mod hotkey_sync;
mod input_interrupt;
mod invariants;
mod mt19937;
mod profile_foreground;
mod profile_switch;
mod run_mode;

pub use foreground::{
    active_profile_foreground_binding_matches, foreground_profile_matches_active, prefer_sub_title,
    profile_main_or_sub_foreground_active, run_foreground_gate_active,
    scoped_target_foreground_active, CaptureTargetScope, FeatureGateOptions, ForegroundWindow,
    GateInput, ProfileBindings, ScriptedWindows, WindowQuery,
};
pub use hotkey_latch::{
    is_mouse_virtual_key, HookResult, HotkeyBinding, HotkeyLatch, LatchEffect, PhysicalKeys,
    ReconcileResult, HOLD_RECHECK_ATTEMPTS, HOLD_RECHECK_MS, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    VK_XBUTTON1, VK_XBUTTON2,
};
pub use hotkey_sync::{
    hotkey_fingerprint, sync_hotkeys, FallbackHotkey, HookPorts, HotkeyRegistration, HotkeySource,
    HotkeySync, RegistrationFailure, ACCESS_DENIED,
};
pub use input_interrupt::{
    apply_interrupt, sync_interrupt, InterruptDecision, InterruptDelivery, InterruptFeature,
    InterruptMode, InterruptMonitor, InterruptOutcome, RunInterruptState, SessionBind,
    SyncInterrupt, INTERRUPT_COOLDOWN_MS,
};
pub use profile_foreground::{
    heal_profile_bindings, profile_id_for_foreground_hwnd, profile_id_for_process_path,
    profile_id_for_title_binding, resolve_foreground_profile, BindingHeal, Desktop, DesktopWindow,
    ForegroundSnapshot, LinkedProfile, MatchKind, ResolveResult,
};
pub use profile_switch::{
    apply_foreground_profile, commit_manual_profile_switch, flush_deferred_profile,
    mark_automatic_profile_switch, should_restore_linked_profile, SwitchEffect, SwitchGates,
    SwitchMemory, FOREGROUND_STABILITY_MS, MIN_AUTO_SWITCH_MS,
};

pub use invariants::{
    check_session_run_policy_invariants, run_session_run_policy_exhaustive_sweep,
    run_session_run_policy_fuzz_sweep, SessionRunPolicySweepResult, SessionRunPolicyViolation,
};
pub use run_mode::FeatureRunMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriggerSessionPhase {
    #[default]
    None,
    Monitoring,
    RunningAction,
    Cooldown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionRunPolicyInput {
    pub running_mode: FeatureRunMode,
    pub trigger_phase: TriggerSessionPhase,
    pub repeat_session: bool,
    pub hold_run_active: bool,
    pub repeat_remaining: i32,
    pub engine_running: bool,
    pub lock_mouse_during_first_loop_count: i32,
    pub early_loop_mouse_lock_released: bool,
    pub run_loop_number: i32,
    pub session_iteration: i32,
}

impl Default for SessionRunPolicyInput {
    fn default() -> Self {
        Self {
            running_mode: FeatureRunMode::RepeatCount,
            trigger_phase: TriggerSessionPhase::None,
            repeat_session: false,
            hold_run_active: false,
            repeat_remaining: 0,
            engine_running: false,
            lock_mouse_during_first_loop_count: 0,
            early_loop_mouse_lock_released: false,
            run_loop_number: 1,
            session_iteration: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowRefreshDecision {
    SkipInactive,
    Immediate,
    Defer,
}

pub fn allows_prepared_launch(awaiting_first_template_roi: bool) -> bool {
    !awaiting_first_template_roi
}

pub fn is_session_active(session: &SessionRunPolicyInput) -> bool {
    if session.engine_running {
        return true;
    }
    if session.running_mode == FeatureRunMode::Hold && session.hold_run_active {
        return true;
    }
    if session.running_mode == FeatureRunMode::Trigger && session.repeat_session {
        return true;
    }
    if session.repeat_session
        && (session.running_mode == FeatureRunMode::RepeatInfinite
            || session.running_mode == FeatureRunMode::RepeatCount)
    {
        return true;
    }
    false
}

pub fn is_in_active_workflow_run(session: &SessionRunPolicyInput) -> bool {
    if !is_session_active(session) {
        return false;
    }
    if session.running_mode == FeatureRunMode::Trigger {
        return session.trigger_phase == TriggerSessionPhase::RunningAction;
    }
    true
}

pub fn is_early_loop_mouse_lock_window(session: &SessionRunPolicyInput) -> bool {
    if session.lock_mouse_during_first_loop_count <= 0 || session.early_loop_mouse_lock_released {
        return false;
    }
    if session.running_mode == FeatureRunMode::Trigger
        && session.trigger_phase != TriggerSessionPhase::RunningAction
    {
        return false;
    }
    let loop_number = if session.run_loop_number > 0 {
        session.run_loop_number
    } else {
        session.session_iteration + 1
    };
    loop_number <= session.lock_mouse_during_first_loop_count
}

pub fn has_any_active_workflow_engine(sessions: &[SessionRunPolicyInput]) -> bool {
    sessions.iter().any(|session| session.engine_running)
}

pub fn is_capturing_workflow_burst(session: &SessionRunPolicyInput) -> bool {
    if !session.engine_running {
        return false;
    }
    if session.running_mode == FeatureRunMode::Trigger
        && session.trigger_phase == TriggerSessionPhase::Monitoring
    {
        return false;
    }
    true
}

pub fn has_any_capturing_workflow_burst(sessions: &[SessionRunPolicyInput]) -> bool {
    sessions.iter().any(is_capturing_workflow_burst)
}

pub fn has_any_running_session(sessions: &[SessionRunPolicyInput]) -> bool {
    sessions.iter().any(is_session_active)
}

pub fn allows_target_binding_change(sessions: &[SessionRunPolicyInput]) -> bool {
    !has_any_running_session(sessions)
}

pub fn allows_target_center_pin(sessions: &[SessionRunPolicyInput]) -> bool {
    !sessions
        .iter()
        .any(|session| is_in_active_workflow_run(session) || is_capturing_workflow_burst(session))
}

pub fn should_adopt_capture_target(
    session: &SessionRunPolicyInput,
    locked_empty: bool,
    locked_missing: bool,
    differs: bool,
) -> bool {
    let monitor = session.running_mode == FeatureRunMode::Trigger
        && session.trigger_phase == TriggerSessionPhase::Monitoring;
    if session.running_mode == FeatureRunMode::Trigger
        && session.trigger_phase == TriggerSessionPhase::RunningAction
        && !locked_empty
    {
        return false;
    }
    if !monitor && session.engine_running {
        return false;
    }
    locked_empty || locked_missing || (monitor && differs)
}

pub fn workflow_refresh_on_project_edit(
    session: &SessionRunPolicyInput,
) -> WorkflowRefreshDecision {
    if !is_session_active(session) {
        return WorkflowRefreshDecision::SkipInactive;
    }
    if session.engine_running {
        return WorkflowRefreshDecision::Defer;
    }
    WorkflowRefreshDecision::Immediate
}

pub fn active_workflow_session_indices(sessions: &[SessionRunPolicyInput]) -> Vec<i32> {
    sessions
        .iter()
        .enumerate()
        .filter_map(|(index, session)| {
            is_in_active_workflow_run(session).then_some(i32::try_from(index).unwrap_or(i32::MAX))
        })
        .collect()
}

pub fn should_continue_session(
    session: &SessionRunPolicyInput,
    hold_binding_still_active: bool,
) -> bool {
    match session.running_mode {
        FeatureRunMode::Hold => {
            session.repeat_session && session.hold_run_active && hold_binding_still_active
        }
        FeatureRunMode::RepeatInfinite | FeatureRunMode::Trigger => session.repeat_session,
        FeatureRunMode::RepeatCount => session.repeat_session && session.repeat_remaining > 0,
    }
}

pub fn count_active_repeat_sessions(sessions: &[SessionRunPolicyInput]) -> i32 {
    sessions
        .iter()
        .filter(|session| is_session_active(session) && session.repeat_session)
        .count() as i32
}

pub fn fast_repeat_ui_flush_interval_ms(active: i32) -> i32 {
    if active >= 4 {
        160
    } else if active >= 3 {
        120
    } else if active >= 2 {
        100
    } else {
        80
    }
}

pub fn should_coalesce_run_ui_updates(sessions: &[SessionRunPolicyInput]) -> bool {
    if sessions.len() > 1 {
        return true;
    }
    count_active_repeat_sessions(sessions) >= 2
}

pub fn run_ui_debounce_interval_ms(
    sessions: &[SessionRunPolicyInput],
    session_map_size: usize,
) -> i32 {
    let active_repeat = count_active_repeat_sessions(sessions);
    if active_repeat >= 4 {
        160
    } else if active_repeat >= 2 {
        100
    } else if session_map_size >= 2 {
        80
    } else {
        50
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger_watch(engine_running: bool) -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: FeatureRunMode::Trigger,
            trigger_phase: TriggerSessionPhase::Monitoring,
            repeat_session: true,
            engine_running,
            ..SessionRunPolicyInput::default()
        }
    }

    fn trigger_cooldown() -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: FeatureRunMode::Trigger,
            trigger_phase: TriggerSessionPhase::Cooldown,
            repeat_session: true,
            engine_running: false,
            ..SessionRunPolicyInput::default()
        }
    }

    fn trigger_action(engine_running: bool) -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: FeatureRunMode::Trigger,
            trigger_phase: TriggerSessionPhase::RunningAction,
            repeat_session: true,
            engine_running,
            run_loop_number: 1,
            ..SessionRunPolicyInput::default()
        }
    }

    fn repeat_infinite(engine_running: bool) -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: FeatureRunMode::RepeatInfinite,
            repeat_session: true,
            engine_running,
            ..SessionRunPolicyInput::default()
        }
    }

    fn hold_active(engine_running: bool) -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: FeatureRunMode::Hold,
            hold_run_active: true,
            repeat_session: true,
            engine_running,
            ..SessionRunPolicyInput::default()
        }
    }

    #[test]
    fn manual_scenarios_match_cpp_sim() {
        let watch = trigger_watch(true);
        assert!(is_session_active(&watch));
        assert!(!is_in_active_workflow_run(&watch));
        assert_eq!(
            workflow_refresh_on_project_edit(&watch),
            WorkflowRefreshDecision::Defer
        );
        assert!(!is_early_loop_mouse_lock_window(&watch));

        let watch_idle = trigger_watch(false);
        assert_eq!(
            workflow_refresh_on_project_edit(&watch_idle),
            WorkflowRefreshDecision::Immediate
        );

        let action = trigger_action(true);
        assert!(is_in_active_workflow_run(&action));
        assert!(has_any_active_workflow_engine(&[action]));

        let mut early_lock = trigger_action(false);
        early_lock.lock_mouse_during_first_loop_count = 3;
        early_lock.run_loop_number = 2;
        assert!(is_early_loop_mouse_lock_window(&early_lock));
        early_lock.run_loop_number = 4;
        assert!(!is_early_loop_mouse_lock_window(&early_lock));

        let watch_plus_idle = [trigger_watch(false), repeat_infinite(false)];
        assert!(has_any_running_session(&watch_plus_idle));
        assert!(!has_any_active_workflow_engine(&watch_plus_idle));
        assert_eq!(active_workflow_session_indices(&watch_plus_idle), vec![1]);

        let cooldown = trigger_cooldown();
        assert!(!is_in_active_workflow_run(&cooldown));
        assert_eq!(
            workflow_refresh_on_project_edit(&cooldown),
            WorkflowRefreshDecision::Immediate
        );

        let repeat_count = SessionRunPolicyInput {
            running_mode: FeatureRunMode::RepeatCount,
            repeat_session: true,
            repeat_remaining: 2,
            engine_running: false,
            ..SessionRunPolicyInput::default()
        };
        assert!(is_in_active_workflow_run(&repeat_count));

        assert!(is_in_active_workflow_run(&hold_active(false)));

        let stale = SessionRunPolicyInput {
            repeat_session: false,
            ..SessionRunPolicyInput::default()
        };
        assert!(!is_session_active(&stale));

        let hold_released = SessionRunPolicyInput {
            running_mode: FeatureRunMode::Hold,
            hold_run_active: false,
            repeat_session: false,
            engine_running: false,
            ..SessionRunPolicyInput::default()
        };
        assert!(!is_session_active(&hold_released));

        let trigger_disarmed = SessionRunPolicyInput {
            running_mode: FeatureRunMode::Trigger,
            repeat_session: false,
            trigger_phase: TriggerSessionPhase::None,
            ..SessionRunPolicyInput::default()
        };
        assert!(!is_session_active(&trigger_disarmed));
    }

    #[test]
    fn hold_burst_and_continue_match_cpp_sim() {
        let hold_engine = hold_active(true);
        assert!(is_capturing_workflow_burst(&hold_engine));
        assert!(is_in_active_workflow_run(&hold_engine));
        let hold_idle = hold_active(false);
        assert!(!is_capturing_workflow_burst(&hold_idle));
        assert!(has_any_capturing_workflow_burst(&[hold_engine, hold_idle]));

        let watch = trigger_watch(false);
        assert!(!is_capturing_workflow_burst(&watch));
        assert!(has_any_capturing_workflow_burst(&[watch, hold_engine]));
        assert_eq!(
            workflow_refresh_on_project_edit(&watch),
            WorkflowRefreshDecision::Immediate
        );

        let three = [watch, hold_idle, repeat_infinite(false)];
        assert!(has_any_running_session(&three));
        assert_eq!(active_workflow_session_indices(&three), vec![1, 2]);

        assert!(should_continue_session(&hold_engine, true));
        assert!(!should_continue_session(&hold_engine, false));
        assert!(should_continue_session(&repeat_infinite(false), false));
        assert!(should_continue_session(&trigger_watch(false), false));

        let mut repeat_count = SessionRunPolicyInput {
            running_mode: FeatureRunMode::RepeatCount,
            repeat_session: true,
            repeat_remaining: 2,
            ..SessionRunPolicyInput::default()
        };
        assert!(should_continue_session(&repeat_count, false));
        repeat_count.repeat_remaining = 0;
        assert!(!should_continue_session(&repeat_count, false));

        let repeat_mix = [
            hold_active(true),
            repeat_infinite(false),
            trigger_watch(false),
        ];
        assert_eq!(count_active_repeat_sessions(&repeat_mix), 3);
        assert!(!should_coalesce_run_ui_updates(&[hold_active(true)]));
        assert!(should_coalesce_run_ui_updates(&repeat_mix));
        assert_eq!(run_ui_debounce_interval_ms(&[hold_active(true)], 1), 50);
        let four = [
            hold_active(true),
            hold_active(true),
            repeat_infinite(false),
            repeat_infinite(false),
        ];
        assert_eq!(run_ui_debounce_interval_ms(&four, 4), 160);
        assert_eq!(run_ui_debounce_interval_ms(&repeat_mix, 3), 100);
        assert_eq!(fast_repeat_ui_flush_interval_ms(1), 80);
        assert_eq!(fast_repeat_ui_flush_interval_ms(2), 100);
        assert_eq!(fast_repeat_ui_flush_interval_ms(3), 120);
        assert_eq!(fast_repeat_ui_flush_interval_ms(4), 160);
    }

    #[test]
    fn capture_and_pin_gates() {
        assert!(allows_prepared_launch(false));
        assert!(!allows_prepared_launch(true));

        let action = trigger_action(true);
        assert!(!should_adopt_capture_target(&action, false, true, true));
        assert!(!should_adopt_capture_target(&action, true, false, false));
        let action_idle = trigger_action(false);
        assert!(should_adopt_capture_target(
            &action_idle,
            true,
            false,
            false
        ));

        let watch = trigger_watch(true);
        assert!(should_adopt_capture_target(&watch, false, false, true));
        assert!(!should_adopt_capture_target(&watch, false, false, false));

        let repeat = repeat_infinite(true);
        assert!(!should_adopt_capture_target(&repeat, true, true, true));

        assert!(!allows_target_binding_change(&[hold_active(false)]));
        assert!(allows_target_binding_change(&[]));
        assert!(!allows_target_center_pin(&[hold_active(false)]));
        assert!(allows_target_center_pin(&[trigger_watch(false)]));
    }

    #[test]
    fn exhaustive_and_fuzz_invariants_hold() {
        let exhaustive = run_session_run_policy_exhaustive_sweep();
        assert!(
            exhaustive.violations.is_empty(),
            "{:?}",
            exhaustive.violations.first()
        );
        assert!(exhaustive.states_checked > 0);

        let fuzz = run_session_run_policy_fuzz_sweep(0x8B19, 4096);
        assert!(fuzz.violations.is_empty(), "{:?}", fuzz.violations.first());
        assert!(fuzz.states_checked > 0);
    }

    #[test]
    fn mt19937_matches_libstdcxx_seed() {
        let mut rng = crate::mt19937::Mt19937::new(0x8B19);
        let expected = [
            1_861_624_217u32,
            1_522_714_473,
            4_133_769_463,
            104_617_998,
            1_531_693_976,
            1_304_232_441,
            900_343_386,
            1_410_295_993,
        ];
        for value in expected {
            assert_eq!(rng.next_u32(), value);
        }
    }
}
