use pipbong_model::{Block, ClickBlock, ImageFindBlock, KeyPressBlock, TextBlock, WaitBlock};

use crate::context::RunContext;
use crate::platform::{ClickCommand, ClickKind, Platform, TextUnit};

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
        platform.send_text_unit(unit, ctx);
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
    if parts.is_empty() {
        return "수정키".into();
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
    platform.send_key(block, ctx);
    BlockOutcome::plain(true, key_summary(block))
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
    let (mut x, mut y) = if block.target == "LastMatch" {
        let (mx, my) = ctx.last_match;
        if block.last_match_relative_offset {
            (mx + block.x, my + block.y)
        } else {
            (mx, my)
        }
    } else {
        (block.x, block.y)
    };
    if block.action == "MoveOnly" {
        platform.click(click_command(ClickKind::Move, x, y, block), ctx);
        return BlockOutcome::plain(true, format!("커서만 이동 · ({x},{y})"));
    }
    if block.target == "CurrentPosition" {
        platform.click(click_command(ClickKind::CursorClick, 0, 0, block), ctx);
        maybe_pointer(ctx, None);
        return BlockOutcome::plain(true, format!("{action_name} · 현재 위치"));
    }
    if block.target == "LastMatch" && ctx.has_screen_point {
        x = ctx.screen_point.0;
        y = ctx.screen_point.1;
        if block.last_match_relative_offset {
            x += block.x;
            y += block.y;
        }
    }
    platform.click(click_command(ClickKind::Click, x, y, block), ctx);
    if block.use_client_coordinates {
        maybe_pointer(ctx, Some((x, y)));
    }
    BlockOutcome::plain(true, format!("{action_name} · ({x},{y})"))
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
    let found = platform.find(block, ctx);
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
