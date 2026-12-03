use crate::mt19937::Mt19937;
use crate::{
    is_in_active_workflow_run, is_session_active, workflow_refresh_on_project_edit, FeatureRunMode,
    SessionRunPolicyInput, TriggerSessionPhase, WorkflowRefreshDecision,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRunPolicyViolation {
    pub invariant_id: &'static str,
    pub message_ko: &'static str,
    pub detail_en: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRunPolicySweepResult {
    pub states_checked: i32,
    pub violations: Vec<SessionRunPolicyViolation>,
}

fn add(
    out: &mut Vec<SessionRunPolicyViolation>,
    id: &'static str,
    message_ko: &'static str,
    detail_en: &'static str,
) {
    out.push(SessionRunPolicyViolation {
        invariant_id: id,
        message_ko,
        detail_en,
    });
}

pub fn check_session_run_policy_invariants(
    session: &SessionRunPolicyInput,
) -> Vec<SessionRunPolicyViolation> {
    let mut violations = Vec::new();
    let active = is_session_active(session);
    let workflow_active = is_in_active_workflow_run(session);
    let early_lock = crate::is_early_loop_mouse_lock_window(session);
    let refresh = workflow_refresh_on_project_edit(session);

    if workflow_active && !active {
        add(
            &mut violations,
            "active_workflow_implies_active_session",
            "워크플로 실행 중인데 세션이 비활성으로 판정됨",
            "isInActiveWorkflowRun true but isSessionActive false",
        );
    }
    if session.running_mode == FeatureRunMode::Trigger {
        if workflow_active && session.trigger_phase != TriggerSessionPhase::RunningAction {
            add(
                &mut violations,
                "trigger_workflow_only_on_action",
                "트리거 감시/쿨다운인데 워크플로 실행 중으로 판정됨",
                "trigger workflow active outside RunningAction",
            );
        }
        if !workflow_active && session.trigger_phase == TriggerSessionPhase::RunningAction && active
        {
            add(
                &mut violations,
                "trigger_action_is_workflow",
                "트리거 동작 단계인데 워크플로 실행 중이 아님",
                "RunningAction with active session but not active workflow",
            );
        }
    }
    if early_lock {
        if session.lock_mouse_during_first_loop_count <= 0 {
            add(
                &mut violations,
                "early_lock_requires_setting",
                "초기 루프 마우스 잠금이 켜졌는데 설정값이 0 이하",
                "early lock window without lockMouseDuringFirstLoopCount",
            );
        }
        if session.early_loop_mouse_lock_released {
            add(
                &mut violations,
                "early_lock_not_when_released",
                "초기 루프 잠금 해제 후에도 잠금 구간으로 판정됨",
                "early lock window after earlyLoopMouseLockReleased",
            );
        }
        if session.running_mode == FeatureRunMode::Trigger
            && session.trigger_phase != TriggerSessionPhase::RunningAction
        {
            add(
                &mut violations,
                "early_lock_not_during_trigger_watch",
                "트리거 감시/쿨다운 중 초기 루프 마우스 잠금이 켜짐",
                "early lock during trigger non-action phase",
            );
        }
    }
    if !active && refresh != WorkflowRefreshDecision::SkipInactive {
        add(
            &mut violations,
            "refresh_skip_when_inactive",
            "비활성 세션인데 워크플로 편집 반영 정책이 SkipInactive가 아님",
            "inactive session with non-SkipInactive refresh",
        );
    }
    if active && session.engine_running && refresh != WorkflowRefreshDecision::Defer {
        add(
            &mut violations,
            "refresh_defer_when_engine",
            "엔진 실행 중인데 워크플로 편집이 즉시 반영됨",
            "engine running but refresh is not Defer",
        );
    }
    if active && !session.engine_running && refresh != WorkflowRefreshDecision::Immediate {
        add(
            &mut violations,
            "refresh_immediate_when_idle_engine",
            "엔진이 멈춘 활성 세션인데 워크플로 편집이 지연됨",
            "active session with idle engine but refresh is not Immediate",
        );
    }
    if session.engine_running && !active {
        add(
            &mut violations,
            "engine_implies_active_session",
            "엔진이 도는데 세션이 비활성으로 판정됨",
            "engineRunning true but isSessionActive false",
        );
    }
    if session.engine_running
        != crate::has_any_active_workflow_engine(std::slice::from_ref(session))
    {
        add(
            &mut violations,
            "aggregate_engine_matches_input",
            "업데이트 차단(엔진 실행) 집계 결과가 입력과 불일치",
            "hasAnyActiveWorkflowEngine mismatch for single session",
        );
    }
    if active != crate::has_any_running_session(std::slice::from_ref(session)) {
        add(
            &mut violations,
            "aggregate_session_matches_input",
            "세션 활성 집계 결과가 입력과 불일치",
            "hasAnyRunningSession mismatch for single session",
        );
    }
    let index_lists_workflow =
        !crate::active_workflow_session_indices(std::slice::from_ref(session)).is_empty();
    if workflow_active != index_lists_workflow {
        add(
            &mut violations,
            "active_workflow_index_consistent",
            "활성 워크플로 목록과 단일 세션 판정이 불일치",
            "activeWorkflowSessionIndices disagrees with isInActiveWorkflowRun",
        );
    }
    violations
}

fn make_input(
    mode: FeatureRunMode,
    phase: TriggerSessionPhase,
    repeat_session: bool,
    hold_run_active: bool,
    engine_running: bool,
    lock_loops: i32,
    early_released: bool,
    run_loop_number: i32,
) -> SessionRunPolicyInput {
    SessionRunPolicyInput {
        running_mode: mode,
        trigger_phase: phase,
        repeat_session,
        hold_run_active,
        engine_running,
        lock_mouse_during_first_loop_count: lock_loops,
        early_loop_mouse_lock_released: early_released,
        run_loop_number,
        session_iteration: if run_loop_number > 0 {
            run_loop_number - 1
        } else {
            0
        },
        repeat_remaining: if repeat_session { 2 } else { 0 },
    }
}

const MODES: [FeatureRunMode; 4] = [
    FeatureRunMode::Hold,
    FeatureRunMode::RepeatInfinite,
    FeatureRunMode::RepeatCount,
    FeatureRunMode::Trigger,
];

const PHASES: [TriggerSessionPhase; 4] = [
    TriggerSessionPhase::None,
    TriggerSessionPhase::Monitoring,
    TriggerSessionPhase::RunningAction,
    TriggerSessionPhase::Cooldown,
];

fn is_plausible_input(input: &SessionRunPolicyInput) -> bool {
    if input.running_mode != FeatureRunMode::Trigger
        && input.trigger_phase != TriggerSessionPhase::None
    {
        return false;
    }
    if input.running_mode == FeatureRunMode::Hold
        && !input.hold_run_active
        && !input.engine_running
        && !input.repeat_session
    {
        return false;
    }
    true
}

pub fn run_session_run_policy_exhaustive_sweep() -> SessionRunPolicySweepResult {
    let mut result = SessionRunPolicySweepResult {
        states_checked: 0,
        violations: Vec::new(),
    };
    let flags = [false, true];
    let lock_values = [0, 2, 5];
    let loop_numbers = [0, 1, 4];
    for mode in MODES {
        for phase in PHASES {
            for repeat_session in flags {
                for hold_run_active in flags {
                    for engine_running in flags {
                        for lock_loops in lock_values {
                            for early_released in flags {
                                for run_loop in loop_numbers {
                                    let input = make_input(
                                        mode,
                                        phase,
                                        repeat_session,
                                        hold_run_active,
                                        engine_running,
                                        lock_loops,
                                        early_released,
                                        run_loop,
                                    );
                                    if !is_plausible_input(&input) {
                                        continue;
                                    }
                                    result.states_checked += 1;
                                    result
                                        .violations
                                        .extend(check_session_run_policy_invariants(&input));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    result
}

pub fn run_session_run_policy_fuzz_sweep(
    seed: u32,
    sample_count: i32,
) -> SessionRunPolicySweepResult {
    let mut result = SessionRunPolicySweepResult {
        states_checked: 0,
        violations: Vec::new(),
    };
    let mut rng = Mt19937::new(seed);
    for _ in 0..sample_count {
        let mut input = SessionRunPolicyInput::default();
        input.running_mode = MODES[(rng.next_u32() as usize) % MODES.len()];
        input.trigger_phase = PHASES[(rng.next_u32() as usize) % PHASES.len()];
        input.repeat_session = (rng.next_u32() & 1) != 0;
        input.hold_run_active = (rng.next_u32() & 1) != 0;
        input.engine_running = (rng.next_u32() & 1) != 0;
        input.lock_mouse_during_first_loop_count = (rng.next_u32() % 8) as i32;
        input.early_loop_mouse_lock_released = (rng.next_u32() & 1) != 0;
        input.run_loop_number = (rng.next_u32() % 10) as i32;
        input.session_iteration = (rng.next_u32() % 10) as i32;
        input.repeat_remaining = (rng.next_u32() % 5) as i32;
        if !is_plausible_input(&input) {
            continue;
        }
        result.states_checked += 1;
        result
            .violations
            .extend(check_session_run_policy_invariants(&input));
    }
    result
}
