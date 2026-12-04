//! Feature-library commands over a real shelf and the open document.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use pipbong_model::{project_from_str, project_to_string, Block, Feature, LoadOptions, Project};

use crate::project_workspace::{ProfileBook, ProjectWorkspace};

const CANCEL: &str = "문서나 라이브러리가 바뀌어 작업을 취소했어요. 다시 선택해 주세요.";
const EMPTY_LIBRARY: &str =
    "아직 저장된 기능 라이브러리가 없습니다. 먼저 기능을 '라이브러리에 저장'으로 저장해 주세요.";
const MISSING_PREVIEW: &str = "라이브러리 항목을 미리볼 수 없습니다.";

/// Where a dropped feature came from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DragSource {
    Library,
    Profile,
}

/// One drag onto a profile card.
#[derive(Clone)]
pub struct LibraryDrag {
    pub source: DragSource,
    pub ids: Vec<String>,
    pub profile_id: String,
}

/// Scripted prompts and publication for library commands.
pub struct LibHost {
    pub ready: Rc<dyn Fn() -> bool>,
    pub owner: Rc<Cell<bool>>,
    pub name: Rc<dyn Fn(&str) -> Option<String>>,
    pub choose: Rc<dyn Fn(&[(String, String)]) -> String>,
    pub confirm: Rc<dyn Fn() -> bool>,
    pub checkpoint: Rc<dyn Fn(&str) -> bool>,
    pub preview: Rc<dyn Fn(String, Option<Feature>)>,
    pub status: Rc<dyn Fn(String)>,
    pub warning: Rc<dyn Fn(String)>,
    pub notice: Rc<dyn Fn(String)>,
}

struct ShelfInner {
    root: PathBuf,
    order: Vec<String>,
    revision: u64,
    next: u64,
}

/// Real `featureLibrary` files, including copied template bytes.
#[derive(Clone)]
pub struct FeatureShelf {
    inner: Rc<RefCell<ShelfInner>>,
}

impl FeatureShelf {
    pub fn open(root: &Path) -> Self {
        let shelf = root.join("featureLibrary");
        let _ = fs::create_dir_all(&shelf);
        Self {
            inner: Rc::new(RefCell::new(ShelfInner {
                root: shelf,
                order: Vec::new(),
                revision: 0,
                next: 0,
            })),
        }
    }

    pub fn revision(&self) -> u64 {
        self.inner.borrow().revision
    }

    pub fn entry_dir(&self, id: &str) -> PathBuf {
        self.inner.borrow().root.join(id)
    }

    pub fn list(&self) -> Vec<(String, String)> {
        let inner = self.inner.borrow();
        inner
            .order
            .iter()
            .filter_map(|id| {
                let feature = read_entry(&inner.root.join(id))?;
                Some((id.clone(), feature.name().to_string()))
            })
            .collect()
    }

    pub fn load(&self, id: &str) -> Option<Feature> {
        read_entry(&self.entry_dir(id))
    }

    pub fn save_feature(&self, feature: &Feature, source: &Path, name: &str) -> Option<String> {
        let mut inner = self.inner.borrow_mut();
        inner.revision += 1;
        let id = format!("e{}", inner.next);
        inner.next += 1;
        let dir = inner.root.join(&id);
        if fs::create_dir_all(dir.join("templates")).is_err() {
            return None;
        }
        let mut stored = feature.clone();
        stored.set_name(name);
        copy_templates(&mut stored, source, &dir);
        if write_entry(&dir, &id, &stored).is_err() {
            return None;
        }
        inner.order.push(id.clone());
        Some(id)
    }

    pub fn remove(&self, id: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        inner.revision += 1;
        let Some(index) = inner.order.iter().position(|have| have == id) else {
            return false;
        };
        inner.order.remove(index);
        let _ = fs::remove_dir_all(inner.root.join(id));
        true
    }

    pub fn reorder(&self, ids: &[String]) -> bool {
        let mut inner = self.inner.borrow_mut();
        inner.revision += 1;
        if ids.is_empty() {
            return false;
        }
        inner.order = ids.to_vec();
        true
    }

    fn order(&self) -> Vec<String> {
        self.inner.borrow().order.clone()
    }

    fn commit(&self, ids: &[String]) {
        let mut inner = self.inner.borrow_mut();
        inner.revision += 1;
        inner.order = ids.to_vec();
    }
}

struct Inner {
    workspace: ProjectWorkspace,
    book: ProfileBook,
    shelf: FeatureShelf,
    host: LibHost,
    alive: Cell<bool>,
    busy: Rc<Cell<bool>>,
    gate: Cell<bool>,
    selected: RefCell<String>,
    preview_id: RefCell<String>,
    epoch: Cell<u64>,
    next_feature: Cell<u64>,
}

/// Library save, import, preview, and drop commands.
#[derive(Clone)]
pub struct LibraryActions {
    inner: Rc<Inner>,
}

struct Busy(Rc<Cell<bool>>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

struct Ticket {
    project: usize,
    profile: String,
    path: String,
    directory: String,
    generation: u64,
    active: String,
    revision: u64,
}

impl LibraryActions {
    pub fn open(
        workspace: ProjectWorkspace,
        book: ProfileBook,
        shelf: FeatureShelf,
        host: LibHost,
    ) -> Self {
        Self {
            inner: Rc::new(Inner {
                workspace,
                book,
                shelf,
                host,
                alive: Cell::new(true),
                busy: Rc::new(Cell::new(false)),
                gate: Cell::new(false),
                selected: RefCell::new(String::new()),
                preview_id: RefCell::new(String::new()),
                epoch: Cell::new(0),
                next_feature: Cell::new(0),
            }),
        }
    }

    pub fn shelf(&self) -> FeatureShelf {
        self.inner.shelf.clone()
    }

    pub fn gate(&self) -> bool {
        self.inner.gate.get()
    }

    pub fn selected(&self) -> String {
        self.inner.selected.borrow().clone()
    }

    pub fn retire(&self) {
        self.inner.alive.set(false);
    }

    pub fn save(&self, feature_id: &str) {
        let Some(_busy) = self.begin() else { return };
        if !self.current(true, true) {
            return;
        }
        let Some(feature) = self.clone_feature(feature_id) else {
            return;
        };
        let ticket = self.ticket();
        let suggested = feature.name().to_string();
        self.inner.gate.set(true);
        let name = (self.inner.host.name)(&suggested);
        self.inner.gate.set(false);
        let Some(name) = name else { return };
        if !self.same(&ticket, feature_id, &feature) {
            self.cancelled();
            return;
        }
        if !(self.inner.host.checkpoint)("라이브러리 저장")
            || !self.same(&ticket, feature_id, &feature)
        {
            self.present_cancelled("라이브러리 저장", 1);
            return;
        }
        let Some(now) = self.clone_feature(feature_id) else {
            self.present_cancelled("라이브러리 저장", 1);
            return;
        };
        let _ = self
            .inner
            .shelf
            .save_feature(&now, &self.directory(), &name);
        self.present_ok("라이브러리 저장", &[name]);
    }

    pub fn import_entries(&self, ids: &[String]) -> bool {
        let Some(_busy) = self.begin() else {
            return false;
        };
        self.execute_import(ids)
    }

    pub fn choose_import(&self) {
        let Some(_busy) = self.begin() else { return };
        let ticket = self.ticket();
        let offered = self.inner.shelf.list();
        if offered.is_empty() {
            self.gated_notice(EMPTY_LIBRARY);
            return;
        }
        self.inner.gate.set(true);
        let choice = (self.inner.host.choose)(&offered);
        self.inner.gate.set(false);
        if choice.is_empty() {
            return;
        }
        if !self.same_ticket(&ticket) {
            self.cancelled();
            return;
        }
        if !offered.iter().any(|(id, _)| id == &choice) {
            self.cancelled();
            return;
        }
        let _ = self.execute_import(&[choice]);
    }

    pub fn remove(&self, ids: &[String]) {
        let Some(_busy) = self.begin() else { return };
        if !self.current(true, true) {
            return;
        }
        let ids = dedupe(ids);
        let ticket = self.ticket();
        self.inner.gate.set(true);
        let accepted = (self.inner.host.confirm)();
        self.inner.gate.set(false);
        if !accepted {
            return;
        }
        if !self.same_ticket(&ticket) {
            self.cancelled();
            return;
        }
        if !(self.inner.host.checkpoint)("라이브러리 삭제") || !self.same_ticket(&ticket) {
            self.present_cancelled("라이브러리 삭제", ids.len());
            return;
        }
        let mut completed = Vec::new();
        let mut failed = Vec::new();
        for id in &ids {
            if self.inner.shelf.load(id).is_some() && self.inner.shelf.remove(id) {
                completed.push(id.clone());
            } else {
                failed.push(id.clone());
            }
        }
        if self.inner.alive.get() && self.inner.host.owner.get() {
            let preview = self.inner.preview_id.borrow().clone();
            if completed.iter().any(|id| id == &preview) {
                self.publish_preview(String::new(), None);
            }
        }
        self.present("라이브러리 삭제", ids.len(), &completed, &failed);
    }

    pub fn reorder(&self, from: usize, to: usize) {
        let Some(_busy) = self.begin() else { return };
        if !self.current(true, true) {
            return;
        }
        let order = self.inner.shelf.order();
        if from >= order.len() || to >= order.len() {
            return;
        }
        if from == to {
            return;
        }
        let ticket = self.ticket();
        if !(self.inner.host.checkpoint)("라이브러리 순서") || !self.same_ticket(&ticket) {
            return;
        }
        if self.inner.shelf.order() != order {
            return;
        }
        let mut next = order.clone();
        let id = next.remove(from);
        next.insert(to, id);
        self.inner.shelf.commit(&next);
        self.present_order();
    }

    pub fn preview(&self, id: &str) {
        self.inner.epoch.set(self.inner.epoch.get() + 1);
        let epoch = self.inner.epoch.get();
        if !self.current(false, false) {
            return;
        }
        let feature = if id.is_empty() {
            None
        } else {
            self.inner.shelf.load(id)
        };
        if !self.current(true, false) {
            return;
        }
        if !id.is_empty() && feature.is_none() {
            self.status(MISSING_PREVIEW);
            if !self.inner.alive.get() {
                return;
            }
        }
        if !self.current(true, false) || self.inner.epoch.get() != epoch {
            return;
        }
        if feature.is_some() {
            self.publish_preview(id.to_string(), feature);
        } else {
            self.publish_preview(String::new(), None);
        }
    }

    pub fn drop_on_profile(&self, target: &str, drag: &LibraryDrag) {
        let Some(_busy) = self.begin() else { return };
        if !self.current(true, true) {
            return;
        }
        if drag.source == DragSource::Profile && drag.profile_id == target {
            return;
        }
        let label = if drag.source == DragSource::Library {
            "라이브러리 가져오기"
        } else {
            "기능 복사"
        };
        let (completed, failed) = if drag.source == DragSource::Library {
            self.place_many(target, &drag.ids, None)
        } else {
            self.place_many(target, &drag.ids, Some(drag.profile_id.as_str()))
        };
        self.present(label, drag.ids.len(), &completed, &failed);
    }

    fn execute_import(&self, ids: &[String]) -> bool {
        if !self.current(true, true) {
            return false;
        }
        let ids = dedupe(ids);
        if ids.is_empty() {
            return false;
        }
        let ticket = self.ticket();
        if !(self.inner.host.checkpoint)("라이브러리 가져오기") || !self.same_ticket(&ticket)
        {
            self.present_cancelled("라이브러리 가져오기", ids.len());
            return false;
        }
        let (completed, failed) = self.place_many(&self.inner.workspace.profile_id(), &ids, None);
        self.present("라이브러리 가져오기", ids.len(), &completed, &failed);
        !completed.is_empty()
    }

    fn place_many(
        &self,
        target: &str,
        ids: &[String],
        source_profile: Option<&str>,
    ) -> (Vec<String>, Vec<String>) {
        let mut completed = Vec::new();
        let mut failed = Vec::new();
        for id in ids {
            let placed = if let Some(profile) = source_profile {
                self.place_profile(target, profile, id)
            } else {
                self.place_library(target, id)
            };
            if placed {
                completed.push(id.clone());
            } else {
                failed.push(id.clone());
            }
        }
        (completed, failed)
    }

    fn place_library(&self, target: &str, id: &str) -> bool {
        let Some(feature) = self.inner.shelf.load(id) else {
            return false;
        };
        self.place_feature(target, feature, &self.inner.shelf.entry_dir(id))
    }

    fn place_profile(&self, target: &str, source_profile: &str, id: &str) -> bool {
        let (feature, source) = if source_profile == self.inner.book.active_id() {
            let Some(feature) = self.clone_feature(id) else {
                return false;
            };
            (feature, self.directory())
        } else {
            let Some(project) = self.inner.book.read_project(source_profile) else {
                return false;
            };
            let Some(feature) = project.feature_by_id(id).cloned() else {
                return false;
            };
            (feature, PathBuf::from(project.project_directory()))
        };
        self.place_feature(target, feature, &source)
    }

    fn place_feature(&self, target: &str, mut feature: Feature, source: &Path) -> bool {
        let active = self.inner.book.active_id();
        if target == active {
            let dest = self.directory();
            if !copy_templates(&mut feature, source, &dest) && missing_templates(&feature, &dest) {
                return false;
            }
            let id = self.fresh_id();
            let stored = Feature::with_id(&id, feature.name());
            let mut stored = stored;
            *stored.workflow_mut() = feature.workflow().clone();
            let index = {
                let project = self.inner.workspace.project();
                let mut project = project.borrow_mut();
                let at = selected_insert(&project, &self.inner.selected.borrow());
                project.push_feature(stored);
                let last = project.feature_count() - 1;
                if at < last {
                    project.move_feature(last, at);
                }
                at
            };
            let _ = index;
            *self.inner.selected.borrow_mut() = id;
            self.inner.workspace.set_modified(true);
            true
        } else {
            let path = self.inner.book.project_path(target);
            let Some(mut project) = self.inner.book.read_project(target) else {
                return false;
            };
            let dest = PathBuf::from(project.project_directory());
            if dest.as_os_str().is_empty() {
                return false;
            }
            if !copy_templates(&mut feature, source, &dest) && missing_templates(&feature, &dest) {
                return false;
            }
            let id = self.fresh_id();
            let mut stored = Feature::with_id(&id, feature.name());
            *stored.workflow_mut() = feature.workflow().clone();
            project.push_feature(stored);
            self.inner.book.write_project(&path, &project, &dest)
        }
    }

    fn fresh_id(&self) -> String {
        let n = self.inner.next_feature.get();
        self.inner.next_feature.set(n + 1);
        format!("f{n}")
    }

    fn begin(&self) -> Option<Busy> {
        if self.inner.busy.get() || !self.inner.alive.get() || !(self.inner.host.ready)() {
            return None;
        }
        self.inner.busy.set(true);
        Some(Busy(Rc::clone(&self.inner.busy)))
    }

    fn ticket(&self) -> Ticket {
        Ticket {
            project: Rc::as_ptr(&self.inner.workspace.project()) as usize,
            profile: self.inner.workspace.profile_id(),
            path: path_text(&self.inner.workspace.path()),
            directory: path_text(&self.inner.workspace.directory()),
            generation: self.inner.workspace.generation(),
            active: self.inner.book.active_id(),
            revision: self.inner.shelf.revision(),
        }
    }

    fn current(&self, library: bool, ready: bool) -> bool {
        self.same_ticket_parts(&self.ticket(), library, ready)
    }

    fn same_ticket(&self, ticket: &Ticket) -> bool {
        self.same_ticket_parts(ticket, true, true)
    }

    fn same_ticket_parts(&self, ticket: &Ticket, library: bool, ready: bool) -> bool {
        if !self.inner.alive.get() || !self.inner.host.owner.get() {
            return false;
        }
        if ready && !(self.inner.host.ready)() {
            return false;
        }
        if Rc::as_ptr(&self.inner.workspace.project()) as usize != ticket.project {
            return false;
        }
        if self.inner.workspace.profile_id() != ticket.profile
            || path_text(&self.inner.workspace.path()) != ticket.path
            || path_text(&self.inner.workspace.directory()) != ticket.directory
            || self.inner.workspace.generation() != ticket.generation
            || self.inner.book.active_id() != ticket.active
        {
            return false;
        }
        !library || self.inner.shelf.revision() == ticket.revision
    }

    fn same(&self, ticket: &Ticket, id: &str, snapshot: &Feature) -> bool {
        if !self.same_ticket(ticket) {
            return false;
        }
        self.clone_feature(id).as_ref() == Some(snapshot)
    }

    fn clone_feature(&self, id: &str) -> Option<Feature> {
        self.inner
            .workspace
            .project()
            .borrow()
            .feature_by_id(id)
            .cloned()
    }

    fn directory(&self) -> PathBuf {
        self.inner.workspace.directory()
    }

    fn cancelled(&self) {
        if !self.inner.alive.get() || !self.inner.host.owner.get() {
            return;
        }
        self.status(CANCEL);
    }

    fn present_ok(&self, action: &str, names: &[String]) {
        if !self.inner.alive.get() || !self.inner.host.owner.get() || names.is_empty() {
            return;
        }
        let text = if names.len() == 1 {
            format!("{action} 완료: {}", names[0])
        } else {
            format!("{action}: {}개 완료", names.len())
        };
        self.status(text);
    }

    fn present_cancelled(&self, action: &str, requested: usize) {
        self.finish(action, requested, 0, 0);
    }

    fn present(&self, action: &str, requested: usize, completed: &[String], failed: &[String]) {
        if failed.is_empty() && completed.len() == requested {
            self.present_ok(action, completed);
            return;
        }
        self.finish(action, requested, completed.len(), failed.len());
    }

    fn finish(&self, action: &str, requested: usize, completed: usize, failed: usize) {
        if !self.inner.alive.get() || !self.inner.host.owner.get() || requested == 0 {
            return;
        }
        let cancelled = requested.saturating_sub(completed + failed);
        let message = format!(
            "{action}: 요청 {requested}개 중 {completed}개 처리, {failed}개 실패, {cancelled}개 취소됐어요."
        );
        self.status(message.clone());
        if !self.inner.alive.get() || !self.inner.host.owner.get() {
            return;
        }
        self.warning(message.clone());
        if failed > 0 {
            self.gated_notice(&message);
        }
    }

    fn present_order(&self) {
        if self.inner.alive.get() && self.inner.host.owner.get() {
            self.status("라이브러리 순서를 저장했습니다.".to_string());
        }
    }

    fn publish_preview(&self, id: String, feature: Option<Feature>) {
        *self.inner.preview_id.borrow_mut() = id.clone();
        (self.inner.host.preview)(id, feature);
    }

    fn status(&self, text: impl Into<String>) {
        (self.inner.host.status)(text.into());
    }

    fn warning(&self, text: impl Into<String>) {
        (self.inner.host.warning)(text.into());
    }

    fn gated_notice(&self, text: &str) {
        self.inner.gate.set(true);
        (self.inner.host.notice)(text.to_string());
        self.inner.gate.set(false);
    }
}

fn selected_insert(project: &Project, selected: &str) -> usize {
    if let Some(index) = (0..project.feature_count()).find(|index| {
        project
            .feature_at(*index)
            .map(|feature| feature.id() == selected)
            .unwrap_or(false)
    }) {
        index + 1
    } else {
        project.feature_count()
    }
}

fn dedupe(ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for id in ids {
        if !id.is_empty() && !out.iter().any(|have: &String| have == id) {
            out.push(id.clone());
        }
    }
    out
}

fn read_entry(dir: &Path) -> Option<Feature> {
    let text = fs::read_to_string(dir.join("project.json")).ok()?;
    let project = project_from_str(&text, LoadOptions::default()).ok()?;
    project.feature_at(0).cloned()
}

fn write_entry(dir: &Path, id: &str, feature: &Feature) -> std::io::Result<()> {
    let mut project = Project::default();
    let mut stored = Feature::with_id(id, feature.name());
    *stored.workflow_mut() = feature.workflow().clone();
    project.push_feature(stored);
    let text = project_to_string(&project).map_err(std::io::Error::other)?;
    let path = dir.join("project.json");
    let temp = dir.join(".project.json.tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(temp, path)
}

fn copy_templates(feature: &mut Feature, source: &Path, dest: &Path) -> bool {
    let _ = fs::create_dir_all(dest.join("templates"));
    let mut all_copied = true;
    for block in &mut feature.workflow_mut().blocks {
        let Block::ImageFind(image) = block else {
            continue;
        };
        for path in &mut image.templates {
            if path.is_empty() {
                continue;
            }
            let relative = PathBuf::from(path.replace('\\', "/"));
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|part| matches!(part, Component::ParentDir))
            {
                all_copied = false;
                continue;
            }
            let from = source.join(&relative);
            let mut target = dest.join(&relative);
            if !inside(source, &from) || !inside(dest, &target) {
                all_copied = false;
                continue;
            }
            if !from.is_file() {
                all_copied = false;
                continue;
            }
            if same_file(&from, &target) {
                copy_sidecar(&from, &target);
                continue;
            }
            if target.exists() && !same_file(&from, &target) {
                let Some(renamed) = unique_beside(&target) else {
                    all_copied = false;
                    continue;
                };
                target = renamed;
                *path = relative_text(dest, &target);
            }
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::copy(&from, &target).is_err() {
                all_copied = false;
                continue;
            }
            copy_sidecar(&from, &target);
        }
    }
    all_copied
}

fn missing_templates(feature: &Feature, root: &Path) -> bool {
    for block in &feature.workflow().blocks {
        let Block::ImageFind(image) = block else {
            continue;
        };
        for path in &image.templates {
            if !root.join(path).is_file() {
                return true;
            }
        }
    }
    false
}

fn copy_sidecar(source: &Path, dest: &Path) {
    let from = PathBuf::from(format!("{}.capture.json", source.display()));
    let target = PathBuf::from(format!("{}.capture.json", dest.display()));
    if from.is_file() && !same_file(&from, &target) {
        let _ = fs::copy(from, target);
    }
}

fn unique_beside(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_string_lossy();
    let ext = path
        .extension()
        .map(|text| text.to_string_lossy().to_string())
        .unwrap_or_default();
    for index in 1..10_000 {
        let name = if ext.is_empty() {
            format!("{stem}-{index}")
        } else {
            format!("{stem}-{index}.{ext}")
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn relative_text(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn same_file(left: &Path, right: &Path) -> bool {
    match (fs::read(left), fs::read(right)) {
        (Ok(a), Ok(b)) => a == b,
        (Err(_), Err(_)) => !left.exists() && !right.exists(),
        _ => false,
    }
}

fn inside(root: &Path, path: &Path) -> bool {
    let Ok(root) = fs::canonicalize(root) else {
        return false;
    };
    let mut cursor = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => cursor.push(prefix.as_os_str()),
            Component::RootDir => cursor = PathBuf::from("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                if !cursor.pop() {
                    return false;
                }
            }
            Component::Normal(part) => {
                cursor.push(part);
                if let Ok(meta) = fs::symlink_metadata(&cursor) {
                    if meta.file_type().is_symlink() {
                        return false;
                    }
                }
            }
        }
    }
    let anchor = if cursor.exists() {
        cursor.clone()
    } else {
        match cursor.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => return false,
        }
    };
    let Ok(canonical) = fs::canonicalize(&anchor) else {
        return false;
    };
    canonical.starts_with(&root)
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_workspace::{ProfileBook, ProjectWorkspace, WsHost};
    use pipbong_model::{Block, Feature, ImageFindBlock, Project};
    use pipbong_vision::{read_first_bgr, write_solid_png};
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn expect(ok: bool, message: &str) {
        assert!(ok, "Library actions FAILED: {message}");
    }

    fn pixels(feature: &Feature, root: &Path) -> bool {
        let Some(Block::ImageFind(image)) = feature.workflow().blocks.first() else {
            return false;
        };
        let Some(relative) = image.templates.first() else {
            return false;
        };
        let path = root.join(relative);
        let Ok(bytes) = fs::read(&path) else {
            return false;
        };
        if !png_size(&bytes, 8, 8) {
            return false;
        }
        read_first_bgr(&path).ok() == Some((130, 150, 80))
    }

    fn png_size(bytes: &[u8], width: u32, height: u32) -> bool {
        bytes.len() >= 24
            && bytes.get(12..16) == Some(b"IHDR")
            && u32::from_be_bytes(bytes[16..20].try_into().unwrap_or([0; 4])) == width
            && u32::from_be_bytes(bytes[20..24].try_into().unwrap_or([0; 4])) == height
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let ticks = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("pipbong-library-{ticks}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[allow(dead_code)]
    struct Fixture {
        root: PathBuf,
        workspace: ProjectWorkspace,
        book: ProfileBook,
        shelf: FeatureShelf,
        actions: LibraryActions,
        slot: Rc<RefCell<Option<LibraryActions>>>,
        owner: Rc<Cell<bool>>,
        feature_id: String,
        choice: Rc<RefCell<String>>,
        name: Rc<RefCell<String>>,
        confirm: Rc<Cell<bool>>,
        statuses: Rc<RefCell<Vec<String>>>,
        warnings: Rc<RefCell<Vec<String>>>,
        notices: Rc<RefCell<Vec<String>>>,
        dialogs: Rc<Cell<i32>>,
        checkpoints: Rc<Cell<i32>>,
        modal_gate: Rc<Cell<bool>>,
        checkpoint_gate: Rc<Cell<bool>>,
        notice_gate: Rc<Cell<bool>>,
        preview_id: Rc<RefCell<String>>,
        preview: Rc<RefCell<Option<Feature>>>,
        on_modal: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        on_checkpoint: Rc<RefCell<Option<Rc<dyn Fn() -> bool>>>>,
        on_status: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    }

    impl Fixture {
        fn open(root: &Path) -> Self {
            let book = ProfileBook::create(root);
            let workspace = ProjectWorkspace::open(
                book.clone(),
                WsHost {
                    may_replace: Rc::new(|| true),
                    may_write: Rc::new(|| true),
                    changed: Rc::new(|| {}),
                },
            );
            assert!(
                workspace.load_active(),
                "Library actions FAILED: load the active profile"
            );
            let feature_id = {
                let project = workspace.project();
                let mut project = project.borrow_mut();
                let index = project.add_feature("source <A&B>");
                project.feature_at(index).unwrap().id().to_string()
            };
            let shelf = FeatureShelf::open(root);
            let owner = Rc::new(Cell::new(true));
            let choice = Rc::new(RefCell::new(String::new()));
            let name = Rc::new(RefCell::new("saved name".to_string()));
            let confirm = Rc::new(Cell::new(true));
            let statuses = Rc::new(RefCell::new(Vec::new()));
            let warnings = Rc::new(RefCell::new(Vec::new()));
            let notices = Rc::new(RefCell::new(Vec::new()));
            let dialogs = Rc::new(Cell::new(0));
            let checkpoints = Rc::new(Cell::new(0));
            let modal_gate = Rc::new(Cell::new(false));
            let checkpoint_gate = Rc::new(Cell::new(false));
            let notice_gate = Rc::new(Cell::new(false));
            let preview_id = Rc::new(RefCell::new(String::new()));
            let preview = Rc::new(RefCell::new(None));
            let on_modal: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let on_checkpoint: Rc<RefCell<Option<Rc<dyn Fn() -> bool>>>> =
                Rc::new(RefCell::new(None));
            let on_status: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let slot: Rc<RefCell<Option<LibraryActions>>> = Rc::new(RefCell::new(None));
            let weak = Rc::downgrade(&slot);
            let modal = {
                let dialogs = Rc::clone(&dialogs);
                let modal_gate = Rc::clone(&modal_gate);
                let on_modal = Rc::clone(&on_modal);
                let weak = weak.clone();
                Rc::new(move || {
                    dialogs.set(dialogs.get() + 1);
                    let gate = weak
                        .upgrade()
                        .and_then(|slot| slot.borrow().clone())
                        .map(|actions| actions.gate())
                        .unwrap_or(false);
                    modal_gate.set(gate);
                    let hook = on_modal.borrow_mut().take();
                    if let Some(hook) = hook {
                        hook();
                    }
                })
            };
            let name_fn = {
                let modal = Rc::clone(&modal);
                let name = Rc::clone(&name);
                Rc::new(move |_suggested: &str| {
                    modal();
                    Some(name.borrow().clone())
                }) as Rc<dyn Fn(&str) -> Option<String>>
            };
            let choose_fn = {
                let modal = Rc::clone(&modal);
                let choice = Rc::clone(&choice);
                Rc::new(move |_offered: &[(String, String)]| {
                    modal();
                    choice.borrow().clone()
                }) as Rc<dyn Fn(&[(String, String)]) -> String>
            };
            let confirm_fn = {
                let modal = Rc::clone(&modal);
                let confirm = Rc::clone(&confirm);
                Rc::new(move || {
                    modal();
                    confirm.get()
                }) as Rc<dyn Fn() -> bool>
            };
            let checkpoint_fn = {
                let checkpoints = Rc::clone(&checkpoints);
                let checkpoint_gate = Rc::clone(&checkpoint_gate);
                let on_checkpoint = Rc::clone(&on_checkpoint);
                let weak = weak.clone();
                Rc::new(move |_reason: &str| {
                    checkpoints.set(checkpoints.get() + 1);
                    let gate = weak
                        .upgrade()
                        .and_then(|slot| slot.borrow().clone())
                        .map(|actions| actions.gate())
                        .unwrap_or(false);
                    checkpoint_gate.set(gate);
                    let hook = on_checkpoint.borrow().clone();
                    hook.as_ref().map(|hook| hook()).unwrap_or(true)
                }) as Rc<dyn Fn(&str) -> bool>
            };
            let status_fn = {
                let statuses = Rc::clone(&statuses);
                let on_status = Rc::clone(&on_status);
                Rc::new(move |text: String| {
                    statuses.borrow_mut().push(text);
                    let hook = on_status.borrow_mut().take();
                    if let Some(hook) = hook {
                        hook();
                    }
                }) as Rc<dyn Fn(String)>
            };
            let preview_fn = {
                let preview_id = Rc::clone(&preview_id);
                let preview = Rc::clone(&preview);
                Rc::new(move |id: String, feature: Option<Feature>| {
                    *preview_id.borrow_mut() = id;
                    *preview.borrow_mut() = feature;
                }) as Rc<dyn Fn(String, Option<Feature>)>
            };
            let host = LibHost {
                ready: Rc::new(|| true),
                owner: Rc::clone(&owner),
                name: name_fn,
                choose: choose_fn,
                confirm: confirm_fn,
                checkpoint: checkpoint_fn,
                preview: preview_fn,
                status: status_fn,
                warning: Rc::new({
                    let warnings = Rc::clone(&warnings);
                    move |text| warnings.borrow_mut().push(text)
                }),
                notice: Rc::new({
                    let notices = Rc::clone(&notices);
                    let notice_gate = Rc::clone(&notice_gate);
                    let weak = weak.clone();
                    move |text| {
                        let gate = weak
                            .upgrade()
                            .and_then(|slot| slot.borrow().clone())
                            .map(|actions| actions.gate())
                            .unwrap_or(false);
                        notice_gate.set(gate);
                        notices.borrow_mut().push(text);
                    }
                }),
            };
            let actions =
                LibraryActions::open(workspace.clone(), book.clone(), shelf.clone(), host);
            *slot.borrow_mut() = Some(actions.clone());
            Self {
                root: root.to_path_buf(),
                workspace,
                book,
                shelf,
                actions,
                slot,
                owner,
                feature_id,
                choice,
                name,
                confirm,
                statuses,
                warnings,
                notices,
                dialogs,
                checkpoints,
                modal_gate,
                checkpoint_gate,
                notice_gate,
                preview_id,
                preview,
                on_modal,
                on_checkpoint,
                on_status,
            }
        }

        fn entry(&self, name: &str) -> String {
            let feature = self
                .workspace
                .project()
                .borrow()
                .feature_by_id(&self.feature_id)
                .unwrap()
                .clone();
            self.shelf
                .save_feature(&feature, &self.workspace.directory(), name)
                .unwrap()
        }

        fn count(&self) -> usize {
            self.workspace.project().borrow().feature_count()
        }
    }

    #[test]
    fn library_actions_match_the_scripted_checks() {
        let root = TempDir::new();
        {
            let fixture = Fixture::open(&root.0);
            let actions = fixture.actions.clone();
            let feature_id = fixture.feature_id.clone();
            *fixture.on_modal.borrow_mut() = Some(Rc::new({
                let actions = actions.clone();
                let feature_id = feature_id.clone();
                move || {
                    actions.save(&feature_id);
                    actions.import_entries(&["missing".to_string()]);
                    actions.remove(&["missing".to_string()]);
                    actions.reorder(0, 0);
                }
            }));
            fixture.actions.save(&fixture.feature_id);
            let entries = fixture.shelf.list();
            expect(
                entries.len() == 1
                    && entries[0].1 == "saved name"
                    && fixture.dialogs.get() == 1
                    && fixture.modal_gate.get()
                    && fixture.checkpoints.get() == 1
                    && !fixture.checkpoint_gate.get()
                    && !fixture.actions.gate(),
                "save modal gates hotkeys, blocks nested commands and releases gate before real checkpoint/write",
            );
            *fixture.choice.borrow_mut() = entries[0].0.clone();
            let count = fixture.count();
            fixture.actions.choose_import();
            let selected = fixture.actions.selected();
            expect(
                fixture.count() == count + 1 && selected != fixture.feature_id,
                "chooser imports real entry and selects new feature",
            );
            fixture.actions.preview(&entries[0].0);
            expect(
                *fixture.preview_id.borrow() == entries[0].0 && fixture.preview.borrow().is_some(),
                "preview publishes matching owned model/id",
            );
            let choice = entries[0].0.clone();
            *fixture.on_status.borrow_mut() = Some(Rc::new({
                let actions = fixture.actions.clone();
                move || actions.preview(&choice)
            }));
            fixture.actions.preview("missing");
            expect(
                *fixture.preview_id.borrow() == entries[0].0 && fixture.preview.borrow().is_some(),
                "nested preview publication retires older failed request",
            );
            fixture
                .actions
                .remove(&[entries[0].0.clone(), entries[0].0.clone()]);
            expect(
                fixture.shelf.list().is_empty()
                    && fixture.preview_id.borrow().is_empty()
                    && fixture.preview.borrow().is_none()
                    && fixture.count() == count + 1,
                "deduplicated confirmed deletion clears owning preview and retains imported copy",
            );
        }
        {
            let fixture = Fixture::open(&root.0);
            let external = fixture.root.join("외부 문서 자산");
            fs::create_dir_all(external.join("templates")).unwrap();
            let image = external.join("templates/한글.png");
            write_solid_png(&image, 8, 8, 130, 150, 80).unwrap();
            {
                let project = fixture.workspace.project();
                let mut project = project.borrow_mut();
                let feature = project.feature_by_id_mut(&fixture.feature_id).unwrap();
                let mut block = ImageFindBlock::default();
                block.templates.push("templates/한글.png".to_string());
                feature.workflow_mut().blocks.push(Block::ImageFind(block));
            }
            let document = fixture.root.join("external.json");
            let project = fixture.workspace.project().borrow().clone();
            expect(
                fixture.book.write_project(&document, &project, &external)
                    && fixture.workspace.load(&document),
                "external document opens",
            );
            fixture.actions.save(&fixture.feature_id);
            let entries = fixture.shelf.list();
            expect(entries.len() == 1, "external-root save creates one entry");
            let id = entries[0].0.clone();
            let saved = fixture.shelf.load(&id).unwrap();
            expect(
                pixels(&saved, &fixture.shelf.entry_dir(&id)),
                "library owns actual Korean PNG from external runtime asset root",
            );
            fs::remove_file(&image).unwrap();
            *fixture.choice.borrow_mut() = id.clone();
            fixture.actions.choose_import();
            let inserted = fixture.actions.selected();
            let active = fixture
                .workspace
                .project()
                .borrow()
                .feature_by_id(&inserted)
                .cloned();
            expect(
                active.as_ref().is_some_and(|feature| inserted != fixture.feature_id && pixels(feature, &external)),
                "active external document import resolves copied pixels after original PNG disappears",
            );
            let other = fixture.book.add_profile("other");
            let destination = fixture.root.join("다른 문서 자산");
            fs::create_dir_all(&destination).unwrap();
            expect(
                !other.is_empty()
                    && fixture.book.write_project(
                        &fixture.book.project_path(&other),
                        &Project::default(),
                        &destination,
                    ),
                "inactive destination is ready",
            );
            fixture.actions.drop_on_profile(
                &other,
                &LibraryDrag {
                    source: DragSource::Library,
                    ids: vec![id],
                    profile_id: String::new(),
                },
            );
            let inactive = fixture.book.read_project(&other).unwrap();
            expect(
                inactive.feature_count() == 1
                    && inactive.project_directory() == destination.to_string_lossy()
                    && pixels(inactive.feature_at(0).unwrap(), &destination),
                "inactive destination import copies under persisted runtime root",
            );
            fixture.actions.drop_on_profile(
                &other,
                &LibraryDrag {
                    source: DragSource::Profile,
                    ids: vec![inserted],
                    profile_id: fixture.workspace.profile_id(),
                },
            );
            let inactive = fixture.book.read_project(&other).unwrap();
            expect(
                inactive.feature_count() == 2
                    && pixels(inactive.feature_at(0).unwrap(), &destination)
                    && pixels(inactive.feature_at(1).unwrap(), &destination),
                "active external source copy retains both collision-remapped target templates",
            );
            let first = inactive.feature_at(0).unwrap().id().to_string();
            fixture.actions.drop_on_profile(
                &fixture.book.active_id(),
                &LibraryDrag {
                    source: DragSource::Profile,
                    ids: vec![first],
                    profile_id: other,
                },
            );
            let selected = fixture.actions.selected();
            let active = fixture
                .workspace
                .project()
                .borrow()
                .feature_by_id(&selected)
                .cloned();
            expect(
                active.as_ref().is_some_and(|feature| pixels(feature, &external)) && fixture.warnings.borrow().is_empty(),
                "inactive external source copies back into active runtime root without missing templates",
            );
        }
        for scenario in 0..6 {
            let fixture = Fixture::open(&root.0);
            let actions = fixture.actions.clone();
            let shelf = fixture.shelf.clone();
            let workspace = fixture.workspace.clone();
            let feature_id = fixture.feature_id.clone();
            let owner = Rc::clone(&fixture.owner);
            *fixture.on_modal.borrow_mut() = Some(Rc::new(move || match scenario {
                0 => {
                    workspace.create_empty();
                }
                1 => workspace
                    .project()
                    .borrow_mut()
                    .feature_by_id_mut(&feature_id)
                    .unwrap()
                    .set_name("changed"),
                2 => {
                    let feature = workspace
                        .project()
                        .borrow()
                        .feature_by_id(&feature_id)
                        .unwrap()
                        .clone();
                    let _ = shelf.save_feature(&feature, &workspace.directory(), "concurrent");
                }
                3 => {
                    let _ = shelf.remove("missing");
                }
                4 => actions.retire(),
                _ => owner.set(false),
            }));
            fixture.actions.save(&fixture.feature_id);
            expect(
                fixture.checkpoints.get() == 0
                    && fixture.shelf.list().len() == usize::from(scenario == 2)
                    && !fixture.actions.gate(),
                "modal source/feature/library/failed-mutation/controller/owner changes cancel before writes",
            );
        }
        for scenario in 0..3 {
            let fixture = Fixture::open(&root.0);
            let _id = fixture.entry("entry");
            let shelf = fixture.shelf.clone();
            let workspace = fixture.workspace.clone();
            let actions = fixture.actions.clone();
            let feature_id = fixture.feature_id.clone();
            *fixture.on_checkpoint.borrow_mut() = Some(Rc::new(move || {
                if scenario == 0 {
                    let feature = workspace
                        .project()
                        .borrow()
                        .feature_by_id(&feature_id)
                        .unwrap()
                        .clone();
                    let _ =
                        shelf.save_feature(&feature, &workspace.directory(), "during checkpoint");
                } else if scenario == 1 {
                    actions.retire();
                } else {
                    workspace
                        .project()
                        .borrow_mut()
                        .feature_by_id_mut(&feature_id)
                        .unwrap()
                        .set_name("checkpoint edit");
                }
                true
            }));
            fixture.actions.save(&fixture.feature_id);
            expect(
                fixture.checkpoints.get() == 1 && fixture.shelf.list().len() == if scenario == 0 { 2 } else { 1 },
                "post-checkpoint source guard prevents consent from authorizing a replacement write",
            );
        }
        {
            let fixture = Fixture::open(&root.0);
            let id = fixture.entry("entry");
            let count = fixture.count();
            fixture
                .actions
                .import_entries(&[id.clone(), "missing".to_string()]);
            expect(
                fixture.count() == count + 1
                    && fixture.notices.borrow().len() == 1
                    && fixture.notice_gate.get()
                    && fixture.notices.borrow()[0].contains("1개 처리, 1개 실패"),
                "real partial batch retains success and publishes exact failed count with gated warning",
            );
            *fixture.choice.borrow_mut() = "not-in-chooser".to_string();
            let checkpoints = fixture.checkpoints.get();
            fixture.actions.choose_import();
            expect(
                fixture.checkpoints.get() == checkpoints,
                "chooser cannot import an entry it did not offer",
            );
            let shelf = fixture.shelf.clone();
            let nested = id.clone();
            *fixture.on_modal.borrow_mut() = Some(Rc::new(move || {
                let _ = shelf.reorder(std::slice::from_ref(&nested));
            }));
            fixture.actions.remove(&[id]);
            expect(
                !fixture.shelf.list().is_empty() && fixture.checkpoints.get() == checkpoints,
                "changed library revision cancels old deletion consent",
            );
        }
        {
            let fixture = Fixture::open(&root.0);
            let one = fixture.entry("one");
            let two = fixture.entry("two");
            let actions = fixture.actions.clone();
            *fixture.on_checkpoint.borrow_mut() = Some(Rc::new(move || {
                actions.retire();
                true
            }));
            fixture.actions.reorder(0, 1);
            let entries = fixture.shelf.list();
            expect(
                entries.len() == 2 && entries[0].0 == one && entries[1].0 == two,
                "orchestrator deletion during reorder checkpoint preserves persisted order",
            );
        }
        {
            let fixture = Fixture::open(&root.0);
            let id = fixture.entry("entry");
            let owner = Rc::clone(&fixture.owner);
            *fixture.on_status.borrow_mut() = Some(Rc::new(move || owner.set(false)));
            fixture.actions.import_entries(&[id, "missing".to_string()]);
            expect(
                !fixture.owner.get() && fixture.warnings.borrow().is_empty() && fixture.notices.borrow().is_empty(),
                "status callback owner destruction suppresses subsequent warning/dialog publication",
            );
        }
    }
}
