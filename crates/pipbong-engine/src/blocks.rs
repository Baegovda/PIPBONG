use std::collections::HashSet;

use pipbong_model::{Block, ClickBlock, ImageFindBlock, KeyPressBlock, TextBlock, WaitBlock};
use pipbong_vision::{
    find_all, find_all_bgr, find_peak, find_peak_bgr, is_effectively_grayscale,
    match_options_for_capture, meets_threshold, region_is_grayscale, to_gray, BgrImage, GrayImage,
    MatchHit, MatchOptions,
};

use crate::context::{
    regions_overlap, ProgressKind, RememberedHit, RunContext, RunEvent, TargetFrame, WindowMetrics,
    WindowPercent,
};
use crate::hold_release::{client_move_lparam, mouse_move_key_state, MOUSE_MOVE_MESSAGE};
use crate::keyboard::{KEY_PULSE_GAP_MS, KEY_TAP_HOLD_MS};
use crate::mouse::{
    places_screen_cursor, repeat_gap_ms, standard_client_button, CURSOR_MULTI_CLICK_GAP_MS,
    MK_CONTROL, MK_LBUTTON, MK_MBUTTON, MK_RBUTTON, MK_SHIFT,
};
use crate::platform::{
    ClickCommand, ClickKind, ClientButton, FindResult, ImageFindSources, KeyEdge, ModifierDown,
    MouseMove, Platform, TextUnit, UnicodeStroke,
};

pub struct BlockOutcome {
    pub success: bool,
    pub message: String,
    pub match_duration_ms: i64,
    pub poll_attempts: i64,
}

impl BlockOutcome {
    fn plain(success: bool, message: impl Into<String>) -> Self {
        Self {
            success,
            message: message.into(),
            match_duration_ms: -1,
            poll_attempts: -1,
        }
    }
}

pub fn summary(block: &Block) -> String {
    match block {
        Block::Wait(block) => wait_summary(block),
        Block::Text(block) => text_summary(block),
        Block::KeyPress(block) => key_summary(block),
        Block::Click(block) => click_summary(block),
        Block::ImageFind(block) => image_find_summary(block),
    }
}

pub fn execute<P: Platform>(block: &Block, ctx: &mut RunContext, platform: &mut P) -> BlockOutcome {
    match block {
        Block::Wait(block) => execute_wait(block, ctx, platform),
        Block::Text(block) => execute_text(block, ctx, platform),
        Block::KeyPress(block) => execute_key(block, ctx, platform),
        Block::Click(block) => execute_click(block, ctx, platform),
        Block::ImageFind(block) => execute_image_find(block, ctx, platform),
    }
}

fn wait_summary(block: &WaitBlock) -> String {
    if block.random_range {
        format!("{}-{}ms", block.min_ms, block.max_ms)
    } else {
        format!("{}ms", block.ms)
    }
}

fn execute_wait<P: Platform>(
    block: &WaitBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> BlockOutcome {
    let delay = if block.random_range && block.max_ms >= block.min_ms {
        platform.random_inclusive(block.min_ms, block.max_ms)
    } else {
        block.ms
    };
    let mut remaining = delay.max(0);
    while remaining > 0 {
        if ctx.stop || !wait_while_paused(ctx, platform) {
            return BlockOutcome::plain(false, "대기 중 중지됨");
        }
        let step = remaining.min(50);
        platform.sleep_ms(step, ctx);
        remaining -= step;
    }
    BlockOutcome::plain(true, format!("{delay}ms 대기"))
}

pub fn wait_while_paused<P: Platform>(ctx: &mut RunContext, platform: &mut P) -> bool {
    while ctx.paused {
        if ctx.stop {
            return false;
        }
        platform.sleep_ms(50, ctx);
    }
    !ctx.stop
}

fn text_summary(block: &TextBlock) -> String {
    collapse_text(&block.text)
}

fn execute_text<P: Platform>(
    block: &TextBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> BlockOutcome {
    if block.text.is_empty() {
        return BlockOutcome::plain(true, "입력할 텍스트가 없습니다");
    }
    if ctx.stop || !wait_while_paused(ctx, platform) {
        return BlockOutcome::plain(false, "텍스트 입력 중 중지됨");
    }
    for unit in text_units(&block.text) {
        if ctx.stop || !wait_while_paused(ctx, platform) {
            return BlockOutcome::plain(false, "텍스트 입력 중 중지됨");
        }
        type_text_unit(unit, ctx, platform);
    }
    BlockOutcome::plain(
        true,
        format!("텍스트 입력 · {}", collapse_text(&block.text)),
    )
}

fn collapse_text(value: &str) -> String {
    let mut collapsed = Vec::new();
    let mut pending_space = false;
    for &byte in value.as_bytes() {
        if byte == b'\r' || byte == b'\n' || byte == b'\t' || byte == b' ' {
            pending_space = !collapsed.is_empty();
            continue;
        }
        if pending_space {
            collapsed.push(b' ');
            pending_space = false;
        }
        collapsed.push(byte);
    }
    if collapsed.len() > 120 {
        collapsed.truncate(117);
        collapsed.extend_from_slice(b"...");
    }
    String::from_utf8_lossy(&collapsed).into_owned()
}

fn type_text_unit<P: Platform>(unit: TextUnit, ctx: &mut RunContext, platform: &mut P) {
    platform.send_text_unit(unit.clone(), ctx);
    match unit {
        TextUnit::Enter => type_virtual_tap(0x0D, ctx, platform),
        TextUnit::Tab => type_virtual_tap(0x09, ctx, platform),
        TextUnit::Scalar(scan) => {
            for down in [true, false] {
                platform.send_unicode(UnicodeStroke { scan, down }, ctx);
            }
        }
    }
}

/// Enter and Tab use the same tap as a key block. A Unicode unit does not.
fn type_virtual_tap<P: Platform>(virtual_key: i64, ctx: &mut RunContext, platform: &mut P) {
    let block = KeyPressBlock {
        virtual_key,
        action: "Tap".into(),
        use_main_key: true,
        ctrl_action: String::new(),
        alt_action: String::new(),
        shift_action: String::new(),
    };
    let user_main_down = platform.key_physically_down(virtual_key, ctx);
    let held = effective_modifiers(ctx, platform);
    let synthetic = ctx.synthetic_keys.clone();
    emit_key_strokes(
        key_edges(&block, held, &synthetic, user_main_down),
        ctx,
        platform,
    );
}

fn text_units(text: &str) -> Vec<TextUnit> {
    let mut units = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            units.push(TextUnit::Enter);
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            continue;
        }
        if ch == '\n' {
            units.push(TextUnit::Enter);
            continue;
        }
        if ch == '\t' {
            units.push(TextUnit::Tab);
            continue;
        }
        let mut encoded = [0u16; 2];
        for unit in ch.encode_utf16(&mut encoded) {
            units.push(TextUnit::Scalar(*unit));
        }
    }
    units
}

fn key_summary(block: &KeyPressBlock) -> String {
    let mut parts = Vec::new();
    push_modifier(&mut parts, "Ctrl", &block.ctrl_action);
    push_modifier(&mut parts, "Alt", &block.alt_action);
    push_modifier(&mut parts, "Shift", &block.shift_action);
    if block.use_main_key {
        parts.push(key_display_name(block.virtual_key));
    }
    if !block.use_main_key {
        if parts.is_empty() {
            return "수정키".into();
        }
        return parts.join("+");
    }
    format!("{} {}", parts.join("+"), key_action_name(&block.action))
}

fn execute_key<P: Platform>(
    block: &KeyPressBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> BlockOutcome {
    if !block.use_main_key
        && modifier_is_none(&block.ctrl_action)
        && modifier_is_none(&block.alt_action)
        && modifier_is_none(&block.shift_action)
    {
        return BlockOutcome::plain(false, "수정키 동작이 없습니다");
    }
    let user_main_down = block.use_main_key && platform.key_physically_down(block.virtual_key, ctx);
    let held = effective_modifiers(ctx, platform);
    platform.send_key(block, ctx);
    emit_key_strokes(
        key_edges(block, held, &ctx.synthetic_keys, user_main_down),
        ctx,
        platform,
    );
    BlockOutcome::plain(true, key_summary(block))
}

const VK_SHIFT: i64 = 0x10;
const VK_CONTROL: i64 = 0x11;
const VK_MENU: i64 = 0x12;

struct KeyStroke {
    edge: KeyEdge,
    tracked: bool,
    pause_after_ms: u32,
}

fn key_edges(
    block: &KeyPressBlock,
    held: ModifierDown,
    synthetic: &HashSet<i64>,
    user_main_down: bool,
) -> Vec<KeyStroke> {
    let main = main_action(&block.action);
    if block.use_main_key && main == "Tap" && modifier_family_down(block.virtual_key, held) {
        return Vec::new();
    }
    let mut live = held;
    let mut edges = Vec::new();
    let mut applied_ctrl = false;
    let mut applied_alt = false;
    let mut applied_shift = false;
    apply_modifier(
        modifier_action(&block.ctrl_action),
        held.ctrl,
        VK_CONTROL,
        &mut live.ctrl,
        &mut applied_ctrl,
        &mut edges,
    );
    apply_modifier(
        modifier_action(&block.alt_action),
        held.alt,
        VK_MENU,
        &mut live.alt,
        &mut applied_alt,
        &mut edges,
    );
    apply_modifier(
        modifier_action(&block.shift_action),
        held.shift,
        VK_SHIFT,
        &mut live.shift,
        &mut applied_shift,
        &mut edges,
    );
    if block.use_main_key {
        match main {
            "Down" => push_edge(block.virtual_key, true, &mut live, &mut edges),
            "Up" => push_edge(block.virtual_key, false, &mut live, &mut edges),
            _ => {
                if synthetic.contains(&block.virtual_key) {
                    // Already down from this run: untracked gap. A real finger keeps
                    // the key down, so the second edge is only needed when it is not.
                    edges.push(KeyStroke {
                        edge: KeyEdge {
                            virtual_key: block.virtual_key,
                            down: false,
                        },
                        tracked: false,
                        pause_after_ms: KEY_PULSE_GAP_MS,
                    });
                    if !user_main_down {
                        edges.push(KeyStroke {
                            edge: KeyEdge {
                                virtual_key: block.virtual_key,
                                down: true,
                            },
                            tracked: false,
                            pause_after_ms: 0,
                        });
                    }
                } else {
                    push_edge(block.virtual_key, true, &mut live, &mut edges);
                    if let Some(down) = edges.last_mut() {
                        down.pause_after_ms = KEY_TAP_HOLD_MS;
                    }
                    push_edge(block.virtual_key, false, &mut live, &mut edges);
                }
            }
        }
    }
    release_modifier_up(
        modifier_action(&block.ctrl_action),
        held.ctrl,
        VK_CONTROL,
        &mut live.ctrl,
        &mut edges,
    );
    release_modifier_up(
        modifier_action(&block.alt_action),
        held.alt,
        VK_MENU,
        &mut live.alt,
        &mut edges,
    );
    release_modifier_up(
        modifier_action(&block.shift_action),
        held.shift,
        VK_SHIFT,
        &mut live.shift,
        &mut edges,
    );
    if block.use_main_key && main == "Tap" {
        if applied_shift {
            push_edge(VK_SHIFT, false, &mut live, &mut edges);
        }
        if applied_alt {
            push_edge(VK_MENU, false, &mut live, &mut edges);
        }
        if applied_ctrl {
            push_edge(VK_CONTROL, false, &mut live, &mut edges);
        }
    }
    edges
}

fn apply_modifier(
    action: &str,
    before: bool,
    virtual_key: i64,
    live: &mut bool,
    applied: &mut bool,
    edges: &mut Vec<KeyStroke>,
) {
    if action == "None" || action == "Up" || before {
        return;
    }
    if action == "Down" {
        *live = true;
        edges.push(tracked_stroke(virtual_key, true));
        *applied = true;
        return;
    }
    edges.push(tracked_stroke(virtual_key, true));
    if let Some(down) = edges.last_mut() {
        down.pause_after_ms = KEY_TAP_HOLD_MS;
    }
    *live = false;
    edges.push(tracked_stroke(virtual_key, false));
}

fn release_modifier_up(
    action: &str,
    before: bool,
    virtual_key: i64,
    live: &mut bool,
    edges: &mut Vec<KeyStroke>,
) {
    if action == "Up" && !before && *live {
        *live = false;
        edges.push(tracked_stroke(virtual_key, false));
    }
}

fn push_edge(virtual_key: i64, down: bool, live: &mut ModifierDown, edges: &mut Vec<KeyStroke>) {
    set_modifier_family(virtual_key, down, live);
    edges.push(tracked_stroke(virtual_key, down));
}

fn tracked_stroke(virtual_key: i64, down: bool) -> KeyStroke {
    KeyStroke {
        edge: KeyEdge { virtual_key, down },
        tracked: true,
        pause_after_ms: 0,
    }
}

fn emit_key_strokes<P: Platform>(strokes: Vec<KeyStroke>, ctx: &mut RunContext, platform: &mut P) {
    for stroke in strokes {
        if stroke.tracked {
            remember_tracked_edge(ctx, stroke.edge);
        }
        platform.send_key_edge(stroke.edge, ctx);
        if stroke.pause_after_ms != 0 {
            ctx.note_input_pause(stroke.pause_after_ms);
        }
    }
}

fn main_action(action: &str) -> &str {
    match action {
        "Down" | "Up" => action,
        _ => "Tap",
    }
}

fn modifier_action(action: &str) -> &str {
    match action {
        "Tap" | "Down" | "Up" => action,
        _ => "None",
    }
}

fn modifier_family_down(virtual_key: i64, held: ModifierDown) -> bool {
    match virtual_key {
        VK_SHIFT | 0xA0 | 0xA1 => held.shift,
        VK_CONTROL | 0xA2 | 0xA3 => held.ctrl,
        VK_MENU | 0xA4 | 0xA5 => held.alt,
        _ => false,
    }
}

fn set_modifier_family(virtual_key: i64, down: bool, held: &mut ModifierDown) {
    match virtual_key {
        VK_SHIFT | 0xA0 | 0xA1 => held.shift = down,
        VK_CONTROL | 0xA2 | 0xA3 => held.ctrl = down,
        VK_MENU | 0xA4 | 0xA5 => held.alt = down,
        _ => {}
    }
}

fn push_modifier(parts: &mut Vec<String>, name: &str, action: &str) {
    let suffix = match action {
        "Down" => "↓",
        "Up" => "↑",
        "Tap" => "↔",
        _ => return,
    };
    parts.push(format!("{name}{suffix}"));
}

fn modifier_is_none(action: &str) -> bool {
    action.is_empty() || action == "None"
}

fn key_action_name(action: &str) -> &'static str {
    match action {
        "Down" => "누름",
        "Up" => "뗌",
        _ => "탭",
    }
}

fn key_display_name(virtual_key: i64) -> String {
    match virtual_key {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(virtual_key as u32)
            .map(|ch| ch.to_string())
            .unwrap_or_else(|| format!("VK {virtual_key}")),
        0x20 => "Space".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x10 | 0xA0 | 0xA1 => "Shift".into(),
        0x11 | 0xA2 | 0xA3 => "Ctrl".into(),
        0x12 | 0xA4 | 0xA5 => "Alt".into(),
        0x1B => "Esc".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x70..=0x7B => format!("F{}", virtual_key - 0x70 + 1),
        0x01 => "왼쪽 버튼".into(),
        0x02 => "오른쪽 버튼".into(),
        0x04 => "휠 클릭".into(),
        0x05 => "뒤로 가기".into(),
        0x06 => "앞으로 가기".into(),
        _ => format!("VK {virtual_key}"),
    }
}

fn click_summary(block: &ClickBlock) -> String {
    let prefix = modifier_prefix(block);
    let action = click_button_action_summary(&block.button, &block.action);
    match block.target.as_str() {
        "LastMatch" => {
            let mut text = format!("{prefix}직전 매칭");
            if block.last_match_relative_offset && (block.x != 0 || block.y != 0) {
                text.push_str(&format!(" +{},{}", block.x, block.y));
            }
            format!("{text} {action}")
        }
        "CurrentPosition" => format!("{prefix}현재 위치 {action}"),
        _ => format!("{prefix}{},{} {action}", block.x, block.y),
    }
}

fn execute_click<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> BlockOutcome {
    let action_name = click_action_name(&block.action);
    if block.target == "LastMatch" && !ctx.has_last_match {
        return BlockOutcome::plain(false, "먼저 화면 찾기 단계가 성공해야 합니다");
    }
    let (x, y) = click_message_point(block, ctx);
    if block.action == "MoveOnly" {
        if block.use_client_coordinates && ctx.target_hwnd != 0 {
            if platform.target_window_open(ctx.target_hwnd, ctx) {
                record_client_mouse_move(block, ctx, platform, x, y);
            }
        } else {
            platform.click(click_command(ClickKind::Move, x, y, block), ctx);
        }
        return BlockOutcome::plain(true, format!("커서만 이동 · ({x},{y})"));
    }
    if block.target == "CurrentPosition" {
        let applied = press_click_modifiers(block, ctx, platform);
        if uses_client_cursor_tap(block, ctx) && platform.target_window_open(ctx.target_hwnd, ctx) {
            emit_client_cursor_taps(block, ctx, platform);
        } else {
            emit_repeated_clicks(block, ClickKind::CursorClick, 0, 0, ctx, platform);
        }
        release_click_modifiers(block, applied, ctx, platform);
        maybe_pointer(ctx, None);
        return BlockOutcome::plain(true, format!("{action_name} · 현재 위치"));
    }
    if block.target == "LastMatch" && ctx.target_hwnd != 0 {
        click_last_match_on_window(block, ctx, platform, x, y);
        if block.use_client_coordinates {
            maybe_pointer(ctx, Some((x, y)));
        }
        return BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"));
    }
    if fixed_client_into_closed_window(block, ctx, platform) {
        if block.use_client_coordinates {
            maybe_pointer(ctx, Some((x, y)));
        }
        return BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"));
    }
    if open_fixed_client(block, ctx, platform) {
        match platform.client_to_screen(ctx.target_hwnd, x, y, ctx) {
            None => {
                if block.use_client_coordinates {
                    maybe_pointer(ctx, Some((x, y)));
                }
                return BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"));
            }
            Some((click_x, click_y)) => {
                emit_placed_click(block, ctx, platform, ClickKind::Click, click_x, click_y);
                if block.use_client_coordinates {
                    maybe_pointer(ctx, Some((x, y)));
                }
                return BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"));
            }
        }
    }
    let (click_x, click_y) = click_screen_point(block, ctx, x, y);
    emit_placed_click(block, ctx, platform, ClickKind::Click, click_x, click_y);
    if block.use_client_coordinates {
        maybe_pointer(ctx, Some((x, y)));
    }
    BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"))
}

/// Last-match against a real handle follows `ClientToScreen` / `ScreenToClient`.
/// A handle of zero keeps the older clamp, including when no window is open.
fn click_last_match_on_window<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    message_x: i64,
    message_y: i64,
) {
    let hwnd = ctx.target_hwnd;
    let screen = if block.use_client_coordinates && ctx.has_screen_point {
        Some(ctx.screen_point)
    } else if block.use_client_coordinates {
        platform.client_to_screen(hwnd, message_x, message_y, ctx)
    } else {
        Some((message_x, message_y))
    };
    match screen {
        Some((screen_x, screen_y)) if platform.target_window_open(hwnd, ctx) => {
            if let Some((client_x, client_y)) =
                platform.screen_to_client(hwnd, screen_x, screen_y, ctx)
            {
                if let Some((click_x, click_y)) =
                    platform.client_to_screen(hwnd, client_x, client_y, ctx)
                {
                    emit_placed_click(block, ctx, platform, ClickKind::Click, click_x, click_y);
                }
                return;
            }
            emit_placed_click(
                block,
                ctx,
                platform,
                ClickKind::CursorClick,
                screen_x,
                screen_y,
            );
        }
        Some((screen_x, screen_y)) => {
            emit_placed_click(
                block,
                ctx,
                platform,
                ClickKind::CursorClick,
                screen_x,
                screen_y,
            );
        }
        None => {
            emit_placed_click(block, ctx, platform, ClickKind::Click, message_x, message_y);
        }
    }
}

fn emit_placed_click<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    kind: ClickKind,
    x: i64,
    y: i64,
) {
    let applied = press_click_modifiers(block, ctx, platform);
    match kind {
        ClickKind::Click if places_screen_cursor(&block.button, &block.action) => {
            ctx.note_screen_cursor(x, y);
        }
        ClickKind::CursorClick if block.action != "Up" => ctx.note_cursor_jump(x, y),
        _ => {}
    }
    emit_repeated_clicks(block, kind, x, y, ctx, platform);
    release_click_modifiers(block, applied, ctx, platform);
}

fn record_client_mouse_move<P: Platform>(
    _block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    x: i64,
    y: i64,
) {
    let modifiers = effective_modifiers(ctx, platform);
    let shift = modifiers.shift
        || platform.key_physically_down(0x10, ctx)
        || platform.key_physically_down(0xA0, ctx)
        || platform.key_physically_down(0xA1, ctx);
    let ctrl = modifiers.ctrl
        || platform.key_physically_down(0x11, ctx)
        || platform.key_physically_down(0xA2, ctx)
        || platform.key_physically_down(0xA3, ctx);
    let left = platform.key_physically_down(0x01, ctx) || ctx.synthetic_buttons.contains("Left");
    let right = platform.key_physically_down(0x02, ctx) || ctx.synthetic_buttons.contains("Right");
    let middle =
        platform.key_physically_down(0x04, ctx) || ctx.synthetic_buttons.contains("Middle");
    ctx.mouse_moves.push(MouseMove {
        hwnd: ctx.target_hwnd,
        message: MOUSE_MOVE_MESSAGE,
        keys: mouse_move_key_state(shift, ctrl, left, right, middle),
        position: client_move_lparam(x, y),
    });
}

fn click_message_point(block: &ClickBlock, ctx: &RunContext) -> (i64, i64) {
    if block.target == "LastMatch" {
        let (mx, my) = ctx.last_match;
        if block.last_match_relative_offset {
            return (mx + block.x, my + block.y);
        }
        return (mx, my);
    }
    (block.x, block.y)
}

/// Screen point passed to the pointer. The message stays on the pre-clamp point.
/// A stored match screen point is not shifted by a relative offset.
fn click_screen_point(
    block: &ClickBlock,
    ctx: &RunContext,
    message_x: i64,
    message_y: i64,
) -> (i64, i64) {
    if block.target == "LastMatch" && block.use_client_coordinates && ctx.has_screen_point {
        return ctx
            .clamp_screen_into_client(ctx.screen_point.0, ctx.screen_point.1)
            .unwrap_or(ctx.screen_point);
    }
    if block.use_client_coordinates {
        return ctx
            .client_point_to_screen(message_x, message_y)
            .unwrap_or((message_x, message_y));
    }
    ctx.clamp_screen_into_client(message_x, message_y)
        .unwrap_or((message_x, message_y))
}

fn family_key_down<P: Platform>(platform: &mut P, ctx: &mut RunContext, keys: &[i64]) -> bool {
    keys.iter()
        .any(|key| platform.key_physically_down(*key, ctx))
}

fn effective_modifiers<P: Platform>(ctx: &mut RunContext, platform: &mut P) -> ModifierDown {
    let mut user = platform.modifiers_physically_down(ctx);
    // A left or right side key counts as that modifier, matching the physical snapshot.
    user.shift |= family_key_down(platform, ctx, &[VK_SHIFT, 0xA0, 0xA1]);
    user.ctrl |= family_key_down(platform, ctx, &[VK_CONTROL, 0xA2, 0xA3]);
    user.alt |= family_key_down(platform, ctx, &[VK_MENU, 0xA4, 0xA5]);
    ModifierDown {
        ctrl: user.ctrl || ctx.pipbong_ctrl,
        alt: user.alt || ctx.pipbong_alt,
        shift: user.shift || ctx.pipbong_shift,
    }
}

fn remember_tracked_edge(ctx: &mut RunContext, edge: KeyEdge) {
    if edge.down {
        ctx.synthetic_keys.insert(edge.virtual_key);
    } else {
        ctx.synthetic_keys.remove(&edge.virtual_key);
    }
    match edge.virtual_key {
        0x11 | 0xA2 | 0xA3 => ctx.pipbong_ctrl = edge.down,
        0x12 | 0xA4 | 0xA5 => ctx.pipbong_alt = edge.down,
        0x10 | 0xA0 | 0xA1 => ctx.pipbong_shift = edge.down,
        _ => {}
    }
    ctx.note_tracked_key(edge.virtual_key, edge.down);
}

fn emit_modifier(ctx: &mut RunContext, platform: &mut impl Platform, virtual_key: i64, down: bool) {
    let edge = KeyEdge { virtual_key, down };
    remember_tracked_edge(ctx, edge);
    platform.send_key_edge(edge, ctx);
}

/// Ctrl, then Alt, then Shift. A modifier that is already down is not pressed again.
fn press_click_modifiers<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> (bool, bool, bool) {
    if !click_presses_modifiers(&block.action) || !(block.ctrl || block.alt || block.shift) {
        return (false, false, false);
    }
    let held = effective_modifiers(ctx, platform);
    let mut applied = (false, false, false);
    if block.ctrl && !held.ctrl {
        emit_modifier(ctx, platform, 0x11, true);
        applied.0 = true;
    }
    if block.alt && !held.alt {
        emit_modifier(ctx, platform, 0x12, true);
        applied.1 = true;
    }
    if block.shift && !held.shift {
        emit_modifier(ctx, platform, 0x10, true);
        applied.2 = true;
    }
    applied
}

/// A tap releases only the modifiers this click pressed, in reverse. A hold leaves them down.
fn release_click_modifiers<P: Platform>(
    block: &ClickBlock,
    applied: (bool, bool, bool),
    ctx: &mut RunContext,
    platform: &mut P,
) {
    if !click_is_tap(&block.action) {
        return;
    }
    if applied.2 {
        emit_modifier(ctx, platform, 0x10, false);
    }
    if applied.1 {
        emit_modifier(ctx, platform, 0x12, false);
    }
    if applied.0 {
        emit_modifier(ctx, platform, 0x11, false);
    }
}

/// A fixed client click into a handle that is no longer a window sends nothing.
/// Last-match clicks keep their own conversion path. The block still reports success.
fn fixed_client_into_closed_window<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> bool {
    fixed_client_target(block, ctx) && !platform.target_window_open(ctx.target_hwnd, ctx)
}

fn open_fixed_client<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> bool {
    fixed_client_target(block, ctx) && platform.target_window_open(ctx.target_hwnd, ctx)
}

fn fixed_client_target(block: &ClickBlock, ctx: &RunContext) -> bool {
    block.target != "LastMatch"
        && block.target != "CurrentPosition"
        && block.use_client_coordinates
        && ctx.target_hwnd != 0
}

fn uses_client_cursor_tap(block: &ClickBlock, ctx: &RunContext) -> bool {
    ctx.target_hwnd != 0
        && block.target == "CurrentPosition"
        && click_is_tap(&block.action)
        && standard_client_button(&block.button).is_some()
}

/// Posts a down and an up into the target client. A failed cursor lookup stops
/// the remaining repeats. These taps are not `SendInput` packets and are not tracked.
fn emit_client_cursor_taps<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) {
    let Some((down_msg, up_msg, own_bit)) = standard_client_button(&block.button) else {
        return;
    };
    let times = click_times(block);
    for index in 0..times {
        let Some((raw_x, raw_y)) = platform.cursor_client_point(ctx.target_hwnd, ctx) else {
            return;
        };
        let (x, y) = clamp_client_cursor(ctx, raw_x, raw_y);
        let position = client_move_lparam(x, y);
        let down_keys = client_button_down_keys(block, ctx, platform, own_bit);
        ctx.client_buttons.push(ClientButton {
            hwnd: ctx.target_hwnd,
            message: down_msg,
            keys: down_keys,
            position,
        });
        ctx.client_buttons.push(ClientButton {
            hwnd: ctx.target_hwnd,
            message: up_msg,
            keys: down_keys & !own_bit,
            position,
        });
        if index + 1 < times {
            ctx.note_input_pause(CURSOR_MULTI_CLICK_GAP_MS);
        }
    }
}

fn clamp_client_cursor(ctx: &RunContext, x: i64, y: i64) -> (i64, i64) {
    let Some(metrics) = ctx.window_metrics.as_ref() else {
        return (x, y);
    };
    let max_x = if metrics.client_width > 0 {
        i64::from(metrics.client_width) - 1
    } else {
        0
    };
    let max_y = if metrics.client_height > 0 {
        i64::from(metrics.client_height) - 1
    } else {
        0
    };
    (x.clamp(0, max_x), y.clamp(0, max_y))
}

fn client_button_down_keys<P: Platform>(
    block: &ClickBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    own_bit: u32,
) -> u32 {
    let held = effective_modifiers(ctx, platform);
    let mut keys = 0;
    if block.shift || held.shift {
        keys |= MK_SHIFT;
    }
    if block.ctrl || held.ctrl {
        keys |= MK_CONTROL;
    }
    if own_bit != MK_LBUTTON && button_held(platform, ctx, "Left", 0x01) {
        keys |= MK_LBUTTON;
    }
    if own_bit != MK_RBUTTON && button_held(platform, ctx, "Right", 0x02) {
        keys |= MK_RBUTTON;
    }
    if own_bit != MK_MBUTTON && button_held(platform, ctx, "Middle", 0x04) {
        keys |= MK_MBUTTON;
    }
    keys | own_bit
}

fn button_held<P: Platform>(
    platform: &mut P,
    ctx: &mut RunContext,
    name: &str,
    virtual_key: i64,
) -> bool {
    platform.key_physically_down(virtual_key, ctx) || ctx.synthetic_buttons.contains(name)
}

fn click_is_tap(action: &str) -> bool {
    action != "Down" && action != "Up" && action != "MoveOnly"
}

fn click_presses_modifiers(action: &str) -> bool {
    click_is_tap(action) || action == "Down"
}

/// A tap repeats the button. Down and Up send the button once. A wheel always
/// repeats, even when the action is hold or release. Modifiers stay outside this loop.
fn emit_repeated_clicks<P: Platform>(
    block: &ClickBlock,
    kind: ClickKind,
    x: i64,
    y: i64,
    ctx: &mut RunContext,
    platform: &mut P,
) {
    let times = click_times(block);
    let gap = repeat_gap_ms(kind, &block.button, &block.action);
    for index in 0..times {
        let mut command = click_command(kind, x, y, block);
        command.count = 1;
        platform.click(command, ctx);
        track_button(block, ctx);
        if index + 1 < times {
            if let Some(ms) = gap {
                ctx.note_input_pause(ms);
            }
        }
    }
}

fn track_button(block: &ClickBlock, ctx: &mut RunContext) {
    if !is_tracked_button(&block.button) {
        return;
    }
    match block.action.as_str() {
        "Down" => note_mouse(ctx, &block.button, true),
        "Up" => note_mouse(ctx, &block.button, false),
        "MoveOnly" => {}
        _ => {
            note_mouse(ctx, &block.button, true);
            note_mouse(ctx, &block.button, false);
        }
    }
}

fn is_tracked_button(button: &str) -> bool {
    matches!(button, "Left" | "Right" | "Middle" | "Back" | "Forward")
}

fn note_mouse(ctx: &mut RunContext, button: &str, down: bool) {
    if down {
        ctx.synthetic_buttons.insert(button.to_string());
        ctx.injected_buttons.insert(button.to_string());
    } else {
        ctx.synthetic_buttons.remove(button);
    }
    ctx.note_tracked_button(button);
}

fn click_times(block: &ClickBlock) -> i64 {
    if is_wheel(&block.button) {
        return block.count.max(0);
    }
    if block.action == "Down" || block.action == "Up" {
        return 1;
    }
    block.count.max(0)
}

fn is_wheel(button: &str) -> bool {
    button == "WheelUp" || button == "WheelDown"
}

fn click_command(kind: ClickKind, x: i64, y: i64, block: &ClickBlock) -> ClickCommand {
    ClickCommand {
        kind,
        x,
        y,
        button: block.button.clone(),
        action: block.action.clone(),
        count: block.count,
        ctrl: block.ctrl,
        alt: block.alt,
        shift: block.shift,
    }
}

fn maybe_pointer(ctx: &mut RunContext, point: Option<(i64, i64)>) {
    if !ctx.pointer_visual || !ctx.has_target_window {
        return;
    }
    if let Some((x, y)) = point {
        ctx.events.push(crate::context::RunEvent::Pointer { x, y });
    }
}

fn modifier_prefix(block: &ClickBlock) -> String {
    let mut prefix = String::new();
    if block.ctrl {
        prefix.push_str("Ctrl+");
    }
    if block.alt {
        prefix.push_str("Alt+");
    }
    if block.shift {
        prefix.push_str("Shift+");
    }
    prefix
}

fn click_action_name(action: &str) -> &'static str {
    match action {
        "MoveOnly" => "이동만",
        "Down" => "누름",
        "Up" => "뗌",
        _ => "클릭",
    }
}

fn click_button_action_summary(button: &str, action: &str) -> String {
    if action == "MoveOnly" {
        return "이동만".into();
    }
    match button {
        "WheelUp" => "휠 올림".into(),
        "WheelDown" => "휠 내림".into(),
        "Middle" => format!("휠 {}", button_verb(action)),
        "Back" => format!("뒤로 가기 {}", button_verb(action)),
        "Forward" => format!("앞으로 가기 {}", button_verb(action)),
        other => format!("{} {}", mouse_button_name(other), button_verb(action)),
    }
}

fn button_verb(action: &str) -> &'static str {
    match action {
        "Down" => "누름",
        "Up" => "뗌",
        _ => "클릭",
    }
}

fn mouse_button_name(button: &str) -> &'static str {
    match button {
        "Right" => "오른쪽",
        "Middle" => "휠 클릭",
        "Back" => "뒤로 가기",
        "Forward" => "앞으로 가기",
        "WheelUp" => "휠 올림",
        "WheelDown" => "휠 내림",
        _ => "왼쪽",
    }
}

fn image_find_summary(block: &ImageFindBlock) -> String {
    if block.search_area == "CustomRegion" && !block.custom_regions.is_empty() {
        if block.custom_regions.len() > 1 {
            return format!("ROI {}개", block.custom_regions.len());
        }
        let region = &block.custom_regions[0];
        return format!("ROI {}%,{}%", region.x as i64, region.y as i64);
    }
    if block.search_area == "ScreenPercent" {
        return format!(
            "ROI {}%,{}%",
            block.percent_region.x as i64, block.percent_region.y as i64
        );
    }
    if block.templates.len() > 1 {
        let mode = if block.template_match_mode == "All" {
            "모두"
        } else {
            "하나라도"
        };
        return format!("템플릿 {}개 ({mode})", block.templates.len());
    }
    "템플릿 매칭".into()
}

fn execute_image_find<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> BlockOutcome {
    let found = if let Some(sources) = platform.image_find_sources(block) {
        poll_image_find(block, ctx, platform, sources)
    } else if block.templates.is_empty() {
        platform.find(block, ctx)
    } else if let Some(found) = primed_match(ctx) {
        found
    } else {
        platform.find(block, ctx)
    };
    ctx.poll_attempt = found.poll_attempts;
    if found.matched {
        if let Some(point) = found.point {
            ctx.has_last_match = true;
            ctx.last_match = point;
            ctx.last_match_confidence = found.confidence;
            ctx.last_match_threshold = found.threshold;
        }
        if let Some(screen) = found.screen_point {
            ctx.has_screen_point = true;
            ctx.screen_point = screen;
        }
        let message = if found.message.is_empty() {
            let (x, y) = found.point.unwrap_or((0, 0));
            format!("화면에서 찾음 · 일치도 {:.2} · ({x},{y})", found.confidence)
        } else {
            found.message
        };
        BlockOutcome {
            success: true,
            message,
            match_duration_ms: found.match_duration_ms,
            poll_attempts: found.poll_attempts,
        }
    } else {
        ctx.has_attempt = true;
        ctx.attempt_confidence = found.confidence;
        ctx.attempt_threshold = found.threshold;
        if let Some(point) = found.point {
            ctx.has_attempt_point = true;
            ctx.attempt_point = point;
        }
        if found.detection_failed {
            ctx.mark_detection_failure();
        }
        BlockOutcome {
            success: false,
            message: if found.message.is_empty() {
                "화면에서 찾지 못함".into()
            } else {
                found.message
            },
            match_duration_ms: found.match_duration_ms,
            poll_attempts: found.poll_attempts,
        }
    }
}

fn capture_scaled_options<P: Platform>(
    platform: &mut P,
    block: &ImageFindBlock,
    base: &MatchOptions,
    count: usize,
    ctx: &RunContext,
) -> Vec<MatchOptions> {
    let current = ctx
        .target_frame
        .filter(|frame| frame.width > 0 && frame.height > 0);
    (0..count)
        .map(|index| {
            let Some(frame) = current else {
                return base.clone();
            };
            let Some(path) = block.templates.get(index).filter(|path| !path.is_empty()) else {
                return base.clone();
            };
            let Some((width, height)) = platform.template_capture_frame(path) else {
                return base.clone();
            };
            match_options_for_capture(base, width, height, frame.width, frame.height)
        })
        .collect()
}

fn captured_gray<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> Option<GrayImage> {
    if let Some(set) = platform.capture_image_find_set(block, ctx) {
        return crate::capture::select_image_find_capture(&set, is_mostly_black);
    }
    platform.capture_image_find(block, ctx)
}

fn captured_color<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
) -> Option<BgrImage> {
    if let Some(set) = platform.capture_color_image_find_set(block, ctx) {
        return crate::capture::select_image_find_capture(&set, is_mostly_black_bgr);
    }
    platform.capture_color_image_find(block, ctx)
}

fn poll_image_find<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    sources: ImageFindSources,
) -> FindResult {
    let templates = match sources {
        ImageFindSources::NoTemplates => {
            return plain_find_failure("템플릿이 없습니다", block.threshold);
        }
        ImageFindSources::MissingFile(message) => {
            return plain_find_failure(message, block.threshold);
        }
        ImageFindSources::Color(images) => {
            if images.is_empty() {
                return plain_find_failure("템플릿이 없습니다", block.threshold);
            }
            if let Some(found) = primed_match(ctx) {
                return found;
            }
            return poll_color_image_find(block, ctx, platform, images);
        }
        ImageFindSources::Ready(images) => images,
    };
    if templates.is_empty() {
        return plain_find_failure("템플릿이 없습니다", block.threshold);
    }
    if let Some(found) = primed_match(ctx) {
        return found;
    }

    let options = MatchOptions {
        threshold: block.threshold,
        multi_scale: block.multi_scale,
        min_scale: block.min_scale,
        max_scale: block.max_scale,
        ..MatchOptions::default()
    };
    let per_template = capture_scaled_options(platform, block, &options, templates.len(), ctx);
    let monitor = ctx.trigger_monitor_block >= 0 && ctx.active_block == ctx.trigger_monitor_block;
    if !monitor {
        if let Some(replay) = replay_remembered(block, ctx, 0, 0) {
            return replay;
        }
    }
    let max_misses = effective_max_misses(block, ctx.max_miss_attempts, monitor);
    let require_all = block.template_match_mode == "All";
    let mut misses = 0i64;
    let mut polls = 0i64;
    let mut match_work_ms = 0i64;

    loop {
        if !await_capture_window(block, ctx, platform, monitor) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }
        polls += 1;
        ctx.poll_attempt = polls;
        if ctx.stop || !wait_while_paused(ctx, platform) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }

        let started = platform.now_ms();
        if !platform.image_find_capture_ready(ctx) {
            match_work_ms += (platform.now_ms() - started).max(0);
            return overlay_hide_failure(block.threshold, polls, match_work_ms);
        }
        let haystack = captured_gray(block, ctx, platform);
        if ctx.stop {
            match_work_ms += (platform.now_ms() - started).max(0);
            return stopped_find(block.threshold, polls, match_work_ms);
        }
        let haystack_usable = haystack
            .as_ref()
            .is_some_and(|image| !image.pixels.is_empty() && !is_mostly_black(image));

        let mut best_confidence = 0.0;
        let mut best_point = None;
        let mut best_found = false;
        let mut matched: Option<SelectedMatch> = None;
        let mut view_image: Option<GrayImage> = None;
        let mut view_size = (0i32, 0i32);
        let mut physical_origin = None;
        let mut view_offset = (0i32, 0i32);
        if let Some(image) = haystack.as_ref().filter(|_| haystack_usable) {
            if let Some(crops) = usable_crops(block, ctx) {
                for crop in crops {
                    let Some(view) = crop_gray(image, crop.x, crop.y, crop.width, crop.height)
                    else {
                        continue;
                    };
                    if is_mostly_black(&view) {
                        continue;
                    }
                    let Ok(scan) =
                        scan_templates(&view, &templates, block, &per_template, require_all, ctx)
                    else {
                        continue;
                    };
                    if scan.selected.is_some() {
                        matched = scan.selected;
                        view_size = (view.width, view.height);
                        physical_origin = Some(crop.physical);
                        view_offset = (crop.x, crop.y);
                        view_image = Some(view);
                        break;
                    }
                    if let Some(peak) = scan.miss.filter(|peak| peak.found) {
                        if !best_found || peak.confidence > best_confidence {
                            best_found = true;
                            best_confidence = peak.confidence;
                            best_point = Some((i64::from(peak.center_x), i64::from(peak.center_y)));
                            view_size = (view.width, view.height);
                            physical_origin = Some(crop.physical);
                        }
                    }
                }
            } else if let Some(view) = search_gray(image, block, ctx) {
                if let Ok(scan) =
                    scan_templates(&view, &templates, block, &per_template, require_all, ctx)
                {
                    matched = scan.selected;
                    if let Some(peak) = scan.miss.filter(|_| matched.is_none()) {
                        best_found = peak.found;
                        best_confidence = if peak.found { peak.confidence } else { 0.0 };
                        if peak.found {
                            best_point = Some((i64::from(peak.center_x), i64::from(peak.center_y)));
                        }
                    }
                    view_size = (view.width, view.height);
                    view_image = Some(view);
                }
            }
        }
        match_work_ms += (platform.now_ms() - started).max(0);

        if let Some(selected) = matched {
            if let Some(image) = view_image.as_ref() {
                remember_gray(
                    image,
                    &templates,
                    block,
                    &per_template,
                    &selected,
                    ctx,
                    view_offset,
                );
            }
            return finish_found(
                block,
                ctx,
                selected,
                polls,
                match_work_ms,
                view_size.0,
                view_size.1,
                physical_origin,
                view_offset,
            );
        }

        ctx.events.push(RunEvent::Progress {
            index: ctx.active_block,
            kind: ProgressKind::ImageFindMiss,
        });
        if miss_limit_reached(max_misses, &mut misses) {
            return FindResult {
                matched: false,
                message: "화면에서 찾지 못함".into(),
                detection_failed: true,
                confidence: best_confidence,
                threshold: block.threshold,
                point: attempt_point(
                    block,
                    ctx,
                    best_found,
                    best_point,
                    view_size.0,
                    view_size.1,
                    physical_origin,
                ),
                screen_point: None,
                poll_attempts: polls,
                match_duration_ms: match_work_ms,
            };
        }
        if !sleep_unless_stopped(platform, ctx, block.poll_interval_ms) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }
    }
}

fn poll_color_image_find<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    templates: Vec<BgrImage>,
) -> FindResult {
    if templates.is_empty() {
        return plain_find_failure("템플릿이 없습니다", block.threshold);
    }
    let options = MatchOptions {
        threshold: block.threshold,
        multi_scale: block.multi_scale,
        min_scale: block.min_scale,
        max_scale: block.max_scale,
        ..MatchOptions::default()
    };
    let per_template = capture_scaled_options(platform, block, &options, templates.len(), ctx);
    let monitor = ctx.trigger_monitor_block >= 0 && ctx.active_block == ctx.trigger_monitor_block;
    if !monitor {
        if let Some(replay) = replay_remembered(block, ctx, 0, 0) {
            return replay;
        }
    }
    let max_misses = effective_max_misses(block, ctx.max_miss_attempts, monitor);
    let require_all = block.template_match_mode == "All";
    let mut misses = 0i64;
    let mut polls = 0i64;
    let mut match_work_ms = 0i64;

    loop {
        if !await_capture_window(block, ctx, platform, monitor) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }
        polls += 1;
        ctx.poll_attempt = polls;
        if ctx.stop || !wait_while_paused(ctx, platform) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }
        let started = platform.now_ms();
        if !platform.image_find_capture_ready(ctx) {
            match_work_ms += (platform.now_ms() - started).max(0);
            return overlay_hide_failure(block.threshold, polls, match_work_ms);
        }
        let haystack = captured_color(block, ctx, platform);
        if ctx.stop {
            match_work_ms += (platform.now_ms() - started).max(0);
            return stopped_find(block.threshold, polls, match_work_ms);
        }
        let mut best_confidence = 0.0;
        let mut best_point = None;
        let mut best_found = false;
        let mut matched = None;
        let mut view_image: Option<BgrImage> = None;
        let mut remember_full = false;
        let mut view_size = (0i32, 0i32);
        let mut physical_origin = None;
        let mut view_offset = (0i32, 0i32);
        if let Some(image) = haystack
            .as_ref()
            .filter(|image| !image.pixels.is_empty() && !is_mostly_black_bgr(image))
        {
            if let Some(crops) = usable_crops(block, ctx) {
                for crop in crops {
                    let Some(view) = crop_bgr(image, crop.x, crop.y, crop.width, crop.height)
                    else {
                        continue;
                    };
                    if is_mostly_black_bgr(&view) {
                        continue;
                    }
                    let Ok(scan) =
                        scan_color(&view, &templates, block, &per_template, require_all, ctx)
                    else {
                        continue;
                    };
                    if scan.selected.is_some() {
                        matched = scan.selected;
                        view_size = (view.width, view.height);
                        physical_origin = Some(crop.physical);
                        view_offset = (crop.x, crop.y);
                        view_image = Some(view);
                        break;
                    }
                    if let Some(peak) = scan.miss.filter(|peak| peak.found) {
                        if !best_found || peak.confidence > best_confidence {
                            best_found = true;
                            best_confidence = peak.confidence;
                            best_point = Some((i64::from(peak.center_x), i64::from(peak.center_y)));
                            view_size = (view.width, view.height);
                            physical_origin = Some(crop.physical);
                        }
                    }
                }
            } else if let Some(view) = search_color(image, block, ctx) {
                if let Ok(scan) =
                    scan_color(&view, &templates, block, &per_template, require_all, ctx)
                {
                    matched = scan.selected;
                    if let Some(peak) = scan.miss.filter(|_| matched.is_none()) {
                        best_found = peak.found;
                        best_confidence = if peak.found { peak.confidence } else { 0.0 };
                        if peak.found {
                            best_point = Some((i64::from(peak.center_x), i64::from(peak.center_y)));
                        }
                    }
                    view_size = (view.width, view.height);
                    remember_full = true;
                }
            }
        }
        match_work_ms += (platform.now_ms() - started).max(0);
        if let Some(selected) = matched {
            if let Some(image) = view_image.as_ref() {
                remember_color(
                    image,
                    &templates,
                    block,
                    &per_template,
                    &selected,
                    ctx,
                    view_offset,
                );
            } else if remember_full {
                if let Some(image) = haystack.as_ref() {
                    remember_color(
                        image,
                        &templates,
                        block,
                        &per_template,
                        &selected,
                        ctx,
                        (0, 0),
                    );
                }
            }
            return finish_found(
                block,
                ctx,
                selected,
                polls,
                match_work_ms,
                view_size.0,
                view_size.1,
                physical_origin,
                view_offset,
            );
        }
        ctx.events.push(RunEvent::Progress {
            index: ctx.active_block,
            kind: ProgressKind::ImageFindMiss,
        });
        if miss_limit_reached(max_misses, &mut misses) {
            return FindResult {
                matched: false,
                message: "화면에서 찾지 못함".into(),
                detection_failed: true,
                confidence: best_confidence,
                threshold: block.threshold,
                point: attempt_point(
                    block,
                    ctx,
                    best_found,
                    best_point,
                    view_size.0,
                    view_size.1,
                    physical_origin,
                ),
                screen_point: None,
                poll_attempts: polls,
                match_duration_ms: match_work_ms,
            };
        }
        if !sleep_unless_stopped(platform, ctx, block.poll_interval_ms) {
            return stopped_find(block.threshold, polls, match_work_ms);
        }
    }
}

struct SelectedMatch {
    message: String,
    confidence: f64,
    point: (i64, i64),
    rects: Vec<(i32, i32, i32, i32)>,
    template_indexes: Vec<usize>,
}

struct Scan {
    selected: Option<SelectedMatch>,
    miss: Option<MatchHit>,
}

struct Attempt {
    peak: MatchHit,
    selected: Option<(MatchHit, Vec<MatchHit>)>,
}

fn scan_templates(
    haystack: &GrayImage,
    templates: &[GrayImage],
    block: &ImageFindBlock,
    per_template: &[MatchOptions],
    require_all: bool,
    ctx: &mut RunContext,
) -> Result<Scan, pipbong_vision::VisionError> {
    let mut hits = Vec::new();
    let mut miss = None;
    for (index, template) in templates.iter().enumerate() {
        let Some(options) = per_template.get(index) else {
            continue;
        };
        let attempt = try_select(haystack, template, options, ctx)?;
        if let Some(selected) = attempt.selected {
            hits.push((index, selected.0, selected.1));
            if !require_all {
                break;
            }
        } else {
            note_miss(&mut miss, &attempt.peak);
        }
    }
    if hits.is_empty() || (require_all && hits.len() != templates.len()) {
        return Ok(Scan {
            selected: None,
            miss,
        });
    }
    let (index, peak, all) = &hits[0];
    let mut message = format!(
        "화면에서 찾음 · 일치도 {:.2} · ({},{}) [{}]",
        peak.confidence,
        peak.center_x,
        peak.center_y,
        template_file_name(block, *index)
    );
    message.push_str(&rank_suffix(peak, all));
    if require_all && templates.len() > 1 {
        message.push_str(&format!(" (모두 {}개", templates.len()));
        for (_, hit, _) in &hits {
            message.push_str(&format!(", {}", hit.confidence));
        }
        message.push(')');
    }
    Ok(Scan {
        selected: Some(SelectedMatch {
            message,
            confidence: peak.confidence,
            point: (i64::from(peak.center_x), i64::from(peak.center_y)),
            rects: hits
                .iter()
                .map(|(_, hit, _)| (hit.x, hit.y, hit.width, hit.height))
                .collect(),
            template_indexes: hits.iter().map(|(index, _, _)| *index).collect(),
        }),
        miss,
    })
}

fn remembering(block: &ImageFindBlock, ctx: &RunContext) -> bool {
    ctx.remember_positions_eligible && block.remember_multi_match_positions
}

fn can_store_positions(block: &ImageFindBlock, ctx: &RunContext) -> bool {
    remembering(block, ctx)
        && ctx.loop_number == 1
        && ctx.active_block >= 0
        && !ctx.has_remembered(ctx.active_block)
}

fn replay_remembered(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    match_work_ms: i64,
    polls: i64,
) -> Option<FindResult> {
    if !remembering(block, ctx) {
        return None;
    }
    let block_index = ctx.active_block;
    if !ctx.has_remembered(block_index) {
        if ctx.loop_number >= 2 {
            return Some(remember_failure(
                block.threshold,
                "기억한 위치 없음 (첫 루프에서 감지되지 않음)",
                polls,
                match_work_ms,
            ));
        }
        return None;
    }
    Some(replay_stored_hit(block, ctx, match_work_ms, polls))
}

fn replay_stored_hit(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    match_work_ms: i64,
    polls: i64,
) -> FindResult {
    let block_index = ctx.active_block;
    let total = ctx.remembered_count(block_index);
    let hit_index = ctx.loop_number - 1;
    let Some(hit) = (hit_index >= 0)
        .then(|| ctx.remembered_at(block_index, hit_index as usize))
        .flatten()
    else {
        let message = if total == 0 {
            "기억한 위치 없음 (첫 루프에서 감지되지 않음)".into()
        } else {
            format!(
                "기억한 위치 부족 (루프 {}, 저장 {total}개)",
                ctx.loop_number
            )
        };
        return remember_failure(block.threshold, message, polls, match_work_ms);
    };
    let Some(rect) = ctx
        .target_frame
        .and_then(|frame| resolve_percent(frame, &hit))
    else {
        return remember_failure(
            block.threshold,
            "기억한 위치를 해석하지 못함",
            polls,
            match_work_ms,
        );
    };
    let (x, y, width, height) = rect;
    let screen = (i64::from(x + width / 2), i64::from(y + height / 2));
    let click = screen_to_client(ctx, screen);
    ctx.events.push(RunEvent::Progress {
        index: ctx.active_block,
        kind: ProgressKind::ImageFindSuccess,
    });
    let mut message = format!(
        "루프 {} · 기억한 위치 · 일치도 {:.2} · ({},{})",
        ctx.loop_number, hit.confidence, click.0, click.1
    );
    let file_name = std::path::Path::new(&hit.template_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if !file_name.is_empty() {
        message.push_str(&format!(" [{file_name}]"));
    }
    if total > 1 {
        message.push_str(&format!(" [{}/{}]", hit_index + 1, total));
    }
    FindResult {
        matched: true,
        message,
        detection_failed: false,
        confidence: hit.confidence,
        threshold: block.threshold,
        point: Some(click),
        screen_point: Some(screen),
        poll_attempts: polls,
        match_duration_ms: match_work_ms,
    }
}

fn remember_failure(
    threshold: f64,
    message: impl Into<String>,
    polls: i64,
    match_work_ms: i64,
) -> FindResult {
    FindResult {
        matched: false,
        message: message.into(),
        detection_failed: false,
        confidence: 0.0,
        threshold,
        point: None,
        screen_point: None,
        poll_attempts: polls,
        match_duration_ms: match_work_ms,
    }
}

fn finish_found(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    selected: SelectedMatch,
    polls: i64,
    match_work_ms: i64,
    hay_w: i32,
    hay_h: i32,
    physical_origin: Option<(i32, i32)>,
    view_offset: (i32, i32),
) -> FindResult {
    record_roi_correction(block, ctx, &selected, view_offset);
    for rect in &selected.rects {
        ctx.consume_match(rect.0, rect.1, rect.2, rect.3);
    }
    ctx.events.push(RunEvent::Progress {
        index: ctx.active_block,
        kind: ProgressKind::ImageFindSuccess,
    });
    if let Some(replay) = replay_remembered(block, ctx, match_work_ms, polls) {
        return replay;
    }
    let mapped = map_center(block, ctx, selected.point, hay_w, hay_h, physical_origin);
    FindResult {
        matched: true,
        message: selected.message,
        detection_failed: false,
        confidence: selected.confidence,
        threshold: block.threshold,
        point: Some(mapped.click),
        screen_point: Some(mapped.screen),
        poll_attempts: polls,
        match_duration_ms: match_work_ms,
    }
}

struct MappedPoint {
    click: (i64, i64),
    screen: (i64, i64),
}

fn attempt_point(
    block: &ImageFindBlock,
    ctx: &RunContext,
    found: bool,
    point: Option<(i64, i64)>,
    hay_w: i32,
    hay_h: i32,
    physical_origin: Option<(i32, i32)>,
) -> Option<(i64, i64)> {
    if !found {
        return None;
    }
    point.map(|point| map_center(block, ctx, point, hay_w, hay_h, physical_origin).click)
}

fn map_center(
    block: &ImageFindBlock,
    ctx: &RunContext,
    center: (i64, i64),
    hay_w: i32,
    hay_h: i32,
    physical_origin: Option<(i32, i32)>,
) -> MappedPoint {
    if let Some((origin_x, origin_y)) = physical_origin {
        let Some(metrics) = ctx.window_metrics else {
            return MappedPoint {
                click: center,
                screen: center,
            };
        };
        let screen = (
            i64::from(origin_x) + center.0,
            i64::from(origin_y) + center.1,
        );
        return MappedPoint {
            click: screen_to_client_metrics(metrics, screen),
            screen,
        };
    }
    let Some(metrics) = ctx.window_metrics else {
        return MappedPoint {
            click: center,
            screen: center,
        };
    };
    let screen = haystack_to_physical(block, metrics, center, hay_w, hay_h);
    MappedPoint {
        click: screen_to_client_metrics(metrics, screen),
        screen,
    }
}

fn screen_to_client(ctx: &RunContext, screen: (i64, i64)) -> (i64, i64) {
    ctx.window_metrics
        .map(|metrics| screen_to_client_metrics(metrics, screen))
        .unwrap_or(screen)
}

fn screen_to_client_metrics(metrics: WindowMetrics, screen: (i64, i64)) -> (i64, i64) {
    match metrics.client_origin {
        Some((x, y)) => (screen.0 - i64::from(x), screen.1 - i64::from(y)),
        None => screen,
    }
}

/// `ScreenCapture::haystackTopLeftToPhysical`. A client-sized capture uses the
/// client origin. A frame-sized capture uses the frame origin, so a title bar
/// is not added on top of client pixels.
fn haystack_to_physical(
    block: &ImageFindBlock,
    metrics: WindowMetrics,
    point: (i64, i64),
    hay_w: i32,
    hay_h: i32,
) -> (i64, i64) {
    let add = |origin_x: i32, origin_y: i32| {
        (i64::from(origin_x) + point.0, i64::from(origin_y) + point.1)
    };
    match block.search_area.as_str() {
        "TargetWindow" => {
            if looks_like_client(
                &metrics.frame,
                metrics.client_width,
                metrics.client_height,
                hay_w,
                hay_h,
            ) {
                if let Some((x, y)) = metrics.client_origin {
                    return add(x, y);
                }
            }
            if metrics.frame.width > 0 && metrics.frame.height > 0 {
                return add(metrics.frame.x, metrics.frame.y);
            }
        }
        "CustomRegion" => return add(metrics.custom_origin.0, metrics.custom_origin.1),
        "FullScreen" => return add(metrics.virtual_origin.0, metrics.virtual_origin.1),
        _ => {}
    }
    point
}

fn looks_like_client(
    frame: &TargetFrame,
    client_w: i32,
    client_h: i32,
    hay_w: i32,
    hay_h: i32,
) -> bool {
    if client_w <= 0 || client_h <= 0 || hay_w <= 0 || hay_h <= 0 {
        return false;
    }
    let near = |left: i32, right: i32| (left - right).abs() <= 2;
    let client_sized = near(hay_w, client_w) && near(hay_h, client_h);
    let frame_sized = frame.width > 0
        && frame.height > 0
        && near(hay_w, frame.width)
        && near(hay_h, frame.height);
    client_sized && !frame_sized
}

fn roi_correction_active(block: &ImageFindBlock, ctx: &RunContext) -> bool {
    ctx.remember_positions_eligible && (ctx.feature_roi_correction || block.roi_correction)
}

fn expand_percent_for(block: &ImageFindBlock, ctx: &RunContext) -> i64 {
    if ctx.feature_roi_correction {
        ctx.feature_roi_expand_percent
    } else {
        block.roi_correction_expand_percent
    }
}

fn snap_expand_percent(percent: i64) -> i64 {
    let percent = percent.clamp(50, 300);
    ((percent + 2) / 5) * 5
}

/// Centered expansion. Does not clamp to the window; `resolve_percent` does
/// that when the next loop turns the percent back into pixels.
fn expand_window_percent(region: WindowPercent, expand_percent: i64) -> WindowPercent {
    if region.width <= 0.0 || region.height <= 0.0 {
        return region;
    }
    let ratio = snap_expand_percent(expand_percent) as f64 / 100.0;
    let mut width = region.width * ratio;
    let mut height = region.height * ratio;
    if width < region.width + 0.01 {
        width = region.width + 0.01;
    }
    if height < region.height + 0.01 {
        height = region.height + 0.01;
    }
    let center_x = region.x + region.width / 2.0;
    let center_y = region.y + region.height / 2.0;
    WindowPercent {
        x: center_x - width / 2.0,
        y: center_y - height / 2.0,
        width,
        height,
    }
}

fn record_roi_correction(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    selected: &SelectedMatch,
    view_offset: (i32, i32),
) {
    if ctx.loop_number != 1 || !roi_correction_active(block, ctx) || ctx.active_block < 0 {
        return;
    }
    let Some(&(x, y, width, height)) = selected.rects.first() else {
        return;
    };
    let x = x + view_offset.0;
    let y = y + view_offset.1;
    if width <= 0 || height <= 0 {
        return;
    }
    let Some(frame) = ctx.target_frame else {
        return;
    };
    if frame.width <= 0 || frame.height <= 0 {
        return;
    }
    let percent = WindowPercent {
        x: f64::from(x) * 100.0 / f64::from(frame.width),
        y: f64::from(y) * 100.0 / f64::from(frame.height),
        width: f64::from(width) * 100.0 / f64::from(frame.width),
        height: f64::from(height) * 100.0 / f64::from(frame.height),
    };
    if percent.width <= 0.0 || percent.height <= 0.0 {
        return;
    }
    ctx.set_corrected_roi(
        ctx.active_block,
        expand_window_percent(percent, expand_percent_for(block, ctx)),
    );
}

/// Loop 2+ searches only the stored window-percent rectangle. The crop is
/// pasted back onto a blank copy of the full frame so match coordinates stay
/// in the original image. `None` means the stored rectangle cannot be used,
/// matching an empty custom-region capture.
fn corrected_origin(block: &ImageFindBlock, ctx: &RunContext) -> Option<(i32, i32, i32, i32)> {
    if ctx.loop_number < 2 || !roi_correction_active(block, ctx) {
        return None;
    }
    let percent = ctx.corrected_roi(ctx.active_block)?;
    let frame = ctx.target_frame?;
    let stored = RememberedHit {
        x: percent.x,
        y: percent.y,
        width: percent.width,
        height: percent.height,
        confidence: 0.0,
        template_path: String::new(),
    };
    let (screen_x, screen_y, width, height) = resolve_percent(frame, &stored)?;
    if width < 2 || height < 2 {
        return Some((i32::MIN, 0, 0, 0));
    }
    Some((screen_x - frame.x, screen_y - frame.y, width, height))
}

struct CropBox {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    physical: (i32, i32),
}

/// `Some` is the list of search rectangles. `None` means search the captured
/// image, including ROI correction. A custom or percent area that was requested
/// but resolves below 2 pixels is an empty capture: `Some` of an empty list,
/// which does not fall back to the whole image.
fn usable_crops(block: &ImageFindBlock, ctx: &RunContext) -> Option<Vec<CropBox>> {
    if corrected_origin(block, ctx).is_some() {
        return None;
    }
    let mut requested = false;
    let mut percents = Vec::new();
    if block.search_area == "ScreenPercent" {
        if block.percent_region.width > 0.0 && block.percent_region.height > 0.0 {
            requested = true;
            percents.push((
                block.percent_region.x,
                block.percent_region.y,
                block.percent_region.width,
                block.percent_region.height,
            ));
        }
    } else {
        for region in &block.custom_regions {
            if region.width > 0.0 && region.height > 0.0 {
                requested = true;
                percents.push((region.x, region.y, region.width, region.height));
            }
        }
    }
    if !requested {
        return None;
    }
    let Some(frame) = ctx.target_frame else {
        return Some(Vec::new());
    };
    let mut crops = Vec::new();
    for (x, y, width, height) in percents {
        let hit = RememberedHit {
            x,
            y,
            width,
            height,
            confidence: 0.0,
            template_path: String::new(),
        };
        let Some((physical_x, physical_y, resolved_width, resolved_height)) =
            resolve_percent(frame, &hit)
        else {
            continue;
        };
        if resolved_width < 2 || resolved_height < 2 {
            continue;
        }
        crops.push(CropBox {
            x: physical_x - frame.x,
            y: physical_y - frame.y,
            width: resolved_width,
            height: resolved_height,
            physical: (physical_x, physical_y),
        });
    }
    Some(crops)
}

fn search_gray(image: &GrayImage, block: &ImageFindBlock, ctx: &RunContext) -> Option<GrayImage> {
    let Some((x, y, width, height)) = corrected_origin(block, ctx) else {
        return Some(image.clone());
    };
    if x == i32::MIN {
        return None;
    }
    let crop = crop_gray(image, x, y, width, height)?;
    if is_mostly_black(&crop) {
        return None;
    }
    let mut canvas = GrayImage::filled(image.width, image.height, 0).ok()?;
    canvas.paste(&crop, x.max(0), y.max(0));
    Some(canvas)
}

fn search_color(image: &BgrImage, block: &ImageFindBlock, ctx: &RunContext) -> Option<BgrImage> {
    let Some((x, y, width, height)) = corrected_origin(block, ctx) else {
        return Some(image.clone());
    };
    if x == i32::MIN {
        return None;
    }
    let crop = crop_bgr(image, x, y, width, height)?;
    if is_mostly_black_bgr(&crop) {
        return None;
    }
    let mut canvas = BgrImage::filled(image.width, image.height, 0, 0, 0).ok()?;
    canvas.paste(&crop, x.max(0), y.max(0));
    Some(canvas)
}

fn crop_gray(image: &GrayImage, x: i32, y: i32, width: i32, height: i32) -> Option<GrayImage> {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + width).min(image.width);
    let y1 = (y + height).min(image.height);
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return None;
    }
    let mut pixels = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for row in y0..y1 {
        let start = (row * image.width + x0) as usize;
        let end = (row * image.width + x1) as usize;
        pixels.extend_from_slice(&image.pixels[start..end]);
    }
    GrayImage::new(x1 - x0, y1 - y0, pixels).ok()
}

fn crop_bgr(image: &BgrImage, x: i32, y: i32, width: i32, height: i32) -> Option<BgrImage> {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + width).min(image.width);
    let y1 = (y + height).min(image.height);
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return None;
    }
    let mut pixels = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 3) as usize);
    for row in y0..y1 {
        let start = ((row * image.width + x0) * 3) as usize;
        let end = ((row * image.width + x1) * 3) as usize;
        pixels.extend_from_slice(&image.pixels[start..end]);
    }
    BgrImage::new(x1 - x0, y1 - y0, pixels).ok()
}

fn remember_gray(
    haystack: &GrayImage,
    templates: &[GrayImage],
    block: &ImageFindBlock,
    per_template: &[MatchOptions],
    selected: &SelectedMatch,
    ctx: &mut RunContext,
    view_offset: (i32, i32),
) {
    if !can_store_positions(block, ctx) {
        return;
    }
    let Some(frame) = ctx.target_frame else {
        return;
    };
    let mut hits = Vec::new();
    for index in &selected.template_indexes {
        let Some(template) = templates.get(*index) else {
            continue;
        };
        let Some(options) = per_template.get(*index) else {
            continue;
        };
        let Ok(found) = find_all(haystack, template, options) else {
            continue;
        };
        let path = block.templates.get(*index).cloned().unwrap_or_default();
        for hit in found {
            if let Some(stored) = percent_hit(frame, &hit, &path, view_offset) {
                push_unique(&mut hits, stored);
            }
        }
    }
    commit_remembered(ctx, hits);
}

fn remember_color(
    haystack: &BgrImage,
    templates: &[BgrImage],
    block: &ImageFindBlock,
    per_template: &[MatchOptions],
    selected: &SelectedMatch,
    ctx: &mut RunContext,
    view_offset: (i32, i32),
) {
    if !can_store_positions(block, ctx) {
        return;
    }
    let Some(frame) = ctx.target_frame else {
        return;
    };
    let mut hits = Vec::new();
    for index in &selected.template_indexes {
        let Some(template) = templates.get(*index) else {
            continue;
        };
        let Some(options) = per_template.get(*index) else {
            continue;
        };
        let Ok(mut found) = find_all_bgr(haystack, template, options) else {
            continue;
        };
        let rules = color_rules(
            &block.template_color_mode,
            is_effectively_grayscale(template),
        );
        let mut peak = MatchHit::default();
        apply_color_filter(haystack, &mut peak, &mut found, &rules);
        let path = block.templates.get(*index).cloned().unwrap_or_default();
        for hit in found {
            if let Some(stored) = percent_hit(frame, &hit, &path, view_offset) {
                push_unique(&mut hits, stored);
            }
        }
    }
    commit_remembered(ctx, hits);
}

fn percent_hit(
    frame: TargetFrame,
    hit: &MatchHit,
    path: &str,
    view_offset: (i32, i32),
) -> Option<RememberedHit> {
    if !hit.found || hit.width <= 0 || hit.height <= 0 || frame.width <= 0 || frame.height <= 0 {
        return None;
    }
    let stored = RememberedHit {
        x: f64::from(hit.x + view_offset.0) * 100.0 / f64::from(frame.width),
        y: f64::from(hit.y + view_offset.1) * 100.0 / f64::from(frame.height),
        width: f64::from(hit.width) * 100.0 / f64::from(frame.width),
        height: f64::from(hit.height) * 100.0 / f64::from(frame.height),
        confidence: hit.confidence,
        template_path: path.to_string(),
    };
    (stored.width > 0.0 && stored.height > 0.0).then_some(stored)
}

fn push_unique(hits: &mut Vec<RememberedHit>, candidate: RememberedHit) {
    let near = |left: f64, right: f64| (left - right).abs() < 0.05;
    if hits.iter().any(|existing| {
        near(existing.x, candidate.x)
            && near(existing.y, candidate.y)
            && near(existing.width, candidate.width)
            && near(existing.height, candidate.height)
    }) {
        return;
    }
    hits.push(candidate);
}

fn commit_remembered(ctx: &mut RunContext, mut hits: Vec<RememberedHit>) {
    if hits.is_empty() {
        return;
    }
    hits.sort_by(|left, right| {
        left.y
            .total_cmp(&right.y)
            .then_with(|| left.x.total_cmp(&right.x))
    });
    let count = hits.len();
    ctx.set_remembered(ctx.active_block, hits);
    ctx.log(format!("첫 루프 위치 {count}개 기억"));
}

fn resolve_percent(frame: TargetFrame, hit: &RememberedHit) -> Option<(i32, i32, i32, i32)> {
    if frame.width <= 0 || frame.height <= 0 {
        return None;
    }
    let x = hit.x.clamp(0.0, 100.0);
    let y = hit.y.clamp(0.0, 100.0);
    let width = hit.width.clamp(0.01, (100.0 - x).max(0.0));
    let height = hit.height.clamp(0.01, (100.0 - y).max(0.0));
    let origin_x = frame.x + (f64::from(frame.width) * x / 100.0).round() as i32;
    let origin_y = frame.y + (f64::from(frame.height) * y / 100.0).round() as i32;
    let resolved_width = (f64::from(frame.width) * width / 100.0).round() as i32;
    let resolved_height = (f64::from(frame.height) * height / 100.0).round() as i32;
    Some((
        origin_x,
        origin_y,
        resolved_width.max(1),
        resolved_height.max(1),
    ))
}

fn try_select(
    haystack: &GrayImage,
    template: &GrayImage,
    options: &MatchOptions,
    ctx: &mut RunContext,
) -> Result<Attempt, pipbong_vision::VisionError> {
    let peak = find_peak(haystack, template, options)?;
    if !peak.found || !meets_threshold(peak.confidence, options.threshold) {
        return Ok(Attempt {
            peak,
            selected: None,
        });
    }
    // Nothing has been used yet, so the strongest peak wins. The top-left
    // list is only consulted after a later search has to avoid that peak.
    if !ctx.has_consumed_matches() {
        return Ok(Attempt {
            peak,
            selected: Some((peak, Vec::new())),
        });
    }
    let all = find_all(haystack, template, options)?;
    if all.is_empty() {
        return Ok(Attempt {
            peak,
            selected: None,
        });
    }
    let enforce_skip = count_distinct(&all) > 1;
    let chosen = all.iter().copied().find(|hit| {
        hit.found
            && (!enforce_skip || !ctx.match_region_consumed(hit.x, hit.y, hit.width, hit.height))
    });
    if let Some(hit) = chosen {
        return Ok(Attempt {
            peak,
            selected: Some((hit, all)),
        });
    }
    ctx.log("같은 위치는 이미 사용함 — 다른 곳을 찾는 중");
    Ok(Attempt {
        peak,
        selected: None,
    })
}

fn scan_color(
    haystack: &BgrImage,
    templates: &[BgrImage],
    block: &ImageFindBlock,
    per_template: &[MatchOptions],
    require_all: bool,
    ctx: &mut RunContext,
) -> Result<Scan, pipbong_vision::VisionError> {
    let mut hits = Vec::new();
    let mut miss = None;
    for (index, template) in templates.iter().enumerate() {
        let Some(options) = per_template.get(index) else {
            continue;
        };
        let attempt = try_select_color(haystack, template, block, options, ctx)?;
        if let Some(selected) = attempt.selected {
            hits.push((index, selected.0, selected.1));
            if !require_all {
                break;
            }
        } else {
            note_miss(&mut miss, &attempt.peak);
        }
    }
    if hits.is_empty() || (require_all && hits.len() != templates.len()) {
        return Ok(Scan {
            selected: None,
            miss,
        });
    }
    let (index, peak, all) = &hits[0];
    let mut message = format!(
        "화면에서 찾음 · 일치도 {:.2} · ({},{}) [{}]",
        peak.confidence,
        peak.center_x,
        peak.center_y,
        template_file_name(block, *index)
    );
    message.push_str(&rank_suffix(peak, all));
    if require_all && templates.len() > 1 {
        message.push_str(&format!(" (모두 {}개", templates.len()));
        for (_, hit, _) in &hits {
            message.push_str(&format!(", {}", hit.confidence));
        }
        message.push(')');
    }
    Ok(Scan {
        selected: Some(SelectedMatch {
            message,
            confidence: peak.confidence,
            point: (i64::from(peak.center_x), i64::from(peak.center_y)),
            rects: hits
                .iter()
                .map(|(_, hit, _)| (hit.x, hit.y, hit.width, hit.height))
                .collect(),
            template_indexes: hits.iter().map(|(index, _, _)| *index).collect(),
        }),
        miss,
    })
}

struct ColorRules {
    use_bgr: bool,
    require_gray: bool,
    require_color: bool,
}

fn color_rules(mode: &str, template_is_gray: bool) -> ColorRules {
    let grayscale_mode = mode == "Grayscale";
    let color_mode = mode == "Color";
    ColorRules {
        use_bgr: !template_is_gray && !grayscale_mode,
        require_gray: if grayscale_mode {
            true
        } else if color_mode {
            false
        } else {
            template_is_gray
        },
        require_color: !template_is_gray && !grayscale_mode,
    }
}

fn passes_color(haystack: &BgrImage, hit: &MatchHit, rules: &ColorRules) -> bool {
    if !hit.found || haystack.pixels.is_empty() {
        return false;
    }
    let gray_region = region_is_grayscale(haystack, hit);
    if rules.require_gray && !gray_region {
        return false;
    }
    if rules.require_color && gray_region {
        return false;
    }
    true
}

fn apply_color_filter(
    haystack: &BgrImage,
    peak: &mut MatchHit,
    matches: &mut Vec<MatchHit>,
    rules: &ColorRules,
) {
    if rules.require_gray {
        matches.retain(|hit| region_is_grayscale(haystack, hit));
        if matches.is_empty() {
            if peak.found && !region_is_grayscale(haystack, peak) {
                *peak = MatchHit::default();
            }
        } else if let Some(best) = best_color_match(matches) {
            *peak = best;
        }
    }
    if rules.require_color {
        matches.retain(|hit| !region_is_grayscale(haystack, hit));
        if matches.is_empty() {
            if peak.found && region_is_grayscale(haystack, peak) {
                *peak = MatchHit::default();
            }
        } else if let Some(best) = best_color_match(matches) {
            *peak = best;
        }
    }
}

fn best_color_match(matches: &[MatchHit]) -> Option<MatchHit> {
    let mut best: Option<MatchHit> = None;
    for hit in matches.iter().filter(|hit| hit.found) {
        let replace = match best {
            Some(current) => hit.confidence > current.confidence,
            None => true,
        };
        if replace {
            best = Some(*hit);
        }
    }
    best
}

fn try_select_color(
    haystack: &BgrImage,
    template: &BgrImage,
    block: &ImageFindBlock,
    options: &MatchOptions,
    ctx: &mut RunContext,
) -> Result<Attempt, pipbong_vision::VisionError> {
    let rules = color_rules(
        &block.template_color_mode,
        is_effectively_grayscale(template),
    );
    let mut peak = if rules.use_bgr {
        find_peak_bgr(haystack, template, options)?
    } else {
        find_peak(&to_gray(haystack)?, &to_gray(template)?, options)?
    };
    if !peak.found || !meets_threshold(peak.confidence, options.threshold) {
        return Ok(Attempt {
            peak,
            selected: None,
        });
    }
    if !ctx.has_consumed_matches() {
        if !passes_color(haystack, &peak, &rules) {
            return Ok(Attempt {
                peak,
                selected: None,
            });
        }
        return Ok(Attempt {
            peak,
            selected: Some((peak, Vec::new())),
        });
    }
    let mut all = if rules.use_bgr {
        find_all_bgr(haystack, template, options)?
    } else {
        find_all(&to_gray(haystack)?, &to_gray(template)?, options)?
    };
    apply_color_filter(haystack, &mut peak, &mut all, &rules);
    if all.is_empty() {
        return Ok(Attempt {
            peak,
            selected: None,
        });
    }
    let enforce_skip = count_distinct(&all) > 1;
    let chosen = all.iter().copied().find(|hit| {
        hit.found
            && (!enforce_skip || !ctx.match_region_consumed(hit.x, hit.y, hit.width, hit.height))
    });
    if let Some(hit) = chosen {
        return Ok(Attempt {
            peak,
            selected: Some((hit, all)),
        });
    }
    ctx.log("같은 위치는 이미 사용함 — 다른 곳을 찾는 중");
    Ok(Attempt {
        peak,
        selected: None,
    })
}

fn note_miss(best: &mut Option<MatchHit>, peak: &MatchHit) {
    if !peak.found {
        return;
    }
    let replace = match best {
        Some(current) => !current.found || peak.confidence > current.confidence,
        None => true,
    };
    if replace {
        *best = Some(*peak);
    }
}

fn count_distinct(matches: &[MatchHit]) -> usize {
    let mut kept = Vec::new();
    for hit in matches.iter().filter(|hit| hit.found) {
        let rect = (hit.x, hit.y, hit.width, hit.height);
        if kept.iter().any(|prior| regions_overlap(rect, *prior)) {
            continue;
        }
        kept.push(rect);
    }
    kept.len()
}

fn rank_suffix(hit: &MatchHit, all: &[MatchHit]) -> String {
    let mut index = 0i32;
    let mut count = 0i32;
    for candidate in all.iter().filter(|candidate| candidate.found) {
        count += 1;
        if candidate.x == hit.x
            && candidate.y == hit.y
            && candidate.width == hit.width
            && candidate.height == hit.height
        {
            index = count;
        }
    }
    if count <= 1 {
        return String::new();
    }
    format!(" [{index}/{count}]")
}

fn effective_max_misses(block: &ImageFindBlock, configured: i64, monitor: bool) -> i64 {
    if monitor {
        return 0;
    }
    let mut max_misses = configured.max(0);
    if block.return_to_previous {
        max_misses = max_misses.max(block.return_to_previous_miss_limit.max(1));
    }
    if max_misses <= 0 && block.retry_after_next {
        max_misses = 1;
    }
    max_misses
}

fn miss_limit_reached(max_misses: i64, misses: &mut i64) -> bool {
    if max_misses <= 0 {
        return false;
    }
    *misses += 1;
    *misses >= max_misses
}

fn is_mostly_black_bgr(image: &BgrImage) -> bool {
    if image.width <= 0 || image.height <= 0 || image.pixels.is_empty() {
        return true;
    }
    let step = 1.max(image.width.min(image.height) / 64);
    let mut sum = 0.0;
    let mut count = 0i32;
    let mut y = 0;
    while y < image.height {
        let mut x = 0;
        while x < image.width {
            let index = ((y * image.width + x) * 3) as usize;
            if let (Some(b), Some(g), Some(r)) = (
                image.pixels.get(index),
                image.pixels.get(index + 1),
                image.pixels.get(index + 2),
            ) {
                sum += f64::from((u16::from(*b) + u16::from(*g) + u16::from(*r)) / 3);
                count += 1;
            }
            x += step;
        }
        y += step;
    }
    count == 0 || sum / f64::from(count) < 8.0
}

fn is_mostly_black(image: &GrayImage) -> bool {
    if image.width <= 0 || image.height <= 0 || image.pixels.is_empty() {
        return true;
    }
    let step = 1.max(image.width.min(image.height) / 64);
    let mut sum = 0.0;
    let mut count = 0i32;
    let mut y = 0;
    while y < image.height {
        let mut x = 0;
        while x < image.width {
            let index = (y * image.width + x) as usize;
            if let Some(pixel) = image.pixels.get(index) {
                sum += f64::from(*pixel);
                count += 1;
            }
            x += step;
        }
        y += step;
    }
    count == 0 || sum / f64::from(count) < 8.0
}

fn template_file_name(block: &ImageFindBlock, index: usize) -> String {
    block
        .templates
        .get(index)
        .map(|path| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path)
                .to_string()
        })
        .unwrap_or_default()
}

/// Trigger action reuses the monitor match once. The flag is consumed only when
/// it names the block now running. No last match falls through to a real search.
fn primed_match(ctx: &mut RunContext) -> Option<FindResult> {
    if ctx.image_find_primed_block < 0 || ctx.image_find_primed_block != ctx.active_block {
        return None;
    }
    ctx.image_find_primed_block = -1;
    if !ctx.has_last_match {
        ctx.log("트리거 매칭 재시도");
        return None;
    }
    ctx.events.push(RunEvent::Progress {
        index: ctx.active_block,
        kind: ProgressKind::ImageFindSuccess,
    });
    Some(FindResult {
        matched: true,
        message: "트리거 조건 충족".into(),
        detection_failed: false,
        confidence: ctx.last_match_confidence,
        threshold: ctx.last_match_threshold,
        point: Some(ctx.last_match),
        screen_point: ctx.has_screen_point.then_some(ctx.screen_point),
        poll_attempts: -1,
        match_duration_ms: -1,
    })
}

fn plain_find_failure(message: impl Into<String>, threshold: f64) -> FindResult {
    FindResult {
        matched: false,
        message: message.into(),
        detection_failed: false,
        confidence: 0.0,
        threshold,
        point: None,
        screen_point: None,
        poll_attempts: -1,
        match_duration_ms: -1,
    }
}

fn overlay_hide_failure(threshold: f64, polls: i64, match_work_ms: i64) -> FindResult {
    FindResult {
        matched: false,
        message: "포인터 표시를 숨기지 못해 화면 감지를 중단했어요. 잠시 후 다시 실행해 주세요."
            .into(),
        detection_failed: false,
        confidence: 0.0,
        threshold,
        point: None,
        screen_point: None,
        poll_attempts: polls,
        match_duration_ms: match_work_ms,
    }
}

fn stopped_find(threshold: f64, polls: i64, match_work_ms: i64) -> FindResult {
    FindResult {
        matched: false,
        message: "사용자가 중지함".into(),
        detection_failed: false,
        confidence: 0.0,
        threshold,
        point: None,
        screen_point: None,
        poll_attempts: polls,
        match_duration_ms: match_work_ms,
    }
}

fn await_capture_window<P: Platform>(
    block: &ImageFindBlock,
    ctx: &mut RunContext,
    platform: &mut P,
    monitor: bool,
) -> bool {
    loop {
        if !platform.scoped_target_poll_allowed(ctx) {
            if !sleep_unless_stopped(platform, ctx, block.poll_interval_ms) {
                return false;
            }
            continue;
        }
        if monitor && !platform.trigger_monitor_capture_allowed(ctx) {
            if !sleep_unless_stopped(platform, ctx, block.poll_interval_ms) {
                return false;
            }
            continue;
        }
        return true;
    }
}

fn sleep_unless_stopped<P: Platform>(
    platform: &mut P,
    ctx: &mut RunContext,
    delay_ms: i64,
) -> bool {
    let mut remaining = delay_ms.max(0);
    while remaining > 0 {
        if ctx.stop || !wait_while_paused(ctx, platform) {
            return false;
        }
        let step = remaining.min(10);
        platform.sleep_ms(step, ctx);
        remaining -= step;
    }
    !ctx.stop
}
