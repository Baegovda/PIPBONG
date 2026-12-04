//! Hold and toggle hotkey latch. The host owns the Windows hook and reports
//! which keys are physically down. This module only decides whether a press
//! starts, continues, or ends.
//!
//! A run continuation reads the latch or the physical key and never ends the
//! hold by itself. Ending a hold that the hook still believes is down waits
//! through eight 32 ms checks, because one missed key reading used to stop a
//! hold while the finger was still down.

use std::collections::BTreeSet;

pub const VK_LBUTTON: i32 = 0x01;
pub const VK_RBUTTON: i32 = 0x02;
pub const VK_MBUTTON: i32 = 0x04;
pub const VK_XBUTTON1: i32 = 0x05;
pub const VK_XBUTTON2: i32 = 0x06;
pub const HOLD_RECHECK_MS: u32 = 32;
pub const HOLD_RECHECK_ATTEMPTS: i32 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub virtual_key: i32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub allow_extra_modifiers: bool,
}

impl HotkeyBinding {
    pub fn key(virtual_key: i32) -> Self {
        Self {
            virtual_key,
            ctrl: false,
            alt: false,
            shift: false,
            allow_extra_modifiers: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.virtual_key == 0
    }

    fn matches_vk(&self, vk: i32) -> bool {
        !self.is_empty() && self.virtual_key == vk
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhysicalKeys {
    down: BTreeSet<i32>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl PhysicalKeys {
    pub fn set(&mut self, vk: i32, down: bool) {
        if down {
            self.down.insert(vk);
        } else {
            self.down.remove(&vk);
        }
    }

    fn is_down(&self, vk: i32) -> bool {
        self.down.contains(&vk)
    }
}

pub fn is_mouse_virtual_key(vk: i32) -> bool {
    matches!(
        vk,
        VK_LBUTTON | VK_RBUTTON | VK_MBUTTON | VK_XBUTTON1 | VK_XBUTTON2
    )
}

fn modifiers_match(binding: &HotkeyBinding, keys: &PhysicalKeys) -> bool {
    if binding.allow_extra_modifiers {
        if binding.ctrl && !keys.ctrl {
            return false;
        }
        if binding.alt && !keys.alt {
            return false;
        }
        if binding.shift && !keys.shift {
            return false;
        }
        return true;
    }
    binding.ctrl == keys.ctrl && binding.alt == keys.alt && binding.shift == keys.shift
}

fn physically_down(binding: &HotkeyBinding, keys: &PhysicalKeys) -> bool {
    if binding.is_empty() || !keys.is_down(binding.virtual_key) {
        return false;
    }
    modifiers_match(binding, keys)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LatchEffect {
    HoldStarted {
        feature_id: String,
    },
    HoldEnded {
        feature_id: String,
    },
    Triggered {
        feature_id: String,
    },
    ScheduleRecheck {
        feature_id: String,
        generation: u32,
        attempt: i32,
        mouse: bool,
        delay_ms: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookResult {
    pub swallow: bool,
    pub effects: Vec<LatchEffect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileResult {
    pub active: bool,
    pub effects: Vec<LatchEffect>,
}

struct HoldEntry {
    feature_id: String,
    binding: HotkeyBinding,
    latched: bool,
    generation: u32,
}

struct ToggleEntry {
    feature_id: String,
    binding: HotkeyBinding,
    armed: bool,
}

struct MouseEntry {
    feature_id: String,
    binding: HotkeyBinding,
    hold_mode: bool,
    latched: bool,
    generation: u32,
}

#[derive(Default)]
pub struct HotkeyLatch {
    holds: Vec<HoldEntry>,
    toggles: Vec<ToggleEntry>,
    mice: Vec<MouseEntry>,
}

impl HotkeyLatch {
    pub fn add_hold(&mut self, feature_id: impl Into<String>, binding: HotkeyBinding) {
        self.holds.push(HoldEntry {
            feature_id: feature_id.into(),
            binding,
            latched: false,
            generation: 0,
        });
    }

    pub fn add_toggle(&mut self, feature_id: impl Into<String>, binding: HotkeyBinding) {
        self.toggles.push(ToggleEntry {
            feature_id: feature_id.into(),
            binding,
            armed: true,
        });
    }

    pub fn add_mouse(
        &mut self,
        feature_id: impl Into<String>,
        binding: HotkeyBinding,
        hold_mode: bool,
    ) {
        self.mice.push(MouseEntry {
            feature_id: feature_id.into(),
            binding,
            hold_mode,
            latched: false,
            generation: 0,
        });
    }

    /// Hook latch only. A synthetic key-up must not make this say the finger is up.
    pub fn latched_hold(&self, feature_id: &str) -> bool {
        for entry in &self.holds {
            if entry.feature_id == feature_id {
                return entry.latched;
            }
        }
        for entry in &self.mice {
            if entry.hold_mode && entry.feature_id == feature_id {
                return entry.latched;
            }
        }
        false
    }

    /// Physical key or hook latch. Does not end the hold.
    pub fn hold_still_active(&self, feature_id: &str, keys: &PhysicalKeys) -> bool {
        for entry in &self.holds {
            if entry.feature_id != feature_id {
                continue;
            }
            if physically_down(&entry.binding, keys) {
                return true;
            }
            return entry.latched;
        }
        for entry in &self.mice {
            if !entry.hold_mode || entry.feature_id != feature_id {
                continue;
            }
            if physically_down(&entry.binding, keys) {
                return true;
            }
            return entry.latched;
        }
        false
    }

    pub fn matches_registered(&self, vk: i32, keys: &PhysicalKeys) -> bool {
        let matches =
            |binding: &HotkeyBinding| binding.matches_vk(vk) && modifiers_match(binding, keys);
        self.holds.iter().any(|entry| matches(&entry.binding))
            || self.toggles.iter().any(|entry| matches(&entry.binding))
            || self.mice.iter().any(|entry| matches(&entry.binding))
    }

    pub fn reset(&mut self) {
        for entry in &mut self.holds {
            entry.latched = false;
        }
        for entry in &mut self.toggles {
            entry.armed = true;
        }
        for entry in &mut self.mice {
            entry.latched = false;
        }
    }

    pub fn release_keyboard_hook(&mut self) {
        for entry in &mut self.holds {
            entry.latched = false;
        }
        for entry in &mut self.toggles {
            entry.armed = true;
        }
    }

    pub fn release_mouse_hook(&mut self) {
        for entry in &mut self.mice {
            entry.latched = false;
            entry.generation = 0;
        }
    }

    pub fn keyboard_event(
        &mut self,
        vk: i32,
        key_down: bool,
        keys: &PhysicalKeys,
        hotkeys_blocked: bool,
        defer_hook: bool,
    ) -> HookResult {
        if is_mouse_virtual_key(vk) || defer_hook {
            return HookResult {
                swallow: false,
                effects: Vec::new(),
            };
        }
        let mut swallow = false;
        let mut effects = Vec::new();
        for entry in &mut self.holds {
            if !entry.binding.matches_vk(vk) {
                continue;
            }
            if key_down {
                if !modifiers_match(&entry.binding, keys) || hotkeys_blocked {
                    continue;
                }
                swallow = true;
                entry.generation = entry.generation.wrapping_add(1);
                if !entry.latched {
                    entry.latched = true;
                    effects.push(LatchEffect::HoldStarted {
                        feature_id: entry.feature_id.clone(),
                    });
                }
            } else {
                if !entry.latched || hotkeys_blocked {
                    continue;
                }
                swallow = true;
                if !physically_down(&entry.binding, keys) {
                    entry.generation = entry.generation.wrapping_add(1);
                    entry.latched = false;
                    entry.generation = 0;
                    effects.push(LatchEffect::HoldEnded {
                        feature_id: entry.feature_id.clone(),
                    });
                } else {
                    effects.push(schedule_hold_recheck(entry, false));
                }
            }
        }
        for entry in &mut self.toggles {
            if !entry.binding.matches_vk(vk) {
                continue;
            }
            if key_down {
                if !entry.armed {
                    if !hotkeys_blocked && modifiers_match(&entry.binding, keys) {
                        swallow = true;
                    }
                    continue;
                }
                if !modifiers_match(&entry.binding, keys) || hotkeys_blocked {
                    continue;
                }
                entry.armed = false;
                effects.push(LatchEffect::Triggered {
                    feature_id: entry.feature_id.clone(),
                });
                swallow = true;
            } else {
                if !entry.armed && !hotkeys_blocked {
                    swallow = true;
                }
                entry.armed = true;
            }
        }
        HookResult { swallow, effects }
    }

    pub fn mouse_event(
        &mut self,
        vk: i32,
        button_down: bool,
        keys: &PhysicalKeys,
        hotkeys_blocked: bool,
    ) -> HookResult {
        let mut swallow = false;
        let mut effects = Vec::new();
        for entry in &mut self.mice {
            if !entry.binding.matches_vk(vk) {
                continue;
            }
            if !modifiers_match(&entry.binding, keys) && button_down {
                continue;
            }
            if entry.hold_mode {
                if button_down {
                    if !modifiers_match(&entry.binding, keys) || hotkeys_blocked {
                        continue;
                    }
                    swallow = true;
                    if entry.latched {
                        continue;
                    }
                    entry.latched = true;
                    effects.push(LatchEffect::HoldStarted {
                        feature_id: entry.feature_id.clone(),
                    });
                } else {
                    if !entry.latched || hotkeys_blocked {
                        continue;
                    }
                    swallow = true;
                    if !physically_down(&entry.binding, keys) {
                        entry.latched = false;
                        effects.push(LatchEffect::HoldEnded {
                            feature_id: entry.feature_id.clone(),
                        });
                    } else {
                        effects.push(schedule_mouse_recheck(entry));
                    }
                }
                continue;
            }
            if button_down {
                if !entry.latched {
                    if !modifiers_match(&entry.binding, keys) || hotkeys_blocked {
                        continue;
                    }
                    entry.latched = true;
                    effects.push(LatchEffect::Triggered {
                        feature_id: entry.feature_id.clone(),
                    });
                    swallow = true;
                } else if !hotkeys_blocked && modifiers_match(&entry.binding, keys) {
                    swallow = true;
                }
            } else if entry.latched {
                if !hotkeys_blocked {
                    swallow = true;
                }
                entry.latched = false;
            }
        }
        HookResult { swallow, effects }
    }

    pub fn reconcile(&mut self, feature_id: &str, keys: &PhysicalKeys) -> ReconcileResult {
        for entry in &mut self.holds {
            if entry.feature_id != feature_id {
                continue;
            }
            return reconcile_hold(entry, keys, false);
        }
        for entry in &mut self.mice {
            if !entry.hold_mode || entry.feature_id != feature_id {
                continue;
            }
            return reconcile_mouse(entry, keys);
        }
        ReconcileResult {
            active: false,
            effects: Vec::new(),
        }
    }

    pub fn recheck(
        &mut self,
        feature_id: &str,
        generation: u32,
        attempt: i32,
        mouse: bool,
        keys: &PhysicalKeys,
    ) -> Vec<LatchEffect> {
        if mouse {
            for entry in &mut self.mice {
                if !entry.hold_mode || entry.feature_id != feature_id {
                    continue;
                }
                return recheck_mouse(entry, generation, attempt, keys);
            }
            return Vec::new();
        }
        for entry in &mut self.holds {
            if entry.feature_id != feature_id {
                continue;
            }
            return recheck_hold(entry, generation, attempt, keys);
        }
        Vec::new()
    }
}

fn schedule_hold_recheck(entry: &mut HoldEntry, mouse: bool) -> LatchEffect {
    entry.generation = entry.generation.wrapping_add(1);
    LatchEffect::ScheduleRecheck {
        feature_id: entry.feature_id.clone(),
        generation: entry.generation,
        attempt: 0,
        mouse,
        delay_ms: HOLD_RECHECK_MS,
    }
}

fn schedule_mouse_recheck(entry: &mut MouseEntry) -> LatchEffect {
    entry.generation = entry.generation.wrapping_add(1);
    LatchEffect::ScheduleRecheck {
        feature_id: entry.feature_id.clone(),
        generation: entry.generation,
        attempt: 0,
        mouse: true,
        delay_ms: HOLD_RECHECK_MS,
    }
}

fn reconcile_hold(entry: &mut HoldEntry, keys: &PhysicalKeys, mouse: bool) -> ReconcileResult {
    if physically_down(&entry.binding, keys) {
        entry.latched = true;
        return ReconcileResult {
            active: true,
            effects: Vec::new(),
        };
    }
    if !entry.latched {
        return ReconcileResult {
            active: false,
            effects: Vec::new(),
        };
    }
    let mut effects = Vec::new();
    if entry.generation == 0 {
        effects.push(schedule_hold_recheck(entry, mouse));
    }
    ReconcileResult {
        active: true,
        effects,
    }
}

fn reconcile_mouse(entry: &mut MouseEntry, keys: &PhysicalKeys) -> ReconcileResult {
    if physically_down(&entry.binding, keys) {
        entry.latched = true;
        return ReconcileResult {
            active: true,
            effects: Vec::new(),
        };
    }
    if !entry.latched {
        return ReconcileResult {
            active: false,
            effects: Vec::new(),
        };
    }
    let mut effects = Vec::new();
    if entry.generation == 0 {
        effects.push(schedule_mouse_recheck(entry));
    }
    ReconcileResult {
        active: true,
        effects,
    }
}

fn recheck_hold(
    entry: &mut HoldEntry,
    generation: u32,
    attempt: i32,
    keys: &PhysicalKeys,
) -> Vec<LatchEffect> {
    if entry.generation != generation || !entry.latched {
        return Vec::new();
    }
    if !physically_down(&entry.binding, keys) || attempt + 1 >= HOLD_RECHECK_ATTEMPTS {
        entry.latched = false;
        entry.generation = 0;
        return vec![LatchEffect::HoldEnded {
            feature_id: entry.feature_id.clone(),
        }];
    }
    vec![LatchEffect::ScheduleRecheck {
        feature_id: entry.feature_id.clone(),
        generation,
        attempt: attempt + 1,
        mouse: false,
        delay_ms: HOLD_RECHECK_MS,
    }]
}

fn recheck_mouse(
    entry: &mut MouseEntry,
    generation: u32,
    attempt: i32,
    keys: &PhysicalKeys,
) -> Vec<LatchEffect> {
    if entry.generation != generation || !entry.latched {
        return Vec::new();
    }
    if !physically_down(&entry.binding, keys) || attempt + 1 >= HOLD_RECHECK_ATTEMPTS {
        entry.latched = false;
        entry.generation = 0;
        return vec![LatchEffect::HoldEnded {
            feature_id: entry.feature_id.clone(),
        }];
    }
    vec![LatchEffect::ScheduleRecheck {
        feature_id: entry.feature_id.clone(),
        generation,
        attempt: attempt + 1,
        mouse: true,
        delay_ms: HOLD_RECHECK_MS,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q_down() -> PhysicalKeys {
        let mut keys = PhysicalKeys::default();
        keys.set(0x51, true);
        keys
    }

    fn hold_q() -> HotkeyLatch {
        let mut latch = HotkeyLatch::default();
        latch.add_hold("q", HotkeyBinding::key(0x51));
        latch
    }

    #[test]
    fn a_repeat_does_not_start_twice_and_cancels_a_pending_end() {
        let mut latch = hold_q();
        let down = q_down();
        let first = latch.keyboard_event(0x51, true, &down, false, false);
        assert!(first.swallow);
        assert_eq!(
            first.effects,
            vec![LatchEffect::HoldStarted {
                feature_id: "q".into()
            }]
        );
        let again = latch.keyboard_event(0x51, true, &down, false, false);
        assert!(again.swallow);
        assert!(again.effects.is_empty());
        assert!(latch.latched_hold("q"));

        let mut released = PhysicalKeys::default();
        released.set(0x51, true);
        let up = latch.keyboard_event(0x51, false, &released, false, false);
        let generation = match &up.effects[0] {
            LatchEffect::ScheduleRecheck { generation, .. } => *generation,
            other => panic!("expected a wait, got {other:?}"),
        };
        let repeat = latch.keyboard_event(0x51, true, &down, false, false);
        assert!(repeat.effects.is_empty());
        assert!(latch
            .recheck("q", generation, 0, false, &PhysicalKeys::default())
            .is_empty());
        assert!(latch.latched_hold("q"));
    }

    #[test]
    fn a_real_release_ends_immediately_and_a_lagging_release_waits_eight_checks() {
        let mut latch = hold_q();
        let down = q_down();
        latch.keyboard_event(0x51, true, &down, false, false);
        let ended = latch.keyboard_event(0x51, false, &PhysicalKeys::default(), false, false);
        assert_eq!(
            ended.effects,
            vec![LatchEffect::HoldEnded {
                feature_id: "q".into()
            }]
        );
        assert!(!latch.latched_hold("q"));

        latch.keyboard_event(0x51, true, &down, false, false);
        let waiting = latch.keyboard_event(0x51, false, &down, false, false);
        let generation = match &waiting.effects[0] {
            LatchEffect::ScheduleRecheck {
                generation,
                attempt: 0,
                mouse: false,
                delay_ms: 32,
                ..
            } => *generation,
            other => panic!("expected the first wait, got {other:?}"),
        };
        assert!(latch.hold_still_active("q", &PhysicalKeys::default()));
        for attempt in 0..7 {
            let effects = latch.recheck("q", generation, attempt, false, &down);
            assert_eq!(
                effects,
                vec![LatchEffect::ScheduleRecheck {
                    feature_id: "q".into(),
                    generation,
                    attempt: attempt + 1,
                    mouse: false,
                    delay_ms: 32,
                }]
            );
        }
        assert_eq!(
            latch.recheck("q", generation, 7, false, &down),
            vec![LatchEffect::HoldEnded {
                feature_id: "q".into()
            }]
        );
        assert!(!latch.latched_hold("q"));
    }

    #[test]
    fn one_missed_reading_does_not_end_a_hold_and_reconcile_does_not_either() {
        let mut latch = hold_q();
        let down = q_down();
        latch.keyboard_event(0x51, true, &down, false, false);
        assert!(latch.hold_still_active("q", &PhysicalKeys::default()));
        let pending = latch.reconcile("q", &PhysicalKeys::default());
        assert!(pending.active && pending.effects.is_empty());
        assert!(latch.latched_hold("q"));
        let healed = latch.reconcile("q", &down);
        assert!(healed.active && healed.effects.is_empty());

        let mut mouse = HotkeyLatch::default();
        mouse.add_mouse("side", HotkeyBinding::key(VK_XBUTTON2), true);
        let mut held = PhysicalKeys::default();
        held.set(VK_XBUTTON2, true);
        mouse.mouse_event(VK_XBUTTON2, true, &held, false);
        let first = mouse.reconcile("side", &PhysicalKeys::default());
        assert!(first.active);
        assert!(matches!(
            first.effects.first(),
            Some(LatchEffect::ScheduleRecheck { mouse: true, .. })
        ));
        let second = mouse.reconcile("side", &PhysicalKeys::default());
        assert!(second.active && second.effects.is_empty());
        assert!(mouse.latched_hold("side"));
    }

    #[test]
    fn a_blocked_or_deferred_key_does_not_start_and_a_disarmed_toggle_only_swallows() {
        let mut latch = HotkeyLatch::default();
        latch.add_hold("held", HotkeyBinding::key(0x51));
        latch.add_toggle("toggled", HotkeyBinding::key(0x52));
        let mut keys = PhysicalKeys::default();
        keys.set(0x51, true);
        keys.set(0x52, true);
        let blocked = latch.keyboard_event(0x51, true, &keys, true, false);
        assert!(!blocked.swallow && blocked.effects.is_empty());
        let deferred = latch.keyboard_event(0x51, true, &keys, false, true);
        assert!(!deferred.swallow);
        assert!(!latch.latched_hold("held"));

        let fired = latch.keyboard_event(0x52, true, &keys, false, false);
        assert!(fired.swallow);
        assert_eq!(
            fired.effects,
            vec![LatchEffect::Triggered {
                feature_id: "toggled".into()
            }]
        );
        let swallowed = latch.keyboard_event(0x52, true, &keys, false, false);
        assert!(swallowed.swallow && swallowed.effects.is_empty());
        let rearmed = latch.keyboard_event(0x52, false, &PhysicalKeys::default(), true, false);
        assert!(!rearmed.swallow);
        let fired_again = latch.keyboard_event(0x52, true, &keys, false, false);
        assert_eq!(fired_again.effects.len(), 1);
    }

    #[test]
    fn extra_shift_blocks_a_plain_key_unless_the_binding_allows_it() {
        let mut strict = HotkeyLatch::default();
        strict.add_hold("plain", HotkeyBinding::key(0x51));
        let mut loose = HotkeyBinding::key(0x51);
        loose.allow_extra_modifiers = true;
        let mut latch = HotkeyLatch::default();
        latch.add_hold("loose", loose);
        let mut keys = q_down();
        keys.shift = true;
        assert!(
            !strict
                .keyboard_event(0x51, true, &keys, false, false)
                .swallow
        );
        let started = latch.keyboard_event(0x51, true, &keys, false, false);
        assert!(matches!(
            started.effects.first(),
            Some(LatchEffect::HoldStarted { .. })
        ));
        let mut required = HotkeyBinding::key(0x51);
        required.ctrl = true;
        let mut exact = HotkeyLatch::default();
        exact.add_toggle("ctrl", required);
        assert!(exact
            .keyboard_event(0x51, true, &keys, false, false)
            .effects
            .is_empty());
        keys.ctrl = true;
        keys.shift = false;
        assert!(matches!(
            exact
                .keyboard_event(0x51, true, &keys, false, false)
                .effects
                .first(),
            Some(LatchEffect::Triggered { .. })
        ));
    }

    #[test]
    fn a_mouse_hold_waits_but_a_second_press_does_not_cancel_that_wait() {
        let mut latch = HotkeyLatch::default();
        latch.add_mouse("side", HotkeyBinding::key(VK_XBUTTON2), true);
        let mut down = PhysicalKeys::default();
        down.set(VK_XBUTTON2, true);
        let started = latch.mouse_event(VK_XBUTTON2, true, &down, false);
        assert_eq!(started.effects.len(), 1);
        let waiting = latch.mouse_event(VK_XBUTTON2, false, &down, false);
        let generation = match &waiting.effects[0] {
            LatchEffect::ScheduleRecheck {
                generation,
                mouse: true,
                ..
            } => *generation,
            other => panic!("expected a mouse wait, got {other:?}"),
        };
        let repeat = latch.mouse_event(VK_XBUTTON2, true, &down, false);
        assert!(repeat.swallow && repeat.effects.is_empty());
        assert_eq!(
            latch.recheck("side", generation, 0, true, &PhysicalKeys::default()),
            vec![LatchEffect::HoldEnded {
                feature_id: "side".into()
            }]
        );
    }

    #[test]
    fn a_mouse_click_fires_once_and_its_release_clears_even_without_modifiers() {
        let mut binding = HotkeyBinding::key(VK_XBUTTON1);
        binding.alt = true;
        let mut latch = HotkeyLatch::default();
        latch.add_mouse("back", binding, false);
        let mut down = PhysicalKeys::default();
        down.set(VK_XBUTTON1, true);
        down.alt = true;
        let fired = latch.mouse_event(VK_XBUTTON1, true, &down, false);
        assert_eq!(
            fired.effects,
            vec![LatchEffect::Triggered {
                feature_id: "back".into()
            }]
        );
        let repeat = latch.mouse_event(VK_XBUTTON1, true, &down, false);
        assert!(repeat.swallow && repeat.effects.is_empty());
        let released = latch.mouse_event(VK_XBUTTON1, false, &PhysicalKeys::default(), false);
        assert!(released.swallow && released.effects.is_empty());
        let fired_again = latch.mouse_event(VK_XBUTTON1, true, &down, false);
        assert_eq!(fired_again.effects.len(), 1);
    }

    #[test]
    fn resetting_the_latch_rearms_a_toggle_and_drops_a_pending_hold() {
        let mut latch = HotkeyLatch::default();
        latch.add_hold("q", HotkeyBinding::key(0x51));
        latch.add_toggle("e", HotkeyBinding::key(0x45));
        latch.add_mouse("side", HotkeyBinding::key(VK_XBUTTON2), true);
        let mut keys = PhysicalKeys::default();
        keys.set(0x51, true);
        keys.set(0x45, true);
        keys.set(VK_XBUTTON2, true);
        latch.keyboard_event(0x51, true, &keys, false, false);
        latch.keyboard_event(0x45, true, &keys, false, false);
        latch.mouse_event(VK_XBUTTON2, true, &keys, false);
        let waiting = latch.keyboard_event(0x51, false, &keys, false, false);
        let generation = match &waiting.effects[0] {
            LatchEffect::ScheduleRecheck { generation, .. } => *generation,
            other => panic!("expected a wait, got {other:?}"),
        };
        latch.reset();
        assert!(!latch.latched_hold("q"));
        assert!(!latch.latched_hold("side"));
        assert!(latch.recheck("q", generation, 0, false, &keys).is_empty());
        let armed = latch.keyboard_event(0x45, true, &keys, false, false);
        assert!(matches!(
            armed.effects.first(),
            Some(LatchEffect::Triggered { .. })
        ));
        latch.keyboard_event(0x51, true, &keys, false, false);
        latch.release_keyboard_hook();
        assert!(!latch.latched_hold("q"));
        latch.mouse_event(VK_XBUTTON2, true, &keys, false);
        latch.release_mouse_hook();
        assert!(!latch.latched_hold("side"));
    }

    #[test]
    fn a_mouse_key_on_the_keyboard_hook_is_ignored_and_registration_uses_modifiers() {
        let mut latch = hold_q();
        let ignored =
            latch.keyboard_event(VK_LBUTTON, true, &PhysicalKeys::default(), false, false);
        assert!(!ignored.swallow);
        let mut shifted = HotkeyLatch::default();
        let mut binding = HotkeyBinding::key(0x51);
        binding.shift = true;
        shifted.add_toggle("shifted", binding);
        let mut keys = q_down();
        keys.shift = true;
        assert!(shifted.matches_registered(0x51, &keys));
        keys.shift = false;
        assert!(!shifted.matches_registered(0x51, &keys));
    }
}
