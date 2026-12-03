use pipbong_model::{ImageFindBlock, KeyPressBlock};
use pipbong_vision::{BgrImage, GrayImage};

use crate::capture::ImageFindCaptureSet;
use crate::context::RunContext;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextUnit {
    Enter,
    Tab,
    Scalar(u16),
}

/// One Unicode key edge. `scan` is the UTF-16 unit and the virtual key stays 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnicodeStroke {
    pub scan: u16,
    pub down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCommand {
    pub virtual_key: i64,
    pub action: String,
    pub use_main_key: bool,
    pub ctrl: String,
    pub alt: String,
    pub shift: String,
}

/// One keyboard edge. Modifier virtual keys are the generic Ctrl, Alt, and Shift codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEdge {
    pub virtual_key: i64,
    pub down: bool,
}

/// Physical Ctrl, Alt, and Shift state before a key block runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModifierDown {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickKind {
    Move,
    Click,
    CursorClick,
}

/// One `WM_MOUSEMOVE` posted into a target window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseMove {
    pub hwnd: u64,
    pub message: u32,
    pub keys: u32,
    pub position: u32,
}

/// One client button message posted into a target window.
/// A current-position tap of the left, right, or middle button is a down then an up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientButton {
    pub hwnd: u64,
    pub message: u32,
    pub keys: u32,
    pub position: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickCommand {
    pub kind: ClickKind,
    pub x: i64,
    pub y: i64,
    pub button: String,
    pub action: String,
    pub count: i64,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FindResult {
    pub matched: bool,
    pub message: String,
    pub detection_failed: bool,
    pub confidence: f64,
    pub threshold: f64,
    pub point: Option<(i64, i64)>,
    pub screen_point: Option<(i64, i64)>,
    pub poll_attempts: i64,
    pub match_duration_ms: i64,
}

impl FindResult {
    pub fn miss() -> Self {
        Self {
            matched: false,
            message: "화면에서 찾지 못함".into(),
            detection_failed: true,
            confidence: 0.0,
            threshold: 0.85,
            point: None,
            screen_point: None,
            poll_attempts: 1,
            match_duration_ms: 0,
        }
    }

    pub fn hit(x: i64, y: i64) -> Self {
        Self {
            matched: true,
            message: format!("화면에서 찾음 · 일치도 1.00 · ({x},{y})"),
            detection_failed: false,
            confidence: 1.0,
            threshold: 0.85,
            point: Some((x, y)),
            screen_point: Some((x, y)),
            poll_attempts: 1,
            match_duration_ms: 0,
        }
    }
}

/// Pixel search is optional. `None` keeps the scripted [`Platform::find`] path.
#[derive(Debug, Clone)]
pub enum ImageFindSources {
    NoTemplates,
    MissingFile(String),
    Ready(Vec<GrayImage>),
    Color(Vec<BgrImage>),
}

pub trait Platform {
    fn now_ms(&mut self) -> i64 {
        0
    }

    fn sleep_ms(&mut self, _ms: i64, _ctx: &mut RunContext) {}

    fn random_inclusive(&mut self, min: i64, _max: i64) -> i64 {
        min
    }

    fn send_text_unit(&mut self, unit: TextUnit, ctx: &mut RunContext) {
        ctx.record_text_unit(unit);
    }

    fn send_unicode(&mut self, stroke: UnicodeStroke, ctx: &mut RunContext) {
        ctx.record_unicode(stroke);
    }

    fn send_key(&mut self, block: &KeyPressBlock, ctx: &mut RunContext) {
        ctx.record_key(KeyCommand {
            virtual_key: block.virtual_key,
            action: block.action.clone(),
            use_main_key: block.use_main_key,
            ctrl: block.ctrl_action.clone(),
            alt: block.alt_action.clone(),
            shift: block.shift_action.clone(),
        });
    }

    fn modifiers_physically_down(&mut self, _ctx: &mut RunContext) -> ModifierDown {
        ModifierDown::default()
    }

    /// Physical key state for one virtual key, not including keys this run left down.
    fn key_physically_down(&mut self, _virtual_key: i64, _ctx: &mut RunContext) -> bool {
        false
    }

    fn send_key_edge(&mut self, edge: KeyEdge, ctx: &mut RunContext) {
        ctx.record_key_edge(edge);
    }

    fn click(&mut self, command: ClickCommand, ctx: &mut RunContext) {
        ctx.record_click(command);
    }

    /// Cursor position in the target client, already converted from the screen.
    /// `None` means the lookup failed and the remaining taps stop.
    fn cursor_client_point(&mut self, _hwnd: u64, _ctx: &mut RunContext) -> Option<(i64, i64)> {
        None
    }

    /// A non-zero handle whose window still exists. A closed window is not a click target.
    fn target_window_open(&mut self, hwnd: u64, _ctx: &mut RunContext) -> bool {
        hwnd != 0
    }

    /// `ClientToScreen` failed for this open window. The default conversion still runs.
    fn client_conversion_failed(&mut self, _hwnd: u64, _ctx: &mut RunContext) -> bool {
        false
    }

    /// `ScreenToClient` failed for this open window. The default conversion still runs.
    fn screen_conversion_failed(&mut self, _hwnd: u64, _ctx: &mut RunContext) -> bool {
        false
    }

    fn client_point_converts(&mut self, hwnd: u64, ctx: &mut RunContext) -> bool {
        hwnd != 0 && self.target_window_open(hwnd, ctx) && !self.client_conversion_failed(hwnd, ctx)
    }

    fn screen_point_converts(&mut self, hwnd: u64, ctx: &mut RunContext) -> bool {
        hwnd != 0 && self.target_window_open(hwnd, ctx) && !self.screen_conversion_failed(hwnd, ctx)
    }

    /// Client point to screen. `None` means the window is closed or the conversion failed.
    /// A missing size leaves the point unchanged. A known client size clamps it first.
    fn client_to_screen(
        &mut self,
        hwnd: u64,
        x: i64,
        y: i64,
        ctx: &mut RunContext,
    ) -> Option<(i64, i64)> {
        if !self.client_point_converts(hwnd, ctx) {
            return None;
        }
        Some(ctx.client_point_to_screen(x, y).unwrap_or((x, y)))
    }

    /// Screen point to client, without clamping. `None` means conversion failed.
    fn screen_to_client(
        &mut self,
        hwnd: u64,
        x: i64,
        y: i64,
        ctx: &mut RunContext,
    ) -> Option<(i64, i64)> {
        if !self.screen_point_converts(hwnd, ctx) {
            return None;
        }
        ctx.screen_point_to_client(x, y)
    }

    fn find(&mut self, _block: &ImageFindBlock, _ctx: &mut RunContext) -> FindResult {
        FindResult::miss()
    }

    fn image_find_sources(&mut self, _block: &ImageFindBlock) -> Option<ImageFindSources> {
        None
    }

    fn capture_image_find(
        &mut self,
        _block: &ImageFindBlock,
        _ctx: &mut RunContext,
    ) -> Option<GrayImage> {
        None
    }

    /// Ordered capture attempts. `None` keeps [`Self::capture_image_find`].
    fn capture_image_find_set(
        &mut self,
        _block: &ImageFindBlock,
        _ctx: &mut RunContext,
    ) -> Option<ImageFindCaptureSet<GrayImage>> {
        None
    }

    fn capture_color_image_find(
        &mut self,
        _block: &ImageFindBlock,
        _ctx: &mut RunContext,
    ) -> Option<BgrImage> {
        None
    }

    /// Ordered color capture attempts. `None` keeps [`Self::capture_color_image_find`].
    fn capture_color_image_find_set(
        &mut self,
        _block: &ImageFindBlock,
        _ctx: &mut RunContext,
    ) -> Option<ImageFindCaptureSet<BgrImage>> {
        None
    }

    /// Foreground scope. `true` when no gate is installed.
    fn scoped_target_poll_allowed(&mut self, _ctx: &mut RunContext) -> bool {
        true
    }

    /// Other features own capture. Checked only during trigger monitoring.
    fn trigger_monitor_capture_allowed(&mut self, _ctx: &mut RunContext) -> bool {
        true
    }

    /// Capture-time frame size for one template path. `None` keeps the block scale.
    fn template_capture_frame(&mut self, _path: &str) -> Option<(i32, i32)> {
        None
    }

    /// Pointer overlays are hidden. `false` stops the image search before capture.
    fn image_find_capture_ready(&mut self, _ctx: &mut RunContext) -> bool {
        true
    }
}
