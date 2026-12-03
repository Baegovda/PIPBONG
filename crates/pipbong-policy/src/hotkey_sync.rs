//! Which hotkeys to register. The host still installs the Windows hooks.
//! An unchanged set of enabled bindings is left alone. A hold key is watched
//! for press and release, and every other keyboard key is a toggle. A mouse
//! button is never registered as a keyboard key.

use crate::hotkey_latch::{is_mouse_virtual_key, HotkeyBinding, HotkeyLatch};
use crate::FeatureRunMode;

pub const ACCESS_DENIED: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySource {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub virtual_key: i32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub allow_extra_modifiers: bool,
    pub run_mode: FeatureRunMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookPorts {
    pub host_present: bool,
    pub keyboard_hook_installed: bool,
    pub mouse_hook_installed: bool,
    pub toggle_fallback_ok: Vec<bool>,
    pub toggle_fallback_error: Vec<u32>,
}

impl Default for HookPorts {
    fn default() -> Self {
        Self {
            host_present: true,
            keyboard_hook_installed: true,
            mouse_hook_installed: true,
            toggle_fallback_ok: Vec::new(),
            toggle_fallback_error: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationFailure {
    pub feature_id: String,
    pub name: String,
    pub win32_error: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackHotkey {
    pub id: i32,
    pub feature_id: String,
    pub virtual_key: i32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub registered: bool,
}

pub struct HotkeyRegistration {
    pub fingerprint: String,
    pub latch: HotkeyLatch,
    pub install_keyboard_hook: bool,
    pub install_mouse_hook: bool,
    pub fallback: Vec<FallbackHotkey>,
    pub failures: Vec<RegistrationFailure>,
}

pub enum HotkeySync {
    Unchanged,
    Applied(HotkeyRegistration),
}

pub fn hotkey_fingerprint(features: &[HotkeySource]) -> String {
    let mut fingerprint = String::new();
    for feature in features {
        if !feature.enabled || feature.virtual_key == 0 {
            continue;
        }
        fingerprint.push_str(&feature.id);
        fingerprint.push('|');
        fingerprint.push_str(&feature.virtual_key.to_string());
        fingerprint.push(if feature.ctrl { 'C' } else { 'c' });
        fingerprint.push(if feature.alt { 'A' } else { 'a' });
        fingerprint.push(if feature.shift { 'S' } else { 's' });
        fingerprint.push(if is_mouse_virtual_key(feature.virtual_key) {
            'M'
        } else {
            'K'
        });
        fingerprint.push(if feature.allow_extra_modifiers {
            '1'
        } else {
            '0'
        });
        fingerprint.push(run_mode_byte(feature.run_mode) as char);
        fingerprint.push(';');
    }
    fingerprint
}

pub fn sync_hotkeys(
    features: &[HotkeySource],
    previous_fingerprint: &str,
    ports: &HookPorts,
) -> HotkeySync {
    let fingerprint = hotkey_fingerprint(features);
    if fingerprint == previous_fingerprint {
        return HotkeySync::Unchanged;
    }
    if !ports.host_present {
        return HotkeySync::Applied(HotkeyRegistration {
            fingerprint,
            latch: HotkeyLatch::default(),
            install_keyboard_hook: false,
            install_mouse_hook: false,
            fallback: Vec::new(),
            failures: Vec::new(),
        });
    }

    let mut latch = HotkeyLatch::default();
    let mut toggles = Vec::new();
    let mut holds = Vec::new();
    let mut mice = Vec::new();
    for feature in features {
        if !feature.enabled || feature.virtual_key == 0 {
            continue;
        }
        let binding = HotkeyBinding {
            virtual_key: feature.virtual_key,
            ctrl: feature.ctrl,
            alt: feature.alt,
            shift: feature.shift,
            allow_extra_modifiers: feature.allow_extra_modifiers,
        };
        let hold = feature.run_mode == FeatureRunMode::Hold;
        if is_mouse_virtual_key(feature.virtual_key) {
            latch.add_mouse(feature.id.clone(), binding, hold);
            mice.push(feature);
            continue;
        }
        if hold {
            latch.add_hold(feature.id.clone(), binding);
            holds.push(feature);
            continue;
        }
        latch.add_toggle(feature.id.clone(), binding);
        toggles.push(feature);
    }

    let install_keyboard_hook = !holds.is_empty() || !toggles.is_empty();
    let install_mouse_hook = !mice.is_empty();
    let keyboard_installed = install_keyboard_hook && ports.keyboard_hook_installed;
    let mouse_installed = install_mouse_hook && ports.mouse_hook_installed;
    let mut fallback = Vec::new();
    let mut failures = Vec::new();
    if install_keyboard_hook && !keyboard_installed {
        let mut next_id = 1;
        for (index, feature) in toggles.iter().enumerate() {
            let registered = ports
                .toggle_fallback_ok
                .get(index)
                .copied()
                .unwrap_or(false);
            fallback.push(FallbackHotkey {
                id: next_id,
                feature_id: feature.id.clone(),
                virtual_key: feature.virtual_key,
                ctrl: feature.ctrl,
                alt: feature.alt,
                shift: feature.shift,
                registered,
            });
            if !registered {
                let error = ports.toggle_fallback_error.get(index).copied().unwrap_or(0);
                failures.push(failure(feature, error));
            }
            next_id += 1;
        }
        for feature in &holds {
            failures.push(failure(feature, ACCESS_DENIED));
        }
    }
    if install_mouse_hook && !mouse_installed {
        for feature in &mice {
            failures.push(failure(feature, ACCESS_DENIED));
        }
    }

    HotkeySync::Applied(HotkeyRegistration {
        fingerprint,
        latch,
        install_keyboard_hook,
        install_mouse_hook,
        fallback,
        failures,
    })
}

fn failure(feature: &HotkeySource, win32_error: u32) -> RegistrationFailure {
    RegistrationFailure {
        feature_id: feature.id.clone(),
        name: feature.name.clone(),
        win32_error,
    }
}

fn run_mode_byte(mode: FeatureRunMode) -> u8 {
    match mode {
        FeatureRunMode::Hold => 0,
        FeatureRunMode::RepeatInfinite => 1,
        FeatureRunMode::RepeatCount => 2,
        FeatureRunMode::Trigger => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey_latch::{LatchEffect, PhysicalKeys, VK_XBUTTON1, VK_XBUTTON2};

    fn source(id: &str, vk: i32, mode: FeatureRunMode) -> HotkeySource {
        HotkeySource {
            id: id.into(),
            name: id.into(),
            enabled: true,
            virtual_key: vk,
            ctrl: false,
            alt: false,
            shift: false,
            allow_extra_modifiers: false,
            run_mode: mode,
        }
    }

    fn keys(vk: i32) -> PhysicalKeys {
        let mut keys = PhysicalKeys::default();
        keys.set(vk, true);
        keys
    }

    #[test]
    fn the_fingerprint_skips_a_disabled_or_empty_binding_and_records_the_mode_byte() {
        let mut disabled = source("off", 0x51, FeatureRunMode::Hold);
        disabled.enabled = false;
        let mut empty = source("blank", 0, FeatureRunMode::RepeatCount);
        empty.name = "blank".into();
        let features = [
            disabled,
            source("q", 0x51, FeatureRunMode::Hold),
            empty,
            source("e", 0x45, FeatureRunMode::RepeatCount),
        ];
        let bytes = hotkey_fingerprint(&features).into_bytes();
        assert_eq!(bytes, b"q|81casK0\0;e|69casK0\x02;");
    }

    #[test]
    fn the_same_bindings_are_not_registered_again() {
        let features = [source("q", 0x51, FeatureRunMode::Hold)];
        let first = sync_hotkeys(&features, "", &HookPorts::default());
        let fingerprint = match first {
            HotkeySync::Applied(applied) => applied.fingerprint,
            HotkeySync::Unchanged => panic!("the first set must be registered"),
        };
        assert!(matches!(
            sync_hotkeys(&features, &fingerprint, &HookPorts::default()),
            HotkeySync::Unchanged
        ));
    }

    #[test]
    fn a_hold_key_a_toggle_and_a_mouse_button_take_different_paths() {
        let features = [
            source("q", 0x51, FeatureRunMode::Hold),
            source("e", 0x45, FeatureRunMode::Trigger),
            source("side", VK_XBUTTON2, FeatureRunMode::Hold),
            source("back", VK_XBUTTON1, FeatureRunMode::RepeatCount),
        ];
        let HotkeySync::Applied(applied) = sync_hotkeys(&features, "", &HookPorts::default())
        else {
            panic!("expected a registration");
        };
        assert!(applied.install_keyboard_hook && applied.install_mouse_hook);
        assert!(applied.fallback.is_empty() && applied.failures.is_empty());
        let mut latch = applied.latch;
        assert!(matches!(
            latch
                .keyboard_event(0x51, true, &keys(0x51), false, false)
                .effects
                .first(),
            Some(LatchEffect::HoldStarted { .. })
        ));
        assert!(matches!(
            latch
                .keyboard_event(0x45, true, &keys(0x45), false, false)
                .effects
                .first(),
            Some(LatchEffect::Triggered { .. })
        ));
        assert!(matches!(
            latch
                .mouse_event(VK_XBUTTON2, true, &keys(VK_XBUTTON2), false)
                .effects
                .first(),
            Some(LatchEffect::HoldStarted { .. })
        ));
        assert!(matches!(
            latch
                .mouse_event(VK_XBUTTON1, true, &keys(VK_XBUTTON1), false)
                .effects
                .first(),
            Some(LatchEffect::Triggered { .. })
        ));
    }

    #[test]
    fn a_missing_keyboard_hook_numbers_toggle_fallbacks_and_refuses_holds() {
        let features = [
            source("once", 0x45, FeatureRunMode::RepeatCount),
            source("held", 0x51, FeatureRunMode::Hold),
            source("again", 0x52, FeatureRunMode::RepeatInfinite),
        ];
        let ports = HookPorts {
            keyboard_hook_installed: false,
            toggle_fallback_ok: vec![false, true],
            toggle_fallback_error: vec![87, 0],
            ..HookPorts::default()
        };
        let HotkeySync::Applied(mut applied) = sync_hotkeys(&features, "", &ports) else {
            panic!("expected a registration");
        };
        assert!(applied.install_keyboard_hook);
        assert_eq!(
            applied.fallback,
            vec![
                FallbackHotkey {
                    id: 1,
                    feature_id: "once".into(),
                    virtual_key: 0x45,
                    ctrl: false,
                    alt: false,
                    shift: false,
                    registered: false,
                },
                FallbackHotkey {
                    id: 2,
                    feature_id: "again".into(),
                    virtual_key: 0x52,
                    ctrl: false,
                    alt: false,
                    shift: false,
                    registered: true,
                },
            ]
        );
        assert_eq!(
            applied.failures,
            vec![
                RegistrationFailure {
                    feature_id: "once".into(),
                    name: "once".into(),
                    win32_error: 87,
                },
                RegistrationFailure {
                    feature_id: "held".into(),
                    name: "held".into(),
                    win32_error: ACCESS_DENIED,
                },
            ]
        );
        assert!(
            applied
                .latch
                .keyboard_event(0x51, true, &keys(0x51), false, false)
                .swallow
        );
    }

    #[test]
    fn a_missing_mouse_hook_refuses_every_mouse_binding() {
        let features = [
            source("q", 0x51, FeatureRunMode::RepeatCount),
            source("side", VK_XBUTTON2, FeatureRunMode::Hold),
        ];
        let ports = HookPorts {
            mouse_hook_installed: false,
            ..HookPorts::default()
        };
        let HotkeySync::Applied(applied) = sync_hotkeys(&features, "", &ports) else {
            panic!("expected a registration");
        };
        assert!(applied.install_keyboard_hook && applied.install_mouse_hook);
        assert!(applied.fallback.is_empty());
        assert_eq!(applied.failures.len(), 1);
        assert_eq!(applied.failures[0].feature_id, "side");
        assert_eq!(applied.failures[0].win32_error, ACCESS_DENIED);
    }

    #[test]
    fn a_missing_host_remembers_the_set_and_registers_nothing() {
        let features = [source("q", 0x51, FeatureRunMode::Hold)];
        let ports = HookPorts {
            host_present: false,
            ..HookPorts::default()
        };
        let HotkeySync::Applied(mut applied) = sync_hotkeys(&features, "", &ports) else {
            panic!("expected a registration");
        };
        assert!(!applied.install_keyboard_hook);
        assert!(applied.failures.is_empty());
        assert!(
            !applied
                .latch
                .keyboard_event(0x51, true, &keys(0x51), false, false)
                .swallow
        );
        assert!(matches!(
            sync_hotkeys(&features, &applied.fingerprint, &ports),
            HotkeySync::Unchanged
        ));
    }
}
