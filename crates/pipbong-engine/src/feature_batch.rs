//! Several library rows share one undo step.
//! A repeated id is stored once. A locked project file keeps its old bytes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::feature_transfer::FeatureTransfer;

/// What a batch does with the chosen ids.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BatchKind {
    /// Copies library entries into a profile. This is the default.
    Import,
    /// Saves profile features into the library.
    Save,
    /// Copies features from one profile to another.
    Copy,
    /// Removes library entries.
    Remove,
}

/// What a library reorder decided.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrderResult {
    /// The saved order changed.
    Changed,
    /// The order was already the requested one, or the request did nothing.
    Unchanged,
    /// The list file could not be written.
    Failed,
    /// The step was rejected before the order changed.
    Cancelled,
}

/// One batch request. Empty ids are skipped and duplicates keep the first position.
#[derive(Clone)]
pub struct BatchRequest {
    /// Import, save, copy, or remove.
    pub kind: BatchKind,
    /// Feature or library ids.
    pub ids: Vec<String>,
    /// Profile that owns the features being saved or copied.
    pub source_profile: String,
    /// Profile that receives an import or copy.
    pub target_profile: String,
    /// Optional library display name for a single save.
    pub name: String,
    /// Undo label passed to the checkpoint.
    pub undo_reason: String,
    /// Insert position. Negative means the end.
    pub insert_index: i32,
    /// Extra check after the checkpoint. Missing means the step may continue.
    pub validate: Option<Rc<dyn Fn() -> bool>>,
}

/// How many rows finished.
pub struct BatchResult {
    /// The requested kind.
    pub kind: BatchKind,
    /// Ids that were stored, copied, or removed.
    pub completed: Vec<String>,
    /// Ids that were rejected.
    pub failed: Vec<String>,
    /// Display names of the completed rows.
    pub names: Vec<String>,
    /// Last inserted feature id, when a row created one.
    pub last_feature_id: String,
    /// Unique nonempty ids in the request.
    pub requested: usize,
    /// The step stopped before or during the rows.
    pub cancelled: bool,
}

/// Callbacks the batch reads without owning the window.
#[derive(Clone)]
pub struct BatchHost {
    /// When false, a new batch is rejected.
    pub can_begin: Option<Rc<dyn Fn() -> bool>>,
    /// Changes when the workspace is replaced.
    pub generation: Option<Rc<dyn Fn() -> u64>>,
    /// Open profile id.
    pub active_profile: Option<Rc<dyn Fn() -> String>>,
    /// Identity of the open project object.
    pub active_project: Option<Rc<dyn Fn() -> usize>>,
    /// Saves an undo step. False cancels the batch.
    pub checkpoint: Option<Rc<dyn Fn(&str) -> bool>>,
    /// Selects the last inserted feature in the open profile.
    pub active_changed: Option<Rc<dyn Fn(&str)>>,
    /// Refreshes the library list once after a save or removal.
    pub library_changed: Option<Rc<dyn Fn()>>,
}

struct Inner {
    alive: Cell<bool>,
    busy: Cell<bool>,
    host: RefCell<BatchHost>,
}

/// Runs several library rows as one step on top of one feature transfer.
pub struct FeatureBatch {
    inner: Rc<Inner>,
    transfer: FeatureTransfer,
    owner: bool,
}

struct BusyGuard<'a> {
    busy: &'a Cell<bool>,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.busy.set(false);
    }
}

impl Clone for FeatureBatch {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
            transfer: self.transfer.clone(),
            owner: false,
        }
    }
}

impl Drop for FeatureBatch {
    fn drop(&mut self) {
        if self.owner {
            self.inner.alive.set(false);
        }
    }
}

impl BatchRequest {
    pub fn fresh(kind: BatchKind) -> Self {
        Self {
            kind,
            ids: Vec::new(),
            source_profile: String::new(),
            target_profile: String::new(),
            name: String::new(),
            undo_reason: String::new(),
            insert_index: -1,
            validate: None,
        }
    }
}

impl FeatureBatch {
    /// Shares the transfer without retiring it when this batch is dropped.
    pub fn open(transfer: &FeatureTransfer, host: BatchHost) -> Self {
        Self {
            inner: Rc::new(Inner {
                alive: Cell::new(true),
                busy: Cell::new(false),
                host: RefCell::new(host),
            }),
            transfer: transfer.clone(),
            owner: true,
        }
    }

    fn host(&self) -> BatchHost {
        self.inner.host.borrow().clone()
    }

    /// Stores, copies, or removes every unique id.
    pub fn run(&self, request: &BatchRequest) -> BatchResult {
        let mut ids = Vec::new();
        for id in &request.ids {
            if !id.is_empty() && !ids.iter().any(|seen: &String| seen == id) {
                ids.push(id.clone());
            }
        }
        let requested = ids.len();
        let mut result = BatchResult {
            kind: request.kind,
            completed: Vec::new(),
            failed: Vec::new(),
            names: Vec::new(),
            last_feature_id: String::new(),
            requested,
            cancelled: false,
        };
        if ids.is_empty() {
            return result;
        }
        let host = self.host();
        let blocked = self.inner.busy.get()
            || !self.transfer.storage_ready()
            || host.can_begin.as_ref().is_none_or(|call| !call())
            || !self.inner.alive.get();
        if blocked {
            result.cancelled = true;
            return result;
        }
        let active = host
            .active_profile
            .as_ref()
            .map(|call| call())
            .unwrap_or_default();
        let generation = host.generation.as_ref().map(|call| call()).unwrap_or(0);
        let project = host.active_project.as_ref().map(|call| call()).unwrap_or(0);
        self.inner.busy.set(true);
        let _guard = BusyGuard {
            busy: &self.inner.busy,
        };
        let valid = || {
            let host = self.host();
            self.inner.alive.get()
                && host.can_begin.as_ref().is_some_and(|call| call())
                && host.active_profile.as_ref().map(|call| call()).as_deref()
                    == Some(active.as_str())
                && host.generation.as_ref().map(|call| call()).unwrap_or(0) == generation
                && host.active_project.as_ref().map(|call| call()).unwrap_or(0) == project
        };
        if matches!(request.kind, BatchKind::Import | BatchKind::Copy)
            && !self.transfer.profile_exists(&request.target_profile)
        {
            result.failed = ids;
            return result;
        }
        if request.kind == BatchKind::Save && request.source_profile != active {
            result.failed = ids;
            return result;
        }
        if request.kind == BatchKind::Copy
            && (request.source_profile == request.target_profile
                || !self.transfer.profile_exists(&request.source_profile))
        {
            result.failed = ids;
            return result;
        }
        let accepted = host
            .checkpoint
            .as_ref()
            .is_some_and(|call| call(&request.undo_reason));
        let checked = request.validate.as_ref().map(|call| call()).unwrap_or(true);
        if !accepted || !valid() || !checked || !self.inner.alive.get() {
            result.cancelled = true;
            return result;
        }
        let mut insert_index = request.insert_index;
        for id in &ids {
            if !valid() {
                result.cancelled = true;
                break;
            }
            let mut name = id.clone();
            let mut inserted = String::new();
            let ok = match request.kind {
                BatchKind::Import => {
                    if self.transfer.library_ids().iter().any(|entry| entry == id) {
                        let stored = self.transfer.library_name(id);
                        if !stored.is_empty() {
                            name = stored;
                        }
                    }
                    match self
                        .transfer
                        .import_quiet(id, &request.target_profile, insert_index)
                    {
                        Some(created) => {
                            inserted = created;
                            true
                        }
                        None => false,
                    }
                }
                BatchKind::Save => {
                    if let Some(found) = self.transfer.feature_name(&request.source_profile, id) {
                        name = found;
                    }
                    if ids.len() == 1 {
                        let trimmed = request.name.trim();
                        if !trimmed.is_empty() {
                            name = trimmed.to_string();
                        }
                    }
                    self.transfer
                        .save_quiet(id, &request.source_profile, &request.name)
                }
                BatchKind::Copy => {
                    if request.source_profile == active {
                        if let Some(found) = self.transfer.feature_name(&request.source_profile, id)
                        {
                            name = found;
                        }
                    }
                    match self.transfer.copy_quiet(
                        id,
                        &request.source_profile,
                        &request.target_profile,
                        insert_index,
                    ) {
                        Some(created) => {
                            inserted = created;
                            true
                        }
                        None => false,
                    }
                }
                BatchKind::Remove => {
                    if self.transfer.library_ids().iter().any(|entry| entry == id) {
                        let stored = self.transfer.library_name(id);
                        if !stored.is_empty() {
                            name = stored;
                        }
                    }
                    self.transfer.remove_library(id)
                }
            };
            if !self.inner.alive.get() {
                result.cancelled = true;
                return result;
            }
            if ok {
                result.completed.push(id.clone());
                result.names.push(name);
                if !inserted.is_empty() {
                    result.last_feature_id = inserted;
                }
                if insert_index >= 0 {
                    insert_index += 1;
                }
            } else {
                result.failed.push(id.clone());
            }
        }
        if result.cancelled || result.completed.is_empty() {
            return result;
        }
        if matches!(request.kind, BatchKind::Import | BatchKind::Copy)
            && request.target_profile == active
            && valid()
        {
            if let Some(call) = self.host().active_changed {
                call(&result.last_feature_id);
            }
            if !self.inner.alive.get() {
                return result;
            }
        }
        if matches!(request.kind, BatchKind::Save | BatchKind::Remove) {
            if let Some(call) = self.host().library_changed {
                call();
            }
        }
        result
    }

    /// Saves a new library order, or reports that nothing changed.
    pub fn save_order(
        &self,
        before: &[String],
        after: &[String],
        reason: &str,
        validate: Option<&dyn Fn() -> bool>,
    ) -> OrderResult {
        let host = self.host();
        let publish = |host: &BatchHost| {
            if let Some(call) = &host.library_changed {
                call();
            }
        };
        if self.inner.busy.get()
            || !self.transfer.storage_ready()
            || host.can_begin.as_ref().is_none_or(|call| !call())
            || !self.inner.alive.get()
        {
            return OrderResult::Cancelled;
        }
        if before == after {
            publish(&host);
            return OrderResult::Unchanged;
        }
        let generation = host.generation.as_ref().map(|call| call()).unwrap_or(0);
        self.inner.busy.set(true);
        let _guard = BusyGuard {
            busy: &self.inner.busy,
        };
        let accepted = host.checkpoint.as_ref().is_some_and(|call| call(reason));
        if !self.inner.alive.get() {
            return OrderResult::Cancelled;
        }
        if !accepted {
            publish(&self.host());
            return OrderResult::Cancelled;
        }
        if let Some(call) = validate {
            if !call() {
                if self.inner.alive.get() {
                    publish(&self.host());
                }
                return OrderResult::Cancelled;
            }
        }
        if !self.inner.alive.get() {
            return OrderResult::Cancelled;
        }
        let current = self.transfer.library_ids();
        let can_begin = self.host().can_begin.as_ref().is_some_and(|call| call());
        let generation_now = self
            .host()
            .generation
            .as_ref()
            .map(|call| call())
            .unwrap_or(0);
        let stale = !can_begin || generation_now != generation || before != current.as_slice();
        let saved = !stale && self.transfer.reorder_library(after);
        publish(&self.host());
        if stale {
            OrderResult::Cancelled
        } else if saved {
            OrderResult::Changed
        } else {
            OrderResult::Failed
        }
    }

    /// Moves one library row.
    pub fn reorder_one(&self, from: i32, to: i32) -> OrderResult {
        let order = self.transfer.library_ids();
        let len = order.len() as i32;
        if from < 0 || to < 0 || from >= len || to >= len {
            if let Some(call) = self.host().library_changed {
                call();
            }
            return OrderResult::Unchanged;
        }
        let mut next = order;
        let moved = next.remove(from as usize);
        next.insert(to as usize, moved);
        let before = self.transfer.library_ids();
        self.save_order(&before, &next, "library-reorder", None)
    }

    /// Moves the selected rows, in their original order, to one insert position.
    pub fn reorder(&self, rows: &[i32], insert: i32) -> OrderResult {
        let order = self.transfer.library_ids();
        let len = order.len() as i32;
        if rows.is_empty() || insert < 0 || insert > len {
            if let Some(call) = self.host().library_changed {
                call();
            }
            return OrderResult::Unchanged;
        }
        let mut unique = rows.to_vec();
        unique.sort_unstable();
        unique.dedup();
        if unique[0] < 0 || *unique.last().unwrap_or(&0) >= len {
            if let Some(call) = self.host().library_changed {
                call();
            }
            return OrderResult::Unchanged;
        }
        let moved: Vec<String> = unique
            .iter()
            .map(|row| order[*row as usize].clone())
            .collect();
        let mut destination = insert;
        for row in &unique {
            if *row < insert {
                destination -= 1;
            }
        }
        let mut next = order;
        for row in unique.iter().rev() {
            next.remove(*row as usize);
        }
        for (offset, id) in moved.into_iter().enumerate() {
            next.insert(destination as usize + offset, id);
        }
        let before = self.transfer.library_ids();
        self.save_order(&before, &next, "library-reorder-multi", None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Probe {
        transfer: FeatureTransfer,
        batch: FeatureBatch,
        checkpoint: Rc<RefCell<Rc<dyn Fn(&str) -> bool>>>,
        selected: Rc<RefCell<String>>,
        active_changed: Rc<Cell<i32>>,
        library_changed: Rc<Cell<i32>>,
        checkpoints: Rc<Cell<i32>>,
    }

    fn fail(label: &str) -> bool {
        eprintln!("Feature batches FAILED: {label}");
        false
    }

    fn open() -> Probe {
        let transfer = FeatureTransfer::scripted_default();
        let checkpoint: Rc<RefCell<Rc<dyn Fn(&str) -> bool>>> =
            Rc::new(RefCell::new(Rc::new(|_| true)));
        let selected = Rc::new(RefCell::new(String::new()));
        let active_changed = Rc::new(Cell::new(0));
        let library_changed = Rc::new(Cell::new(0));
        let checkpoints = Rc::new(Cell::new(0));
        let host = BatchHost {
            can_begin: Some(Rc::new(|| true)),
            generation: Some(Rc::new(|| 7)),
            active_profile: Some(Rc::new({
                let transfer = transfer.clone();
                move || transfer.active_profile()
            })),
            active_project: Some(Rc::new({
                let transfer = transfer.clone();
                move || transfer.model_addr()
            })),
            checkpoint: Some(Rc::new({
                let checkpoint = Rc::clone(&checkpoint);
                let checkpoints = Rc::clone(&checkpoints);
                move |reason| {
                    checkpoints.set(checkpoints.get() + 1);
                    let call = Rc::clone(&checkpoint.borrow());
                    call(reason)
                }
            })),
            active_changed: Some(Rc::new({
                let selected = Rc::clone(&selected);
                let active_changed = Rc::clone(&active_changed);
                move |id| {
                    *selected.borrow_mut() = id.to_string();
                    active_changed.set(active_changed.get() + 1);
                }
            })),
            library_changed: Some(Rc::new({
                let library_changed = Rc::clone(&library_changed);
                move || library_changed.set(library_changed.get() + 1)
            })),
        };
        let batch = FeatureBatch::open(&transfer, host);
        Probe {
            transfer,
            batch,
            checkpoint,
            selected,
            active_changed,
            library_changed,
            checkpoints,
        }
    }

    fn probe() -> bool {
        let probe = open();
        probe
            .transfer
            .reset_features(&["source 0", "source 1", "source 2"]);
        let source = (0..3)
            .filter_map(|index| probe.transfer.active_feature_at(index).map(|(id, _)| id))
            .collect::<Vec<_>>();
        if source.len() != 3 {
            return fail("three source features");
        }
        let mut request = BatchRequest::fresh(BatchKind::Save);
        request.ids = vec![
            source[0].clone(),
            source[1].clone(),
            source[1].clone(),
            String::new(),
            source[2].clone(),
        ];
        request.source_profile = "default".to_string();
        request.undo_reason = "save-three".to_string();
        let saved = probe.batch.run(&request);
        let entries = probe.transfer.library_ids();
        if saved.requested != 3
            || !saved.failed.is_empty()
            || saved.completed.len() != 3
            || entries.len() != 3
            || probe.transfer.library_name(&entries[1]) != "source 1"
            || probe.checkpoints.get() != 1
            || probe.library_changed.get() != 1
        {
            return fail("one save stores three unique features");
        }

        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![
            "missing-entry".to_string(),
            entries[1].clone(),
            entries[1].clone(),
        ];
        request.target_profile = "default".to_string();
        request.insert_index = 1;
        request.undo_reason = "import-one".to_string();
        let imported = probe.batch.run(&request);
        let at = probe.transfer.active_feature_at(1);
        if imported.requested != 2
            || imported.failed != vec!["missing-entry".to_string()]
            || imported.completed != vec![entries[1].clone()]
            || imported.names.first().map(String::as_str) != Some("source 1")
            || probe.transfer.active_feature_count() != 4
            || probe.active_changed.get() != 1
            || at.as_ref().map(|(id, _)| id.as_str()) != Some(probe.selected.borrow().as_str())
            || imported.last_feature_id != *probe.selected.borrow()
        {
            return fail("import places the known entry at the chosen row");
        }

        *probe.checkpoint.borrow_mut() = Rc::new(|_| true);
        let generation = Rc::new(Cell::new(7u64));
        probe.batch.inner.host.borrow_mut().generation = Some(Rc::new({
            let generation = Rc::clone(&generation);
            move || generation.get()
        }));
        *probe.checkpoint.borrow_mut() = Rc::new({
            let generation = Rc::clone(&generation);
            move |_| {
                generation.set(generation.get() + 1);
                true
            }
        });
        let before = probe.transfer.active_feature_count();
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[0].clone()];
        request.target_profile = "default".to_string();
        request.undo_reason = "generation".to_string();
        let cancelled = probe.batch.run(&request);
        if !cancelled.cancelled || probe.transfer.active_feature_count() != before {
            return fail("generation change cancels before import");
        }
        probe.batch.inner.host.borrow_mut().generation = Some(Rc::new(|| 7));

        let other = probe.transfer.add_profile();
        *probe.checkpoint.borrow_mut() = Rc::new({
            let transfer = probe.transfer.clone();
            let other = other.clone();
            move |_| transfer.set_active_profile(&other)
        });
        let before = probe.transfer.active_feature_count();
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[2].clone()];
        request.target_profile = "default".to_string();
        request.undo_reason = "profile".to_string();
        let cancelled = probe.batch.run(&request);
        let restored = probe.transfer.set_active_profile("default");
        if !cancelled.cancelled
            || !restored
            || probe.transfer.active_feature_count() != before
            || probe.transfer.active_profile() != "default"
        {
            return fail("profile change cancels before import");
        }

        *probe.checkpoint.borrow_mut() = Rc::new(|_| false);
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[0].clone()];
        request.target_profile = "default".to_string();
        request.undo_reason = "rejected".to_string();
        let cancelled = probe.batch.run(&request);
        if !cancelled.cancelled || probe.transfer.active_feature_count() != before {
            return fail("failed checkpoint cancels before import");
        }

        let nested = probe.batch.clone();
        let nested_request = Rc::new(RefCell::new(BatchRequest::fresh(BatchKind::Import)));
        {
            let mut held = nested_request.borrow_mut();
            held.ids = vec!["missing-entry".to_string(), entries[1].clone()];
            held.target_profile = "default".to_string();
            held.undo_reason = "nested".to_string();
        }
        let nested_result = Rc::new(RefCell::new(None));
        *probe.checkpoint.borrow_mut() = Rc::new({
            let nested_request = Rc::clone(&nested_request);
            let nested_result = Rc::clone(&nested_result);
            move |_| {
                let request = nested_request.borrow().clone();
                *nested_result.borrow_mut() = Some(nested.run(&request));
                true
            }
        });
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec!["missing-entry".to_string(), entries[1].clone()];
        request.target_profile = "default".to_string();
        request.undo_reason = "reentry".to_string();
        let outer = probe.batch.run(&request);
        let inner = nested_result
            .borrow()
            .as_ref()
            .map(|result| (result.cancelled, result.completed.len()));
        if inner != Some((true, 0)) || outer.completed.len() != 1 || outer.cancelled {
            return fail("nested save sees a busy batch and the outer save finishes");
        }

        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[0].clone(), entries[2].clone()];
        request.target_profile = other.clone();
        request.undo_reason = "inactive".to_string();
        let saved_before = probe.transfer.saved_count();
        let imported = probe.batch.run(&request);
        let stored = probe.transfer.stored_feature_ids(&other);
        if imported.completed.len() != 2
            || stored.len() != 2
            || probe.transfer.saved_count() != saved_before + 2
        {
            return fail("inactive import saves both rows");
        }
        let inactive_first = stored[0].clone();

        let mut request = BatchRequest::fresh(BatchKind::Copy);
        request.ids = vec![source[0].clone()];
        request.source_profile = "default".to_string();
        request.target_profile = other.clone();
        request.undo_reason = "copy-out".to_string();
        let copied = probe.batch.run(&request);
        if copied.completed.len() != 1 || probe.transfer.saved_count() != saved_before + 3 {
            return fail("copy into the other profile");
        }
        let mut request = BatchRequest::fresh(BatchKind::Copy);
        request.ids = vec![inactive_first];
        request.source_profile = other.clone();
        request.target_profile = "default".to_string();
        request.undo_reason = "copy-back".to_string();
        let copied = probe.batch.run(&request);
        if copied.completed.len() != 1
            || copied.last_feature_id.is_empty()
            || copied.last_feature_id != *probe.selected.borrow()
        {
            return fail("copy back selects the new feature");
        }

        let path = probe.transfer.project_path(&other);
        let bytes = probe.transfer.project_bytes(&path);
        let saved_at_lock = probe.transfer.saved_count();
        probe.transfer.lock_path(&path);
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[0].clone(), entries[2].clone()];
        request.target_profile = other.clone();
        request.undo_reason = "locked-project".to_string();
        let locked = probe.batch.run(&request);
        if !locked.completed.is_empty()
            || locked.failed.len() != 2
            || probe.transfer.saved_count() != saved_at_lock
            || probe.transfer.project_bytes(&path) != bytes
        {
            return fail("locked project file keeps its old bytes");
        }
        probe.transfer.unlock_path(&path);

        let library_before = probe.library_changed.get();
        let checkpoints_before = probe.checkpoints.get();
        if probe.batch.reorder(&[2, 0, 2], 3) != OrderResult::Changed
            || probe.transfer.library_ids()
                != vec![entries[1].clone(), entries[0].clone(), entries[2].clone()]
            || probe.checkpoints.get() != checkpoints_before + 1
        {
            return fail("reorder follows the selected rows");
        }
        if probe.batch.reorder(&[-1, 2], 0) != OrderResult::Unchanged
            || probe.library_changed.get() != library_before + 2
            || probe.transfer.library_ids()
                != vec![entries[1].clone(), entries[0].clone(), entries[2].clone()]
        {
            return fail("bad reorder rows do nothing");
        }

        *probe.checkpoint.borrow_mut() = Rc::new({
            let transfer = probe.transfer.clone();
            let entries = entries.clone();
            move |_| {
                let _ = transfer.reorder_library(&entries);
                true
            }
        });
        if probe.batch.reorder_one(0, 2) != OrderResult::Cancelled
            || probe.transfer.library_ids() != entries
        {
            return fail("stale reorder keeps the checkpoint order");
        }

        *probe.checkpoint.borrow_mut() = Rc::new(|_| false);
        let published = probe.library_changed.get();
        if probe.batch.reorder_one(0, 2) != OrderResult::Cancelled
            || probe.library_changed.get() != published + 1
            || probe.transfer.library_ids() != entries
        {
            return fail("failed reorder checkpoint");
        }

        *probe.checkpoint.borrow_mut() = Rc::new(|_| true);
        let manifest = "/data/featureLibrary/manifest.json";
        if probe.transfer.project_bytes(manifest).is_empty() {
            return fail("manifest exists");
        }
        probe.transfer.lock_path(manifest);
        if probe.batch.reorder_one(0, 2) != OrderResult::Failed
            || probe.transfer.library_ids() != entries
        {
            return fail("locked library manifest preserves order");
        }

        let mut request = BatchRequest::fresh(BatchKind::Remove);
        request.ids = vec![
            entries[0].clone(),
            entries[0].clone(),
            "../outside".to_string(),
        ];
        request.undo_reason = "remove".to_string();
        let removed = probe.batch.run(&request);
        if removed.completed != vec![entries[0].clone()]
            || removed.failed != vec!["../outside".to_string()]
            || probe.transfer.library_ids().len() != 2
        {
            return fail("removed entry stays inside the library folder");
        }
        probe.transfer.unlock_path(manifest);

        let slot = Rc::new(RefCell::new(None));
        let owner = FeatureBatch::open(&probe.transfer, probe.batch.host());
        let runner = owner.clone();
        *slot.borrow_mut() = Some(owner);
        *probe.checkpoint.borrow_mut() = Rc::new({
            let slot = Rc::clone(&slot);
            move |_| {
                slot.borrow_mut().take();
                true
            }
        });
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec![entries[1].clone()];
        request.target_profile = "default".to_string();
        request.undo_reason = "deleted".to_string();
        let deleted = runner.run(&request);
        if !deleted.cancelled || !deleted.completed.is_empty() || runner.inner.busy.get() {
            return fail("deleted batch leaves no busy step");
        }
        *probe.checkpoint.borrow_mut() = Rc::new(|_| true);
        let mut request = BatchRequest::fresh(BatchKind::Import);
        request.ids = vec!["missing-entry".to_string()];
        request.target_profile = "default".to_string();
        request.undo_reason = "after-delete".to_string();
        let later = probe.batch.run(&request);
        if later.cancelled || later.failed != vec!["missing-entry".to_string()] {
            return fail("later batch still runs");
        }
        true
    }

    #[test]
    fn feature_batches_match_the_scripted_library_checks() {
        assert!(probe());
    }
}
