//! Hold-hotkey release routing from `SessionInputCleanupController`.
//! The started hotkey and the locked window are copied before later edits.
//! A mouse button is posted to that window only when this run injected it and
//! the found window still matches. Otherwise the release is a global cleanup.
//! A mouse release posted to the window checks the process twice, clears that
//! button's key-state bit, and keeps the side-button identity in the high word.
//! A failed check or post falls back to one untracked button-up. A keyboard
//! hotkey is one untracked key-up, and a modifier the user is still holding is
//! left down. Real `PostMessage` and `SendInput` stay outside this crate.

use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldReleaseOutcome {
    Duplicate,
    Unavailable,
    NotInjected,
    TargetAttempted,
    CleanupAttempted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowBinding {
    pub title: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetWindow {
    pub hwnd: u64,
    pub process_id: u64,
    pub title: String,
    pub path: String,
    pub visible: bool,
}

/// Marks copied from the run when the hold ends. A tap leaves the button or
/// key here after the held set is empty.
#[derive(Debug, Clone, Default)]
pub struct InjectedMarks {
    pub keys: HashSet<i64>,
    pub buttons: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct HoldReleaseSession {
    pub hold_mode: bool,
    pub released: bool,
    pub binding_captured: bool,
    pub hotkey_virtual_key: i64,
    pub locked_title: String,
    pub locked_path: String,
    pub prepared_title: String,
    pub prepared_path: String,
    pub restore_mouse_on_end: bool,
    pub has_run_start_cursor: bool,
    pub run_start_cursor: (i32, i32),
    pub injected: Option<InjectedMarks>,
}

impl HoldReleaseSession {
    pub fn bind(&mut self, hotkey_virtual_key: i64) {
        self.binding_captured = true;
        self.hotkey_virtual_key = hotkey_virtual_key;
    }
}

pub trait HoldReleasePorts {
    fn has_find(&self) -> bool {
        true
    }
    fn has_release(&self) -> bool {
        true
    }
    fn has_cleanup(&self) -> bool {
        true
    }
    fn has_cursor(&self) -> bool {
        true
    }
    fn has_move(&self) -> bool {
        true
    }
    fn find(&mut self, binding: &WindowBinding) -> Option<TargetWindow>;
    fn release(&mut self, window: &TargetWindow, key: i64);
    fn cleanup(&mut self, key: i64);
    fn cursor(&mut self) -> Option<(i32, i32)>;
    fn move_cursor(&mut self, point: (i32, i32));
}

pub fn release_hold<P: HoldReleasePorts>(
    session: &mut HoldReleaseSession,
    ports: &mut P,
) -> HoldReleaseOutcome {
    if !session.hold_mode {
        return HoldReleaseOutcome::Unavailable;
    }
    if session.released {
        return HoldReleaseOutcome::Duplicate;
    }
    if !session.binding_captured || session.injected.is_none() {
        return HoldReleaseOutcome::Unavailable;
    }
    let key = session.hotkey_virtual_key;
    session.released = true;
    if key <= 0 || !was_injected(session, key) {
        return HoldReleaseOutcome::NotInjected;
    }
    let binding = window_binding(session);
    if mouse_button(key).is_some()
        && ports.has_find()
        && (!binding.title.is_empty() || !binding.path.is_empty())
    {
        if let Some(target) = ports.find(&binding) {
            if window_matches(&target, &binding) && ports.has_release() {
                ports.release(&target, key);
                return HoldReleaseOutcome::TargetAttempted;
            }
        }
    }
    if !ports.has_cleanup() {
        return HoldReleaseOutcome::Unavailable;
    }
    ports.cleanup(key);
    HoldReleaseOutcome::CleanupAttempted
}

pub fn capture_cursor<P: HoldReleasePorts>(session: &mut HoldReleaseSession, ports: &mut P) {
    session.has_run_start_cursor = false;
    if !session.restore_mouse_on_end || !ports.has_cursor() {
        return;
    }
    if let Some(point) = ports.cursor() {
        session.run_start_cursor = point;
        session.has_run_start_cursor = true;
    }
}

pub fn restore_cursor<P: HoldReleasePorts>(session: &HoldReleaseSession, ports: &mut P) {
    if session.has_run_start_cursor && ports.has_move() {
        ports.move_cursor(session.run_start_cursor);
    }
}

fn was_injected(session: &HoldReleaseSession, key: i64) -> bool {
    let Some(marks) = session.injected.as_ref() else {
        return false;
    };
    if let Some(button) = mouse_button(key) {
        return marks.buttons.contains(button);
    }
    marks.keys.contains(&key)
}

fn window_binding(session: &HoldReleaseSession) -> WindowBinding {
    let mut binding = WindowBinding {
        title: session.locked_title.clone(),
        path: session.locked_path.clone(),
    };
    if binding.title.is_empty() && binding.path.is_empty() {
        return WindowBinding {
            title: session.prepared_title.clone(),
            path: session.prepared_path.clone(),
        };
    }
    if binding.path.is_empty() && binding.title == session.prepared_title {
        binding.path = session.prepared_path.clone();
    }
    binding
}

fn mouse_button(key: i64) -> Option<&'static str> {
    match key {
        0x01 => Some("Left"),
        0x02 => Some("Right"),
        0x04 => Some("Middle"),
        0x05 => Some("Back"),
        0x06 => Some("Forward"),
        _ => None,
    }
}

fn window_matches(window: &TargetWindow, binding: &WindowBinding) -> bool {
    if window.hwnd == 0 || window.process_id == 0 || !window.visible {
        return false;
    }
    if !binding.path.is_empty() {
        return clean_path(&window.path).eq_ignore_ascii_case(&clean_path(&binding.path));
    }
    !binding.title.is_empty()
        && window
            .title
            .to_ascii_lowercase()
            .contains(&binding.title.to_ascii_lowercase())
}

const VK_LBUTTON: i64 = 0x01;
const VK_RBUTTON: i64 = 0x02;
const VK_MBUTTON: i64 = 0x04;
const VK_XBUTTON1: i64 = 0x05;
const VK_XBUTTON2: i64 = 0x06;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONUP: u32 = 0x0207;
const WM_XBUTTONUP: u32 = 0x020C;
const MK_LBUTTON: u32 = 0x0001;
const MK_RBUTTON: u32 = 0x0002;
const MK_SHIFT: u32 = 0x0004;
const MK_CONTROL: u32 = 0x0008;
const MK_MBUTTON: u32 = 0x0010;
const WM_MOUSEMOVE: u32 = 0x0200;
const MK_XBUTTON1: u32 = 0x0020;
const MK_XBUTTON2: u32 = 0x0040;
const XBUTTON1: u32 = 1;
const XBUTTON2: u32 = 2;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_XUP: u32 = 0x0100;

pub trait HoldTargetBackend {
    fn validate(&mut self, hwnd: u64, process_id: u64, path: &str) -> bool;
    fn client_point(&mut self, hwnd: u64) -> Option<(i32, i32)>;
    fn mouse_state(&self) -> u32 {
        mouse_move_key_state(
            self.key_down(0x10) || self.key_down(0xA0) || self.key_down(0xA1),
            self.key_down(0x11) || self.key_down(0xA2) || self.key_down(0xA3),
            self.key_down(0x01),
            self.key_down(0x02),
            self.key_down(0x04),
        )
    }
    fn key_down(&self, virtual_key: i64) -> bool;
    fn post(&mut self, hwnd: u64, message: u32, keys: u32, position: u32) -> bool;
    fn record_mouse_up(&mut self, flags: u32, mouse_data: u32);
    fn record_key_up(&mut self, virtual_key: i64);
}

/// Post a mouse-up into the target window, or record one untracked release
/// when the window no longer matches. A keyboard hotkey never posts.
pub fn release_to_target<B: HoldTargetBackend>(
    backend: &mut B,
    hwnd: u64,
    virtual_key: i64,
    process_id: u64,
    path: &str,
) {
    if !is_mouse_vk(virtual_key) {
        force_key_up(backend, virtual_key);
        return;
    }
    if !backend.validate(hwnd, process_id, path) {
        force_mouse_up(backend, virtual_key);
        return;
    }
    let Some((x, y)) = backend.client_point(hwnd) else {
        force_mouse_up(backend, virtual_key);
        return;
    };
    if !backend.validate(hwnd, process_id, path) {
        force_mouse_up(backend, virtual_key);
        return;
    }
    let (message, keys) = mouse_up_message(virtual_key, backend.mouse_state());
    let position = pack_words(x as u16, y as u16);
    if !backend.post(hwnd, message, keys, position) {
        force_mouse_up(backend, virtual_key);
    }
}

fn is_mouse_vk(virtual_key: i64) -> bool {
    matches!(
        virtual_key,
        VK_LBUTTON | VK_RBUTTON | VK_MBUTTON | VK_XBUTTON1 | VK_XBUTTON2
    )
}

fn mouse_up_message(virtual_key: i64, state: u32) -> (u32, u32) {
    match virtual_key {
        VK_LBUTTON => (WM_LBUTTONUP, state & !MK_LBUTTON),
        VK_RBUTTON => (WM_RBUTTONUP, state & !MK_RBUTTON),
        VK_MBUTTON => (WM_MBUTTONUP, state & !MK_MBUTTON),
        VK_XBUTTON1 => (
            WM_XBUTTONUP,
            pack_words((state & !MK_XBUTTON1) as u16, XBUTTON1 as u16),
        ),
        _ => (
            WM_XBUTTONUP,
            pack_words((state & !MK_XBUTTON2) as u16, XBUTTON2 as u16),
        ),
    }
}

fn force_mouse_up<B: HoldTargetBackend>(backend: &mut B, virtual_key: i64) {
    let (flags, mouse_data) = match virtual_key {
        VK_RBUTTON => (MOUSEEVENTF_RIGHTUP, 0),
        VK_MBUTTON => (MOUSEEVENTF_MIDDLEUP, 0),
        VK_XBUTTON1 => (MOUSEEVENTF_XUP, XBUTTON1),
        VK_XBUTTON2 => (MOUSEEVENTF_XUP, XBUTTON2),
        _ => (MOUSEEVENTF_LEFTUP, 0),
    };
    backend.record_mouse_up(flags, mouse_data);
}

fn force_key_up<B: HoldTargetBackend>(backend: &mut B, virtual_key: i64) {
    if is_modifier_vk(virtual_key) && modifier_family_down(backend, virtual_key) {
        return;
    }
    backend.record_key_up(virtual_key);
}

fn is_modifier_vk(virtual_key: i64) -> bool {
    matches!(
        virtual_key,
        0x10 | 0xA0 | 0xA1 | 0x11 | 0xA2 | 0xA3 | 0x12 | 0xA4 | 0xA5
    )
}

fn modifier_family_down<B: HoldTargetBackend>(backend: &B, virtual_key: i64) -> bool {
    let family: &[i64] = match virtual_key {
        0x10 | 0xA0 | 0xA1 => &[0x10, 0xA0, 0xA1],
        0x11 | 0xA2 | 0xA3 => &[0x11, 0xA2, 0xA3],
        0x12 | 0xA4 | 0xA5 => &[0x12, 0xA4, 0xA5],
        _ => return false,
    };
    family.iter().any(|key| backend.key_down(*key))
}

/// Key-state word for `WM_MOUSEMOVE` and a hold-button release.
/// Alt and the side buttons are not part of this word.
pub fn mouse_move_key_state(shift: bool, ctrl: bool, left: bool, right: bool, middle: bool) -> u32 {
    let mut state = 0;
    if shift {
        state |= MK_SHIFT;
    }
    if ctrl {
        state |= MK_CONTROL;
    }
    if left {
        state |= MK_LBUTTON;
    }
    if right {
        state |= MK_RBUTTON;
    }
    if middle {
        state |= MK_MBUTTON;
    }
    state
}

pub(crate) fn client_move_lparam(x: i64, y: i64) -> u32 {
    pack_words(x as u16, y as u16)
}

pub(crate) const MOUSE_MOVE_MESSAGE: u32 = WM_MOUSEMOVE;

fn pack_words(low: u16, high: u16) -> u32 {
    (u32::from(high) << 16) | u32::from(low)
}

fn clean_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut out = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if out.last().is_some_and(|last: &&str| !last.ends_with(':')) {
                out.pop();
            }
            continue;
        }
        out.push(part);
    }
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ports {
        candidate: Option<TargetWindow>,
        finds: i32,
        releases: i32,
        cleanups: i32,
        moves: i32,
        last_key: i64,
        searched: WindowBinding,
        moved: (i32, i32),
    }

    impl HoldReleasePorts for Ports {
        fn find(&mut self, binding: &WindowBinding) -> Option<TargetWindow> {
            self.finds += 1;
            self.searched = binding.clone();
            self.candidate.clone()
        }
        fn release(&mut self, _window: &TargetWindow, key: i64) {
            self.releases += 1;
            self.last_key = key;
        }
        fn cleanup(&mut self, key: i64) {
            self.cleanups += 1;
            self.last_key = key;
        }
        fn cursor(&mut self) -> Option<(i32, i32)> {
            Some((-2010, 250))
        }
        fn move_cursor(&mut self, point: (i32, i32)) {
            self.moves += 1;
            self.moved = point;
        }
    }

    fn marks_back() -> InjectedMarks {
        let mut marks = InjectedMarks::default();
        marks.buttons.insert("Back".into());
        marks
    }

    fn started() -> HoldReleaseSession {
        let mut session = HoldReleaseSession {
            hold_mode: true,
            released: false,
            binding_captured: false,
            hotkey_virtual_key: 0,
            locked_title: "Owner".into(),
            locked_path: "c:/apps/owner.EXE".into(),
            prepared_title: "wrong active".into(),
            prepared_path: "wrong.exe".into(),
            restore_mouse_on_end: false,
            has_run_start_cursor: false,
            run_start_cursor: (0, 0),
            injected: Some(marks_back()),
        };
        session.bind(0x05);
        session
    }

    #[test]
    fn hold_release_keeps_the_started_hotkey_and_locked_window() {
        let mut ports = Ports {
            candidate: Some(TargetWindow {
                hwnd: 1,
                process_id: 44,
                title: "renamed owner".into(),
                path: "C:\\Apps\\Owner.exe".into(),
                visible: true,
            }),
            finds: 0,
            releases: 0,
            cleanups: 0,
            moves: 0,
            last_key: 0,
            searched: WindowBinding {
                title: String::new(),
                path: String::new(),
            },
            moved: (0, 0),
        };
        let mut session = started();
        session.hotkey_virtual_key = 0x01;
        session.bind(0x05);
        assert_eq!(
            release_hold(&mut session, &mut ports),
            HoldReleaseOutcome::TargetAttempted
        );
        assert_eq!(ports.last_key, 0x05);
        assert_eq!(ports.releases, 1);
        assert_eq!(ports.finds, 1);
        assert_eq!(ports.cleanups, 0);
        assert_eq!(ports.searched.title, "Owner");
        assert_eq!(ports.searched.path, "c:/apps/owner.EXE");
        assert_eq!(
            release_hold(&mut session, &mut ports),
            HoldReleaseOutcome::Duplicate
        );
        assert_eq!(ports.releases, 1);

        let mut mismatch = started();
        ports.candidate.as_mut().unwrap().path = "other.exe".into();
        assert_eq!(
            release_hold(&mut mismatch, &mut ports),
            HoldReleaseOutcome::CleanupAttempted
        );
        assert_eq!(ports.releases, 1);
        assert_eq!(ports.cleanups, 1);

        let mut absent = started();
        ports.candidate = None;
        release_hold(&mut absent, &mut ports);
        assert_eq!(ports.releases, 1);
        assert_eq!(ports.cleanups, 2);

        let mut legacy = started();
        legacy.locked_title.clear();
        legacy.locked_path.clear();
        legacy.prepared_title = "Owner".into();
        legacy.prepared_path = "C:/Apps/Owner.exe".into();
        ports.candidate = Some(TargetWindow {
            hwnd: 1,
            process_id: 44,
            title: "Owner".into(),
            path: "C:/Apps/Owner.exe".into(),
            visible: true,
        });
        release_hold(&mut legacy, &mut ports);
        assert_eq!(ports.releases, 2);
        assert_eq!(ports.searched.title, "Owner");

        let mut constrained = started();
        constrained.locked_path.clear();
        constrained.prepared_title = "Owner".into();
        constrained.prepared_path = "C:/Apps/Owner.exe".into();
        ports.candidate.as_mut().unwrap().path = "foreign.exe".into();
        let releases = ports.releases;
        release_hold(&mut constrained, &mut ports);
        assert_eq!(ports.releases, releases);
        assert_eq!(ports.searched.path, "C:/Apps/Owner.exe");

        let mut unowned = started();
        unowned.injected = Some(InjectedMarks::default());
        let calls = ports.finds + ports.releases + ports.cleanups;
        assert_eq!(
            release_hold(&mut unowned, &mut ports),
            HoldReleaseOutcome::NotInjected
        );
        assert_eq!(ports.finds + ports.releases + ports.cleanups, calls);

        let mut key = started();
        key.hotkey_virtual_key = b'A' as i64;
        key.injected.as_mut().unwrap().keys.insert(b'A' as i64);
        let finds = ports.finds;
        release_hold(&mut key, &mut ports);
        assert_eq!(ports.finds, finds);
        assert_eq!(ports.last_key, b'A' as i64);
        assert_eq!(ports.cleanups, 4);

        let mut empty = started();
        empty.binding_captured = false;
        assert_eq!(
            release_hold(&mut empty, &mut ports),
            HoldReleaseOutcome::Unavailable
        );
        assert!(!empty.released);

        let mut cursor = started();
        cursor.has_run_start_cursor = true;
        capture_cursor(&mut cursor, &mut ports);
        assert!(!cursor.has_run_start_cursor);
        cursor.restore_mouse_on_end = true;
        capture_cursor(&mut cursor, &mut ports);
        restore_cursor(&cursor, &mut ports);
        assert_eq!(ports.moves, 1);
        assert_eq!(ports.moved, (-2010, 250));
    }

    struct Native {
        valid: bool,
        point_ok: bool,
        replace_on_point: bool,
        posted_ok: bool,
        held: i64,
        validations: i32,
        posts: Vec<(u64, u32, u32, u32)>,
        mouse: Vec<(u32, u32)>,
        keys: Vec<i64>,
    }

    impl HoldTargetBackend for Native {
        fn validate(&mut self, hwnd: u64, process_id: u64, path: &str) -> bool {
            self.validations += 1;
            self.valid && hwnd == 77 && process_id == 44 && path == "owner.exe"
        }
        fn client_point(&mut self, _hwnd: u64) -> Option<(i32, i32)> {
            if self.replace_on_point {
                self.valid = false;
            }
            if self.point_ok {
                Some((-23, 45))
            } else {
                None
            }
        }
        fn mouse_state(&self) -> u32 {
            MK_CONTROL | MK_SHIFT | MK_LBUTTON | MK_RBUTTON | MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2
        }
        fn key_down(&self, virtual_key: i64) -> bool {
            self.held != 0 && virtual_key == self.held
        }
        fn post(&mut self, hwnd: u64, message: u32, keys: u32, position: u32) -> bool {
            self.posts.push((hwnd, message, keys, position));
            self.posted_ok
        }
        fn record_mouse_up(&mut self, flags: u32, mouse_data: u32) {
            self.mouse.push((flags, mouse_data));
        }
        fn record_key_up(&mut self, virtual_key: i64) {
            self.keys.push(virtual_key);
        }
    }

    struct Derived {
        down: Vec<i64>,
        posts: Vec<u32>,
    }

    impl HoldTargetBackend for Derived {
        fn validate(&mut self, _hwnd: u64, _process_id: u64, _path: &str) -> bool {
            true
        }
        fn client_point(&mut self, _hwnd: u64) -> Option<(i32, i32)> {
            Some((4, 5))
        }
        fn key_down(&self, virtual_key: i64) -> bool {
            self.down.contains(&virtual_key)
        }
        fn post(&mut self, _hwnd: u64, _message: u32, keys: u32, _position: u32) -> bool {
            self.posts.push(keys);
            true
        }
        fn record_mouse_up(&mut self, _flags: u32, _mouse_data: u32) {}
        fn record_key_up(&mut self, _virtual_key: i64) {}
    }

    #[test]
    fn mouse_move_state_omits_alt_and_side_buttons() {
        assert_eq!(
            mouse_move_key_state(true, false, true, false, false),
            MK_SHIFT | MK_LBUTTON
        );
        let mut derived = Derived {
            down: vec![0x12, 0x05, 0xA0, 0x01],
            posts: Vec::new(),
        };
        release_to_target(&mut derived, 9, 0x01, 1, "");
        assert_eq!(derived.posts, vec![MK_SHIFT]);
    }

    const MK_SHIFT: u32 = 0x0004;
    const MK_CONTROL: u32 = 0x0008;

    fn low_word(value: u32) -> u16 {
        value as u16
    }

    fn high_word(value: u32) -> u16 {
        (value >> 16) as u16
    }

    #[test]
    fn target_mouse_up_checks_the_process_twice_and_clears_that_button() {
        let mut native = Native {
            valid: true,
            point_ok: true,
            replace_on_point: false,
            posted_ok: true,
            held: 0,
            validations: 0,
            posts: Vec::new(),
            mouse: Vec::new(),
            keys: Vec::new(),
        };
        let buttons = [
            (VK_LBUTTON, WM_LBUTTONUP, MK_LBUTTON, 0),
            (VK_RBUTTON, WM_RBUTTONUP, MK_RBUTTON, 0),
            (VK_MBUTTON, WM_MBUTTONUP, MK_MBUTTON, 0),
            (VK_XBUTTON1, WM_XBUTTONUP, MK_XBUTTON1, XBUTTON1),
            (VK_XBUTTON2, WM_XBUTTONUP, MK_XBUTTON2, XBUTTON2),
        ];
        for (key, message, mask, side) in buttons {
            native.validations = 0;
            native.posts.clear();
            native.mouse.clear();
            release_to_target(&mut native, 77, key, 44, "owner.exe");
            assert_eq!(native.posts.len(), 1);
            assert!(native.mouse.is_empty());
            let (hwnd, posted, keys, position) = native.posts[0];
            assert_eq!(hwnd, 77);
            assert_eq!(posted, message);
            assert_eq!(native.validations, 2);
            assert_eq!(low_word(keys) & mask as u16, 0);
            assert_ne!(low_word(keys) & MK_CONTROL as u16, 0);
            assert_ne!(low_word(keys) & MK_SHIFT as u16, 0);
            assert_eq!(low_word(position) as i16, -23);
            assert_eq!(high_word(position) as i16, 45);
            if side != 0 {
                assert_eq!(u32::from(high_word(keys)), side);
            }
        }
        for scenario in 0..4 {
            native.valid = scenario != 0;
            native.point_ok = scenario != 1;
            native.replace_on_point = scenario == 2;
            native.posted_ok = scenario != 3;
            native.posts.clear();
            native.mouse.clear();
            release_to_target(&mut native, 77, VK_XBUTTON1, 44, "owner.exe");
            assert_eq!(native.mouse, vec![(MOUSEEVENTF_XUP, XBUTTON1)]);
            assert_eq!(native.posts.len(), if scenario == 3 { 1 } else { 0 });
            native.valid = true;
            native.point_ok = true;
            native.replace_on_point = false;
            native.posted_ok = true;
        }
        native.validations = 0;
        native.posts.clear();
        native.keys.clear();
        release_to_target(&mut native, 77, b'A' as i64, 44, "owner.exe");
        assert_eq!(native.keys, vec![b'A' as i64]);
        assert!(native.posts.is_empty());
        assert_eq!(native.validations, 0);
        for side in [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5] {
            native.held = side;
            native.keys.clear();
            release_to_target(&mut native, 77, side, 44, "owner.exe");
            assert!(native.keys.is_empty());
        }
    }
}
