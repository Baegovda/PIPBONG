use std::io::Read;

use pipbong_policy::FeatureRunMode;

use crate::workflow::Workflow;

#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    id: String,
    name: String,
    group_id: String,
    enabled: bool,
    run_mode: FeatureRunMode,
    repeat_count: i64,
    infinite_exit_after_consecutive_misses: i64,
    user_input_interrupt: String,
    pointer_visual_feedback: bool,
    restore_mouse_position_on_end: bool,
    lock_mouse_to_screen_center_during_run: bool,
    lock_mouse_to_current_position_during_run: bool,
    lock_mouse_during_first_loop_count: i64,
    unlock_mouse_on_block_failure_count: i64,
    roi_correction: bool,
    roi_correction_expand_percent: i64,
    edit_first_template_roi_on_start: bool,
    trigger_cooldown_ms: i64,
    loop_interval_ms: i64,
    loop_interval_min_ms: i64,
    loop_interval_max_ms: i64,
    loop_interval_random_range: bool,
    hotkey_virtual_key: i64,
    hotkey_ctrl: bool,
    hotkey_alt: bool,
    hotkey_shift: bool,
    hotkey_allow_extra_modifiers: bool,
    capture_target_scope: String,
    require_scoped_target_foreground: bool,
    trigger_run_without_target_foreground: bool,
    trigger_list_animations: crate::workflow::TriggerAnimations,
    workflow: Workflow,
}

impl Feature {
    pub fn new(name: impl Into<String>) -> Self {
        Self::blank(new_id(), name.into())
    }

    pub fn with_id(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::blank(id.into(), name.into())
    }

    fn blank(id: String, name: String) -> Self {
        Self {
            id,
            name,
            group_id: String::new(),
            enabled: true,
            run_mode: FeatureRunMode::RepeatCount,
            repeat_count: 1,
            infinite_exit_after_consecutive_misses: 0,
            user_input_interrupt: "Stop".to_string(),
            pointer_visual_feedback: true,
            restore_mouse_position_on_end: false,
            lock_mouse_to_screen_center_during_run: false,
            lock_mouse_to_current_position_during_run: false,
            lock_mouse_during_first_loop_count: 0,
            unlock_mouse_on_block_failure_count: 1,
            roi_correction: false,
            roi_correction_expand_percent: 110,
            edit_first_template_roi_on_start: false,
            trigger_cooldown_ms: 1000,
            loop_interval_ms: 0,
            loop_interval_min_ms: 0,
            loop_interval_max_ms: 0,
            loop_interval_random_range: false,
            hotkey_virtual_key: 0,
            hotkey_ctrl: false,
            hotkey_alt: false,
            hotkey_shift: false,
            hotkey_allow_extra_modifiers: false,
            capture_target_scope: "Auto".to_string(),
            require_scoped_target_foreground: false,
            trigger_run_without_target_foreground: false,
            trigger_list_animations: crate::workflow::TriggerAnimations::default(),
            workflow: Workflow::default(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn group_id(&self) -> &str {
        &self.group_id
    }

    pub fn set_group_id(&mut self, group_id: impl Into<String>) {
        self.group_id = group_id.into();
    }

    pub(crate) fn set_id(&mut self, id: impl Into<String>) {
        self.id = id.into();
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn run_mode(&self) -> FeatureRunMode {
        self.run_mode
    }

    pub(crate) fn set_run_mode(&mut self, mode: FeatureRunMode) {
        self.run_mode = mode;
    }

    pub(crate) fn repeat_count(&self) -> i64 {
        self.repeat_count
    }

    pub(crate) fn set_repeat_count(&mut self, count: i64) {
        self.repeat_count = if count < 1 { 1 } else { count };
    }

    pub(crate) fn infinite_exit_after_consecutive_misses(&self) -> i64 {
        self.infinite_exit_after_consecutive_misses
    }

    pub(crate) fn set_infinite_exit_after_consecutive_misses(&mut self, count: i64) {
        self.infinite_exit_after_consecutive_misses = count.max(0);
    }

    pub(crate) fn user_input_interrupt(&self) -> &str {
        &self.user_input_interrupt
    }

    pub(crate) fn set_user_input_interrupt(&mut self, mode: impl Into<String>) {
        self.user_input_interrupt = mode.into();
    }

    pub(crate) fn pointer_visual_feedback(&self) -> bool {
        self.pointer_visual_feedback
    }

    pub(crate) fn set_pointer_visual_feedback(&mut self, enabled: bool) {
        self.pointer_visual_feedback = enabled;
    }

    pub(crate) fn restore_mouse_position_on_end(&self) -> bool {
        self.restore_mouse_position_on_end
    }

    pub(crate) fn set_restore_mouse_position_on_end(&mut self, enabled: bool) {
        self.restore_mouse_position_on_end = enabled;
    }

    pub(crate) fn lock_mouse_to_screen_center_during_run(&self) -> bool {
        self.lock_mouse_to_screen_center_during_run
    }

    pub(crate) fn set_lock_mouse_to_screen_center_during_run(&mut self, enabled: bool) {
        self.lock_mouse_to_screen_center_during_run = enabled;
    }

    pub(crate) fn lock_mouse_to_current_position_during_run(&self) -> bool {
        self.lock_mouse_to_current_position_during_run
    }

    pub(crate) fn set_lock_mouse_to_current_position_during_run(&mut self, enabled: bool) {
        self.lock_mouse_to_current_position_during_run = enabled;
    }

    pub(crate) fn lock_mouse_during_first_loop_count(&self) -> i64 {
        self.lock_mouse_during_first_loop_count
    }

    pub(crate) fn set_lock_mouse_during_first_loop_count(&mut self, count: i64) {
        self.lock_mouse_during_first_loop_count = count.max(0);
    }

    pub(crate) fn unlock_mouse_on_block_failure_count(&self) -> i64 {
        self.unlock_mouse_on_block_failure_count
    }

    pub(crate) fn set_unlock_mouse_on_block_failure_count(&mut self, count: i64) {
        self.unlock_mouse_on_block_failure_count = count.max(1);
    }

    pub(crate) fn roi_correction(&self) -> bool {
        self.roi_correction
    }

    pub(crate) fn set_roi_correction(&mut self, enabled: bool) {
        self.roi_correction = enabled;
    }

    pub(crate) fn roi_correction_expand_percent(&self) -> i64 {
        self.roi_correction_expand_percent
    }

    pub(crate) fn set_roi_correction_expand_percent(&mut self, percent: i64) {
        self.roi_correction_expand_percent = snap_roi_expand(percent);
    }

    pub(crate) fn edit_first_template_roi_on_start(&self) -> bool {
        self.edit_first_template_roi_on_start
    }

    pub(crate) fn set_edit_first_template_roi_on_start(&mut self, enabled: bool) {
        self.edit_first_template_roi_on_start = enabled;
    }

    pub(crate) fn trigger_cooldown_ms(&self) -> i64 {
        self.trigger_cooldown_ms
    }

    pub(crate) fn set_trigger_cooldown_ms(&mut self, ms: i64) {
        self.trigger_cooldown_ms = snap_trigger_cooldown(ms);
    }

    pub(crate) fn loop_interval_ms(&self) -> i64 {
        self.loop_interval_ms
    }

    pub(crate) fn set_loop_interval_ms(&mut self, ms: i64) {
        self.loop_interval_ms = snap_wait_ms(ms);
    }

    pub(crate) fn loop_interval_min_ms(&self) -> i64 {
        self.loop_interval_min_ms
    }

    pub(crate) fn set_loop_interval_min_ms(&mut self, ms: i64) {
        self.loop_interval_min_ms = snap_wait_ms(ms);
    }

    pub(crate) fn loop_interval_max_ms(&self) -> i64 {
        self.loop_interval_max_ms
    }

    pub(crate) fn set_loop_interval_max_ms(&mut self, ms: i64) {
        self.loop_interval_max_ms = snap_wait_ms(ms);
    }

    pub(crate) fn loop_interval_random_range(&self) -> bool {
        self.loop_interval_random_range
    }

    pub(crate) fn set_loop_interval_random_range(&mut self, enabled: bool) {
        self.loop_interval_random_range = enabled;
    }

    pub(crate) fn hotkey_virtual_key(&self) -> i64 {
        self.hotkey_virtual_key
    }

    pub(crate) fn set_hotkey(&mut self, virtual_key: i64, ctrl: bool, alt: bool, shift: bool) {
        self.hotkey_virtual_key = virtual_key;
        self.hotkey_ctrl = ctrl;
        self.hotkey_alt = alt;
        self.hotkey_shift = shift;
    }

    pub(crate) fn hotkey_ctrl(&self) -> bool {
        self.hotkey_ctrl
    }

    pub(crate) fn hotkey_alt(&self) -> bool {
        self.hotkey_alt
    }

    pub(crate) fn hotkey_shift(&self) -> bool {
        self.hotkey_shift
    }

    pub(crate) fn hotkey_allow_extra_modifiers(&self) -> bool {
        self.hotkey_allow_extra_modifiers
    }

    pub(crate) fn set_hotkey_allow_extra_modifiers(&mut self, allow: bool) {
        self.hotkey_allow_extra_modifiers = allow;
    }

    pub(crate) fn capture_target_scope(&self) -> &str {
        &self.capture_target_scope
    }

    pub(crate) fn set_capture_target_scope(&mut self, scope: impl Into<String>) {
        self.capture_target_scope = scope.into();
    }

    pub(crate) fn require_scoped_target_foreground(&self) -> bool {
        self.require_scoped_target_foreground
    }

    pub(crate) fn set_require_scoped_target_foreground(&mut self, require: bool) {
        self.require_scoped_target_foreground = require;
    }

    pub(crate) fn trigger_run_without_target_foreground(&self) -> bool {
        self.trigger_run_without_target_foreground
    }

    pub(crate) fn set_trigger_run_without_target_foreground(&mut self, enabled: bool) {
        self.trigger_run_without_target_foreground = enabled;
    }

    pub(crate) fn trigger_list_animations(&self) -> &crate::workflow::TriggerAnimations {
        &self.trigger_list_animations
    }

    pub(crate) fn set_trigger_list_animations(
        &mut self,
        animations: crate::workflow::TriggerAnimations,
    ) {
        self.trigger_list_animations = animations.clamped();
    }

    pub(crate) fn workflow(&self) -> &Workflow {
        &self.workflow
    }

    pub(crate) fn workflow_mut(&mut self) -> &mut Workflow {
        &mut self.workflow
    }
}

pub(crate) fn new_id() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let _ = file.read_exact(&mut bytes);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

pub(crate) fn snap_wait_ms(ms: i64) -> i64 {
    let ms = ms.max(0);
    ((ms + 2) / 5) * 5
}

pub(crate) fn snap_poll_ms(ms: i64) -> i64 {
    let ms = ms.max(5);
    ((ms + 2) / 5) * 5
}

pub(crate) fn snap_roi_expand(percent: i64) -> i64 {
    let percent = percent.clamp(50, 300);
    ((percent + 2) / 5) * 5
}

pub(crate) fn snap_trigger_cooldown(ms: i64) -> i64 {
    if ms < 0 {
        return 0;
    }
    ((ms / 1000) * 1000).min(600_000)
}

pub(crate) fn user_input_from_str(value: &str) -> &'static str {
    match value {
        "Pause" => "Pause",
        "None" => "None",
        _ => "Stop",
    }
}

pub(crate) fn capture_scope_from_str(value: &str) -> &'static str {
    match value {
        "MainOnly" => "MainOnly",
        "SubOnly" => "SubOnly",
        _ => "Auto",
    }
}
