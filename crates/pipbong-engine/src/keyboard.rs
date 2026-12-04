//! Hardware scancode form of one key edge, matching `fillKeyboardInput`.
//! A known virtual key is sent as a set-1 scancode with `wVk` cleared.
//! An extended key, or a scancode whose high byte is set, also sets the extended flag.
//! An unknown virtual key keeps `wVk` and sends no scancode.
//! A normal tap waits 35 ms between down and up. A same-key pulse waits 30 ms
//! after the untracked release. Those waits are input pauses, not part of this record.

/// Milliseconds a key stays down during a tap (`kKeyTapHoldDelay`).
pub const KEY_TAP_HOLD_MS: u32 = 35;
/// Milliseconds after the untracked release of a key this run already holds (`kKeyPulseGapDelay`).
pub const KEY_PULSE_GAP_MS: u32 = 30;

/// One `INPUT_KEYBOARD` record. Timing is a separate input pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardInput {
    /// `wVk`. Zero when a scancode is used.
    pub virtual_key: u16,
    /// Low byte of `MAPVK_VK_TO_VSC_EX`.
    pub scan: u16,
    pub key_up: bool,
    pub scancode: bool,
    pub extended: bool,
}

pub fn keyboard_input(virtual_key: i64, down: bool) -> KeyboardInput {
    let scan_ex = virtual_key_to_scan_ex(virtual_key);
    let scan = (scan_ex & 0xFF) as u16;
    let extended = is_extended_virtual_key(virtual_key) || (scan_ex & 0xFF00) != 0;
    if scan != 0 {
        KeyboardInput {
            virtual_key: 0,
            scan,
            key_up: !down,
            scancode: true,
            extended,
        }
    } else {
        KeyboardInput {
            virtual_key: virtual_key as u16,
            scan: 0,
            key_up: !down,
            scancode: false,
            extended,
        }
    }
}

fn is_extended_virtual_key(virtual_key: i64) -> bool {
    matches!(
        virtual_key,
        0xA5 | 0xA3
            | 0x2D
            | 0x2E
            | 0x24
            | 0x23
            | 0x21
            | 0x22
            | 0x25
            | 0x26
            | 0x27
            | 0x28
            | 0x90
            | 0x03
            | 0x2C
            | 0x6F
            | 0x5D
    )
}

/// Windows `MapVirtualKeyW(..., MAPVK_VK_TO_VSC_EX)` for the US set-1 table.
/// The high byte is `0xE0` when the scancode itself is extended.
fn virtual_key_to_scan_ex(virtual_key: i64) -> u32 {
    match virtual_key {
        0x08 => 0x0E,
        0x09 => 0x0F,
        0x0D => 0x1C,
        0x10 | 0xA0 => 0x2A,
        0x11 | 0xA2 => 0x1D,
        0x12 | 0xA4 => 0x38,
        0x13 => 0x45,
        0x14 => 0x3A,
        0x1B => 0x01,
        0x20 => 0x39,
        0x21 => 0xE049,
        0x22 => 0xE051,
        0x23 => 0xE04F,
        0x24 => 0xE047,
        0x25 => 0xE04B,
        0x26 => 0xE048,
        0x27 => 0xE04D,
        0x28 => 0xE050,
        0x2C => 0xE037,
        0x2D => 0xE052,
        0x2E => 0xE053,
        0x30 => 0x0B,
        0x31 => 0x02,
        0x32 => 0x03,
        0x33 => 0x04,
        0x34 => 0x05,
        0x35 => 0x06,
        0x36 => 0x07,
        0x37 => 0x08,
        0x38 => 0x09,
        0x39 => 0x0A,
        0x5B => 0xE05B,
        0x5C => 0xE05C,
        0x5D => 0xE05D,
        0x60 => 0x52,
        0x61 => 0x4F,
        0x62 => 0x50,
        0x63 => 0x51,
        0x64 => 0x4B,
        0x65 => 0x4C,
        0x66 => 0x4D,
        0x67 => 0x47,
        0x68 => 0x48,
        0x69 => 0x49,
        0x6A => 0x37,
        0x6B => 0x4E,
        0x6D => 0x4A,
        0x6E => 0x53,
        0x6F => 0xE035,
        0x70 => 0x3B,
        0x71 => 0x3C,
        0x72 => 0x3D,
        0x73 => 0x3E,
        0x74 => 0x3F,
        0x75 => 0x40,
        0x76 => 0x41,
        0x77 => 0x42,
        0x78 => 0x43,
        0x79 => 0x44,
        0x7A => 0x57,
        0x7B => 0x58,
        0x90 => 0xE045,
        0x91 => 0x46,
        0xA1 => 0x36,
        0xA3 => 0xE01D,
        0xA5 => 0xE038,
        0xBA => 0x27,
        0xBB => 0x0D,
        0xBC => 0x33,
        0xBD => 0x0C,
        0xBE => 0x34,
        0xBF => 0x35,
        0xC0 => 0x29,
        0xDB => 0x1A,
        0xDC => 0x2B,
        0xDD => 0x1B,
        0xDE => 0x28,
        key @ 0x41..=0x5A => LETTER_SCANS[(key - 0x41) as usize],
        _ => 0,
    }
}

const LETTER_SCANS: [u32; 26] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
    0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_and_arrow_and_unknown_keys_choose_scancode_or_virtual_key() {
        let down = keyboard_input(b'Q' as i64, true);
        assert_eq!(down.virtual_key, 0);
        assert_eq!(down.scan, 0x10);
        assert!(down.scancode);
        assert!(!down.extended);
        assert!(!down.key_up);
        let up = keyboard_input(b'Q' as i64, false);
        assert!(up.key_up);
        assert_eq!(up.scan, 0x10);

        let left = keyboard_input(0x25, true);
        assert_eq!(left.scan, 0x4B);
        assert!(left.extended);
        assert_eq!(left.virtual_key, 0);

        let right_ctrl = keyboard_input(0xA3, false);
        assert_eq!(right_ctrl.scan, 0x1D);
        assert!(right_ctrl.extended);
        assert!(right_ctrl.key_up);
        let left_ctrl = keyboard_input(0xA2, true);
        assert_eq!(left_ctrl.scan, 0x1D);
        assert!(!left_ctrl.extended);

        let unknown = keyboard_input(0xE8, true);
        assert_eq!(unknown.virtual_key, 0xE8);
        assert_eq!(unknown.scan, 0);
        assert!(!unknown.scancode);
        assert!(!unknown.extended);
    }
}
