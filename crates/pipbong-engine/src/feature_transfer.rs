//! Scripted feature copy, library save/import, and deletion.
//! Real file locks and the Wait engine stay in C++.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type Hook = Rc<dyn Fn()>;
type StopHook = Rc<dyn Fn(&str, &str)>;

#[derive(Clone)]
struct Template {
    path: String,
    label: String,
}

struct Feature {
    id: String,
    name: String,
    repeat: i32,
    group: String,
    templates: Vec<Template>,
}

struct Group {
    id: String,
    name: String,
}

struct Project {
    groups: Vec<Group>,
    features: Vec<Feature>,
}

struct Profile {
    directory: String,
}

struct Catalog {
    active: String,
    profiles: HashMap<String, Profile>,
}

struct Disk {
    files: HashMap<String, Vec<u8>>,
    locked: HashSet<String>,
}

struct Library {
    entries: Vec<String>,
    names: HashMap<String, String>,
    next: u64,
}

struct Shared {
    alive: Cell<bool>,
    busy: Cell<bool>,
    catalog: RefCell<Catalog>,
    disk: RefCell<Disk>,
    library: RefCell<Library>,
    next_feature: Cell<u64>,
    script_model: RefCell<Option<Rc<RefCell<Project>>>>,
    script_generation: Cell<u64>,
    script_directory: RefCell<String>,
    storage_ready: Cell<bool>,
    project_cb: RefCell<Rc<dyn Fn() -> Option<Rc<RefCell<Project>>>>>,
    directory_cb: RefCell<Rc<dyn Fn() -> String>>,
    generation_cb: RefCell<Rc<dyn Fn() -> u64>>,
    on_stop: RefCell<Option<StopHook>>,
    on_changed: RefCell<Option<Hook>>,
    on_saved: RefCell<Option<Hook>>,
    on_warning: RefCell<Option<Hook>>,
    on_library: RefCell<Option<Hook>>,
    #[cfg(test)]
    queries: Cell<i32>,
    #[cfg(test)]
    stopped: Cell<i32>,
    #[cfg(test)]
    changed: Cell<i32>,
    #[cfg(test)]
    saved: Cell<i32>,
    #[cfg(test)]
    warnings: Cell<i32>,
    #[cfg(test)]
    library_changed: Cell<i32>,
}

struct Op {
    shared: Rc<Shared>,
    entered: bool,
    ready: bool,
    model: Option<Rc<RefCell<Project>>>,
    generation: u64,
    directory: String,
    active_id: String,
}

struct Target {
    profile: String,
    path: String,
    directory: String,
    active: bool,
    model: Option<Rc<RefCell<Project>>>,
    original: Vec<u8>,
}

impl Drop for Op {
    fn drop(&mut self) {
        if self.entered {
            self.shared.busy.set(false);
        }
    }
}

impl Disk {
    fn read(&self, path: &str) -> Vec<u8> {
        self.files.get(path).cloned().unwrap_or_default()
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> bool {
        if self.locked.contains(path) {
            return false;
        }
        self.files.insert(path.to_string(), bytes.to_vec());
        true
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    fn remove_prefix(&mut self, dir: &str) {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        self.files.retain(|path, _| !path.starts_with(&prefix));
    }

    #[cfg(test)]
    fn dir_exists(&self, dir: &str) -> bool {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        self.files.keys().any(|path| path.starts_with(&prefix))
    }
}

impl Shared {
    fn call_project(&self) -> Option<Rc<RefCell<Project>>> {
        let callback = Rc::clone(&self.project_cb.borrow());
        #[cfg(test)]
        self.queries.set(self.queries.get() + 1);
        callback()
    }

    fn call_generation(&self) -> u64 {
        let callback = Rc::clone(&self.generation_cb.borrow());
        callback()
    }

    fn call_directory(&self) -> String {
        let callback = Rc::clone(&self.directory_cb.borrow());
        callback()
    }

    fn fire_stop(&self, profile: &str, feature: &str) {
        #[cfg(test)]
        self.stopped.set(self.stopped.get() + 1);
        let callback = self.on_stop.borrow().clone();
        if let Some(callback) = callback {
            callback(profile, feature);
        }
    }

    fn fire_changed(&self) {
        #[cfg(test)]
        self.changed.set(self.changed.get() + 1);
        let callback = self.on_changed.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    fn fire_saved(&self) {
        #[cfg(test)]
        self.saved.set(self.saved.get() + 1);
        let callback = self.on_saved.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    fn fire_warning(&self) {
        #[cfg(test)]
        self.warnings.set(self.warnings.get() + 1);
        let callback = self.on_warning.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    fn fire_library(&self) {
        #[cfg(test)]
        self.library_changed.set(self.library_changed.get() + 1);
        let callback = self.on_library.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }
}

fn same_model(left: &Option<Rc<RefCell<Project>>>, right: &Option<Rc<RefCell<Project>>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Rc::ptr_eq(left, right),
        _ => false,
    }
}

fn under_root(root: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = root.split('/').filter(|part| !part.is_empty()).collect();
    let root_len = parts.len();
    for part in relative.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if parts.len() <= root_len || parts.pop().is_none() {
                return None;
            }
            continue;
        }
        parts.push(part);
    }
    if parts.len() <= root_len {
        return None;
    }
    Some(format!("/{}", parts.join("/")))
}

fn encode(project: &Project) -> Vec<u8> {
    let mut text = String::from("P1\n");
    for group in &project.groups {
        text.push_str(&format!("G\t{}\t{}\n", group.id, group.name));
    }
    for feature in &project.features {
        text.push_str(&format!(
            "F\t{}\t{}\t{}\t{}\n",
            feature.id, feature.name, feature.repeat, feature.group
        ));
        for template in &feature.templates {
            text.push_str(&format!("T\t{}\t{}\n", template.path, template.label));
        }
    }
    text.into_bytes()
}

fn decode(bytes: &[u8]) -> Option<Project> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text == "P1" || text == "P1\n" {
        return Some(Project {
            groups: Vec::new(),
            features: Vec::new(),
        });
    }
    if !text.starts_with("P1\n") {
        return None;
    }
    let mut project = Project {
        groups: Vec::new(),
        features: Vec::new(),
    };
    for line in text.lines().skip(1) {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("G") => {
                let id = fields.next()?.to_string();
                let name = fields.next()?.to_string();
                project.groups.push(Group { id, name });
            }
            Some("F") => {
                let id = fields.next()?.to_string();
                let name = fields.next()?.to_string();
                let repeat = fields.next()?.parse().ok()?;
                let group = fields.next().unwrap_or("").to_string();
                project.features.push(Feature {
                    id,
                    name,
                    repeat,
                    group,
                    templates: Vec::new(),
                });
            }
            Some("T") => {
                let path = fields.next()?.to_string();
                let label = fields.next().unwrap_or("").to_string();
                project
                    .features
                    .last_mut()?
                    .templates
                    .push(Template { path, label });
            }
            _ => return None,
        }
    }
    Some(project)
}

fn signature(feature: &Feature) -> String {
    let mut text = format!(
        "{}|{}|{}|{}",
        feature.id, feature.name, feature.repeat, feature.group
    );
    for template in &feature.templates {
        text.push('|');
        text.push_str(&template.path);
        text.push('|');
        text.push_str(&template.label);
    }
    text
}

fn project_path(directory: &str) -> String {
    format!("{directory}/project.json")
}

impl Op {
    fn begin(shared: &Rc<Shared>) -> Option<Op> {
        if !shared.alive.get() || shared.busy.get() {
            return None;
        }
        shared.busy.set(true);
        let active_id = shared.catalog.borrow().active.clone();
        let mut op = Op {
            shared: Rc::clone(shared),
            entered: true,
            ready: false,
            model: None,
            generation: 0,
            directory: String::new(),
            active_id,
        };
        op.model = shared.call_project();
        if !shared.alive.get() {
            return Some(op);
        }
        op.generation = shared.call_generation();
        if !shared.alive.get() {
            return Some(op);
        }
        op.directory = shared.call_directory();
        if !shared.alive.get() {
            return Some(op);
        }
        op.ready = true;
        Some(op)
    }

    fn current(&self) -> bool {
        if !self.ready || !self.shared.alive.get() {
            return false;
        }
        let active = self.active_id.clone();
        let catalog_ok = {
            let catalog = self.shared.catalog.borrow();
            catalog.profiles.contains_key(&active) && catalog.active == active
        };
        if !catalog_ok {
            return false;
        }
        let now = self.shared.call_project();
        if !self.shared.alive.get() || !same_model(&now, &self.model) {
            return false;
        }
        let revision = self.shared.call_generation();
        if !self.shared.alive.get() || revision != self.generation {
            return false;
        }
        let root = self.shared.call_directory();
        let still = {
            let catalog = self.shared.catalog.borrow();
            catalog.profiles.contains_key(&active) && catalog.active == active
        };
        self.shared.alive.get() && root == self.directory && still
    }

    fn target(&self, profile: &str) -> Option<Target> {
        if !self.current() {
            return None;
        }
        let (directory, active) = {
            let catalog = self.shared.catalog.borrow();
            let found = catalog.profiles.get(profile)?;
            (found.directory.clone(), profile == self.active_id)
        };
        let path = project_path(&directory);
        let mut target = Target {
            profile: profile.to_string(),
            path,
            directory,
            active,
            model: None,
            original: Vec::new(),
        };
        if target.active {
            target.model = self.model.clone();
            target.directory = self.directory.clone();
            target.path = project_path(&target.directory);
        } else {
            target.original = self.shared.disk.borrow().read(&target.path);
            target.model = decode(&target.original).map(|project| Rc::new(RefCell::new(project)));
            if target.directory.is_empty() {
                target.model = None;
            }
        }
        Some(target)
    }

    fn current_target(&self, target: &Target) -> bool {
        if !self.current() || target.model.is_none() {
            return false;
        }
        let path_now = {
            let catalog = self.shared.catalog.borrow();
            match catalog.profiles.get(&target.profile) {
                Some(found) => project_path(&found.directory),
                None => return false,
            }
        };
        if path_now != target.path {
            return false;
        }
        if target.active {
            return same_model(&target.model, &self.model);
        }
        if target.original.is_empty() {
            return false;
        }
        self.shared.disk.borrow().read(&target.path) == target.original
    }

    fn insert(&self, target: &Target, mut feature: Feature, index: i32) -> bool {
        if !self.current_target(target) {
            return false;
        }
        let Some(model) = &target.model else {
            return false;
        };
        {
            let mut project = model.borrow_mut();
            if !feature.group.is_empty()
                && !project.groups.iter().any(|group| group.id == feature.group)
            {
                feature.group.clear();
            }
            let len = project.features.len() as i32;
            let at = if index < 0 { len } else { index.clamp(0, len) } as usize;
            project.features.insert(at, feature);
        }
        if !target.active {
            let bytes = encode(&model.borrow());
            if !self.shared.disk.borrow_mut().write(&target.path, &bytes) {
                return false;
            }
            self.shared
                .disk
                .borrow_mut()
                .files
                .remove(&format!("cache:{}", target.path));
        }
        true
    }

    fn publish(&self, target: &Target, active_publish: bool) {
        if !self.shared.alive.get() {
            return;
        }
        if target.active {
            if active_publish && self.current() {
                self.shared.fire_changed();
            }
            return;
        }
        let exists = self
            .shared
            .catalog
            .borrow()
            .profiles
            .contains_key(&target.profile);
        if exists {
            self.shared.fire_saved();
        }
    }

    fn warning(&self) {
        if self.shared.alive.get() {
            self.shared.fire_warning();
        }
    }
}

fn duplicate(shared: &Shared, feature: &Feature) -> Feature {
    let next = shared.next_feature.get() + 1;
    shared.next_feature.set(next);
    Feature {
        id: format!("f{next}"),
        name: feature.name.clone(),
        repeat: feature.repeat,
        group: feature.group.clone(),
        templates: feature
            .templates
            .iter()
            .map(|template| Template {
                path: template.path.clone(),
                label: template.label.clone(),
            })
            .collect(),
    }
}

fn same_bytes(disk: &Disk, left: &str, right: &str) -> bool {
    let left_exists = disk.exists(left);
    let right_exists = disk.exists(right);
    if !left_exists || !right_exists {
        return left_exists == right_exists;
    }
    disk.read(left) == disk.read(right)
}

fn remap_name(disk: &Disk, directory: &str, relative: &str) -> String {
    let slash = relative.rfind('/');
    let (dir, file) = match slash {
        Some(at) => (&relative[..=at], &relative[at + 1..]),
        None => ("", relative),
    };
    let (base, ext) = match file.rfind('.') {
        Some(at) => (&file[..at], &file[at..]),
        None => (file, ""),
    };
    let mut index = 1u32;
    loop {
        let name = if index == 1 {
            format!("{base}-copy{ext}")
        } else {
            format!("{base}-copy{index}{ext}")
        };
        let relative = format!("{dir}{name}");
        let Some(path) = under_root(directory, &relative) else {
            continue;
        };
        let meta = format!("{path}.capture.json");
        if !disk.exists(&path) && !disk.exists(&meta) {
            return relative;
        }
        index += 1;
    }
}

fn copy_templates(
    feature: &mut Feature,
    source_dir: &str,
    dest_dir: &str,
    disk: &RefCell<Disk>,
) -> Vec<String> {
    let mut missing = Vec::new();
    for template in &mut feature.templates {
        let Some(source) = under_root(source_dir, &template.path) else {
            missing.push(template.path.clone());
            continue;
        };
        let Some(mut destination) = under_root(dest_dir, &template.path) else {
            missing.push(template.path.clone());
            continue;
        };
        let source_meta = format!("{source}.capture.json");
        let mut dest_meta = format!("{destination}.capture.json");
        let identical = {
            let files = disk.borrow();
            files.exists(&source)
                && same_bytes(&files, &source, &destination)
                && same_bytes(&files, &source_meta, &dest_meta)
        };
        if identical {
            continue;
        }
        let occupied = {
            let files = disk.borrow();
            files.exists(&destination) || files.exists(&dest_meta)
        };
        if occupied {
            let relative = {
                let files = disk.borrow();
                remap_name(&files, dest_dir, &template.path)
            };
            let Some(moved) = under_root(dest_dir, &relative) else {
                missing.push(template.path.clone());
                continue;
            };
            destination = moved;
            dest_meta = format!("{destination}.capture.json");
            template.path = relative;
        }
        let image = disk.borrow().read(&source);
        if image.is_empty() && !disk.borrow().exists(&source) {
            missing.push(template.path.clone());
            continue;
        }
        if !disk.borrow_mut().write(&destination, &image) {
            missing.push(template.path.clone());
            continue;
        }
        let meta_exists = disk.borrow().exists(&source_meta);
        if meta_exists {
            let meta = disk.borrow().read(&source_meta);
            if !disk.borrow_mut().write(&dest_meta, &meta) {
                missing.push(template.path.clone());
            }
        }
    }
    missing
}

fn save_library(
    shared: &Shared,
    feature: &Feature,
    source_dir: &str,
    name: &str,
) -> Option<(String, Vec<String>)> {
    let mut library = shared.library.borrow_mut();
    library.next += 1;
    let id = format!("lib{}", library.next);
    let dir = format!("/data/featureLibrary/{id}");
    let mut missing = Vec::new();
    let mut stored = feature.templates.clone();
    drop(library);
    for template in &stored {
        let Some(source) = under_root(source_dir, &template.path) else {
            missing.push(template.path.clone());
            continue;
        };
        let Some(destination) = under_root(&dir, &template.path) else {
            missing.push(template.path.clone());
            continue;
        };
        if !shared.disk.borrow().exists(&source) {
            missing.push(template.path.clone());
            continue;
        }
        let bytes = shared.disk.borrow().read(&source);
        if !shared.disk.borrow_mut().write(&destination, &bytes) {
            missing.push(template.path.clone());
            continue;
        }
        let source_meta = format!("{source}.capture.json");
        if shared.disk.borrow().exists(&source_meta) {
            let meta = shared.disk.borrow().read(&source_meta);
            let dest_meta = format!("{destination}.capture.json");
            if !shared.disk.borrow_mut().write(&dest_meta, &meta) {
                missing.push(template.path.clone());
            }
        }
    }
    let mut copy = Feature {
        id: id.clone(),
        name: if name.is_empty() {
            feature.name.clone()
        } else {
            name.to_string()
        },
        repeat: feature.repeat,
        group: feature.group.clone(),
        templates: std::mem::take(&mut stored),
    };
    if copy.name.is_empty() {
        copy.name = feature.name.clone();
    }
    let bytes = encode(&Project {
        groups: Vec::new(),
        features: vec![Feature {
            id: id.clone(),
            name: copy.name.clone(),
            repeat: copy.repeat,
            group: copy.group.clone(),
            templates: copy.templates,
        }],
    });
    let path = format!("{dir}/feature.json");
    if !shared.disk.borrow_mut().write(&path, &bytes) {
        return None;
    }
    {
        let mut library = shared.library.borrow_mut();
        library.entries.push(id.clone());
        library.names.insert(id.clone(), copy.name.clone());
    }
    let _ = write_manifest(shared);
    Some((id, missing))
}

fn write_manifest(shared: &Shared) -> bool {
    let entries = shared.library.borrow().entries.clone();
    let mut text = String::from("order\n");
    for id in &entries {
        text.push_str(id);
        text.push('\n');
    }
    shared
        .disk
        .borrow_mut()
        .write("/data/featureLibrary/manifest.json", text.as_bytes())
}

fn load_entry(shared: &Shared, entry: &str) -> Option<Feature> {
    if !shared.library.borrow().entries.iter().any(|id| id == entry)
        && !shared
            .disk
            .borrow()
            .exists(&format!("/data/featureLibrary/{entry}/feature.json"))
    {
        return None;
    }
    let bytes = shared
        .disk
        .borrow()
        .read(&format!("/data/featureLibrary/{entry}/feature.json"));
    decode(&bytes)?.features.into_iter().next()
}

fn import_entry(shared: &Shared, entry: &str, dest_dir: &str) -> Option<(Feature, Vec<String>)> {
    let saved = load_entry(shared, entry)?;
    let name = saved.name.clone();
    let mut feature = duplicate(shared, &saved);
    feature.name = name;
    let source_dir = format!("/data/featureLibrary/{entry}");
    let missing = copy_templates(&mut feature, &source_dir, dest_dir, &shared.disk);
    Some((feature, missing))
}

/// Copies, saves, and deletes features without touching the screen.
pub struct FeatureTransfer {
    shared: Rc<Shared>,
    owner: bool,
}

impl Clone for FeatureTransfer {
    fn clone(&self) -> Self {
        Self {
            shared: Rc::clone(&self.shared),
            owner: false,
        }
    }
}

impl Drop for FeatureTransfer {
    fn drop(&mut self) {
        if self.owner {
            self.shared.alive.set(false);
            self.shared.busy.set(false);
        }
    }
}

impl FeatureTransfer {
    /// Forgets this controller. Later copies and deletes do nothing.
    pub fn retire(&self) {
        self.shared.alive.set(false);
        self.shared.busy.set(false);
    }

    /// Stops the matching run, then deletes that feature if it is still the same one.
    pub fn remove(&self, profile: &str, feature: &str) -> bool {
        self.remove_with(profile, feature)
    }

    /// Copies one feature into another profile.
    pub fn copy(&self, feature: &str, source: &str, target: &str, index: i32) -> bool {
        self.copy_with(feature, source, target, index, true, None)
    }

    /// Imports a library entry into a profile.
    pub fn import_library(&self, entry: &str, profile: &str, index: i32) -> bool {
        self.import_with(entry, profile, index, true, None)
    }

    /// Saves one feature into the library.
    pub fn save_library(&self, feature: &str, profile: &str, name: &str) -> bool {
        self.save_with(feature, profile, name, true)
    }

    /// Imports without telling the open profile about each row.
    pub fn import_quiet(&self, entry: &str, profile: &str, index: i32) -> Option<String> {
        let slot = Rc::new(RefCell::new(String::new()));
        if self.import_with(entry, profile, index, false, Some(Rc::clone(&slot))) {
            Some(slot.borrow().clone())
        } else {
            None
        }
    }

    /// Saves without refreshing the library list for each row.
    pub fn save_quiet(&self, feature: &str, profile: &str, name: &str) -> bool {
        self.save_with(feature, profile, name, false)
    }

    /// Copies without telling the open profile about each row.
    pub fn copy_quiet(
        &self,
        feature: &str,
        source: &str,
        target: &str,
        index: i32,
    ) -> Option<String> {
        let slot = Rc::new(RefCell::new(String::new()));
        if self.copy_with(
            feature,
            source,
            target,
            index,
            false,
            Some(Rc::clone(&slot)),
        ) {
            Some(slot.borrow().clone())
        } else {
            None
        }
    }

    /// Reports whether profile files can be written.
    pub fn storage_ready(&self) -> bool {
        self.shared.storage_ready.get()
    }

    /// Reports whether that profile is in the catalog.
    pub fn profile_exists(&self, id: &str) -> bool {
        self.shared.catalog.borrow().profiles.contains_key(id)
    }

    /// Returns the profile whose project is open.
    pub fn active_profile(&self) -> String {
        self.shared.catalog.borrow().active.clone()
    }

    /// Switches the open profile without replacing its project object.
    pub fn set_active_profile(&self, id: &str) -> bool {
        let mut catalog = self.shared.catalog.borrow_mut();
        if !catalog.profiles.contains_key(id) {
            return false;
        }
        catalog.active = id.to_string();
        true
    }

    /// Adds an empty profile. The first added id is `p1` when one profile already exists.
    pub fn add_profile(&self) -> String {
        let id = {
            let catalog = self.shared.catalog.borrow();
            format!("p{}", catalog.profiles.len())
        };
        let directory = format!("/data/profiles/{id}");
        self.shared.catalog.borrow_mut().profiles.insert(
            id.clone(),
            Profile {
                directory: directory.clone(),
            },
        );
        let _ = self
            .shared
            .disk
            .borrow_mut()
            .write(&format!("{directory}/project.json"), b"P1\n");
        id
    }

    /// Replaces the open project with named features `f1`, `f2`, ...
    pub fn reset_features(&self, names: &[&str]) {
        let features = names
            .iter()
            .enumerate()
            .map(|(index, name)| Feature {
                id: format!("f{}", index + 1),
                name: (*name).to_string(),
                repeat: 1,
                group: String::new(),
                templates: Vec::new(),
            })
            .collect();
        self.shared.next_feature.set(names.len() as u64);
        let project = Rc::new(RefCell::new(Project {
            groups: Vec::new(),
            features,
        }));
        let bytes = encode(&project.borrow());
        *self.shared.script_model.borrow_mut() = Some(project);
        let path = self.project_path(&self.active_profile());
        if !path.is_empty() {
            let _ = self.shared.disk.borrow_mut().write(&path, &bytes);
        }
    }

    /// Returns the address of the open project object.
    pub fn model_addr(&self) -> usize {
        self.shared
            .call_project()
            .map(|model| Rc::as_ptr(&model) as usize)
            .unwrap_or(0)
    }

    /// Returns one open-project feature id and name.
    pub fn active_feature_at(&self, index: usize) -> Option<(String, String)> {
        let model = self.shared.call_project()?;
        let project = model.borrow();
        project
            .features
            .get(index)
            .map(|feature| (feature.id.clone(), feature.name.clone()))
    }

    /// Counts features in the open project.
    pub fn active_feature_count(&self) -> usize {
        self.shared
            .call_project()
            .map(|model| model.borrow().features.len())
            .unwrap_or(0)
    }

    /// Looks up a feature name in the open profile, or in another profile file.
    pub fn feature_name(&self, profile: &str, id: &str) -> Option<String> {
        if profile == self.active_profile() {
            let model = self.shared.call_project()?;
            return model
                .borrow()
                .features
                .iter()
                .find(|feature| feature.id == id)
                .map(|feature| feature.name.clone());
        }
        let path = self.project_path(profile);
        let bytes = self.shared.disk.borrow().read(&path);
        decode(&bytes)?
            .features
            .into_iter()
            .find(|feature| feature.id == id)
            .map(|feature| feature.name)
    }

    /// Returns the project file path for a profile.
    pub fn project_path(&self, profile: &str) -> String {
        self.shared
            .catalog
            .borrow()
            .profiles
            .get(profile)
            .map(|profile| format!("{}/project.json", profile.directory))
            .unwrap_or_default()
    }

    /// Reads one scripted file.
    pub fn project_bytes(&self, path: &str) -> Vec<u8> {
        self.shared.disk.borrow().read(path)
    }

    /// Makes the next write of this path fail.
    pub fn lock_path(&self, path: &str) {
        self.shared
            .disk
            .borrow_mut()
            .locked
            .insert(path.to_string());
    }

    /// Allows writes to this path again.
    pub fn unlock_path(&self, path: &str) {
        self.shared.disk.borrow_mut().locked.remove(path);
    }

    /// Counts features stored in a profile file.
    pub fn stored_feature_count(&self, profile: &str) -> usize {
        self.stored_feature_ids(profile).len()
    }

    /// Returns feature ids stored in a profile file.
    pub fn stored_feature_ids(&self, profile: &str) -> Vec<String> {
        let path = self.project_path(profile);
        let bytes = self.shared.disk.borrow().read(&path);
        decode(&bytes)
            .map(|project| {
                project
                    .features
                    .into_iter()
                    .map(|feature| feature.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns library entry ids in saved order.
    pub fn library_ids(&self) -> Vec<String> {
        self.shared.library.borrow().entries.clone()
    }

    /// Returns the saved display name of a library entry.
    pub fn library_name(&self, id: &str) -> String {
        self.shared
            .library
            .borrow()
            .names
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// Writes a new library order only after the manifest write succeeds.
    pub fn reorder_library(&self, order: &[String]) -> bool {
        let mut text = String::from("order\n");
        for id in order {
            text.push_str(id);
            text.push('\n');
        }
        if !self
            .shared
            .disk
            .borrow_mut()
            .write("/data/featureLibrary/manifest.json", text.as_bytes())
        {
            return false;
        }
        self.shared.library.borrow_mut().entries = order.to_vec();
        true
    }

    /// Removes one library entry. A path that leaves the library folder is rejected.
    pub fn remove_library(&self, id: &str) -> bool {
        if id.is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
            return false;
        }
        let known = self
            .shared
            .library
            .borrow()
            .entries
            .iter()
            .any(|entry| entry == id);
        if !known {
            return false;
        }
        self.shared
            .disk
            .borrow_mut()
            .remove_prefix(&format!("/data/featureLibrary/{id}/"));
        {
            let mut library = self.shared.library.borrow_mut();
            library.entries.retain(|entry| entry != id);
            library.names.remove(id);
        }
        let _ = write_manifest(&self.shared);
        true
    }

    /// Opens one empty profile whose project object stays put when the active id changes.
    pub fn scripted_default() -> Self {
        let mut profiles = HashMap::new();
        profiles.insert(
            "default".to_string(),
            Profile {
                directory: "/data/profiles/default".to_string(),
            },
        );
        let project_cb: Rc<dyn Fn() -> Option<Rc<RefCell<Project>>>> = Rc::new(|| None);
        let directory_cb: Rc<dyn Fn() -> String> = Rc::new(String::new);
        let generation_cb: Rc<dyn Fn() -> u64> = Rc::new(|| 0);
        let shared = Rc::new(Shared {
            alive: Cell::new(true),
            busy: Cell::new(false),
            catalog: RefCell::new(Catalog {
                active: "default".to_string(),
                profiles,
            }),
            disk: RefCell::new(Disk {
                files: HashMap::new(),
                locked: HashSet::new(),
            }),
            library: RefCell::new(Library {
                entries: Vec::new(),
                names: HashMap::new(),
                next: 0,
            }),
            next_feature: Cell::new(0),
            script_model: RefCell::new(Some(Rc::new(RefCell::new(Project {
                groups: Vec::new(),
                features: Vec::new(),
            })))),
            script_generation: Cell::new(1),
            script_directory: RefCell::new("/data/profiles/default".to_string()),
            storage_ready: Cell::new(true),
            project_cb: RefCell::new(project_cb),
            directory_cb: RefCell::new(directory_cb),
            generation_cb: RefCell::new(generation_cb),
            on_stop: RefCell::new(None),
            on_changed: RefCell::new(None),
            on_saved: RefCell::new(None),
            on_warning: RefCell::new(None),
            on_library: RefCell::new(None),
            #[cfg(test)]
            queries: Cell::new(0),
            #[cfg(test)]
            stopped: Cell::new(0),
            #[cfg(test)]
            changed: Cell::new(0),
            #[cfg(test)]
            saved: Cell::new(0),
            #[cfg(test)]
            warnings: Cell::new(0),
            #[cfg(test)]
            library_changed: Cell::new(0),
        });
        let _ = shared
            .disk
            .borrow_mut()
            .write("/data/profiles/default/project.json", b"P1\n");
        let weak = Rc::downgrade(&shared);
        *shared.project_cb.borrow_mut() = Rc::new({
            let weak = weak.clone();
            move || {
                weak.upgrade()
                    .and_then(|shared| shared.script_model.borrow().clone())
            }
        });
        *shared.directory_cb.borrow_mut() = Rc::new({
            let weak = weak.clone();
            move || {
                weak.upgrade()
                    .map(|shared| shared.script_directory.borrow().clone())
                    .unwrap_or_default()
            }
        });
        *shared.generation_cb.borrow_mut() = Rc::new(move || {
            weak.upgrade()
                .map(|shared| shared.script_generation.get())
                .unwrap_or(0)
        });
        Self {
            shared,
            owner: true,
        }
    }

    #[cfg(test)]
    pub fn saved_count(&self) -> i32 {
        self.shared.saved.get()
    }

    fn remove_with(&self, profile: &str, feature: &str) -> bool {
        let profile = profile.to_string();
        let feature = feature.to_string();
        let Some(op) = Op::begin(&self.shared) else {
            return false;
        };
        if !op.current() {
            return false;
        }
        let Some(target) = op.target(&profile) else {
            return false;
        };
        if !op.current_target(&target) {
            return false;
        }
        let Some(model) = target.model.clone() else {
            return false;
        };
        let found = model
            .borrow()
            .features
            .iter()
            .any(|item| item.id == feature);
        if !found {
            return false;
        }
        let before = {
            let project = model.borrow();
            let item = project
                .features
                .iter()
                .find(|item| item.id == feature)
                .unwrap();
            signature(item)
        };
        op.shared.fire_stop(&profile, &feature);
        if !op.current_target(&target) {
            return false;
        }
        let index = {
            let project = model.borrow();
            project
                .features
                .iter()
                .position(|item| item.id == feature && signature(item) == before)
        };
        let Some(index) = index else { return false };
        model.borrow_mut().features.remove(index);
        if !target.active {
            let bytes = encode(&model.borrow());
            if !self.shared.disk.borrow_mut().write(&target.path, &bytes) {
                return false;
            }
            self.shared
                .disk
                .borrow_mut()
                .files
                .remove(&format!("cache:{}", target.path));
        }
        op.publish(&target, true);
        true
    }

    fn copy_with(
        &self,
        feature: &str,
        source: &str,
        target: &str,
        index: i32,
        publish: bool,
        output: Option<Rc<RefCell<String>>>,
    ) -> bool {
        let feature = feature.to_string();
        let source = source.to_string();
        let target_id = target.to_string();
        if feature.is_empty() || source == target_id {
            return false;
        }
        let Some(op) = Op::begin(&self.shared) else {
            return false;
        };
        if !op.current() {
            return false;
        }
        let known = {
            let catalog = self.shared.catalog.borrow();
            catalog.profiles.contains_key(&source) && catalog.profiles.contains_key(&target_id)
        };
        if !known {
            return false;
        }
        let Some(source_target) = op.target(&source) else {
            return false;
        };
        if !op.current_target(&source_target) {
            return false;
        }
        let Some(source_model) = source_target.model.clone() else {
            return false;
        };
        let original = {
            let project = source_model.borrow();
            let Some(found) = project.features.iter().find(|item| item.id == feature) else {
                return false;
            };
            duplicate(&self.shared, found)
        };
        let mut copied = original;
        let missing = copy_templates(
            &mut copied,
            &source_target.directory,
            {
                let catalog = self.shared.catalog.borrow();
                catalog
                    .profiles
                    .get(&target_id)
                    .map(|profile| profile.directory.clone())
                    .unwrap_or_default()
            }
            .as_str(),
            &self.shared.disk,
        );
        let Some(destination) = op.target(&target_id) else {
            return false;
        };
        if !op.current_target(&destination) {
            return false;
        }
        let id = copied.id.clone();
        if !op.insert(&destination, copied, index) {
            return false;
        }
        if let Some(slot) = output {
            *slot.borrow_mut() = id;
        }
        op.publish(&destination, publish);
        if !missing.is_empty() {
            op.warning();
        }
        true
    }

    fn import_with(
        &self,
        entry: &str,
        profile: &str,
        index: i32,
        publish: bool,
        output: Option<Rc<RefCell<String>>>,
    ) -> bool {
        let entry = entry.to_string();
        let profile = profile.to_string();
        if entry.is_empty() {
            return false;
        }
        let Some(op) = Op::begin(&self.shared) else {
            return false;
        };
        if !op.current() {
            return false;
        }
        let known = self
            .shared
            .library
            .borrow()
            .entries
            .iter()
            .any(|id| id == &entry);
        if !known {
            return false;
        }
        let Some(destination) = op.target(&profile) else {
            return false;
        };
        if !op.current_target(&destination) {
            return false;
        }
        let Some((feature, missing)) = import_entry(&self.shared, &entry, &destination.directory)
        else {
            return false;
        };
        let id = feature.id.clone();
        if !op.insert(&destination, feature, index) {
            return false;
        }
        if let Some(slot) = output {
            *slot.borrow_mut() = id;
        }
        op.publish(&destination, publish);
        if !missing.is_empty() {
            op.warning();
        }
        true
    }

    fn save_with(&self, feature: &str, profile: &str, name: &str, publish: bool) -> bool {
        let feature_id = feature.to_string();
        let profile = profile.to_string();
        let Some(op) = Op::begin(&self.shared) else {
            return false;
        };
        if !op.current() || profile != op.active_id || op.model.is_none() || op.directory.is_empty()
        {
            return false;
        }
        let Some(model) = op.model.clone() else {
            return false;
        };
        let snapshot = {
            let project = model.borrow();
            let Some(found) = project.features.iter().find(|item| item.id == feature_id) else {
                return false;
            };
            Feature {
                id: found.id.clone(),
                name: found.name.clone(),
                repeat: found.repeat,
                group: found.group.clone(),
                templates: found
                    .templates
                    .iter()
                    .map(|template| Template {
                        path: template.path.clone(),
                        label: template.label.clone(),
                    })
                    .collect(),
            }
        };
        let Some((_id, missing)) = save_library(&self.shared, &snapshot, &op.directory, name)
        else {
            return false;
        };
        if !missing.is_empty() {
            op.warning();
        }
        if op.shared.alive.get() && publish {
            op.shared.fire_library();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::rc::{Rc, Weak};

    struct Hold {
        model: RefCell<Option<Rc<RefCell<Project>>>>,
        generation: Cell<u64>,
        directory: RefCell<String>,
    }

    struct Fix {
        shared: Rc<Shared>,
        hold: Rc<Hold>,
        transfer: RefCell<Option<FeatureTransfer>>,
        output: RefCell<Rc<RefCell<String>>>,
        active_id: String,
        selected: String,
        tail: String,
    }

    fn fail(label: &str) {
        eprintln!("Transfer lifetime FAILED: {label}");
    }

    fn check(ok: bool, label: &str) -> bool {
        if !ok {
            fail(label);
        }
        ok
    }

    fn empty_project() -> Rc<RefCell<Project>> {
        Rc::new(RefCell::new(Project {
            groups: Vec::new(),
            features: Vec::new(),
        }))
    }

    fn feature(id: &str, name: &str) -> Feature {
        Feature {
            id: id.to_string(),
            name: name.to_string(),
            repeat: 1,
            group: String::new(),
            templates: Vec::new(),
        }
    }

    impl Fix {
        fn open() -> Self {
            let model = empty_project();
            model
                .borrow_mut()
                .features
                .push(feature("earlier", "earlier row"));
            model
                .borrow_mut()
                .features
                .push(feature("selected", "selected"));
            model.borrow_mut().features.push(feature("tail", "tail"));
            let hold = Rc::new(Hold {
                model: RefCell::new(Some(Rc::clone(&model))),
                generation: Cell::new(1),
                directory: RefCell::new("/data/profiles/default".to_string()),
            });
            let weak: Weak<Hold> = Rc::downgrade(&hold);
            let project_cb: Rc<dyn Fn() -> Option<Rc<RefCell<Project>>>> = Rc::new({
                let weak = weak.clone();
                move || weak.upgrade().and_then(|hold| hold.model.borrow().clone())
            });
            let directory_cb: Rc<dyn Fn() -> String> = Rc::new({
                let weak = weak.clone();
                move || {
                    weak.upgrade()
                        .map(|hold| hold.directory.borrow().clone())
                        .unwrap_or_default()
                }
            });
            let generation_cb: Rc<dyn Fn() -> u64> = Rc::new(move || {
                weak.upgrade()
                    .map(|hold| hold.generation.get())
                    .unwrap_or(0)
            });
            let mut profiles = HashMap::new();
            profiles.insert(
                "default".to_string(),
                Profile {
                    directory: "/data/profiles/default".to_string(),
                },
            );
            let shared = Rc::new(Shared {
                alive: Cell::new(true),
                busy: Cell::new(false),
                catalog: RefCell::new(Catalog {
                    active: "default".to_string(),
                    profiles,
                }),
                disk: RefCell::new(Disk {
                    files: HashMap::new(),
                    locked: HashSet::new(),
                }),
                library: RefCell::new(Library {
                    entries: Vec::new(),
                    names: HashMap::new(),
                    next: 0,
                }),
                next_feature: Cell::new(0),
                script_model: RefCell::new(None),
                script_generation: Cell::new(1),
                script_directory: RefCell::new(String::new()),
                storage_ready: Cell::new(true),
                project_cb: RefCell::new(project_cb),
                directory_cb: RefCell::new(directory_cb),
                generation_cb: RefCell::new(generation_cb),
                on_stop: RefCell::new(None),
                on_changed: RefCell::new(None),
                on_saved: RefCell::new(None),
                on_warning: RefCell::new(None),
                on_library: RefCell::new(None),
                queries: Cell::new(0),
                stopped: Cell::new(0),
                changed: Cell::new(0),
                saved: Cell::new(0),
                warnings: Cell::new(0),
                library_changed: Cell::new(0),
            });
            shared
                .disk
                .borrow_mut()
                .write("/data/profiles/default/project.json", b"P1\n");
            let transfer = FeatureTransfer {
                shared: Rc::clone(&shared),
                owner: true,
            };
            Self {
                shared,
                hold,
                transfer: RefCell::new(Some(transfer)),
                output: RefCell::new(Rc::new(RefCell::new("unchanged".to_string()))),
                active_id: "default".to_string(),
                selected: "selected".to_string(),
                tail: "tail".to_string(),
            }
        }

        fn handle(&self) -> FeatureTransfer {
            self.transfer.borrow().as_ref().unwrap().clone()
        }

        fn add_profile(&self, _name: &str, populated: bool) -> String {
            let id = format!("p{}", self.shared.catalog.borrow().profiles.len());
            let directory = format!("/data/profiles/{id}");
            self.shared.catalog.borrow_mut().profiles.insert(
                id.clone(),
                Profile {
                    directory: directory.clone(),
                },
            );
            let mut project = Project {
                groups: Vec::new(),
                features: Vec::new(),
            };
            if populated {
                project
                    .features
                    .push(feature(&self.selected, "inactive selected"));
            }
            self.shared
                .disk
                .borrow_mut()
                .write(&project_path(&directory), &encode(&project));
            id
        }

        fn missing_asset(&self) {
            let model = self.hold.model.borrow().clone().unwrap();
            let mut project = model.borrow_mut();
            let feature = project
                .features
                .iter_mut()
                .find(|item| item.id == self.selected)
                .unwrap();
            feature.templates.push(Template {
                path: "templates/missing.png".to_string(),
                label: String::new(),
            });
        }

        fn entry(&self) -> String {
            let model = self.hold.model.borrow().clone().unwrap();
            let snapshot = {
                let project = model.borrow();
                let found = project
                    .features
                    .iter()
                    .find(|item| item.id == self.selected)
                    .unwrap();
                Feature {
                    id: found.id.clone(),
                    name: found.name.clone(),
                    repeat: found.repeat,
                    group: found.group.clone(),
                    templates: found
                        .templates
                        .iter()
                        .map(|template| Template {
                            path: template.path.clone(),
                            label: template.label.clone(),
                        })
                        .collect(),
                }
            };
            let directory = self.hold.directory.borrow().clone();
            save_library(&self.shared, &snapshot, &directory, "entry")
                .unwrap()
                .0
        }

        fn retire(&self) {
            self.transfer.borrow().as_ref().unwrap().retire();
        }
    }

    fn lifetime() -> bool {
        {
            let fix = Fix::open();
            let active = fix.active_id.clone();
            let selected = fix.selected.clone();
            let model = fix.hold.model.borrow().clone().unwrap();
            *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |profile, id| {
                if profile == active && id == selected {
                    model.borrow_mut().features.remove(0);
                }
            }));
            let removed = fix.handle().remove(&fix.active_id, &fix.selected);
            let project = fix.hold.model.borrow().clone().unwrap();
            let gone = !project
                .borrow()
                .features
                .iter()
                .any(|item| item.id == "selected");
            let tail = project
                .borrow()
                .features
                .iter()
                .any(|item| item.id == "tail");
            if !check(removed && gone && tail, "stop callback reordered rows; delete must reacquire selected ID rather than erase old index") {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let old = Rc::downgrade(&fix.hold.model.borrow().clone().unwrap());
            let leased = Rc::new(Cell::new(false));
            let hold = Rc::clone(&fix.hold);
            let flag = Rc::clone(&leased);
            let old_during = old.clone();
            let selected = fix.selected.clone();
            *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |_, _| {
                let mut replacement = Project {
                    groups: Vec::new(),
                    features: Vec::new(),
                };
                replacement.features.push(feature(&selected, "replacement"));
                *hold.model.borrow_mut() = Some(Rc::new(RefCell::new(replacement)));
                hold.generation.set(hold.generation.get() + 1);
                flag.set(old_during.strong_count() >= 1);
            }));
            let removed = fix.handle().remove(&fix.active_id, &fix.selected);
            let current = fix.hold.model.borrow().clone().unwrap();
            let kept = current
                .borrow()
                .features
                .iter()
                .any(|item| item.id == "selected");
            if !check(
                !removed
                    && kept
                    && leased.get()
                    && old.strong_count() == 0
                    && fix.shared.changed.get() == 0,
                "replacement is not modified and retired source stays leased through callback",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let selected = fix.selected.clone();
            let model = fix.hold.model.borrow().clone().unwrap();
            *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |_, _| {
                if let Some(item) = model
                    .borrow_mut()
                    .features
                    .iter_mut()
                    .find(|item| item.id == selected)
                {
                    item.name = "edited".to_string();
                }
            }));
            let removed = fix.handle().remove(&fix.active_id, &fix.selected);
            let still = fix
                .hold
                .model
                .borrow()
                .clone()
                .unwrap()
                .borrow()
                .features
                .iter()
                .any(|item| item.id == "selected");
            if !check(
                !removed && still && fix.shared.changed.get() == 0,
                "same-model feature edit invalidates delete intent",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let slot = Rc::new(RefCell::new(Some(fix)));
            let leased = Rc::new(Cell::new(false));
            let (transfer, active, selected, old) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                let old = Rc::downgrade(&fix.hold.model.borrow().clone().unwrap());
                let seen = Rc::clone(&leased);
                let slot_cb = Rc::clone(&slot);
                let old_cb = old.clone();
                *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |_, _| {
                    slot_cb.borrow_mut().take();
                    seen.set(old_cb.strong_count() >= 1);
                }));
                (
                    fix.handle(),
                    fix.active_id.clone(),
                    fix.selected.clone(),
                    old,
                )
            };
            let removed = transfer.remove(&active, &selected);
            if !check(
                !removed && slot.borrow().is_none() && leased.get() && old.strong_count() == 0,
                "owner/controller/dependencies and referenced input strings may die during stop",
            ) {
                return false;
            }
        }
        for scenario in 0..2 {
            let fix = Fix::open();
            let other = fix.add_profile("other", true);
            let path = project_path(&format!("/data/profiles/{other}"));
            let directory = format!("/data/profiles/{other}");
            let expected = Rc::new(RefCell::new(Vec::new()));
            let profile = other.clone();
            let shared = Rc::clone(&fix.shared);
            let stored = Rc::clone(&expected);
            let path_cb = path.clone();
            let directory_cb = directory.clone();
            *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |stopped_profile, _| {
                if stopped_profile != profile {
                    return;
                }
                if scenario == 0 {
                    let replacement = empty_project();
                    replacement
                        .borrow_mut()
                        .features
                        .push(feature("kept", "new persisted document"));
                    let bytes = encode(&replacement.borrow());
                    shared.disk.borrow_mut().write(&path_cb, &bytes);
                    *stored.borrow_mut() = bytes;
                } else {
                    shared.catalog.borrow_mut().profiles.remove(&profile);
                    shared.disk.borrow_mut().remove_prefix(&directory_cb);
                }
            }));
            let removed = fix.handle().remove(&other, &fix.selected);
            let retained = if scenario == 0 {
                fix.shared.disk.borrow().read(&path) == *expected.borrow()
            } else {
                !fix.shared.disk.borrow().dir_exists(&directory)
                    && !fix.shared.disk.borrow().exists(&path)
            };
            if !check(!removed && fix.shared.saved.get() == 0 && retained, "inactive target replacement/deletion cannot be overwritten or resurrected after stop") {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let nested = Rc::new(Cell::new(true));
            let flag = Rc::clone(&nested);
            let transfer = fix.handle();
            let active = fix.active_id.clone();
            let tail = fix.tail.clone();
            *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |_, _| {
                flag.set(transfer.remove(&active, &tail));
            }));
            let removed = fix.handle().remove(&fix.active_id, &fix.selected);
            let tail_remains = fix
                .hold
                .model
                .borrow()
                .clone()
                .unwrap()
                .borrow()
                .features
                .iter()
                .any(|item| item.id == "tail");
            if !check(
                removed && !nested.get() && tail_remains && fix.shared.stopped.get() == 1,
                "nested operation cannot steal outer mutation ownership",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let entry = fix.entry();
            let other = fix.add_profile("other", false);
            fix.retire();
            let queries = fix.shared.queries.get();
            let active = fix.active_id.clone();
            let selected = fix.selected.clone();
            let rejected = !fix.handle().remove(&active, &selected)
                && !fix.handle().save_library(&selected, &active, "")
                && !fix.handle().import_library(&entry, &active, -1)
                && !fix.handle().copy(&selected, &active, &other, -1)
                && fix.shared.queries.get() == queries
                && fix.shared.stopped.get() == 0;
            if !check(
                rejected,
                "retired controller rejects every operation before host reads",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let slot = Rc::new(RefCell::new(Some(fix)));
            {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                fix.missing_asset();
                let slot_cb = Rc::clone(&slot);
                *fix.shared.on_warning.borrow_mut() = Some(Rc::new(move || {
                    if let Some(fix) = slot_cb.borrow_mut().as_mut() {
                        fix.transfer.take();
                    }
                }));
            }
            let (transfer, active, selected) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                (fix.handle(), fix.active_id.clone(), fix.selected.clone())
            };
            let saved_ok = transfer.save_library(&selected, &active, "");
            let (gone, entries, warnings, published) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                let gone = fix.transfer.borrow().is_none();
                let entries = fix.shared.library.borrow().entries.len();
                let warnings = fix.shared.warnings.get();
                let published = fix.shared.library_changed.get();
                (gone, entries, warnings, published)
            };
            if !check(
                saved_ok && gone && entries == 1 && warnings == 1 && published == 0,
                "committed library save survives warning deletion and suppresses later publication",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let slot = Rc::new(RefCell::new(Some(fix)));
            {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                fix.missing_asset();
                let slot_cb = Rc::clone(&slot);
                *fix.shared.on_library.borrow_mut() = Some(Rc::new(move || {
                    if let Some(fix) = slot_cb.borrow_mut().as_mut() {
                        fix.transfer.take();
                    }
                }));
            }
            let (transfer, active, selected) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                (fix.handle(), fix.active_id.clone(), fix.selected.clone())
            };
            let saved_ok = transfer.save_library(&selected, &active, "");
            let (gone, published) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                let gone = fix.transfer.borrow().is_none();
                let published = fix.shared.library_changed.get();
                (gone, published)
            };
            if !check(
                saved_ok && gone && published == 1,
                "copied publication callback can destroy controller after committed save",
            ) {
                return false;
            }
        }
        {
            let fix = Fix::open();
            let slot = Rc::new(RefCell::new(Some(fix)));
            let ready = Rc::new(Cell::new(false));
            let inserted = Rc::new(Cell::new(false));
            let (transfer, active, entry, output) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                fix.missing_asset();
                let entry = fix.entry();
                let ready_cb = Rc::clone(&ready);
                let inserted_cb = Rc::clone(&inserted);
                let slot_cb = Rc::clone(&slot);
                *fix.shared.on_changed.borrow_mut() = Some(Rc::new(move || {
                    let (text, present) = {
                        let guard = slot_cb.borrow();
                        let fix = guard.as_ref().unwrap();
                        let text = fix.output.borrow().borrow().clone();
                        let present = fix
                            .hold
                            .model
                            .borrow()
                            .as_ref()
                            .map(|model| model.borrow().features.iter().any(|item| item.id == text))
                            .unwrap_or(false);
                        (text, present)
                    };
                    ready_cb.set(text != "unchanged");
                    inserted_cb.set(present);
                    slot_cb.borrow_mut().take();
                }));
                let transfer = fix.handle();
                let active = fix.active_id.clone();
                let output = fix.output.borrow().clone();
                (transfer, active, entry, Some(output))
            };
            let committed = transfer.import_with(&entry, &active, -1, true, output);
            if !check(committed && slot.borrow().is_none() && ready.get() && inserted.get(), "import output is set before callback can destroy its owning string/model/controller") {
                return false;
            }
        }
        {
            let fix = Fix::open();
            fix.missing_asset();
            let other = fix.add_profile("other", false);
            let path = project_path(&format!("/data/profiles/{other}"));
            fix.shared
                .disk
                .borrow_mut()
                .write(&format!("cache:{path}"), b"P1\n");
            let holder = Rc::new(RefCell::new(Some(Rc::new(RefCell::new(
                "unchanged".to_string(),
            )))));
            let ready = Rc::new(Cell::new(false));
            let retired = Rc::new(Cell::new(false));
            let unique = Rc::new(Cell::new(false));
            let slot = Rc::new(RefCell::new(Some(fix)));
            {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                let slot_cb = Rc::clone(&slot);
                let holder_cb = Rc::clone(&holder);
                let path_cb = path.clone();
                let ready_cb = Rc::clone(&ready);
                let retired_cb = Rc::clone(&retired);
                let unique_cb = Rc::clone(&unique);
                *fix.shared.on_saved.borrow_mut() = Some(Rc::new(move || {
                    let text = holder_cb.borrow().as_ref().unwrap().borrow().clone();
                    let cache_missing = {
                        let guard = slot_cb.borrow();
                        let fix = guard.as_ref().unwrap();
                        let missing = !fix.shared.disk.borrow().exists(&format!("cache:{path_cb}"));
                        missing
                    };
                    ready_cb.set(text != "unchanged");
                    retired_cb.set(cache_missing);
                    let rc = holder_cb.borrow_mut().take().unwrap();
                    unique_cb.set(Rc::strong_count(&rc) == 1);
                    drop(rc);
                    if let Some(fix) = slot_cb.borrow_mut().as_mut() {
                        fix.transfer.take();
                    }
                }));
            }
            let output = holder.borrow().as_ref().cloned();
            let (transfer, active, selected) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                (fix.handle(), fix.active_id.clone(), fix.selected.clone())
            };
            let committed = transfer.copy_with(&selected, &active, &other, -1, true, output);
            let (gone, warnings, count) = {
                let guard = slot.borrow();
                let fix = guard.as_ref().unwrap();
                let count = decode(&fix.shared.disk.borrow().read(&path))
                    .map(|project| project.features.len())
                    .unwrap_or(0);
                let gone = fix.transfer.borrow().is_none();
                let warnings = fix.shared.warnings.get();
                (gone, warnings, count)
            };
            if !check(committed && gone && holder.borrow().is_none() && ready.get() && retired.get() && unique.get() && count == 1 && warnings == 0, "copy commits/invalidate cache/output before saved callback destroys controller/output; no later warning") {
                return false;
            }
        }
        shell()
    }

    fn shell() -> bool {
        let fix = Fix::open();
        let survivor = "survivor".to_string();
        fix.hold
            .model
            .borrow()
            .clone()
            .unwrap()
            .borrow_mut()
            .features
            .push(feature(&survivor, "transfer survivor"));
        let other = fix.add_profile("same feature ID elsewhere", true);
        let running = Cell::new(true);
        let should_stop = Rc::new(Cell::new(false));
        let stop_flag = Rc::clone(&should_stop);
        let active = fix.active_id.clone();
        let selected = fix.selected.clone();
        *fix.shared.on_stop.borrow_mut() = Some(Rc::new(move |profile, feature_id| {
            if profile == active && feature_id == selected {
                stop_flag.set(true);
            }
        }));
        let inactive_ok =
            fix.handle().remove(&other, &fix.selected) && !should_stop.get() && running.get();
        if !check(
            inactive_ok,
            "inactive same-ID deletion must not stop a different profile's real Wait engine",
        ) {
            return false;
        }
        let removed = fix.handle().remove(&fix.active_id, &fix.selected);
        let gone = !fix
            .hold
            .model
            .borrow()
            .clone()
            .unwrap()
            .borrow()
            .features
            .iter()
            .any(|item| item.id == "selected");
        if !check(
            removed && should_stop.get() && gone,
            "own-profile deletion stops its actual Wait engine and removes requested feature",
        ) {
            return false;
        }
        fix.shared.catalog.borrow_mut().profiles.remove(&other);
        fix.retire();
        check(
            !fix.handle().save_library(&survivor, &fix.active_id, ""),
            "successful shutdown retires real transfer controller even for a surviving feature",
        )
    }

    fn expect(ok: bool, label: &str) -> bool {
        if !ok {
            eprintln!("Feature transfer check failed: {label}");
        }
        ok
    }

    fn transfer() -> bool {
        let fix = Fix::open();
        let model = fix.hold.model.borrow().clone().unwrap();
        {
            let mut project = model.borrow_mut();
            project.groups.clear();
            project.features.clear();
            project.groups.push(Group {
                id: "g1".to_string(),
                name: "source group".to_string(),
            });
            project.features.push(Feature {
                id: "source".to_string(),
                name: "copy source".to_string(),
                repeat: 7,
                group: "g1".to_string(),
                templates: vec![Template {
                    path: "templates/same.png".to_string(),
                    label: "captured target".to_string(),
                }],
            });
        }
        let active_dir = "/data/profiles/default".to_string();
        {
            let bytes = encode(&model.borrow());
            let mut disk = fix.shared.disk.borrow_mut();
            disk.write(&project_path(&active_dir), &bytes);
            disk.write(&format!("{active_dir}/templates/same.png"), b"source image");
            disk.write(
                &format!("{active_dir}/templates/same.png.capture.json"),
                b"source metadata",
            );
        }
        let other = fix.add_profile("대상", false);
        let other_dir = format!("/data/profiles/{other}");
        let target_asset = format!("{other_dir}/templates/same.png");
        {
            let mut disk = fix.shared.disk.borrow_mut();
            disk.write(&target_asset, b"existing image");
            disk.write(
                &format!("{target_asset}.capture.json"),
                b"existing metadata",
            );
        }
        let active = fix.active_id.clone();
        if !expect(
            fix.handle().copy("source", &active, &other, -1),
            "copy to inactive profile",
        ) {
            return false;
        }
        let loaded = decode(&fix.shared.disk.borrow().read(&project_path(&other_dir)))
            .unwrap_or_else(|| Project {
                groups: Vec::new(),
                features: Vec::new(),
            });
        let copied_ok = loaded.features.len() == 1
            && loaded.features[0].id != "source"
            && loaded.features[0].group.is_empty()
            && loaded.features[0].repeat == 7;
        if !expect(
            copied_ok,
            "new identity, preserved options and valid target grouping",
        ) {
            return false;
        }
        let remapped = loaded.features[0]
            .templates
            .first()
            .map(|template| template.path.clone())
            .unwrap_or_default();
        let label = loaded.features[0]
            .templates
            .first()
            .map(|template| template.label.clone())
            .unwrap_or_default();
        let remapped_file = format!("{other_dir}/{remapped}");
        let collision = {
            let disk = fix.shared.disk.borrow();
            remapped != "templates/same.png"
                && disk.read(&target_asset) == b"existing image"
                && disk.read(&format!("{target_asset}.capture.json")) == b"existing metadata"
                && disk.read(&remapped_file) == b"source image"
                && disk.read(&format!("{remapped_file}.capture.json")) == b"source metadata"
                && label == "captured target"
        };
        if !expect(
            collision,
            "collision preserves old image/metadata and remaps label",
        ) {
            return false;
        }
        let cache_key = format!("cache:{}", project_path(&other_dir));
        fix.shared
            .disk
            .borrow_mut()
            .write(&cache_key, &encode(&loaded));
        if !expect(
            fix.handle().save_library("source", &active, "saved name"),
            "save library",
        ) {
            return false;
        }
        let entries = fix.shared.library.borrow().entries.clone();
        if entries.len() != 1 {
            return false;
        }
        let entry = entries[0].clone();
        let inserted = Rc::new(RefCell::new(String::new()));
        let imported =
            fix.handle()
                .import_with(&entry, &other, 0, true, Some(Rc::clone(&inserted)));
        let inserted_id = inserted.borrow().clone();
        let cache_gone = !fix.shared.disk.borrow().exists(&cache_key);
        if !expect(
            imported && !inserted_id.is_empty() && cache_gone,
            "library import invalidates inactive cache",
        ) {
            return false;
        }
        let reloaded = decode(&fix.shared.disk.borrow().read(&project_path(&other_dir)))
            .unwrap_or_else(|| Project {
                groups: Vec::new(),
                features: Vec::new(),
            });
        let preserved = reloaded.features.len() == 2
            && reloaded.features[0].name == "saved name"
            && fix.shared.disk.borrow().read(&target_asset) == b"existing image";
        if !expect(preserved, "library import also preserves existing asset") {
            return false;
        }
        if !expect(
            fix.handle().copy(&inserted_id, &other, &active, 0) && fix.shared.changed.get() == 1,
            "copy back to active model publishes once",
        ) {
            return false;
        }
        if !expect(
            fix.handle().import_with(&entry, &active, -1, false, None)
                && fix.shared.changed.get() == 1,
            "batch import defers UI publication",
        ) {
            return false;
        }
        let target_path = project_path(&other_dir);
        let original = fix.shared.disk.borrow().read(&target_path);
        fix.shared
            .disk
            .borrow_mut()
            .locked
            .insert(target_path.clone());
        let output = Rc::new(RefCell::new("unchanged".to_string()));
        let before_saved = fix.shared.saved.get();
        let refused = !fix
            .handle()
            .import_with(&entry, &other, -1, true, Some(Rc::clone(&output)));
        fix.shared.disk.borrow_mut().locked.remove(&target_path);
        let unchanged = *output.borrow() == "unchanged"
            && fix.shared.saved.get() == before_saved
            && fix.shared.disk.borrow().read(&target_path) == original;
        if !expect(
            refused && unchanged,
            "failed inactive save preserves file and output state",
        ) {
            return false;
        }
        let removed = fix.handle().remove(&active, "source");
        let source_gone = !model
            .borrow()
            .features
            .iter()
            .any(|item| item.id == "source");
        if !expect(
            removed && fix.shared.stopped.get() == 1 && source_gone,
            "remove active feature",
        ) {
            return false;
        }
        if !expect(
            fix.handle().remove(&other, &inserted_id) && fix.shared.saved.get() == 3,
            "remove inactive feature commits",
        ) {
            return false;
        }
        if !expect(
            !fix.handle().copy("source", &active, "../outside", -1)
                && !fix.handle().import_library("../outside", &active, -1)
                && fix.shared.warnings.get() == 0,
            "unknown profile/library identifiers rejected",
        ) {
            return false;
        }
        let entry_file = format!("/data/featureLibrary/{entry}/feature.json");
        let valid = fix.shared.disk.borrow().read(&entry_file);
        fix.shared
            .disk
            .borrow_mut()
            .write(&entry_file, b"{\"name\":false}");
        let rejected = load_entry(&fix.shared, &entry).is_none()
            && import_entry(&fix.shared, &entry, &active_dir).is_none();
        if !expect(
            rejected,
            "malformed typed library data rejected without throwing",
        ) {
            return false;
        }
        fix.shared.disk.borrow_mut().write(&entry_file, &valid);
        let mut escaped = feature("unsafe", "unsafe asset");
        escaped.templates.push(Template {
            path: "../escape.png".to_string(),
            label: String::new(),
        });
        let outside = "/data/profiles/escape.png";
        fix.shared.disk.borrow_mut().write(outside, b"preserved");
        let missing = copy_templates(&mut escaped, &active_dir, &other_dir, &fix.shared.disk);
        let preserved_outside = fix.shared.disk.borrow().read(outside) == b"preserved";
        expect(
            !missing.is_empty() && preserved_outside,
            "asset copy cannot escape profile roots",
        )
    }

    #[test]
    fn feature_transfer_matches_scripted_probe() {
        assert!(probe());
    }

    fn probe() -> bool {
        let life = lifetime();
        let moved = transfer();
        life && moved
    }
}
