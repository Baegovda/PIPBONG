//! Hold-hotkey release routing from `SessionInputCleanupController`.
//! The started hotkey and the locked window are copied before later edits.
//! A mouse button is posted to that window only when this run injected it and
//! the found window still matches. Otherwise the release is a global cleanup.
//! Real posting and `SendInput` stay outside this crate.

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
}
