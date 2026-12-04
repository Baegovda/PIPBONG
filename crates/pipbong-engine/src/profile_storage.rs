//! Profile order, default role, and removal-recovery edges on a scripted disk.
//! A locked manifest keeps the old order and the old default role.
//! A duplicate order is rejected. A locked removal backup stays until it unlocks.
//! Missing recovery data blocks an empty profile from being created.
//! Real `CreateFile` locks stay C++.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

const ROOT: &str = "/data/profiles";

#[derive(Clone)]
struct Profile {
    id: String,
    name: String,
    title: String,
}

struct Disk {
    files: std::collections::BTreeMap<String, Vec<u8>>,
    dirs: BTreeSet<String>,
    locked: BTreeSet<String>,
    next_profile: u32,
    next_backup: u32,
}

pub struct ProfileStorage {
    disk: Rc<RefCell<Disk>>,
    profiles: Vec<Profile>,
    active: String,
    default_id: String,
    ready: bool,
    error: String,
}

impl Disk {
    fn new() -> Self {
        let mut dirs = BTreeSet::new();
        dirs.insert("/data".to_string());
        Self {
            files: std::collections::BTreeMap::new(),
            dirs,
            locked: BTreeSet::new(),
            next_profile: 0,
            next_backup: 0,
        }
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path)
    }

    fn read(&self, path: &str) -> Vec<u8> {
        self.files.get(path).cloned().unwrap_or_default()
    }

    fn mkdir(&mut self, path: &str) -> bool {
        if self.locked.contains(path) || self.files.contains_key(path) {
            return false;
        }
        if self.dirs.contains(path) {
            return true;
        }
        if let Some(parent) = parent(path) {
            if !self.dirs.contains(parent) {
                return false;
            }
        }
        self.dirs.insert(path.to_string());
        true
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> bool {
        if self.locked.contains(path) || self.dirs.contains(path) {
            return false;
        }
        match parent(path) {
            Some(dir) if self.dirs.contains(dir) => {
                self.files.insert(path.to_string(), bytes.to_vec());
                true
            }
            _ => false,
        }
    }

    fn blocked(&self, path: &str) -> bool {
        if self.locked.contains(path) {
            return true;
        }
        let prefix = format!("{path}/");
        self.locked.iter().any(|locked| locked.starts_with(&prefix))
    }

    fn rename(&mut self, from: &str, to: &str) -> bool {
        if from == to || self.blocked(from) || self.locked.contains(to) || self.exists(to) {
            return false;
        }
        let Some(dir) = parent(to) else {
            return false;
        };
        if !self.dirs.contains(dir) {
            return false;
        }
        if self.files.contains_key(from) {
            let bytes = self.files.remove(from).expect("file");
            self.files.insert(to.to_string(), bytes);
            return true;
        }
        if !self.dirs.contains(from) {
            return false;
        }
        let prefix = format!("{from}/");
        let files: Vec<String> = self
            .files
            .keys()
            .filter(|key| *key == from || key.starts_with(&prefix))
            .cloned()
            .collect();
        for key in files {
            let bytes = self.files.remove(&key).expect("file");
            let next = if key == from {
                to.to_string()
            } else {
                format!("{to}{}", &key[from.len()..])
            };
            self.files.insert(next, bytes);
        }
        let dirs: Vec<String> = self
            .dirs
            .iter()
            .filter(|key| *key == from || key.starts_with(&prefix))
            .cloned()
            .collect();
        for key in dirs {
            self.dirs.remove(&key);
            let next = if key == from {
                to.to_string()
            } else {
                format!("{to}{}", &key[from.len()..])
            };
            self.dirs.insert(next);
        }
        true
    }

    fn remove_tree(&mut self, path: &str) -> bool {
        if !self.exists(path) {
            return true;
        }
        if self.blocked(path) {
            return false;
        }
        let prefix = format!("{path}/");
        self.files
            .retain(|key, _| key != path && !key.starts_with(&prefix));
        self.dirs
            .retain(|key| key != path && !key.starts_with(&prefix));
        true
    }
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

fn sanitize(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "새 프로필".to_string()
    } else {
        trimmed.to_string()
    }
}

fn render_manifest(active: &str, default_id: &str, profiles: &[Profile]) -> Vec<u8> {
    let mut rows = String::new();
    for (index, profile) in profiles.iter().enumerate() {
        if index > 0 {
            rows.push(',');
        }
        rows.push_str(&format!(
            "{{\"id\":\"{}\",\"name\":\"{}\"}}",
            profile.id, profile.name
        ));
    }
    format!(
        "{{\"activeProfileId\":\"{active}\",\"defaultProfileId\":\"{default_id}\",\"profiles\":[{rows}]}}"
    )
    .into_bytes()
}

fn quoted<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!("\"{key}\":\"");
    let start = text.find(&marker)? + marker.len();
    let end = text[start..].find('"')? + start;
    Some(&text[start..end])
}

fn flag(text: &str, key: &str) -> Option<bool> {
    let marker = format!("\"{key}\":");
    let rest = &text[text.find(&marker)? + marker.len()..];
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn parse_manifest(bytes: &[u8]) -> Option<(String, String, Vec<Profile>)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let active = quoted(text, "activeProfileId")?.to_string();
    let default_id = quoted(text, "defaultProfileId")?.to_string();
    let mut profiles = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("{\"id\":\"") {
        rest = &rest[at + 7..];
        let id_end = rest.find('"')?;
        let id = rest[..id_end].to_string();
        rest = &rest[id_end..];
        let name = quoted(rest, "name")?.to_string();
        if id.is_empty() {
            return None;
        }
        profiles.push(Profile {
            id,
            name,
            title: String::new(),
        });
    }
    if profiles.is_empty() {
        return None;
    }
    Some((active, default_id, profiles))
}

impl ProfileStorage {
    pub fn new() -> Self {
        let mut catalog = Self::shared(Rc::new(RefCell::new(Disk::new())));
        catalog.initialize();
        catalog
    }

    #[cfg(test)]
    fn open(disk: Rc<RefCell<Disk>>) -> Self {
        let mut catalog = Self::shared(disk);
        catalog.initialize();
        catalog
    }

    fn shared(disk: Rc<RefCell<Disk>>) -> Self {
        Self {
            disk,
            profiles: Vec::new(),
            active: String::new(),
            default_id: String::new(),
            ready: false,
            error: String::new(),
        }
    }

    #[cfg(test)]
    fn share(&self) -> Rc<RefCell<Disk>> {
        self.disk.clone()
    }

    pub fn storage_ready(&self) -> bool {
        self.ready
    }

    pub fn active_id(&self) -> String {
        self.active.clone()
    }

    pub fn default_id(&self) -> String {
        self.default_id.clone()
    }

    pub fn error(&self) -> String {
        self.error.clone()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.profiles.iter().any(|profile| profile.id == id)
    }

    pub fn rows(&self) -> Vec<(String, String)> {
        self.profiles
            .iter()
            .map(|profile| (profile.id.clone(), profile.name.clone()))
            .collect()
    }

    pub fn title(&self, id: &str) -> String {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.title.clone())
            .unwrap_or_default()
    }

    pub fn run_without_target(&self, id: &str) -> bool {
        self.disk.borrow().read(&self.settings_path(id)) == b"run=1"
    }

    pub fn read(&self, path: &str) -> Vec<u8> {
        self.disk.borrow().read(path)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.disk.borrow().exists(path)
    }

    pub fn manifest_path(&self) -> String {
        format!("{ROOT}/manifest.json")
    }

    pub fn profile_dir(&self, id: &str) -> String {
        format!("{ROOT}/{id}")
    }

    pub fn project_path(&self, id: &str) -> String {
        format!("{}/project.json", self.profile_dir(id))
    }

    pub fn settings_path(&self, id: &str) -> String {
        format!("{}/profile-settings.json", self.profile_dir(id))
    }

    pub fn package_path(&self, id: &str) -> String {
        format!("{ROOT}/{id}.pipbong")
    }

    pub fn lock(&mut self, path: &str) {
        self.disk.borrow_mut().locked.insert(path.to_string());
    }

    pub fn unlock(&mut self, path: &str) {
        self.disk.borrow_mut().locked.remove(path);
    }

    pub fn initialize(&mut self) -> bool {
        self.ready = false;
        if !self.disk.borrow_mut().mkdir(ROOT) {
            return false;
        }
        if !self.recover_removals() {
            return false;
        }
        self.ready = true;
        if !self.load_manifest() {
            self.profiles.clear();
            self.profiles.push(Profile {
                id: "default".to_string(),
                name: "기본".to_string(),
                title: String::new(),
            });
            self.active = "default".to_string();
            self.default_id = "default".to_string();
        }
        self.ensure_default();
        if self.contains(&self.default_id) {
            self.active = self.default_id.clone();
        }
        let ids: Vec<String> = self
            .profiles
            .iter()
            .map(|profile| profile.id.clone())
            .collect();
        for id in ids {
            self.disk.borrow_mut().mkdir(&self.profile_dir(&id));
        }
        self.save_manifest()
    }

    pub fn add_profile(&mut self, name: &str) -> String {
        if !self.ready {
            return String::new();
        }
        let id = {
            let mut disk = self.disk.borrow_mut();
            disk.next_profile += 1;
            format!("p{}", disk.next_profile)
        };
        let directory = self.profile_dir(&id);
        let settings = self.settings_path(&id);
        if !self.disk.borrow_mut().mkdir(&directory) {
            return String::new();
        }
        if !self.disk.borrow_mut().write(&settings, b"run=0") {
            return String::new();
        }
        self.profiles.push(Profile {
            id: id.clone(),
            name: sanitize(name),
            title: String::new(),
        });
        if self.save_manifest() {
            id
        } else {
            self.profiles.pop();
            String::new()
        }
    }

    pub fn reorder_profiles(&mut self, ids: &[String]) -> bool {
        if !self.ready || ids.len() != self.profiles.len() {
            return false;
        }
        let mut seen = HashSet::new();
        let mut next = Vec::new();
        for id in ids {
            if !seen.insert(id.clone()) {
                return false;
            }
            let Some(profile) = self.profiles.iter().find(|profile| profile.id == *id) else {
                return false;
            };
            next.push(profile.clone());
        }
        let previous = self.profiles.clone();
        self.profiles = next;
        self.pin_default();
        if self.save_manifest() {
            true
        } else {
            self.profiles = previous;
            false
        }
    }

    pub fn set_default_profile(&mut self, id: &str) -> bool {
        if !self.ready || !self.contains(id) {
            return false;
        }
        if id == self.default_id {
            return true;
        }
        let mut profiles = self.profiles.clone();
        for profile in &mut profiles {
            if profile.id == id {
                profile.name = "기본".to_string();
                profile.title.clear();
            } else if profile.id == self.default_id && profile.name == "기본" {
                profile.name = "프로필".to_string();
            }
        }
        let Some(index) = profiles.iter().position(|profile| profile.id == id) else {
            return false;
        };
        let chosen = profiles.remove(index);
        profiles.insert(0, chosen);
        let manifest = render_manifest(&self.active, id, &profiles);
        let project = br#"{"features":[],"targetWindowTitle":""}"#;
        let project_path = self.project_path(id);
        let settings_path = self.settings_path(id);
        let manifest_path = self.manifest_path();
        let snapshot = [
            (project_path.clone(), self.disk.borrow().read(&project_path)),
            (
                settings_path.clone(),
                self.disk.borrow().read(&settings_path),
            ),
            (
                manifest_path.clone(),
                self.disk.borrow().read(&manifest_path),
            ),
        ];
        let project_existed = self.disk.borrow().exists(&project_path);
        let settings_existed = self.disk.borrow().exists(&settings_path);
        let manifest_existed = self.disk.borrow().exists(&manifest_path);
        let wrote_project = self.disk.borrow_mut().write(&project_path, project);
        let wrote_settings =
            wrote_project && self.disk.borrow_mut().write(&settings_path, b"run=1");
        let wrote = wrote_settings && self.disk.borrow_mut().write(&manifest_path, &manifest);
        if !wrote {
            let mut disk = self.disk.borrow_mut();
            for (path, bytes, existed) in [
                (&snapshot[0].0, &snapshot[0].1, project_existed),
                (&snapshot[1].0, &snapshot[1].1, settings_existed),
                (&snapshot[2].0, &snapshot[2].1, manifest_existed),
            ] {
                if existed {
                    disk.write(path, bytes);
                } else {
                    disk.files.remove(path);
                }
            }
            return false;
        }
        self.profiles = profiles;
        self.default_id = id.to_string();
        true
    }

    pub fn save_project(&mut self, id: &str, feature: &str) -> bool {
        let path = self.project_path(id);
        let directory = self.profile_dir(id);
        let bytes = format!(r#"{{"features":[{{"name":"{feature}"}}]}}"#);
        if !self.disk.borrow_mut().mkdir(&directory) {
            return false;
        }
        self.disk.borrow_mut().write(&path, bytes.as_bytes())
    }

    pub fn write_package(&mut self, id: &str, bytes: &[u8]) -> bool {
        let path = self.package_path(id);
        self.disk.borrow_mut().write(&path, bytes)
    }

    pub fn removal_dirs(&self) -> Vec<String> {
        self.disk
            .borrow()
            .dirs
            .iter()
            .filter(|path| {
                parent(path) == Some(ROOT) && file_name(path).starts_with(".profile-remove-")
            })
            .cloned()
            .collect()
    }

    pub fn remove_files(&mut self, id: &str, commit: impl FnOnce(&mut Self) -> bool) -> bool {
        self.error.clear();
        let workspace = self.profile_dir(id);
        let package = self.package_path(id);
        let backup = {
            let mut disk = self.disk.borrow_mut();
            disk.next_backup += 1;
            let backup = format!("{ROOT}/.profile-remove-{:06}", disk.next_backup);
            if !disk.mkdir(&backup) {
                return false;
            }
            backup
        };
        let journal = format!(
            "{{\"package\":\"{package}\",\"packageExisted\":{},\"workspace\":\"{workspace}\",\"workspaceExisted\":{}}}",
            self.exists(&package),
            self.exists(&workspace)
        );
        if !self
            .disk
            .borrow_mut()
            .write(&format!("{backup}/recovery.json"), journal.as_bytes())
        {
            return false;
        }
        let workspace_existed = self.exists(&workspace);
        let package_existed = self.exists(&package);
        let staged_workspace = format!("{backup}/workspace");
        let staged_package = format!("{backup}/profile.pipbong");
        if workspace_existed && !self.disk.borrow_mut().rename(&workspace, &staged_workspace) {
            return false;
        }
        if package_existed && !self.disk.borrow_mut().rename(&package, &staged_package) {
            return false;
        }
        if !commit(self) {
            if workspace_existed {
                self.disk.borrow_mut().rename(&staged_workspace, &workspace);
            }
            if package_existed {
                self.disk.borrow_mut().rename(&staged_package, &package);
            }
            return false;
        }
        if !self.discard_backup(&backup) {
            self.error = format!("backup {backup}");
        }
        true
    }

    pub fn make_missing_backup(&mut self, id: &str) -> bool {
        let workspace = self.profile_dir(id);
        let held = "/data/safety-held-workspace";
        if !self.disk.borrow_mut().rename(&workspace, held) {
            return false;
        }
        let backup = format!("{ROOT}/.profile-remove-missing");
        if !self.disk.borrow_mut().mkdir(&backup) {
            return false;
        }
        let package = self.package_path(id);
        let journal = format!(
            "{{\"package\":\"{package}\",\"packageExisted\":false,\"workspace\":\"{workspace}\",\"workspaceExisted\":true}}"
        );
        self.disk
            .borrow_mut()
            .write(&format!("{backup}/recovery.json"), journal.as_bytes())
    }

    fn discard_backup(&mut self, backup: &str) -> bool {
        let workspace = format!("{backup}/workspace");
        let package = format!("{backup}/profile.pipbong");
        let journal = format!("{backup}/recovery.json");
        let mut disk = self.disk.borrow_mut();
        if disk.exists(&workspace) && !disk.remove_tree(&workspace) {
            return false;
        }
        if disk.exists(&package) && !disk.remove_tree(&package) {
            return false;
        }
        if disk.exists(&journal) && !disk.remove_tree(&journal) {
            return false;
        }
        disk.remove_tree(backup)
    }

    fn recover_removals(&mut self) -> bool {
        let backups = self.removal_dirs();
        if backups.is_empty() {
            return true;
        }
        let manifest = self.disk.borrow().read(&self.manifest_path());
        let Some((_, default_id, profiles)) = parse_manifest(&manifest) else {
            return false;
        };
        let members: HashSet<String> = profiles.iter().map(|profile| profile.id.clone()).collect();
        if members.is_empty() || !members.contains(&default_id) {
            return false;
        }
        let mut complete = true;
        for backup in backups {
            let journal_path = format!("{backup}/recovery.json");
            let raw = self.disk.borrow().read(&journal_path);
            let text = std::str::from_utf8(&raw).unwrap_or("");
            let Some(workspace) = quoted(text, "workspace") else {
                complete = false;
                continue;
            };
            let Some(package) = quoted(text, "package") else {
                complete = false;
                continue;
            };
            let workspace_existed = flag(text, "workspaceExisted").unwrap_or(true);
            let package_existed = flag(text, "packageExisted").unwrap_or(false);
            let id = file_name(workspace);
            let valid = !id.is_empty()
                && !id.starts_with('.')
                && package == format!("{workspace}.pipbong")
                && parent(workspace) == Some(ROOT)
                && parent(package) == Some(ROOT);
            if !valid {
                complete = false;
                continue;
            }
            let mut restored = true;
            if members.contains(id) {
                let staged = [
                    format!("{backup}/profile.pipbong"),
                    format!("{backup}/workspace"),
                ];
                let original = [package.to_string(), workspace.to_string()];
                let needed = [package_existed, workspace_existed];
                for index in 0..2 {
                    let staged_exists = self.disk.borrow().exists(&staged[index]);
                    let original_exists = self.disk.borrow().exists(&original[index]);
                    if staged_exists {
                        if original_exists
                            || !self
                                .disk
                                .borrow_mut()
                                .rename(&staged[index], &original[index])
                        {
                            restored = false;
                        }
                    } else if needed[index] && !original_exists {
                        restored = false;
                    }
                }
            }
            if !restored {
                complete = false;
                continue;
            }
            let _ = self.discard_backup(&backup);
        }
        complete
    }

    fn load_manifest(&mut self) -> bool {
        let bytes = self.disk.borrow().read(&self.manifest_path());
        let Some((active, default_id, mut profiles)) = parse_manifest(&bytes) else {
            return false;
        };
        for profile in &mut profiles {
            let project = self.disk.borrow().read(&self.project_path(&profile.id));
            profile.title = project_title(&project);
        }
        self.profiles = profiles;
        self.active = if self.contains(&active) {
            active
        } else {
            self.profiles[0].id.clone()
        };
        self.default_id = if self.contains(&default_id) {
            default_id
        } else {
            self.profiles[0].id.clone()
        };
        self.pin_default();
        true
    }

    fn ensure_default(&mut self) {
        let id = self.default_id.clone();
        if !self.contains(&id) {
            return;
        }
        for profile in &mut self.profiles {
            if profile.id == id {
                profile.name = "기본".to_string();
                profile.title.clear();
            }
        }
        let project = self.project_path(&id);
        let settings = self.settings_path(&id);
        self.disk.borrow_mut().mkdir(&self.profile_dir(&id));
        self.disk
            .borrow_mut()
            .write(&project, br#"{"features":[],"targetWindowTitle":""}"#);
        self.disk.borrow_mut().write(&settings, b"run=1");
    }

    fn pin_default(&mut self) {
        let Some(index) = self
            .profiles
            .iter()
            .position(|profile| profile.id == self.default_id)
        else {
            return;
        };
        if index == 0 {
            return;
        }
        let profile = self.profiles.remove(index);
        self.profiles.insert(0, profile);
    }

    fn save_manifest(&mut self) -> bool {
        let bytes = render_manifest(&self.active, &self.default_id, &self.profiles);
        self.disk.borrow_mut().write(&self.manifest_path(), &bytes)
    }

    pub fn drop_manifest_id(&mut self, id: &str) -> bool {
        let bytes = self.disk.borrow().read(&self.manifest_path());
        let Some((active, default_id, mut profiles)) = parse_manifest(&bytes) else {
            return false;
        };
        let before = profiles.len();
        profiles.retain(|profile| profile.id != id);
        if profiles.len() == before
            || profiles.is_empty()
            || !profiles.iter().any(|profile| profile.id == default_id)
        {
            return false;
        }
        let rendered = render_manifest(&active, &default_id, &profiles);
        self.disk
            .borrow_mut()
            .write(&self.manifest_path(), &rendered)
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, name)| name).unwrap_or(path)
}

fn project_title(bytes: &[u8]) -> String {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return String::new();
    };
    quoted(text, "targetWindowTitle").unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(label: &str) -> bool {
        eprintln!("Profile storage edges FAILED: {label}");
        false
    }

    fn state(catalog: &ProfileStorage) -> Vec<String> {
        let mut out = vec![catalog.active_id(), catalog.default_id()];
        for (id, name) in catalog.rows() {
            out.push(id);
            out.push(name);
        }
        out
    }

    fn legacy(promote: bool, duplicate: bool) -> bool {
        let mut manager = ProfileStorage::new();
        if !manager.storage_ready() {
            return fail("initialize");
        }
        let original = manager.active_id();
        let one = manager.add_profile("one");
        let two = manager.add_profile("two");
        if one.is_empty() || two.is_empty() {
            return fail("add");
        }
        let manifest = manager.manifest_path();
        let before = manager.read(&manifest);
        let memory = state(&manager);
        let project = manager.read(&manager.project_path(&one));
        let settings = manager.read(&manager.settings_path(&one));
        if !duplicate {
            manager.lock(&manifest);
        }
        let saved = if promote {
            manager.set_default_profile(&one)
        } else if duplicate {
            manager.reorder_profiles(&[original.clone(), one.clone(), one.clone()])
        } else {
            manager.reorder_profiles(&[two.clone(), one.clone(), original.clone()])
        };
        if !duplicate {
            manager.unlock(&manifest);
        }
        let preserved = !saved
            && manager.read(&manifest) == before
            && state(&manager) == memory
            && manager.read(&manager.project_path(&one)) == project
            && manager.read(&manager.settings_path(&one)) == settings;
        if !preserved || duplicate {
            return preserved;
        }
        let retry = if promote {
            manager.set_default_profile(&one)
        } else {
            manager.reorder_profiles(&[two.clone(), one.clone(), original.clone()])
        };
        if !retry || manager.active_id() != original {
            return fail("retry");
        }
        if promote {
            let committed = manager.read(&manifest);
            if manager.default_id() != one
                || manager.rows()[0].0 != one
                || !manager.run_without_target(&one)
                || !manager.title(&one).is_empty()
                || !manager.set_default_profile(&one)
                || manager.read(&manifest) != committed
            {
                return fail("default role");
            }
        } else if manager.rows()[0].0 != original
            || manager.rows()[1].0 != two
            || manager.rows()[2].0 != one
        {
            return fail("order");
        }
        let reopened = ProfileStorage::open(manager.share());
        reopened.storage_ready()
            && reopened.default_id() == if promote { one } else { original }
            && reopened.rows().len() == 3
    }

    fn cleanup_lock() -> bool {
        let mut manager = ProfileStorage::new();
        let id = manager.add_profile("cleanup owner");
        if id.is_empty()
            || !manager.save_project(&id, "preserved")
            || !manager.write_package(&id, b"package data")
        {
            return fail("cleanup setup");
        }
        let removed = manager.remove_files(&id, |catalog| {
            let pending = catalog.removal_dirs();
            if pending.len() != 1 {
                return false;
            }
            let held = format!("{}/workspace/project.json", pending[0]);
            catalog.lock(&held);
            catalog.drop_manifest_id(&id)
        });
        let backup = manager
            .removal_dirs()
            .into_iter()
            .next()
            .unwrap_or_default();
        let journal = manager.exists(&format!("{backup}/recovery.json"));
        let restart = ProfileStorage::open(manager.share());
        let usable = restart.storage_ready() && !restart.contains(&id);
        let held = format!("{backup}/workspace/project.json");
        manager.unlock(&held);
        let retry = ProfileStorage::open(manager.share());
        let cleaned = retry.storage_ready()
            && !retry.contains(&id)
            && !retry.exists(&backup)
            && !retry.exists(&manager.profile_dir(&id));
        if !removed || !journal || !usable || !cleaned || manager.error().is_empty() {
            return fail("cleanup");
        }
        true
    }

    fn missing_workspace() -> bool {
        let mut manager = ProfileStorage::new();
        let id = manager.add_profile("missing recovery");
        if id.is_empty() || !manager.save_project(&id, "recoverable workflow") {
            return fail("missing setup");
        }
        let project_before = manager.read(&manager.project_path(&id));
        let manifest = manager.manifest_path();
        let before = manager.read(&manifest);
        if !manager.make_missing_backup(&id) {
            return fail("missing backup");
        }
        let mut restart = ProfileStorage::shared(manager.share());
        let initialized = restart.initialize();
        let backup = format!("{ROOT}/.profile-remove-missing");
        if initialized
            || restart.storage_ready()
            || restart.exists(&manager.profile_dir(&id))
            || manager.read(&manifest) != before
            || !manager.exists(&format!("{backup}/recovery.json"))
            || manager.read("/data/safety-held-workspace/project.json") != project_before
        {
            return fail("missing");
        }
        true
    }

    #[test]
    fn profile_storage_edges_match_scripted_probe() {
        let order = legacy(false, false);
        let role = legacy(true, false);
        let duplicate = legacy(false, true);
        let cleanup = cleanup_lock();
        let missing = missing_workspace();
        assert!(
            order && role && duplicate && cleanup && missing,
            "order={order} role={role} duplicate={duplicate} cleanup={cleanup} missing={missing}"
        );
    }
}
