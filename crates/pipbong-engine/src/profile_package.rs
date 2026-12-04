//! Debounced profile packages. A request keeps the latest source for each
//! archive and runs one seal at a time. The 5 second debounce is the timer
//! that `schedule` arms; idle and explicit seals stop that timer and start
//! the queued job themselves. A worker owns only the copied packer and the
//! source and archive names, so dropping the controller does not stop a seal
//! that already started.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static LOCKED_ARCHIVES: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
static TEMP_SERIAL: AtomicU64 = AtomicU64::new(1);

fn locks() -> std::sync::MutexGuard<'static, Option<HashSet<PathBuf>>> {
    LOCKED_ARCHIVES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

fn archive_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Refuse the final replace of this archive. The previous bytes stay in place.
pub fn lock_archive(path: &Path) {
    locks()
        .get_or_insert_with(HashSet::new)
        .insert(archive_key(path));
}

pub fn unlock_archive(path: &Path) {
    if let Some(locked) = locks().as_mut() {
        locked.remove(&archive_key(path));
    }
}

fn archive_locked(path: &Path) -> bool {
    locks()
        .as_ref()
        .is_some_and(|locked| locked.contains(&archive_key(path)))
}

fn run_tar(args: &[String]) -> bool {
    Command::new("tar")
        .args(args)
        .status()
        .is_ok_and(|status| status.success())
}

/// Pack a profile folder. Recovery history is left out. A locked destination
/// keeps the previous archive.
pub fn pack_directory(source: &Path, package: &Path) -> bool {
    if !source.is_dir() {
        return false;
    }
    if let Some(parent) = package.parent() {
        if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = package.with_file_name(format!(
        ".{}.tmp-{serial}.tar",
        package.file_name().unwrap_or_default().to_string_lossy()
    ));
    let packed = run_tar(&[
        "--exclude=*.history".to_string(),
        "-cf".to_string(),
        temp.to_string_lossy().into_owned(),
        "-C".to_string(),
        source.to_string_lossy().into_owned(),
        ".".to_string(),
    ]);
    if !packed {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if archive_locked(package) {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    let replaced = std::fs::rename(&temp, package).is_ok();
    if !replaced {
        let _ = std::fs::remove_file(&temp);
    }
    replaced
}

pub fn unpack_to_directory(package: &Path, destination: &Path) -> bool {
    if !package.is_file() || std::fs::create_dir_all(destination).is_err() {
        return false;
    }
    run_tar(&[
        "-xf".to_string(),
        package.to_string_lossy().into_owned(),
        "-C".to_string(),
        destination.to_string_lossy().into_owned(),
    ])
}

struct Inflight {
    result: Receiver<bool>,
}

/// Serial profile-package jobs. Pending requests are keyed by the archive.
pub struct ProfilePackageController {
    packer: Arc<dyn Fn(&str, &str) -> bool + Send + Sync>,
    pump: Arc<dyn Fn() + Send + Sync>,
    local_pump: Option<Rc<dyn Fn()>>,
    pending: BTreeMap<String, String>,
    inflight: Option<Inflight>,
    pause: i32,
    busy: bool,
    last_result: bool,
    alive: Rc<Cell<bool>>,
}

impl ProfilePackageController {
    pub fn new<F>(packer: F) -> Self
    where
        F: Fn(&str, &str) -> bool + Send + Sync + 'static,
    {
        Self {
            packer: Arc::new(packer),
            pump: Arc::new(|| {}),
            local_pump: None,
            pending: BTreeMap::new(),
            inflight: None,
            pause: 0,
            busy: false,
            last_result: true,
            alive: Rc::new(Cell::new(true)),
        }
    }

    pub fn set_local_pump(&mut self, pump: Option<Rc<dyn Fn()>>) {
        self.local_pump = pump;
    }

    pub fn lifetime_flag(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.alive)
    }

    pub fn retire(&self) {
        self.alive.set(false);
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn poll(&mut self) {
        self.dispatch(false);
    }

    pub fn set_pump<F>(&mut self, pump: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.pump = Arc::new(pump);
    }

    pub fn schedule(&mut self, source: &str, package: &str) {
        if source.is_empty() || package.is_empty() {
            return;
        }
        self.pending.insert(package.to_string(), source.to_string());
    }

    fn dispatch(&mut self, while_paused: bool) {
        if self.busy || (!while_paused && self.pause > 0) || self.pending.is_empty() {
            return;
        }
        let (package, source) = match self.pending.iter().next() {
            Some((package, source)) => (package.clone(), source.clone()),
            None => return,
        };
        self.pending.remove(&package);
        self.busy = true;
        let packer = Arc::clone(&self.packer);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let ok = packer(&source, &package);
            let _ = tx.send(ok);
        });
        self.inflight = Some(Inflight { result: rx });
    }

    fn finish_job(&mut self, ok: bool) {
        self.last_result = ok;
        self.busy = false;
        self.inflight = None;
        if self.pause == 0 {
            self.dispatch(false);
        }
    }

    fn wait_current(&mut self, timeout: Duration) -> bool {
        if !self.alive.get() {
            return false;
        }
        if !self.busy {
            return true;
        }
        let pump = Arc::clone(&self.pump);
        let started = Instant::now();
        loop {
            if !self.alive.get() {
                return false;
            }
            if self.inflight.is_none() {
                self.busy = false;
                return self.alive.get();
            }
            let left = timeout.saturating_sub(started.elapsed());
            let slice = if left.is_zero() {
                Duration::from_millis(1)
            } else {
                left.min(Duration::from_millis(1))
            };
            let status = self
                .inflight
                .as_ref()
                .map(|job| job.result.recv_timeout(slice));
            match status {
                Some(Ok(ok)) => {
                    self.finish_job(ok);
                    return self.alive.get();
                }
                Some(Err(RecvTimeoutError::Disconnected)) => {
                    self.finish_job(false);
                    return self.alive.get();
                }
                Some(Err(RecvTimeoutError::Timeout)) | None => {
                    pump();
                    let local = self.local_pump.clone();
                    if let Some(local) = local {
                        local();
                    }
                    if !self.alive.get() {
                        return false;
                    }
                    if started.elapsed() >= timeout {
                        return !self.busy;
                    }
                }
            }
        }
    }

    pub fn pause_and_wait(&mut self) -> bool {
        if !self.alive.get() {
            return false;
        }
        self.pause += 1;
        if self.wait_current(Duration::from_secs(130)) {
            return true;
        }
        if !self.alive.get() {
            return false;
        }
        self.pause -= 1;
        false
    }

    pub fn resume(&mut self) {
        if !self.alive.get() {
            return;
        }
        if self.pause > 0 {
            self.pause -= 1;
        }
        if self.pause == 0 {
            self.dispatch(false);
        }
    }

    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    pub fn pack_now(&mut self, source: &str, package: &str) -> bool {
        if !self.pause_and_wait() {
            return false;
        }
        self.pending.insert(package.to_string(), source.to_string());
        let mut ok = true;
        while !self.pending.is_empty() {
            self.dispatch(true);
            if !self.wait_current(Duration::from_secs(130)) {
                if self.alive.get() {
                    self.resume();
                }
                return false;
            }
            ok = self.last_result && ok;
        }
        if !self.alive.get() {
            return false;
        }
        self.resume();
        ok
    }

    pub fn wait_for_idle(&mut self, timeout: Duration) -> bool {
        if !self.alive.get() {
            return false;
        }
        let started = Instant::now();
        self.pause += 1;
        let mut ok = true;
        while self.busy || !self.pending.is_empty() {
            self.dispatch(true);
            let elapsed = started.elapsed();
            let slice = if elapsed >= timeout {
                Duration::from_millis(1)
            } else {
                let left = timeout - elapsed;
                if left < Duration::from_millis(1) {
                    Duration::from_millis(1)
                } else {
                    left
                }
            };
            if !self.wait_current(slice) {
                if self.alive.get() {
                    self.resume();
                }
                return false;
            }
            if started.elapsed() >= timeout && (self.busy || !self.pending.is_empty()) {
                ok = false;
                break;
            }
        }
        if !self.alive.get() {
            return false;
        }
        self.resume();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::{
        lock_archive, pack_directory, unlock_archive, unpack_to_directory, ProfilePackageController,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn fail(message: &str) -> bool {
        eprintln!("Profile package check failed: {message}");
        false
    }

    fn write_file(path: &Path, contents: &str) -> bool {
        path.parent()
            .is_some_and(|parent| fs::create_dir_all(parent).is_ok())
            && fs::write(path, contents).is_ok()
    }

    struct TempTree(PathBuf);
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn probe() -> bool {
        let active = Arc::new(AtomicI32::new(0));
        let peak = Arc::new(AtomicI32::new(0));
        let ticks = Arc::new(AtomicU32::new(0));
        let packed = Arc::new(Mutex::new(Vec::<String>::new()));
        let mut controller = {
            let active = Arc::clone(&active);
            let peak = Arc::clone(&peak);
            let packed = Arc::clone(&packed);
            ProfilePackageController::new(move |source, _package| {
                let running = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(running, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(25));
                packed
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .push(source.to_string());
                active.fetch_sub(1, Ordering::SeqCst);
                source != "fail"
            })
        };
        {
            let ticks = Arc::clone(&ticks);
            controller.set_pump(move || {
                ticks.fetch_add(1, Ordering::SeqCst);
            });
        }
        controller.schedule("old", "one");
        controller.schedule("latest", "one");
        controller.schedule("other-profile", "two");
        let idle = controller.wait_for_idle(Duration::from_millis(3000));
        let packed_now = packed
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let coalesced = idle
            && packed_now.len() == 2
            && packed_now.first().is_some_and(|source| source == "latest")
            && peak.load(Ordering::SeqCst) == 1
            && ticks.load(Ordering::SeqCst) > 2;
        if !coalesced {
            return fail("coalesced serial jobs keep event loop alive");
        }
        if !controller.pause_and_wait() {
            return fail("pause jobs");
        }
        controller.schedule("discard", "three");
        controller.discard_pending();
        controller.resume();
        let discarded = controller.wait_for_idle(Duration::from_millis(3000));
        let packed_len = packed
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .len();
        if !(discarded && packed_len == 2) {
            return fail("discard pre-restore requests");
        }
        if !(!controller.pack_now("fail", "one") && controller.pack_now("retry", "one")) {
            return fail("failed seal can retry");
        }

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let release_rx = Mutex::new(Some(release_rx));
        let mut owner = ProfilePackageController::new(move |_source, _package| {
            let _ = started_tx.send(());
            let release = release_rx
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .take();
            if let Some(release) = release {
                let _ = release.recv();
            }
            let _ = done_tx.send(());
            true
        });
        owner.schedule("safe", "detached");
        let observed = !owner.wait_for_idle(Duration::from_millis(10))
            && started_rx.recv_timeout(Duration::from_secs(1)).is_ok();
        if !observed {
            return fail("observe live worker");
        }
        drop(owner);
        let _ = release_tx.send(());
        if done_rx.recv_timeout(Duration::from_secs(1)).is_err() {
            return fail("worker completes after controller destruction");
        }

        let root = std::env::temp_dir().join(format!(
            "pipbong-package-{}-{}",
            std::process::id(),
            TEMP_TREE.fetch_add(1, Ordering::Relaxed)
        ));
        let _tree = TempTree(root.clone());
        let source = root.join("source");
        let archive = root.join("profile.pipbong");
        if !write_file(&source.join("project.json"), "{\"version\":1}")
            || !write_file(&source.join("project.json.history/snapshot-old.json"), "{}")
        {
            return fail("real tar package");
        }
        if !pack_directory(&source, &archive) {
            return fail("real tar package");
        }
        let original = fs::read(&archive).unwrap_or_default();
        let listing = Command::new("tar")
            .args(["-tf", &archive.to_string_lossy()])
            .output();
        let listed = match listing {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).into_owned()
            }
            _ => return fail("real package excludes recovery history"),
        };
        if !(listed.contains("project.json") && !listed.contains(".history")) {
            return fail("real package excludes recovery history");
        }
        lock_archive(&archive);
        let refused = !pack_directory(&source, &archive);
        let preserved = fs::read(&archive).unwrap_or_default() == original;
        unlock_archive(&archive);
        if !(refused && preserved) {
            return fail("failed atomic package commit preserves previous archive");
        }
        let extracted = root.join("extracted");
        let roundtrip = unpack_to_directory(&archive, &extracted)
            && fs::read(extracted.join("project.json")).unwrap_or_default() == b"{\"version\":1}";
        if !roundtrip {
            return fail("real package roundtrip");
        }
        true
    }

    static TEMP_TREE: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn profile_package_matches_scripted_probe() {
        assert!(probe());
    }
}
