use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use pipbong_model::{project_from_str, project_to_string, Block, LoadOptions, Project};

static SERIAL: AtomicU64 = AtomicU64::new(1);
static LOCKED_MANIFESTS: LazyLock<Mutex<HashSet<PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn next_serial() -> u64 {
    SERIAL.fetch_add(1, Ordering::Relaxed)
}

fn manifest_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn manifest_is_locked(path: &Path) -> bool {
    let key = manifest_key(path);
    LOCKED_MANIFESTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .contains(&key)
}

#[cfg(test)]
fn lock_manifest(path: &Path) {
    let key = manifest_key(path);
    LOCKED_MANIFESTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(key);
}

#[cfg(test)]
fn unlock_manifest(path: &Path) {
    let key = manifest_key(path);
    LOCKED_MANIFESTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&key);
}

struct ZipEntry {
    name: String,
    bytes: Vec<u8>,
    mode: u32,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn write_stored_zip(entries: &[ZipEntry]) -> Vec<u8> {
    let mut local = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let name = entry.name.as_bytes();
        let crc = crc32(&entry.bytes);
        let offset = local.len() as u32;
        push_u32(&mut local, 0x0403_4b50);
        push_u16(&mut local, 20);
        push_u16(&mut local, 0x0800);
        push_u16(&mut local, 0);
        push_u16(&mut local, 0);
        push_u16(&mut local, 0);
        push_u32(&mut local, crc);
        push_u32(&mut local, entry.bytes.len() as u32);
        push_u32(&mut local, entry.bytes.len() as u32);
        push_u16(&mut local, name.len() as u16);
        push_u16(&mut local, 0);
        local.extend_from_slice(name);
        local.extend_from_slice(&entry.bytes);

        push_u32(&mut central, 0x0201_4b50);
        push_u16(&mut central, 0x031e);
        push_u16(&mut central, 20);
        push_u16(&mut central, 0x0800);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, crc);
        push_u32(&mut central, entry.bytes.len() as u32);
        push_u32(&mut central, entry.bytes.len() as u32);
        push_u16(&mut central, name.len() as u16);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u16(&mut central, 0);
        push_u32(&mut central, entry.mode << 16);
        push_u32(&mut central, offset);
        central.extend_from_slice(name);
    }
    let mut out = local;
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    push_u32(&mut out, 0x0605_4b50);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, entries.len() as u16);
    push_u16(&mut out, entries.len() as u16);
    push_u32(&mut out, central_size);
    push_u32(&mut out, central_offset);
    push_u16(&mut out, 0);
    out
}

fn read_stored_zip(data: &[u8]) -> Option<Vec<ZipEntry>> {
    if data.len() < 22 || &data[..2] != b"PK" {
        return None;
    }
    let mut eocd = None;
    let start = data.len().saturating_sub(22 + 65_535);
    for index in (start..=data.len() - 22).rev() {
        if data[index..index + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(index);
            break;
        }
    }
    let eocd = eocd?;
    let count = read_u16(data, eocd + 10)? as usize;
    let central_size = read_u32(data, eocd + 12)? as usize;
    let central_offset = read_u32(data, eocd + 16)? as usize;
    if central_offset.saturating_add(central_size) > data.len() {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    let mut cursor = central_offset;
    for _ in 0..count {
        if read_u32(data, cursor)? != 0x0201_4b50 {
            return None;
        }
        let flags = read_u16(data, cursor + 8)?;
        let method = read_u16(data, cursor + 10)?;
        let crc = read_u32(data, cursor + 16)?;
        let size = read_u32(data, cursor + 20)? as usize;
        let name_len = read_u16(data, cursor + 28)? as usize;
        let extra_len = read_u16(data, cursor + 30)? as usize;
        let comment_len = read_u16(data, cursor + 32)? as usize;
        let mode = read_u32(data, cursor + 38)? >> 16;
        let local_offset = read_u32(data, cursor + 42)? as usize;
        let name_at = cursor + 46;
        let name_bytes = data.get(name_at..name_at + name_len)?;
        if flags & 0x0800 == 0 && name_bytes.iter().any(|byte| *byte >= 0x80) {
            return None;
        }
        let name = String::from_utf8(name_bytes.to_vec()).ok()?;
        cursor = name_at + name_len + extra_len + comment_len;
        if method != 0 || flags & 0x0008 != 0 {
            return None;
        }
        if read_u32(data, local_offset)? != 0x0403_4b50 {
            return None;
        }
        let local_name = read_u16(data, local_offset + 26)? as usize;
        let local_extra = read_u16(data, local_offset + 28)? as usize;
        let data_at = local_offset + 30 + local_name + local_extra;
        let bytes = data.get(data_at..data_at + size)?.to_vec();
        if crc32(&bytes) != crc {
            return None;
        }
        entries.push(ZipEntry { name, bytes, mode });
    }
    Some(entries)
}

fn is_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_abs_ref(text: &str) -> bool {
    let slash = text.replace('\\', "/");
    slash.starts_with('/') || is_drive(slash.split('/').next().unwrap_or(""))
}

fn logical(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut drive = String::new();
    let mut parts = Vec::new();
    let absolute = raw.starts_with('/');
    for (index, part) in raw.split('/').enumerate() {
        if part.is_empty() || part == "." {
            continue;
        }
        if index == 0 && is_drive(part) {
            drive = part.to_string();
            continue;
        }
        if part == ".." {
            parts.pop();
            continue;
        }
        parts.push(part);
    }
    if !drive.is_empty() {
        format!("{drive}/{}", parts.join("/"))
    } else if absolute {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

fn inside(root: &Path, path: &Path) -> bool {
    let base = logical(root);
    let abs = logical(path);
    let prefix = format!("{}/", base.trim_end_matches('/'));
    abs == base || abs.starts_with(&prefix)
}

fn device_component(component: &str) -> bool {
    let upper = component.to_ascii_uppercase();
    let head = upper.split('.').next().unwrap_or(upper.as_str());
    let rest_ok = !upper.contains('.') || upper.split_once('.').is_some();
    if !rest_ok {
        return false;
    }
    matches!(head, "CON" | "PRN" | "AUX" | "NUL")
        || (head.len() == 4
            && (head.starts_with("COM") || head.starts_with("LPT"))
            && head.as_bytes()[3].is_ascii_digit()
            && head.as_bytes()[3] != b'0')
}

fn name_is_safe(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.ends_with('.') || trimmed.ends_with(' ') {
        return false;
    }
    if is_abs_ref(trimmed) {
        return false;
    }
    let slash = trimmed.replace('\\', "/");
    if slash
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return false;
    }
    for component in slash.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || device_component(component)
        {
            return false;
        }
    }
    true
}

fn names_are_safe(entries: &[ZipEntry]) -> bool {
    let mut seen = HashSet::new();
    for entry in entries {
        if (entry.mode & 0o170000) == 0o120000 || !name_is_safe(&entry.name) {
            return false;
        }
        let key = entry.name.trim().replace('\\', "/").to_lowercase();
        if !seen.insert(key) {
            return false;
        }
    }
    true
}

fn unpack_stored_zip(data: &[u8], dest: &Path) -> bool {
    let Some(entries) = read_stored_zip(data) else {
        return false;
    };
    if !names_are_safe(&entries) {
        return false;
    }
    if fs::create_dir_all(dest).is_err() {
        return false;
    }
    for entry in &entries {
        let relative = entry.name.trim().replace('\\', "/");
        let target = dest.join(&relative);
        if !inside(dest, &target) {
            let _ = fs::remove_dir_all(dest);
            return false;
        }
        if let Some(parent) = target.parent() {
            if fs::create_dir_all(parent).is_err() {
                let _ = fs::remove_dir_all(dest);
                return false;
            }
        }
        if fs::write(&target, &entry.bytes).is_err() {
            let _ = fs::remove_dir_all(dest);
            return false;
        }
    }
    true
}

fn replace_bytes(dest: &Path, bytes: &[u8]) -> bool {
    let tmp = dest.with_extension(format!("writing-{}", next_serial()));
    let mut file = match fs::File::create(&tmp) {
        Ok(file) => file,
        Err(_) => return false,
    };
    if file.write_all(bytes).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    drop(file);
    if fs::rename(&tmp, dest).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn resolve_ref(root: &Path, text: &str) -> PathBuf {
    let slash = text.replace('\\', "/");
    if is_abs_ref(&slash) {
        PathBuf::from(slash)
    } else {
        root.join(slash)
    }
}

fn file_name_of(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
}

fn copy_sidecar(source: &Path, dest: &Path) -> bool {
    let sidecar = PathBuf::from(format!("{}.capture.json", source.to_string_lossy()));
    if !sidecar.is_file() {
        return true;
    }
    let target = PathBuf::from(format!("{}.capture.json", dest.to_string_lossy()));
    if let Some(parent) = target.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    fs::copy(&sidecar, &target).is_ok()
}

fn copy_tree(source: &Path, dest: &Path) -> bool {
    if fs::create_dir_all(dest).is_err() {
        return false;
    }
    let Ok(entries) = fs::read_dir(source) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        if name_text.ends_with(".history") {
            continue;
        }
        let target = dest.join(&name);
        if meta.is_dir() {
            if !copy_tree(&path, &target) {
                return false;
            }
        } else if meta.is_file() && fs::copy(&path, &target).is_err() {
            return false;
        }
    }
    true
}

fn zip_tree(source: &Path) -> Option<Vec<u8>> {
    let mut entries = Vec::new();
    if !collect_files(source, source, &mut entries) {
        return None;
    }
    Some(write_stored_zip(&entries))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<ZipEntry>) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut paths = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        if meta.is_dir() {
            if !collect_files(root, &path, out) {
                return false;
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .map(|item| item.to_string_lossy().to_string());
        if name
            .as_deref()
            .is_some_and(|text| text.ends_with(".history"))
        {
            continue;
        }
        let Ok(relative_path) = path.strip_prefix(root) else {
            return false;
        };
        let relative = relative_path.to_string_lossy().replace('\\', "/");
        let Ok(bytes) = fs::read(&path) else {
            return false;
        };
        out.push(ZipEntry {
            name: relative,
            bytes,
            mode: 0o100644,
        });
    }
    true
}

fn image_templates(project: &Project) -> Vec<String> {
    let mut found = Vec::new();
    for index in 0..project.feature_count() {
        let Some(feature) = project.feature_at(index) else {
            continue;
        };
        for block in &feature.workflow().blocks {
            let Block::ImageFind(find) = block else {
                continue;
            };
            for template in &find.templates {
                if !template.is_empty() {
                    found.push(template.clone());
                }
            }
        }
    }
    found
}

fn rewrite_templates(project: &mut Project, replacements: &HashMap<String, String>) {
    for index in 0..project.feature_count() {
        let Some(feature) = project.feature_at_mut(index) else {
            continue;
        };
        for block in &mut feature.workflow_mut().blocks {
            let Block::ImageFind(find) = block else {
                continue;
            };
            for template in &mut find.templates {
                if let Some(updated) = replacements.get(template) {
                    *template = updated.clone();
                }
            }
        }
    }
}

enum PackPlan {
    AsIs,
    Stage(HashMap<String, String>),
}

fn pack_plan(source: &Path, override_root: Option<&Path>) -> Result<PackPlan, ()> {
    let project_path = source.join("project.json");
    if !project_path.is_file() {
        return Ok(PackPlan::AsIs);
    }
    let text = fs::read_to_string(&project_path).map_err(|_| ())?;
    let project = match project_from_str(&text, LoadOptions::default()) {
        Ok(project) => project,
        Err(_) => return Ok(PackPlan::AsIs),
    };
    let declared = project.project_directory();
    let root = if let Some(override_root) = override_root {
        override_root.to_path_buf()
    } else if declared.is_empty() {
        source.to_path_buf()
    } else {
        resolve_ref(source, declared)
    };
    let source_key = logical(source);
    let root_key = logical(&root);
    let mut stage = false;
    let mut assigned: HashMap<String, String> = HashMap::new();
    let mut replacements: HashMap<String, String> = HashMap::new();
    let export_id = format!("{:08x}{:08x}", next_serial(), next_serial());
    let mut export_index = 0u32;
    for template in image_templates(&project) {
        let resolved = resolve_ref(&root, &template);
        if override_root.is_some() && (is_abs_ref(&template) || !inside(source, &resolved)) {
            return Err(());
        }
        if !resolved.is_file() {
            return Err(());
        }
        let outside = is_abs_ref(&template) || root_key != source_key || !inside(source, &resolved);
        if !outside {
            continue;
        }
        stage = true;
        let canonical = logical(&resolved);
        let relative = if let Some(existing) = assigned.get(&canonical) {
            existing.clone()
        } else {
            let file_name = file_name_of(&resolved).ok_or(())?;
            let relative = format!("templates/export-{export_id}/{export_index}/{file_name}");
            export_index += 1;
            assigned.insert(canonical, relative.clone());
            relative
        };
        replacements.insert(template, relative);
    }
    if stage {
        Ok(PackPlan::Stage(replacements))
    } else {
        Ok(PackPlan::AsIs)
    }
}

fn materialize_stage(source: &Path, replacements: &HashMap<String, String>) -> Option<PathBuf> {
    let stage = std::env::temp_dir().join(format!("pipbong-stage-{}", next_serial()));
    if !copy_tree(source, &stage) {
        let _ = fs::remove_dir_all(&stage);
        return None;
    }
    let text = fs::read_to_string(source.join("project.json")).ok()?;
    let mut project = project_from_str(&text, LoadOptions::default()).ok()?;
    let root = {
        let declared = project.project_directory().to_string();
        if declared.is_empty() {
            source.to_path_buf()
        } else {
            resolve_ref(source, &declared)
        }
    };
    let mut copied = HashSet::new();
    for (original, relative) in replacements {
        let resolved = resolve_ref(&root, original);
        if !copied.insert(relative.clone()) {
            continue;
        }
        let dest = stage.join(relative);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).ok()?;
        }
        fs::copy(&resolved, &dest).ok()?;
        if !copy_sidecar(&resolved, &dest) {
            let _ = fs::remove_dir_all(&stage);
            return None;
        }
    }
    project.set_project_directory("");
    rewrite_templates(&mut project, replacements);
    let saved = project_to_string(&project).ok()?;
    fs::write(stage.join("project.json"), saved).ok()?;
    Some(stage)
}

/// Packs a profile folder into a stored ZIP. External templates are copied in.
/// A missing template or an escaped path under an override root leaves `package` untouched.
pub fn pack_portable_archive(source: &Path, package: &Path) -> bool {
    pack_portable_root(source, package, None)
}

fn pack_portable_root(source: &Path, package: &Path, override_root: Option<&Path>) -> bool {
    let plan = match pack_plan(source, override_root) {
        Ok(plan) => plan,
        Err(()) => return false,
    };
    let stage = match plan {
        PackPlan::AsIs => None,
        PackPlan::Stage(replacements) => match materialize_stage(source, &replacements) {
            Some(stage) => Some(stage),
            None => return false,
        },
    };
    let tree = stage.as_deref().unwrap_or(source);
    let zipped = zip_tree(tree);
    if let Some(stage) = &stage {
        let _ = fs::remove_dir_all(stage);
    }
    let Some(bytes) = zipped else {
        return false;
    };
    if let Some(parent) = package.parent() {
        if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    replace_bytes(package, &bytes)
}

fn settings_are_object(workspace: &Path) -> bool {
    let path = workspace.join("profile-settings.json");
    if !path.exists() {
        return true;
    }
    match fs::read_to_string(&path) {
        Ok(text) => text.trim_start().starts_with('{'),
        Err(_) => false,
    }
}

fn remove_path(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = fs::remove_file(path);
    }
}

#[derive(Clone)]
struct StoredProfile {
    id: String,
    name: String,
}

/// A prepared import that is not registered until [`ProfileLibrary::commit`].
pub struct PreparedImport {
    pub ready: bool,
    pub directory: PathBuf,
    pub package: PathBuf,
    id: String,
    name: String,
    workspace: PathBuf,
    staged_package: PathBuf,
}

/// Result of registering a prepared profile.
pub struct CommitOutcome {
    pub ok: bool,
    pub error: String,
    pub id: String,
}

/// Scripted profile root used by the package import checks.
pub struct ProfileLibrary {
    root: PathBuf,
    active: String,
    default_id: String,
    next_id: u64,
    profiles: Vec<StoredProfile>,
}

impl ProfileLibrary {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            active: String::new(),
            default_id: String::new(),
            next_id: 0,
            profiles: Vec::new(),
        }
    }

    pub fn manifest_file(&self) -> PathBuf {
        self.root.join("manifest.txt")
    }

    pub fn active_id(&self) -> &str {
        &self.active
    }

    pub fn profile_count(&self) -> usize {
        self.profiles.len()
    }

    pub fn runtime_directory(&self) -> PathBuf {
        self.root.join(&self.active)
    }

    pub fn project_file(&self) -> PathBuf {
        self.runtime_directory().join("project.json")
    }

    pub fn initialize(&mut self) -> bool {
        if fs::create_dir_all(&self.root).is_err() {
            return false;
        }
        if self.manifest_file().is_file() {
            return self.load_manifest();
        }
        let id = self.allocate_id();
        let directory = self.root.join(&id);
        if fs::create_dir_all(&directory).is_err() {
            return false;
        }
        let mut project = Project::new();
        project.set_project_directory(logical(&directory));
        let Ok(text) = project_to_string(&project) else {
            return false;
        };
        if fs::write(directory.join("project.json"), text).is_err() {
            return false;
        }
        self.profiles.push(StoredProfile {
            id: id.clone(),
            name: "기본".to_string(),
        });
        self.active = id.clone();
        self.default_id = id;
        self.save_manifest()
    }

    pub fn set_active(&mut self, id: &str) -> bool {
        if !self.profiles.iter().any(|profile| profile.id == id) {
            return false;
        }
        if self.active == id {
            return true;
        }
        self.active = id.to_string();
        self.save_manifest()
    }

    pub fn export_tree(source: &Path, package: &Path) -> bool {
        pack_portable_archive(source, package)
    }

    pub fn prepare(&mut self, archive: &Path) -> PreparedImport {
        let empty = PreparedImport {
            ready: false,
            directory: PathBuf::new(),
            package: PathBuf::new(),
            id: String::new(),
            name: String::new(),
            workspace: PathBuf::new(),
            staged_package: PathBuf::new(),
        };
        if !self.root.is_dir() {
            return empty;
        }
        let Some(file_name) = archive
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
        else {
            return empty;
        };
        if !file_name.to_ascii_lowercase().ends_with(".pipbong") {
            return empty;
        }
        let id = self.allocate_id();
        if !id_is_usable(&id) {
            return empty;
        }
        let preferred = archive
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = sanitized_name(&preferred);
        let directory = self.root.join(&id);
        let package = self.root.join(format!("{id}.pipbong"));
        let mut prepared = PreparedImport {
            ready: false,
            directory: directory.clone(),
            package: package.clone(),
            id,
            name,
            workspace: std::env::temp_dir().join(format!("pipbong-import-{}", next_serial())),
            staged_package: std::env::temp_dir()
                .join(format!("pipbong-import-{}.pipbong", next_serial())),
        };
        if directory.exists() || package.exists() {
            return prepared;
        }
        let Ok(bytes) = fs::read(archive) else {
            return prepared;
        };
        if !unpack_stored_zip(&bytes, &prepared.workspace) {
            remove_path(&prepared.workspace);
            return prepared;
        }
        if !rebase_workspace(&prepared.workspace, &directory) {
            remove_path(&prepared.workspace);
            return prepared;
        }
        if !pack_portable_root(
            &prepared.workspace,
            &prepared.staged_package,
            Some(&prepared.workspace),
        ) {
            remove_path(&prepared.workspace);
            remove_path(&prepared.staged_package);
            return prepared;
        }
        prepared.ready = true;
        prepared
    }

    pub fn commit(&mut self, prepared: PreparedImport) -> CommitOutcome {
        let id = prepared.id.clone();
        if !prepared.ready || !id_is_usable(&prepared.id) {
            abandon(&prepared);
            return CommitOutcome {
                ok: false,
                error: "not ready".to_string(),
                id,
            };
        }
        if fs::rename(&prepared.workspace, &prepared.directory).is_err() {
            abandon(&prepared);
            return CommitOutcome {
                ok: false,
                error: "workspace move failed".to_string(),
                id,
            };
        }
        if fs::rename(&prepared.staged_package, &prepared.package).is_err() {
            remove_path(&prepared.directory);
            remove_path(&prepared.staged_package);
            return CommitOutcome {
                ok: false,
                error: "package move failed".to_string(),
                id,
            };
        }
        let previous_active = self.active.clone();
        self.profiles.push(StoredProfile {
            id: prepared.id.clone(),
            name: prepared.name.clone(),
        });
        self.active = prepared.id.clone();
        if self.save_manifest() {
            return CommitOutcome {
                ok: true,
                error: String::new(),
                id,
            };
        }
        self.profiles.pop();
        self.active = previous_active;
        remove_path(&prepared.directory);
        remove_path(&prepared.package);
        CommitOutcome {
            ok: false,
            error: "manifest locked".to_string(),
            id,
        }
    }

    pub fn import(&mut self, archive: &Path) -> Option<String> {
        let prepared = self.prepare(archive);
        if !prepared.ready {
            abandon(&prepared);
            return None;
        }
        let outcome = self.commit(prepared);
        if outcome.ok {
            Some(outcome.id)
        } else {
            None
        }
    }

    /// Copies only files that are missing. `project.json` is written last.
    pub fn ensure_workspace(&self) -> bool {
        let project_path = self.project_file();
        if project_path.is_file() {
            if let Ok(text) = fs::read_to_string(&project_path) {
                if project_from_str(&text, LoadOptions::default()).is_ok() {
                    return true;
                }
            }
        }
        let package = self.root.join(format!("{}.pipbong", self.active));
        let Ok(bytes) = fs::read(&package) else {
            return false;
        };
        let Some(entries) = read_stored_zip(&bytes) else {
            return false;
        };
        if !names_are_safe(&entries) {
            return false;
        }
        let directory = self.runtime_directory();
        if fs::create_dir_all(&directory).is_err() {
            return false;
        }
        let mut project_entry = None;
        for entry in &entries {
            let relative = entry.name.trim().replace('\\', "/");
            if relative == "project.json" {
                project_entry = Some(entry.bytes.clone());
                continue;
            }
            let target = directory.join(&relative);
            if target.exists() {
                continue;
            }
            if !inside(&directory, &target) {
                return false;
            }
            if let Some(parent) = target.parent() {
                if fs::create_dir_all(parent).is_err() {
                    return false;
                }
            }
            if fs::write(&target, &entry.bytes).is_err() {
                return false;
            }
        }
        if project_path.exists() {
            return true;
        }
        let Some(bytes) = project_entry else {
            return false;
        };
        fs::write(&project_path, bytes).is_ok()
    }

    fn allocate_id(&mut self) -> String {
        self.next_id += 1;
        format!("{:08x}-0000-4000-8000-{:012x}", 1, self.next_id)
    }

    fn load_manifest(&mut self) -> bool {
        let Ok(text) = fs::read_to_string(self.manifest_file()) else {
            return false;
        };
        let mut active = String::new();
        let mut default_id = String::new();
        let mut profiles = Vec::new();
        let mut highest = 0u64;
        for line in text.lines() {
            if line.is_empty() {
                continue;
            }
            let Some((kind, rest)) = line.split_once('\t') else {
                return false;
            };
            if kind == "active" {
                active = rest.to_string();
            } else if kind == "default" {
                default_id = rest.to_string();
            } else if kind == "profile" {
                let Some((id, name)) = rest.split_once('\t') else {
                    return false;
                };
                if let Some(serial) = id_serial(id) {
                    highest = highest.max(serial);
                }
                profiles.push(StoredProfile {
                    id: id.to_string(),
                    name: name.to_string(),
                });
            } else {
                return false;
            }
        }
        if profiles.is_empty() || !profiles.iter().any(|profile| profile.id == active) {
            return false;
        }
        self.profiles = profiles;
        self.active = active;
        self.default_id = default_id;
        self.next_id = highest;
        true
    }

    fn save_manifest(&self) -> bool {
        if manifest_is_locked(&self.manifest_file()) {
            return false;
        }
        let mut text = String::new();
        text.push_str("active\t");
        text.push_str(&self.active);
        text.push('\n');
        text.push_str("default\t");
        text.push_str(&self.default_id);
        text.push('\n');
        for profile in &self.profiles {
            text.push_str("profile\t");
            text.push_str(&profile.id);
            text.push('\t');
            text.push_str(&profile.name);
            text.push('\n');
        }
        replace_bytes(&self.manifest_file(), text.as_bytes())
    }
}

fn id_serial(id: &str) -> Option<u64> {
    let tail = id.rsplit('-').next()?;
    u64::from_str_radix(tail, 16).ok()
}

fn id_is_usable(id: &str) -> bool {
    !id.is_empty()
        && id != "00000000-0000-0000-0000-000000000000"
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

fn sanitized_name(preferred: &str) -> String {
    let trimmed = preferred.trim();
    if trimmed.is_empty() {
        "새 프로필".to_string()
    } else {
        trimmed.to_string()
    }
}

fn rebase_workspace(workspace: &Path, directory: &Path) -> bool {
    let project_path = workspace.join("project.json");
    let Ok(text) = fs::read_to_string(&project_path) else {
        return false;
    };
    let Ok(mut project) = project_from_str(&text, LoadOptions::default()) else {
        return false;
    };
    if !settings_are_object(workspace) {
        return false;
    }
    project.set_project_directory(logical(directory));
    let Ok(saved) = project_to_string(&project) else {
        return false;
    };
    fs::write(project_path, saved).is_ok()
}

fn abandon(prepared: &PreparedImport) {
    remove_path(&prepared.workspace);
    remove_path(&prepared.staged_package);
}

#[cfg(test)]
mod tests {
    use super::{
        lock_manifest, name_is_safe, unlock_manifest, write_stored_zip, ProfileLibrary, ZipEntry,
    };
    use pipbong_model::{project_from_str, Block, ImageFindBlock, LoadOptions, Project};
    use pipbong_vision::{read_first_bgr, write_solid_png};
    use std::fs;
    use std::path::{Path, PathBuf};

    fn fail(message: &str) -> ! {
        panic!("Package import FAILED: {message}");
    }

    fn check(condition: bool, message: &str) {
        if !condition {
            fail(message);
        }
    }

    fn scratch() -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("pipbong-package-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_png(path: &Path, blue: u8, green: u8, red: u8) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        write_solid_png(path, 8, 8, blue, green, red).unwrap();
    }

    fn save_project(dir: &Path, directory_field: &str, templates: &[String]) {
        fs::create_dir_all(dir).unwrap();
        let mut project = Project::new();
        project.set_project_directory(directory_field);
        let mut feature = pipbong_model::Feature::new("images");
        let mut find = ImageFindBlock::default();
        find.templates = templates.to_vec();
        feature.workflow_mut().blocks.push(Block::ImageFind(find));
        project.push_feature(feature);
        fs::write(dir.join("project.json"), project_from_saved(&project)).unwrap();
    }

    fn project_from_saved(project: &Project) -> String {
        pipbong_model::project_to_string(project).unwrap()
    }

    fn template_paths(project_text: &str) -> Vec<String> {
        let project = project_from_str(project_text, LoadOptions::default()).unwrap();
        let mut paths = Vec::new();
        for index in 0..project.feature_count() {
            let feature = project.feature_at(index).unwrap();
            for block in &feature.workflow().blocks {
                let Block::ImageFind(find) = block else {
                    continue;
                };
                paths.extend(find.templates.iter().cloned());
            }
        }
        paths
    }

    fn zip_project(path: &Path, project_text: &str) {
        let bytes = write_stored_zip(&[ZipEntry {
            name: "project.json".to_string(),
            bytes: project_text.as_bytes().to_vec(),
            mode: 0o100644,
        }]);
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn package_imports_match_the_scripted_archive_checks() {
        let _ = ImageFindBlock::default();
        check(name_is_safe("templates/ok.png"), "a normal name is safe");
        let data = scratch();
        let profiles = data.join("profiles");
        let mut manager = ProfileLibrary::new(&profiles);
        check(manager.initialize(), "the first profile list opens");
        check(manager.profile_count() == 1, "one default profile");
        check(
            !manager.project_file_bytes().is_empty(),
            "the default project is stored",
        );

        let assets = data.join("assets");
        let relative = assets.join("templates").join("같은 이름.png");
        let absolute_dir = data.join("absolute");
        let absolute = absolute_dir.join("같은 이름.png");
        write_png(&relative, 90, 160, 30);
        write_png(&absolute, 120, 60, 190);
        fs::write(
            PathBuf::from(format!("{}.capture.json", relative.to_string_lossy())),
            "{\"origin\":\"relative\"}",
        )
        .unwrap();
        fs::write(
            PathBuf::from(format!("{}.capture.json", absolute.to_string_lossy())),
            "{\"origin\":\"absolute\"}",
        )
        .unwrap();
        let relative_bytes = fs::read(&relative).unwrap();
        let absolute_bytes = fs::read(&absolute).unwrap();
        let profile = data.join("profile");
        let collision = profile.join("templates").join("같은 이름.png");
        write_png(&collision, 1, 2, 3);
        let collision_bytes = fs::read(&collision).unwrap();
        save_project(
            &profile,
            &logical_text(&assets),
            &[
                "templates/같은 이름.png".to_string(),
                logical_text(&absolute),
                logical_text(&absolute),
            ],
        );
        let source_json = fs::read(profile.join("project.json")).unwrap();
        let package = data.join("external.pipbong");
        check(
            ProfileLibrary::export_tree(&profile, &package),
            "external templates pack",
        );
        check(
            fs::read(profile.join("project.json")).unwrap() == source_json,
            "packing leaves the source project untouched",
        );
        let packed = fs::read(&package).unwrap();
        let _ = fs::remove_dir_all(&assets);
        let _ = fs::remove_dir_all(&absolute_dir);
        let imported = manager
            .import(&package)
            .unwrap_or_else(|| fail("the external archive imports"));
        check(!imported.is_empty(), "the imported profile has an id");
        let imported_text = String::from_utf8(manager.project_file_bytes()).unwrap();
        let paths = template_paths(&imported_text);
        check(paths.len() == 3, "three template paths");
        check(
            paths[0] != paths[1] && paths[1] == paths[2],
            "the repeated file is shared",
        );
        for path in &paths {
            check(
                !super::is_abs_ref(path) && !path.contains(".."),
                "imported paths stay inside the profile",
            );
        }
        let runtime = manager.runtime_directory();
        let first = runtime.join(&paths[0]);
        let second = runtime.join(&paths[1]);
        check(
            fs::read(&first).unwrap() == relative_bytes,
            "the relative image is kept",
        );
        check(
            fs::read(&first).unwrap() != collision_bytes,
            "the colliding local image is not the export",
        );
        check(
            fs::read(&second).unwrap() == absolute_bytes,
            "the absolute image is kept",
        );
        check(
            fs::read(format!("{}.capture.json", first.to_string_lossy())).unwrap()
                == b"{\"origin\":\"relative\"}",
            "the relative sidecar travels",
        );
        check(
            fs::read(format!("{}.capture.json", second.to_string_lossy())).unwrap()
                == b"{\"origin\":\"absolute\"}",
            "the absolute sidecar travels",
        );
        check(
            read_first_bgr(&first).ok() == Some((90, 160, 30)),
            "the relative pixel is green",
        );
        check(
            read_first_bgr(&second).ok() == Some((120, 60, 190)),
            "the absolute pixel is the other color",
        );
        let again = fs::read(&package).unwrap();
        let source_again = fs::read(profile.join("project.json")).unwrap();
        check(
            !ProfileLibrary::export_tree(&profile, &package),
            "a missing external image does not replace the archive",
        );
        check(
            fs::read(&package).unwrap() == again,
            "the previous archive stays",
        );
        check(
            fs::read(profile.join("project.json")).unwrap() == source_again,
            "the failed pack leaves the source project",
        );
        check(
            packed == again,
            "the first archive was the one that imported",
        );

        let private_dir = data.join("private");
        let private_image = private_dir.join("private.png");
        write_png(&private_image, 20, 40, 60);
        let private_bytes = fs::read(&private_image).unwrap();
        let count_before = manager.profile_count();
        for (index, template) in [
            logical_text(&private_image),
            "../../../private.png".to_string(),
            r"..\..\..\private.png".to_string(),
        ]
        .into_iter()
        .enumerate()
        {
            let cache = data.join(format!("cache-{index}.pipbong"));
            let mut project = Project::new();
            project.set_project_directory(logical_text(&private_dir));
            let mut feature = pipbong_model::Feature::new("cache");
            let mut find = ImageFindBlock::default();
            find.templates = vec![template];
            feature.workflow_mut().blocks.push(Block::ImageFind(find));
            project.push_feature(feature);
            zip_project(&cache, &project_from_saved(&project));
            let prepared = manager.prepare(&cache);
            check(!prepared.ready, "an outside image is not imported");
            check(
                manager.profile_count() == count_before,
                "a refused import adds no profile",
            );
            check(
                fs::read(&private_image).unwrap() == private_bytes,
                "the private image is not rewritten",
            );
        }

        let korean_source = data.join("korean-source");
        let korean_image = korean_source.join("templates").join("한글 이미지.png");
        write_png(&korean_image, 130, 150, 80);
        save_project(
            &korean_source,
            &logical_text(&korean_source),
            &["templates/한글 이미지.png".to_string()],
        );
        fs::write(korean_source.join("profile-settings.json"), "{}").unwrap();
        fs::write(korean_source.join("memo.html"), "old memo").unwrap();
        let korean_archive = data.join("korean.pipbong");
        check(
            ProfileLibrary::export_tree(&korean_source, &korean_archive),
            "the korean profile packs",
        );
        let original_archive = fs::read(&korean_archive).unwrap();
        let _ = fs::remove_dir_all(&korean_source);
        let korean_id = manager
            .import(&korean_archive)
            .unwrap_or_else(|| fail("the korean archive imports"));
        check(
            manager.active_id() == korean_id,
            "the import becomes active",
        );
        let korean_project = manager.project_file_bytes();
        let korean_paths = template_paths(&String::from_utf8(korean_project.clone()).unwrap());
        let korean_runtime = manager.runtime_directory().join(&korean_paths[0]);
        check(
            read_first_bgr(&korean_runtime).ok() == Some((130, 150, 80)),
            "the korean image resolves from the profile folder",
        );
        let active = manager.active_id().to_string();
        let count = manager.profile_count();
        let manifest = fs::read(manager.manifest_file()).unwrap();
        let project_bytes = manager.project_file_bytes();
        check(
            !project_bytes.is_empty(),
            "the imported project is nonempty",
        );

        let empty = data.join("empty");
        fs::create_dir_all(&empty).unwrap();
        let empty_archive = data.join("empty.pipbong");
        check(
            ProfileLibrary::export_tree(&empty, &empty_archive),
            "an empty folder still packs",
        );
        check(
            manager.import(&empty_archive).is_none(),
            "a missing project is refused",
        );
        let broken = data.join("broken.pipbong");
        let broken_dir = data.join("broken-src");
        fs::create_dir_all(&broken_dir).unwrap();
        fs::write(broken_dir.join("project.json"), "{broken").unwrap();
        check(
            ProfileLibrary::export_tree(&broken_dir, &broken),
            "broken text packs as-is",
        );
        check(
            manager.import(&broken).is_none(),
            "broken text does not import",
        );
        let settings = data.join("settings.pipbong");
        let settings_dir = data.join("settings-src");
        save_project(&settings_dir, &logical_text(&settings_dir), &[]);
        fs::write(settings_dir.join("profile-settings.json"), "[1]").unwrap();
        check(
            ProfileLibrary::export_tree(&settings_dir, &settings),
            "a settings array still packs",
        );
        check(
            manager.import(&settings).is_none(),
            "a settings array is refused",
        );
        let corrupt = data.join("corrupt.pipbong");
        fs::write(&corrupt, b"not a ZIP").unwrap();
        check(
            manager.import(&corrupt).is_none(),
            "plain text is not an archive",
        );
        check(
            manager.active_id() == active,
            "a refused import keeps the active profile",
        );
        check(
            manager.profile_count() == count,
            "a refused import adds nothing",
        );
        check(
            fs::read(manager.manifest_file()).unwrap() == manifest,
            "a refused import keeps the manifest",
        );
        check(
            manager.project_file_bytes() == project_bytes,
            "a refused import keeps the project",
        );

        for (index, (name, bytes, mode)) in [
            ("../escaped.txt", b"no".to_vec(), 0o100644),
            ("/escaped.txt", b"no".to_vec(), 0o100644),
            ("C:/escaped.txt", b"no".to_vec(), 0o100644),
            ("file.txt:stream", b"no".to_vec(), 0o100644),
            ("templates/NUL.txt", b"no".to_vec(), 0o100644),
            ("trailing. ", b"no".to_vec(), 0o100644),
            ("nested/../escaped.txt", b"no".to_vec(), 0o100644),
        ]
        .into_iter()
        .enumerate()
        {
            let rejected = data.join(format!("rejected-{index}"));
            let archive = write_stored_zip(&[ZipEntry {
                name: name.to_string(),
                bytes,
                mode,
            }]);
            check(
                !super::unpack_stored_zip(&archive, &rejected),
                "an unsafe name is refused",
            );
            check(!rejected.exists(), "a refused archive creates no folder");
            check(
                !data.join("escaped.txt").exists(),
                "an unsafe name is not written",
            );
        }
        let alias = write_stored_zip(&[
            ZipEntry {
                name: "same.txt".to_string(),
                bytes: b"a".to_vec(),
                mode: 0o100644,
            },
            ZipEntry {
                name: "SAME.TXT".to_string(),
                bytes: b"b".to_vec(),
                mode: 0o100644,
            },
        ]);
        let alias_dest = data.join("alias");
        check(
            !super::unpack_stored_zip(&alias, &alias_dest),
            "case-aliased names are refused",
        );
        check(!alias_dest.exists(), "an alias creates no folder");
        let link = write_stored_zip(&[ZipEntry {
            name: "link".to_string(),
            bytes: b"../outside".to_vec(),
            mode: 0o120777,
        }]);
        let link_dest = data.join("link-dest");
        check(
            !super::unpack_stored_zip(&link, &link_dest),
            "a symlink entry is refused",
        );
        check(!link_dest.exists(), "a symlink creates no folder");

        let prepared = manager.prepare(&korean_archive);
        check(prepared.ready, "the korean archive prepares");
        let prepared_dir = prepared.directory.clone();
        let prepared_package = prepared.package.clone();
        let manifest_path = manager.manifest_file();
        lock_manifest(&manifest_path);
        let outcome = manager.commit(prepared);
        unlock_manifest(&manifest_path);
        check(
            !prepared_dir.exists(),
            "a failed commit leaves no profile folder",
        );
        check(
            !prepared_package.exists(),
            "a failed commit leaves no profile package",
        );
        check(!outcome.ok, "a locked manifest does not commit");
        check(!outcome.error.is_empty(), "the lock has an error");
        check(
            manager.active_id() == active,
            "the lock keeps the active profile",
        );
        check(manager.profile_count() == count, "the lock adds nothing");
        check(
            fs::read(&manifest_path).unwrap() == manifest,
            "the lock keeps the manifest bytes",
        );
        check(
            manager.project_file_bytes() == project_bytes,
            "the lock keeps the project bytes",
        );

        let korean_dir = profiles.join(&korean_id);
        let restored = korean_dir.join(&korean_paths[0]);
        fs::remove_file(korean_dir.join("project.json")).unwrap();
        fs::remove_file(&restored).unwrap();
        fs::write(korean_dir.join("memo.html"), "new local memo").unwrap();
        fs::write(korean_dir.join("profile-settings.json"), "{\"local\":true}").unwrap();
        fs::write(korean_dir.join("keep.txt"), "keep").unwrap();
        fs::write(
            profiles.join(format!("{korean_id}.pipbong")),
            &original_archive,
        )
        .unwrap();
        check(
            manager.ensure_workspace(),
            "missing files are filled from the package",
        );
        check(
            fs::read_to_string(korean_dir.join("memo.html")).unwrap() == "new local memo",
            "an existing memo stays",
        );
        check(
            fs::read_to_string(korean_dir.join("profile-settings.json")).unwrap()
                == "{\"local\":true}",
            "existing settings stay",
        );
        check(
            fs::read_to_string(korean_dir.join("keep.txt")).unwrap() == "keep",
            "an extra file stays",
        );
        check(
            read_first_bgr(&restored).ok() == Some((130, 150, 80)),
            "the missing image is restored",
        );
        let mut restarted = ProfileLibrary::new(&profiles);
        check(restarted.initialize(), "the list opens again");
        check(
            restarted.set_active(&korean_id),
            "the imported profile is selected",
        );
        let restarted_text = String::from_utf8(restarted.project_file_bytes()).unwrap();
        let restarted_path = template_paths(&restarted_text);
        let restarted_image = restarted.runtime_directory().join(&restarted_path[0]);
        check(
            read_first_bgr(&restarted_image).ok() == Some((130, 150, 80)),
            "a fresh list still resolves the restored image",
        );
        let _ = fs::remove_dir_all(&data);
    }

    fn logical_text(path: &Path) -> String {
        super::logical(path)
    }

    impl ProfileLibrary {
        fn project_file_bytes(&self) -> Vec<u8> {
            fs::read(self.project_file()).unwrap_or_default()
        }
    }
}
