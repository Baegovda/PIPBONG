//! Target-window binding commits, recorded without a Windows file lock.
//! A locked project or settings file is a flag. The editor keeps the previous
//! title when the settings file cannot be updated, and a failed rollback leaves
//! the newer title on disk until a later save repairs it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug)]
struct ProfileRecord {
    main_title: String,
    main_path: String,
    sub_title: String,
    sub_path: String,
    disk_title: String,
    disk_features: u32,
    project_locked: bool,
    settings_locked: bool,
}

impl ProfileRecord {
    fn new() -> Self {
        Self {
            main_title: String::new(),
            main_path: String::new(),
            sub_title: String::new(),
            sub_path: String::new(),
            disk_title: String::new(),
            disk_features: 0,
            project_locked: false,
            settings_locked: false,
        }
    }
}

#[derive(Clone, Debug)]
struct CatalogBody {
    default_id: String,
    active: String,
    profiles: HashMap<String, ProfileRecord>,
}

/// In-memory profile files. A second reader is a fresh manager looking at the same bytes.
#[derive(Clone)]
pub struct BindingCatalog {
    inner: Arc<Mutex<CatalogBody>>,
}

impl BindingCatalog {
    pub fn new() -> Self {
        let mut profiles = HashMap::new();
        profiles.insert("default".to_string(), ProfileRecord::new());
        Self {
            inner: Arc::new(Mutex::new(CatalogBody {
                default_id: "default".to_string(),
                active: "default".to_string(),
                profiles,
            })),
        }
    }

    pub fn add_profile(&self, id: &str) -> String {
        let mut body = lock(&self.inner);
        body.profiles
            .entry(id.to_string())
            .or_insert_with(ProfileRecord::new);
        id.to_string()
    }

    pub fn set_active(&self, id: &str) {
        lock(&self.inner).active = id.to_string();
    }

    pub fn active_id(&self) -> String {
        lock(&self.inner).active.clone()
    }

    pub fn set_project(&self, id: &str, title: &str, features: u32) {
        if let Some(profile) = lock(&self.inner).profiles.get_mut(id) {
            profile.disk_title = title.to_string();
            profile.disk_features = features;
        }
    }

    pub fn set_main(&self, id: &str, title: &str, path: &str) {
        if let Some(profile) = lock(&self.inner).profiles.get_mut(id) {
            profile.main_title = title.to_string();
            profile.main_path = path.to_string();
        }
    }

    pub fn set_sub(&self, id: &str, title: &str, path: &str) {
        if let Some(profile) = lock(&self.inner).profiles.get_mut(id) {
            profile.sub_title = title.to_string();
            profile.sub_path = path.to_string();
        }
    }

    pub fn lock_project(&self, id: &str, locked: bool) {
        if let Some(profile) = lock(&self.inner).profiles.get_mut(id) {
            profile.project_locked = locked;
        }
    }

    pub fn lock_settings(&self, id: &str, locked: bool) {
        if let Some(profile) = lock(&self.inner).profiles.get_mut(id) {
            profile.settings_locked = locked;
        }
    }

    pub fn project_locked(&self, id: &str) -> bool {
        lock(&self.inner)
            .profiles
            .get(id)
            .is_some_and(|profile| profile.project_locked)
    }

    pub fn disk_title(&self, id: &str) -> String {
        lock(&self.inner)
            .profiles
            .get(id)
            .map(|profile| profile.disk_title.clone())
            .unwrap_or_default()
    }

    pub fn main_title(&self, id: &str) -> String {
        lock(&self.inner)
            .profiles
            .get(id)
            .map(|profile| profile.main_title.clone())
            .unwrap_or_default()
    }

    pub fn main_path(&self, id: &str) -> String {
        lock(&self.inner)
            .profiles
            .get(id)
            .map(|profile| profile.main_path.clone())
            .unwrap_or_default()
    }

    pub fn sub_title(&self, id: &str) -> String {
        lock(&self.inner)
            .profiles
            .get(id)
            .map(|profile| profile.sub_title.clone())
            .unwrap_or_default()
    }

    pub fn sub_path(&self, id: &str) -> String {
        lock(&self.inner)
            .profiles
            .get(id)
            .map(|profile| profile.sub_path.clone())
            .unwrap_or_default()
    }
}

impl Default for BindingCatalog {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
struct Document {
    profile_id: String,
    title: String,
    features: u32,
    modified: bool,
}

struct Inner {
    document: Document,
    generation: u64,
    error: String,
    may_replace: bool,
    may_write: bool,
    changed: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Commits a main or sub target. The project file and the settings file are separate.
#[derive(Clone)]
pub struct TargetBinding {
    inner: Arc<Mutex<Inner>>,
    catalog: BindingCatalog,
}

impl TargetBinding {
    pub fn new(catalog: BindingCatalog) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                document: Document {
                    profile_id: "default".to_string(),
                    title: String::new(),
                    features: 0,
                    modified: false,
                },
                generation: 1,
                error: String::new(),
                may_replace: true,
                may_write: true,
                changed: None,
            })),
            catalog,
        }
    }

    pub fn set_allowed(&self, allowed: bool) {
        let mut body = lock(&self.inner);
        body.may_replace = allowed;
        body.may_write = allowed;
    }

    pub fn set_changed<F>(&self, changed: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        lock(&self.inner).changed = Some(Arc::new(changed));
    }

    pub fn clear_changed(&self) {
        lock(&self.inner).changed = None;
    }

    pub fn generation(&self) -> u64 {
        lock(&self.inner).generation
    }

    pub fn memory_title(&self) -> String {
        lock(&self.inner).document.title.clone()
    }

    pub fn modified(&self) -> bool {
        lock(&self.inner).document.modified
    }

    pub fn feature_count(&self) -> u32 {
        lock(&self.inner).document.features
    }

    pub fn last_error(&self) -> String {
        lock(&self.inner).error.clone()
    }

    pub fn add_feature(&self) {
        lock(&self.inner).document.features += 1;
    }

    pub fn set_modified(&self, modified: bool) {
        lock(&self.inner).document.modified = modified;
    }

    pub fn load_active(&self) -> bool {
        if !lock(&self.inner).may_replace {
            return self.fail("편집을 마친 뒤 프로필을 바꿔 주세요.");
        }
        let mut body = lock(&self.inner);
        let catalog = lock(&self.catalog.inner);
        body.generation += 1;
        let id = catalog.active.clone();
        if let Some(profile) = catalog.profiles.get(&id) {
            body.document.profile_id = id;
            body.document.title = profile.disk_title.clone();
            body.document.features = profile.disk_features;
            body.document.modified = false;
        }
        true
    }

    pub fn save(&self) -> bool {
        self.write_document()
    }

    pub fn commit(
        &self,
        profile: &str,
        generation: u64,
        sub: bool,
        title: &str,
        path: &str,
    ) -> bool {
        let title = title.trim();
        let path = path.trim();
        let rejected = {
            let body = lock(&self.inner);
            let catalog = lock(&self.catalog.inner);
            let default_profile = profile == catalog.default_id;
            if profile.is_empty()
                || profile != body.document.profile_id
                || profile != catalog.active
                || generation != body.generation
                || default_profile
            {
                Some("프로필이나 프로젝트가 바뀌었어요. 타겟을 다시 선택해 주세요.")
            } else if !body.may_replace || !body.may_write {
                Some("현재 편집이나 저장 작업을 마친 뒤 타겟을 지정해 주세요.")
            } else {
                None
            }
        };
        if let Some(message) = rejected {
            return self.fail(message);
        }
        if sub {
            self.commit_sub(profile, title, path)
        } else {
            self.commit_main(profile, title, path)
        }
    }

    fn commit_sub(&self, profile: &str, title: &str, path: &str) -> bool {
        let saved = {
            let mut catalog = lock(&self.catalog.inner);
            match catalog.profiles.get_mut(profile) {
                Some(record) if !record.settings_locked => {
                    record.sub_title = title.to_string();
                    record.sub_path = if title.is_empty() {
                        String::new()
                    } else {
                        path.to_string()
                    };
                    true
                }
                _ => false,
            }
        };
        if saved {
            true
        } else {
            self.fail("서브 창 연결을 저장하지 못했어요. 기존 연결을 유지합니다.")
        }
    }

    fn commit_main(&self, profile: &str, title: &str, path: &str) -> bool {
        let (old_title, old_modified) = {
            let mut body = lock(&self.inner);
            let old_title = body.document.title.clone();
            let old_modified = body.document.modified;
            body.document.title = title.to_string();
            (old_title, old_modified)
        };
        if !self.write_document() {
            self.restore_document(old_title, old_modified, true);
            return self.fail("타겟 프로젝트를 저장하지 못했어요. 기존 연결을 유지합니다.");
        }
        let settings_saved = {
            let mut catalog = lock(&self.catalog.inner);
            match catalog.profiles.get_mut(profile) {
                Some(record) if !record.settings_locked => {
                    record.main_title = title.to_string();
                    record.main_path = if title.is_empty() {
                        String::new()
                    } else {
                        path.to_string()
                    };
                    true
                }
                _ => false,
            }
        };
        if settings_saved {
            return true;
        }
        {
            let mut body = lock(&self.inner);
            body.document.title = old_title;
            body.document.modified = true;
        }
        if !self.write_document() {
            {
                let mut body = lock(&self.inner);
                body.document.modified = true;
                let changed = body.changed.clone();
                drop(body);
                if let Some(changed) = changed {
                    changed();
                }
            }
            return self.fail("연결 설정 저장과 이전 타겟 복원 저장에 실패했어요. 기존 타겟은 편집기에 남아 있어요. 파일 잠금을 해제한 뒤 다시 저장해 주세요.");
        }
        self.fail("연결 설정을 저장하지 못했어요. 이전 타겟으로 복원했습니다.")
    }

    fn restore_document(&self, title: String, modified: bool, notify: bool) {
        let changed = {
            let mut body = lock(&self.inner);
            body.document.title = title;
            body.document.modified = modified;
            body.changed.clone()
        };
        if notify {
            if let Some(changed) = changed {
                changed();
            }
        }
    }

    fn write_document(&self) -> bool {
        let changed = {
            let mut body = lock(&self.inner);
            let id = body.document.profile_id.clone();
            let mut catalog = lock(&self.catalog.inner);
            let Some(record) = catalog.profiles.get_mut(&id) else {
                body.error = "프로젝트를 저장하지 못했어요.".to_string();
                return false;
            };
            if record.project_locked {
                body.error = "프로젝트를 저장하지 못했어요.".to_string();
                return false;
            }
            record.disk_title = body.document.title.clone();
            record.disk_features = body.document.features;
            drop(catalog);
            body.document.modified = false;
            body.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
        true
    }

    fn fail(&self, text: &str) -> bool {
        lock(&self.inner).error = text.to_string();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(ok: bool, label: &str) -> bool {
        if !ok {
            eprintln!("Target binding FAILED: {label}");
        }
        ok
    }

    #[test]
    fn target_binding_matches_scripted_probe() {
        assert!(probe());
    }

    fn probe() -> bool {
        let catalog = BindingCatalog::new();
        let binding = TargetBinding::new(catalog.clone());
        if !binding.load_active() {
            return check(false, "global default cannot be rebound");
        }
        let default_id = catalog.active_id();
        let default_generation = binding.generation();
        if !check(
            !binding.commit(&default_id, default_generation, false, "New", "new.exe")
                && catalog.main_path(&default_id).is_empty(),
            "global default cannot be rebound",
        ) {
            return false;
        }

        let id = catalog.add_profile("target binding");
        catalog.set_project(&id, "Old", 1);
        catalog.set_active(&id);
        catalog.set_main(&id, "Old", "old.exe");
        catalog.set_sub(&id, "OldSub", "old-sub.exe");
        if !binding.load_active() {
            return check(false, "owner/generation mismatch is rejected");
        }
        let generation = binding.generation();
        if !check(
            !binding.commit("other", generation, false, "New", "new.exe")
                && !binding.commit(&id, generation - 1, false, "New", "new.exe")
                && binding.memory_title() == "Old",
            "owner/generation mismatch is rejected",
        ) {
            return false;
        }

        binding.set_allowed(false);
        if !check(
            !binding.commit(&id, generation, false, "New", "new.exe")
                && binding.memory_title() == "Old"
                && catalog.main_path(&id) == "old.exe",
            "editor/write gate rejects commit",
        ) {
            return false;
        }
        binding.set_allowed(true);

        binding.add_feature();
        binding.set_modified(true);
        catalog.lock_project(&id, true);
        if !check(
            !binding.commit(&id, generation, false, "New", "new.exe")
                && binding.memory_title() == "Old"
                && binding.modified()
                && binding.feature_count() == 2
                && catalog.main_path(&id) == "old.exe"
                && catalog.disk_title(&id) == "Old",
            "locked project retains title, dirty edits and metadata",
        ) {
            return false;
        }
        catalog.lock_project(&id, false);

        catalog.lock_settings(&id, true);
        if !check(
            !binding.commit(&id, generation, false, "New", "new.exe")
                && catalog.disk_title(&id) == "Old"
                && catalog.main_title(&id) == "Old"
                && catalog.main_path(&id) == "old.exe"
                && !binding.commit(&id, generation, true, "NewSub", "new-sub.exe")
                && catalog.sub_title(&id) == "OldSub"
                && catalog.sub_path(&id) == "old-sub.exe",
            "locked settings roll main JSON back and retain both in-memory bindings",
        ) {
            return false;
        }

        let watcher = binding.clone();
        let watched = catalog.clone();
        let watched_id = id.clone();
        binding.set_changed(move || {
            if watcher.memory_title() == "Retry" && !watched.project_locked(&watched_id) {
                watched.lock_project(&watched_id, true);
            }
        });
        if !check(
            !binding.commit(&id, generation, false, "Retry", "retry.exe")
                && catalog.project_locked(&id)
                && binding.memory_title() == "Old"
                && binding.modified()
                && binding.last_error().contains("복원 저장")
                && catalog.disk_title(&id) == "Retry"
                && catalog.main_title(&id) == "Old",
            "rollback save failure retains old dirty model and reports the partial disk state",
        ) {
            return false;
        }

        catalog.lock_project(&id, false);
        catalog.lock_settings(&id, false);
        binding.clear_changed();
        if !check(
            binding.save() && catalog.disk_title(&id) == "Old",
            "unlock and save repairs the explicitly reported partial write",
        ) {
            return false;
        }

        if !check(
            binding.commit(&id, generation, false, "New", "new.exe")
                && catalog.disk_title(&id) == "New"
                && catalog.main_title(&id) == "New"
                && catalog.main_path(&id) == "new.exe"
                && !binding.modified(),
            "main title and process publish after successful persistence",
        ) {
            return false;
        }
        if !check(
            binding.commit(&id, generation, true, "NewSub", "new-sub.exe")
                && catalog.sub_title(&id) == "NewSub"
                && catalog.sub_path(&id) == "new-sub.exe"
                && catalog.disk_title(&id) == "New",
            "sub binding persists independently of main JSON",
        ) {
            return false;
        }

        if !check(
            binding.commit(&id, generation, false, "UnknownProcess", "")
                && catalog.main_title(&id) == "UnknownProcess"
                && catalog.main_path(&id).is_empty(),
            "explicit new selection clears an unknown executable instead of retaining another program",
        ) {
            return false;
        }

        let stale = generation;
        if !binding.load_active() {
            return check(
                false,
                "same-profile model reload invalidates old picker ticket",
            );
        }
        if !check(
            binding.generation() != stale
                && !binding.commit(&id, stale, false, "Stale", "stale.exe")
                && catalog.main_title(&id) == "UnknownProcess",
            "same-profile model reload invalidates old picker ticket",
        ) {
            return false;
        }

        check(
            catalog.main_title(&id) == "UnknownProcess"
                && catalog.main_path(&id).is_empty()
                && catalog.sub_title(&id) == "NewSub"
                && catalog.disk_title(&id) == "UnknownProcess",
            "fresh manager reload agrees with committed disk metadata",
        )
    }
}
