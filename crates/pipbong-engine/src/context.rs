use std::collections::{HashMap, HashSet};

use crate::keyboard::{keyboard_input, KeyboardInput};
use crate::mouse::{
    mouse_send_groups, screen_tap_hold_ms, MouseInput, CURSOR_SETTLE_MS, CURSOR_TOLERANCE_PX,
};
use crate::platform::{
    ClickCommand, ClickKind, ClientButton, KeyCommand, KeyEdge, ModifierDown, MouseMove, TextUnit,
    UnicodeStroke,
};

pub const MAX_NESTING_DEPTH: i64 = 8;
pub const SYNTHETIC_SUPPRESS_MS: i64 = 300;

fn mouse_virtual_key(button: &str) -> i64 {
    match button {
        "Left" => 0x01,
        "Right" => 0x02,
        "Middle" => 0x04,
        "Back" => 0x05,
        "Forward" => 0x06,
        _ => 0,
    }
}

fn button_for_mouse_vk(virtual_key: i64) -> Option<&'static str> {
    match virtual_key {
        0x01 => Some("Left"),
        0x02 => Some("Right"),
        0x04 => Some("Middle"),
        0x05 => Some("Back"),
        0x06 => Some("Forward"),
        _ => None,
    }
}

fn normalize_modifier_vk(virtual_key: i64) -> i64 {
    match virtual_key {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        other => other,
    }
}

fn modifier_held_at_session_start(virtual_key: i64, start: ModifierDown) -> bool {
    match virtual_key {
        0x10 => start.shift,
        0x11 => start.ctrl,
        0x12 => start.alt,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressKind {
    ImageFindMiss,
    ImageFindSuccess,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    Started {
        index: i64,
        summary: String,
    },
    Finished {
        index: i64,
        success: bool,
        message: String,
        duration_ms: i64,
        match_duration_ms: i64,
        poll_attempts: i64,
    },
    Progress {
        index: i64,
        kind: ProgressKind,
    },
    Attempt {
        index: i64,
        attempt: i64,
        threshold: f64,
        confidence: f64,
        matched: bool,
    },
    Match {
        index: i64,
        threshold: f64,
        confidence: f64,
        matched: bool,
        point: Option<(i64, i64)>,
    },
    FailureHandling {
        index: i64,
        return_count: i64,
        retry_count: i64,
    },
    ReturnToPrevious {
        source: i64,
        target: i64,
    },
    Pointer {
        x: i64,
        y: i64,
    },
    Log(String),
}

#[derive(Debug, Clone)]
pub struct RunContext {
    pub stop: bool,
    pub paused: bool,
    /// Low bit is the pause flag. Every change adds 2 so an older lease cannot resume.
    pub pause_state: u64,
    /// Called after each untracked release, once the pause bit is already published.
    pub release_hook: Option<fn(&mut RunContext)>,
    pub nesting_depth: i64,
    pub detection_failed: bool,
    pub has_last_match: bool,
    pub last_match: (i64, i64),
    pub last_match_confidence: f64,
    pub last_match_threshold: f64,
    pub has_screen_point: bool,
    pub screen_point: (i64, i64),
    pub has_attempt: bool,
    pub has_attempt_point: bool,
    pub attempt_point: (i64, i64),
    pub attempt_confidence: f64,
    pub attempt_threshold: f64,
    pub max_miss_attempts: i64,
    pub poll_attempt: i64,
    pub trigger_monitor_block: i64,
    /// Monitor block index whose last match the trigger action reuses. `-1` means none.
    pub image_find_primed_block: i64,
    pub active_block: i64,
    /// Workflow loop count for this session. The worker starts at 1 and adds one
    /// before the next `run`, matching `ExecutionContext::runLoopNumber`.
    pub loop_number: i64,
    /// `Feature::roiCorrectionSessionEligible`: infinite repeat, trigger, or a
    /// repeat count of at least two. Hold and a single repeat stay false.
    /// Shared by remembered positions and ROI correction.
    pub remember_positions_eligible: bool,
    /// Feature-wide ROI correction. When true, every ImageFind block corrects
    /// on loop 2+ and uses `feature_roi_expand_percent` instead of its own.
    pub feature_roi_correction: bool,
    pub feature_roi_expand_percent: i64,
    pub target_frame: Option<TargetFrame>,
    /// Client and frame origins used to turn a haystack point into a click.
    /// Absent metrics keep the haystack point, so existing polls stay unchanged.
    pub window_metrics: Option<WindowMetrics>,
    pub pointer_visual: bool,
    pub has_target_window: bool,
    /// Target window for a client-only cursor move. Zero keeps the screen move.
    pub target_hwnd: u64,
    pub events: Vec<RunEvent>,
    pub keys: Vec<KeyCommand>,
    pub key_edges: Vec<KeyEdge>,
    /// Scancode form of each sent edge, including an untracked session release.
    pub keyboard_inputs: Vec<KeyboardInput>,
    /// Button and wheel packets. A shared `batch` is one `SendInput` call.
    pub mouse_inputs: Vec<MouseInput>,
    /// Screen points placed with `SetCursorPos`. A later click within 2 px does not place again.
    pub cursor_points: Vec<(i64, i64)>,
    /// Mouse-input waits in milliseconds. These are not workflow sleeps.
    pub input_pauses: Vec<u32>,
    next_mouse_batch: u32,
    settled_cursor: Option<(i64, i64)>,
    /// Modifiers this run pressed and has not released. User-held keys stay on the platform snapshot.
    pub pipbong_ctrl: bool,
    pub pipbong_alt: bool,
    pub pipbong_shift: bool,
    /// Virtual keys this run sent down and has not sent a tracked up for.
    /// An untracked pulse does not change this set.
    pub synthetic_keys: HashSet<i64>,
    /// Mouse buttons this run sent down and has not sent a tracked up for.
    /// Wheel buttons are never recorded. A session release sends those ups
    /// without tracking them again.
    pub synthetic_buttons: HashSet<String>,
    /// Buttons this run has pressed at least once. A tap removes the hold but
    /// leaves this set until the input session ends.
    pub injected_buttons: HashSet<String>,
    /// Virtual keys this run has pressed at least once. A release leaves the key here.
    pub injected_keys: HashSet<i64>,
    /// Host clock in milliseconds. Tracked presses and releases ignore user input for 300 ms.
    pub now_ms: i64,
    suppress_until: HashMap<i64, i64>,
    input_session_active: bool,
    session_modifiers: ModifierDown,
    pub clicks: Vec<ClickCommand>,
    pub mouse_moves: Vec<MouseMove>,
    /// Client button messages for a current-position tap into a known target window.
    pub client_buttons: Vec<ClientButton>,
    pub text_units: Vec<TextUnit>,
    pub unicode_strokes: Vec<UnicodeStroke>,
    defer_retry: HashSet<i64>,
    return_counts: HashMap<i64, i64>,
    retry_counts: HashMap<i64, i64>,
    consumed_matches: Vec<(i32, i32, i32, i32)>,
    remembered: HashMap<i64, Vec<RememberedHit>>,
    corrected_rois: HashMap<i64, WindowPercent>,
}

/// Window-percent rectangle. ROI correction stores one of these per block and
/// never writes it back to the block.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowPercent {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Target-window frame in physical pixels. Remembered matches are stored as a
/// percentage of this rectangle and resolved again on later loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetFrame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Sizes and origins for `ScreenCapture::haystackTopLeftToPhysical`.
/// `client_origin` is `ClientToScreen(0, 0)`. `None` means that call failed
/// or there is no target window, so the click stays on the screen point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowMetrics {
    pub frame: TargetFrame,
    pub client_width: i32,
    pub client_height: i32,
    pub client_origin: Option<(i32, i32)>,
    pub virtual_origin: (i32, i32),
    pub custom_origin: (i32, i32),
}

#[derive(Debug, Clone)]
pub(crate) struct RememberedHit {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) confidence: f64,
    pub(crate) template_path: String,
}

impl Default for RunContext {
    fn default() -> Self {
        Self {
            stop: false,
            paused: false,
            pause_state: 0,
            release_hook: None,
            nesting_depth: 0,
            detection_failed: false,
            has_last_match: false,
            last_match: (0, 0),
            last_match_confidence: 0.0,
            last_match_threshold: 0.0,
            has_screen_point: false,
            screen_point: (0, 0),
            has_attempt: false,
            has_attempt_point: false,
            attempt_point: (0, 0),
            attempt_confidence: 0.0,
            attempt_threshold: 0.0,
            max_miss_attempts: 0,
            poll_attempt: 0,
            trigger_monitor_block: -1,
            image_find_primed_block: -1,
            active_block: -1,
            loop_number: 1,
            remember_positions_eligible: false,
            feature_roi_correction: false,
            feature_roi_expand_percent: 110,
            target_frame: None,
            window_metrics: None,
            pointer_visual: false,
            has_target_window: false,
            target_hwnd: 0,
            events: Vec::new(),
            keys: Vec::new(),
            key_edges: Vec::new(),
            keyboard_inputs: Vec::new(),
            mouse_inputs: Vec::new(),
            cursor_points: Vec::new(),
            input_pauses: Vec::new(),
            next_mouse_batch: 1,
            settled_cursor: None,
            pipbong_ctrl: false,
            pipbong_alt: false,
            pipbong_shift: false,
            synthetic_keys: HashSet::new(),
            synthetic_buttons: HashSet::new(),
            injected_buttons: HashSet::new(),
            injected_keys: HashSet::new(),
            now_ms: 0,
            suppress_until: HashMap::new(),
            input_session_active: false,
            session_modifiers: ModifierDown::default(),
            clicks: Vec::new(),
            mouse_moves: Vec::new(),
            client_buttons: Vec::new(),
            text_units: Vec::new(),
            unicode_strokes: Vec::new(),
            defer_retry: HashSet::new(),
            return_counts: HashMap::new(),
            retry_counts: HashMap::new(),
            consumed_matches: Vec::new(),
            remembered: HashMap::new(),
            corrected_rois: HashMap::new(),
        }
    }
}

impl RunContext {
    pub fn request_stop(&mut self) {
        self.stop = true;
    }

    pub fn should_stop(&self) -> bool {
        self.stop
    }

    /// Clear the stop flag. `reset_pause` also clears pause; a worker restart passes false
    /// so a manual or trigger pause survives. A primed trigger match is left in place.
    pub fn reset_stop(&mut self, reset_pause: bool) {
        self.stop = false;
        if reset_pause {
            self.set_paused(false);
        }
        self.detection_failed = false;
        self.nesting_depth = 0;
        if self.image_find_primed_block < 0 {
            self.has_last_match = false;
            self.last_match = (0, 0);
            self.last_match_confidence = 0.0;
            self.last_match_threshold = 0.0;
            self.has_screen_point = false;
            self.screen_point = (0, 0);
            self.has_attempt = false;
            self.has_attempt_point = false;
            self.attempt_point = (0, 0);
            self.attempt_confidence = 0.0;
            self.attempt_threshold = 0.0;
            self.consumed_matches.clear();
        }
    }

    /// Publish the pause bit before releasing keys this run still holds.
    /// Setting pause again, or clearing it, does not release.
    pub fn set_paused(&mut self, paused: bool) {
        let previous = self.pause_state;
        self.publish_pause(paused);
        if previous & 1 == 0 && paused {
            self.release_tracked_input();
        }
    }

    /// Flip the pause bit. Releasing held keys happens only when the flip enters pause.
    pub fn toggle_paused(&mut self) {
        let previous = self.pause_state;
        self.publish_pause(previous & 1 == 0);
        if previous & 1 == 0 {
            self.release_tracked_input();
        }
    }

    /// Pause once and return the new word. A context that is already paused returns nothing.
    pub fn pause_if_running(&mut self) -> Option<u64> {
        if self.pause_state & 1 != 0 {
            return None;
        }
        let token = self.publish_pause(true);
        self.release_tracked_input();
        Some(token)
    }

    /// Clear pause only when `token` is still the current word. A later pause or toggle wins.
    pub fn resume_if_pause_unchanged(&mut self, mut token: u64) -> bool {
        if token & 1 == 0 || self.pause_state != token {
            return false;
        }
        token = token.wrapping_add(2) & !1;
        self.pause_state = token;
        self.paused = false;
        true
    }

    fn publish_pause(&mut self, paused: bool) -> u64 {
        let next = (self.pause_state.wrapping_add(2) & !1) | u64::from(paused);
        self.pause_state = next;
        self.paused = paused;
        next
    }

    /// Remember the modifiers already down. A later call keeps the first snapshot.
    pub fn begin_input_session(&mut self, modifiers: ModifierDown) {
        if self.input_session_active {
            return;
        }
        self.session_modifiers = modifiers;
        self.input_session_active = true;
    }

    /// Release keys and buttons this run still holds. Does nothing before a session starts.
    /// A modifier that was already down at the start is dropped without a key-up.
    pub fn release_tracked_input(&mut self) {
        if !self.input_session_active {
            return;
        }
        self.emit_key_releases();
        self.emit_button_releases();
    }

    /// Release a live session, then forget every button this run pressed.
    /// Ending a session that never started clears the holds without sending ups.
    pub fn end_input_session(&mut self) {
        if self.input_session_active {
            self.emit_key_releases();
            self.emit_button_releases();
        } else {
            self.synthetic_keys.clear();
            self.synthetic_buttons.clear();
            self.pipbong_ctrl = false;
            self.pipbong_alt = false;
            self.pipbong_shift = false;
        }
        self.injected_buttons.clear();
        self.injected_keys.clear();
        self.suppress_until.clear();
        self.input_session_active = false;
    }

    /// A tracked press or release. The key stays injected until the session ends.
    pub fn note_tracked_key(&mut self, virtual_key: i64, down: bool) {
        if down {
            self.injected_keys.insert(virtual_key);
        }
        self.extend_suppress(virtual_key);
    }

    /// A tracked mouse button. The suppress key is the Win32 mouse virtual key.
    pub fn note_tracked_button(&mut self, button: &str) {
        self.extend_suppress(mouse_virtual_key(button));
    }

    pub fn ever_injected_key(&self, virtual_key: i64) -> bool {
        self.injected_keys.contains(&virtual_key)
    }

    pub fn synthetic_suppress_until(&self, virtual_key: i64) -> Option<i64> {
        self.suppress_until.get(&virtual_key).copied()
    }

    /// True while this run holds the key or button, or the 300 ms grace has not elapsed.
    pub fn should_suppress_interrupt(&self, virtual_key: i64) -> bool {
        if self.synthetic_keys.contains(&virtual_key) {
            return true;
        }
        if let Some(button) = button_for_mouse_vk(virtual_key) {
            if self.synthetic_buttons.contains(button) {
                return true;
            }
        }
        self.suppress_until
            .get(&virtual_key)
            .is_some_and(|until| self.now_ms < *until)
    }

    fn extend_suppress(&mut self, virtual_key: i64) {
        if virtual_key <= 0 {
            return;
        }
        let until = self.now_ms.saturating_add(SYNTHETIC_SUPPRESS_MS);
        match self.suppress_until.get_mut(&virtual_key) {
            Some(existing) if *existing >= until => {}
            Some(existing) => *existing = until,
            None => {
                self.suppress_until.insert(virtual_key, until);
            }
        }
    }

    fn emit_key_releases(&mut self) {
        let mut held: Vec<i64> = self.synthetic_keys.drain().collect();
        held.sort_unstable();
        for virtual_key in held {
            let normalized = normalize_modifier_vk(virtual_key);
            self.clear_modifier_flag(normalized);
            if modifier_held_at_session_start(normalized, self.session_modifiers) {
                continue;
            }
            self.record_key_edge(KeyEdge {
                virtual_key: normalized,
                down: false,
            });
            if let Some(hook) = self.release_hook {
                hook(self);
            }
        }
    }

    fn emit_button_releases(&mut self) {
        let mut held: Vec<String> = self.synthetic_buttons.drain().collect();
        held.sort();
        for button in held {
            self.record_click(ClickCommand {
                kind: ClickKind::CursorClick,
                x: 0,
                y: 0,
                button,
                action: "Up".into(),
                count: 1,
                ctrl: false,
                alt: false,
                shift: false,
            });
        }
    }

    fn clear_modifier_flag(&mut self, virtual_key: i64) {
        match virtual_key {
            0x11 => self.pipbong_ctrl = false,
            0x12 => self.pipbong_alt = false,
            0x10 => self.pipbong_shift = false,
            _ => {}
        }
    }

    pub fn log(&mut self, message: impl Into<String>) {
        self.events.push(RunEvent::Log(message.into()));
    }

    pub fn enter_nesting(&mut self) -> bool {
        if self.nesting_depth >= MAX_NESTING_DEPTH {
            return false;
        }
        self.nesting_depth += 1;
        true
    }

    pub fn leave_nesting(&mut self) {
        if self.nesting_depth > 0 {
            self.nesting_depth -= 1;
        }
    }

    pub fn clear_consumed_matches(&mut self) {
        self.consumed_matches.clear();
    }

    pub fn consume_match(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        self.consumed_matches.push((x, y, width, height));
    }

    pub fn has_consumed_matches(&self) -> bool {
        !self.consumed_matches.is_empty()
    }

    pub(crate) fn has_remembered(&self, block_index: i64) -> bool {
        self.remembered
            .get(&block_index)
            .is_some_and(|hits| !hits.is_empty())
    }

    pub(crate) fn remembered_count(&self, block_index: i64) -> usize {
        self.remembered
            .get(&block_index)
            .map(|hits| hits.len())
            .unwrap_or(0)
    }

    pub(crate) fn remembered_at(&self, block_index: i64, index: usize) -> Option<RememberedHit> {
        self.remembered.get(&block_index)?.get(index).cloned()
    }

    pub(crate) fn set_remembered(&mut self, block_index: i64, hits: Vec<RememberedHit>) {
        if block_index < 0 {
            return;
        }
        self.remembered.insert(block_index, hits);
    }

    pub(crate) fn corrected_roi(&self, block_index: i64) -> Option<WindowPercent> {
        self.corrected_rois.get(&block_index).copied()
    }

    pub(crate) fn set_corrected_roi(&mut self, block_index: i64, region: WindowPercent) {
        if block_index < 0 {
            return;
        }
        self.corrected_rois.insert(block_index, region);
    }

    pub fn match_region_consumed(&self, x: i32, y: i32, width: i32, height: i32) -> bool {
        self.consumed_matches
            .iter()
            .any(|region| regions_overlap((x, y, width, height), *region))
    }

    pub fn mark_detection_failure(&mut self) {
        self.detection_failed = true;
    }

    pub fn clear_detection_failed(&mut self) {
        self.detection_failed = false;
    }

    pub fn defer_retry_used(&self, index: i64) -> bool {
        self.defer_retry.contains(&index)
    }

    pub fn mark_defer_retry(&mut self, index: i64) {
        self.defer_retry.insert(index);
    }

    pub fn clear_defer_retry(&mut self, index: i64) {
        self.defer_retry.remove(&index);
    }

    pub fn increment_return_count(&mut self, index: i64) -> i64 {
        let count = self.return_counts.entry(index).or_insert(0);
        *count += 1;
        *count
    }

    pub fn increment_retry_count(&mut self, index: i64) -> i64 {
        let count = self.retry_counts.entry(index).or_insert(0);
        *count += 1;
        *count
    }

    pub fn return_count(&self, index: i64) -> i64 {
        self.return_counts.get(&index).copied().unwrap_or(0)
    }

    pub fn retry_count(&self, index: i64) -> i64 {
        self.retry_counts.get(&index).copied().unwrap_or(0)
    }

    pub fn record_text_unit(&mut self, unit: TextUnit) {
        self.text_units.push(unit);
    }

    pub fn record_unicode(&mut self, stroke: UnicodeStroke) {
        self.unicode_strokes.push(stroke);
    }

    pub fn record_key(&mut self, command: KeyCommand) {
        self.keys.push(command);
    }

    pub fn record_key_edge(&mut self, edge: KeyEdge) {
        self.keyboard_inputs
            .push(keyboard_input(edge.virtual_key, edge.down));
        self.key_edges.push(edge);
    }

    pub fn note_screen_cursor(&mut self, x: i64, y: i64) {
        if self.cursor_is_near(x, y) {
            return;
        }
        self.cursor_points.push((x, y));
        self.input_pauses.push(CURSOR_SETTLE_MS);
        self.settled_cursor = Some((x, y));
    }

    /// `SetCursorPos` without the 16 ms settle used before a screen tap.
    pub fn note_cursor_jump(&mut self, x: i64, y: i64) {
        if self.cursor_is_near(x, y) {
            return;
        }
        self.cursor_points.push((x, y));
        self.settled_cursor = Some((x, y));
    }

    pub(crate) fn client_origin(&self) -> Option<(i64, i64)> {
        self.window_metrics
            .as_ref()
            .and_then(|metrics| metrics.client_origin)
            .map(|(x, y)| (i64::from(x), i64::from(y)))
    }

    pub(crate) fn client_point_to_screen(&self, x: i64, y: i64) -> Option<(i64, i64)> {
        let (origin_x, origin_y) = self.client_origin()?;
        self.clamp_screen_into_client(origin_x + x, origin_y + y)
    }

    pub(crate) fn screen_point_to_client(
        &self,
        screen_x: i64,
        screen_y: i64,
    ) -> Option<(i64, i64)> {
        let (origin_x, origin_y) = self.client_origin()?;
        Some((screen_x - origin_x, screen_y - origin_y))
    }

    pub(crate) fn clamp_screen_into_client(
        &self,
        screen_x: i64,
        screen_y: i64,
    ) -> Option<(i64, i64)> {
        let metrics = self.window_metrics.as_ref()?;
        let (origin_x, origin_y) = metrics.client_origin?;
        let origin_x = i64::from(origin_x);
        let origin_y = i64::from(origin_y);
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
        let client_x = (screen_x - origin_x).clamp(0, max_x);
        let client_y = (screen_y - origin_y).clamp(0, max_y);
        Some((origin_x + client_x, origin_y + client_y))
    }

    pub fn note_input_pause(&mut self, ms: u32) {
        self.input_pauses.push(ms);
    }

    pub fn record_click(&mut self, command: ClickCommand) {
        if command.kind == ClickKind::Move {
            self.cursor_points.push((command.x, command.y));
            self.settled_cursor = Some((command.x, command.y));
        }
        let hold = screen_tap_hold_ms(command.kind, &command.button, &command.action);
        let groups = mouse_send_groups(command.kind, &command.button, &command.action);
        for (index, group) in groups.iter().enumerate() {
            if index > 0 {
                if let Some(ms) = hold {
                    self.input_pauses.push(ms);
                }
            }
            let batch = self.next_mouse_batch;
            self.next_mouse_batch = self.next_mouse_batch.saturating_add(1);
            for (flags, data) in group {
                self.mouse_inputs.push(MouseInput {
                    flags: *flags,
                    data: *data,
                    batch,
                });
            }
        }
        self.clicks.push(command);
    }

    fn cursor_is_near(&self, x: i64, y: i64) -> bool {
        let Some((sx, sy)) = self.settled_cursor else {
            return false;
        };
        let dx = x - sx;
        let dy = y - sy;
        dx >= -CURSOR_TOLERANCE_PX
            && dx <= CURSOR_TOLERANCE_PX
            && dy >= -CURSOR_TOLERANCE_PX
            && dy <= CURSOR_TOLERANCE_PX
    }
}

pub(crate) fn regions_overlap(left: (i32, i32, i32, i32), right: (i32, i32, i32, i32)) -> bool {
    let (ax, ay, aw, ah) = left;
    let (bx, by, bw, bh) = right;
    if aw <= 0 || ah <= 0 || bw <= 0 || bh <= 0 {
        return false;
    }
    // OpenCV 4 `Rect::operator&` reports an empty rect unless both spans are
    // positive. A box sitting fully to the right and below another is not an overlap.
    intersection_span(ax, aw, bx, bw) > 0 && intersection_span(ay, ah, by, bh) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note_b_during_release(ctx: &mut RunContext) {
        let key = b'B' as i64;
        if ctx.paused && !ctx.ever_injected_key(key) {
            ctx.synthetic_keys.insert(key);
            ctx.note_tracked_key(key, true);
        }
    }

    #[test]
    fn pause_is_published_before_the_held_key_is_released() {
        let mut ctx = RunContext::default();
        ctx.begin_input_session(ModifierDown::default());
        ctx.release_hook = Some(note_b_during_release);
        let key = b'A' as i64;
        ctx.synthetic_keys.insert(key);
        ctx.note_tracked_key(key, true);
        ctx.set_paused(true);
        assert!(ctx.paused);
        assert_eq!(ctx.pause_state, 3);
        assert_eq!(
            ctx.key_edges,
            vec![KeyEdge {
                virtual_key: key,
                down: false
            }]
        );
        assert!(ctx.synthetic_keys.contains(&(b'B' as i64)));
        assert!(!ctx.synthetic_keys.contains(&key));
        assert!(ctx.ever_injected_key(key));
        assert_eq!(ctx.synthetic_suppress_until(key), Some(300));
        ctx.set_paused(true);
        assert_eq!(ctx.key_edges.len(), 1);
        assert_eq!(ctx.pause_state, 5);
        ctx.release_tracked_input();
        ctx.end_input_session();
        assert_eq!(ctx.key_edges.len(), 2);
        assert!(!ctx.ever_injected_key(key));
        assert!(ctx.synthetic_keys.is_empty());
    }

    #[test]
    fn pause_lease_loses_to_a_later_pause() {
        let mut ctx = RunContext::default();
        let first = ctx.pause_if_running();
        assert_eq!(first, Some(3));
        assert!(ctx.paused);
        assert_eq!(ctx.pause_if_running(), None);
        assert!(ctx.resume_if_pause_unchanged(3));
        assert!(!ctx.paused);
        assert!(!ctx.resume_if_pause_unchanged(3));

        let manual = ctx.pause_if_running();
        assert_eq!(manual, Some(7));
        ctx.set_paused(true);
        assert_eq!(ctx.pause_state, 9);
        assert!(!ctx.resume_if_pause_unchanged(7));
        assert!(ctx.paused);

        ctx.set_paused(false);
        let toggled = ctx.pause_if_running();
        assert_eq!(toggled, Some(13));
        ctx.toggle_paused();
        ctx.toggle_paused();
        assert_eq!(ctx.pause_state, 17);
        assert!(!ctx.resume_if_pause_unchanged(13));
        assert!(ctx.paused);
    }
}

fn intersection_span(origin: i32, length: i32, other_origin: i32, other_length: i32) -> i32 {
    let (start, span, next, next_span) = if origin < other_origin {
        (origin, length, other_origin, other_length)
    } else {
        (other_origin, other_length, origin, length)
    };
    if start < 0 && start.saturating_add(span) < next {
        return 0;
    }
    std::cmp::min(span - (next - start), next_span)
}
