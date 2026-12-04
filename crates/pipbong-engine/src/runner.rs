use pipbong_model::{Block, ImageFindBlock, Workflow};

use crate::blocks::{self, wait_while_paused, BlockOutcome};
use crate::context::{RunContext, RunEvent};
use crate::platform::Platform;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub success: bool,
    pub message: String,
    pub jump_to_block_index: i64,
}

impl Default for RunResult {
    fn default() -> Self {
        Self {
            success: true,
            message: "정상 완료".into(),
            jump_to_block_index: -1,
        }
    }
}

struct FailureResolution {
    handled: bool,
    continue_at: i64,
}

pub fn run<P: Platform>(workflow: &Workflow, ctx: &mut RunContext, platform: &mut P) -> RunResult {
    // A primed trigger action keeps the monitor's used rectangles and last match.
    if ctx.image_find_primed_block < 0 {
        ctx.clear_consumed_matches();
    }
    if ctx.trigger_monitor_block >= 0 {
        return execute_single(workflow, ctx.trigger_monitor_block, ctx, platform);
    }

    let mut overall = RunResult::default();
    let block_count = workflow.blocks.len() as i64;
    let mut index = 0i64;
    while index < block_count {
        if !wait_while_paused(ctx, platform) || ctx.stop {
            overall.success = false;
            overall.message = "사용자가 중지함".into();
            break;
        }

        if let Some(region) = workflow.loop_region_starting_at(index).cloned() {
            let loop_result = run_loop_region(workflow, &region, ctx, platform);
            if loop_result.jump_to_block_index >= 0 {
                index = loop_result.jump_to_block_index;
                continue;
            }
            if !loop_result.success {
                overall.success = false;
                overall.message = loop_result.message;
                break;
            }
            index = region.end_index + 1;
            continue;
        }

        let step = execute_single(workflow, index, ctx, platform);
        if !step.success {
            let resolution = resolve_detection_failure(workflow, index, ctx, platform, &step);
            match apply_resolution(resolution, 0, block_count - 1, &mut overall) {
                Apply::Continue(next) => {
                    index = next;
                    continue;
                }
                Apply::Finished => break,
                Apply::Unhandled => {
                    overall.success = false;
                    overall.message = step.message;
                    break;
                }
            }
        }
        index += 1;
    }
    overall
}

fn run_loop_region<P: Platform>(
    workflow: &Workflow,
    region: &pipbong_model::LoopRegion,
    ctx: &mut RunContext,
    platform: &mut P,
) -> RunResult {
    if !ctx.enter_nesting() {
        let mut result = RunResult::default();
        result.success = false;
        result.message = "반복 구간이 너무 깊게 중첩됨".into();
        ctx.log(result.message.clone());
        return result;
    }

    let mut iteration = 0i64;
    loop {
        if !wait_while_paused(ctx, platform) || ctx.stop {
            ctx.leave_nesting();
            let mut result = RunResult::default();
            result.success = false;
            result.message = "사용자가 중지함".into();
            return result;
        }

        iteration += 1;
        ctx.clear_detection_failed();
        let saved_miss_limit = ctx.max_miss_attempts;
        if region.exit_condition == "DetectionFailed" && region.detection_miss_limit > 0 {
            ctx.max_miss_attempts = region.detection_miss_limit.max(0);
        }
        let run_result = execute_range(
            workflow,
            region.start_index,
            region.end_index,
            ctx,
            platform,
        );
        ctx.max_miss_attempts = saved_miss_limit;

        if run_result.jump_to_block_index >= 0 {
            ctx.leave_nesting();
            return run_result;
        }
        if ctx.stop {
            ctx.leave_nesting();
            let mut result = RunResult::default();
            result.success = false;
            result.message = "사용자가 중지함".into();
            return result;
        }
        if should_exit(&region.exit_condition, ctx, run_result.success) {
            ctx.log(format!(
                "반복 구간 종료 · 단계 #{}~#{} · {} · {iteration}회",
                region.start_index + 1,
                region.end_index + 1,
                exit_name(&region.exit_condition)
            ));
            ctx.leave_nesting();
            let mut result = RunResult::default();
            result.message = "반복 구간 완료".into();
            return result;
        }
        if !run_result.success && region.exit_condition != "DetectionFailed" {
            ctx.leave_nesting();
            return run_result;
        }
        if !run_result.success
            && region.exit_condition == "DetectionFailed"
            && !ctx.detection_failed
        {
            ctx.leave_nesting();
            return run_result;
        }
    }
}

fn should_exit(condition: &str, ctx: &RunContext, body_succeeded: bool) -> bool {
    match condition {
        "DetectionSucceeded" => body_succeeded && ctx.has_last_match,
        "LastMatchSuccess" => ctx.has_last_match,
        "LastMatchFailed" => !ctx.has_last_match || ctx.detection_failed,
        _ => !body_succeeded && ctx.detection_failed,
    }
}

fn exit_name(condition: &str) -> &str {
    match condition {
        "DetectionSucceeded" => "DetectionSucceeded",
        "LastMatchSuccess" => "LastMatchSuccess",
        "LastMatchFailed" => "LastMatchFailed",
        _ => "DetectionFailed",
    }
}

fn execute_range<P: Platform>(
    workflow: &Workflow,
    start: i64,
    end: i64,
    ctx: &mut RunContext,
    platform: &mut P,
) -> RunResult {
    let mut overall = RunResult::default();
    let mut index = start;
    while index <= end {
        let step = execute_single(workflow, index, ctx, platform);
        if !step.success {
            let resolution = resolve_detection_failure(workflow, index, ctx, platform, &step);
            match apply_resolution(resolution, start, end, &mut overall) {
                Apply::Continue(next) => {
                    index = next;
                    continue;
                }
                Apply::Finished => return overall,
                Apply::Unhandled => return step,
            }
        }
        if ctx.stop {
            overall.success = false;
            overall.message = "사용자가 중지함".into();
            return overall;
        }
        index += 1;
    }
    overall
}

enum Apply {
    Continue(i64),
    Finished,
    Unhandled,
}

fn apply_resolution(
    resolution: FailureResolution,
    range_start: i64,
    range_end: i64,
    overall: &mut RunResult,
) -> Apply {
    if !resolution.handled || resolution.continue_at < 0 {
        return Apply::Unhandled;
    }
    if resolution.continue_at < range_start || resolution.continue_at > range_end {
        overall.jump_to_block_index = resolution.continue_at;
        overall.success = true;
        overall.message = "정상 완료".into();
        return Apply::Finished;
    }
    Apply::Continue(resolution.continue_at)
}

fn resolve_detection_failure<P: Platform>(
    workflow: &Workflow,
    current: i64,
    ctx: &mut RunContext,
    platform: &mut P,
    failed: &RunResult,
) -> FailureResolution {
    let Some(image_find) = image_find_at(workflow, current) else {
        return FailureResolution {
            handled: false,
            continue_at: -1,
        };
    };
    if !ctx.detection_failed {
        return FailureResolution {
            handled: false,
            continue_at: -1,
        };
    }
    let image_find = image_find.clone();

    if image_find.retry_after_next && !ctx.defer_retry_used(current) {
        ctx.mark_defer_retry(current);
        let retry_count = ctx.increment_retry_count(current);
        notify_failure(ctx, current, retry_count);
        ctx.clear_detection_failed();
        if current + 1 < workflow.blocks.len() as i64 {
            let next = execute_single(workflow, current + 1, ctx, platform);
            if !next.success && !ctx.detection_failed && !ctx.stop {
                return FailureResolution {
                    handled: false,
                    continue_at: -1,
                };
            }
        }
        ctx.log(format!(
            "화면에서 찾지 못함 → 다음 동작 후 재시도 (단계 #{})",
            current + 1
        ));
        return FailureResolution {
            handled: true,
            continue_at: current,
        };
    }

    if image_find.return_to_previous {
        let previous = previous_image_find(workflow, current);
        if previous >= 0 {
            ctx.clear_defer_retry(current);
            let return_count = ctx.increment_return_count(current);
            notify_failure(ctx, current, return_count);
            ctx.events.push(RunEvent::ReturnToPrevious {
                source: current,
                target: previous,
            });
            ctx.clear_detection_failed();
            ctx.log(format!(
                "화면에서 찾지 못함 → 이전 검색 단계 #{}으로 이동",
                previous + 1
            ));
            return FailureResolution {
                handled: true,
                continue_at: previous,
            };
        }
    }

    if image_find.retry_after_next && ctx.defer_retry_used(current) {
        let next = next_image_find(workflow, current);
        ctx.clear_defer_retry(current);
        ctx.clear_detection_failed();
        if next >= 0 {
            let retry_count = ctx.increment_retry_count(current);
            notify_failure(ctx, current, retry_count);
            ctx.log(format!(
                "화면에서 찾지 못함 → 다음 검색 단계 #{}으로 이동",
                next + 1
            ));
            return FailureResolution {
                handled: true,
                continue_at: next,
            };
        }
        let _ = failed;
    }

    FailureResolution {
        handled: false,
        continue_at: -1,
    }
}

fn notify_failure(ctx: &mut RunContext, index: i64, _changed: i64) {
    ctx.events.push(RunEvent::FailureHandling {
        index,
        return_count: ctx.return_count(index),
        retry_count: ctx.retry_count(index),
    });
}

fn execute_single<P: Platform>(
    workflow: &Workflow,
    index: i64,
    ctx: &mut RunContext,
    platform: &mut P,
) -> RunResult {
    let mut overall = RunResult::default();
    let Some(block) = workflow.blocks.get(index as usize) else {
        overall.success = false;
        overall.message = "잘못된 단계 번호".into();
        return overall;
    };
    if !wait_while_paused(ctx, platform) || ctx.stop {
        overall.success = false;
        overall.message = "사용자가 중지함".into();
        return overall;
    }

    let started = blocks::summary(block);
    ctx.events.push(RunEvent::Started {
        index,
        summary: started,
    });
    let started_at = platform.now_ms();
    ctx.active_block = index;
    let outcome = blocks::execute(block, ctx, platform);
    ctx.active_block = -1;
    let duration = (platform.now_ms() - started_at).max(0);
    emit_match(ctx, index, block, &outcome);
    ctx.events.push(RunEvent::Finished {
        index,
        success: outcome.success,
        message: outcome.message.clone(),
        duration_ms: duration,
        match_duration_ms: outcome.match_duration_ms,
        poll_attempts: outcome.poll_attempts,
    });
    if outcome.success && matches!(block, Block::ImageFind(_)) {
        ctx.clear_defer_retry(index);
    }
    overall.success = outcome.success;
    overall.message = outcome.message;
    overall
}

fn emit_match(ctx: &mut RunContext, index: i64, block: &Block, outcome: &BlockOutcome) {
    if !matches!(block, Block::ImageFind(_)) {
        return;
    }
    if outcome.success && ctx.has_last_match {
        ctx.events.push(RunEvent::Match {
            index,
            threshold: ctx.last_match_threshold,
            confidence: ctx.last_match_confidence,
            matched: true,
            point: Some(ctx.last_match),
        });
    } else if !outcome.success && ctx.has_attempt {
        ctx.events.push(RunEvent::Match {
            index,
            threshold: ctx.attempt_threshold,
            confidence: ctx.attempt_confidence,
            matched: false,
            point: if ctx.has_attempt_point {
                Some(ctx.attempt_point)
            } else {
                None
            },
        });
    }
}

fn image_find_at(workflow: &Workflow, index: i64) -> Option<&ImageFindBlock> {
    match workflow.blocks.get(index as usize)? {
        Block::ImageFind(block) => Some(block),
        _ => None,
    }
}

fn previous_image_find(workflow: &Workflow, current: i64) -> i64 {
    let mut index = current - 1;
    while index >= 0 {
        if matches!(
            workflow.blocks.get(index as usize),
            Some(Block::ImageFind(_))
        ) {
            return index;
        }
        index -= 1;
    }
    let last = last_image_find(workflow);
    if last >= 0 && last != current {
        last
    } else {
        -1
    }
}

fn next_image_find(workflow: &Workflow, current: i64) -> i64 {
    let mut index = current + 1;
    while (index as usize) < workflow.blocks.len() {
        if matches!(
            workflow.blocks.get(index as usize),
            Some(Block::ImageFind(_))
        ) {
            return index;
        }
        index += 1;
    }
    let first = first_image_find(workflow);
    if first >= 0 && first != current {
        first
    } else {
        -1
    }
}

fn first_image_find(workflow: &Workflow) -> i64 {
    workflow
        .blocks
        .iter()
        .position(|block| matches!(block, Block::ImageFind(_)))
        .map(|index| index as i64)
        .unwrap_or(-1)
}

fn last_image_find(workflow: &Workflow) -> i64 {
    workflow
        .blocks
        .iter()
        .rposition(|block| matches!(block, Block::ImageFind(_)))
        .map(|index| index as i64)
        .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::SYNTHETIC_SUPPRESS_MS;
    use crate::keyboard::KeyboardInput;
    use crate::mouse::{
        MouseInput, MK_LBUTTON, MK_RBUTTON, MK_SHIFT, MOUSE_LEFT_DOWN, MOUSE_LEFT_UP, MOUSE_WHEEL,
        MOUSE_X_DOWN, MOUSE_X_UP, WHEEL_DELTA, WM_LBUTTONDOWN, WM_LBUTTONUP, XBUTTON1,
    };
    use crate::platform::{
        ClickKind, ClientButton, FindResult, ImageFindSources, KeyEdge, ModifierDown, TextUnit,
        UnicodeStroke,
    };
    use pipbong_model::ImageFindBlock;
    use pipbong_model::{ClickBlock, KeyPressBlock, LoopRegion, TextBlock, WaitBlock};
    use pipbong_vision::{resized_gray, BgrImage, GrayImage};
    use std::collections::{HashSet, VecDeque};

    struct Script {
        now: i64,
        sleeps: i32,
        stop_after_sleeps: Option<i32>,
        random_returns_max: bool,
        held: ModifierDown,
        held_keys: HashSet<i64>,
        finds: VecDeque<FindResult>,
        miss_limits: Vec<i64>,
        cursor_client: VecDeque<Option<(i64, i64)>>,
        closed_windows: HashSet<u64>,
        failed_client_to_screen: HashSet<u64>,
        failed_screen_to_client: HashSet<u64>,
    }

    impl Default for Script {
        fn default() -> Self {
            Self {
                now: 0,
                sleeps: 0,
                stop_after_sleeps: None,
                random_returns_max: false,
                held: ModifierDown::default(),
                held_keys: HashSet::new(),
                finds: VecDeque::new(),
                miss_limits: Vec::new(),
                cursor_client: VecDeque::new(),
                closed_windows: HashSet::new(),
                failed_client_to_screen: HashSet::new(),
                failed_screen_to_client: HashSet::new(),
            }
        }
    }

    impl Platform for Script {
        fn now_ms(&mut self) -> i64 {
            self.now
        }

        fn sleep_ms(&mut self, ms: i64, ctx: &mut RunContext) {
            self.sleeps += 1;
            self.now += ms;
            if self.stop_after_sleeps == Some(self.sleeps) {
                ctx.stop = true;
            }
        }

        fn modifiers_physically_down(&mut self, _ctx: &mut RunContext) -> ModifierDown {
            self.held
        }

        fn key_physically_down(&mut self, virtual_key: i64, _ctx: &mut RunContext) -> bool {
            self.held_keys.contains(&virtual_key)
        }

        fn cursor_client_point(&mut self, _hwnd: u64, _ctx: &mut RunContext) -> Option<(i64, i64)> {
            self.cursor_client.pop_front().flatten()
        }

        fn target_window_open(&mut self, hwnd: u64, _ctx: &mut RunContext) -> bool {
            hwnd != 0 && !self.closed_windows.contains(&hwnd)
        }

        fn client_conversion_failed(&mut self, hwnd: u64, _ctx: &mut RunContext) -> bool {
            self.failed_client_to_screen.contains(&hwnd)
        }

        fn screen_conversion_failed(&mut self, hwnd: u64, _ctx: &mut RunContext) -> bool {
            self.failed_screen_to_client.contains(&hwnd)
        }

        fn random_inclusive(&mut self, min: i64, max: i64) -> i64 {
            if self.random_returns_max {
                max
            } else {
                min
            }
        }

        fn find(&mut self, _block: &ImageFindBlock, ctx: &mut RunContext) -> FindResult {
            self.miss_limits.push(ctx.max_miss_attempts);
            self.finds.pop_front().unwrap_or_else(FindResult::miss)
        }
    }

    fn wait(ms: i64) -> Block {
        Block::Wait(WaitBlock {
            ms,
            min_ms: 0,
            max_ms: 0,
            random_range: false,
        })
    }

    fn text(value: &str) -> Block {
        Block::Text(TextBlock { text: value.into() })
    }

    fn key_q() -> Block {
        Block::KeyPress(KeyPressBlock {
            virtual_key: 81,
            action: "Tap".into(),
            use_main_key: true,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        })
    }

    fn client_metrics() -> crate::context::WindowMetrics {
        crate::context::WindowMetrics {
            frame: crate::context::TargetFrame {
                x: 100,
                y: 50,
                width: 80,
                height: 60,
            },
            client_width: 80,
            client_height: 60,
            client_origin: Some((100, 50)),
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        }
    }

    fn click_last_match(offset: bool, x: i64, y: i64) -> Block {
        Block::Click(ClickBlock {
            target: "LastMatch".into(),
            x,
            y,
            last_match_relative_offset: offset,
            button: "Left".into(),
            action: "Tap".into(),
            count: 1,
            use_client_coordinates: true,
            ctrl: false,
            alt: false,
            shift: false,
        })
    }

    fn image(retry: bool, back: bool) -> Block {
        let mut block = ImageFindBlock::default();
        block.templates.push("mark.png".into());
        block.retry_after_next = retry;
        block.return_to_previous = back;
        Block::ImageFind(block)
    }

    fn region(start: i64, end: i64, exit: &str, miss_limit: i64) -> LoopRegion {
        LoopRegion {
            id: "region".into(),
            start_index: start,
            end_index: end,
            exit_condition: exit.into(),
            detection_miss_limit: miss_limit,
        }
    }

    fn messages(ctx: &RunContext) -> Vec<String> {
        ctx.events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Finished { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    fn logs(ctx: &RunContext) -> Vec<String> {
        ctx.events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Log(message) => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn wait_then_text_keeps_order_and_duration() {
        let workflow = Workflow {
            blocks: vec![wait(100), text("안녕")],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["100ms 대기", "텍스트 입력 · 안녕"]);
        assert_eq!(script.sleeps, 2);
        assert!(matches!(
            ctx.events[1],
            RunEvent::Finished {
                duration_ms: 100,
                match_duration_ms: -1,
                poll_attempts: -1,
                ..
            }
        ));
        assert_eq!(ctx.text_units.len(), 2);
    }

    #[test]
    fn stop_before_the_second_block_and_mid_wait() {
        let workflow = Workflow {
            blocks: vec![wait(0), text("다음")],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.stop = true;
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(!result.success);
        assert_eq!(result.message, "사용자가 중지함");
        assert!(messages(&ctx).is_empty());

        let workflow = Workflow {
            blocks: vec![wait(100)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            stop_after_sleeps: Some(1),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(!result.success);
        assert_eq!(result.message, "대기 중 중지됨");
        assert_eq!(script.sleeps, 1);
    }

    #[test]
    fn random_wait_text_newlines_and_key_summary() {
        let workflow = Workflow {
            blocks: vec![
                Block::Wait(WaitBlock {
                    ms: 0,
                    min_ms: 10,
                    max_ms: 20,
                    random_range: true,
                }),
                text("A\r\nB"),
                key_q(),
            ],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            random_returns_max: true,
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["20ms 대기", "텍스트 입력 · A B", "Q 탭"]);
        assert_eq!(
            ctx.text_units,
            vec![
                TextUnit::Scalar(b'A' as u16),
                TextUnit::Enter,
                TextUnit::Scalar(b'B' as u16)
            ]
        );
        assert_eq!(ctx.keys[0].virtual_key, 81);
        assert_eq!(ctx.keys[0].action, "Tap");
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x0D,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x0D,
                    down: false
                },
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                }
            ]
        );
        assert_eq!(
            ctx.unicode_strokes,
            vec![
                UnicodeStroke {
                    scan: b'A' as u16,
                    down: true
                },
                UnicodeStroke {
                    scan: b'A' as u16,
                    down: false
                },
                UnicodeStroke {
                    scan: b'B' as u16,
                    down: true
                },
                UnicodeStroke {
                    scan: b'B' as u16,
                    down: false
                }
            ]
        );
        assert!(ctx.keys.iter().all(|key| key.virtual_key != 0x0D));
    }

    #[test]
    fn text_types_unicode_without_tracking_and_tabs_like_a_key() {
        let workflow = Workflow {
            blocks: vec![text("가\t😀")],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.now_ms = 1000;
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(
            ctx.unicode_strokes,
            vec![
                UnicodeStroke {
                    scan: 0xAC00,
                    down: true
                },
                UnicodeStroke {
                    scan: 0xAC00,
                    down: false
                },
                UnicodeStroke {
                    scan: 0xD83D,
                    down: true
                },
                UnicodeStroke {
                    scan: 0xD83D,
                    down: false
                },
                UnicodeStroke {
                    scan: 0xDE00,
                    down: true
                },
                UnicodeStroke {
                    scan: 0xDE00,
                    down: false
                }
            ]
        );
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x09,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x09,
                    down: false
                }
            ]
        );
        assert!(ctx.keys.is_empty());
        assert!(ctx.synthetic_keys.is_empty());
        assert!(ctx.ever_injected_key(0x09));
        assert!(!ctx.ever_injected_key(0xAC00));
        assert!(ctx.should_suppress_interrupt(0x09));
        assert!(!ctx.should_suppress_interrupt(0xAC00));
        assert_eq!(ctx.input_pauses, vec![35]);

        let mut ctx = RunContext::default();
        ctx.now_ms = 50;
        ctx.synthetic_keys.insert(0x0D);
        ctx.note_tracked_key(0x0D, true);
        let workflow = Workflow {
            blocks: vec![text("\n")],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            held_keys: HashSet::from([0x0D]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert!(ctx.unicode_strokes.is_empty());
        assert_eq!(
            ctx.key_edges,
            vec![KeyEdge {
                virtual_key: 0x0D,
                down: false
            }]
        );
        assert!(ctx.synthetic_keys.contains(&0x0D));
        assert_eq!(ctx.synthetic_suppress_until(0x0D), Some(350));
        assert_eq!(ctx.input_pauses, vec![30]);
    }

    #[test]
    fn known_keys_are_scancodes_and_session_release_uses_the_same_form() {
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        let mut down = key_press(0x25);
        down.action = "Down".into();
        let workflow = Workflow {
            blocks: vec![key_q(), Block::KeyPress(down)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(
            ctx.keyboard_inputs,
            vec![
                KeyboardInput {
                    virtual_key: 0,
                    scan: 0x10,
                    key_up: false,
                    scancode: true,
                    extended: false,
                },
                KeyboardInput {
                    virtual_key: 0,
                    scan: 0x10,
                    key_up: true,
                    scancode: true,
                    extended: false,
                },
                KeyboardInput {
                    virtual_key: 0,
                    scan: 0x4B,
                    key_up: false,
                    scancode: true,
                    extended: true,
                },
            ]
        );
        ctx.release_tracked_input();
        assert_eq!(
            ctx.keyboard_inputs.last().copied(),
            Some(KeyboardInput {
                virtual_key: 0,
                scan: 0x4B,
                key_up: true,
                scancode: true,
                extended: true,
            })
        );
    }

    #[test]
    fn key_edges_press_modifiers_before_the_main_key_and_release_in_reverse() {
        let block = KeyPressBlock {
            virtual_key: 81,
            action: "Tap".into(),
            use_main_key: true,
            ctrl_action: "Down".into(),
            alt_action: "Tap".into(),
            shift_action: "Down".into(),
        };
        let workflow = Workflow {
            blocks: vec![Block::KeyPress(block.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["Ctrl↓+Alt↔+Shift↓+Q 탭"]);
        assert_eq!(script.sleeps, 0);
        assert_eq!(ctx.input_pauses, vec![35, 35]);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x11,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x12,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x12,
                    down: false
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: false
                },
                KeyEdge {
                    virtual_key: 0x11,
                    down: false
                },
            ]
        );

        let mut ctx = RunContext::default();
        let mut script = Script {
            held: ModifierDown {
                ctrl: true,
                ..ModifierDown::default()
            },
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["Ctrl↓+Alt↔+Shift↓+Q 탭"]);
        assert!(ctx.key_edges.iter().all(|edge| edge.virtual_key != 0x11));
        assert_eq!(ctx.input_pauses, vec![35, 35]);

        let modifiers_only = KeyPressBlock {
            virtual_key: 81,
            action: "Tap".into(),
            use_main_key: false,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "Down".into(),
        };
        let workflow = Workflow {
            blocks: vec![Block::KeyPress(modifiers_only)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert_eq!(messages(&ctx), ["Shift↓"]);
        assert_eq!(
            ctx.key_edges,
            vec![KeyEdge {
                virtual_key: 0x10,
                down: true
            }]
        );
        assert!(ctx.input_pauses.is_empty());
        let _ = result;

        let held_shift_tap = KeyPressBlock {
            virtual_key: 0x10,
            action: "Tap".into(),
            use_main_key: true,
            ctrl_action: "Down".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        };
        let workflow = Workflow {
            blocks: vec![Block::KeyPress(held_shift_tap)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            held: ModifierDown {
                shift: true,
                ..ModifierDown::default()
            },
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["Ctrl↓+Shift 탭"]);
        assert!(ctx.key_edges.is_empty());
        assert!(ctx.input_pauses.is_empty());
    }

    #[test]
    fn click_presses_modifiers_before_the_button_and_releases_a_tap() {
        let tap = ClickBlock {
            target: "Fixed".into(),
            x: 10,
            y: 20,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 1,
            use_client_coordinates: false,
            ctrl: true,
            alt: false,
            shift: true,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(messages(&ctx), ["클릭 · (10,20)"]);
        assert_eq!(ctx.clicks.len(), 1);
        assert_eq!(ctx.clicks[0].x, 10);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x11,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: false
                },
                KeyEdge {
                    virtual_key: 0x11,
                    down: false
                },
            ]
        );
        assert!(!ctx.pipbong_ctrl && !ctx.pipbong_shift);

        let mut ctx = RunContext::default();
        let mut script = Script {
            held: ModifierDown {
                ctrl: true,
                ..ModifierDown::default()
            },
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x10,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: false
                },
            ]
        );

        let mut hold = tap.clone();
        hold.action = "Down".into();
        hold.alt = false;
        let follow = KeyPressBlock {
            virtual_key: 81,
            action: "Tap".into(),
            use_main_key: true,
            ctrl_action: "Down".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(hold), Block::KeyPress(follow)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(messages(&ctx), ["누름 · (10,20)", "Ctrl↓+Q 탭"]);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x11,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x10,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
            ]
        );
        assert!(ctx.pipbong_ctrl && ctx.pipbong_shift);

        let move_only = ClickBlock {
            action: "MoveOnly".into(),
            ctrl: true,
            shift: true,
            ..tap
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(move_only)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.key_edges.is_empty());
        assert_eq!(ctx.clicks[0].kind, ClickKind::Move);
    }

    #[test]
    fn client_move_posts_shift_ctrl_and_the_three_main_buttons() {
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 77;
        ctx.pipbong_ctrl = true;
        ctx.synthetic_buttons.insert("Middle".into());
        let block = ClickBlock {
            target: "Fixed".into(),
            x: 12,
            y: -3,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "MoveOnly".into(),
            count: 1,
            use_client_coordinates: true,
            ctrl: false,
            alt: true,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(block)],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            held: ModifierDown {
                alt: true,
                shift: true,
                ..ModifierDown::default()
            },
            held_keys: HashSet::from([0x02, 0x05]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(ctx.clicks.len(), 0);
        assert_eq!(ctx.mouse_moves.len(), 1);
        let posted = ctx.mouse_moves[0];
        assert_eq!(posted.hwnd, 77);
        assert_eq!(posted.message, 0x0200);
        assert_eq!(posted.keys, 0x0004 | 0x0008 | 0x0002 | 0x0010);
        assert_eq!(posted.position, (0xFFFDu32 << 16) | 12);
    }

    #[test]
    fn same_key_tap_pulses_without_forgetting_the_hold() {
        let down = Block::KeyPress(KeyPressBlock {
            virtual_key: 81,
            action: "Down".into(),
            use_main_key: true,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        });
        let workflow = Workflow {
            blocks: vec![down.clone(), key_q()],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["Q 누름", "Q 탭"]);
        assert_eq!(script.sleeps, 0);
        assert_eq!(ctx.input_pauses, vec![30]);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
            ]
        );
        assert!(ctx.synthetic_keys.contains(&81));

        let mut ctx = RunContext::default();
        let mut script = Script {
            held_keys: HashSet::from([81]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
            ]
        );
        assert!(ctx.synthetic_keys.contains(&81));
        assert_eq!(ctx.input_pauses, vec![30]);

        let workflow = Workflow {
            blocks: vec![key_q()],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            held_keys: HashSet::from([81]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
            ]
        );
        assert!(!ctx.synthetic_keys.contains(&81));
        assert_eq!(ctx.input_pauses, vec![35]);
    }

    #[test]
    fn click_count_repeats_the_button_and_not_the_modifiers() {
        let mut tap = ClickBlock {
            target: "Fixed".into(),
            x: 10,
            y: 20,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 3,
            use_client_coordinates: false,
            ctrl: true,
            alt: false,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx), ["클릭 · (10,20)"]);
        assert_eq!(script.sleeps, 0);
        assert_eq!(ctx.clicks.len(), 3);
        assert!(ctx.clicks.iter().all(|click| click.count == 1
            && click.x == 10
            && click.y == 20
            && click.kind == ClickKind::Click));
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x11,
                    down: true
                },
                KeyEdge {
                    virtual_key: 0x11,
                    down: false
                },
            ]
        );

        tap.action = "Down".into();
        tap.count = 4;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.clicks.len(), 1);
        assert_eq!(ctx.clicks[0].action, "Down");
        assert!(ctx.pipbong_ctrl);

        tap.button = "WheelUp".into();
        tap.action = "Up".into();
        tap.count = 2;
        tap.ctrl = false;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.clicks.len(), 2);
        assert!(ctx.clicks.iter().all(|click| click.button == "WheelUp"));
        assert!(ctx.key_edges.is_empty());
    }

    #[test]
    fn screen_clicks_place_the_cursor_once_and_send_button_flags() {
        let mut tap = ClickBlock {
            target: "Fixed".into(),
            x: 10,
            y: 20,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 2,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(script.sleeps, 0);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert_eq!(ctx.input_pauses, vec![16, 12, 8, 12]);
        assert_eq!(
            ctx.mouse_inputs,
            vec![
                MouseInput {
                    flags: MOUSE_LEFT_DOWN,
                    data: 0,
                    batch: 1
                },
                MouseInput {
                    flags: MOUSE_LEFT_UP,
                    data: 0,
                    batch: 2
                },
                MouseInput {
                    flags: MOUSE_LEFT_DOWN,
                    data: 0,
                    batch: 3
                },
                MouseInput {
                    flags: MOUSE_LEFT_UP,
                    data: 0,
                    batch: 4
                },
            ]
        );

        tap.target = "CurrentPosition".into();
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.cursor_points.is_empty());
        assert_eq!(ctx.input_pauses, vec![1]);
        assert_eq!(ctx.mouse_inputs[0].batch, ctx.mouse_inputs[1].batch);
        assert_ne!(ctx.mouse_inputs[1].batch, ctx.mouse_inputs[2].batch);
        assert_eq!(ctx.mouse_inputs[0].flags, MOUSE_LEFT_DOWN);
        assert_eq!(ctx.mouse_inputs[1].flags, MOUSE_LEFT_UP);

        tap.target = "Fixed".into();
        tap.action = "Up".into();
        tap.count = 3;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.cursor_points.is_empty());
        assert!(ctx.input_pauses.is_empty());
        assert_eq!(ctx.mouse_inputs.len(), 1);
        assert_eq!(ctx.mouse_inputs[0].flags, MOUSE_LEFT_UP);

        tap.button = "Back".into();
        tap.action = "Tap".into();
        tap.count = 1;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert_eq!(ctx.input_pauses, vec![16, 12]);
        assert_eq!(ctx.mouse_inputs[0].flags, MOUSE_X_DOWN);
        assert_eq!(ctx.mouse_inputs[0].data, XBUTTON1);
        assert_eq!(ctx.mouse_inputs[1].flags, MOUSE_X_UP);
        assert_ne!(ctx.mouse_inputs[0].batch, ctx.mouse_inputs[1].batch);

        tap.button = "WheelDown".into();
        tap.target = "CurrentPosition".into();
        tap.count = 2;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.cursor_points.is_empty());
        assert_eq!(ctx.input_pauses, vec![10]);
        assert_eq!(ctx.mouse_inputs.len(), 2);
        assert!(ctx
            .mouse_inputs
            .iter()
            .all(|input| input.flags == MOUSE_WHEEL && input.data == -WHEEL_DELTA));

        tap.button = "WheelUp".into();
        tap.target = "Fixed".into();
        tap.action = "Up".into();
        tap.count = 1;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert_eq!(ctx.input_pauses, vec![16]);
        assert_eq!(ctx.mouse_inputs[0].data, WHEEL_DELTA);

        tap.button = "Left".into();
        tap.action = "MoveOnly".into();
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert!(ctx.mouse_inputs.is_empty());
        assert!(ctx.input_pauses.is_empty());

        tap.target = "CurrentPosition".into();
        let workflow = Workflow {
            blocks: vec![Block::Click(tap)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert!(ctx.mouse_inputs.is_empty());
        assert!(ctx.input_pauses.is_empty());

        let hold = ClickBlock {
            target: "Fixed".into(),
            x: 3,
            y: 4,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Down".into(),
            count: 2,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(hold)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        ctx.release_tracked_input();
        assert_eq!(ctx.cursor_points, vec![(3, 4)]);
        assert_eq!(ctx.input_pauses, vec![16]);
        assert_eq!(ctx.mouse_inputs.last().unwrap().flags, MOUSE_LEFT_UP);
        assert_eq!(ctx.mouse_inputs.last().unwrap().data, 0);
    }

    #[test]
    fn current_position_standard_tap_posts_into_the_target() {
        let mut tap = ClickBlock {
            target: "CurrentPosition".into(),
            x: 10,
            y: 20,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 2,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: true,
        };
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 42;
        ctx.window_metrics = Some(crate::context::WindowMetrics {
            frame: crate::context::TargetFrame {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            client_width: 100,
            client_height: 80,
            client_origin: Some((0, 0)),
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        });
        let mut script = Script {
            held_keys: HashSet::from([0x02]),
            cursor_client: VecDeque::from([Some((-5, 90)), Some((4, 6))]),
            ..Script::default()
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(script.sleeps, 0);
        assert!(ctx.mouse_inputs.is_empty());
        assert!(ctx.cursor_points.is_empty());
        assert!(ctx.synthetic_buttons.is_empty());
        assert_eq!(ctx.input_pauses, vec![1]);
        assert_eq!(ctx.key_edges.len(), 2);
        assert_eq!(ctx.key_edges[0].virtual_key, 0x10);
        assert!(ctx.key_edges[0].down);
        assert!(!ctx.key_edges[1].down);
        let position = (79_u32 << 16) | 0;
        let down_keys = MK_SHIFT | MK_LBUTTON | MK_RBUTTON;
        assert_eq!(
            ctx.client_buttons,
            vec![
                ClientButton {
                    hwnd: 42,
                    message: WM_LBUTTONDOWN,
                    keys: down_keys,
                    position,
                },
                ClientButton {
                    hwnd: 42,
                    message: WM_LBUTTONUP,
                    keys: down_keys & !MK_LBUTTON,
                    position,
                },
                ClientButton {
                    hwnd: 42,
                    message: WM_LBUTTONDOWN,
                    keys: down_keys,
                    position: (6_u32 << 16) | 4,
                },
                ClientButton {
                    hwnd: 42,
                    message: WM_LBUTTONUP,
                    keys: down_keys & !MK_LBUTTON,
                    position: (6_u32 << 16) | 4,
                },
            ]
        );

        tap.shift = false;
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 42;
        let mut script = Script {
            cursor_client: VecDeque::from([Some((3, 4)), None]),
            ..Script::default()
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(ctx.input_pauses, vec![1]);
        assert_eq!(ctx.client_buttons.len(), 2);
        assert!(ctx.mouse_inputs.is_empty());
        assert_eq!(ctx.client_buttons[0].position, (4_u32 << 16) | 3);

        tap.shift = true;
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 42;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.client_buttons.is_empty());
        assert!(ctx.input_pauses.is_empty());
        assert_eq!(ctx.key_edges.len(), 2);

        tap.shift = false;
        tap.count = 1;
        tap.button = "WheelDown".into();
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 42;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.client_buttons.is_empty());
        assert_eq!(ctx.mouse_inputs.len(), 1);
        assert_eq!(ctx.mouse_inputs[0].flags, MOUSE_WHEEL);

        tap.button = "Left".into();
        tap.action = "Down".into();
        tap.count = 1;
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 42;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap.clone())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.client_buttons.is_empty());
        assert_eq!(ctx.mouse_inputs.len(), 1);
        assert_eq!(ctx.mouse_inputs[0].flags, MOUSE_LEFT_DOWN);

        tap.action = "Tap".into();
        tap.ctrl = true;
        let mut ctx = RunContext::default();
        let workflow = Workflow {
            blocks: vec![Block::Click(tap)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.client_buttons.is_empty());
        assert!(ctx.input_pauses.is_empty());
        assert_eq!(ctx.mouse_inputs[0].batch, ctx.mouse_inputs[1].batch);
        assert!(ctx.key_edges.iter().any(|edge| edge.virtual_key == 0x11));
    }

    #[test]
    fn a_closed_target_window_is_not_a_client_click() {
        let fixed = ClickBlock {
            target: "Fixed".into(),
            x: 4,
            y: 5,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 2,
            use_client_coordinates: true,
            ctrl: false,
            alt: false,
            shift: true,
        };
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 9;
        let workflow = Workflow {
            blocks: vec![Block::Click(fixed)],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            closed_windows: HashSet::from([9]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (4,5)")
        );
        assert!(ctx.clicks.is_empty());
        assert!(ctx.mouse_inputs.is_empty());
        assert!(ctx.client_buttons.is_empty());
        assert!(ctx.mouse_moves.is_empty());
        assert!(ctx.key_edges.is_empty());
        assert!(ctx.input_pauses.is_empty());

        let mut ctx = RunContext::default();
        ctx.target_hwnd = 9;
        let move_only = ClickBlock {
            target: "Fixed".into(),
            x: 4,
            y: 5,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "MoveOnly".into(),
            count: 1,
            use_client_coordinates: true,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(move_only)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("커서만 이동 · (4,5)")
        );
        assert!(ctx.mouse_moves.is_empty());
        assert!(ctx.clicks.is_empty());

        let tap = ClickBlock {
            target: "CurrentPosition".into(),
            x: 0,
            y: 0,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 1,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 9;
        let workflow = Workflow {
            blocks: vec![Block::Click(tap)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert!(ctx.client_buttons.is_empty());
        assert!(ctx.input_pauses.is_empty());
        assert_eq!(ctx.mouse_inputs.len(), 2);
        assert_eq!(ctx.mouse_inputs[0].batch, ctx.mouse_inputs[1].batch);

        let mut ctx = RunContext::default();
        ctx.target_hwnd = 9;
        ctx.has_last_match = true;
        ctx.last_match = (5, 6);
        let workflow = Workflow {
            blocks: vec![click_last_match(true, 1, 2)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (6, 8));
        assert_eq!(ctx.clicks[0].kind, ClickKind::Click);
    }

    #[test]
    fn an_open_window_drops_a_client_click_when_conversion_fails() {
        let fixed = ClickBlock {
            target: "Fixed".into(),
            x: 4,
            y: 5,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 2,
            use_client_coordinates: true,
            ctrl: false,
            alt: false,
            shift: true,
        };
        let mut ctx = RunContext::default();
        ctx.target_hwnd = 11;
        let workflow = Workflow {
            blocks: vec![Block::Click(fixed)],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            failed_client_to_screen: HashSet::from([11]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (4,5)")
        );
        assert!(ctx.clicks.is_empty());
        assert!(ctx.mouse_inputs.is_empty());
        assert!(ctx.key_edges.is_empty());
        assert!(ctx.input_pauses.is_empty());

        let mut ctx = RunContext::default();
        ctx.target_hwnd = 11;
        ctx.has_last_match = true;
        ctx.has_screen_point = true;
        ctx.screen_point = (500, 400);
        ctx.window_metrics = Some(client_metrics());
        let mut block = match click_last_match(true, 1, 2) {
            Block::Click(block) => block,
            _ => unreachable!(),
        };
        block.shift = true;
        ctx.last_match = (5, 6);
        let workflow = Workflow {
            blocks: vec![Block::Click(block)],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            failed_screen_to_client: HashSet::from([11]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(ctx.clicks[0].kind, ClickKind::CursorClick);
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (500, 400));
        assert!(ctx
            .key_edges
            .iter()
            .any(|edge| edge.virtual_key == 0x10 && edge.down));
        assert!(ctx.input_pauses.is_empty());
        assert_eq!(ctx.mouse_inputs.len(), 2);
        assert_eq!(ctx.mouse_inputs[0].batch, ctx.mouse_inputs[1].batch);
        assert_eq!(ctx.cursor_points, vec![(500, 400)]);

        let mut ctx = RunContext::default();
        ctx.target_hwnd = 11;
        ctx.has_last_match = true;
        ctx.has_screen_point = true;
        ctx.screen_point = (500, 400);
        ctx.window_metrics = Some(client_metrics());
        ctx.last_match = (5, 6);
        let workflow = Workflow {
            blocks: vec![click_last_match(true, 1, 2)],
            loop_regions: Vec::new(),
        };
        let mut script = Script {
            failed_client_to_screen: HashSet::from([11]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (6,8)")
        );
        assert!(ctx.clicks.is_empty());
        assert!(ctx.key_edges.is_empty());
        assert!(ctx.input_pauses.is_empty());

        let mut ctx = RunContext::default();
        ctx.target_hwnd = 11;
        ctx.has_last_match = true;
        ctx.has_screen_point = true;
        ctx.screen_point = (500, 400);
        ctx.window_metrics = Some(client_metrics());
        ctx.last_match = (5, 6);
        let workflow = Workflow {
            blocks: vec![click_last_match(true, 1, 2)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.clicks[0].kind, ClickKind::Click);
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (179, 109));
        assert_eq!(ctx.input_pauses.first().copied(), Some(16));
    }

    #[test]
    fn a_cursor_already_near_the_point_skips_the_settle_wait() {
        let first = ClickBlock {
            target: "Fixed".into(),
            x: 10,
            y: 20,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 1,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let mut second = first.clone();
        second.x = 12;
        second.y = 22;
        let workflow = Workflow {
            blocks: vec![Block::Click(first), Block::Click(second)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script::default();
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(script.sleeps, 0);
        assert_eq!(ctx.cursor_points, vec![(10, 20)]);
        assert_eq!(ctx.input_pauses, vec![16, 12, 12]);

        let mut moved = ClickBlock {
            target: "Fixed".into(),
            x: 40,
            y: 50,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "MoveOnly".into(),
            count: 1,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let mut click = moved.clone();
        click.action = "Tap".into();
        let workflow = Workflow {
            blocks: vec![Block::Click(moved.clone()), Block::Click(click)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(40, 50)]);
        assert_eq!(ctx.input_pauses, vec![12]);

        moved.x = 80;
        let workflow = Workflow {
            blocks: vec![Block::Click(moved)],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(ctx.cursor_points, vec![(40, 50), (80, 50)]);
        assert_eq!(ctx.input_pauses, vec![12]);
    }

    #[test]
    fn held_mouse_buttons_are_released_without_tracking_the_up() {
        let hold = ClickBlock {
            target: "Fixed".into(),
            x: 4,
            y: 5,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Down".into(),
            count: 4,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(hold)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.synthetic_buttons.contains("Left"));
        assert!(ctx.injected_buttons.contains("Left"));
        ctx.release_tracked_input();
        assert!(ctx.synthetic_buttons.is_empty());
        assert!(ctx.injected_buttons.contains("Left"));
        assert_eq!(ctx.clicks.len(), 2);
        assert_eq!(ctx.clicks[1].kind, ClickKind::CursorClick);
        assert_eq!(ctx.clicks[1].action, "Up");
        assert_eq!(ctx.clicks[1].button, "Left");

        let tap = ClickBlock {
            button: "Right".into(),
            action: "Tap".into(),
            count: 3,
            ..hold_cleared()
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(tap)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.synthetic_buttons.is_empty());
        assert!(ctx.injected_buttons.contains("Right"));
        assert_eq!(ctx.clicks.len(), 3);

        let wheel = ClickBlock {
            button: "WheelDown".into(),
            action: "Down".into(),
            count: 2,
            ..hold_cleared()
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(wheel)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert!(ctx.synthetic_buttons.is_empty());
        assert!(ctx.injected_buttons.is_empty());
        assert_eq!(ctx.clicks.len(), 2);

        let side = ClickBlock {
            button: "Back".into(),
            action: "Down".into(),
            count: 1,
            ..hold_cleared()
        };
        let workflow = Workflow {
            blocks: vec![Block::Click(side)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        ctx.end_input_session();
        assert!(ctx.synthetic_buttons.is_empty());
        assert!(ctx.injected_buttons.is_empty());
        assert_eq!(ctx.clicks.len(), 1);
        assert_eq!(ctx.clicks[0].action, "Down");
    }

    #[test]
    fn session_release_skips_modifiers_the_user_already_held() {
        let ctrl_down = KeyPressBlock {
            virtual_key: 0x11,
            action: "Down".into(),
            use_main_key: true,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        };
        let q_down = KeyPressBlock {
            virtual_key: 81,
            action: "Down".into(),
            use_main_key: true,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        };
        let workflow = Workflow {
            blocks: vec![Block::KeyPress(ctrl_down), Block::KeyPress(q_down)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown {
            ctrl: true,
            ..ModifierDown::default()
        });
        ctx.begin_input_session(ModifierDown {
            shift: true,
            ..ModifierDown::default()
        });
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        ctx.release_tracked_input();
        assert!(ctx.synthetic_keys.is_empty());
        assert!(!ctx.pipbong_ctrl);
        assert_eq!(
            ctx.key_edges,
            vec![
                KeyEdge {
                    virtual_key: 0x11,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: true
                },
                KeyEdge {
                    virtual_key: 81,
                    down: false
                },
            ]
        );
    }

    #[test]
    fn side_modifiers_the_user_holds_are_not_tapped_or_released() {
        fn snapshot(side: i64) -> ModifierDown {
            ModifierDown {
                shift: matches!(side, 0x10 | 0xA0 | 0xA1),
                ctrl: matches!(side, 0x11 | 0xA2 | 0xA3),
                alt: matches!(side, 0x12 | 0xA4 | 0xA5),
            }
        }
        fn generic(side: i64) -> i64 {
            if matches!(side, 0xA0 | 0xA1) {
                0x10
            } else if matches!(side, 0xA2 | 0xA3) {
                0x11
            } else {
                0x12
            }
        }
        for side in [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5] {
            let mut script = Script {
                held_keys: HashSet::from([side]),
                ..Script::default()
            };
            let mut ctx = RunContext::default();
            ctx.begin_input_session(snapshot(side));
            let result = run(
                &Workflow {
                    blocks: vec![Block::KeyPress(key_press(generic(side)))],
                    loop_regions: Vec::new(),
                },
                &mut ctx,
                &mut script,
            );
            assert!(result.success);
            assert!(
                ctx.keyboard_inputs.is_empty(),
                "tap does not disturb a held side modifier {side}"
            );
            let mut down = key_press(i64::from(b'A'));
            down.action = "Down".into();
            let result = run(
                &Workflow {
                    blocks: vec![Block::KeyPress(down)],
                    loop_regions: Vec::new(),
                },
                &mut ctx,
                &mut script,
            );
            assert!(result.success);
            ctx.synthetic_keys.insert(side);
            ctx.note_tracked_key(side, true);
            ctx.end_input_session();
            assert_eq!(ctx.keyboard_inputs.len(), 2, "side {side}");
            assert!(ctx.keyboard_inputs.last().unwrap().key_up);
            assert!(!ctx.synthetic_keys.contains(&i64::from(b'A')));
            assert!(!ctx.synthetic_keys.contains(&side));
        }

        let mut script = Script::default();
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        let mut down = key_press(0xA0);
        down.action = "Down".into();
        let result = run(
            &Workflow {
                blocks: vec![Block::KeyPress(down)],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut script,
        );
        assert!(result.success);
        ctx.release_tracked_input();
        assert_eq!(ctx.keyboard_inputs.len(), 2);
        assert!(!ctx.keyboard_inputs[0].key_up);
        assert!(ctx.keyboard_inputs[1].key_up);
        ctx.release_tracked_input();
        ctx.end_input_session();
        assert_eq!(
            ctx.keyboard_inputs.len(),
            2,
            "a second release adds nothing"
        );

        let mut script = Script {
            held_keys: HashSet::from([0xA0]),
            ..Script::default()
        };
        let mut ctx = RunContext::default();
        let mut tap = key_press(i64::from(b'A'));
        tap.shift_action = "Tap".into();
        let result = run(
            &Workflow {
                blocks: vec![Block::KeyPress(tap)],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut script,
        );
        assert!(result.success);
        assert_eq!(ctx.keyboard_inputs.len(), 2);
        assert!(!ctx.keyboard_inputs[0].key_up);
        assert!(ctx.keyboard_inputs[1].key_up);
    }

    #[test]
    fn tracked_input_suppresses_user_interrupt_for_300ms() {
        let mut ctx = RunContext::default();
        ctx.now_ms = 1_000;
        let result = run(
            &Workflow {
                blocks: vec![key_q()],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut Script::default(),
        );
        assert!(result.success);
        assert!(ctx.synthetic_keys.is_empty());
        assert!(ctx.ever_injected_key(81));
        assert_eq!(
            ctx.synthetic_suppress_until(81),
            Some(1_000 + SYNTHETIC_SUPPRESS_MS)
        );
        assert!(ctx.should_suppress_interrupt(81));
        ctx.now_ms = 1_299;
        assert!(ctx.should_suppress_interrupt(81));
        ctx.now_ms = 1_300;
        assert!(!ctx.should_suppress_interrupt(81));
        assert!(ctx.ever_injected_key(81));

        let mut ctx = RunContext::default();
        let down = KeyPressBlock {
            action: "Down".into(),
            ..key_press(81)
        };
        let result = run(
            &Workflow {
                blocks: vec![Block::KeyPress(down), key_q()],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut Script::default(),
        );
        assert!(result.success);
        assert!(ctx.synthetic_keys.contains(&81));
        assert_eq!(
            ctx.synthetic_suppress_until(81),
            Some(SYNTHETIC_SUPPRESS_MS)
        );

        let mut ctx = RunContext::default();
        let result = run(
            &Workflow {
                blocks: vec![Block::Click(hold_cleared())],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut Script::default(),
        );
        assert!(result.success);
        assert!(ctx.synthetic_buttons.is_empty());
        assert!(ctx.injected_buttons.contains("Left"));
        assert!(ctx.should_suppress_interrupt(0x01));
        ctx.now_ms = SYNTHETIC_SUPPRESS_MS;
        assert!(!ctx.should_suppress_interrupt(0x01));

        let mut ctx = RunContext::default();
        let mut wheel = hold_cleared();
        wheel.button = "WheelDown".into();
        wheel.action = "Down".into();
        let result = run(
            &Workflow {
                blocks: vec![Block::Click(wheel)],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut Script::default(),
        );
        assert!(result.success);
        assert!(!ctx.should_suppress_interrupt(0));
        assert!(ctx.synthetic_suppress_until(0).is_none());

        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        let result = run(
            &Workflow {
                blocks: vec![Block::KeyPress(KeyPressBlock {
                    action: "Down".into(),
                    ..key_press(81)
                })],
                loop_regions: Vec::new(),
            },
            &mut ctx,
            &mut Script::default(),
        );
        assert!(result.success);
        ctx.end_input_session();
        assert!(!ctx.ever_injected_key(81));
        assert!(!ctx.should_suppress_interrupt(81));
        assert!(ctx.injected_buttons.is_empty());
    }

    fn key_press(virtual_key: i64) -> KeyPressBlock {
        KeyPressBlock {
            virtual_key,
            action: "Tap".into(),
            use_main_key: true,
            ctrl_action: "None".into(),
            alt_action: "None".into(),
            shift_action: "None".into(),
        }
    }

    fn hold_cleared() -> ClickBlock {
        ClickBlock {
            target: "Fixed".into(),
            x: 0,
            y: 0,
            last_match_relative_offset: false,
            button: "Left".into(),
            action: "Tap".into(),
            count: 1,
            use_client_coordinates: false,
            ctrl: false,
            alt: false,
            shift: false,
        }
    }

    #[test]
    fn last_match_click_needs_a_match_and_keeps_an_older_match() {
        let workflow = Workflow {
            blocks: vec![click_last_match(true, 1, 2)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert_eq!(result.message, "먼저 화면 찾기 단계가 성공해야 합니다");
        assert!(ctx.clicks.is_empty());

        ctx.has_last_match = true;
        ctx.last_match = (5, 6);
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(result.message, "정상 완료");
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (6,8)")
        );
        assert_eq!(ctx.clicks[0].kind, ClickKind::Click);
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (6, 8));

        ctx.clicks.clear();
        ctx.events.clear();
        ctx.has_screen_point = true;
        ctx.screen_point = (500, 400);
        ctx.window_metrics = Some(crate::context::WindowMetrics {
            frame: crate::context::TargetFrame {
                x: 100,
                y: 50,
                width: 80,
                height: 60,
            },
            client_width: 80,
            client_height: 60,
            client_origin: Some((100, 50)),
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        });
        ctx.last_match = (10, 20);
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (11,22)")
        );
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (179, 109));

        ctx.last_match = (5, 6);
        let workflow = Workflow {
            blocks: vec![image(false, false)],
            loop_regions: Vec::new(),
        };
        ctx.clicks.clear();
        let mut script = Script {
            finds: VecDeque::from([FindResult::miss()]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(ctx.has_last_match);
        assert_eq!(ctx.last_match, (5, 6));
    }

    #[test]
    fn detection_failure_exits_a_region_and_a_click_does_not() {
        let workflow = Workflow {
            blocks: vec![image(false, false)],
            loop_regions: vec![region(0, 0, "DetectionFailed", 3)],
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            finds: VecDeque::from([FindResult::miss()]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(result.message, "정상 완료");
        assert_eq!(script.miss_limits, vec![3]);
        assert_eq!(
            logs(&ctx),
            ["반복 구간 종료 · 단계 #1~#1 · DetectionFailed · 1회"]
        );

        let workflow = Workflow {
            blocks: vec![click_last_match(false, 0, 0)],
            loop_regions: vec![region(0, 0, "DetectionFailed", 1)],
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(!result.success);
        assert_eq!(result.message, "먼저 화면 찾기 단계가 성공해야 합니다");
    }

    #[test]
    fn retry_runs_the_next_block_then_retries_unless_that_block_fails() {
        let workflow = Workflow {
            blocks: vec![image(true, false), wait(0)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            finds: VecDeque::from([FindResult::miss(), FindResult::hit(3, 4)]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success);
        assert_eq!(messages(&ctx)[0], "화면에서 찾지 못함");
        assert_eq!(messages(&ctx)[1], "0ms 대기");
        assert!(messages(&ctx)[2].starts_with("화면에서 찾음"));
        assert_eq!(
            logs(&ctx),
            ["화면에서 찾지 못함 → 다음 동작 후 재시도 (단계 #1)"]
        );

        let workflow = Workflow {
            blocks: vec![image(true, false), click_last_match(false, 0, 0)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            finds: VecDeque::from([FindResult::miss()]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(ctx.clicks.is_empty());
    }

    #[test]
    fn second_failure_returns_to_the_previous_image_find() {
        let workflow = Workflow {
            blocks: vec![image(false, false), image(true, true)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            finds: VecDeque::from([
                FindResult::hit(1, 1),
                FindResult::miss(),
                FindResult::miss(),
                FindResult::hit(2, 2),
                FindResult::hit(3, 3),
            ]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success, "{}", result.message);
        assert!(logs(&ctx).contains(&"화면에서 찾지 못함 → 다음 동작 후 재시도 (단계 #2)".into()));
        assert!(logs(&ctx).contains(&"화면에서 찾지 못함 → 이전 검색 단계 #1으로 이동".into()));
        assert!(ctx.events.iter().any(|event| matches!(
            event,
            RunEvent::ReturnToPrevious {
                source: 1,
                target: 0
            }
        )));
    }

    #[test]
    fn jump_outside_a_region_then_a_later_match_exits() {
        let workflow = Workflow {
            blocks: vec![image(false, false), image(false, true)],
            loop_regions: vec![region(1, 1, "LastMatchSuccess", 1)],
        };
        let mut ctx = RunContext::default();
        let mut script = Script {
            finds: VecDeque::from([
                FindResult::hit(1, 1),
                FindResult::miss(),
                FindResult::hit(2, 2),
                FindResult::hit(3, 3),
            ]),
            ..Script::default()
        };
        let result = run(&workflow, &mut ctx, &mut script);
        assert!(result.success, "{}", result.message);
        assert_eq!(result.message, "정상 완료");
        assert!(logs(&ctx)
            .iter()
            .any(|line| line.contains("LastMatchSuccess")));
    }

    #[test]
    fn trigger_monitor_empty_workflow_and_nesting_guard() {
        let workflow = Workflow {
            blocks: vec![wait(0), text("만")],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.trigger_monitor_block = 1;
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert!(result.success);
        assert_eq!(messages(&ctx), ["텍스트 입력 · 만"]);

        let workflow = Workflow {
            blocks: vec![wait(0)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.trigger_monitor_block = 4;
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert_eq!(result.message, "잘못된 단계 번호");

        let workflow = Workflow::default();
        let result = run(
            &workflow,
            &mut RunContext::default(),
            &mut Script::default(),
        );
        assert_eq!(result.message, "정상 완료");

        let workflow = Workflow {
            blocks: vec![wait(0)],
            loop_regions: vec![region(0, 0, "LastMatchFailed", 1)],
        };
        let mut ctx = RunContext::default();
        ctx.nesting_depth = 8;
        let result = run(&workflow, &mut ctx, &mut Script::default());
        assert_eq!(result.message, "반복 구간이 너무 깊게 중첩됨");
        assert_eq!(ctx.nesting_depth, 8);
        assert!(messages(&ctx).is_empty());
    }

    struct Pixels {
        templates: Vec<GrayImage>,
        frames: VecDeque<GrayImage>,
        missing: Option<String>,
        stop_on_capture: Option<i32>,
        captures: i32,
        sleeps: i32,
        stop_after_sleeps: Option<i32>,
        deny_scoped_polls: i32,
        deny_monitor_polls: i32,
        capture_frame: Option<(i32, i32)>,
        capture_set: Option<crate::capture::ImageFindCaptureSet<GrayImage>>,
        capture_ready: bool,
    }

    impl Platform for Pixels {
        fn sleep_ms(&mut self, _ms: i64, ctx: &mut RunContext) {
            self.sleeps += 1;
            if self.stop_after_sleeps == Some(self.sleeps) {
                ctx.stop = true;
            }
        }

        fn scoped_target_poll_allowed(&mut self, _ctx: &mut RunContext) -> bool {
            if self.deny_scoped_polls > 0 {
                self.deny_scoped_polls -= 1;
                return false;
            }
            true
        }

        fn trigger_monitor_capture_allowed(&mut self, _ctx: &mut RunContext) -> bool {
            if self.deny_monitor_polls > 0 {
                self.deny_monitor_polls -= 1;
                return false;
            }
            true
        }

        fn template_capture_frame(&mut self, _path: &str) -> Option<(i32, i32)> {
            self.capture_frame
        }

        fn image_find_capture_ready(&mut self, _ctx: &mut RunContext) -> bool {
            self.capture_ready
        }

        fn image_find_sources(&mut self, block: &ImageFindBlock) -> Option<ImageFindSources> {
            if let Some(message) = &self.missing {
                return Some(ImageFindSources::MissingFile(message.clone()));
            }
            if block.templates.iter().all(|path| path.is_empty()) {
                return Some(ImageFindSources::NoTemplates);
            }
            Some(ImageFindSources::Ready(self.templates.clone()))
        }

        fn capture_image_find(
            &mut self,
            _block: &ImageFindBlock,
            ctx: &mut RunContext,
        ) -> Option<GrayImage> {
            self.note_capture(ctx);
            self.frames.pop_front()
        }

        fn capture_image_find_set(
            &mut self,
            _block: &ImageFindBlock,
            ctx: &mut RunContext,
        ) -> Option<crate::capture::ImageFindCaptureSet<GrayImage>> {
            let set = self.capture_set.clone()?;
            self.note_capture(ctx);
            Some(set)
        }
    }

    fn pattern() -> (GrayImage, GrayImage) {
        let mut needle = vec![30u8; 8 * 6];
        needle[1] = 250;
        needle[8 * 4 + 6] = 5;
        let needle = GrayImage::new(8, 6, needle).expect("needle");
        let mut hay = GrayImage::filled(40, 30, 20).expect("hay");
        hay.paste(&needle, 10, 4);
        (needle, hay)
    }

    fn finder(templates: Vec<GrayImage>, frames: Vec<GrayImage>) -> Pixels {
        Pixels {
            templates,
            frames: frames.into(),
            missing: None,
            stop_on_capture: None,
            captures: 0,
            sleeps: 0,
            stop_after_sleeps: None,
            deny_scoped_polls: 0,
            deny_monitor_polls: 0,
            capture_frame: None,
            capture_set: None,
            capture_ready: true,
        }
    }

    impl Pixels {
        fn note_capture(&mut self, ctx: &mut RunContext) {
            self.captures += 1;
            if self.stop_on_capture == Some(self.captures) {
                ctx.stop = true;
            }
        }
    }

    fn image_block() -> ImageFindBlock {
        let mut block = ImageFindBlock::default();
        block.templates.push("shots/mark.png".into());
        block.poll_interval_ms = 0;
        block
    }

    #[test]
    fn pixel_search_follows_the_poll_loop() {
        let (needle, hay) = pattern();
        let mut block = image_block();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone()], vec![hay]),
        );
        assert!(result.success);
        assert_eq!(result.message, "정상 완료");
        assert_eq!(
            finished_message(&ctx),
            "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]"
        );
        assert!(ctx.has_last_match);
        assert_eq!(ctx.last_match, (14, 7));

        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 2;
        let blank = GrayImage::filled(40, 30, 20).expect("blank");
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone()], vec![blank.clone(), blank.clone()]),
        );
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(ctx.detection_failed);
        assert_eq!(finished_attempts(&ctx), 2);

        let black = GrayImage::filled(40, 30, 0).expect("black");
        let (_, hay) = pattern();
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone()], vec![black, hay]),
        );
        assert!(result.success);
        assert_eq!(finished_attempts(&ctx), 2);

        block.return_to_previous = true;
        block.return_to_previous_miss_limit = 3;
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone()], vec![blank.clone(); 3]),
        );
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert_eq!(finished_attempts(&ctx), 3);

        let mut pixels = finder(vec![needle.clone()], vec![blank.clone()]);
        pixels.stop_after_sleeps = Some(1);
        block.poll_interval_ms = 30;
        block.return_to_previous = false;
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert_eq!(result.message, "사용자가 중지함");
        assert!(!ctx.detection_failed);
        assert_eq!(finished_attempts(&ctx), 1);
        assert_eq!(pixels.sleeps, 1);

        let workflow = Workflow {
            blocks: vec![Block::ImageFind(ImageFindBlock::default())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut finder(Vec::new(), Vec::new()));
        assert_eq!(result.message, "템플릿이 없습니다");
        assert!(!ctx.detection_failed);

        block.poll_interval_ms = 0;
        block.template_match_mode = "All".into();
        block.templates.push("shots/other.png".into());
        let (_, hay) = pattern();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone(), needle.clone()], vec![hay]),
        );
        assert!(result.success);
        assert!(finished_message(&ctx).contains("(모두 2개, 1, 1)"));

        let watched = image_block();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(watched)],
            loop_regions: Vec::new(),
        };
        let mut pixels = finder(vec![needle], vec![blank.clone(), blank.clone(), blank]);
        pixels.stop_on_capture = Some(3);
        let mut ctx = RunContext::default();
        ctx.trigger_monitor_block = 0;
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert_eq!(result.message, "사용자가 중지함");
        assert_eq!(finished_attempts(&ctx), 3);
        assert_eq!(pixels.captures, 3);
        assert!(!ctx.detection_failed);
    }

    #[test]
    fn consumed_regions_skip_only_a_second_distinct_copy() {
        let (needle, hay) = two_copies();
        let block = image_block();
        let workflow = Workflow {
            blocks: vec![
                Block::ImageFind(block.clone()),
                Block::ImageFind(block.clone()),
                Block::ImageFind(block),
            ],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle], vec![hay.clone(), hay.clone(), hay]),
        );
        assert!(!result.success, "{}", result.message);
        assert_eq!(result.message, "화면에서 찾지 못함");
        let finished = finished_messages(&ctx);
        assert_eq!(
            finished,
            vec![
                "화면에서 찾음 · 일치도 1.00 · (26,6) [mark.png]".to_string(),
                "화면에서 찾음 · 일치도 1.00 · (14,15) [mark.png] [2/2]".to_string(),
                "화면에서 찾지 못함".to_string(),
            ]
        );
        assert!(ctx.events.iter().any(|event| matches!(
            event,
            RunEvent::Log(line) if line == "같은 위치는 이미 사용함 — 다른 곳을 찾는 중"
        )));

        ctx.stop = false;
        ctx.detection_failed = false;
        ctx.events.clear();
        let (needle, hay) = two_copies();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let result = run(&workflow, &mut ctx, &mut finder(vec![needle], vec![hay]));
        assert!(result.success, "{}", result.message);
        assert_eq!(
            finished_message(&ctx),
            "화면에서 찾음 · 일치도 1.00 · (26,6) [mark.png]"
        );
    }

    #[test]
    fn one_copy_stays_usable_when_it_is_the_only_instance() {
        let (needle, hay) = pattern();
        let block = image_block();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block.clone()), Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle], vec![hay.clone(), hay]),
        );
        assert!(result.success, "{}", result.message);
        let finished = finished_messages(&ctx);
        assert_eq!(
            finished,
            vec![
                "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]".to_string(),
                "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]".to_string(),
            ]
        );
        assert!(!ctx
            .events
            .iter()
            .any(|event| matches!(event, RunEvent::Log(_))));
    }

    #[test]
    fn color_templates_reject_a_gray_or_saturated_scene() {
        let (needle, color_hay) = color_scene();
        let mut block = image_block();
        block.template_color_mode = "Auto".into();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block.clone())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        let result = run(
            &workflow,
            &mut ctx,
            &mut ColorFrames {
                templates: vec![needle.clone()],
                frames: VecDeque::from(vec![color_hay.clone()]),
            },
        );
        assert!(result.success, "{}", result.message);
        assert_eq!(
            finished_message(&ctx),
            "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]"
        );

        let mut gray_block = block.clone();
        gray_block.template_color_mode = "Grayscale".into();
        let gray_workflow = Workflow {
            blocks: vec![Block::ImageFind(gray_block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let result = run(
            &gray_workflow,
            &mut ctx,
            &mut ColorFrames {
                templates: vec![needle.clone()],
                frames: VecDeque::from(vec![color_hay.clone()]),
            },
        );
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(ctx.detection_failed);

        let mut washed = BgrImage::filled(color_hay.width, color_hay.height, 0, 0, 0).unwrap();
        let gray = pipbong_vision::to_gray(&color_hay).unwrap();
        for (index, tone) in gray.pixels.iter().enumerate() {
            washed.pixels[index * 3..index * 3 + 3].fill(*tone);
        }
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let result = run(
            &workflow,
            &mut ctx,
            &mut ColorFrames {
                templates: vec![needle],
                frames: VecDeque::from(vec![washed]),
            },
        );
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(ctx.detection_failed);
    }

    struct ColorFrames {
        templates: Vec<BgrImage>,
        frames: VecDeque<BgrImage>,
    }

    impl Platform for ColorFrames {
        fn image_find_sources(&mut self, block: &ImageFindBlock) -> Option<ImageFindSources> {
            if block.templates.iter().all(|path| path.is_empty()) {
                return Some(ImageFindSources::NoTemplates);
            }
            Some(ImageFindSources::Color(self.templates.clone()))
        }

        fn capture_color_image_find(
            &mut self,
            _block: &ImageFindBlock,
            _ctx: &mut RunContext,
        ) -> Option<BgrImage> {
            self.frames.pop_front()
        }
    }

    fn color_scene() -> (BgrImage, BgrImage) {
        let mut pixels = vec![0u8; 8 * 6 * 3];
        for row in 0..6 {
            for col in 0..8 {
                let tone = ((row * 3 + col * 5) % 180) as u8;
                let at = ((row * 8 + col) * 3) as usize;
                pixels[at] = tone;
                pixels[at + 1] = 255 - tone;
                pixels[at + 2] = tone / 2 + 40;
            }
        }
        let needle = BgrImage::new(8, 6, pixels).unwrap();
        let mut hay = BgrImage::filled(40, 30, 30, 30, 30).unwrap();
        hay.paste(&needle, 10, 4);
        (needle, hay)
    }

    fn two_copies() -> (GrayImage, GrayImage) {
        let (needle, _) = pattern();
        let mut hay = GrayImage::filled(40, 30, 40).expect("hay");
        hay.paste(&needle, 10, 12);
        hay.paste(&needle, 22, 3);
        (needle, hay)
    }

    #[test]
    fn remembered_positions_replay_in_loop_order() {
        let (needle, hay) = two_copies();
        let mut block = image_block();
        block.remember_multi_match_positions = true;
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.remember_positions_eligible = true;
        ctx.target_frame = Some(crate::context::TargetFrame {
            x: 100,
            y: 50,
            width: hay.width,
            height: hay.height,
        });
        let mut pixels = finder(vec![needle], vec![hay]);

        let first = run(&workflow, &mut ctx, &mut pixels);
        assert!(first.success, "{}", first.message);
        assert_eq!(first.message, "정상 완료");
        assert_eq!(
            finished_message(&ctx),
            "루프 1 · 기억한 위치 · 일치도 1.00 · (126,56) [mark.png] [1/2]"
        );
        assert_eq!(ctx.last_match, (126, 56));
        assert_eq!(pixels.captures, 1);
        assert_eq!(success_progresses(&ctx), 2);
        assert!(ctx.events.iter().any(|event| matches!(
            event,
            RunEvent::Log(message) if message == "첫 루프 위치 2개 기억"
        )));

        ctx.events.clear();
        ctx.loop_number = 2;
        let second = run(&workflow, &mut ctx, &mut pixels);
        assert!(second.success, "{}", second.message);
        assert_eq!(
            finished_message(&ctx),
            "루프 2 · 기억한 위치 · 일치도 1.00 · (114,65) [mark.png] [2/2]"
        );
        assert_eq!(ctx.last_match, (114, 65));
        assert_eq!(pixels.captures, 1);
        assert_eq!(success_progresses(&ctx), 1);

        ctx.events.clear();
        ctx.loop_number = 3;
        let third = run(&workflow, &mut ctx, &mut pixels);
        assert!(!third.success);
        assert_eq!(third.message, "기억한 위치 부족 (루프 3, 저장 2개)");
        assert!(!ctx.detection_failed);
        assert_eq!(pixels.captures, 1);
        assert_eq!(success_progresses(&ctx), 0);
    }

    fn success_progresses(ctx: &RunContext) -> usize {
        ctx.events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    RunEvent::Progress {
                        kind: crate::context::ProgressKind::ImageFindSuccess,
                        ..
                    }
                )
            })
            .count()
    }

    #[test]
    fn client_and_frame_sizes_choose_different_click_origins() {
        let (needle, client_hay) = pattern();
        let workflow = Workflow {
            blocks: vec![
                Block::ImageFind(image_block()),
                click_last_match(false, 0, 0),
            ],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.window_metrics = Some(crate::context::WindowMetrics {
            frame: crate::context::TargetFrame {
                x: 200,
                y: 100,
                width: 40,
                height: 38,
            },
            client_width: 40,
            client_height: 30,
            client_origin: Some((200, 108)),
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        });
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle.clone()], vec![client_hay]),
        );
        assert!(result.success);
        assert_eq!(
            finished_message(&ctx),
            "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]"
        );
        assert_eq!(ctx.last_match, (14, 7));
        assert_eq!(ctx.screen_point, (214, 115));
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (214, 115));

        let (_, frame_hay) = pattern();
        let mut ctx = RunContext::default();
        ctx.window_metrics = Some(crate::context::WindowMetrics {
            frame: crate::context::TargetFrame {
                x: 200,
                y: 100,
                width: 40,
                height: 30,
            },
            client_width: 36,
            client_height: 22,
            client_origin: Some((200, 108)),
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        });
        let result = run(
            &workflow,
            &mut ctx,
            &mut finder(vec![needle], vec![frame_hay]),
        );
        assert!(result.success);
        assert_eq!(ctx.last_match, (14, -1));
        assert_eq!(ctx.screen_point, (214, 107));
        assert_eq!(
            messages(&ctx).last().map(String::as_str),
            Some("클릭 · (14,-1)")
        );
        assert_eq!((ctx.clicks[0].x, ctx.clicks[0].y), (214, 108));
    }

    #[test]
    fn capture_waits_without_counting_while_the_target_gate_is_closed() {
        let (needle, hay) = pattern();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let mut pixels = finder(vec![needle.clone()], vec![hay.clone()]);
        pixels.deny_scoped_polls = 2;
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success);
        assert_eq!(finished_attempts(&ctx), 1);
        assert_eq!(pixels.captures, 1);
        assert_eq!(pixels.sleeps, 0);

        let mut pixels = finder(vec![needle.clone()], vec![hay.clone()]);
        pixels.deny_monitor_polls = 2;
        let mut ctx = RunContext::default();
        ctx.trigger_monitor_block = 0;
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success);
        assert_eq!(finished_attempts(&ctx), 1);
        assert_eq!(pixels.captures, 1);

        let mut pixels = finder(vec![needle.clone()], vec![hay]);
        pixels.deny_monitor_polls = 5;
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success);
        assert_eq!(pixels.captures, 1);
        assert_eq!(pixels.deny_monitor_polls, 5);

        let mut block = image_block();
        block.poll_interval_ms = 10;
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut pixels = finder(vec![needle], Vec::new());
        pixels.deny_scoped_polls = 8;
        pixels.stop_after_sleeps = Some(1);
        let mut ctx = RunContext::default();
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(!result.success);
        assert_eq!(result.message, "사용자가 중지함");
        assert_eq!(finished_attempts(&ctx), 0);
        assert_eq!(pixels.captures, 0);
    }

    #[test]
    fn custom_regions_try_the_next_area_when_the_first_is_blank() {
        let (needle, _) = pattern();
        let mut hay = GrayImage::filled(40, 30, 20).expect("hay");
        for y in 0..30 {
            for x in 0..16 {
                hay.pixels[(y * 40 + x) as usize] = 0;
            }
        }
        hay.paste(&needle, 24, 4);
        let mut block = image_block();
        block.search_area = "CustomRegion".into();
        block.custom_regions = vec![
            pipbong_model::Region {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 100.0,
            },
            pipbong_model::Region {
                x: 40.0,
                y: 0.0,
                width: 60.0,
                height: 100.0,
            },
        ];
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let frame = crate::context::TargetFrame {
            x: 100,
            y: 50,
            width: 40,
            height: 30,
        };
        let mut ctx = RunContext::default();
        ctx.target_frame = Some(frame);
        ctx.window_metrics = Some(crate::context::WindowMetrics {
            frame,
            client_width: 40,
            client_height: 30,
            client_origin: None,
            virtual_origin: (0, 0),
            custom_origin: (0, 0),
        });
        let mut pixels = finder(vec![needle], vec![hay]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success, "{}", result.message);
        assert!(
            finished_message(&ctx).contains("(12,7)"),
            "{}",
            finished_message(&ctx)
        );
        assert!(!finished_message(&ctx).contains("(28,7)"));
        assert_eq!(finished_attempts(&ctx), 1);
        assert_eq!(pixels.captures, 1);
        assert_eq!(ctx.last_match, (128, 57));
        assert_eq!(ctx.screen_point, (128, 57));
    }

    #[test]
    fn a_search_area_under_two_pixels_does_not_scan_the_whole_image() {
        let (needle, hay) = pattern();
        let frame = crate::context::TargetFrame {
            x: 100,
            y: 50,
            width: 40,
            height: 30,
        };
        let mut block = image_block();
        block.search_area = "CustomRegion".into();
        block.custom_regions = vec![pipbong_model::Region {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 100.0,
        }];
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        ctx.target_frame = Some(frame);
        let mut pixels = finder(vec![needle.clone()], vec![hay.clone()]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(!ctx.has_last_match);
        assert_eq!(ctx.attempt_confidence, 0.0);
        assert_eq!(finished_attempts(&ctx), 1);
        assert_eq!(pixels.captures, 1);

        let mut block = image_block();
        block.search_area = "ScreenPercent".into();
        block.percent_region = pipbong_model::Region {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 100.0,
        };
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let mut pixels = finder(vec![needle], vec![hay]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(!result.success);
        assert_eq!(result.message, "화면에서 찾지 못함");
        assert!(!ctx.has_last_match);
        assert_eq!(pixels.captures, 1);
    }

    #[test]
    fn a_changed_capture_frame_searches_at_the_live_scale() {
        let (needle, _) = pattern();
        let enlarged = resized_gray(&needle, 2.0).expect("enlarged template");
        let mut hay = GrayImage::filled(48, 36, 20).expect("haystack");
        hay.paste(&enlarged, 8, 6);
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let frame = crate::context::TargetFrame {
            x: 0,
            y: 0,
            width: 80,
            height: 60,
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        ctx.target_frame = Some(frame);
        let mut plain = finder(vec![needle.clone()], vec![hay.clone()]);
        let missed = run(&workflow, &mut ctx, &mut plain);
        assert!(!missed.success, "{}", missed.message);
        assert!(!ctx.has_last_match);

        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        ctx.target_frame = Some(frame);
        let mut scaled = finder(vec![needle], vec![hay]);
        scaled.capture_frame = Some((40, 30));
        let found = run(&workflow, &mut ctx, &mut scaled);
        assert!(found.success, "{}", found.message);
        assert!(ctx.has_last_match);
        assert!((ctx.last_match_confidence - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_hidden_pointer_overlay_stops_the_search_before_capture() {
        let (needle, hay) = pattern();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let mut pixels = finder(vec![needle], vec![hay]);
        pixels.capture_ready = false;
        let found = run(&workflow, &mut ctx, &mut pixels);
        assert!(!found.success);
        assert_eq!(
            found.message,
            "포인터 표시를 숨기지 못해 화면 감지를 중단했어요. 잠시 후 다시 실행해 주세요."
        );
        assert!(!ctx.detection_failed);
        assert!(!ctx.has_last_match);
        assert_eq!(pixels.captures, 0);
        assert_eq!(ctx.poll_attempt, 1);
    }

    #[test]
    fn a_black_screen_copy_falls_through_to_the_full_screen_crop() {
        let (needle, hay) = pattern();
        let black = GrayImage::filled(40, 30, 0).expect("black");
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.max_miss_attempts = 1;
        let mut pixels = finder(vec![needle], Vec::new());
        pixels.capture_set = Some(crate::capture::ImageFindCaptureSet::TargetWindow(
            crate::capture::TargetWindowCapture {
                has_window: true,
                run_without_target: false,
                mode: crate::capture::ImageFindCaptureMode::Hybrid,
                full_screen: None,
                screen_bitblt: Some(black.clone()),
                full_screen_crop: Some(hay),
                window: Some(black),
            },
        ));
        let found = run(&workflow, &mut ctx, &mut pixels);
        assert!(found.success, "{}", found.message);
        assert!(ctx.has_last_match);
        assert_eq!(pixels.captures, 1);
    }

    #[test]
    fn primed_trigger_reuses_the_monitor_match() {
        let (needle, hay) = pattern();
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(image_block())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.has_last_match = true;
        ctx.last_match = (80, 80);
        ctx.last_match_confidence = 0.95;
        ctx.last_match_threshold = 0.85;
        ctx.image_find_primed_block = 0;
        ctx.consume_match(1, 1, 4, 4);
        let mut pixels = finder(vec![needle.clone()], vec![hay.clone()]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success, "{}", result.message);
        assert_eq!(finished_message(&ctx), "트리거 조건 충족");
        assert_eq!(finished_attempts(&ctx), -1);
        assert_eq!(pixels.captures, 0);
        assert_eq!(ctx.last_match, (80, 80));
        assert!((ctx.last_match_confidence - 0.95).abs() < 1e-9);
        assert_eq!(ctx.image_find_primed_block, -1);
        assert!(ctx.match_region_consumed(1, 1, 4, 4));
        assert!(ctx.events.iter().any(|event| matches!(
            event,
            RunEvent::Progress {
                kind: crate::context::ProgressKind::ImageFindSuccess,
                ..
            }
        )));

        let mut ctx = RunContext::default();
        ctx.image_find_primed_block = 0;
        let mut pixels = finder(vec![needle.clone()], vec![hay.clone()]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success, "{}", result.message);
        assert_eq!(pixels.captures, 1);
        assert_eq!(ctx.image_find_primed_block, -1);
        assert!(ctx.events.iter().any(|event| matches!(
            event,
            RunEvent::Log(message) if message == "트리거 매칭 재시도"
        )));

        let mut ctx = RunContext::default();
        ctx.image_find_primed_block = 3;
        let mut pixels = finder(vec![needle], vec![hay]);
        let result = run(&workflow, &mut ctx, &mut pixels);
        assert!(result.success, "{}", result.message);
        assert_eq!(pixels.captures, 1);
        assert_eq!(ctx.image_find_primed_block, 3);

        let empty = Workflow {
            blocks: vec![Block::ImageFind(ImageFindBlock::default())],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.has_last_match = true;
        ctx.last_match = (1, 1);
        ctx.image_find_primed_block = 0;
        let result = run(&empty, &mut ctx, &mut finder(Vec::new(), Vec::new()));
        assert!(!result.success);
        assert_eq!(result.message, "템플릿이 없습니다");
        assert_eq!(ctx.image_find_primed_block, 0);
    }

    #[test]
    fn roi_correction_keeps_later_loops_inside_the_first_hit() {
        let (needle, first_hay) = pattern();
        let mut moved = GrayImage::filled(first_hay.width, first_hay.height, 20).expect("moved");
        moved.paste(&needle, 28, 20);
        let mut block = image_block();
        block.roi_correction = true;
        let workflow = Workflow {
            blocks: vec![Block::ImageFind(block)],
            loop_regions: Vec::new(),
        };
        let mut ctx = RunContext::default();
        ctx.remember_positions_eligible = true;
        ctx.max_miss_attempts = 1;
        ctx.target_frame = Some(crate::context::TargetFrame {
            x: 0,
            y: 0,
            width: first_hay.width,
            height: first_hay.height,
        });
        let mut pixels = finder(
            vec![needle.clone()],
            vec![first_hay.clone(), first_hay.clone(), moved.clone()],
        );

        let first = run(&workflow, &mut ctx, &mut pixels);
        assert!(first.success, "{}", first.message);
        assert_eq!(ctx.last_match, (14, 7));

        ctx.events.clear();
        ctx.loop_number = 2;
        let second = run(&workflow, &mut ctx, &mut pixels);
        assert!(second.success, "{}", second.message);
        assert_eq!(
            finished_message(&ctx),
            "화면에서 찾음 · 일치도 1.00 · (14,7) [mark.png]"
        );
        assert_eq!(ctx.last_match, (14, 7));

        ctx.events.clear();
        ctx.loop_number = 3;
        let third = run(&workflow, &mut ctx, &mut pixels);
        assert!(!third.success);
        assert_eq!(third.message, "화면에서 찾지 못함");
        assert!(ctx.detection_failed);
        assert_eq!(pixels.captures, 3);

        let mut open = RunContext::default();
        open.max_miss_attempts = 1;
        open.target_frame = ctx.target_frame;
        let found = run(
            &workflow,
            &mut open,
            &mut finder(vec![needle.clone()], vec![moved.clone()]),
        );
        assert!(found.success, "{}", found.message);
        assert_eq!(open.last_match, (32, 23));

        let mut global_block = image_block();
        global_block.roi_correction = false;
        let global_workflow = Workflow {
            blocks: vec![Block::ImageFind(global_block)],
            loop_regions: Vec::new(),
        };
        let mut global = RunContext::default();
        global.remember_positions_eligible = true;
        global.feature_roi_correction = true;
        global.max_miss_attempts = 1;
        global.target_frame = ctx.target_frame;
        let mut global_pixels = finder(vec![needle], vec![first_hay, moved]);
        assert!(run(&global_workflow, &mut global, &mut global_pixels).success);
        global.loop_number = 2;
        let hidden = run(&global_workflow, &mut global, &mut global_pixels);
        assert!(!hidden.success);
        assert_eq!(hidden.message, "화면에서 찾지 못함");
    }

    fn finished_messages(ctx: &RunContext) -> Vec<String> {
        ctx.events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Finished { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    fn finished_message(ctx: &RunContext) -> String {
        ctx.events
            .iter()
            .find_map(|event| match event {
                RunEvent::Finished { message, .. } => Some(message.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn finished_attempts(ctx: &RunContext) -> i64 {
        ctx.events
            .iter()
            .find_map(|event| match event {
                RunEvent::Finished { poll_attempts, .. } => Some(*poll_attempts),
                _ => None,
            })
            .unwrap_or(-1)
    }
}
