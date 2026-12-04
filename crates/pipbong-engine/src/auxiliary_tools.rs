//! Memo, calculator, and spike-watch window ownership.
//! The real dialogs, buttons, and file locks stay in the Qt program.
//! This module keeps the memo text, the open flag, and which window is current.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const BIND_WARNING: &str = "메모 저장 또는 읽기에 실패해 이전 프로필의 메모를 유지해요.";

#[derive(Clone)]
pub struct ToolHost {
    pub warning: Option<Rc<dyn Fn(&str)>>,
    pub owner: Rc<Cell<bool>>,
}

impl Default for ToolHost {
    fn default() -> Self {
        Self {
            warning: None,
            owner: Rc::new(Cell::new(true)),
        }
    }
}

#[derive(Clone)]
struct Profile {
    directory: PathBuf,
}

struct Note {
    id: u64,
    visible: bool,
    text: String,
    profile_id: String,
    directory: String,
    last_saved: String,
    has_saved: bool,
    preserve_open: bool,
}

struct ToolWindow {
    visible: bool,
}

struct Inner {
    alive: bool,
    root: PathBuf,
    profiles: BTreeMap<String, Profile>,
    active: String,
    open: BTreeMap<String, bool>,
    write_locks: BTreeSet<String>,
    read_locks: BTreeSet<String>,
    note: Option<Note>,
    calculator: Option<ToolWindow>,
    spike: Option<ToolWindow>,
    memo_checked: bool,
    calculator_checked: bool,
    spike_checked: bool,
    warnings: i32,
    close_warnings: i32,
    next_id: u64,
    retired: Vec<u64>,
    warning: Option<Rc<dyn Fn(&str)>>,
    owner: Rc<Cell<bool>>,
}

/// Owns the memo window and the two tool windows for one profile list.
#[derive(Clone)]
pub struct AuxiliaryTools {
    inner: Rc<RefCell<Inner>>,
}

impl AuxiliaryTools {
    pub fn open(root: &Path, host: ToolHost) -> Self {
        let root = root.to_path_buf();
        let id = "one".to_string();
        let directory = root.join(&id);
        let _ = fs::create_dir_all(&directory);
        let mut profiles = BTreeMap::new();
        profiles.insert(id.clone(), Profile { directory });
        Self {
            inner: Rc::new(RefCell::new(Inner {
                alive: true,
                root,
                profiles,
                active: id,
                open: BTreeMap::new(),
                write_locks: BTreeSet::new(),
                read_locks: BTreeSet::new(),
                note: None,
                calculator: None,
                spike: None,
                memo_checked: false,
                calculator_checked: false,
                spike_checked: false,
                warnings: 0,
                close_warnings: 0,
                next_id: 1,
                retired: Vec::new(),
                warning: host.warning,
                owner: host.owner,
            })),
        }
    }

    pub fn add_profile(&self, _name: &str) -> String {
        let mut inner = self.inner.borrow_mut();
        let id = format!("p{}", inner.next_id);
        inner.next_id += 1;
        let directory = inner.root.join(&id);
        let _ = fs::create_dir_all(&directory);
        inner.profiles.insert(id.clone(), Profile { directory });
        id
    }

    pub fn set_active(&self, id: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        if !inner.profiles.contains_key(id) {
            return false;
        }
        inner.active = id.to_string();
        true
    }

    pub fn profile_dir(&self, id: &str) -> String {
        self.inner
            .borrow()
            .profiles
            .get(id)
            .map(|profile| profile.directory.display().to_string())
            .unwrap_or_default()
    }

    pub fn lock_write(&self, path: &str) {
        self.inner.borrow_mut().write_locks.insert(path.to_string());
    }

    pub fn lock_read(&self, path: &str) {
        self.inner.borrow_mut().read_locks.insert(path.to_string());
    }

    pub fn unlock(&self, path: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.write_locks.remove(path);
        inner.read_locks.remove(path);
    }

    pub fn sync_memo(&self) -> bool {
        let warning = self.inner.borrow().warning.clone();
        let failed = {
            let mut inner = self.inner.borrow_mut();
            if !inner.alive {
                return false;
            }
            !inner.sync_memo()
        };
        if failed {
            if let Some(warning) = warning {
                warning(BIND_WARNING);
            }
        }
        !failed
    }

    pub fn save_memo(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        if !inner.alive {
            return false;
        }
        let locks = inner.write_locks.clone();
        match inner.note.as_mut() {
            Some(note) => save_note(note, &locks),
            None => true,
        }
    }

    pub fn toggle_memo(&self) {
        let warning = self.inner.borrow().warning.clone();
        let mut failed = false;
        {
            let mut inner = self.inner.borrow_mut();
            if !inner.alive {
                return;
            }
            if inner.note.as_ref().is_some_and(|note| note.visible) {
                inner.close_note();
                inner.update_memo_button();
                return;
            }
            if !inner.owner.get() {
                return;
            }
            inner.ensure_note();
            if !inner.sync_memo() {
                failed = true;
            } else {
                inner.show_note();
                inner.update_memo_button();
            }
        }
        if failed {
            if let Some(warning) = warning {
                warning(BIND_WARNING);
            }
        }
    }

    pub fn hide_memo(&self) {
        let mut inner = self.inner.borrow_mut();
        if let Some(note) = inner.note.as_mut() {
            note.visible = false;
        }
        inner.update_memo_button();
    }

    pub fn show_memo(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.show_note();
        inner.update_memo_button();
    }

    pub fn close_memo(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        if inner.note.is_none() {
            return true;
        }
        let closed = inner.close_note();
        inner.update_memo_button();
        closed
    }

    pub fn hide_for_tray(&self) {
        let mut inner = self.inner.borrow_mut();
        if let Some(window) = inner.calculator.as_mut() {
            window.visible = false;
        }
        if let Some(window) = inner.spike.as_mut() {
            window.visible = false;
        }
        inner.calculator_checked = inner
            .calculator
            .as_ref()
            .is_some_and(|window| window.visible);
        inner.spike_checked = inner.spike.as_ref().is_some_and(|window| window.visible);
    }

    pub fn close_for_shutdown(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.calculator = None;
        inner.spike = None;
        inner.calculator_checked = false;
        inner.spike_checked = false;
        if let Some(note) = inner.note.as_mut() {
            note.preserve_open = note.visible;
        }
        if inner.note.is_some() {
            inner.close_note();
        }
        inner.update_memo_button();
    }

    pub fn flush_retired(&self) {
        let mut inner = self.inner.borrow_mut();
        let retired = std::mem::take(&mut inner.retired);
        for id in retired {
            if inner.note.as_ref().is_some_and(|note| note.id == id) {
                inner.note = None;
                inner.update_memo_button();
            }
        }
    }

    pub fn set_memo_text(&self, text: &str) {
        if let Some(note) = self.inner.borrow_mut().note.as_mut() {
            note.text = text.to_string();
        }
    }

    pub fn memo_id(&self) -> Option<u64> {
        self.inner.borrow().note.as_ref().map(|note| note.id)
    }

    pub fn memo_text(&self) -> String {
        self.inner
            .borrow()
            .note
            .as_ref()
            .map(|note| note.text.clone())
            .unwrap_or_default()
    }

    pub fn memo_visible(&self) -> bool {
        self.inner
            .borrow()
            .note
            .as_ref()
            .is_some_and(|note| note.visible)
    }

    pub fn memo_checked(&self) -> bool {
        self.inner.borrow().memo_checked
    }

    pub fn open_flag(&self, id: &str) -> bool {
        self.inner.borrow().open.get(id).copied().unwrap_or(false)
    }

    pub fn warnings(&self) -> i32 {
        self.inner.borrow().warnings
    }

    pub fn close_warnings(&self) -> i32 {
        self.inner.borrow().close_warnings
    }

    pub fn set_open_flag(&self, id: &str, open: bool) {
        self.inner.borrow_mut().open.insert(id.to_string(), open);
    }
}

impl Inner {
    fn sync_memo(&mut self) -> bool {
        let id = self.active.clone();
        let open = self.open.get(&id).copied().unwrap_or(false);
        if !open && self.note.is_none() {
            return true;
        }
        if !self.owner.get() {
            return false;
        }
        self.ensure_note();
        let directory = self
            .profiles
            .get(&id)
            .map(|profile| profile.directory.display().to_string())
            .unwrap_or_default();
        let write_locks = self.write_locks.clone();
        let read_locks = self.read_locks.clone();
        let bound = match self.note.as_mut() {
            Some(note) => rebind(note, &id, &directory, &write_locks, &read_locks),
            None => false,
        };
        if !bound {
            self.warnings += 1;
            return false;
        }
        let visible = self.note.as_ref().is_some_and(|note| note.visible);
        if open && !visible {
            self.show_note();
        } else if !open && visible {
            if let Some(note) = self.note.as_mut() {
                note.visible = false;
            }
        }
        self.update_memo_button();
        true
    }

    fn ensure_note(&mut self) {
        if self.note.is_none() && self.owner.get() {
            let id = self.next_id;
            self.next_id += 1;
            self.note = Some(Note {
                id,
                visible: false,
                text: String::new(),
                profile_id: String::new(),
                directory: String::new(),
                last_saved: String::new(),
                has_saved: false,
                preserve_open: false,
            });
        }
    }

    fn show_note(&mut self) {
        let profile_id = self
            .note
            .as_ref()
            .map(|note| note.profile_id.clone())
            .unwrap_or_default();
        if let Some(note) = self.note.as_mut() {
            note.visible = true;
        }
        if !profile_id.is_empty() {
            self.open.insert(profile_id, true);
        }
    }

    fn close_note(&mut self) -> bool {
        let locks = self.write_locks.clone();
        let saved = match self.note.as_mut() {
            Some(note) => save_note(note, &locks),
            None => true,
        };
        if !saved {
            self.close_warnings += 1;
            return false;
        }
        let (id, profile_id, preserve) = match self.note.as_ref() {
            Some(note) => (note.id, note.profile_id.clone(), note.preserve_open),
            None => return true,
        };
        if !profile_id.is_empty() {
            self.open.insert(profile_id, preserve);
        }
        if let Some(note) = self.note.as_mut() {
            note.preserve_open = false;
            note.visible = false;
        }
        self.note = None;
        self.retired.push(id);
        true
    }

    fn update_memo_button(&mut self) {
        self.memo_checked = self.note.as_ref().is_some_and(|note| note.visible);
    }
}

fn memo_path(directory: &str) -> String {
    Path::new(directory).join("memo.txt").display().to_string()
}

fn load_note(directory: &str, read_locks: &BTreeSet<String>) -> Result<String, ()> {
    if directory.trim().is_empty() {
        return Ok(String::new());
    }
    let path = memo_path(directory);
    if read_locks.contains(&path) {
        return Err(());
    }
    if !Path::new(&path).exists() {
        return Ok(String::new());
    }
    fs::read_to_string(&path).map_err(|_| ())
}

fn save_note(note: &mut Note, write_locks: &BTreeSet<String>) -> bool {
    if note.directory.trim().is_empty() {
        return true;
    }
    if note.has_saved && note.text == note.last_saved {
        return true;
    }
    let path = memo_path(&note.directory);
    if write_locks.contains(&path) {
        return false;
    }
    if fs::create_dir_all(&note.directory).is_err() {
        return false;
    }
    if fs::write(&path, &note.text).is_err() {
        return false;
    }
    note.last_saved = note.text.clone();
    note.has_saved = true;
    true
}

fn rebind(
    note: &mut Note,
    id: &str,
    directory: &str,
    write_locks: &BTreeSet<String>,
    read_locks: &BTreeSet<String>,
) -> bool {
    if note.profile_id == id && note.directory == directory {
        return true;
    }
    if !save_note(note, write_locks) {
        return false;
    }
    let text = match load_note(directory, read_locks) {
        Ok(text) => text,
        Err(()) => return false,
    };
    note.profile_id = id.to_string();
    note.directory = directory.to_string();
    note.text = text.clone();
    note.last_saved = text;
    note.has_saved = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(label: &str) -> bool {
        eprintln!("Auxiliary tools FAILED: {label}");
        false
    }

    fn write_memo(dir: &str, text: &str) -> bool {
        fs::create_dir_all(dir).is_ok() && fs::write(memo_path(dir), text).is_ok()
    }

    #[test]
    fn auxiliary_tools_match_the_scripted_checks() {
        let root = std::env::temp_dir().join(format!(
            "pipbong-aux-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        let tools = AuxiliaryTools::open(&root, ToolHost::default());
        let one = "one".to_string();
        let two = tools.add_profile("Auxiliary second");
        tools.set_open_flag(&one, false);
        tools.set_open_flag(&two, false);
        let first_dir = tools.profile_dir(&one);
        let second_dir = tools.profile_dir(&two);
        if two.is_empty() || !write_memo(&first_dir, "first") || !write_memo(&second_dir, "second")
        {
            assert!(fail("memo setup"));
        }
        if !tools.sync_memo() || tools.memo_id().is_some() {
            assert!(fail("closed profile stays lazy"));
        }
        tools.toggle_memo();
        let first = tools.memo_id();
        if first.is_none()
            || !tools.memo_visible()
            || !tools.memo_checked()
            || tools.memo_text() != "first"
        {
            assert!(fail("open and button state"));
        }
        tools.hide_memo();
        if tools.memo_checked() || tools.memo_id() != first {
            assert!(fail("hide retains instance"));
        }
        tools.show_memo();
        if !tools.memo_checked() {
            assert!(fail("external show"));
        }
        tools.hide_for_tray();
        if !tools.memo_visible() {
            assert!(fail("tray retains memo policy"));
        }
        tools.set_memo_text("unsaved first");
        let old_path = memo_path(&first_dir);
        tools.lock_write(&old_path);
        if !tools.set_active(&two) {
            assert!(fail("activate second"));
        }
        let retained = !tools.sync_memo()
            && !tools.save_memo()
            && tools.warnings() == 1
            && tools.memo_text() == "unsaved first"
            && tools.memo_visible();
        let closed = !tools.close_memo();
        let close_retained = closed
            && tools.close_warnings() == 1
            && tools.memo_id() == first
            && tools.memo_visible()
            && tools.memo_checked();
        tools.unlock(&old_path);
        if !retained || !close_retained {
            assert!(fail("failed save/close retains prior text and visibility"));
        }
        let destination = memo_path(&second_dir);
        tools.lock_read(&destination);
        let load_retained = !tools.sync_memo()
            && tools.warnings() == 2
            && tools.memo_text() == "unsaved first"
            && tools.memo_visible();
        tools.unlock(&destination);
        if !load_retained {
            assert!(fail("failed destination load retains prior binding"));
        }
        if !tools.sync_memo()
            || tools.memo_visible()
            || tools.memo_checked()
            || tools.memo_text() != "second"
        {
            assert!(fail("retry loads closed second"));
        }
        let stored = fs::read_to_string(memo_path(&first_dir)).unwrap_or_default();
        if stored != "unsaved first" {
            assert!(fail("prior memo saved before rebind"));
        }
        tools.toggle_memo();
        if !tools.memo_visible() || !tools.open_flag(&two) {
            assert!(fail("second reopen flag"));
        }
        let retired = tools.memo_id();
        if !tools.close_memo() || tools.memo_id().is_some() || tools.memo_checked() {
            assert!(fail("external accepted close retires"));
        }
        tools.toggle_memo();
        let replacement = tools.memo_id();
        if replacement.is_none() || replacement == retired {
            assert!(fail("synchronous reopen creates replacement"));
        }
        tools.flush_retired();
        if tools.memo_id() != replacement || !tools.memo_visible() || !tools.memo_checked() {
            assert!(fail("retired deletion isolates replacement"));
        }
        tools.close_for_shutdown();
        tools.flush_retired();
        if tools.memo_id().is_some() || tools.memo_checked() || !tools.open_flag(&two) {
            assert!(fail("shutdown preserves open preference"));
        }
        tools.sync_memo();
        if !tools.memo_visible() || !tools.memo_checked() {
            assert!(fail("persisted open restores"));
        }
        tools.toggle_memo();
        tools.flush_retired();
        if tools.open_flag(&two) || tools.memo_id().is_some() {
            assert!(fail("user close clears preference"));
        }
        let _ = fs::remove_dir_all(&root);
    }
}
