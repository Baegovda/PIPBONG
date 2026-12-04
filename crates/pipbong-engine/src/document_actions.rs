//! File commands for the open project.
//!
//! The menu, the heartbeat, and the window stay in C++. This module keeps the
//! busy gate, the save copies, and the import that finishes only after prepare.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use pipbong_model::{project_from_str, LoadOptions, Project};

use crate::{ProfileBook, ProjectWorkspace};

const CANCELLED: &str = "프로젝트가 바뀌어 파일 작업을 취소했어요. 다시 선택해 주세요.";
const IMPORT_CANCELLED: &str = "프로젝트가 바뀌어 패키지 가져오기를 취소했어요.";
const IMPORT_BLOCKED: &str = "편집 중에는 패키지를 가져올 수 없어요.";
const IMPORT_DEFER: &str = "편집을 마치면 패키지 가져오기를 계속해요.";
const IMPORT_PREPARE: &str = "패키지를 준비하지 못했어요. 다시 시도해 주세요.";
const IMPORT_SETTINGS: &str =
    "현재 프로필의 설정이나 메모를 저장하지 못했어요. 기존 프로필을 유지했어요.";
const IMPORT_PROFILE: &str = "프로필을 만들지 못했어요.";
const SAVED: &str = "저장됨";
const SAVE_LOG: &str = "변경 내용을 저장했습니다.";

/// What a package prepare returned.
#[derive(Clone)]
pub enum PrepareState {
    Pending,
    Ready(PathBuf),
    Failed(String),
}

/// Callbacks for one file-command owner.
pub struct DocHost {
    pub ready: Rc<dyn Fn() -> bool>,
    pub directory: Rc<dyn Fn() -> PathBuf>,
    pub checkpoint: Rc<dyn Fn(bool) -> bool>,
    pub prepare_import: Rc<dyn Fn() -> bool>,
    pub imported: Rc<dyn Fn()>,
    pub stop_sessions: Rc<dyn Fn()>,
    pub update: Rc<dyn Fn()>,
    pub exit: Rc<dyn Fn()>,
    pub log: Rc<dyn Fn(String)>,
    pub status: Rc<dyn Fn(String)>,
    pub error: Rc<dyn Fn(String, String)>,
    pub file: Rc<dyn Fn(String, PathBuf, bool) -> PathBuf>,
    pub restore: Rc<dyn Fn(&Path, &Path, Rc<dyn Fn() -> bool>) -> bool>,
    pub prepare: Rc<dyn Fn(&Path) -> PrepareState>,
    pub seal: Rc<dyn Fn() -> bool>,
    pub pack: Rc<dyn Fn(&Path, &Path) -> bool>,
}

#[derive(Clone)]
struct Snap {
    generation: u64,
    project: Rc<RefCell<Project>>,
    owner: String,
    active: String,
    directory: PathBuf,
    path: PathBuf,
    host_dir: PathBuf,
}

struct PendingImport {
    archive: PathBuf,
    snap: Snap,
    prepared: Option<PathBuf>,
    notice: bool,
}

struct Inner {
    workspace: ProjectWorkspace,
    book: ProfileBook,
    host: DocHost,
    alive: Rc<Cell<bool>>,
    gate: Rc<Cell<bool>>,
    busy: bool,
    export_dir: PathBuf,
    pending: Option<PendingImport>,
}

/// Save, open, export, and import without a window.
pub struct DocumentActions {
    inner: Rc<RefCell<Inner>>,
}

impl Clone for DocumentActions {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl DocumentActions {
    pub fn open(workspace: ProjectWorkspace, book: ProfileBook, host: DocHost) -> Self {
        let export_dir = workspace.directory();
        Self {
            inner: Rc::new(RefCell::new(Inner {
                workspace,
                book,
                host,
                alive: Rc::new(Cell::new(true)),
                gate: Rc::new(Cell::new(false)),
                busy: false,
                export_dir,
                pending: None,
            })),
        }
    }

    pub fn file_action_count(&self) -> i32 {
        12
    }

    pub fn menu_count(&self) -> i32 {
        2
    }

    pub fn busy(&self) -> bool {
        self.inner.borrow().busy
    }

    pub fn gate(&self) -> bool {
        self.inner.borrow().gate.get()
    }

    pub fn life(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.inner.borrow().alive)
    }

    pub fn dismiss(&self) {
        let alive = Rc::clone(&self.inner.borrow().alive);
        let gate = Rc::clone(&self.inner.borrow().gate);
        alive.set(false);
        gate.set(false);
        self.clear_import();
    }

    pub fn trigger_update(&self) {
        let update = Rc::clone(&self.inner.borrow().host.update);
        update();
    }

    pub fn trigger_exit(&self) {
        let exit = Rc::clone(&self.inner.borrow().host.exit);
        exit();
    }

    pub fn new_project(&self) {
        if !self.begin() {
            return;
        }
        let checkpoint = Rc::clone(&self.inner.borrow().host.checkpoint);
        if !checkpoint(false) {
            self.report_workspace("새 프로젝트");
            self.finish_busy();
            return;
        }
        if self.workspace().create_empty() {
            self.log("새 프로젝트를 준비했습니다.");
        }
        self.finish_busy();
    }

    pub fn open_project(&self) {
        if !self.ready() {
            return;
        }
        if !self.begin() {
            return;
        }
        let checkpoint = Rc::clone(&self.inner.borrow().host.checkpoint);
        if !checkpoint(false) {
            self.report_workspace("프로젝트 열기");
            self.finish_busy();
            return;
        }
        let initial = self.workspace().path();
        let path = self.select_file("프로젝트 열기", &initial, false);
        if path.as_os_str().is_empty() {
            self.finish_busy();
            return;
        }
        if !self.workspace().load(&path) {
            self.report_workspace("프로젝트 열기");
        }
        self.finish_busy();
    }

    pub fn save_project(&self) {
        if !self.begin() {
            return;
        }
        let snap = self.snapshot();
        if self.workspace().save() && self.current(&snap, false) {
            self.log(SAVE_LOG);
            self.status(SAVED);
        } else if self.inner.borrow().alive.get() {
            self.report_workspace("저장");
        }
        self.finish_busy();
    }

    pub fn save_project_as(&self) {
        if !self.begin() {
            return;
        }
        let snap = self.snapshot();
        let initial = self.workspace().path();
        let path = self.select_file("다른 이름으로 저장", &initial, true);
        if path.as_os_str().is_empty() || !self.current(&snap, false) {
            self.finish_busy();
            return;
        }
        if !self.workspace().save_as(&path) {
            self.report_workspace("다른 이름으로 저장");
            self.finish_busy();
            return;
        }
        if self.current(&snap, false) && self.workspace().path() == path {
            self.status(SAVED);
        }
        self.finish_busy();
    }

    pub fn export_package(&self) {
        if !self.begin() {
            return;
        }
        let snap = self.snapshot();
        let checkpoint = Rc::clone(&self.inner.borrow().host.checkpoint);
        if !checkpoint(true) {
            self.report_workspace("패키지 내보내기");
            self.finish_busy();
            return;
        }
        let workspace = self.workspace();
        if !workspace.save_settings() {
            self.report("패키지 내보내기", IMPORT_SETTINGS);
            self.finish_busy();
            return;
        }
        let initial = self.inner.borrow().export_dir.clone();
        let path = self.select_file("패키지 내보내기", &initial, true);
        if path.as_os_str().is_empty() || !self.current(&snap, false) {
            self.finish_busy();
            return;
        }
        let seal = Rc::clone(&self.inner.borrow().host.seal);
        if !seal() {
            self.report_workspace("패키지 내보내기");
            self.finish_busy();
            return;
        }
        let dest = pipbong_path(&path);
        let source = self.workspace().directory();
        let pack = Rc::clone(&self.inner.borrow().host.pack);
        if !pack(&source, &dest) {
            self.report("패키지 내보내기", "패키지를 만들지 못했어요.");
            self.finish_busy();
            return;
        }
        if let Some(parent) = dest.parent() {
            self.inner.borrow_mut().export_dir = parent.to_path_buf();
        }
        if self.current(&snap, false) {
            self.log("패키지를 내보냈습니다.");
            self.status("패키지를 내보냈습니다.");
        }
        self.finish_busy();
    }

    pub fn restore_project(&self) {
        if !self.begin() {
            return;
        }
        let snap = self.snapshot();
        let gate = Rc::clone(&self.inner.borrow().gate);
        let restore = Rc::clone(&self.inner.borrow().host.restore);
        let path = self.workspace().path();
        let directory = self.workspace().directory();
        let prepare = {
            let actions = self.clone();
            let snap = snap.clone();
            Rc::new(move || {
                if !actions.current(&snap, false) {
                    return false;
                }
                let stop = Rc::clone(&actions.inner.borrow().host.stop_sessions);
                stop();
                let checkpoint = Rc::clone(&actions.inner.borrow().host.checkpoint);
                checkpoint(true) && actions.current(&snap, false)
            })
        };
        gate.set(true);
        let ok = restore(&path, &directory, prepare);
        gate.set(false);
        if !self.inner.borrow().alive.get() || !ok || !self.current(&snap, false) {
            self.finish_busy();
            return;
        }
        if self.workspace().load(&path) {
            self.status("이전 저장본을 불러왔습니다.");
        } else {
            self.report_workspace("저장본 복구");
        }
        self.finish_busy();
    }

    pub fn import_package(&self) {
        if !self.ready() || !self.current_now() {
            self.report("패키지 가져오기", IMPORT_BLOCKED);
            return;
        }
        if !self.begin() {
            return;
        }
        let snap = self.snapshot();
        let initial = self.inner.borrow().export_dir.clone();
        let path = self.select_file("패키지 가져오기", &initial, false);
        if path.as_os_str().is_empty() || !self.current(&snap, false) {
            self.finish_busy();
            return;
        }
        let checkpoint = Rc::clone(&self.inner.borrow().host.checkpoint);
        if !checkpoint(true) {
            if self.inner.borrow().alive.get() {
                self.report_workspace("패키지 가져오기");
            }
            self.finish_busy();
            return;
        }
        let prepare_import = Rc::clone(&self.inner.borrow().host.prepare_import);
        if !prepare_import() {
            self.report("패키지 가져오기", IMPORT_SETTINGS);
            self.finish_busy();
            return;
        }
        if !self.current(&snap, false) {
            self.status(IMPORT_CANCELLED);
            self.finish_busy();
            return;
        }
        self.inner.borrow_mut().pending = Some(PendingImport {
            archive: path,
            snap,
            prepared: None,
            notice: false,
        });
        self.pump();
    }

    pub fn pump(&self) {
        let pending = self.inner.borrow().pending.is_some();
        if !pending {
            return;
        }
        if !self.inner.borrow().alive.get() {
            self.status(IMPORT_CANCELLED);
            self.clear_import();
            return;
        }
        let (archive, stored) = {
            let inner = self.inner.borrow();
            let pending = inner.pending.as_ref().expect("pending");
            (pending.archive.clone(), pending.prepared.clone())
        };
        if stored.is_none() {
            let prepare = Rc::clone(&self.inner.borrow().host.prepare);
            match prepare(&archive) {
                PrepareState::Pending => return,
                PrepareState::Failed(message) => {
                    let message = if message.is_empty() {
                        IMPORT_PREPARE.to_string()
                    } else {
                        message
                    };
                    self.report("패키지 가져오기", &message);
                    self.clear_import();
                    return;
                }
                PrepareState::Ready(path) => {
                    if let Some(pending) = self.inner.borrow_mut().pending.as_mut() {
                        pending.prepared = Some(path);
                    }
                }
            }
        }
        let ready = self.ready();
        if !ready {
            let noticed = self
                .inner
                .borrow()
                .pending
                .as_ref()
                .is_some_and(|pending| pending.notice);
            if !noticed {
                if let Some(pending) = self.inner.borrow_mut().pending.as_mut() {
                    pending.notice = true;
                }
                self.status(IMPORT_DEFER);
            }
            return;
        }
        let snap = self
            .inner
            .borrow()
            .pending
            .as_ref()
            .map(|pending| pending.snap.clone());
        let Some(snap) = snap else {
            return;
        };
        if !self.current(&snap, false) {
            self.status(IMPORT_CANCELLED);
            self.clear_import();
            return;
        }
        let checkpoint = Rc::clone(&self.inner.borrow().host.checkpoint);
        if !checkpoint(true) {
            if self.inner.borrow().alive.get() {
                self.report_workspace("패키지 가져오기");
            }
            self.clear_import();
            return;
        }
        if !self.inner.borrow().alive.get() {
            self.clear_import();
            return;
        }
        let prepare_import = Rc::clone(&self.inner.borrow().host.prepare_import);
        if !prepare_import() {
            self.report("패키지 가져오기", IMPORT_SETTINGS);
            self.clear_import();
            return;
        }
        if !self.current(&snap, false) || !self.inner.borrow().alive.get() {
            self.status(IMPORT_CANCELLED);
            self.clear_import();
            return;
        }
        let staged = self
            .inner
            .borrow()
            .pending
            .as_ref()
            .and_then(|pending| pending.prepared.clone());
        let Some(staged) = staged else {
            self.clear_import();
            return;
        };
        self.clear_import();
        match self.commit_staged(&staged) {
            Ok(_) => {
                if self.inner.borrow().alive.get() {
                    let imported = Rc::clone(&self.inner.borrow().host.imported);
                    imported();
                    self.log("패키지를 가져왔습니다.");
                }
            }
            Err(message) => {
                if self.inner.borrow().alive.get() {
                    self.report("패키지 가져오기", &message);
                }
            }
        }
    }

    fn commit_staged(&self, staged: &Path) -> Result<String, String> {
        let text = fs::read_to_string(staged.join("project.json"))
            .map_err(|_| IMPORT_PREPARE.to_string())?;
        let project = project_from_str(&text, LoadOptions::default())
            .map_err(|_| IMPORT_PREPARE.to_string())?;
        let book = self.book();
        let id = book.add_profile("가져온 프로필");
        if id.is_empty() {
            return Err(IMPORT_PROFILE.to_string());
        }
        let dir = book.profile_dir(&id);
        let path = book.project_path(&id);
        if !book.write_project(&path, &project, &dir) || !book.set_active(&id) {
            return Err(IMPORT_PROFILE.to_string());
        }
        Ok(id)
    }

    fn select_file(&self, title: &str, initial: &Path, save: bool) -> PathBuf {
        let gate = Rc::clone(&self.inner.borrow().gate);
        let file = Rc::clone(&self.inner.borrow().host.file);
        let alive = Rc::clone(&self.inner.borrow().alive);
        let snap = self.snapshot();
        gate.set(true);
        let path = file(title.to_string(), initial.to_path_buf(), save);
        gate.set(false);
        if !alive.get() || !self.current(&snap, false) {
            self.status(CANCELLED);
            return PathBuf::new();
        }
        path
    }

    fn snapshot(&self) -> Snap {
        let host_dir = {
            let directory = Rc::clone(&self.inner.borrow().host.directory);
            directory()
        };
        let workspace = self.workspace();
        let book = self.book();
        Snap {
            generation: workspace.generation(),
            project: workspace.project(),
            owner: workspace.profile_id(),
            active: book.active_id(),
            directory: workspace.directory(),
            path: workspace.path(),
            host_dir,
        }
    }

    fn current(&self, snap: &Snap, path_matches: bool) -> bool {
        if !self.inner.borrow().alive.get() {
            return false;
        }
        let host_dir = {
            let directory = Rc::clone(&self.inner.borrow().host.directory);
            directory()
        };
        let workspace = self.workspace();
        let book = self.book();
        workspace.generation() == snap.generation
            && Rc::ptr_eq(&workspace.project(), &snap.project)
            && workspace.profile_id() == snap.owner
            && book.active_id() == snap.active
            && workspace.directory() == snap.directory
            && host_dir == snap.host_dir
            && (!path_matches || workspace.path() == snap.path)
    }

    fn current_now(&self) -> bool {
        let snap = self.snapshot();
        self.current(&snap, false)
    }

    fn ready(&self) -> bool {
        let ready = Rc::clone(&self.inner.borrow().host.ready);
        ready()
    }

    fn begin(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        if !inner.alive.get() || inner.busy {
            return false;
        }
        inner.busy = true;
        true
    }

    fn finish_busy(&self) {
        self.inner.borrow_mut().busy = false;
    }

    fn clear_import(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.pending = None;
        inner.busy = false;
    }

    fn workspace(&self) -> ProjectWorkspace {
        self.inner.borrow().workspace.clone()
    }

    fn book(&self) -> ProfileBook {
        self.inner.borrow().book.clone()
    }

    fn log(&self, text: &str) {
        let log = Rc::clone(&self.inner.borrow().host.log);
        log(text.to_string());
    }

    fn status(&self, text: &str) {
        let status = Rc::clone(&self.inner.borrow().host.status);
        status(text.to_string());
    }

    fn report(&self, title: &str, message: &str) {
        let error = Rc::clone(&self.inner.borrow().host.error);
        error(title.to_string(), message.to_string());
    }

    fn report_workspace(&self, title: &str) {
        let message = self.workspace().error();
        let message = if message.is_empty() {
            "저장하지 못했어요.".to_string()
        } else {
            message
        };
        self.report(title, &message);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.pending = None;
        self.busy = false;
        self.alive.set(false);
        self.gate.set(false);
    }
}

fn pipbong_path(path: &Path) -> PathBuf {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if extension.eq_ignore_ascii_case("pipbong") {
        path.to_path_buf()
    } else {
        path.with_extension("pipbong")
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::{Rc, Weak};
    use std::time::{SystemTime, UNIX_EPOCH};

    use pipbong_model::{project_from_str, project_to_string, LoadOptions, Project};

    use super::{
        DocHost, DocumentActions, PrepareState, IMPORT_BLOCKED, IMPORT_DEFER, IMPORT_PREPARE,
    };
    use crate::profile_package::{pack_directory, unpack_to_directory};
    use crate::{ProfileBook, ProjectWorkspace, WsHost};

    fn fail(detail: &str) -> ! {
        panic!("Document actions FAILED: {detail}");
    }

    fn expect(condition: bool, detail: &str) {
        if !condition {
            fail(detail);
        }
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct World {
        workspace: ProjectWorkspace,
        dialogs: i32,
        logs: Vec<String>,
        errors: Vec<String>,
        statuses: Vec<String>,
        packed: Vec<PathBuf>,
        updates: i32,
        exits: i32,
        stops: i32,
        checkpoints: i32,
        saw_gate: bool,
        ready: bool,
        release: bool,
        missing: bool,
        replace: bool,
        nested: bool,
        cancel: bool,
        chosen: PathBuf,
        replaced: PathBuf,
        export_path: PathBuf,
        archive: PathBuf,
        canonical: PathBuf,
    }

    fn feature_name(path: &Path, id: &str) -> String {
        let Ok(text) = fs::read_to_string(path) else {
            return String::new();
        };
        let Ok(project) = project_from_str(&text, LoadOptions::default()) else {
            return String::new();
        };
        project
            .feature_by_id(id)
            .map(|feature| feature.name().to_string())
            .unwrap_or_default()
    }

    fn memory_name(workspace: &ProjectWorkspace, id: &str) -> String {
        workspace
            .project()
            .borrow()
            .feature_by_id(id)
            .map(|feature| feature.name().to_string())
            .unwrap_or_default()
    }

    fn set_name(workspace: &ProjectWorkspace, id: &str, name: &str) {
        if let Some(feature) = workspace.project().borrow_mut().feature_by_id_mut(id) {
            feature.set_name(name);
        }
        workspace.set_modified(true);
    }

    fn write_named(path: &Path, directory: &Path, name: &str) {
        let mut project = Project::default();
        project.set_project_directory(directory.to_string_lossy().to_string());
        project.add_feature_with_id("doc-actions", name);
        let text = project_to_string(&project).unwrap_or_default();
        let _ = fs::write(path, text);
    }

    fn host_for(
        world: &Rc<RefCell<World>>,
        slot: &Rc<RefCell<Option<DocumentActions>>>,
        prepares: &Rc<Cell<i32>>,
    ) -> DocHost {
        let weak_slot = Rc::downgrade(slot);
        let file_world = Rc::clone(world);
        let file_slot = weak_slot.clone();
        DocHost {
            ready: {
                let world = Rc::clone(world);
                Rc::new(move || world.borrow().ready)
            },
            directory: {
                let world = Rc::clone(world);
                Rc::new(move || world.borrow().workspace.directory())
            },
            checkpoint: {
                let world = Rc::clone(world);
                Rc::new(move |_| {
                    world.borrow_mut().checkpoints += 1;
                    world.borrow().workspace.checkpoint()
                })
            },
            prepare_import: Rc::new(|| true),
            imported: {
                let world = Rc::clone(world);
                Rc::new(move || {
                    let workspace = world.borrow().workspace.clone();
                    let _ = workspace.load_active();
                })
            },
            stop_sessions: {
                let world = Rc::clone(world);
                Rc::new(move || world.borrow_mut().stops += 1)
            },
            update: {
                let world = Rc::clone(world);
                Rc::new(move || world.borrow_mut().updates += 1)
            },
            exit: {
                let world = Rc::clone(world);
                Rc::new(move || world.borrow_mut().exits += 1)
            },
            log: {
                let world = Rc::clone(world);
                Rc::new(move |text| world.borrow_mut().logs.push(text))
            },
            status: {
                let world = Rc::clone(world);
                Rc::new(move |text| world.borrow_mut().statuses.push(text))
            },
            error: {
                let world = Rc::clone(world);
                Rc::new(move |_title, message| world.borrow_mut().errors.push(message))
            },
            file: Rc::new(move |title, _initial, _save| {
                file_world.borrow_mut().dialogs += 1;
                let gate = file_slot
                    .upgrade()
                    .and_then(|slot| slot.borrow().as_ref().map(|actions| actions.gate()))
                    .unwrap_or(false);
                if title.contains("다른 이름으로") {
                    file_world.borrow_mut().saw_gate = gate;
                }
                let nested = file_world.borrow().nested;
                let replace = file_world.borrow().replace;
                let cancel = file_world.borrow().cancel;
                if nested {
                    file_world.borrow_mut().nested = false;
                    let actions = file_slot.upgrade().and_then(|slot| slot.borrow().clone());
                    if let Some(actions) = actions {
                        actions.save_project_as();
                    }
                    return file_world.borrow().chosen.clone();
                }
                if replace {
                    file_world.borrow_mut().replace = false;
                    let workspace = file_world.borrow().workspace.clone();
                    let _ = workspace.create_empty();
                    return file_world.borrow().replaced.clone();
                }
                if cancel || title.contains("열기") {
                    return PathBuf::new();
                }
                if title.contains("내보내기") {
                    return file_world.borrow().export_path.clone();
                }
                if title.contains("가져오기") {
                    return file_world.borrow().archive.clone();
                }
                file_world.borrow().chosen.clone()
            }),
            restore: {
                let world = Rc::clone(world);
                Rc::new(move |path, directory, prepare| {
                    if !prepare() {
                        return false;
                    }
                    write_named(path, directory, "recovered");
                    let canonical = world.borrow().canonical.clone();
                    write_named(&canonical, directory, "recovered");
                    true
                })
            },
            prepare: {
                let world = Rc::clone(world);
                let prepares = Rc::clone(prepares);
                Rc::new(move |archive| {
                    prepares.set(prepares.get() + 1);
                    let missing = world.borrow().missing;
                    let release = world.borrow().release;
                    if missing {
                        return PrepareState::Failed(String::new());
                    }
                    if !release {
                        return PrepareState::Pending;
                    }
                    let dest = world
                        .borrow()
                        .workspace
                        .directory()
                        .join(format!("staged-{}", prepares.get()));
                    if !unpack_to_directory(archive, &dest) {
                        return PrepareState::Failed(IMPORT_PREPARE.to_string());
                    }
                    PrepareState::Ready(dest)
                })
            },
            seal: Rc::new(|| true),
            pack: {
                let world = Rc::clone(world);
                Rc::new(move |source, dest| {
                    world.borrow_mut().packed.push(dest.to_path_buf());
                    pack_directory(source, dest)
                })
            },
        }
    }

    #[test]
    fn document_actions_match_the_scripted_checks() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("pipbong-doc-{}-{nanos}", std::process::id()));
        let _temp = TempDir(root.clone());
        let book = ProfileBook::create(&root);
        let workspace = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace: Rc::new(|| true),
                may_write: Rc::new(|| true),
                changed: Rc::new(|| {}),
            },
        );
        expect(workspace.load_active(), "load the active profile");
        let canonical = book.project_path(&book.active_id());
        let world = Rc::new(RefCell::new(World {
            workspace: workspace.clone(),
            dialogs: 0,
            logs: Vec::new(),
            errors: Vec::new(),
            statuses: Vec::new(),
            packed: Vec::new(),
            updates: 0,
            exits: 0,
            stops: 0,
            checkpoints: 0,
            saw_gate: false,
            ready: true,
            release: true,
            missing: false,
            replace: false,
            nested: false,
            cancel: false,
            chosen: root.join("chosen.json"),
            replaced: root.join("replaced.json"),
            export_path: root.join("export.pipbong"),
            archive: root.join("incoming.pipbong"),
            canonical: canonical.clone(),
        }));
        let prepares = Rc::new(Cell::new(0));
        let slot = Rc::new(RefCell::new(None));
        let actions = DocumentActions::open(
            workspace.clone(),
            book.clone(),
            host_for(&world, &slot, &prepares),
        );
        *slot.borrow_mut() = Some(actions.clone());
        let staged = root.join("incoming-src");
        fs::create_dir_all(&staged).unwrap_or_default();
        let mut incoming = Project::default();
        incoming.set_project_directory(workspace.directory().to_string_lossy().to_string());
        incoming.add_feature_with_id("doc-actions", "incoming");
        fs::write(
            staged.join("project.json"),
            project_to_string(&incoming).unwrap_or_default(),
        )
        .unwrap_or_default();
        expect(
            pack_directory(&staged, &world.borrow().archive),
            "incoming archive",
        );

        expect(actions.file_action_count() == 12, "file menu");
        expect(actions.menu_count() == 2, "menu bar");
        actions.trigger_update();
        actions.trigger_exit();
        expect(world.borrow().updates == 1, "update command");
        expect(world.borrow().exits == 1, "exit command");

        workspace
            .project()
            .borrow_mut()
            .add_feature_with_id("doc-actions", "before");
        workspace.set_modified(true);
        actions.save_project_as();
        expect(world.borrow().dialogs == 1, "one save dialog");
        expect(world.borrow().saw_gate, "gate held during save");
        expect(!actions.gate(), "gate released");
        expect(world.borrow().errors.is_empty(), "save as errors");
        expect(actions.busy() == false, "save as finished");
        expect(
            workspace.path() == world.borrow().chosen,
            "path is the chosen file",
        );
        expect(
            feature_name(&world.borrow().chosen, "doc-actions") == "before",
            "chosen copy",
        );
        expect(
            feature_name(&canonical, "doc-actions") == "before",
            "profile copy",
        );

        let dialogs = world.borrow().dialogs;
        world.borrow_mut().nested = true;
        actions.save_project_as();
        expect(world.borrow().dialogs == dialogs + 1, "nested dialog");
        expect(
            feature_name(&canonical, "doc-actions") == "before",
            "nested keeps the name",
        );

        set_name(&workspace, "doc-actions", "after");
        actions.save_project();
        expect(!world.borrow().logs.is_empty(), "save log");
        expect(
            feature_name(&world.borrow().chosen, "doc-actions") == "after"
                && feature_name(&canonical, "doc-actions") == "after",
            "both copies after save",
        );
        expect(
            workspace.path() == world.borrow().chosen,
            "save keeps the path",
        );

        actions.export_package();
        expect(world.borrow().packed.len() == 1, "one export");
        expect(world.borrow().export_path.is_file(), "export file");

        let stops = world.borrow().stops;
        let checkpoints = world.borrow().checkpoints;
        actions.restore_project();
        expect(world.borrow().stops == stops + 1, "restore stops");
        expect(
            world.borrow().checkpoints > checkpoints,
            "restore checkpoint",
        );
        expect(
            memory_name(&workspace, "doc-actions") == "recovered",
            "restored memory",
        );
        expect(
            feature_name(&world.borrow().chosen, "doc-actions") == "recovered"
                && feature_name(&canonical, "doc-actions") == "recovered",
            "restored files",
        );

        set_name(&workspace, "doc-actions", "before");
        actions.save_project();
        expect(
            feature_name(&canonical, "doc-actions") == "before"
                && feature_name(&workspace.path(), "doc-actions") == "before",
            "outgoing file is before",
        );

        let statuses = world.borrow().statuses.len();
        world.borrow_mut().errors.clear();
        world.borrow_mut().replace = true;
        actions.save_project_as();
        expect(!world.borrow().replaced.exists(), "replaced file");
        expect(world.borrow().statuses.len() > statuses, "replace status");
        expect(world.borrow().errors.is_empty(), "replace errors");
        expect(
            feature_name(&canonical, "doc-actions") == "before",
            "disk stays before",
        );
        expect(workspace.load(&canonical), "reload the outgoing file");

        let packed = world.borrow().packed.len();
        world.borrow_mut().cancel = true;
        world.borrow_mut().errors.clear();
        actions.export_package();
        world.borrow_mut().cancel = false;
        expect(world.borrow().packed.len() == packed, "cancelled export");
        expect(world.borrow().errors.is_empty(), "cancel errors");

        let dialogs = world.borrow().dialogs;
        world.borrow_mut().ready = false;
        actions.open_project();
        expect(world.borrow().dialogs == dialogs, "blocked open");

        let len = book.len();
        let active = book.active_id();
        world.borrow_mut().errors.clear();
        actions.import_package();
        expect(
            world
                .borrow()
                .errors
                .iter()
                .any(|error| error == IMPORT_BLOCKED),
            "blocked import",
        );
        expect(
            book.len() == len && book.active_id() == active,
            "profile stays",
        );
        expect(!actions.busy(), "blocked import is idle");

        world.borrow_mut().ready = true;
        world.borrow_mut().missing = true;
        world.borrow_mut().release = true;
        world.borrow_mut().errors.clear();
        actions.import_package();
        expect(
            world
                .borrow()
                .errors
                .iter()
                .any(|error| error == IMPORT_PREPARE),
            "empty prepare",
        );
        expect(
            book.len() == len && book.active_id() == active,
            "empty prepare stays",
        );
        expect(!actions.busy(), "empty prepare finished");
        world.borrow_mut().missing = false;

        prepares.set(0);
        world.borrow_mut().release = false;
        world.borrow_mut().ready = true;
        actions.import_package();
        expect(actions.busy(), "prepare still pending");
        expect(book.len() == len, "pending does not publish");
        expect(prepares.get() == 1, "first prepare");

        world.borrow_mut().ready = false;
        world.borrow_mut().release = true;
        world.borrow_mut().statuses.clear();
        actions.pump();
        expect(prepares.get() == 2, "second prepare");
        expect(
            world
                .borrow()
                .statuses
                .iter()
                .any(|status| status == IMPORT_DEFER),
            "deferred import",
        );
        expect(actions.busy(), "deferred stays busy");
        expect(book.len() == len, "defer does not publish");

        let third = prepares.get();
        world.borrow_mut().ready = true;
        actions.pump();
        expect(prepares.get() == third, "stored prepare");
        expect(book.len() == len + 1, "imported profile");
        expect(book.active_id() != active, "imported profile is active");
        expect(
            memory_name(&workspace, "doc-actions") == "incoming",
            "imported name",
        );
        expect(
            feature_name(&canonical, "doc-actions") == "before",
            "outgoing file stays",
        );
        expect(!actions.busy(), "import finished");

        let len = book.len();
        let active = book.active_id();
        drop_while_pending(&root, &book);
        expect(
            book.len() == len && book.active_id() == active,
            "dropped import",
        );
        kill_on_checkpoint(&root, &book);
        expect(
            book.len() == len && book.active_id() == active,
            "killed import",
        );
        dismiss_during_file(&root, &book);
        expect(
            book.len() == len && book.active_id() == active,
            "dismissed save",
        );
    }

    fn dismiss_during_file(root: &Path, book: &ProfileBook) {
        let workspace = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace: Rc::new(|| true),
                may_write: Rc::new(|| true),
                changed: Rc::new(|| {}),
            },
        );
        expect(workspace.load_active(), "dismiss load");
        let dest = root.join("dismissed.json");
        let chosen = dest.clone();
        let slot: Rc<RefCell<Option<DocumentActions>>> = Rc::new(RefCell::new(None));
        let weak = Rc::downgrade(&slot);
        let actions = DocumentActions::open(
            workspace,
            book.clone(),
            DocHost {
                ready: Rc::new(|| true),
                directory: Rc::new(PathBuf::new),
                checkpoint: Rc::new(|_| true),
                prepare_import: Rc::new(|| true),
                imported: Rc::new(|| {}),
                stop_sessions: Rc::new(|| {}),
                update: Rc::new(|| {}),
                exit: Rc::new(|| {}),
                log: Rc::new(|_| {}),
                status: Rc::new(|_| {}),
                error: Rc::new(|_, _| {}),
                file: Rc::new(move |_title, _initial, _save| {
                    let actions = weak.upgrade().and_then(|slot| slot.borrow().clone());
                    if let Some(actions) = actions {
                        actions.dismiss();
                    }
                    chosen.clone()
                }),
                restore: Rc::new(|_, _, _| true),
                prepare: Rc::new(|_| PrepareState::Pending),
                seal: Rc::new(|| true),
                pack: Rc::new(|_, _| true),
            },
        );
        *slot.borrow_mut() = Some(actions.clone());
        actions.save_project_as();
        expect(!dest.exists(), "dismissed file");
        expect(!actions.gate(), "dismissed gate");
    }

    fn drop_while_pending(root: &Path, book: &ProfileBook) {
        let workspace = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace: Rc::new(|| true),
                may_write: Rc::new(|| true),
                changed: Rc::new(|| {}),
            },
        );
        let archive = root.join("drop.pipbong");
        let _ = fs::write(&archive, b"pending");
        let release = Rc::new(Cell::new(false));
        let actions = DocumentActions::open(
            workspace,
            book.clone(),
            side_host(archive, Rc::clone(&release), Rc::new(Cell::new(0)), None),
        );
        let life = actions.life();
        actions.import_package();
        expect(actions.busy(), "drop stays pending");
        drop(actions);
        expect(!life.get(), "dropped controller");
    }

    fn kill_on_checkpoint(root: &Path, book: &ProfileBook) {
        let workspace = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace: Rc::new(|| true),
                may_write: Rc::new(|| true),
                changed: Rc::new(|| {}),
            },
        );
        let archive = root.join("kill.pipbong");
        let staged = root.join("kill-src");
        let _ = fs::create_dir_all(&staged);
        let mut project = Project::default();
        project.add_feature_with_id("doc-actions", "incoming");
        let _ = fs::write(
            staged.join("project.json"),
            project_to_string(&project).unwrap_or_default(),
        );
        expect(pack_directory(&staged, &archive), "kill archive");
        let passes = Rc::new(Cell::new(0));
        let slot: Rc<RefCell<Option<DocumentActions>>> = Rc::new(RefCell::new(None));
        let actions = DocumentActions::open(
            workspace,
            book.clone(),
            side_host(
                archive,
                Rc::new(Cell::new(true)),
                Rc::clone(&passes),
                Some(Rc::downgrade(&slot)),
            ),
        );
        *slot.borrow_mut() = Some(actions.clone());
        actions.import_package();
        expect(passes.get() >= 2, "second checkpoint");
        expect(!actions.life().get(), "checkpoint dismissed the controller");
        slot.borrow_mut().take();
    }

    fn side_host(
        archive: PathBuf,
        release: Rc<Cell<bool>>,
        passes: Rc<Cell<i32>>,
        slot: Option<Weak<RefCell<Option<DocumentActions>>>>,
    ) -> DocHost {
        let errors = Rc::new(RefCell::new(Vec::<String>::new()));
        DocHost {
            ready: Rc::new(|| true),
            directory: Rc::new(PathBuf::new),
            checkpoint: {
                let passes = Rc::clone(&passes);
                let slot = slot.clone();
                Rc::new(move |_| {
                    let pass = passes.get() + 1;
                    passes.set(pass);
                    if pass >= 2 {
                        if let Some(slot) = &slot {
                            if let Some(slot) = slot.upgrade() {
                                let actions = slot.borrow().clone();
                                if let Some(actions) = actions {
                                    actions.dismiss();
                                }
                            }
                        }
                        return false;
                    }
                    true
                })
            },
            prepare_import: Rc::new(|| true),
            imported: Rc::new(|| {}),
            stop_sessions: Rc::new(|| {}),
            update: Rc::new(|| {}),
            exit: Rc::new(|| {}),
            log: Rc::new(|_| {}),
            status: Rc::new(|_| {}),
            error: {
                let errors = Rc::clone(&errors);
                Rc::new(move |_title, message| errors.borrow_mut().push(message))
            },
            file: {
                let archive = archive.clone();
                Rc::new(move |_title, _initial, _save| archive.clone())
            },
            restore: Rc::new(|_path, _dir, _prepare| true),
            prepare: {
                let release = Rc::clone(&release);
                let archive = archive.clone();
                Rc::new(move |source| {
                    if !release.get() {
                        return PrepareState::Pending;
                    }
                    let dest = source.with_extension("staged");
                    if !unpack_to_directory(&archive, &dest) && !unpack_to_directory(source, &dest)
                    {
                        return PrepareState::Failed(IMPORT_PREPARE.to_string());
                    }
                    PrepareState::Ready(dest)
                })
            },
            seal: Rc::new(|| true),
            pack: Rc::new(|_source, _dest| true),
        }
    }
}
