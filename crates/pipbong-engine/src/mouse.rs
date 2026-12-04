//! `SendInput` mouse packets for one click, matching `InputSimulator::clickAt`.
//! The cursor is placed with `SetCursorPos`, not an absolute mouse event.
//! A button-up does not place the cursor. A wheel does, even on release.
//! A screen tap is a separate down and up. A cursor tap sends both in one call.
//! A successful cursor placement waits 16 ms. A screen tap holds 12 ms, then
//! waits 8 ms before the next tap. A cursor tap waits 1 ms, and a wheel waits 10 ms.
//! A point already within 2 px is not placed again. These waits are not workflow sleeps.

use crate::platform::ClickKind;

pub const MOUSE_LEFT_DOWN: u32 = 0x0002;
pub const MOUSE_LEFT_UP: u32 = 0x0004;
pub const MOUSE_RIGHT_DOWN: u32 = 0x0008;
pub const MOUSE_RIGHT_UP: u32 = 0x0010;
pub const MOUSE_MIDDLE_DOWN: u32 = 0x0020;
pub const MOUSE_MIDDLE_UP: u32 = 0x0040;
pub const MOUSE_X_DOWN: u32 = 0x0080;
pub const MOUSE_X_UP: u32 = 0x0100;
pub const MOUSE_WHEEL: u32 = 0x0800;
pub const XBUTTON1: i32 = 1;
pub const XBUTTON2: i32 = 2;
pub const WHEEL_DELTA: i32 = 120;
pub const CURSOR_SETTLE_MS: u32 = 16;
pub const TAP_HOLD_MS: u32 = 12;
pub const MULTI_CLICK_GAP_MS: u32 = 8;
pub const CURSOR_MULTI_CLICK_GAP_MS: u32 = 1;
pub const WHEEL_REPEAT_GAP_MS: u32 = 10;
pub const CURSOR_TOLERANCE_PX: i64 = 2;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const MK_LBUTTON: u32 = 0x0001;
pub const MK_RBUTTON: u32 = 0x0002;
pub const MK_SHIFT: u32 = 0x0004;
pub const MK_CONTROL: u32 = 0x0008;
pub const MK_MBUTTON: u32 = 0x0010;

/// Down message, up message, and the key-state bit for a standard client button.
pub fn standard_client_button(button: &str) -> Option<(u32, u32, u32)> {
    match button {
        "Left" => Some((WM_LBUTTONDOWN, WM_LBUTTONUP, MK_LBUTTON)),
        "Right" => Some((WM_RBUTTONDOWN, WM_RBUTTONUP, MK_RBUTTON)),
        "Middle" => Some((WM_MBUTTONDOWN, WM_MBUTTONUP, MK_MBUTTON)),
        _ => None,
    }
}

/// One `INPUT_MOUSE` record. `batch` groups records that share one `SendInput` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseInput {
    pub flags: u32,
    pub data: i32,
    pub batch: u32,
}

/// Packets for one already-split click. Each inner list is one `SendInput` call.
pub fn mouse_send_groups(kind: ClickKind, button: &str, action: &str) -> Vec<Vec<(u32, i32)>> {
    if kind == ClickKind::Move || action == "MoveOnly" {
        return Vec::new();
    }
    if let Some(delta) = wheel_delta(button) {
        return vec![vec![(MOUSE_WHEEL, delta)]];
    }
    let Some((down, up, data)) = button_edges(button) else {
        return Vec::new();
    };
    match action {
        "Down" => vec![vec![(down, data)]],
        "Up" => vec![vec![(up, data)]],
        _ if kind == ClickKind::CursorClick => vec![vec![(down, data), (up, data)]],
        _ => vec![vec![(down, data)], vec![(up, data)]],
    }
}

/// A screen click places the cursor once before its button events.
/// Release skips that placement, except a wheel, which still places it.
pub fn places_screen_cursor(button: &str, action: &str) -> bool {
    if wheel_delta(button).is_some() {
        return action != "MoveOnly";
    }
    button_edges(button).is_some() && action != "Up" && action != "MoveOnly"
}

/// Milliseconds between the down and up of one screen tap. A cursor tap has none.
pub fn screen_tap_hold_ms(kind: ClickKind, button: &str, action: &str) -> Option<u32> {
    if kind != ClickKind::Click || !is_tap(action) || button_edges(button).is_none() {
        return None;
    }
    Some(TAP_HOLD_MS)
}

/// Milliseconds before another repeat of the same click. The last repeat has none.
pub fn repeat_gap_ms(kind: ClickKind, button: &str, action: &str) -> Option<u32> {
    if wheel_delta(button).is_some() {
        return Some(WHEEL_REPEAT_GAP_MS);
    }
    if !is_tap(action) || button_edges(button).is_none() {
        return None;
    }
    match kind {
        ClickKind::CursorClick => Some(CURSOR_MULTI_CLICK_GAP_MS),
        ClickKind::Click => Some(MULTI_CLICK_GAP_MS),
        ClickKind::Move => None,
    }
}

fn is_tap(action: &str) -> bool {
    action != "Down" && action != "Up" && action != "MoveOnly"
}

fn wheel_delta(button: &str) -> Option<i32> {
    match button {
        "WheelUp" => Some(WHEEL_DELTA),
        "WheelDown" => Some(-WHEEL_DELTA),
        _ => None,
    }
}

fn button_edges(button: &str) -> Option<(u32, u32, i32)> {
    match button {
        "Left" => Some((MOUSE_LEFT_DOWN, MOUSE_LEFT_UP, 0)),
        "Right" => Some((MOUSE_RIGHT_DOWN, MOUSE_RIGHT_UP, 0)),
        "Middle" => Some((MOUSE_MIDDLE_DOWN, MOUSE_MIDDLE_UP, 0)),
        "Back" => Some((MOUSE_X_DOWN, MOUSE_X_UP, XBUTTON1)),
        "Forward" => Some((MOUSE_X_DOWN, MOUSE_X_UP, XBUTTON2)),
        _ => None,
    }
}
