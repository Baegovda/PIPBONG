//! Profile add, edit, and remove decisions.
//! A locked metadata file keeps the previous bytes. An interrupted edit restores them.
//! Real `CreateFile` locks and child-process termination stay C++.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::{Rc, Weak};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Add,
    Edit,
    Remove,
}

#[derive(Clone, Default)]
pub struct ProfileEdit {
    pub name: String,
    pub main_title: String,
    pub sub_title: String,
    pub main_process: String,
    pub sub_process: String,
    pub make_default: bool,
}

#[derive(Clone)]
pub struct ActionRequest {
    pub kind: ActionKind,
    pub id: String,
    pub owner: String,
    pub generation: u64,
    pub edit: ProfileEdit,
}

pub struct ActionOutcome {
    pub success: bool,
    pub cancelled: bool,
    pub message: String,
    pub id: String,
}

struct Host {
    can_begin: Rc<RefCell<Box<dyn FnMut() -> bool>>>,
    generation: Rc<RefCell<Box<dyn FnMut() -> u64>>>,
    checkpoint: Rc<RefCell<Box<dyn FnMut(&str, bool) -> bool>>>,
    changed: Rc<RefCell<Box<dyn FnMut()>>>,
}

struct Shared {
    catalog: Rc<RefCell<Catalog>>,
    host: Host,
    busy: Rc<Cell<bool>>,
}

pub struct ProfileActions {
    shared: Rc<Shared>,
}

struct BusyGuard {
    busy: Rc<Cell<bool>>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.busy.set(false);
    }
}

impl ProfileActions {
    #[cfg(test)]
    fn new(catalog: Rc<RefCell<Catalog>>, host: Host) -> Rc<Self> {
        Rc::new(Self {
            shared: Rc::new(Shared {
                catalog,
                host,
                busy: Rc::new(Cell::new(false)),
            }),
        })
    }

    #[cfg(test)]
    fn fork(existing: &Self) -> Rc<Self> {
        Rc::new(Self {
            shared: Rc::clone(&existing.shared),
        })
    }

    pub fn execute(life: &Weak<Self>, request: ActionRequest) -> ActionOutcome {
        let Some(controller) = life.upgrade() else {
            return cancelled(&request);
        };
        let shared = Rc::clone(&controller.shared);
        drop(controller);
        if shared.busy.get() || !valid(&shared, life, &request) {
            return cancelled(&request);
        }
        let _guard = BusyGuard {
            busy: Rc::clone(&shared.busy),
        };
        shared.busy.set(true);
        let mut outcome = ActionOutcome {
            success: false,
            cancelled: false,
            message: String::new(),
            id: request.id.clone(),
        };
        if request.kind != ActionKind::Add {
            let blocked = {
                let catalog = shared.catalog.borrow();
                catalog.profile(&request.id).is_none() || catalog.is_default(&request.id)
            };
            if blocked {
                outcome.message =
                    "기본 프로필이거나 더 이상 존재하지 않아 변경할 수 없어요.".to_string();
                return outcome;
            }
        }
        let reason = match request.kind {
            ActionKind::Add => "profile-add",
            ActionKind::Edit => "profile-edit",
            ActionKind::Remove => "profile-remove",
        };
        let checkpoint_ok = {
            let mut checkpoint = shared.host.checkpoint.borrow_mut();
            checkpoint(reason, request.kind != ActionKind::Edit)
        };
        if !checkpoint_ok {
            outcome.cancelled = true;
            outcome.message = "현재 내용을 저장하지 못해 프로필 변경을 중단했어요.".to_string();
            return outcome;
        }
        if !valid(&shared, life, &request) {
            return cancelled(&request);
        }
        match request.kind {
            ActionKind::Add => {
                outcome.id = shared
                    .catalog
                    .borrow_mut()
                    .add_profile(&request.edit.name, false);
                outcome.success = !outcome.id.is_empty();
            }
            ActionKind::Edit => {
                outcome.success = shared.catalog.borrow_mut().apply_edit(
                    &request.id,
                    &request.edit,
                    &mut outcome.message,
                );
            }
            ActionKind::Remove => {
                outcome.success = shared
                    .catalog
                    .borrow_mut()
                    .remove_profile(&request.id, &mut outcome.message);
            }
        }
        if !outcome.success && outcome.message.is_empty() {
            outcome.message = "프로필을 저장하지 못했어요.".to_string();
        }
        if outcome.success {
            (shared.host.changed.borrow_mut())();
        }
        outcome
    }
}

fn cancelled(request: &ActionRequest) -> ActionOutcome {
    ActionOutcome {
        success: false,
        cancelled: true,
        message: "프로필이나 작업 상태가 바뀌었어요. 다시 시도해 주세요.".to_string(),
        id: request.id.clone(),
    }
}

fn valid(shared: &Shared, life: &Weak<ProfileActions>, request: &ActionRequest) -> bool {
    if life.upgrade().is_none() {
        return false;
    }
    let (ready, active) = {
        let catalog = shared.catalog.borrow();
        (catalog.ready, catalog.active.clone())
    };
    let can_begin = (shared.host.can_begin.borrow_mut())();
    let generation = (shared.host.generation.borrow_mut())();
    life.upgrade().is_some()
        && ready
        && can_begin
        && active == request.owner
        && generation == request.generation
}

struct Profile {
    id: String,
    name: String,
    main_title: String,
    sub_title: String,
}

struct Catalog {
    root: String,
    disk: Rc<RefCell<Disk>>,
    profiles: Vec<Profile>,
    active: String,
    default_id: String,
    ready: bool,
    next_id: u32,
}

impl Catalog {
    #[cfg(test)]
    fn new(disk: Rc<RefCell<Disk>>) -> Self {
        Self {
            root: "/data/profiles".to_string(),
            disk,
            profiles: Vec::new(),
            active: String::new(),
            default_id: String::new(),
            ready: false,
            next_id: 1,
        }
    }

    #[cfg(test)]
    fn initialize(&mut self) -> bool {
        let root = self.root.clone();
        let recovered = recover(&mut self.disk.borrow_mut(), &root);
        if !recovered.success {
            self.ready = false;
            return false;
        }
        let manifest = format!("{root}/manifest.json");
        if self.disk.borrow().exists(&manifest) {
            return self.load_manifest();
        }
        self.default_id = "default".to_string();
        self.active = "default".to_string();
        self.profiles = vec![Profile {
            id: "default".to_string(),
            name: "기본".to_string(),
            main_title: String::new(),
            sub_title: String::new(),
        }];
        if !self.disk.borrow_mut().mkdir(&format!("{root}/default")) {
            return false;
        }
        let settings = settings_bytes("", "", "", true);
        if !self
            .disk
            .borrow_mut()
            .write(&format!("{root}/default/profile-settings.json"), &settings)
            || !self.save_manifest()
        {
            return false;
        }
        self.ready = true;
        true
    }

    #[cfg(test)]
    fn load_manifest(&mut self) -> bool {
        let bytes = self
            .disk
            .borrow()
            .read(&format!("{}/manifest.json", self.root));
        let Some((active, default_id, rows)) = parse_manifest(&bytes) else {
            self.ready = false;
            return false;
        };
        self.profiles = rows
            .into_iter()
            .map(|(id, name)| Profile {
                id,
                name,
                main_title: String::new(),
                sub_title: String::new(),
            })
            .collect();
        self.active = active;
        self.default_id = default_id;
        self.ready = true;
        true
    }

    fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    fn is_default(&self, id: &str) -> bool {
        id == self.default_id
    }

    #[cfg(test)]
    fn main_title(&self, id: &str) -> String {
        if id == self.default_id {
            return String::new();
        }
        self.profile(id)
            .map(|profile| profile.main_title.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn sub_title(&self, id: &str) -> String {
        if id == self.default_id {
            return String::new();
        }
        self.profile(id)
            .map(|profile| profile.sub_title.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn linked_path(&self, id: &str) -> String {
        if id.is_empty() || id == self.default_id {
            return String::new();
        }
        json_string(&self.settings_bytes(id), "linkedTargetProcessPath").unwrap_or_default()
    }

    #[cfg(test)]
    fn sub_linked_path(&self, id: &str) -> String {
        if id.is_empty() || id == self.default_id {
            return String::new();
        }
        json_string(&self.settings_bytes(id), "subLinkedTargetProcessPath").unwrap_or_default()
    }

    #[cfg(test)]
    fn run_without_target(&self, id: &str) -> bool {
        json_bool(&self.settings_bytes(id), "runWithoutTargetWindow").unwrap_or(false)
    }

    #[cfg(test)]
    fn settings_bytes(&self, id: &str) -> Vec<u8> {
        self.disk
            .borrow()
            .read(&format!("{}/{id}/profile-settings.json", self.root))
    }

    fn add_profile(&mut self, name: &str, activate: bool) -> String {
        if !self.ready {
            return String::new();
        }
        let name = name.trim();
        if name.is_empty() {
            return String::new();
        }
        let id = format!("p{}", self.next_id);
        self.next_id += 1;
        let dir = format!("{}/{id}", self.root);
        if !self.disk.borrow_mut().mkdir(&dir) {
            return String::new();
        }
        let settings = settings_bytes("", "", "", false);
        if !self
            .disk
            .borrow_mut()
            .write(&format!("{dir}/profile-settings.json"), &settings)
        {
            return String::new();
        }
        self.profiles.push(Profile {
            id: id.clone(),
            name: name.to_string(),
            main_title: String::new(),
            sub_title: String::new(),
        });
        let previous = self.active.clone();
        if activate {
            self.active = id.clone();
        }
        if !self.save_manifest() {
            self.profiles.pop();
            self.active = previous;
            return String::new();
        }
        id
    }

    fn apply_edit(&mut self, id: &str, edit: &ProfileEdit, error: &mut String) -> bool {
        error.clear();
        if !self.ready
            || self.profile(id).is_none()
            || self.is_default(id)
            || edit.name.trim().is_empty()
        {
            *error = "프로필이 바뀌었거나 편집할 수 없는 상태예요.".to_string();
            return false;
        }
        let root = self.root.clone();
        let manifest_path = format!("{root}/manifest.json");
        let project_path = format!("{root}/{id}/project.json");
        let settings_path = format!("{root}/{id}/profile-settings.json");
        let manifest_raw = self.disk.borrow().read(&manifest_path);
        let project_raw = self.disk.borrow().read(&project_path);
        let settings_raw = self.disk.borrow().read(&settings_path);
        let Some((active, default_id, rows)) = parse_manifest(&manifest_raw) else {
            *error = "프로필 저장 파일을 읽지 못했어요. 기존 파일을 유지해요.".to_string();
            return false;
        };
        if settings_raw.is_empty() || !settings_raw.starts_with(b"{") {
            *error = "프로필 저장 파일을 읽지 못했어요. 기존 파일을 유지해요.".to_string();
            return false;
        }
        if rows.len() != self.profiles.len()
            || default_id != self.default_id
            || active != self.active
            || rows.iter().enumerate().any(|(index, (row_id, row_name))| {
                self.profiles[index].id != *row_id || self.profiles[index].name != *row_name
            })
        {
            *error = "저장된 프로필 목록이 바뀌었어요. 다시 불러온 뒤 편집해 주세요.".to_string();
            return false;
        }
        if !project_raw.is_empty() && extract_array(&project_raw, "features").is_none() {
            *error = "프로젝트 파일이 손상되어 편집을 중단했어요.".to_string();
            return false;
        }
        let main = if edit.make_default {
            String::new()
        } else {
            edit.main_title.trim().to_string()
        };
        let sub = if edit.make_default {
            String::new()
        } else {
            edit.sub_title.trim().to_string()
        };
        let mut profiles = self
            .profiles
            .iter()
            .map(|profile| Profile {
                id: profile.id.clone(),
                name: profile.name.clone(),
                main_title: profile.main_title.clone(),
                sub_title: profile.sub_title.clone(),
            })
            .collect::<Vec<_>>();
        for profile in &mut profiles {
            if profile.id == id {
                profile.name = if edit.make_default {
                    "기본".to_string()
                } else {
                    edit.name.trim().to_string()
                };
                profile.main_title = main.clone();
                profile.sub_title = sub.clone();
            } else if edit.make_default && profile.id == self.default_id && profile.name == "기본"
            {
                profile.name = "프로필".to_string();
            }
        }
        let mut next_default = self.default_id.clone();
        let mut run_without = json_bool(&settings_raw, "runWithoutTargetWindow").unwrap_or(false);
        if edit.make_default {
            if let Some(index) = profiles.iter().position(|profile| profile.id == id) {
                profiles.rotate_left(index);
            }
            next_default = id.to_string();
            run_without = true;
        }
        let features = extract_array(&project_raw, "features").unwrap_or_else(|| "[]".to_string());
        let project = format!(
            "{{\"version\":1,\"targetWindowTitle\":\"{}\",\"features\":{features}}}",
            escape(&main)
        );
        let main_path = if main.is_empty() {
            String::new()
        } else {
            edit.main_process.trim().to_string()
        };
        let sub_path = if sub.is_empty() {
            String::new()
        } else {
            edit.sub_process.trim().to_string()
        };
        let settings = settings_bytes(&main_path, &sub, &sub_path, run_without);
        let manifest = manifest_bytes(&self.active, &next_default, &profiles);
        let files = vec![
            MetaFile {
                path: project_path,
                bytes: project.into_bytes(),
            },
            MetaFile {
                path: settings_path,
                bytes: settings,
            },
            MetaFile {
                path: manifest_path,
                bytes: manifest,
            },
        ];
        let committed = write_metadata(
            &mut self.disk.borrow_mut(),
            &root,
            &files,
            &mut |_, _, _| true,
        );
        if !committed.success {
            if committed.recovery_required {
                self.ready = false;
            }
            *error = if committed.message.is_empty() {
                "프로필을 저장하지 못했어요.".to_string()
            } else {
                committed.message
            };
            return false;
        }
        self.profiles = profiles;
        if edit.make_default {
            self.default_id = next_default;
        }
        *error = committed.message;
        true
    }

    fn remove_profile(&mut self, id: &str, error: &mut String) -> bool {
        error.clear();
        if !self.ready
            || id == self.default_id
            || self.profiles.len() <= 1
            || self.profile(id).is_none()
        {
            return false;
        }
        let previous = self
            .profiles
            .iter()
            .map(|profile| Profile {
                id: profile.id.clone(),
                name: profile.name.clone(),
                main_title: profile.main_title.clone(),
                sub_title: profile.sub_title.clone(),
            })
            .collect::<Vec<_>>();
        let previous_active = self.active.clone();
        self.profiles.retain(|profile| profile.id != id);
        if self.active == id {
            self.active = self.profiles[0].id.clone();
        }
        if self.save_manifest() {
            return true;
        }
        self.profiles = previous;
        self.active = previous_active;
        false
    }

    #[cfg(test)]
    fn set_active(&mut self, id: &str) -> bool {
        if self.profile(id).is_none() {
            return false;
        }
        let previous = self.active.clone();
        self.active = id.to_string();
        if self.save_manifest() {
            return true;
        }
        self.active = previous;
        false
    }

    fn save_manifest(&mut self) -> bool {
        let bytes = manifest_bytes(&self.active, &self.default_id, &self.profiles);
        self.disk
            .borrow_mut()
            .write(&format!("{}/manifest.json", self.root), &bytes)
    }

    #[cfg(test)]
    fn save_project(&mut self, id: &str, feature: &str) -> bool {
        let bytes = format!(
            "{{\"version\":1,\"targetWindowTitle\":\"\",\"features\":[{{\"name\":\"{}\"}}]}}",
            escape(feature)
        );
        self.disk.borrow_mut().write(
            &format!("{}/{id}/project.json", self.root),
            bytes.as_bytes(),
        )
    }
}

fn manifest_bytes(active: &str, default_id: &str, profiles: &[Profile]) -> Vec<u8> {
    let mut body = format!(
        "{{\"activeProfileId\":\"{}\",\"defaultProfileId\":\"{}\",\"profiles\":[",
        escape(active),
        escape(default_id)
    );
    for (index, profile) in profiles.iter().enumerate() {
        if index > 0 {
            body.push(',');
        }
        body.push_str(&format!(
            "{{\"id\":\"{}\",\"name\":\"{}\"}}",
            escape(&profile.id),
            escape(&profile.name)
        ));
    }
    body.push_str("]}");
    body.into_bytes()
}

fn settings_bytes(main_path: &str, sub_title: &str, sub_path: &str, run_without: bool) -> Vec<u8> {
    format!(
        "{{\"linkedTargetProcessPath\":\"{}\",\"subTargetWindowTitle\":\"{}\",\"subLinkedTargetProcessPath\":\"{}\",\"runWithoutTargetWindow\":{}}}",
        escape(main_path),
        escape(sub_title),
        escape(sub_path),
        if run_without { "true" } else { "false" }
    )
    .into_bytes()
}

struct Disk {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    locked: HashSet<String>,
    edit_seq: u32,
}

impl Disk {
    #[cfg(test)]
    fn new() -> Self {
        let mut dirs = BTreeSet::new();
        dirs.insert(String::new());
        dirs.insert("/data".to_string());
        dirs.insert("/data/profiles".to_string());
        Self {
            dirs,
            files: BTreeMap::new(),
            locked: HashSet::new(),
            edit_seq: 0,
        }
    }

    #[cfg(test)]
    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path)
    }

    fn read(&self, path: &str) -> Vec<u8> {
        self.files.get(path).cloned().unwrap_or_default()
    }

    fn mkdir(&mut self, path: &str) -> bool {
        if self.dirs.contains(path) || self.files.contains_key(path) {
            return false;
        }
        let Some((parent, _)) = split_path(path) else {
            return false;
        };
        if !self.dirs.contains(parent) {
            return false;
        }
        self.dirs.insert(path.to_string());
        true
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> bool {
        if self.locked.contains(path) {
            return false;
        }
        let Some((parent, _)) = split_path(path) else {
            return false;
        };
        if !self.dirs.contains(parent) {
            return false;
        }
        self.files.insert(path.to_string(), bytes.to_vec());
        true
    }

    #[cfg(test)]
    fn lock(&mut self, path: &str) -> bool {
        if !self.files.contains_key(path) {
            return false;
        }
        self.locked.insert(path.to_string());
        true
    }

    #[cfg(test)]
    fn unlock(&mut self, path: &str) {
        self.locked.remove(path);
    }

    fn remove_file(&mut self, path: &str) -> bool {
        if self.locked.contains(path) || !self.files.contains_key(path) {
            return false;
        }
        self.files.remove(path);
        true
    }

    fn remove_dir(&mut self, path: &str) -> bool {
        if !self.child_names(path).is_empty() {
            return false;
        }
        self.dirs.remove(path)
    }

    fn child_names(&self, parent: &str) -> Vec<String> {
        let prefix = if parent.is_empty() {
            String::new()
        } else {
            format!("{parent}/")
        };
        let mut names = Vec::new();
        for dir in &self.dirs {
            if dir.starts_with(&prefix) && dir != parent && !dir[prefix.len()..].contains('/') {
                names.push(dir[prefix.len()..].to_string());
            }
        }
        for file in self.files.keys() {
            if file.starts_with(&prefix) && !file[prefix.len()..].contains('/') {
                names.push(file[prefix.len()..].to_string());
            }
        }
        names
    }

    #[cfg(test)]
    fn edit_dirs(&self, root: &str) -> Vec<String> {
        self.child_names(root)
            .into_iter()
            .filter(|name| name.starts_with(".profile-edit-"))
            .map(|name| format!("{root}/{name}"))
            .collect()
    }
}

fn split_path(path: &str) -> Option<(&str, &str)> {
    let (parent, name) = path.rsplit_once('/')?;
    if name.is_empty() {
        return None;
    }
    Some((parent, name))
}

struct MetaFile {
    path: String,
    bytes: Vec<u8>,
}

struct MetaResult {
    success: bool,
    recovery_required: bool,
    message: String,
}

struct Record {
    relative: String,
    existed: bool,
    before: String,
    after: String,
}

struct Journal {
    state: String,
    files: Vec<Record>,
}

fn write_metadata(
    disk: &mut Disk,
    root: &str,
    files: &[MetaFile],
    hook: &mut dyn FnMut(usize, &mut Disk, &str) -> bool,
) -> MetaResult {
    let mut result = MetaResult {
        success: false,
        recovery_required: false,
        message: String::new(),
    };
    if files.is_empty() || files.len() > 3 {
        return result;
    }
    disk.edit_seq += 1;
    let folder = format!("{root}/.profile-edit-{:06}", disk.edit_seq);
    if !disk.mkdir(&folder) {
        return result;
    }
    let mut records = Vec::new();
    let mut originals = Vec::new();
    let mut existed = Vec::new();
    let mut seen = HashSet::new();
    for (index, file) in files.iter().enumerate() {
        let Some(relative) = relative_to(root, &file.path) else {
            wipe(disk, &folder);
            return result;
        };
        if !safe_relative(relative) || !seen.insert(relative.to_string()) {
            wipe(disk, &folder);
            return result;
        }
        let exists = disk.files.contains_key(&file.path);
        let before = if exists {
            disk.read(&file.path)
        } else {
            Vec::new()
        };
        if !disk.write(&format!("{folder}/{index}"), &before) {
            wipe(disk, &folder);
            return result;
        }
        records.push(Record {
            relative: relative.to_string(),
            existed: exists,
            before: fingerprint(&before),
            after: fingerprint(&file.bytes),
        });
        originals.push(before);
        existed.push(exists);
    }
    let mut journal = Journal {
        state: "prepared".to_string(),
        files: records,
    };
    if !disk.write(
        &format!("{folder}/journal.json"),
        &serialize_journal(&journal),
    ) {
        wipe(disk, &folder);
        return result;
    }
    for (index, file) in files.iter().enumerate() {
        let exists = disk.files.contains_key(&file.path);
        let current = disk.read(&file.path);
        let unchanged = !exists || current == originals[index];
        if exists != existed[index] || !unchanged || !disk.write(&file.path, &file.bytes) {
            finish_rollback(disk, root, &folder, &journal, &mut result);
            return result;
        }
        if !hook(index, disk, &folder) {
            return result;
        }
    }
    journal.state = "committed".to_string();
    if !disk.write(
        &format!("{folder}/journal.json"),
        &serialize_journal(&journal),
    ) {
        journal.state = "prepared".to_string();
        finish_rollback(disk, root, &folder, &journal, &mut result);
        return result;
    }
    result.success = true;
    if !discard(disk, &folder) {
        result.message = format!("프로필은 저장했지만 정리할 백업이 남았어요: {folder}");
    }
    result
}

fn finish_rollback(
    disk: &mut Disk,
    root: &str,
    folder: &str,
    journal: &Journal,
    result: &mut MetaResult,
) {
    let restored = restore(disk, root, folder, journal).success;
    result.recovery_required = !restored;
    if restored {
        let mut rolled = Journal {
            state: "rolled-back".to_string(),
            files: journal.files.iter().map(clone_record).collect(),
        };
        rolled.state = "rolled-back".to_string();
        if !disk.write(
            &format!("{folder}/journal.json"),
            &serialize_journal(&rolled),
        ) {
            result.recovery_required = true;
        } else {
            discard(disk, folder);
        }
    }
    result.message = if result.recovery_required {
        format!("프로필 저장과 이전 상태 복원에 실패했어요. 복구 파일: {folder}")
    } else {
        "프로필을 저장하지 못해 이전 상태로 되돌렸어요.".to_string()
    };
}

#[cfg(test)]
fn recover(disk: &mut Disk, root: &str) -> MetaResult {
    let mut result = MetaResult {
        success: true,
        recovery_required: false,
        message: String::new(),
    };
    for folder in disk.edit_dirs(root) {
        let names = disk.child_names(&folder);
        if names.is_empty() {
            if !disk.remove_dir(&folder) {
                result.success = false;
                result.message = folder;
                break;
            }
            continue;
        }
        let raw = disk.read(&format!("{folder}/journal.json"));
        let Some(mut journal) = parse_journal(&raw) else {
            result.success = false;
            result.message = folder;
            break;
        };
        if journal.state == "prepared" && !restore(disk, root, &folder, &journal).success {
            result.success = false;
            result.message = folder;
            break;
        }
        if journal.state == "prepared" {
            journal.state = "rolled-back".to_string();
            if !disk.write(
                &format!("{folder}/journal.json"),
                &serialize_journal(&journal),
            ) {
                result.success = false;
                result.message = folder;
                break;
            }
        }
        if !discard(disk, &folder) {
            result.message = folder;
        }
        if !result.success {
            break;
        }
    }
    result.recovery_required = !result.success;
    if !result.message.is_empty() {
        result.message = format!("프로필 편집 복구 파일을 확인해 주세요: {}", result.message);
    }
    result
}

fn restore(disk: &mut Disk, root: &str, folder: &str, journal: &Journal) -> MetaResult {
    let mut result = MetaResult {
        success: false,
        recovery_required: false,
        message: String::new(),
    };
    if journal.files.is_empty() || journal.files.len() > 3 {
        return result;
    }
    struct Original {
        path: String,
        bytes: Vec<u8>,
        existed: bool,
    }
    let mut originals = Vec::new();
    let mut seen = HashSet::new();
    for (index, record) in journal.files.iter().enumerate() {
        if !safe_relative(&record.relative) || !seen.insert(record.relative.clone()) {
            return result;
        }
        let path = format!("{root}/{}", record.relative);
        let saved = disk.read(&format!("{folder}/{index}"));
        if fingerprint(&saved) != record.before {
            return result;
        }
        let exists = disk.files.contains_key(&path);
        if exists {
            let current = disk.read(&path);
            let hash = fingerprint(&current);
            if hash != record.before && hash != record.after {
                return result;
            }
        } else if record.existed {
            return result;
        }
        originals.push(Original {
            path,
            bytes: saved,
            existed: record.existed,
        });
    }
    let mut restored = true;
    for original in originals.iter().rev() {
        if original.existed {
            let current = disk.read(&original.path);
            if current != original.bytes && !disk.write(&original.path, &original.bytes) {
                restored = false;
            }
        } else if disk.files.contains_key(&original.path) && !disk.remove_file(&original.path) {
            restored = false;
        }
    }
    result.success = restored;
    result
}

fn discard(disk: &mut Disk, folder: &str) -> bool {
    let names = disk.child_names(folder);
    for name in &names {
        if name != "journal.json" && name != "0" && name != "1" && name != "2" {
            return false;
        }
    }
    for name in &names {
        if name != "journal.json" && !disk.remove_file(&format!("{folder}/{name}")) {
            return false;
        }
    }
    let journal = format!("{folder}/journal.json");
    if disk.files.contains_key(&journal) && !disk.remove_file(&journal) {
        return false;
    }
    disk.remove_dir(folder)
}

fn wipe(disk: &mut Disk, folder: &str) {
    let names = disk.child_names(folder);
    for name in names {
        let path = format!("{folder}/{name}");
        disk.files.remove(&path);
    }
    disk.dirs.remove(folder);
}

fn relative_to<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(root)?.strip_prefix('/')
}

fn safe_relative(relative: &str) -> bool {
    if relative == "manifest.json" {
        return true;
    }
    let mut parts = relative.split('/');
    let Some(id) = parts.next() else {
        return false;
    };
    let Some(name) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && !id.is_empty()
        && !id.starts_with('.')
        && !id.contains(':')
        && (name == "project.json" || name == "profile-settings.json")
}

fn serialize_journal(journal: &Journal) -> Vec<u8> {
    let mut body = format!("{{\"state\":\"{}\",\"files\":[", escape(&journal.state));
    for (index, record) in journal.files.iter().enumerate() {
        if index > 0 {
            body.push(',');
        }
        body.push_str(&format!(
            "{{\"relative\":\"{}\",\"existed\":{},\"before\":\"{}\",\"after\":\"{}\"}}",
            escape(&record.relative),
            if record.existed { "true" } else { "false" },
            record.before,
            record.after
        ));
    }
    body.push_str("]}");
    body.into_bytes()
}

fn clone_record(record: &Record) -> Record {
    Record {
        relative: record.relative.clone(),
        existed: record.existed,
        before: record.before.clone(),
        after: record.after.clone(),
    }
}

#[cfg(test)]
fn parse_journal(bytes: &[u8]) -> Option<Journal> {
    let text = std::str::from_utf8(bytes).ok()?;
    let state = json_string(bytes, "state")?;
    if state != "prepared" && state != "committed" && state != "rolled-back" {
        return None;
    }
    let mut files = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find("\"relative\":\"") {
        rest = &rest[index + "\"relative\":\"".len()..];
        let end = rest.find('"')?;
        let relative = rest[..end].to_string();
        rest = &rest[end..];
        let existed = json_bool(rest.as_bytes(), "existed")?;
        let before = json_string(rest.as_bytes(), "before")?;
        let after = json_string(rest.as_bytes(), "after")?;
        files.push(Record {
            relative,
            existed,
            before,
            after,
        });
        let close = rest.find('}')?;
        rest = &rest[close + 1..];
    }
    if files.is_empty() || files.len() > 3 {
        return None;
    }
    Some(Journal { state, files })
}

fn parse_manifest(bytes: &[u8]) -> Option<(String, String, Vec<(String, String)>)> {
    if bytes.is_empty() {
        return None;
    }
    let active = json_string(bytes, "activeProfileId")?;
    let default_id = json_string(bytes, "defaultProfileId")?;
    let text = std::str::from_utf8(bytes).ok()?;
    let mut rows = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find("\"id\":\"") {
        rest = &rest[index + "\"id\":\"".len()..];
        let id_end = rest.find('"')?;
        let id = rest[..id_end].to_string();
        rest = &rest[id_end..];
        let name = json_string(rest.as_bytes(), "name")?;
        rows.push((id, name));
        let close = rest.find('}')?;
        rest = &rest[close + 1..];
    }
    if rows.is_empty() {
        return None;
    }
    Some((active, default_id, rows))
}

fn extract_array(bytes: &[u8], key: &str) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let marker = format!("\"{key}\":");
    let start = text.find(&marker)? + marker.len();
    let rest = text[start..].trim_start();
    if !rest.starts_with('[') {
        return None;
    }
    let mut depth = 0;
    for (index, ch) in rest.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[..=index].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn json_string(bytes: &[u8], key: &str) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let marker = format!("\"{key}\":\"");
    let start = text.find(&marker)? + marker.len();
    let end = text[start..].find('"')?;
    Some(text[start..start + end].to_string())
}

fn json_bool(bytes: &[u8], key: &str) -> Option<bool> {
    let text = std::str::from_utf8(bytes).ok()?;
    let marker = format!("\"{key}\":");
    let start = text.find(&marker)? + marker.len();
    let rest = text[start..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn fingerprint(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
fn with_marker(bytes: &[u8], marker: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap_or_default();
    let Some(end) = text.rfind('}') else {
        return bytes.to_vec();
    };
    let mut out = text[..end].to_string();
    if !out.trim_end().ends_with('{') {
        out.push(',');
    }
    out.push_str(&format!("\"qa-marker\":\"{marker}\"}}"));
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect(ok: bool, label: &str) -> bool {
        if !ok {
            eprintln!("Profile actions FAILED: {label}");
        }
        ok
    }

    fn host_of(
        ready: Rc<Cell<bool>>,
        generation: Rc<Cell<u64>>,
        checkpoint: Rc<RefCell<Box<dyn FnMut() -> bool>>>,
        publications: Rc<Cell<i32>>,
    ) -> Host {
        Host {
            can_begin: Rc::new(RefCell::new(Box::new({
                let ready = Rc::clone(&ready);
                move || ready.get()
            }))),
            generation: Rc::new(RefCell::new(Box::new({
                let generation = Rc::clone(&generation);
                move || generation.get()
            }))),
            checkpoint: Rc::new(RefCell::new(Box::new({
                let checkpoint = Rc::clone(&checkpoint);
                move |_reason, _stop| checkpoint.borrow_mut()()
            }))),
            changed: Rc::new(RefCell::new(Box::new({
                let publications = Rc::clone(&publications);
                move || publications.set(publications.get() + 1)
            }))),
        }
    }

    fn probe() -> bool {
        let disk = Rc::new(RefCell::new(Disk::new()));
        let catalog = Rc::new(RefCell::new(Catalog::new(Rc::clone(&disk))));
        if !catalog.borrow_mut().initialize() {
            return false;
        }
        let owner = catalog.borrow().active.clone();
        let id = catalog.borrow_mut().add_profile("before", false);
        if id.is_empty() || !catalog.borrow_mut().save_project(&id, "retain feature") {
            return false;
        }
        let root = catalog.borrow().root.clone();
        let paths = [
            format!("{root}/{id}/project.json"),
            format!("{root}/{id}/profile-settings.json"),
            format!("{root}/manifest.json"),
        ];
        let original = paths.clone().map(|path| disk.borrow().read(&path));
        let ready = Rc::new(Cell::new(true));
        let generation = Rc::new(Cell::new(1_u64));
        let checkpoint = Rc::new(RefCell::new(Box::new(|| true) as Box<dyn FnMut() -> bool>));
        let publications = Rc::new(Cell::new(0));
        let actions = ProfileActions::new(
            Rc::clone(&catalog),
            host_of(
                Rc::clone(&ready),
                Rc::clone(&generation),
                Rc::clone(&checkpoint),
                Rc::clone(&publications),
            ),
        );
        let life = Rc::downgrade(&actions);
        let mut request = ActionRequest {
            kind: ActionKind::Edit,
            id: id.clone(),
            owner: owner.clone(),
            generation: 1,
            edit: ProfileEdit {
                name: "after".to_string(),
                main_title: "New main".to_string(),
                sub_title: "New sub".to_string(),
                main_process: "C:/main/new.exe".to_string(),
                sub_process: "C:/sub/new.exe".to_string(),
                make_default: false,
            },
        };
        for locked in 0..3 {
            if !disk.borrow_mut().lock(&paths[locked]) {
                return false;
            }
            let result = ProfileActions::execute(&life, request.clone());
            disk.borrow_mut().unlock(&paths[locked]);
            let preserved =
                (0..3).all(|index| disk.borrow().read(&paths[index]) == original[index]);
            let name_before = catalog
                .borrow()
                .profile(&id)
                .map(|profile| profile.name.clone())
                .unwrap_or_default();
            if !expect(
                !result.success
                    && !result.message.is_empty()
                    && preserved
                    && publications.get() == 0
                    && name_before == "before"
                    && catalog.borrow().main_title(&id).is_empty()
                    && catalog.borrow().sub_title(&id).is_empty()
                    && catalog.borrow().ready,
                "locked metadata at each commit position restores all files and model",
            ) {
                return false;
            }
        }
        *checkpoint.borrow_mut() = Box::new({
            let generation = Rc::clone(&generation);
            move || {
                generation.set(generation.get() + 1);
                true
            }
        });
        if !expect(
            ProfileActions::execute(&life, request.clone()).cancelled && publications.get() == 0,
            "checkpoint replacement rejects stale modal request",
        ) {
            return false;
        }
        request.generation = generation.get();
        *checkpoint.borrow_mut() = Box::new(|| false);
        if !expect(
            ProfileActions::execute(&life, request.clone()).cancelled && publications.get() == 0,
            "failed snapshot prevents edit",
        ) {
            return false;
        }
        let nested = Rc::new(Cell::new(false));
        *checkpoint.borrow_mut() = Box::new({
            let nested = Rc::clone(&nested);
            let life = life.clone();
            let request = request.clone();
            move || {
                nested.set(ProfileActions::execute(&life, request.clone()).cancelled);
                true
            }
        });
        let result = ProfileActions::execute(&life, request.clone());
        let project = disk.borrow().read(&paths[0]);
        let feature_count = String::from_utf8_lossy(&project)
            .matches("\"name\"")
            .count();
        if !expect(
            nested.get()
                && result.success
                && publications.get() == 1
                && feature_count == 1
                && catalog
                    .borrow()
                    .profile(&id)
                    .map(|profile| profile.name.as_str())
                    == Some("after")
                && catalog.borrow().main_title(&id) == "New main"
                && catalog.borrow().sub_title(&id) == "New sub"
                && catalog.borrow().linked_path(&id) == "C:/main/new.exe"
                && catalog.borrow().sub_linked_path(&id) == "C:/sub/new.exe",
            "committed metadata and executable bindings publish once, retain workflow",
        ) {
            return false;
        }
        *checkpoint.borrow_mut() = Box::new(|| true);
        request.edit.make_default = true;
        if !expect(
            ProfileActions::execute(&life, request.clone()).success
                && catalog.borrow().default_id == id
                && catalog
                    .borrow()
                    .profiles
                    .first()
                    .map(|profile| profile.id.as_str())
                    == Some(id.as_str())
                && catalog.borrow().main_title(&id).is_empty()
                && catalog.borrow().sub_title(&id).is_empty()
                && catalog.borrow().linked_path(&id).is_empty()
                && catalog.borrow().run_without_target(&id),
            "default promotion commits role/order/name/empty bindings and global mode together",
        ) {
            return false;
        }
        if !expect(
            !ProfileActions::execute(&life, request.clone()).success,
            "fixed default cannot be edited again",
        ) {
            return false;
        }
        let mut add = ActionRequest {
            kind: ActionKind::Add,
            id: String::new(),
            owner: owner.clone(),
            generation: generation.get(),
            edit: ProfileEdit {
                name: "new profile".to_string(),
                ..ProfileEdit::default()
            },
        };
        let added = ProfileActions::execute(&life, add.clone());
        if !expect(
            added.success
                && catalog.borrow().profile(&added.id).is_some()
                && catalog.borrow().active == owner,
            "add operation preserves current owner",
        ) {
            return false;
        }
        add.kind = ActionKind::Remove;
        add.id = added.id.clone();
        if !expect(
            ProfileActions::execute(&life, add.clone()).success
                && catalog.borrow().profile(&added.id).is_none(),
            "remove uses shared guarded mutation policy",
        ) {
            return false;
        }
        let slot = Rc::new(RefCell::new(None));
        let temporary = ProfileActions::fork(&actions);
        let temporary_life = Rc::downgrade(&temporary);
        *slot.borrow_mut() = Some(temporary);
        *checkpoint.borrow_mut() = Box::new({
            let slot = Rc::clone(&slot);
            move || {
                slot.borrow_mut().take();
                true
            }
        });
        add.kind = ActionKind::Add;
        add.id.clear();
        let deleted = ProfileActions::execute(&temporary_life, add);
        if !expect(
            slot.borrow().is_none() && deleted.cancelled,
            "checkpoint deletion safely cancels",
        ) {
            return false;
        }
        let recovered = recover(&mut disk.borrow_mut(), &root);
        if !expect(
            recovered.success && disk.borrow().edit_dirs(&root).is_empty(),
            "normal commits and rollbacks leave no pending edit transactions",
        ) {
            return false;
        }
        let promoted = catalog.borrow().default_id.clone();
        if !catalog.borrow_mut().set_active(&promoted) {
            return false;
        }
        for interrupted in 0..3 {
            let before = paths.clone().map(|path| disk.borrow().read(&path));
            let phase = format!("edit{interrupted}");
            let marked = paths
                .iter()
                .map(|path| {
                    let current = disk.borrow().read(path);
                    MetaFile {
                        path: path.clone(),
                        bytes: with_marker(&current, &phase),
                    }
                })
                .collect::<Vec<_>>();
            if marked
                .iter()
                .any(|file| file.bytes.is_empty() || !file.bytes.starts_with(b"{"))
            {
                return false;
            }
            let mut exit_code = 0;
            write_metadata(
                &mut disk.borrow_mut(),
                &root,
                &marked,
                &mut |index, disk, _| {
                    if index != interrupted {
                        return true;
                    }
                    if !disk.write("/data/crash-marker", phase.as_bytes()) {
                        return false;
                    }
                    exit_code = 197;
                    false
                },
            );
            let marker = disk.borrow().read("/data/crash-marker");
            if !expect(
                exit_code == 197 && marker == phase.as_bytes(),
                "child terminated at requested metadata commit boundary",
            ) {
                return false;
            }
            let mut restarted = Catalog::new(Rc::clone(&disk));
            if !expect(
                restarted.initialize() && restarted.ready,
                "fresh manager recovers interrupted edit before profile loading",
            ) {
                return false;
            }
            for index in 0..3 {
                if !expect(
                    disk.borrow().read(&paths[index]) == before[index],
                    "restart recovery restores every original metadata byte",
                ) {
                    return false;
                }
            }
        }
        let replacements = paths
            .iter()
            .map(|path| MetaFile {
                path: path.clone(),
                bytes: with_marker(&disk.borrow().read(path), "committed"),
            })
            .collect::<Vec<_>>();
        let mut backup = String::new();
        let committed = write_metadata(
            &mut disk.borrow_mut(),
            &root,
            &replacements,
            &mut |index, disk, folder| {
                if index != 2 {
                    return true;
                }
                let path = format!("{folder}/0");
                if disk.lock(&path) {
                    backup = path;
                }
                true
            },
        );
        if backup.is_empty() {
            return false;
        }
        let retained = disk.borrow().edit_dirs(&root);
        let journal_retained = retained.len() == 1
            && disk
                .borrow()
                .exists(&format!("{}/journal.json", retained[0]));
        disk.borrow_mut().unlock(&backup);
        let recovered = recover(&mut disk.borrow_mut(), &root);
        if !expect(
            committed.success
                && !committed.message.is_empty()
                && journal_retained
                && recovered.success,
            "cleanup lock preserves final journal and retry does not roll back committed edit",
        ) {
            return false;
        }
        for (index, replacement) in replacements.iter().enumerate() {
            if !expect(
                disk.borrow().read(&paths[index]) == replacement.bytes,
                "finalized cleanup preserves new metadata",
            ) {
                return false;
            }
        }
        true
    }

    #[test]
    fn profile_actions_match_scripted_probe() {
        assert!(probe());
    }
}
