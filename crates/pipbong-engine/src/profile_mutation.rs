//! Profile rename and removal with a scripted file lock.
//! A locked manifest keeps the previous name and the previous profile list.
//! A locked package rolls the staged workspace back. Real `CreateFile` locks stay C++.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
struct Profile {
    id: String,
    name: String,
}

struct Disk {
    files: BTreeMap<String, Vec<u8>>,
    dirs: BTreeSet<String>,
    locked: BTreeSet<String>,
    backups: u32,
}

struct Staged {
    backup: String,
    paths: [String; 2],
    staged: [String; 2],
    moved: [bool; 2],
    ready: bool,
}

impl Disk {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            dirs: BTreeSet::new(),
            locked: BTreeSet::new(),
            backups: 0,
        }
    }

    fn mkdir(&mut self, path: &str) -> bool {
        if self.locked.contains(path) || self.files.contains_key(path) {
            return false;
        }
        if let Some(parent) = parent(path) {
            if !self.dirs.contains(parent) {
                return false;
            }
        }
        self.dirs.insert(path.to_string());
        true
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path)
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).cloned()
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
        self.reprefix(from, to);
        true
    }

    fn reprefix(&mut self, from: &str, to: &str) {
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

    fn direct_child(root: &str, path: &str) -> bool {
        path != root && parent(path) == Some(root)
    }

    fn stage(&mut self, root: &str, workspace: &str, package: &str) -> Option<Staged> {
        if !Self::direct_child(root, workspace) || !Self::direct_child(root, package) {
            return None;
        }
        self.backups += 1;
        let backup = format!("{root}/.profile-remove-{:06}", self.backups);
        if !self.mkdir(&backup) {
            return None;
        }
        let record = format!(
            "{{\"workspace\":{workspace:?},\"package\":{package:?},\"workspaceExisted\":{},\"packageExisted\":{}}}",
            self.exists(workspace),
            self.exists(package)
        );
        let journal = format!("{backup}/recovery.json");
        if !self.write(&journal, record.as_bytes()) {
            let _ = self.remove_tree(&backup);
            return None;
        }
        let paths = [workspace.to_string(), package.to_string()];
        let staged = [
            format!("{backup}/workspace"),
            format!("{backup}/profile.pipbong"),
        ];
        let mut moved = [false, false];
        let mut ready = true;
        for index in 0..2 {
            if self.exists(&paths[index]) {
                moved[index] = self.rename(&paths[index], &staged[index]);
                ready = moved[index];
                if !ready {
                    break;
                }
            }
        }
        Some(Staged {
            backup,
            paths,
            staged,
            moved,
            ready,
        })
    }

    fn restore(&mut self, staged: &Staged) -> bool {
        let mut restored = true;
        for index in [1usize, 0] {
            if staged.moved[index] && !self.rename(&staged.staged[index], &staged.paths[index]) {
                restored = false;
            }
        }
        restored
    }

    fn discard_backup(&mut self, root: &str, backup: &str) -> bool {
        let Some(dir) = parent(backup) else {
            return false;
        };
        let Some(name) = backup.rsplit('/').next() else {
            return false;
        };
        if dir != root || !name.starts_with(".profile-remove-") || !self.dirs.contains(backup) {
            return false;
        }
        let prefix = format!("{backup}/");
        let allowed = ["workspace", "profile.pipbong", "recovery.json"];
        let names: Vec<String> = self
            .dirs
            .iter()
            .filter(|path| path.starts_with(&prefix))
            .chain(self.files.keys().filter(|path| path.starts_with(&prefix)))
            .filter_map(|path| path.strip_prefix(&prefix).map(str::to_string))
            .filter(|name| !name.contains('/'))
            .collect();
        if names.iter().any(|name| !allowed.contains(&name.as_str())) {
            return false;
        }
        let workspace = format!("{backup}/workspace");
        let package = format!("{backup}/profile.pipbong");
        let journal = format!("{backup}/recovery.json");
        if self.exists(&workspace) && !self.remove_tree(&workspace) {
            return false;
        }
        if self.files.contains_key(&package) && self.files.remove(&package).is_none() {
            return false;
        }
        if self.files.contains_key(&journal) {
            self.files.remove(&journal);
        }
        self.dirs.remove(backup);
        true
    }
}

fn parent(path: &str) -> Option<&str> {
    path.rfind('/').map(|index| &path[..index])
}

fn sanitize(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "새 프로필".to_string()
    } else {
        trimmed.to_string()
    }
}

/// In-memory profile list. Locks refuse a manifest write or a package rename.
pub struct ProfileStore {
    disk: Disk,
    root: String,
    profiles: Vec<Profile>,
    active: String,
    default_id: String,
    ready: bool,
    next_id: u32,
}

impl ProfileStore {
    pub fn new() -> Self {
        let mut disk = Disk::new();
        disk.dirs.insert("/data".to_string());
        Self {
            disk,
            root: "/data/profiles".to_string(),
            profiles: Vec::new(),
            active: String::new(),
            default_id: String::new(),
            ready: false,
            next_id: 1,
        }
    }

    pub fn initialize(&mut self) -> bool {
        if !self.disk.mkdir(&self.root) && !self.disk.dirs.contains(&self.root) {
            return false;
        }
        self.ready = true;
        if self.profiles.is_empty() {
            let profile = Profile {
                id: "default".to_string(),
                name: "기본".to_string(),
            };
            if !self.disk.mkdir(&self.profile_dir(&profile.id)) {
                self.ready = false;
                return false;
            }
            if !self.write_settings(&profile.id) {
                self.ready = false;
                return false;
            }
            self.profiles.push(profile);
            self.active = "default".to_string();
            self.default_id = "default".to_string();
        }
        self.save_manifest()
    }

    pub fn add_profile(&mut self, name: &str, activate: bool) -> String {
        if !self.ready {
            return String::new();
        }
        let id = format!("p{}", self.next_id);
        self.next_id += 1;
        let directory = self.profile_dir(&id);
        if !self.disk.mkdir(&directory) || !self.write_settings(&id) {
            let _ = self.disk.remove_tree(&directory);
            return String::new();
        }
        let previous = self.active.clone();
        self.profiles.push(Profile {
            id: id.clone(),
            name: sanitize(name),
        });
        if activate {
            self.active = id.clone();
        }
        if self.save_manifest() {
            return id;
        }
        self.profiles.pop();
        self.active = previous;
        let _ = self.disk.remove_tree(&directory);
        String::new()
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) -> bool {
        if !self.ready {
            return false;
        }
        let Some(index) = self.profiles.iter().position(|profile| profile.id == id) else {
            return false;
        };
        let previous = self.profiles[index].name.clone();
        self.profiles[index].name = if id == self.default_id {
            "기본".to_string()
        } else {
            sanitize(name)
        };
        if self.save_manifest() {
            return true;
        }
        self.profiles[index].name = previous;
        false
    }

    pub fn remove_profile(&mut self, id: &str) -> bool {
        if !self.ready || id == self.default_id || self.profiles.len() <= 1 || !self.contains(id) {
            return false;
        }
        let workspace = self.profile_dir(id);
        let package = self.package_path(id);
        let root = self.root.clone();
        let Some(staged) = self.disk.stage(&root, &workspace, &package) else {
            return false;
        };
        if !staged.ready {
            if self.disk.restore(&staged) {
                let _ = self.disk.discard_backup(&root, &staged.backup);
            }
            return false;
        }
        let previous = self.profiles.clone();
        let previous_active = self.active.clone();
        self.profiles.retain(|profile| profile.id != id);
        if self.active == id {
            self.active = self.profiles[0].id.clone();
        }
        if !self.save_manifest() {
            self.profiles = previous;
            self.active = previous_active;
            if self.disk.restore(&staged) {
                let _ = self.disk.discard_backup(&root, &staged.backup);
            }
            return false;
        }
        let _ = self.disk.discard_backup(&root, &staged.backup);
        true
    }

    pub fn active_id(&self) -> &str {
        &self.active
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.name.as_str())
    }

    pub fn contains(&self, id: &str) -> bool {
        self.profiles.iter().any(|profile| profile.id == id)
    }

    pub fn save_project(&mut self, id: &str, feature: &str) -> bool {
        if !self.contains(id) {
            return false;
        }
        let path = self.project_path(id);
        let bytes = format!("{{\"features\":[{{\"name\":{feature:?}}}]}}");
        self.disk.write(&path, bytes.as_bytes())
    }

    pub fn write_package(&mut self, id: &str, bytes: &[u8]) -> bool {
        if !self.contains(id) {
            return false;
        }
        let path = self.package_path(id);
        self.disk.write(&path, bytes)
    }

    pub fn lock(&mut self, path: &str) {
        self.disk.locked.insert(path.to_string());
    }

    pub fn unlock(&mut self, path: &str) {
        self.disk.locked.remove(path);
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.disk.read(path)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.disk.exists(path)
    }

    pub fn project_path(&self, id: &str) -> String {
        format!("{}/project.json", self.profile_dir(id))
    }

    pub fn package_path(&self, id: &str) -> String {
        format!("{}/{id}.pipbong", self.root)
    }

    pub fn profile_dir(&self, id: &str) -> String {
        format!("{}/{id}", self.root)
    }

    pub fn manifest_path(&self) -> String {
        format!("{}/manifest.json", self.root)
    }

    fn write_settings(&mut self, id: &str) -> bool {
        let path = format!("{}/profile-settings.json", self.profile_dir(id));
        self.disk.write(&path, b"{}")
    }

    fn save_manifest(&mut self) -> bool {
        if !self.ready {
            return false;
        }
        let mut body = String::from("{\n    \"version\": 1,\n");
        body.push_str(&format!("    \"activeProfileId\": {:?},\n", self.active));
        body.push_str(&format!(
            "    \"defaultProfileId\": {:?},\n",
            self.default_id
        ));
        body.push_str("    \"profiles\": [\n");
        for (index, profile) in self.profiles.iter().enumerate() {
            body.push_str(&format!(
                "        {{\"id\": {:?}, \"name\": {:?}}}",
                profile.id, profile.name
            ));
            if index + 1 != self.profiles.len() {
                body.push(',');
            }
            body.push('\n');
        }
        body.push_str("    ]\n}\n");
        self.disk.write(&self.manifest_path(), body.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::ProfileStore;

    fn fail(message: &str) -> bool {
        eprintln!("{message}");
        false
    }

    fn probe() -> bool {
        let mut store = ProfileStore::new();
        if !store.initialize() {
            return fail("Profile mutation FAILED: initialize");
        }
        let original = store.active_id().to_string();
        let first = store.add_profile("original name", true);
        let second = store.add_profile("second", false);
        if first.is_empty() || second.is_empty() || !store.save_project(&first, "preserved feature")
        {
            return fail("Profile mutation FAILED: setup");
        }
        if !store.write_package(&first, b"retained package bytes") {
            return fail("Profile mutation FAILED: setup");
        }
        let project = store.project_path(&first);
        let package = store.package_path(&first);
        let manifest = store.manifest_path();
        let project_before = store.read(&project);
        let package_before = store.read(&package);
        let before = store.read(&manifest);
        store.lock(&manifest);
        let rename_preserved = !store.rename_profile(&first, "must not stick")
            && store.name(&first) == Some("original name");
        let delete_preserved = !store.remove_profile(&first)
            && store.contains(&first)
            && store.active_id() == first
            && store.read(&project) == project_before
            && store.read(&package) == package_before
            && store.read(&manifest) == before;
        store.unlock(&manifest);
        if !rename_preserved || !delete_preserved {
            return fail(&format!(
                "Profile mutation FAILED: locked manifest rename-preserved={rename_preserved} delete-preserved={delete_preserved}"
            ));
        }
        store.lock(&package);
        let package_blocked = !store.remove_profile(&first)
            && store.contains(&first)
            && store.active_id() == first
            && store.read(&project) == project_before
            && store.read(&manifest) == before
            && store.read(&package) == package_before;
        store.unlock(&package);
        if !package_blocked {
            return fail("Profile mutation FAILED: locked package rollback");
        }
        if !store.rename_profile(&first, "saved name") || store.name(&first) != Some("saved name") {
            return fail("Profile mutation FAILED: unlocked rename/delete");
        }
        let directory = store.profile_dir(&first);
        if !store.remove_profile(&first)
            || store.contains(&first)
            || store.active_id() != original
            || store.exists(&directory)
            || store.exists(&package)
        {
            return fail("Profile mutation FAILED: unlocked rename/delete");
        }
        if store.remove_profile(&original) || store.remove_profile("../outside") {
            return fail("Profile mutation FAILED: default or outside removal");
        }
        true
    }

    #[test]
    fn profile_mutation_matches_scripted_probe() {
        assert!(probe());
    }
}
