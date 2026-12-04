//! History command gate. The save reason is copied before any callback, a failed
//! save is reported once, and a restore that already committed stays committed.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use crate::profile_package::ProfilePackageController;
use crate::workspace_history::{HistoryHost, HistoryPaths, HistoryScope, WorkspaceHistory};

#[derive(Clone, Default)]
pub struct CommandHost {
    pub validate: Option<Rc<dyn Fn() -> bool>>,
    pub paths: Option<Rc<dyn Fn(&str) -> HistoryPaths>>,
    pub prepare: Option<Rc<dyn Fn(bool) -> bool>>,
    pub restored: Option<Rc<dyn Fn(HistoryScope, &str)>>,
    pub can_begin: Option<Rc<dyn Fn() -> bool>>,
    pub memo: Option<Rc<dyn Fn() -> Option<Rc<MemoPad>>>>,
    pub suspend_auto_save: Option<Rc<dyn Fn()>>,
    pub finished: Option<Rc<dyn Fn()>>,
    pub report_error: Option<Rc<dyn Fn(String)>>,
}

#[derive(Clone)]
pub struct MemoPad {
    inner: Rc<MemoInner>,
}

struct MemoInner {
    suspended: Cell<bool>,
    save_ok: Cell<bool>,
    reloads: Cell<u32>,
    on_save: RefCell<Option<Rc<dyn Fn()>>>,
}

impl MemoPad {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(MemoInner {
                suspended: Cell::new(false),
                save_ok: Cell::new(true),
                reloads: Cell::new(0),
                on_save: RefCell::new(None),
            }),
        }
    }

    pub fn set_save_ok(&self, ok: bool) {
        self.inner.save_ok.set(ok);
    }

    pub fn set_on_save(&self, hook: Option<Rc<dyn Fn()>>) {
        *self.inner.on_save.borrow_mut() = hook;
    }

    pub fn suspended(&self) -> bool {
        self.inner.suspended.get()
    }

    pub fn set_suspended(&self, suspended: bool) {
        self.inner.suspended.set(suspended);
    }

    pub fn reloads(&self) -> u32 {
        self.inner.reloads.get()
    }

    pub fn save_now(&self) -> bool {
        let hook = self.inner.on_save.borrow().clone();
        if let Some(hook) = hook {
            hook();
        }
        self.inner.save_ok.get()
    }

    pub fn prepare_for_workspace_reload(&self) -> bool {
        self.inner
            .reloads
            .set(self.inner.reloads.get().saturating_add(1));
        true
    }
}

impl Default for MemoPad {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct HistoryCommands {
    inner: Rc<Inner>,
}

#[cfg(test)]
#[derive(Clone)]
struct HistoryWeak {
    inner: Weak<Inner>,
}

struct Inner {
    history: RefCell<Option<Rc<WorkspaceHistory>>>,
    packages: RefCell<ProfilePackageController>,
    package_alive: Rc<Cell<bool>>,
    host: CommandHost,
    alive: Cell<bool>,
    owner: Cell<bool>,
    busy: Cell<bool>,
    epoch: Cell<u64>,
    ending: Cell<bool>,
    packages_paused: Cell<bool>,
    activity_shown: Cell<bool>,
    pending_finished: Cell<bool>,
    memo_was_suspended: Cell<bool>,
    gate: Rc<Cell<i32>>,
    activity: RefCell<Option<Activity>>,
    memo: RefCell<Option<Rc<MemoPad>>>,
    shots: Rc<RefCell<Vec<Rc<dyn Fn()>>>>,
    self_weak: RefCell<Weak<Inner>>,
}

struct Activity {
    gate: Rc<Cell<i32>>,
}

impl Activity {
    fn acquire(gate: Rc<Cell<i32>>) -> Self {
        gate.set(gate.get().saturating_add(1));
        Self { gate }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        self.gate.set(self.gate.get().saturating_sub(1));
    }
}

enum Op {
    Push,
    Undo,
    Redo,
}

impl HistoryCommands {
    pub fn open(packages: ProfilePackageController, host: CommandHost) -> Self {
        let package_alive = packages.lifetime_flag();
        let inner = Rc::new(Inner {
            history: RefCell::new(None),
            packages: RefCell::new(packages),
            package_alive,
            host,
            alive: Cell::new(true),
            owner: Cell::new(true),
            busy: Cell::new(false),
            epoch: Cell::new(0),
            ending: Cell::new(false),
            packages_paused: Cell::new(false),
            activity_shown: Cell::new(false),
            pending_finished: Cell::new(false),
            memo_was_suspended: Cell::new(false),
            gate: Rc::new(Cell::new(0)),
            activity: RefCell::new(None),
            memo: RefCell::new(None),
            shots: Rc::new(RefCell::new(Vec::new())),
            self_weak: RefCell::new(Weak::new()),
        });
        *inner.self_weak.borrow_mut() = Rc::downgrade(&inner);
        let history = Rc::new(WorkspaceHistory::new(
            history_host(&inner),
            &std::env::temp_dir(),
        ));
        let pump = Rc::downgrade(&inner);
        history.set_pump(Some(Rc::new(move || {
            if let Some(inner) = pump.upgrade() {
                inner.drain();
            }
        })));
        *inner.history.borrow_mut() = Some(history);
        Self { inner }
    }

    pub fn gate_count(&self) -> i32 {
        self.inner.gate.get()
    }

    pub fn is_busy(&self) -> bool {
        self.inner
            .history
            .borrow()
            .as_ref()
            .map(|history| history.is_busy())
            .unwrap_or(false)
    }

    pub fn is_preparing(&self) -> bool {
        self.inner
            .history
            .borrow()
            .as_ref()
            .map(|history| history.is_preparing())
            .unwrap_or(false)
    }

    pub fn last_error(&self) -> String {
        self.inner
            .history
            .borrow()
            .as_ref()
            .map(|history| history.last_error())
            .unwrap_or_default()
    }

    pub fn retire(&self) {
        self.inner.retire();
    }

    pub fn set_owner(&self, present: bool) {
        self.inner.owner.set(present);
    }

    pub fn owner_present(&self) -> bool {
        self.inner.owner.get()
    }

    pub fn kill_package(&self) {
        self.inner.package_alive.set(false);
    }

    pub fn with_packages<T>(&self, body: impl FnOnce(&mut ProfilePackageController) -> T) -> T {
        body(&mut self.inner.packages.borrow_mut())
    }

    pub fn set_package_pump(&self, pump: Option<Rc<dyn Fn()>>) {
        self.inner.packages.borrow_mut().set_local_pump(pump);
    }

    pub fn push(&self, reason: &str) -> bool {
        self.inner.run(Op::Push, reason)
    }

    pub fn undo(&self) -> bool {
        self.inner.run(Op::Undo, "")
    }

    pub fn redo(&self) -> bool {
        self.inner.run(Op::Redo, "")
    }

    pub fn drain(&self) {
        self.inner.drain();
    }

    #[cfg(test)]
    fn downgrade(&self) -> HistoryWeak {
        HistoryWeak {
            inner: Rc::downgrade(&self.inner),
        }
    }
}

#[cfg(test)]
impl HistoryWeak {
    fn upgrade(&self) -> Option<Rc<Inner>> {
        self.inner.upgrade()
    }

    fn retire(&self) {
        if let Some(inner) = self.upgrade() {
            inner.retire();
        }
    }

    fn set_owner(&self, present: bool) {
        if let Some(inner) = self.upgrade() {
            inner.owner.set(present);
        }
    }

    fn kill_package(&self) {
        if let Some(inner) = self.upgrade() {
            inner.package_alive.set(false);
        }
    }

    fn is_busy(&self) -> bool {
        self.upgrade()
            .map(|inner| {
                inner
                    .history
                    .borrow()
                    .as_ref()
                    .map(|history| history.is_busy())
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    fn is_preparing(&self) -> bool {
        self.upgrade()
            .map(|inner| {
                inner
                    .history
                    .borrow()
                    .as_ref()
                    .map(|history| history.is_preparing())
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    fn defer(&self, shot: impl Fn() + 'static) {
        if let Some(inner) = self.upgrade() {
            inner.shots.borrow_mut().push(Rc::new(shot));
        }
    }
}

impl Inner {
    fn current(&self) -> bool {
        self.alive.get() && self.owner.get() && self.package_alive.get()
    }

    fn retire(&self) {
        if !self.alive.replace(false) {
            return;
        }
        self.pending_finished.set(false);
        self.shots.borrow_mut().clear();
        self.end();
    }

    fn begin(&self) -> bool {
        if !self.current() {
            return false;
        }
        if let Some(can) = self.host.can_begin.clone() {
            let allowed = can();
            if !allowed || !self.current() {
                return false;
            }
        }
        *self.activity.borrow_mut() = Some(Activity::acquire(Rc::clone(&self.gate)));
        self.activity_shown.set(true);
        if let Some(suspend) = self.host.suspend_auto_save.clone() {
            suspend();
        }
        if !self.current() {
            return false;
        }
        if let Some(finder) = self.host.memo.clone() {
            if let Some(memo) = finder() {
                let saved = memo.save_now();
                if !saved || !self.current() {
                    return false;
                }
                self.memo_was_suspended.set(memo.suspended());
                memo.set_suspended(true);
                *self.memo.borrow_mut() = Some(memo);
            }
        }
        if !self.current() {
            return false;
        }
        let paused = {
            let mut packages = self.packages.borrow_mut();
            let waited = packages.pause_and_wait();
            waited && self.package_alive.get()
        };
        self.packages_paused.set(paused);
        if !self.current() {
            self.end();
            return false;
        }
        paused
    }

    fn end(&self) {
        if self.ending.replace(true) {
            return;
        }
        let resume_package = self.packages_paused.replace(false);
        let memo = self.memo.borrow_mut().take();
        let previous = self.memo_was_suspended.get();
        if resume_package && self.package_alive.get() {
            self.packages.borrow_mut().resume();
        }
        if let Some(memo) = memo {
            memo.set_suspended(previous);
        }
        self.activity.borrow_mut().take();
        if self.activity_shown.replace(false) && self.current() {
            self.pending_finished.set(true);
        }
        self.ending.set(false);
    }

    fn finish(&self) {
        if !self.pending_finished.get() || !self.current() {
            return;
        }
        self.pending_finished.set(false);
        let Some(callback) = self.host.finished.clone() else {
            return;
        };
        let epoch = self.epoch.get();
        let weak = self.self_weak.borrow().clone();
        self.shots.borrow_mut().push(Rc::new(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if inner.current() && !inner.busy.get() && inner.epoch.get() == epoch {
                callback();
            }
        }));
    }

    fn drain(&self) {
        let pending = self.shots.borrow_mut().split_off(0);
        for shot in pending {
            shot();
        }
    }

    fn run(&self, op: Op, reason: &str) -> bool {
        if !self.current() || self.busy.get() {
            return false;
        }
        self.busy.set(true);
        self.epoch.set(self.epoch.get().saturating_add(1));
        let history = self.history.borrow().clone();
        let (applied, error) = match history {
            Some(history) => {
                let applied = match op {
                    Op::Push => history.push(reason),
                    Op::Undo => history.undo(),
                    Op::Redo => history.redo(),
                };
                let error = history.last_error();
                (applied, error)
            }
            None => (false, String::new()),
        };
        let result = applied && (!matches!(op, Op::Push) || self.current());
        if !applied && !error.is_empty() && self.current() {
            if let Some(report) = self.host.report_error.clone() {
                report(error);
            }
        }
        self.busy.set(false);
        self.finish();
        result
    }
}

fn history_host(inner: &Rc<Inner>) -> HistoryHost {
    let validate_weak = Rc::downgrade(inner);
    let paths_weak = Rc::downgrade(inner);
    let begin_weak = Rc::downgrade(inner);
    let end_weak = Rc::downgrade(inner);
    let prepare_weak = Rc::downgrade(inner);
    let restored_weak = Rc::downgrade(inner);
    HistoryHost {
        validate: Some(Rc::new(move || {
            let Some(inner) = validate_weak.upgrade() else {
                return false;
            };
            if !inner.current() {
                return false;
            }
            let allowed = inner
                .host
                .validate
                .as_ref()
                .map(|query| query())
                .unwrap_or(true);
            inner.current() && allowed
        })),
        paths: Some(Rc::new(move |reason| {
            let Some(inner) = paths_weak.upgrade() else {
                return empty_paths();
            };
            if !inner.current() {
                return empty_paths();
            }
            let paths = inner
                .host
                .paths
                .as_ref()
                .map(|paths| paths(reason))
                .unwrap_or_else(empty_paths);
            if !inner.current() {
                return empty_paths();
            }
            paths
        })),
        begin: Some(Rc::new(move |_workspace| {
            begin_weak
                .upgrade()
                .map(|inner| inner.begin())
                .unwrap_or(false)
        })),
        end: Some(Rc::new(move || {
            if let Some(inner) = end_weak.upgrade() {
                inner.end();
            }
        })),
        prepare: Some(Rc::new(move |restoring| {
            let Some(inner) = prepare_weak.upgrade() else {
                return false;
            };
            if !inner.current() {
                return false;
            }
            let prepared = inner
                .host
                .prepare
                .as_ref()
                .map(|prepare| prepare(restoring))
                .unwrap_or(false);
            inner.current() && prepared
        })),
        restored: Some(Rc::new(move |scope, profile| {
            let Some(inner) = restored_weak.upgrade() else {
                return;
            };
            if !inner.current() {
                return;
            }
            if scope == HistoryScope::Workspace {
                if let Some(finder) = inner.host.memo.clone() {
                    if let Some(memo) = finder() {
                        memo.prepare_for_workspace_reload();
                    }
                }
            }
            if !inner.current() {
                return;
            }
            if let Some(restored) = inner.host.restored.clone() {
                restored(scope, profile);
            }
        })),
    }
}

fn empty_paths() -> HistoryPaths {
    HistoryPaths {
        data_root: PathBuf::new(),
        profiles_directory: PathBuf::new(),
        library_directory: PathBuf::new(),
        profile_id: String::new(),
        project_path: PathBuf::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::thread;
    use std::time::{Duration, Instant};

    fn fail(message: &str) -> bool {
        eprintln!("History commands FAILED: {message}");
        false
    }

    fn spin_until(mut ready: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if ready() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    struct Tree {
        root: PathBuf,
        paths: HistoryPaths,
        project: PathBuf,
        library_file: PathBuf,
        first: Vec<u8>,
        second: Vec<u8>,
    }

    impl Tree {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "pipbong-history-commands-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let profiles = root.join("profiles");
            let library = root.join("featureLibrary");
            let profile = profiles.join("one");
            let project = profile.join("project.json");
            let library_file = library.join("entry.json");
            let first = br#"{"version":1,"features":[],"targetWindowTitle":"one"}"#.to_vec();
            let second = br#"{"version":1,"features":[],"targetWindowTitle":"two"}"#.to_vec();
            fs::create_dir_all(&profile).expect("profile dir");
            fs::create_dir_all(&library).expect("library dir");
            fs::write(&project, &first).expect("project");
            fs::write(&library_file, b"before").expect("library");
            let paths = HistoryPaths {
                data_root: root.clone(),
                profiles_directory: profiles,
                library_directory: library,
                profile_id: "one".to_string(),
                project_path: project.clone(),
            };
            Self {
                root,
                paths,
                project,
                library_file,
                first,
                second,
            }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn fast_packages() -> ProfilePackageController {
        ProfilePackageController::new(|_source, _package| true)
    }

    fn paths_of(tree: &Tree) -> Rc<dyn Fn(&str) -> HistoryPaths> {
        let paths = tree.paths.clone();
        Rc::new(move |_reason| paths.clone())
    }

    fn ready_host(tree: &Tree) -> CommandHost {
        CommandHost {
            paths: Some(paths_of(tree)),
            prepare: Some(Rc::new(|_restoring| true)),
            ..CommandHost::default()
        }
    }

    #[test]
    fn history_commands_match_the_scripted_checks() {
        if !activity_releases_once() {
            return;
        }
        if !reason_stays_frozen() {
            return;
        }
        if !validate_stops_retired_preparation() {
            return;
        }
        if !retirement_stops_each_boundary() {
            return;
        }
        if !failed_save_reports_once() {
            return;
        }
        if !retired_finish_does_not_publish() {
            return;
        }
        if !only_the_latest_finish_publishes() {
            return;
        }
        if !memo_suspension_is_borrowed() {
            return;
        }
        if !outer_package_pause_is_kept() {
            return;
        }
        if !nested_wait_can_retire() {
            return;
        }
        if !idle_wait_stops_when_the_package_dies() {
            return;
        }
        if !undo_can_retire_during_copy() {
            return;
        }
        if !in_flight_restore_stays_committed() {
            return;
        }
        if !committed_restore_survives_retirement() {
            return;
        }
    }

    fn activity_releases_once() -> bool {
        let gate = Rc::new(Cell::new(0));
        {
            let activity = Activity::acquire(Rc::clone(&gate));
            if gate.get() != 1 {
                return fail("activity did not block hotkeys");
            }
            drop(activity);
        }
        if gate.get() != 0 {
            return fail("dropping the activity left hotkeys blocked");
        }
        true
    }

    fn reason_stays_frozen() -> bool {
        let tree = Tree::new();
        let reason = Rc::new(RefCell::new(String::from("feature-add")));
        let mut direct = CommandHost::default();
        direct.paths = Some(paths_of(&tree));
        direct.prepare = Some(Rc::new({
            let reason = Rc::clone(&reason);
            move |restoring| {
                if !restoring {
                    *reason.borrow_mut() = String::from("profile-edit");
                }
                true
            }
        }));
        let history = WorkspaceHistory::new(
            HistoryHost {
                paths: direct.paths.clone(),
                prepare: direct.prepare.clone(),
                ..HistoryHost::default()
            },
            &std::env::temp_dir(),
        );
        let text = reason.borrow().clone();
        if !history.push(&text) {
            return fail("direct save did not keep the copied reason");
        }
        fs::write(&tree.project, &tree.second).expect("rewrite");
        fs::write(&tree.library_file, b"after").expect("library");
        if !history.undo() {
            return fail("direct undo did not restore the project");
        }
        if fs::read(&tree.project).ok().as_deref() != Some(tree.first.as_slice()) {
            return fail("direct undo restored the widened reason");
        }
        if fs::read(&tree.library_file).ok().as_deref() != Some(b"after") {
            return fail("a feature undo rewrote the library");
        }

        *reason.borrow_mut() = String::from("feature-add");
        fs::write(&tree.project, &tree.first).expect("reset project");
        let mut host = ready_host(&tree);
        host.prepare = direct.prepare.clone();
        let commands = HistoryCommands::open(fast_packages(), host);
        let text = reason.borrow().clone();
        if !commands.push(&text) {
            return fail("command save did not keep the copied reason");
        }
        fs::write(&tree.project, &tree.second).expect("rewrite");
        fs::write(&tree.library_file, b"after").expect("library");
        if !commands.undo() {
            return fail("command undo did not restore the project");
        }
        if fs::read(&tree.project).ok().as_deref() != Some(tree.first.as_slice()) {
            return fail("command undo restored the widened reason");
        }
        if fs::read(&tree.library_file).ok().as_deref() != Some(b"after") {
            return fail("a command undo rewrote the library");
        }
        true
    }

    fn validate_stops_retired_preparation() -> bool {
        let tree = Tree::new();
        let valid = Rc::new(Cell::new(true));
        let prepared = Rc::new(Cell::new(false));
        let history = WorkspaceHistory::new(
            HistoryHost {
                validate: Some(Rc::new({
                    let valid = Rc::clone(&valid);
                    move || valid.get()
                })),
                begin: Some(Rc::new({
                    let valid = Rc::clone(&valid);
                    move |_workspace| {
                        valid.set(false);
                        true
                    }
                })),
                prepare: Some(Rc::new({
                    let prepared = Rc::clone(&prepared);
                    move |_restoring| {
                        prepared.set(true);
                        true
                    }
                })),
                paths: Some(paths_of(&tree)),
                ..HistoryHost::default()
            },
            &std::env::temp_dir(),
        );
        if history.push("feature-add") {
            return fail("a retired validation still saved");
        }
        if prepared.get() {
            return fail("preparation ran after validation retired");
        }
        if history.undo_count() != 0 {
            return fail("a rejected save left an undo");
        }
        true
    }

    fn take_commands(slot: &Rc<RefCell<Option<HistoryCommands>>>) -> Option<HistoryCommands> {
        slot.borrow().clone()
    }

    fn retirement_stops_each_boundary() -> bool {
        let boundaries = ["begin", "suspend", "memo", "prepare", "paths", "owner"];
        for boundary in boundaries {
            if !one_boundary_retires(boundary) {
                return false;
            }
        }
        true
    }

    fn one_boundary_retires(boundary: &str) -> bool {
        let tree = Tree::new();
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let errors = Rc::new(Cell::new(0));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let retire_now: Rc<dyn Fn()> = Rc::new({
            let slot = Rc::clone(&slot);
            let weak_slot = Rc::clone(&weak_slot);
            move || {
                if let Some(weak) = weak_slot.borrow().clone() {
                    weak.retire();
                }
                slot.borrow_mut().take();
            }
        });
        let mut host = ready_host(&tree);
        host.report_error = Some(Rc::new({
            let errors = Rc::clone(&errors);
            move |_error| {
                errors.set(errors.get() + 1);
            }
        }));
        match boundary {
            "begin" => {
                host.can_begin = Some(Rc::new({
                    let retire_now = retire_now.clone();
                    move || {
                        retire_now();
                        false
                    }
                }));
            }
            "suspend" => {
                host.suspend_auto_save = Some(Rc::new({
                    let retire_now = retire_now.clone();
                    move || retire_now()
                }));
            }
            "memo" => {
                let memo = Rc::new(MemoPad::new());
                memo.set_on_save(Some(Rc::new({
                    let retire_now = retire_now.clone();
                    move || retire_now()
                })));
                host.memo = Some(Rc::new(move || Some(Rc::clone(&memo))));
            }
            "prepare" => {
                host.prepare = Some(Rc::new({
                    let retire_now = retire_now.clone();
                    move |_restoring| {
                        retire_now();
                        true
                    }
                }));
            }
            "paths" => {
                host.paths = Some(Rc::new({
                    let retire_now = retire_now.clone();
                    let paths = tree.paths.clone();
                    move |_reason| {
                        retire_now();
                        paths.clone()
                    }
                }));
            }
            "owner" => {
                host.prepare = Some(Rc::new({
                    let weak_slot = Rc::clone(&weak_slot);
                    move |_restoring| {
                        if let Some(weak) = weak_slot.borrow().clone() {
                            weak.set_owner(false);
                        }
                        true
                    }
                }));
            }
            _ => return fail("unknown retirement boundary"),
        }
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands);
        let Some(commands) = take_commands(&slot) else {
            return fail("the command was missing before it started");
        };
        if commands.push("feature-add") {
            return fail("a retired command still saved");
        }
        if boundary == "owner" {
            if commands.owner_present() {
                return fail("a closed owner was still present");
            }
        } else if slot.borrow().is_some() {
            return fail("a retired command was still published");
        }
        if errors.get() != 0 {
            return fail("a retired command reported an error");
        }
        if commands.gate_count() != 0 {
            return fail("a retired command left hotkeys blocked");
        }
        true
    }

    fn failed_save_reports_once() -> bool {
        let tree = Tree::new();
        let errors = Rc::new(Cell::new(0));
        let nested = Rc::new(Cell::new(0));
        let mode = Rc::new(Cell::new(0u8));
        let copied = Rc::new(RefCell::new(String::new()));
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let owner = Rc::new(Cell::new(true));
        let mut host = ready_host(&tree);
        host.prepare = Some(Rc::new(|_restoring| false));
        host.report_error = Some(Rc::new({
            let errors = Rc::clone(&errors);
            let nested = Rc::clone(&nested);
            let mode = Rc::clone(&mode);
            let copied = Rc::clone(&copied);
            let slot = Rc::clone(&slot);
            let weak_slot = Rc::clone(&weak_slot);
            let owner = Rc::clone(&owner);
            move |error| {
                errors.set(errors.get() + 1);
                match mode.get() {
                    0 => {
                        let Some(commands) = slot.borrow().clone() else {
                            nested.set(-1);
                            return;
                        };
                        if !commands.push("feature-add") {
                            nested.set(nested.get() + 1);
                        }
                        if !commands.undo() {
                            nested.set(nested.get() + 1);
                        }
                    }
                    1 => {
                        *copied.borrow_mut() = error.clone();
                        if let Some(weak) = weak_slot.borrow().clone() {
                            weak.retire();
                        }
                        owner.set(false);
                        slot.borrow_mut().take();
                        if *copied.borrow() != error {
                            nested.set(-1);
                        }
                    }
                    _ => {}
                }
            }
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands.clone());
        if commands.push("feature-add") {
            return fail("a failed save was treated as finished");
        }
        if errors.get() != 1 || nested.get() != 2 {
            return fail("a failed save did not block the next command");
        }
        mode.set(2);
        if commands.undo() {
            return fail("an empty undo looked successful");
        }
        if errors.get() != 1 || !commands.last_error().is_empty() {
            return fail("an empty undo reported the old failure again");
        }
        mode.set(1);
        if commands.push("feature-add") {
            return fail("the second failed save was treated as finished");
        }
        if errors.get() != 2 || nested.get() < 0 || slot.borrow().is_some() || owner.get() {
            return fail("the reported failure changed after the command retired");
        }
        if copied.borrow().is_empty() {
            return fail("the reported failure was empty");
        }
        true
    }

    fn retired_finish_does_not_publish() -> bool {
        let tree = Tree::new();
        let finished = Rc::new(Cell::new(0));
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let mut host = ready_host(&tree);
        host.finished = Some(Rc::new({
            let finished = Rc::clone(&finished);
            move || {
                finished.set(finished.get() + 1);
            }
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands.clone());
        if !commands.push("feature-add") {
            return fail("the successful save did not finish");
        }
        if let Some(weak) = weak_slot.borrow().clone() {
            weak.retire();
        }
        slot.borrow_mut().take();
        commands.drain();
        if finished.get() != 0 || commands.gate_count() != 0 {
            return fail("a retired command published its finish");
        }
        true
    }

    fn only_the_latest_finish_publishes() -> bool {
        let tree = Tree::new();
        let finished = Rc::new(Cell::new(0));
        let mut host = ready_host(&tree);
        host.finished = Some(Rc::new({
            let finished = Rc::clone(&finished);
            move || {
                finished.set(finished.get() + 1);
            }
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        if !commands.push("feature-add") || !commands.push("feature-edit") {
            return fail("two saves did not both finish");
        }
        commands.drain();
        if finished.get() != 1 {
            return fail("an older finish was published with the latest one");
        }
        true
    }

    fn memo_suspension_is_borrowed() -> bool {
        let tree = Tree::new();
        let memo = Rc::new(MemoPad::new());
        memo.set_suspended(true);
        let mut host = ready_host(&tree);
        host.memo = Some(Rc::new({
            let memo = Rc::clone(&memo);
            move || Some(Rc::clone(&memo))
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        if !commands.push("feature-add") || !memo.suspended() {
            return fail("an existing memo pause was cleared");
        }
        memo.set_suspended(false);
        if !commands.push("feature-edit") || memo.suspended() {
            return fail("the command left the memo paused");
        }
        true
    }

    fn outer_package_pause_is_kept() -> bool {
        let tree = Tree::new();
        let packed = Arc::new(AtomicU32::new(0));
        let packages = ProfilePackageController::new({
            let packed = Arc::clone(&packed);
            move |_source, _package| {
                packed.fetch_add(1, Ordering::Relaxed);
                true
            }
        });
        let commands = HistoryCommands::open(packages, ready_host(&tree));
        let paused = commands.with_packages(|packages| packages.pause_and_wait());
        if !paused || !commands.push("feature-add") {
            return fail("the save did not finish under an outer pause");
        }
        commands.with_packages(|packages| packages.schedule("outer-src", "outer-pkg"));
        if packed.load(Ordering::Relaxed) != 0 {
            return fail("another owner's pause was released");
        }
        commands.with_packages(|packages| packages.resume());
        if !spin_until(|| packed.load(Ordering::Relaxed) == 1) {
            return fail("releasing the outer pause did not run its one copy");
        }
        true
    }

    fn nested_wait_can_retire() -> bool {
        if !one_nested_wait(false) {
            return false;
        }
        one_nested_wait(true)
    }

    fn one_nested_wait(kill_package: bool) -> bool {
        let tree = Tree::new();
        let packed = Arc::new(AtomicU32::new(0));
        let (sender, receiver) = mpsc::channel::<()>();
        let release = Arc::new(Mutex::new(Some(sender)));
        let wait = Arc::new(Mutex::new(receiver));
        let block = Arc::new(AtomicBool::new(true));
        let packages = ProfilePackageController::new({
            let packed = Arc::clone(&packed);
            let wait = Arc::clone(&wait);
            let block = Arc::clone(&block);
            move |_source, _package| {
                if block.load(Ordering::Relaxed) {
                    if let Ok(guard) = wait.lock() {
                        let _ = guard.recv();
                    }
                }
                packed.fetch_add(1, Ordering::Relaxed);
                true
            }
        });
        let commands = HistoryCommands::open(packages, ready_host(&tree));
        let weak = commands.downgrade();
        let started = Arc::new(AtomicBool::new(false));
        let release_for_pump = Arc::clone(&release);
        let started_for_pump = Arc::clone(&started);
        let block_for_pump = Arc::clone(&block);
        commands.set_package_pump(Some(Rc::new(move || {
            if !started_for_pump.swap(true, Ordering::Relaxed) {
                if let Ok(mut slot) = release_for_pump.lock() {
                    if let Some(sender) = slot.take() {
                        let _ = sender.send(());
                    }
                }
                block_for_pump.store(false, Ordering::Relaxed);
                if kill_package {
                    weak.kill_package();
                } else {
                    weak.retire();
                }
            }
        })));
        commands.with_packages(|packages| {
            packages.schedule("blocked-src", "blocked-pkg");
            packages.poll();
        });
        if commands.push("feature-add") {
            return fail("a command retired during the package wait still saved");
        }
        if commands.gate_count() != 0 {
            return fail("the package wait left hotkeys blocked");
        }
        if !spin_until(|| packed.load(Ordering::Relaxed) >= 1) {
            return fail("the blocked package copy never finished");
        }
        if !kill_package {
            commands.with_packages(|packages| {
                packages.schedule("later-src", "later-pkg");
                packages.poll();
            });
            if !spin_until(|| packed.load(Ordering::Relaxed) >= 2) {
                return fail("a live package did not copy again");
            }
        }
        true
    }

    fn idle_wait_stops_when_the_package_dies() -> bool {
        for pack_now in [false, true] {
            let present = Rc::new(Cell::new(true));
            let mut packages = ProfilePackageController::new(|_source, _package| {
                thread::sleep(Duration::from_millis(40));
                true
            });
            let flag = packages.lifetime_flag();
            let present_for_pump = Rc::clone(&present);
            let flag_for_pump = Rc::clone(&flag);
            packages.set_local_pump(Some(Rc::new(move || {
                flag_for_pump.set(false);
                present_for_pump.set(false);
            })));
            let stopped = if pack_now {
                !packages.pack_now("src", "pkg")
            } else {
                packages.schedule("src", "pkg");
                !packages.wait_for_idle(Duration::from_secs(2))
            };
            if !stopped || present.get() {
                return fail("an idle package wait continued after the package died");
            }
            thread::sleep(Duration::from_millis(50));
        }
        true
    }

    fn queue_retire_during_copy(
        paths: HistoryPaths,
        arm: &Rc<Cell<bool>>,
        retired: &Rc<Cell<bool>>,
        slot: &Rc<RefCell<Option<HistoryCommands>>>,
        weak_slot: &Rc<RefCell<Option<HistoryWeak>>>,
    ) -> Rc<dyn Fn(&str) -> HistoryPaths> {
        let arm = Rc::clone(arm);
        let retired = Rc::clone(retired);
        let slot = Rc::clone(slot);
        let weak_slot = Rc::clone(weak_slot);
        Rc::new(move |_reason| {
            if arm.get() {
                let retired = Rc::clone(&retired);
                let slot = Rc::clone(&slot);
                if let Some(weak) = weak_slot.borrow().clone() {
                    let shot = weak.clone();
                    weak.defer(move || {
                        if shot.is_busy() && !shot.is_preparing() {
                            retired.set(true);
                            shot.retire();
                            slot.borrow_mut().take();
                        }
                    });
                }
            }
            paths.clone()
        })
    }

    fn undo_can_retire_during_copy() -> bool {
        let tree = Tree::new();
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let arm = Rc::new(Cell::new(false));
        let retired = Rc::new(Cell::new(false));
        let errors = Rc::new(Cell::new(0));
        let mut host = ready_host(&tree);
        host.report_error = Some(Rc::new({
            let errors = Rc::clone(&errors);
            move |_error| {
                errors.set(errors.get() + 1);
            }
        }));
        host.paths = Some(queue_retire_during_copy(
            tree.paths.clone(),
            &arm,
            &retired,
            &slot,
            &weak_slot,
        ));
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands.clone());
        if !commands.push("profile-edit") {
            return fail("the workspace save did not finish");
        }
        arm.set(true);
        if commands.push("profile-edit") {
            return fail("a save that retired during the copy still finished");
        }
        if !retired.get() || slot.borrow().is_some() || errors.get() != 0 {
            return fail("the copy did not retire the command");
        }
        if commands.gate_count() != 0 {
            return fail("the copy left hotkeys blocked");
        }
        true
    }

    fn in_flight_restore_stays_committed() -> bool {
        let tree = Tree::new();
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let arm = Rc::new(Cell::new(false));
        let retired = Rc::new(Cell::new(false));
        let restored = Rc::new(Cell::new(0));
        let mut host = ready_host(&tree);
        host.paths = Some(queue_retire_during_copy(
            tree.paths.clone(),
            &arm,
            &retired,
            &slot,
            &weak_slot,
        ));
        host.restored = Some(Rc::new({
            let restored = Rc::clone(&restored);
            move |_scope, _profile| {
                restored.set(restored.get() + 1);
            }
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands.clone());
        if !commands.push("feature-add") {
            return fail("the save before an in-flight restore did not finish");
        }
        fs::write(&tree.project, &tree.second).expect("rewrite");
        arm.set(true);
        if !commands.undo() {
            return fail("an in-flight restore did not stay committed");
        }
        if restored.get() != 0 || !retired.get() || slot.borrow().is_some() {
            return fail("an in-flight restore published after it retired");
        }
        if fs::read(&tree.project).ok().as_deref() != Some(tree.first.as_slice()) {
            return fail("an in-flight restore did not put the project back");
        }
        if commands.gate_count() != 0 {
            return fail("an in-flight restore left hotkeys blocked");
        }
        true
    }

    fn committed_restore_survives_retirement() -> bool {
        let tree = Tree::new();
        let slot: Rc<RefCell<Option<HistoryCommands>>> = Rc::new(RefCell::new(None));
        let weak_slot: Rc<RefCell<Option<HistoryWeak>>> = Rc::new(RefCell::new(None));
        let restored = Rc::new(Cell::new(0));
        let mut host = ready_host(&tree);
        host.restored = Some(Rc::new({
            let restored = Rc::clone(&restored);
            let slot = Rc::clone(&slot);
            let weak_slot = Rc::clone(&weak_slot);
            move |_scope, _profile| {
                restored.set(restored.get() + 1);
                if let Some(weak) = weak_slot.borrow().clone() {
                    weak.retire();
                }
                slot.borrow_mut().take();
            }
        }));
        let commands = HistoryCommands::open(fast_packages(), host);
        *weak_slot.borrow_mut() = Some(commands.downgrade());
        *slot.borrow_mut() = Some(commands.clone());
        if !commands.push("feature-add") {
            return fail("the save before restore did not finish");
        }
        fs::write(&tree.project, &tree.second).expect("rewrite");
        if !commands.undo() {
            return fail("a committed restore was discarded");
        }
        if restored.get() != 1 || slot.borrow().is_some() {
            return fail("the committed restore did not retire after publishing");
        }
        if fs::read(&tree.project).ok().as_deref() != Some(tree.first.as_slice()) {
            return fail("the committed restore did not put the project back");
        }
        if commands.gate_count() != 0 {
            return fail("the committed restore left hotkeys blocked");
        }
        true
    }
}
