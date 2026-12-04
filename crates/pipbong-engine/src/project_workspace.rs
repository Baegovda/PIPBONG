//! Profile documents and profile switches.
//! A locked settings or list file is a scripted path, not a Windows lock.
//! The queued switch is pumped by the test. There is no timer.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use pipbong_model::{
    project_from_str, project_to_string, Block, ImageFindBlock, LoadOptions, Project,
};

const PARTIAL_SAVE: &str = "선택한 파일은 저장했지만 프로필 저장본을 갱신하지 못했어요. 편집 내용과 이전 저장 경로를 유지했어요. 파일 잠금을 해제한 뒤 다시 저장해 주세요.";

#[derive(Clone, PartialEq, Eq)]
struct Settings {
    auto: bool,
    linked: String,
    sub: String,
    sub_path: String,
    armed: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto: true,
            linked: String::new(),
            sub: String::new(),
            sub_path: String::new(),
            armed: String::new(),
        }
    }
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        settings.auto = false;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "auto" => settings.auto = value == "true",
                "linked" => settings.linked = value.to_string(),
                "sub" => settings.sub = value.to_string(),
                "subpath" => settings.sub_path = value.to_string(),
                "armed" => settings.armed = value.to_string(),
                _ => {}
            }
        }
        settings
    }

    fn text(&self) -> String {
        format!(
            "auto={}\nlinked={}\nsub={}\nsubpath={}\narmed={}\n",
            self.auto, self.linked, self.sub, self.sub_path, self.armed
        )
    }
}

struct BookInner {
    root: PathBuf,
    rows: Vec<String>,
    active: String,
    inherited: Settings,
    cache: Vec<(String, Settings)>,
    locks: HashSet<PathBuf>,
    ready: bool,
}

/// Profiles stored as real files under one folder.
pub struct ProfileBook {
    inner: Rc<RefCell<BookInner>>,
}

impl Clone for ProfileBook {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl ProfileBook {
    pub fn create(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        let _ = fs::create_dir_all(&root);
        let book = Self {
            inner: Rc::new(RefCell::new(BookInner {
                root,
                rows: Vec::new(),
                active: String::new(),
                inherited: Settings::default(),
                cache: Vec::new(),
                locks: HashSet::new(),
                ready: false,
            })),
        };
        let id = "default".to_string();
        let dir = book.profile_dir(&id);
        let _ = fs::create_dir_all(&dir);
        book.write_settings_file(&id, &Settings::default());
        book.write_project(
            &book.project_path(&id),
            &starter_project(&dir, "예시 기능"),
            &dir,
        );
        {
            let mut inner = book.inner.borrow_mut();
            inner.rows.push(id.clone());
            inner.active = id;
        }
        book.write_manifest();
        book.inner.borrow_mut().ready = true;
        book
    }

    pub fn ready(&self) -> bool {
        self.inner.borrow().ready
    }

    pub fn len(&self) -> usize {
        self.inner.borrow().rows.len()
    }

    pub fn active_id(&self) -> String {
        self.inner.borrow().active.clone()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.inner.borrow().rows.iter().any(|row| row == id)
    }

    pub fn set_inherited(&self, linked: &str, sub: &str, sub_path: &str, armed: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.inherited.linked = linked.to_string();
        inner.inherited.sub = sub.to_string();
        inner.inherited.sub_path = sub_path.to_string();
        inner.inherited.armed = armed.to_string();
    }

    /// A new profile stays inactive and does not copy the inherited bindings.
    pub fn add_profile(&self, name: &str) -> String {
        let _inherited = self.inner.borrow().inherited.clone();
        let id = unique_id(&self.inner.borrow().rows, name);
        let dir = self.profile_dir(&id);
        if fs::create_dir_all(&dir).is_err() {
            return String::new();
        }
        if !self.write_settings_file(&id, &Settings::default()) {
            return String::new();
        }
        if !self.write_project(
            &self.project_path(&id),
            &starter_project(&dir, "예시 기능"),
            &dir,
        ) {
            return String::new();
        }
        let text = {
            let inner = self.inner.borrow();
            let mut rows = inner.rows.clone();
            rows.push(id.clone());
            manifest_text(&rows, &inner.active)
        };
        if !self.write_bytes(&self.manifest_path(), text.as_bytes()) {
            return String::new();
        }
        self.inner.borrow_mut().rows.push(id.clone());
        id
    }

    pub fn set_active(&self, id: &str) -> bool {
        let text = {
            let inner = self.inner.borrow();
            if !inner.rows.iter().any(|row| row == id) {
                return false;
            }
            manifest_text(&inner.rows, id)
        };
        if !self.write_bytes(&self.manifest_path(), text.as_bytes()) {
            return false;
        }
        self.inner.borrow_mut().active = id.to_string();
        true
    }

    pub fn remove_profile(&self, id: &str) -> bool {
        let (text, dir, active) = {
            let inner = self.inner.borrow();
            if !inner.rows.iter().any(|row| row == id) {
                return false;
            }
            let rows: Vec<String> = inner
                .rows
                .iter()
                .filter(|row| *row != id)
                .cloned()
                .collect();
            let active = if inner.active == id {
                rows.first().cloned().unwrap_or_default()
            } else {
                inner.active.clone()
            };
            (manifest_text(&rows, &active), inner.root.join(id), active)
        };
        if !self.write_bytes(&self.manifest_path(), text.as_bytes()) {
            return false;
        }
        {
            let mut inner = self.inner.borrow_mut();
            inner.rows.retain(|row| row != id);
            inner.cache.retain(|(key, _)| key != id);
            inner.active = active;
        }
        let _ = fs::remove_dir_all(dir);
        true
    }

    pub fn save_named(&self, id: &str, feature: &str) -> bool {
        let dir = self.profile_dir(id);
        self.write_project(
            &self.project_path(id),
            &starter_project(&dir, feature),
            &dir,
        )
    }

    pub fn store_binding(&self, id: &str, linked: &str, sub: &str, sub_path: &str, armed: &str) {
        let mut settings = self.read_settings(id);
        settings.linked = linked.to_string();
        settings.sub = sub.to_string();
        settings.sub_path = sub_path.to_string();
        settings.armed = armed.to_string();
        self.write_settings_file(id, &settings);
        self.remember(id, settings);
    }

    pub fn linked(&self, id: &str) -> String {
        self.read_settings(id).linked
    }

    pub fn sub_title(&self, id: &str) -> String {
        self.read_settings(id).sub
    }

    pub fn armed(&self, id: &str) -> String {
        self.read_settings(id).armed
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.inner.borrow().root.join("manifest.json")
    }

    pub fn profile_dir(&self, id: &str) -> PathBuf {
        self.inner.borrow().root.join(id)
    }

    pub fn project_path(&self, id: &str) -> PathBuf {
        self.profile_dir(id).join("project.json")
    }

    pub fn settings_path(&self, id: &str) -> PathBuf {
        self.profile_dir(id).join("profile-settings.json")
    }

    pub fn lock(&self, path: &Path) {
        let mut inner = self.inner.borrow_mut();
        inner.locks.insert(path.to_path_buf());
        if let Ok(canonical) = path.canonicalize() {
            inner.locks.insert(canonical);
        }
    }

    pub fn unlock(&self, path: &Path) {
        let mut inner = self.inner.borrow_mut();
        inner.locks.remove(path);
        if let Ok(canonical) = path.canonicalize() {
            inner.locks.remove(&canonical);
        }
    }

    pub fn read_project(&self, id: &str) -> Option<Project> {
        let path = self.project_path(id);
        if !path.exists() {
            let dir = self.profile_dir(id);
            let project = starter_project(&dir, "예시 기능");
            if !self.write_project(&path, &project, &dir) {
                return None;
            }
            return Some(project);
        }
        let text = fs::read_to_string(&path).ok()?;
        project_from_str(&text, LoadOptions::default()).ok()
    }

    pub fn write_project(&self, path: &Path, project: &Project, directory: &Path) -> bool {
        if self.locked(path) {
            return false;
        }
        let mut copy = project.clone();
        copy.set_project_directory(directory.to_string_lossy().to_string());
        let Ok(text) = project_to_string(&copy) else {
            return false;
        };
        self.write_bytes(path, text.as_bytes())
    }

    fn write_settings_file(&self, id: &str, settings: &Settings) -> bool {
        self.write_bytes(&self.settings_path(id), settings.text().as_bytes())
    }

    fn read_settings(&self, id: &str) -> Settings {
        let path = self.settings_path(id);
        fs::read_to_string(path)
            .map(|text| Settings::parse(&text))
            .unwrap_or_default()
    }

    fn remember(&self, id: &str, settings: Settings) {
        let mut inner = self.inner.borrow_mut();
        if let Some((_, stored)) = inner.cache.iter_mut().find(|(key, _)| key == id) {
            *stored = settings;
        } else {
            inner.cache.push((id.to_string(), settings));
        }
    }

    fn cached(&self, id: &str) -> Option<Settings> {
        self.inner
            .borrow()
            .cache
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, settings)| settings.clone())
    }

    fn write_manifest(&self) -> bool {
        let text = {
            let inner = self.inner.borrow();
            manifest_text(&inner.rows, &inner.active)
        };
        self.write_bytes(&self.manifest_path(), text.as_bytes())
    }

    fn write_bytes(&self, path: &Path, bytes: &[u8]) -> bool {
        if self.locked(path) {
            return false;
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        fs::write(path, bytes).is_ok()
    }

    fn locked(&self, path: &Path) -> bool {
        let inner = self.inner.borrow();
        if inner.locks.contains(path) {
            return true;
        }
        path.canonicalize()
            .is_ok_and(|canonical| inner.locks.contains(&canonical))
    }
}

fn manifest_text(rows: &[String], active: &str) -> String {
    let mut text = format!("active={active}\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text
}

fn unique_id(rows: &[String], name: &str) -> String {
    if !name.is_empty() && !rows.iter().any(|row| row == name) {
        return name.to_string();
    }
    let mut index = rows.len();
    loop {
        let id = format!("profile-{index}");
        if !rows.iter().any(|row| row == &id) {
            return id;
        }
        index += 1;
    }
}

fn starter_project(directory: &Path, feature: &str) -> Project {
    let mut project = Project::default();
    project.set_project_directory(directory.to_string_lossy().to_string());
    project.add_feature(feature);
    project
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Callbacks for one open document. Clone them out before calling.
pub struct WsHost {
    pub may_replace: Rc<dyn Fn() -> bool>,
    pub may_write: Rc<dyn Fn() -> bool>,
    pub changed: Rc<dyn Fn()>,
}

struct Ticket {
    generation: u64,
    project: Rc<RefCell<Project>>,
    owner: String,
    active: String,
    directory: PathBuf,
    path: PathBuf,
    path_matches: bool,
}

enum WriteEnd {
    Failed,
    Partial,
    Saved,
}

struct WsInner {
    book: ProfileBook,
    host: WsHost,
    project: Rc<RefCell<Project>>,
    path: PathBuf,
    directory: PathBuf,
    owner: String,
    generation: u64,
    modified: bool,
    pending: bool,
    auto: bool,
    error: String,
}

/// The open project and the profile copy beside it.
pub struct ProjectWorkspace {
    inner: Rc<RefCell<WsInner>>,
}

impl Clone for ProjectWorkspace {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

/// A weak handle so a save can finish after its owner is dropped.
pub struct WsWeak {
    inner: Weak<RefCell<WsInner>>,
}

impl ProjectWorkspace {
    pub fn open(book: ProfileBook, host: WsHost) -> Self {
        Self {
            inner: Rc::new(RefCell::new(WsInner {
                book,
                host,
                project: Rc::new(RefCell::new(Project::default())),
                path: PathBuf::new(),
                directory: PathBuf::new(),
                owner: String::new(),
                generation: 0,
                modified: false,
                pending: false,
                auto: true,
                error: String::new(),
            })),
        }
    }

    pub fn downgrade(&self) -> WsWeak {
        WsWeak {
            inner: Rc::downgrade(&self.inner),
        }
    }

    pub fn book(&self) -> ProfileBook {
        ProfileBook {
            inner: Rc::clone(&self.inner.borrow().book.inner),
        }
    }

    pub fn project(&self) -> Rc<RefCell<Project>> {
        Rc::clone(&self.inner.borrow().project)
    }

    pub fn generation(&self) -> u64 {
        self.inner.borrow().generation
    }

    pub fn path(&self) -> PathBuf {
        self.inner.borrow().path.clone()
    }

    pub fn directory(&self) -> PathBuf {
        self.inner.borrow().directory.clone()
    }

    pub fn profile_id(&self) -> String {
        self.inner.borrow().owner.clone()
    }

    pub fn modified(&self) -> bool {
        self.inner.borrow().modified
    }

    pub fn set_modified(&self, modified: bool) {
        self.inner.borrow_mut().modified = modified;
    }

    pub fn set_auto(&self, auto: bool) {
        self.inner.borrow_mut().auto = auto;
    }

    pub fn error(&self) -> String {
        self.inner.borrow().error.clone()
    }

    pub fn first_name(&self) -> String {
        self.project()
            .borrow()
            .feature_at(0)
            .map(|feature| feature.name().to_string())
            .unwrap_or_default()
    }

    pub fn rename_first(&self, name: &str) {
        if let Some(feature) = self.project().borrow_mut().feature_at_mut(0) {
            feature.set_name(name);
        }
        self.inner.borrow_mut().modified = true;
    }

    pub fn add_image(&self, relative: &str) {
        let mut block = ImageFindBlock::default();
        block.templates.push(relative.to_string());
        if let Some(feature) = self.project().borrow_mut().feature_at_mut(0) {
            feature.workflow_mut().blocks.push(Block::ImageFind(block));
        }
        self.inner.borrow_mut().modified = true;
    }

    pub fn load_active(&self) -> bool {
        let may_replace = self.callback_replace();
        if !may_replace() {
            return false;
        }
        let id = self.book().active_id();
        let Some(project) = self.book().read_project(&id) else {
            return false;
        };
        let path = self.book().project_path(&id);
        let directory = self.book().profile_dir(&id);
        self.install(project, path, directory, &id, false);
        true
    }

    pub fn load(&self, path: &Path) -> bool {
        let may_replace = self.callback_replace();
        if !may_replace() {
            return false;
        }
        let Ok(text) = fs::read_to_string(path) else {
            return false;
        };
        let Ok(project) = project_from_str(&text, LoadOptions::default()) else {
            return false;
        };
        let directory = if project.project_directory().is_empty() {
            self.directory()
        } else {
            PathBuf::from(project.project_directory())
        };
        let owner = self.profile_id();
        self.install(project, path.to_path_buf(), directory, &owner, true);
        true
    }

    pub fn create_empty(&self) -> bool {
        let may_replace = self.callback_replace();
        if !may_replace() {
            return false;
        }
        let directory = self.directory();
        let mut project = Project::default();
        project.set_project_directory(directory.to_string_lossy().to_string());
        project.add_feature("예시 기능");
        let may_replace = self.callback_replace();
        if !may_replace() {
            return false;
        }
        let path = self.path();
        let owner = self.profile_id();
        self.install(project, path, directory, &owner, false);
        true
    }

    pub fn checkpoint(&self) -> bool {
        let may_write = self.callback_write();
        if !may_write() {
            return false;
        }
        let Some(ticket) = self.ticket(true) else {
            return false;
        };
        if !self.current(&ticket) {
            return false;
        }
        let end = if self.modified() {
            let path = self.path();
            self.commit(&ticket, &path, false, false)
        } else if self.inner.borrow().pending {
            let path = self.book().project_path(&ticket.owner);
            self.commit(&ticket, &path, false, true)
        } else {
            WriteEnd::Saved
        };
        matches!(end, WriteEnd::Saved)
            && self.current(&ticket)
            && !self.modified()
            && !self.inner.borrow().pending
    }

    pub fn save_settings(&self) -> bool {
        let id = {
            let owner = self.profile_id();
            if owner.is_empty() {
                self.book().active_id()
            } else {
                owner
            }
        };
        let mut settings = self.book().read_settings(&id);
        settings.auto = self.inner.borrow().auto;
        if self.book().cached(&id).as_ref() == Some(&settings) {
            return true;
        }
        if !self.book().write_settings_file(&id, &settings) {
            return false;
        }
        self.book().remember(&id, settings);
        true
    }

    pub fn save(&self) -> bool {
        finish_write(&self.downgrade(), None, false)
    }

    pub fn save_as(&self, path: &Path) -> bool {
        Self::save_as_weak(&self.downgrade(), path)
    }

    pub fn save_as_weak(weak: &WsWeak, path: &Path) -> bool {
        finish_write(weak, Some(path), true)
    }

    pub fn seal(&self, package: &Path, roundtrip: &Path) -> bool {
        let owner = self.profile_id();
        if !self.book().contains(&owner) {
            return false;
        }
        if !self.checkpoint() {
            return false;
        }
        let source = self.book().profile_dir(&owner);
        if !crate::profile_package::pack_directory(&source, package) {
            return false;
        }
        crate::profile_package::unpack_to_directory(package, roundtrip)
    }

    fn install(
        &self,
        project: Project,
        path: PathBuf,
        directory: PathBuf,
        owner: &str,
        external: bool,
    ) {
        let canonical = self.book().project_path(owner);
        let mut inner = self.inner.borrow_mut();
        inner.generation = inner.generation.wrapping_add(1);
        inner.project = Rc::new(RefCell::new(project));
        inner.path = path.clone();
        inner.directory = directory;
        inner.owner = owner.to_string();
        inner.modified = false;
        inner.pending = external || !same_path(&path, &canonical);
        inner.error.clear();
    }

    fn ticket(&self, path_matches: bool) -> Option<Ticket> {
        let inner = self.inner.borrow();
        if !inner.book.ready() {
            return None;
        }
        Some(Ticket {
            generation: inner.generation,
            project: Rc::clone(&inner.project),
            owner: inner.owner.clone(),
            active: inner.book.active_id(),
            directory: inner.directory.clone(),
            path: inner.path.clone(),
            path_matches,
        })
    }

    fn current(&self, ticket: &Ticket) -> bool {
        let inner = self.inner.borrow();
        inner.book.ready()
            && inner.book.contains(&ticket.owner)
            && inner.book.active_id() == ticket.active
            && inner.generation == ticket.generation
            && inner.owner == ticket.owner
            && Rc::ptr_eq(&inner.project, &ticket.project)
            && inner.directory == ticket.directory
            && (!ticket.path_matches || inner.path == ticket.path)
    }

    fn commit(
        &self,
        ticket: &Ticket,
        dest: &Path,
        update_path: bool,
        canonical_only: bool,
    ) -> WriteEnd {
        if !self.current(ticket) {
            return WriteEnd::Failed;
        }
        if !self.book().ready() || !self.book().contains(&ticket.owner) {
            self.set_error("프로필 복구를 마친 뒤 저장해 주세요.");
            return WriteEnd::Failed;
        }
        let canonical = self.book().project_path(&ticket.owner);
        let dest = if canonical_only {
            canonical.clone()
        } else {
            dest.to_path_buf()
        };
        let project = self.project();
        if !self
            .book()
            .write_project(&dest, &project.borrow(), &ticket.directory)
        {
            self.set_error("저장하지 못했어요.");
            return WriteEnd::Failed;
        }
        if !canonical_only
            && !same_path(&dest, &canonical)
            && !self
                .book()
                .write_project(&canonical, &project.borrow(), &ticket.directory)
        {
            let mut inner = self.inner.borrow_mut();
            inner.pending = true;
            inner.error = PARTIAL_SAVE.to_string();
            return WriteEnd::Partial;
        }
        {
            let mut inner = self.inner.borrow_mut();
            if update_path {
                inner.path = dest;
            }
            if !canonical_only {
                inner.modified = false;
            }
            inner.pending = false;
            inner.error.clear();
        }
        WriteEnd::Saved
    }

    fn set_error(&self, text: &str) {
        self.inner.borrow_mut().error = text.to_string();
    }

    fn callback_replace(&self) -> Rc<dyn Fn() -> bool> {
        Rc::clone(&self.inner.borrow().host.may_replace)
    }

    fn callback_write(&self) -> Rc<dyn Fn() -> bool> {
        Rc::clone(&self.inner.borrow().host.may_write)
    }

    fn callback_changed(&self) -> Rc<dyn Fn()> {
        Rc::clone(&self.inner.borrow().host.changed)
    }
}

fn finish_write(weak: &WsWeak, path: Option<&Path>, update_path: bool) -> bool {
    let Some(workspace) = weak.upgrade() else {
        return false;
    };
    let Some(ticket) = workspace.ticket(true) else {
        return false;
    };
    let may_replace = workspace.callback_replace();
    let may_write = workspace.callback_write();
    let changed = workspace.callback_changed();
    let current_path = workspace.path();
    drop(workspace);
    if !may_replace() {
        return false;
    }
    if !may_write() {
        return false;
    }
    let Some(workspace) = weak.upgrade() else {
        return false;
    };
    if !workspace.current(&ticket) {
        return false;
    }
    let dest = path.unwrap_or(&current_path);
    let end = workspace.commit(&ticket, dest, update_path, false);
    drop(workspace);
    match end {
        WriteEnd::Failed => false,
        WriteEnd::Partial => {
            changed();
            false
        }
        WriteEnd::Saved => {
            changed();
            true
        }
    }
}

impl WsWeak {
    fn upgrade(&self) -> Option<ProjectWorkspace> {
        self.inner.upgrade().map(|inner| ProjectWorkspace { inner })
    }
}

/// Whether the switch was requested by the user.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Automatic {
    Yes,
    No,
}

/// Callbacks for a profile switch.
pub struct TransitionHost {
    pub can_begin: Rc<dyn Fn() -> bool>,
    pub save_memo: Rc<dyn Fn() -> bool>,
    pub detach: Rc<dyn Fn()>,
    pub finish: Rc<dyn Fn()>,
}

enum Job {
    Complete { generation: u64 },
    Finish,
    Retry,
}

struct TrInner {
    workspace: ProjectWorkspace,
    host: TransitionHost,
    pipeline: bool,
    generation: u64,
    pending: String,
    deferred: String,
    detach: i32,
    views: i32,
    immediate: VecDeque<Job>,
    delayed: VecDeque<Job>,
    retry_scheduled: bool,
}

/// One profile switch at a time. A later manual request replaces the queued one.
pub struct Transition {
    inner: Rc<RefCell<TrInner>>,
}

impl Transition {
    pub fn open(workspace: ProjectWorkspace, host: TransitionHost) -> Self {
        Self {
            inner: Rc::new(RefCell::new(TrInner {
                workspace,
                host,
                pipeline: false,
                generation: 0,
                pending: String::new(),
                deferred: String::new(),
                detach: 0,
                views: 0,
                immediate: VecDeque::new(),
                delayed: VecDeque::new(),
                retry_scheduled: false,
            })),
        }
    }

    pub fn pipeline(&self) -> bool {
        self.inner.borrow().pipeline
    }

    pub fn pending(&self) -> String {
        self.inner.borrow().pending.clone()
    }

    pub fn deferred(&self) -> String {
        self.inner.borrow().deferred.clone()
    }

    pub fn detach_count(&self) -> i32 {
        self.inner.borrow().detach
    }

    pub fn view_count(&self) -> i32 {
        self.inner.borrow().views
    }

    pub fn start(&self, id: &str, automatic: Automatic) -> bool {
        if id.is_empty() || !self.workspace().book().contains(id) {
            return false;
        }
        if self.pipeline() {
            if automatic == Automatic::Yes {
                self.inner.borrow_mut().deferred = id.to_string();
            } else {
                self.inner.borrow_mut().pending = id.to_string();
            }
            return false;
        }
        let active = self.workspace().book().active_id();
        let owner = self.workspace().profile_id();
        if id == active && owner == id {
            if automatic == Automatic::No {
                self.inner.borrow_mut().pending.clear();
            }
            return false;
        }
        let can_begin = self.callback_begin();
        if !can_begin() {
            if automatic == Automatic::Yes {
                self.inner.borrow_mut().deferred = id.to_string();
            } else {
                self.inner.borrow_mut().pending = id.to_string();
                self.schedule_retry();
            }
            return false;
        }
        if automatic == Automatic::No {
            let mut inner = self.inner.borrow_mut();
            inner.pending.clear();
            inner.deferred.clear();
        }
        let generation = {
            let mut inner = self.inner.borrow_mut();
            inner.pipeline = true;
            inner.generation = inner.generation.wrapping_add(1);
            inner.generation
        };
        if !self.workspace().checkpoint() || !self.workspace().save_settings() {
            self.abort();
            return false;
        }
        let save_memo = self.callback_memo();
        if !save_memo() {
            self.abort();
            return false;
        }
        let Some(project) = self.workspace().book().read_project(id) else {
            self.abort();
            return false;
        };
        if !self.workspace().book().set_active(id) {
            self.abort();
            return false;
        }
        {
            let mut inner = self.inner.borrow_mut();
            inner.detach += 1;
        }
        self.callback_detach()();
        let path = self.workspace().book().project_path(id);
        let directory = self.workspace().book().profile_dir(id);
        self.workspace()
            .install(project, path, directory, id, false);
        self.enqueue(Job::Complete { generation });
        true
    }

    pub fn pump(&self) {
        for _ in 0..64 {
            let job = self.inner.borrow_mut().immediate.pop_front();
            let Some(job) = job else {
                return;
            };
            self.run(job);
        }
    }

    pub fn flush_delayed(&self) {
        {
            let mut inner = self.inner.borrow_mut();
            while let Some(job) = inner.delayed.pop_front() {
                inner.immediate.push_back(job);
            }
        }
        self.pump();
    }

    fn workspace(&self) -> ProjectWorkspace {
        ProjectWorkspace {
            inner: Rc::clone(&self.inner.borrow().workspace.inner),
        }
    }

    fn abort(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.pipeline = false;
        inner.generation = inner.generation.wrapping_add(1);
        let pending = inner.pending.clone();
        drop(inner);
        if !pending.is_empty() {
            self.schedule_retry();
        }
    }

    fn enqueue(&self, job: Job) {
        self.inner.borrow_mut().immediate.push_back(job);
    }

    fn schedule_retry(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.retry_scheduled {
            return;
        }
        inner.retry_scheduled = true;
        inner.delayed.push_back(Job::Retry);
    }

    fn run(&self, job: Job) {
        match job {
            Job::Complete { generation } => self.complete(generation),
            Job::Finish => {
                self.inner.borrow_mut().views += 1;
                self.callback_finish()();
            }
            Job::Retry => {
                self.inner.borrow_mut().retry_scheduled = false;
                let pending = self.pending();
                if self.pipeline() || pending.is_empty() {
                    return;
                }
                let can_begin = self.callback_begin();
                if !can_begin() {
                    self.schedule_retry();
                    return;
                }
                self.start(&pending, Automatic::No);
            }
        }
    }

    fn complete(&self, generation: u64) {
        let (live, active) = {
            let inner = self.inner.borrow();
            (
                inner.pipeline && inner.generation == generation,
                inner.workspace.book().active_id(),
            )
        };
        if !live {
            return;
        }
        let pending = {
            let mut inner = self.inner.borrow_mut();
            inner.pipeline = false;
            inner.pending.clone()
        };
        if !pending.is_empty() && pending != active {
            self.start(&pending, Automatic::No);
            return;
        }
        self.inner.borrow_mut().pending.clear();
        self.enqueue(Job::Finish);
    }

    fn callback_begin(&self) -> Rc<dyn Fn() -> bool> {
        Rc::clone(&self.inner.borrow().host.can_begin)
    }

    fn callback_memo(&self) -> Rc<dyn Fn() -> bool> {
        Rc::clone(&self.inner.borrow().host.save_memo)
    }

    fn callback_detach(&self) -> Rc<dyn Fn()> {
        Rc::clone(&self.inner.borrow().host.detach)
    }

    fn callback_finish(&self) -> Rc<dyn Fn()> {
        Rc::clone(&self.inner.borrow().host.finish)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};

    use pipbong_vision::write_solid_png;

    use super::*;

    fn fail(detail: &str) -> ! {
        panic!("Project workspace FAILED: {detail}");
    }

    fn expect(condition: bool, detail: &str) {
        if !condition {
            fail(detail);
        }
    }

    fn feature_name(path: &Path) -> String {
        let Ok(text) = fs::read_to_string(path) else {
            return String::new();
        };
        project_from_str(&text, LoadOptions::default())
            .ok()
            .and_then(|project| {
                project
                    .feature_at(0)
                    .map(|feature| feature.name().to_string())
            })
            .unwrap_or_default()
    }

    fn settle(switch: &Transition) {
        for _ in 0..8 {
            if !switch.pipeline() {
                return;
            }
            switch.pump();
        }
        fail("switch did not finish");
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn project_workspace_matches_the_scripted_checks() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("pipbong-ws-{}-{nanos}", std::process::id()));
        let _temp = TempDir(root.clone());
        let book = ProfileBook::create(&root);
        book.set_inherited(
            "C:/old.exe",
            "old launcher",
            "C:/old-launcher.exe",
            "old-feature",
        );
        let one = book.add_profile("one");
        let two = book.add_profile("two");
        expect(one == "one" && two == "two", "new profiles");
        expect(
            book.active_id() == "default",
            "add keeps the active profile",
        );
        expect(
            book.linked("one").is_empty()
                && book.sub_title("one").is_empty()
                && book.armed("one").is_empty()
                && book.linked("two").is_empty(),
            "new profiles do not inherit bindings",
        );
        book.store_binding(
            "one",
            "C:/live.exe",
            "live",
            "C:/live-sub.exe",
            "live-feature",
        );
        expect(
            book.linked("one") == "C:/live.exe"
                && book.sub_title("one") == "live"
                && book.armed("one") == "live-feature",
            "bindings are read back from the profile file",
        );
        expect(
            book.save_named("one", "one-feature") && book.save_named("two", "two-feature"),
            "named projects",
        );

        let pinned = Rc::new(Cell::new(false));
        let writable = Rc::new(Cell::new(false));
        let reenter = Rc::new(Cell::new(false));
        let reentered = Rc::new(Cell::new(false));
        let held: Rc<RefCell<Option<ProjectWorkspace>>> = Rc::new(RefCell::new(None));
        let may_replace = {
            let pinned = Rc::clone(&pinned);
            Rc::new(move || !pinned.get())
        };
        let may_write = {
            let writable = Rc::clone(&writable);
            let reenter = Rc::clone(&reenter);
            let reentered = Rc::clone(&reentered);
            let held = Rc::clone(&held);
            Rc::new(move || {
                if reenter.get() && !reentered.replace(true) {
                    let workspace = held.borrow().clone();
                    if let Some(workspace) = workspace {
                        let _ = workspace.load_active();
                    }
                }
                writable.get()
            })
        };
        let workspace = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace,
                may_write,
                changed: Rc::new(|| {}),
            },
        );
        *held.borrow_mut() = Some(workspace.clone());
        expect(workspace.load_active(), "load the active profile");
        let original = workspace.project();
        pinned.set(true);
        let memo_saved = Rc::new(Cell::new(true));
        let switch = Transition::open(
            workspace.clone(),
            TransitionHost {
                can_begin: {
                    let pinned = Rc::clone(&pinned);
                    Rc::new(move || !pinned.get())
                },
                save_memo: {
                    let memo_saved = Rc::clone(&memo_saved);
                    Rc::new(move || memo_saved.get())
                },
                detach: Rc::new(|| {}),
                finish: Rc::new(|| {}),
            },
        );

        expect(
            !switch.start("one", Automatic::Yes) && switch.deferred() == "one",
            "a pinned editor defers an automatic switch",
        );
        expect(switch.pending().is_empty(), "automatic defer has no retry");
        expect(
            !workspace.create_empty(),
            "a pinned editor does not replace the document",
        );
        expect(
            book.active_id() == "default" && Rc::ptr_eq(&workspace.project(), &original),
            "a pinned switch leaves the open document",
        );

        pinned.set(false);
        workspace.set_modified(true);
        let nowhere = root.join("never.json");
        expect(
            !workspace.checkpoint(),
            "a blocked save does not checkpoint",
        );
        expect(workspace.modified(), "a blocked save keeps the edits");
        expect(
            !workspace.save_as(&nowhere),
            "a blocked save does not write",
        );
        expect(
            workspace.path() == book.project_path("default") && !nowhere.exists(),
            "a blocked save keeps the original path",
        );

        writable.set(true);
        expect(
            workspace.checkpoint() && workspace.save_settings(),
            "an open save updates the profile",
        );
        workspace.set_auto(false);
        book.lock(&book.settings_path("default"));
        expect(
            !switch.start("one", Automatic::No),
            "a locked profile copy blocks the switch",
        );
        expect(
            book.active_id() == "default" && Rc::ptr_eq(&workspace.project(), &original),
            "a locked profile copy leaves the open document",
        );
        expect(!switch.pipeline(), "a failed switch is not left running");
        book.unlock(&book.settings_path("default"));
        workspace.set_auto(true);

        memo_saved.set(false);
        expect(
            !switch.start("one", Automatic::No),
            "a failed note blocks the switch",
        );
        expect(
            book.active_id() == "default" && switch.detach_count() == 0,
            "a failed note does not detach",
        );
        memo_saved.set(true);

        book.lock(&book.manifest_path());
        expect(
            !book.set_active("one"),
            "a locked list does not change the active profile",
        );
        expect(book.active_id() == "default", "the active profile stays");
        let before_len = book.len();
        expect(
            book.add_profile("failed").is_empty(),
            "a locked list rolls the new profile back",
        );
        expect(
            book.len() == before_len,
            "a rolled-back profile is not listed",
        );
        expect(
            !switch.start("one", Automatic::No),
            "a locked list blocks the switch",
        );
        expect(
            Rc::ptr_eq(&workspace.project(), &original),
            "a locked list leaves the open document",
        );
        book.unlock(&book.manifest_path());

        expect(
            fs::write(book.project_path("one"), "{invalid").is_ok(),
            "prepare a broken project",
        );
        expect(
            !switch.start("one", Automatic::No),
            "a broken project does not load",
        );
        expect(
            book.active_id() == "default" && Rc::ptr_eq(&workspace.project(), &original),
            "a broken project leaves the open document",
        );
        expect(
            book.save_named("one", "one-feature"),
            "restore the profile project",
        );
        expect(
            switch.start("one", Automatic::No),
            "the restored profile loads",
        );
        expect(
            switch.pipeline()
                && book.active_id() == "one"
                && workspace.profile_id() == "one"
                && workspace.first_name() == "one-feature",
            "the loaded name is visible before the switch finishes",
        );
        expect(
            !switch.start("two", Automatic::No),
            "a running switch keeps the next request",
        );
        expect(
            !switch.start("one", Automatic::No),
            "the last request replaces the queued one",
        );
        expect(
            switch.pending() == "one",
            "the queued request is the last one",
        );
        settle(&switch);
        expect(
            !switch.pipeline() && switch.view_count() > 0 && book.active_id() == "one",
            "finishing the current profile does not jump to the earlier request",
        );

        expect(switch.start("two", Automatic::No), "the next profile loads");
        expect(!switch.start("one", Automatic::No), "a quick request waits");
        settle(&switch);
        expect(
            !switch.pipeline()
                && book.active_id() == "one"
                && workspace.first_name() == "one-feature",
            "the last request in a quick series is the one that loads",
        );

        pinned.set(true);
        let old_detach = switch.detach_count();
        expect(
            !switch.start("two", Automatic::No),
            "a pinned editor blocks the next profile",
        );
        expect(
            !switch.start("one", Automatic::No),
            "choosing the current profile cancels the retry",
        );
        expect(switch.pending().is_empty(), "the cancelled retry is gone");
        pinned.set(false);
        switch.flush_delayed();
        expect(
            book.active_id() == "one"
                && workspace.profile_id() == "one"
                && switch.detach_count() == old_detach,
            "a cancelled retry does not switch",
        );

        workspace.set_modified(true);
        let copy = root.join("copy.json");
        expect(
            fs::write(&copy, b"previous").is_ok(),
            "prepare the other file",
        );
        book.lock(&copy);
        expect(
            !workspace.save_as(&copy),
            "a locked other file is not replaced",
        );
        expect(
            workspace.path() == book.project_path("one") && workspace.modified(),
            "a locked other file keeps the profile path and the edits",
        );
        expect(
            fs::read(&copy).ok().as_deref() == Some(b"previous".as_slice()),
            "the locked file stays",
        );
        book.unlock(&copy);
        workspace.rename_first("external-saved-current");
        expect(workspace.save_as(&copy), "the other file saves");
        expect(!workspace.modified(), "a finished save clears the edits");
        expect(workspace.path() == copy, "the open path is the other file");
        expect(
            feature_name(&book.project_path("one")) == "external-saved-current",
            "the profile copy matches the other file",
        );

        workspace.rename_first("autosaved-after-as");
        let templates = book.profile_dir("one").join("templates");
        expect(fs::create_dir_all(&templates).is_ok(), "template folder");
        let png = templates.join("saveas.png");
        expect(
            write_solid_png(&png, 4, 4, 140, 160, 90).is_ok(),
            "template image",
        );
        let png_bytes = fs::read(&png).unwrap_or_default();
        workspace.add_image("templates/saveas.png");
        expect(workspace.save(), "save the other file and the profile copy");
        expect(
            feature_name(&copy) == "autosaved-after-as"
                && feature_name(&book.project_path("one")) == "autosaved-after-as",
            "both copies have the saved name",
        );
        expect(
            workspace.directory() == book.profile_dir("one"),
            "the profile folder stays the asset root",
        );
        let package = root.join("sealed.tar");
        let roundtrip = root.join("roundtrip");
        expect(workspace.seal(&package, &roundtrip), "pack the profile");
        expect(
            feature_name(&roundtrip.join("project.json")) == "autosaved-after-as",
            "the archive has the saved project",
        );
        expect(
            fs::read(roundtrip.join("templates/saveas.png"))
                .ok()
                .as_deref()
                == Some(png_bytes.as_slice()),
            "the archive has the template image",
        );

        let canonical = book.project_path("one");
        let canonical_bytes = fs::read(&canonical).unwrap_or_default();
        workspace.rename_first("partial-canonical-lock");
        book.lock(&canonical);
        let next = root.join("next-copy.json");
        expect(
            !workspace.save_as(&next),
            "a locked profile copy keeps the other file",
        );
        expect(
            workspace.path() == copy && workspace.modified(),
            "the previous path and the edits stay",
        );
        expect(
            feature_name(&next) == "partial-canonical-lock",
            "the other file still receives the save",
        );
        expect(
            fs::read(&canonical).ok().as_deref() == Some(canonical_bytes.as_slice()),
            "the locked profile copy is unchanged",
        );
        expect(
            workspace.error().contains("선택한 파일은 저장"),
            "the partial save explains which file was written",
        );
        book.unlock(&canonical);
        expect(
            workspace.save_as(&next),
            "the profile copy saves after the lock",
        );
        expect(
            feature_name(&canonical) == "partial-canonical-lock",
            "the profile copy catches up",
        );

        let mut readonly_project = workspace.project().borrow().clone();
        readonly_project
            .feature_at_mut(0)
            .expect("feature")
            .set_name("read-only-open-current");
        let readonly = root.join("read-only-input.json");
        expect(
            book.write_project(&readonly, &readonly_project, &workspace.directory()),
            "write a read-only source",
        );
        let readonly_bytes = fs::read(&readonly).unwrap_or_default();
        book.lock(&readonly);
        expect(workspace.load(&readonly), "open the read-only file");
        expect(workspace.checkpoint(), "the profile copy updates");
        expect(!workspace.modified(), "the read-only open is not an edit");
        expect(
            fs::read(&readonly).ok().as_deref() == Some(readonly_bytes.as_slice()),
            "the read-only file is left alone",
        );
        expect(
            feature_name(&canonical) == "read-only-open-current",
            "the profile copy follows the read-only open",
        );
        expect(workspace.load_active(), "reload the profile copy");
        expect(
            workspace.first_name() == "read-only-open-current",
            "the reloaded profile has the opened name",
        );
        book.unlock(&readonly);

        reenter.set(true);
        let reentered_path = root.join("reentered-save.json");
        expect(
            !workspace.save_as(&reentered_path),
            "a save that reloads does not write",
        );
        expect(
            !reentered_path.exists(),
            "the reloaded save creates no file",
        );
        reenter.set(false);

        let dying: Rc<RefCell<Option<ProjectWorkspace>>> = Rc::new(RefCell::new(None));
        let second = ProjectWorkspace::open(
            book.clone(),
            WsHost {
                may_replace: Rc::new(|| true),
                may_write: Rc::new(|| true),
                changed: {
                    let dying = Rc::clone(&dying);
                    Rc::new(move || {
                        dying.borrow_mut().take();
                    })
                },
            },
        );
        expect(second.load_active(), "the separate document loads");
        let weak = second.downgrade();
        *dying.borrow_mut() = Some(second);
        let gone = root.join("owner-gone.json");
        expect(
            ProjectWorkspace::save_as_weak(&weak, &gone),
            "a removed editor still leaves the file",
        );
        expect(
            dying.borrow().is_none() && gone.is_file(),
            "the editor is gone and the file remains",
        );

        let mut external = workspace.project().borrow().clone();
        external
            .feature_at_mut(0)
            .expect("feature")
            .set_name("deleted-profile-source");
        let external_path = root.join("deleted-profile-source.json");
        expect(
            book.write_project(&external_path, &external, &book.profile_dir("one")),
            "write a file for the profile that will be removed",
        );
        expect(workspace.load(&external_path), "open that file");
        let removed = book.profile_dir("one");
        expect(book.remove_profile("one"), "remove the profile");
        expect(!workspace.checkpoint(), "a removed profile is not saved");
        expect(!removed.exists(), "a removed profile is not created again");
        held.borrow_mut().take();
    }
}
