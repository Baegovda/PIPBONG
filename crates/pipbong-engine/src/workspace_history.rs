//! Project and workspace undo/redo. File copies stay on a worker; the owner
//! thread keeps the stacks and can be pumped while a copy is in progress.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_DEPTH: usize = 20;
const PROJECT_HISTORY_LIMIT: usize = 8;

const PROJECT_REASONS: &[&str] = &[
    "feature-toggle-enabled",
    "feature-reorder",
    "feature-reorder-multi",
    "feature-add",
    "feature-paste",
    "feature-remove",
    "feature-edit",
    "feature-rename",
    "feature-assign-group",
    "feature-clear-group",
    "feature-group-assign-drop",
    "feature-group-add",
    "feature-group-rename",
    "feature-group-remove",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryScope {
    Project,
    Workspace,
}

#[derive(Clone)]
pub struct HistoryPaths {
    pub data_root: PathBuf,
    pub profiles_directory: PathBuf,
    pub library_directory: PathBuf,
    pub profile_id: String,
    pub project_path: PathBuf,
}

#[derive(Clone, Default)]
pub struct HistoryHost {
    pub validate: Option<Rc<dyn Fn() -> bool>>,
    pub paths: Option<Rc<dyn Fn(&str) -> HistoryPaths>>,
    pub begin: Option<Rc<dyn Fn(bool) -> bool>>,
    pub end: Option<Rc<dyn Fn()>>,
    pub prepare: Option<Rc<dyn Fn(bool) -> bool>>,
    pub restored: Option<Rc<dyn Fn(HistoryScope, &str)>>,
}

#[derive(Clone)]
struct Snapshot {
    directory: PathBuf,
    scope: HistoryScope,
    profile_id: String,
    profiles_present: bool,
    library_present: bool,
}

impl Snapshot {
    fn empty() -> Self {
        Self {
            directory: PathBuf::new(),
            scope: HistoryScope::Workspace,
            profile_id: String::new(),
            profiles_present: false,
            library_present: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.directory.as_os_str().is_empty()
    }
}

struct Store {
    root: PathBuf,
    valid: bool,
    error: Mutex<String>,
    denied: Mutex<Option<PathBuf>>,
}

impl Store {
    fn open(parent: &Path) -> Arc<Self> {
        let root = parent.join(format!("pipbong-history-{}", unique_id()));
        let valid = fs::create_dir_all(&root).is_ok();
        Arc::new(Self {
            root,
            valid,
            error: Mutex::new(String::new()),
            denied: Mutex::new(None),
        })
    }

    fn clear_error(&self) {
        self.error
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clear();
    }

    fn fail(&self, message: &str) -> bool {
        *self.error.lock().unwrap_or_else(|err| err.into_inner()) = message.to_string();
        false
    }

    fn last_error(&self) -> String {
        self.error
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    fn capture(&self, paths: &HistoryPaths, scope: HistoryScope) -> Snapshot {
        self.clear_error();
        if !self.valid || !valid_paths(paths) {
            return Snapshot::empty();
        }
        let directory = self.root.join(unique_id());
        if fs::create_dir_all(&directory).is_err() {
            return Snapshot::empty();
        }
        let mut snapshot = Snapshot {
            directory,
            scope,
            profile_id: paths.profile_id.clone(),
            profiles_present: false,
            library_present: false,
        };
        let copied = match scope {
            HistoryScope::Project => capture_project(paths, &snapshot),
            HistoryScope::Workspace => capture_workspace(paths, &mut snapshot),
        };
        if !copied {
            self.discard(&snapshot);
            return Snapshot::empty();
        }
        snapshot
    }

    fn restore(&self, paths: &HistoryPaths, snapshot: &Snapshot) -> bool {
        self.clear_error();
        if !valid_paths(paths) || !self.owns(snapshot) {
            return self.fail("복구 경로를 확인하지 못했어요.");
        }
        if snapshot.scope == HistoryScope::Project {
            return self.restore_project(paths, snapshot);
        }
        self.restore_workspace(paths, snapshot)
    }

    fn owns(&self, snapshot: &Snapshot) -> bool {
        self.valid && inside(&snapshot.directory, &self.root) && plain_path(&snapshot.directory)
    }

    fn restore_project(&self, paths: &HistoryPaths, snapshot: &Snapshot) -> bool {
        if !inside(&paths.project_path, &paths.profiles_directory)
            || !plain_path(&paths.project_path)
        {
            return self.fail("프로젝트 경로가 올바르지 않아요.");
        }
        let source = snapshot.directory.join("project.json");
        let bytes = match fs::read(&source) {
            Ok(bytes) => bytes,
            Err(_) => return self.fail("복구할 프로젝트를 읽지 못했어요."),
        };
        if !replace_project(&paths.project_path, &bytes) {
            return self
                .fail("프로젝트를 교체하지 못했어요. 기존 파일과 실행 취소 이력을 유지해요.");
        }
        true
    }

    fn restore_workspace(&self, paths: &HistoryPaths, snapshot: &Snapshot) -> bool {
        let profiles_there = path_is_dir(&snapshot.directory.join("profiles"));
        let library_there = path_is_dir(&snapshot.directory.join("featureLibrary"));
        if profiles_there != snapshot.profiles_present || library_there != snapshot.library_present
        {
            return self.fail("실행 취소 저장본이 손상됐어요. 기존 폴더와 이력을 유지해요.");
        }
        let transaction = paths
            .data_root
            .join(format!(".workspace-restore-{}", unique_id()));
        if fs::create_dir_all(&transaction).is_err() {
            return self.fail("복구 준비 폴더를 만들지 못했어요.");
        }
        let staged = [transaction.join("new0"), transaction.join("new1")];
        let backup = [transaction.join("old0"), transaction.join("old1")];
        let targets = [&paths.profiles_directory, &paths.library_directory];
        let sources = [
            snapshot.directory.join("profiles"),
            snapshot.directory.join("featureLibrary"),
        ];
        let mut ok = true;
        for index in 0..2 {
            if !copy_tree(&sources[index], &staged[index]) {
                ok = false;
                break;
            }
        }
        let mut moved = [false, false];
        let mut installed = [false, false];
        if ok {
            for index in 0..2 {
                if path_exists(&targets[index]) {
                    moved[index] = self.rename_dir(targets[index], &backup[index]);
                    ok = moved[index];
                    if !ok {
                        break;
                    }
                }
            }
        }
        if ok {
            for index in 0..2 {
                if path_exists(&staged[index]) {
                    installed[index] = self.rename_dir(&staged[index], targets[index]);
                    ok = installed[index];
                    if !ok {
                        break;
                    }
                }
            }
        }
        if !ok {
            let mut rolled = true;
            for index in (0..2).rev() {
                if installed[index] && !remove_owned(&paths.data_root, targets[index]) {
                    rolled = false;
                }
                if moved[index] && !self.rename_dir(&backup[index], targets[index]) {
                    rolled = false;
                }
            }
            if !rolled {
                return self.fail(&format!(
                    "복구와 원상 복원에 실패했어요. 원본 백업을 유지해요: {}",
                    transaction.display()
                ));
            }
            let _ = remove_owned(&paths.data_root, &transaction);
            return self.fail("폴더를 교체하지 못했어요. 원본과 실행 취소 이력을 유지해요.");
        }
        let _ = remove_owned(&paths.data_root, &transaction);
        true
    }

    fn discard(&self, snapshot: &Snapshot) {
        if snapshot.is_empty() {
            return;
        }
        let _ = remove_owned(&self.root, &snapshot.directory);
    }

    fn discard_many(&self, snapshots: &[Snapshot]) {
        for snapshot in snapshots {
            self.discard(snapshot);
        }
    }

    fn rename_dir(&self, from: &Path, to: &Path) -> bool {
        if self.is_denied(from) {
            return false;
        }
        fs::rename(from, to).is_ok()
    }

    fn is_denied(&self, source: &Path) -> bool {
        let denied = self.denied.lock().unwrap_or_else(|err| err.into_inner());
        match denied.as_ref() {
            Some(denied) => same_path(denied, source),
            None => false,
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.valid {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn capture_project(paths: &HistoryPaths, snapshot: &Snapshot) -> bool {
    if paths.profile_id.is_empty() {
        return false;
    }
    if !inside(&paths.project_path, &paths.profiles_directory) || !plain_path(&paths.project_path) {
        return false;
    }
    copy_file(
        &paths.project_path,
        &snapshot.directory.join("project.json"),
    )
}

fn capture_workspace(paths: &HistoryPaths, snapshot: &mut Snapshot) -> bool {
    snapshot.profiles_present = path_is_dir(&paths.profiles_directory);
    snapshot.library_present = path_is_dir(&paths.library_directory);
    copy_tree(
        &paths.profiles_directory,
        &snapshot.directory.join("profiles"),
    ) && copy_tree(
        &paths.library_directory,
        &snapshot.directory.join("featureLibrary"),
    )
}

struct Outcome {
    snapshot: Snapshot,
    error: String,
}

struct OperationGuard<'a> {
    end: Option<Rc<dyn Fn()>>,
    busy: &'a Cell<bool>,
    preparing: &'a Cell<bool>,
    restoring: &'a Cell<bool>,
    previous_busy: bool,
    previous_preparing: bool,
    previous_restoring: bool,
}

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        if let Some(end) = &self.end {
            end();
        }
        self.busy.set(self.previous_busy);
        self.preparing.set(self.previous_preparing);
        self.restoring.set(self.previous_restoring);
    }
}

pub struct WorkspaceHistory {
    host: HistoryHost,
    store: Arc<Store>,
    undo: RefCell<Vec<Snapshot>>,
    redo: RefCell<Vec<Snapshot>>,
    error: RefCell<String>,
    busy: Cell<bool>,
    preparing: Cell<bool>,
    restoring: Cell<bool>,
    reloading: Cell<bool>,
    pump: RefCell<Option<Rc<dyn Fn()>>>,
}

impl WorkspaceHistory {
    pub fn new(host: HistoryHost, temporary_parent: &Path) -> Self {
        Self {
            host,
            store: Store::open(temporary_parent),
            undo: RefCell::new(Vec::new()),
            redo: RefCell::new(Vec::new()),
            error: RefCell::new(String::new()),
            busy: Cell::new(false),
            preparing: Cell::new(false),
            restoring: Cell::new(false),
            reloading: Cell::new(false),
            pump: RefCell::new(None),
        }
    }

    pub fn set_pump(&self, pump: Option<Rc<dyn Fn()>>) {
        *self.pump.borrow_mut() = pump;
    }

    pub fn set_rename_denial(&self, path: Option<PathBuf>) {
        *self
            .store
            .denied
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = path;
    }

    pub fn rename_denied(&self) -> bool {
        self.store
            .denied
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .is_some()
    }

    pub fn push(&self, reason: &str) -> bool {
        let reason = reason.to_string();
        let host = self.host.clone();
        if self.busy.get() || !valid(&host) {
            return false;
        }
        let guard = self.begin_operation(false);
        self.error.borrow_mut().clear();
        if let Some(begin) = &host.begin {
            if !begin(false) {
                return self.fail("현재 작업을 마친 뒤 다시 시도해 주세요.");
            }
        }
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 보관을 중단했어요.");
        }
        let prepared = match &host.prepare {
            Some(prepare) => prepare(false),
            None => false,
        };
        if !prepared {
            return self.fail("현재 내용을 저장하지 못했어요.");
        }
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 보관을 중단했어요.");
        }
        let paths = match &host.paths {
            Some(paths) => paths(""),
            None => return self.fail("저장 경로를 확인하지 못했어요."),
        };
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 보관을 중단했어요.");
        }
        let scope = scope_for(&reason);
        let mut discarded = self.redo.borrow().clone();
        if self.undo.borrow().len() >= MAX_DEPTH {
            if let Some(oldest) = self.undo.borrow().first().cloned() {
                discarded.push(oldest);
            }
        }
        self.preparing.set(false);
        let store = Arc::clone(&self.store);
        let snapshot = self.run_io(move || {
            let captured = store.capture(&paths, scope);
            if !captured.is_empty() {
                store.discard_many(&discarded);
            }
            captured
        });
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 보관을 중단했어요.");
        }
        if snapshot.is_empty() {
            return self.fail("실행 취소 저장본을 만들지 못했어요.");
        }
        {
            let mut undo = self.undo.borrow_mut();
            if undo.len() >= MAX_DEPTH {
                undo.remove(0);
            }
            undo.push(snapshot);
        }
        self.redo.borrow_mut().clear();
        drop(guard);
        true
    }

    pub fn undo(&self) -> bool {
        self.transfer(true)
    }

    pub fn redo(&self) -> bool {
        self.transfer(false)
    }

    pub fn is_restoring(&self) -> bool {
        self.restoring.get()
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    pub fn is_preparing(&self) -> bool {
        self.preparing.get()
    }

    pub fn is_reloading(&self) -> bool {
        self.reloading.get()
    }

    pub fn undo_count(&self) -> usize {
        self.undo.borrow().len()
    }

    pub fn redo_count(&self) -> usize {
        self.redo.borrow().len()
    }

    pub fn last_error(&self) -> String {
        self.error.borrow().clone()
    }

    fn transfer(&self, undo: bool) -> bool {
        if self.busy.get() {
            return false;
        }
        let from_empty = if undo {
            self.undo.borrow().is_empty()
        } else {
            self.redo.borrow().is_empty()
        };
        if from_empty {
            self.error.borrow_mut().clear();
            return false;
        }
        let host = self.host.clone();
        if !valid(&host) {
            return false;
        }
        let guard = self.begin_operation(true);
        self.error.borrow_mut().clear();
        if let Some(begin) = &host.begin {
            if !begin(true) {
                return self.fail("현재 작업을 마친 뒤 다시 시도해 주세요.");
            }
        }
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 복구를 중단했어요.");
        }
        let prepared = match &host.prepare {
            Some(prepare) => prepare(true),
            None => false,
        };
        if !prepared {
            return self.fail("현재 내용을 저장하지 못해 복구를 중단했어요.");
        }
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 복구를 중단했어요.");
        }
        let target = if undo {
            self.undo
                .borrow()
                .last()
                .cloned()
                .unwrap_or_else(Snapshot::empty)
        } else {
            self.redo
                .borrow()
                .last()
                .cloned()
                .unwrap_or_else(Snapshot::empty)
        };
        let paths = match &host.paths {
            Some(paths) => paths(&target.profile_id),
            None => return self.fail("복구 경로를 확인하지 못했어요."),
        };
        if !valid(&host) {
            return self.fail("작업 창이 닫혀 복구를 중단했어요.");
        }
        let to_len = if undo {
            self.redo.borrow().len()
        } else {
            self.undo.borrow().len()
        };
        let discarded = if to_len >= MAX_DEPTH {
            if undo {
                self.redo.borrow().first().cloned().into_iter().collect()
            } else {
                self.undo.borrow().first().cloned().into_iter().collect()
            }
        } else {
            Vec::new()
        };
        self.preparing.set(false);
        let store = Arc::clone(&self.store);
        let outcome = self.run_io(move || {
            let opposite = store.capture(&paths, target.scope);
            if opposite.is_empty() {
                return Outcome {
                    snapshot: Snapshot::empty(),
                    error: "복구 전 내용을 보관하지 못했어요.".to_string(),
                };
            }
            if !store.restore(&paths, &target) {
                let error = store.last_error();
                store.discard(&opposite);
                return Outcome {
                    snapshot: Snapshot::empty(),
                    error,
                };
            }
            store.discard(&target);
            store.discard_many(&discarded);
            Outcome {
                snapshot: opposite,
                error: String::new(),
            }
        });
        if outcome.snapshot.is_empty() {
            return self.fail(&outcome.error);
        }
        let opposite = outcome.snapshot;
        if undo {
            self.undo.borrow_mut().pop();
            let mut redo = self.redo.borrow_mut();
            if redo.len() >= MAX_DEPTH {
                redo.remove(0);
            }
            redo.push(opposite.clone());
        } else {
            self.redo.borrow_mut().pop();
            let mut undo_stack = self.undo.borrow_mut();
            if undo_stack.len() >= MAX_DEPTH {
                undo_stack.remove(0);
            }
            undo_stack.push(opposite.clone());
        }
        if valid(&host) {
            if let Some(restored) = &host.restored {
                self.reloading.set(true);
                restored(opposite.scope, &opposite.profile_id);
                self.reloading.set(false);
            }
        }
        drop(guard);
        true
    }

    fn begin_operation(&self, restoring: bool) -> OperationGuard<'_> {
        let previous_busy = self.busy.replace(true);
        let previous_preparing = self.preparing.replace(true);
        let previous_restoring = if restoring {
            self.restoring.replace(true)
        } else {
            self.restoring.get()
        };
        let end = self.host.end.clone();
        OperationGuard {
            end,
            busy: &self.busy,
            preparing: &self.preparing,
            restoring: &self.restoring,
            previous_busy,
            previous_preparing,
            previous_restoring,
        }
    }

    fn fail(&self, message: &str) -> bool {
        *self.error.borrow_mut() = message.to_string();
        false
    }

    fn pump_once(&self) {
        let pump = self.pump.borrow().clone();
        if let Some(pump) = pump {
            pump();
        }
    }

    fn run_io<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(work());
        });
        let started = Instant::now();
        loop {
            self.pump_once();
            match rx.try_recv() {
                Ok(value) => return value,
                Err(mpsc::TryRecvError::Disconnected) => {
                    panic!("Workspace history failed: file work stopped");
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if started.elapsed() > Duration::from_secs(20) {
                        panic!("Workspace history failed: file work timed out");
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
}

fn valid(host: &HistoryHost) -> bool {
    match &host.validate {
        Some(validate) => validate(),
        None => true,
    }
}

fn scope_for(reason: &str) -> HistoryScope {
    if PROJECT_REASONS.iter().any(|known| *known == reason) {
        HistoryScope::Project
    } else {
        HistoryScope::Workspace
    }
}

fn valid_paths(paths: &HistoryPaths) -> bool {
    if paths.data_root.as_os_str().is_empty()
        || !path_is_dir(&paths.data_root)
        || !plain_path(&paths.data_root)
    {
        return false;
    }
    if !inside(&paths.profiles_directory, &paths.data_root)
        || !inside(&paths.library_directory, &paths.data_root)
    {
        return false;
    }
    if !plain_path(&paths.profiles_directory) || !plain_path(&paths.library_directory) {
        return false;
    }
    if same_path(&paths.profiles_directory, &paths.library_directory)
        || inside(&paths.profiles_directory, &paths.library_directory)
        || inside(&paths.library_directory, &paths.profiles_directory)
    {
        return false;
    }
    for path in [&paths.profiles_directory, &paths.library_directory] {
        if path_exists(path) && !path_is_dir(path) {
            return false;
        }
    }
    true
}

fn replace_project(path: &Path, bytes: &[u8]) -> bool {
    let temp = path.with_file_name(format!(
        "{}.writing-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        unique_id()
    ));
    if fs::write(&temp, bytes).is_err() {
        return false;
    }
    if !preserve_before_save(path, bytes) {
        let _ = fs::remove_file(&temp);
        return false;
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    true
}

fn preserve_before_save(path: &Path, replacement: &[u8]) -> bool {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let previous = match fs::read(path) {
        Ok(previous) => previous,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    if previous == replacement || !json_object(&previous) {
        return true;
    }
    let hash = &sha256(&previous)[..12];
    let history = PathBuf::from(format!("{}.history", path.display()));
    if fs::create_dir_all(&history).is_err() {
        return false;
    }
    let existing = history_snapshots(&history);
    if existing.iter().any(|file| {
        file.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .ends_with(&format!("-{hash}.json"))
    }) {
        return true;
    }
    let mut now = unix_now_ms();
    if let Some(newest) = existing.first() {
        let name = newest.file_name().unwrap_or_default().to_string_lossy();
        if let Some(latest) = stamp_from_name(&name) {
            if latest >= now {
                now = latest + 1;
            }
        }
    }
    let file = history.join(format!("snapshot-{}-{hash}.json", format_stamp(now)));
    let temp = history.join(format!(".writing-{}", unique_id()));
    if fs::write(&temp, &previous).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    if fs::rename(&temp, &file).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    let snapshots = history_snapshots(&history);
    for extra in snapshots.iter().skip(PROJECT_HISTORY_LIMIT) {
        let _ = fs::remove_file(extra);
    }
    true
}

fn history_snapshots(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return files,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("snapshot-") || !name.ends_with(".json") {
            continue;
        }
        let linked = entry
            .file_type()
            .map(|kind| kind.is_symlink())
            .unwrap_or(true);
        if !linked {
            files.push(entry.path());
        }
    }
    files.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    files
}

fn json_object(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    trimmed.starts_with('{') && trimmed.ends_with('}')
}

fn copy_tree(source: &Path, target: &Path) -> bool {
    if !plain_path(source) || !plain_path(target) {
        return false;
    }
    if !path_is_dir(source) {
        return true;
    }
    if fs::create_dir_all(target).is_err() {
        return false;
    }
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => return false,
        };
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(_) => return false,
        };
        if kind.is_symlink() {
            return false;
        }
        let child = target.join(entry.file_name());
        if kind.is_dir() {
            if !copy_tree(&entry.path(), &child) {
                return false;
            }
        } else if child.exists() || fs::copy(entry.path(), &child).is_err() {
            return false;
        }
    }
    true
}

fn copy_file(source: &Path, target: &Path) -> bool {
    if target.exists() {
        return false;
    }
    fs::copy(source, target).is_ok()
}

fn remove_owned(owner: &Path, path: &Path) -> bool {
    if !inside(path, owner) || !plain_path(path) || !plain_path(owner) {
        return false;
    }
    match fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).is_ok(),
        Ok(_) => fs::remove_file(path).is_ok(),
    }
}

fn inside(child: &Path, parent: &Path) -> bool {
    let child = path_key(&absolute_clean(child));
    let parent = path_key(&absolute_clean(parent));
    child.starts_with(&(parent + "/"))
}

fn same_path(left: &Path, right: &Path) -> bool {
    path_key(&absolute_clean(left)) == path_key(&absolute_clean(right))
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn absolute_clean(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    clean(&absolute)
}

fn clean(path: &Path) -> PathBuf {
    let mut parts = Vec::new();
    let mut rooted = false;
    for part in path.components() {
        match part {
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(name) => parts.push(name.to_os_string()),
            Component::Prefix(_) => {}
        }
    }
    let mut out = PathBuf::new();
    if rooted {
        out.push("/");
    }
    for part in parts {
        out.push(part);
    }
    out
}

fn plain_path(path: &Path) -> bool {
    let mut current = absolute_clean(path);
    loop {
        if is_link(&current) {
            return false;
        }
        match current.parent() {
            Some(parent) if parent != current && !parent.as_os_str().is_empty() => {
                current = parent.to_path_buf();
            }
            _ => return true,
        }
    }
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

fn path_is_dir(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_dir())
        .unwrap_or(false)
}

fn path_exists(path: &Path) -> bool {
    fs::metadata(path).is_ok()
}

fn unique_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}{n:x}")
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn days_from_civil(mut year: i32, month: u32, day: u32) -> i64 {
    year -= if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_adj = if month > 2 {
        month as i32 - 3
    } else {
        month as i32 + 9
    };
    let day_of_year = ((153 * month_adj + 2) / 5) as u64 + day as u64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era as i64 * 146097 + day_of_era as i64 - 719468
}

fn civil_from_days(day_index: i64) -> (i32, u32, u32) {
    let z = day_index + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let day_of_era = (z - era * 146097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let year = year_of_era as i32 + era as i32 * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    (
        year + if month <= 2 { 1 } else { 0 },
        month as u32,
        day as u32,
    )
}

fn unix_ms(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    millis: u32,
) -> i64 {
    days_from_civil(year, month, day) * 86_400_000
        + hour as i64 * 3_600_000
        + minute as i64 * 60_000
        + second as i64 * 1000
        + millis as i64
}

fn format_stamp(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let time = ms.rem_euclid(86_400_000) as u32;
    let (year, month, day) = civil_from_days(days);
    let hour = time / 3_600_000;
    let minute = (time % 3_600_000) / 60_000;
    let second = (time % 60_000) / 1000;
    let millis = time % 1000;
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}{millis:03}Z")
}

fn parse_stamp(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 19 || bytes[8] != b'T' || bytes[18] != b'Z' {
        return None;
    }
    let number = |start: usize, end: usize| {
        std::str::from_utf8(&bytes[start..end])
            .ok()
            .and_then(|text| text.parse::<u32>().ok())
    };
    Some(unix_ms(
        number(0, 4)? as i32,
        number(4, 6)?,
        number(6, 8)?,
        number(9, 11)?,
        number(11, 13)?,
        number(13, 15)?,
        number(15, 18)?,
    ))
}

fn stamp_from_name(name: &str) -> Option<i64> {
    let bytes = name.as_bytes();
    if bytes.len() < 28 {
        return None;
    }
    parse_stamp(std::str::from_utf8(&bytes[9..28]).ok()?)
}

pub(crate) fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut hash: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    message.push(0x80);
    while (message.len() % 64) != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks(64) {
        let mut words = [0u32; 64];
        for index in 0..16 {
            let start = index * 4;
            words[index] = u32::from_be_bytes([
                chunk[start],
                chunk[start + 1],
                chunk[start + 2],
                chunk[start + 3],
            ]);
        }
        for index in 16..64 {
            let small0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let small1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small0)
                .wrapping_add(words[index - 7])
                .wrapping_add(small1);
        }
        let mut a = hash[0];
        let mut b = hash[1];
        let mut c = hash[2];
        let mut d = hash[3];
        let mut e = hash[4];
        let mut f = hash[5];
        let mut g = hash[6];
        let mut h = hash[7];
        for index in 0..64 {
            let sum1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(sum1)
                .wrapping_add(choice)
                .wrapping_add(K[index])
                .wrapping_add(words[index]);
            let sum0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = sum0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        hash[0] = hash[0].wrapping_add(a);
        hash[1] = hash[1].wrapping_add(b);
        hash[2] = hash[2].wrapping_add(c);
        hash[3] = hash[3].wrapping_add(d);
        hash[4] = hash[4].wrapping_add(e);
        hash[5] = hash[5].wrapping_add(f);
        hash[6] = hash[6].wrapping_add(g);
        hash[7] = hash[7].wrapping_add(h);
    }
    let mut out = String::with_capacity(64);
    for word in hash {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        days_from_civil, format_stamp, parse_stamp, sha256, unique_id, unix_ms, HistoryHost,
        HistoryPaths, WorkspaceHistory, PROJECT_REASONS,
    };
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::{Rc, Weak};
    use std::thread;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("pipbong-history-test-{}", unique_id()));
            fs::create_dir_all(&path).expect("temp");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn expect(ok: bool, message: &str) -> bool {
        if !ok {
            eprintln!("Workspace history failed: {message}");
        }
        ok
    }

    fn write_bytes(path: &Path, bytes: &[u8]) -> bool {
        if let Some(parent) = path.parent() {
            if fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        fs::write(path, bytes).is_ok()
    }

    fn read_bytes(path: &Path) -> Vec<u8> {
        fs::read(path).unwrap_or_default()
    }

    fn exercise() -> bool {
        if !expect(
            sha256(b"abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "sha256",
        ) {
            return false;
        }
        let sample = unix_ms(2026, 12, 4, 3, 21, 45, 678);
        if !expect(
            days_from_civil(1970, 1, 1) == 0 && format_stamp(sample) == "20261204T032145678Z",
            "utc stamp",
        ) || !expect(
            parse_stamp("20261204T032145678Z") == Some(sample),
            "utc parse",
        ) {
            return false;
        }

        let fixture = TempDir::new();
        let profiles = fixture.path().join("profiles");
        let library = fixture.path().join("featureLibrary");
        let project = profiles.join("one").join("project.json");
        let entry = library.join("entry.json");
        let first = br#"{"version":1,"features":[],"targetWindowTitle":"one"}"#.to_vec();
        let second = br#"{"version":1,"features":[],"targetWindowTitle":"two"}"#.to_vec();
        let paths = Rc::new(RefCell::new(HistoryPaths {
            data_root: fixture.path().to_path_buf(),
            profiles_directory: profiles.clone(),
            library_directory: library.clone(),
            profile_id: "one".to_string(),
            project_path: project.clone(),
        }));
        let requested = Rc::new(RefCell::new(String::new()));
        let gui = Rc::new(Cell::new(true));
        let allow_save = Rc::new(Cell::new(true));
        let restored = Rc::new(Cell::new(0i32));
        let saw_restoring = Rc::new(Cell::new(true));
        let slot: Rc<RefCell<Weak<WorkspaceHistory>>> = Rc::new(RefCell::new(Weak::new()));
        let owner = thread::current().id();
        let mut host = HistoryHost::default();
        {
            let paths_cb = Rc::clone(&paths);
            let requested_cb = Rc::clone(&requested);
            let gui_cb = Rc::clone(&gui);
            host.paths = Some(Rc::new(move |profile| {
                *requested_cb.borrow_mut() = profile.to_string();
                gui_cb.set(gui_cb.get() && thread::current().id() == owner);
                paths_cb.borrow().clone()
            }));
        }
        {
            let allow = Rc::clone(&allow_save);
            let gui_cb = Rc::clone(&gui);
            host.prepare = Some(Rc::new(move |_| {
                gui_cb.set(gui_cb.get() && thread::current().id() == owner);
                allow.get()
            }));
        }
        {
            let restored_cb = Rc::clone(&restored);
            let gui_cb = Rc::clone(&gui);
            let slot_cb = Rc::clone(&slot);
            let saw = Rc::clone(&saw_restoring);
            host.restored = Some(Rc::new(move |_scope, _profile| {
                gui_cb.set(gui_cb.get() && thread::current().id() == owner);
                let weak = slot_cb.borrow().clone();
                if let Some(history) = weak.upgrade() {
                    if !history.is_restoring() {
                        saw.set(false);
                    }
                }
                restored_cb.set(restored_cb.get() + 1);
            }));
        }
        let history = Rc::new(WorkspaceHistory::new(host.clone(), fixture.path()));
        *slot.borrow_mut() = Rc::downgrade(&history);

        if !write_bytes(&project, &first) || !write_bytes(&entry, b"library-one") {
            return false;
        }
        if !expect(history.push("feature-toggle-enabled"), "capture project") {
            return false;
        }
        if !write_bytes(&project, &second) || !write_bytes(&entry, b"library-two") {
            return false;
        }
        if !expect(
            history.undo() && read_bytes(&project) == first && read_bytes(&entry) == b"library-two",
            "project undo leaves library alone",
        ) {
            return false;
        }
        if !expect(
            requested.borrow().as_str() == "one" && history.redo_count() == 1,
            "profile-specific opposite capture",
        ) {
            return false;
        }
        if !expect(
            history.redo() && read_bytes(&project) == second,
            "project redo",
        ) {
            return false;
        }
        allow_save.set(false);
        if !expect(
            !history.undo() && history.undo_count() == 1 && read_bytes(&project) == second,
            "save failure preserves history and content",
        ) {
            return false;
        }
        allow_save.set(true);
        if !expect(history.push("profile-edit"), "capture workspace") {
            return false;
        }
        if !write_bytes(&project, &first) || !write_bytes(&entry, b"library-three") {
            return false;
        }
        history.set_rename_denial(Some(library.clone()));
        if !expect(history.rename_denied(), "lock second directory") {
            return false;
        }
        let failed_safely = !history.undo()
            && history.undo_count() == 2
            && read_bytes(&project) == first
            && read_bytes(&entry) == b"library-three";
        history.set_rename_denial(None);
        if !expect(
            failed_safely,
            "second-directory failure rolls back first directory and preserves undo",
        ) {
            return false;
        }
        if !expect(
            history.undo()
                && read_bytes(&project) == second
                && read_bytes(&entry) == b"library-two",
            "workspace undo retry",
        ) {
            return false;
        }
        if !expect(
            history.redo()
                && read_bytes(&project) == first
                && read_bytes(&entry) == b"library-three",
            "workspace redo restores both trees",
        ) {
            return false;
        }
        if !expect(history.undo(), "undo before branching") {
            return false;
        }
        if !expect(
            history.push("profile-edit") && history.redo_count() == 0,
            "new branch clears redo",
        ) {
            return false;
        }
        for _ in 0..24 {
            if !history.push("feature-toggle-enabled") {
                return expect(false, "bounded undo depth");
            }
        }
        if !expect(history.undo_count() == 20, "bounded undo depth") {
            return false;
        }
        paths.borrow_mut().profiles_directory = fixture.path().join("../outside");
        if !expect(
            !history.undo() && history.undo_count() == 20,
            "reject escaped replacement path",
        ) {
            return false;
        }
        paths.borrow_mut().profiles_directory = profiles.clone();

        let corrupt_parent = fixture.path().join("corrupt-history");
        if fs::create_dir_all(&corrupt_parent).is_err() {
            return false;
        }
        let corrupt = WorkspaceHistory::new(host, &corrupt_parent);
        if !corrupt.push("profile-edit") {
            return false;
        }
        let storage = first_child_dir(&corrupt_parent);
        let snapshot = storage.as_ref().and_then(|path| first_child_dir(path));
        let Some(snapshot) = snapshot else {
            eprintln!("Workspace history failed: corrupt snapshot path");
            return false;
        };
        let missing = snapshot.join("profiles");
        let prefix = format!("{}/", fixture.path().display());
        let missing_text = missing.to_string_lossy();
        if !missing_text.starts_with(&prefix) || fs::remove_dir_all(&missing).is_err() {
            eprintln!("Workspace history failed: corrupt snapshot path");
            return false;
        }
        let before_corrupt = read_bytes(&project);
        if !expect(
            !corrupt.undo() && corrupt.undo_count() == 1 && read_bytes(&project) == before_corrupt,
            "missing snapshot tree cannot erase live workspace",
        ) {
            return false;
        }
        if !expect(
            restored.get() >= 5 && !history.is_restoring() && saw_restoring.get(),
            "reload callback and restore guard",
        ) {
            return false;
        }

        for reason in PROJECT_REASONS {
            if !write_bytes(&project, &first) || !write_bytes(&entry, b"before-project-edit") {
                return false;
            }
            if !history.push(reason) {
                return expect(
                    false,
                    "project-only command restores JSON without rewinding unrelated library/assets",
                );
            }
            if !write_bytes(&project, &second)
                || !write_bytes(&entry, b"library-change-after-project-edit")
            {
                return false;
            }
            if !history.undo()
                || read_bytes(&project) != first
                || read_bytes(&entry) != b"library-change-after-project-edit"
            {
                return expect(
                    false,
                    "project-only command restores JSON without rewinding unrelated library/assets",
                );
            }
        }
        for reason in [
            "feature-import-library",
            "feature-import-from-library",
            "feature-save-to-library",
            "unknown-command",
        ] {
            if !write_bytes(&entry, b"full-workspace") || !history.push(reason) {
                return expect(
                    false,
                    "asset/library and unknown commands retain full workspace rollback",
                );
            }
            if !write_bytes(&entry, b"changed")
                || !history.undo()
                || read_bytes(&entry) != b"full-workspace"
            {
                return expect(
                    false,
                    "asset/library and unknown commands retain full workspace rollback",
                );
            }
        }

        let block = vec![b'h'; 64 * 1024];
        for index in 0..128 {
            if !write_bytes(&library.join(format!("{index}.bin")), &block) {
                return false;
            }
        }
        let heartbeats = Rc::new(Cell::new(0i32));
        let reentry = Rc::new(Cell::new(false));
        let weak = Rc::downgrade(&history);
        let heartbeats_cb = Rc::clone(&heartbeats);
        let reentry_cb = Rc::clone(&reentry);
        history.set_pump(Some(Rc::new(move || {
            heartbeats_cb.set(heartbeats_cb.get() + 1);
            let Some(history) = weak.upgrade() else {
                return;
            };
            if history.is_busy() {
                let blocked = !history.push("nested") && !history.undo() && !history.redo();
                reentry_cb.set(blocked);
            }
        })));
        if !expect(
            history.push("profile-edit")
                && heartbeats.get() > 0
                && reentry.get()
                && gui.get()
                && !history.is_busy(),
            "worker copies keep GUI timers live, reject nested mutation, and keep callbacks on owner thread",
        ) {
            return false;
        }
        println!(
            "Workspace history: worker I/O, live event loop/reentry/GUI callbacks, undo+redo, locked-folder rollback, failed-save retention and depth/path guards OK"
        );
        true
    }

    fn first_child_dir(parent: &Path) -> Option<PathBuf> {
        let mut children = fs::read_dir(parent)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    Some(path)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        children.sort();
        children.into_iter().next()
    }

    #[test]
    fn probe() {
        assert!(exercise());
    }
}
