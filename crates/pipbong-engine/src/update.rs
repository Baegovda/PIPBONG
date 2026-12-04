//! Update checks and automatic install stay on scripted replies.
//! No network request and no updater process are started here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::workspace_history::sha256;

const ASSET_NAME: &str = "PIPBONG-win64.zip";
const MIN_ARCHIVE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CheckMode {
    Silent,
    Interactive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub download_url: String,
    pub notes: String,
    pub asset_size: i64,
    pub sha256: String,
}

struct Reply {
    id: u64,
    payload: Vec<u8>,
    aborted: bool,
    download: bool,
}

struct Network {
    payload: Vec<u8>,
    requests: i32,
    next_id: u64,
    replies: Vec<Reply>,
}

struct CheckerInner {
    current: String,
    network: RefCell<Network>,
    active: Cell<u64>,
    pending: RefCell<Option<ReleaseInfo>>,
    in_flight: RefCell<Option<ReleaseInfo>>,
    downloading: Cell<bool>,
    updater_present: Cell<bool>,
    preflight: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    install_override: RefCell<Option<Rc<dyn Fn()>>>,
    launch: RefCell<Rc<dyn Fn(&[String]) -> bool>>,
    installs: Cell<i32>,
    launches: Cell<i32>,
    check_listeners: RefCell<Vec<Rc<dyn Fn(bool, bool, &str)>>>,
    failed_listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    started_listeners: RefCell<Vec<Rc<dyn Fn()>>>,
}

#[derive(Clone)]
pub struct UpdateChecker {
    inner: Rc<CheckerInner>,
}

pub struct UpdateHost {
    pub stop_sessions: Option<Rc<dyn Fn()>>,
    pub has_active_engine: Option<Rc<dyn Fn() -> bool>>,
    pub auto_install: Option<Rc<dyn Fn() -> bool>>,
    pub show_status: Option<Rc<dyn Fn(&str, i32)>>,
    pub has_window: bool,
}

struct ControllerInner {
    checker: UpdateChecker,
    host: UpdateHost,
    stopped: Cell<bool>,
    initial_done: Cell<bool>,
    silent: Cell<bool>,
    deferred: Cell<bool>,
    install_started: Cell<bool>,
}

pub struct UpdateController {
    inner: Rc<ControllerInner>,
}

impl UpdateChecker {
    pub fn scripted(current_version: &str) -> Self {
        Self {
            inner: Rc::new(CheckerInner {
                current: current_version.to_string(),
                network: RefCell::new(Network {
                    payload: Vec::new(),
                    requests: 0,
                    next_id: 1,
                    replies: Vec::new(),
                }),
                active: Cell::new(0),
                pending: RefCell::new(None),
                in_flight: RefCell::new(None),
                downloading: Cell::new(false),
                updater_present: Cell::new(true),
                preflight: RefCell::new(None),
                install_override: RefCell::new(None),
                launch: RefCell::new(Rc::new(|_arguments| false)),
                installs: Cell::new(0),
                launches: Cell::new(0),
                check_listeners: RefCell::new(Vec::new()),
                failed_listeners: RefCell::new(Vec::new()),
                started_listeners: RefCell::new(Vec::new()),
            }),
        }
    }

    pub fn set_payload(&self, payload: &[u8]) {
        self.inner.network.borrow_mut().payload = payload.to_vec();
    }

    pub fn requests(&self) -> i32 {
        self.inner.network.borrow().requests
    }

    pub fn record_installs(&self) {
        let inner = Rc::downgrade(&self.inner);
        *self.inner.install_override.borrow_mut() = Some(Rc::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.installs.set(inner.installs.get() + 1);
            }
        }));
    }

    pub fn installs(&self) -> i32 {
        self.inner.installs.get()
    }

    pub fn record_launches(&self) {
        let inner = Rc::downgrade(&self.inner);
        *self.inner.launch.borrow_mut() = Rc::new(move |_arguments| {
            if let Some(inner) = inner.upgrade() {
                inner.launches.set(inner.launches.get() + 1);
            }
            false
        });
    }

    pub fn launches(&self) -> i32 {
        self.inner.launches.get()
    }

    pub fn set_preflight(&self, guard: Rc<dyn Fn() -> bool>) {
        *self.inner.preflight.borrow_mut() = Some(guard);
    }

    pub fn on_check_finished(&self, listener: Rc<dyn Fn(bool, bool, &str)>) {
        self.inner.check_listeners.borrow_mut().push(listener);
    }

    pub fn on_install_failed(&self, listener: Rc<dyn Fn()>) {
        self.inner.failed_listeners.borrow_mut().push(listener);
    }

    pub fn has_pending(&self) -> bool {
        self.inner.pending.borrow().is_some()
    }

    pub fn pending(&self) -> Option<ReleaseInfo> {
        self.inner.pending.borrow().clone()
    }

    pub fn check(&self, mode: CheckMode) {
        let _ = mode;
        if self.inner.downloading.get() {
            return;
        }
        self.cancel_active();
        let id = self.begin_reply(false);
        self.inner.active.set(id);
    }

    pub fn install_pending(&self) {
        let override_install = self.inner.install_override.borrow().clone();
        if let Some(hook) = override_install {
            hook();
            return;
        }
        if self.inner.pending.borrow().is_none() {
            return;
        }
        let release = self.inner.pending.borrow().clone();
        if let Some(release) = release {
            self.download_and_install(&release);
        }
    }

    pub fn download_and_install(&self, release: &ReleaseInfo) {
        if self.inner.downloading.get() {
            return;
        }
        if !self.inner.updater_present.get() {
            self.fail_install();
            return;
        }
        self.cancel_active();
        self.inner.downloading.set(true);
        let started = self.inner.started_listeners.borrow().clone();
        for listener in started {
            listener();
        }
        let id = self.begin_reply(true);
        self.inner.active.set(id);
        *self.inner.in_flight.borrow_mut() = Some(release.clone());
    }

    pub fn pump(&self) {
        let id = self.inner.active.get();
        if id == 0 {
            return;
        }
        let found = {
            let network = self.inner.network.borrow();
            network
                .replies
                .iter()
                .find(|reply| reply.id == id)
                .map(|reply| (reply.payload.clone(), reply.aborted, reply.download))
        };
        let Some((payload, aborted, download)) = found else {
            return;
        };
        if aborted {
            return;
        }
        self.inner.active.set(0);
        if download {
            let release = self.inner.in_flight.borrow().clone();
            self.finish_download(release.as_ref(), &payload);
        } else {
            self.finish_check_payload(&payload);
        }
    }

    pub fn emit_install_failed(&self) {
        let listeners = self.inner.failed_listeners.borrow().clone();
        for listener in listeners {
            listener();
        }
    }

    pub fn verify(release: &ReleaseInfo, payload: &[u8]) -> bool {
        release.asset_size > 0
            && payload.len() as i64 == release.asset_size
            && release.sha256.len() == 64
            && sha256(payload) == release.sha256
    }

    fn begin_reply(&self, download: bool) -> u64 {
        let mut network = self.inner.network.borrow_mut();
        let id = network.next_id;
        network.next_id += 1;
        network.requests += 1;
        let payload = network.payload.clone();
        network.replies.push(Reply {
            id,
            payload,
            aborted: false,
            download,
        });
        id
    }

    fn cancel_active(&self) {
        let id = self.inner.active.replace(0);
        if id == 0 {
            return;
        }
        if let Some(reply) = self
            .inner
            .network
            .borrow_mut()
            .replies
            .iter_mut()
            .find(|reply| reply.id == id)
        {
            reply.aborted = true;
        }
    }

    fn finish_check_payload(&self, payload: &[u8]) {
        let text = String::from_utf8_lossy(payload);
        match parse_release(&text) {
            Err(message) => self.publish_check(false, &message, None, false),
            Ok(release) => {
                let newer = version_is_newer(&release.version, &self.inner.current);
                self.publish_check(true, "", Some(release), newer);
            }
        }
    }

    fn publish_check(
        &self,
        success: bool,
        error: &str,
        release: Option<ReleaseInfo>,
        available: bool,
    ) {
        if success {
            if available {
                *self.inner.pending.borrow_mut() = release;
            } else {
                *self.inner.pending.borrow_mut() = None;
            }
        }
        let listeners = self.inner.check_listeners.borrow().clone();
        for listener in listeners {
            listener(success, available, error);
        }
    }

    fn finish_download(&self, release: Option<&ReleaseInfo>, payload: &[u8]) {
        let Some(release) = release else {
            self.fail_install();
            return;
        };
        if !Self::verify(release, payload) || payload.len() < MIN_ARCHIVE_BYTES {
            self.fail_install();
            return;
        }
        let path = std::env::temp_dir().join(format!(
            "pipbong-update-{}-{}.zip",
            std::process::id(),
            self.inner.network.borrow().next_id
        ));
        let written = std::fs::write(&path, payload).is_ok()
            && std::fs::metadata(&path)
                .map(|meta| meta.len() as usize == payload.len())
                .unwrap_or(false);
        if !written {
            let _ = std::fs::remove_file(&path);
            self.fail_install();
            return;
        }
        let guard = self.inner.preflight.borrow().clone();
        if let Some(guard) = guard {
            if !guard() {
                let _ = std::fs::remove_file(&path);
                self.fail_install();
                return;
            }
        }
        let arguments = vec![
            "--install-zip".to_string(),
            path.display().to_string(),
            std::env::current_dir()
                .map(|dir| dir.display().to_string())
                .unwrap_or_default(),
            std::process::id().to_string(),
        ];
        let launch = Rc::clone(&self.inner.launch.borrow());
        let started = launch(&arguments);
        let _ = std::fs::remove_file(&path);
        if !started {
            self.fail_install();
        } else {
            self.inner.downloading.set(false);
        }
    }

    fn fail_install(&self) {
        self.inner.downloading.set(false);
        self.inner.active.set(0);
        let listeners = self.inner.failed_listeners.borrow().clone();
        for listener in listeners {
            listener();
        }
    }
}

impl UpdateController {
    pub fn new(checker: UpdateChecker, host: UpdateHost) -> Self {
        let inner = Rc::new(ControllerInner {
            checker,
            host,
            stopped: Cell::new(false),
            initial_done: Cell::new(false),
            silent: Cell::new(false),
            deferred: Cell::new(false),
            install_started: Cell::new(false),
        });
        let finished = Rc::downgrade(&inner);
        inner
            .checker
            .on_check_finished(Rc::new(move |success, available, error| {
                if let Some(inner) = finished.upgrade() {
                    inner.finish_check(success, available, error);
                }
            }));
        let failed = Rc::downgrade(&inner);
        inner.checker.on_install_failed(Rc::new(move || {
            if let Some(inner) = failed.upgrade() {
                inner.install_started.set(false);
                inner.deferred.set(false);
            }
        }));
        Self { inner }
    }

    pub fn apply_settings(&self, minutes: i32) {
        if self.inner.stopped.get() {
            return;
        }
        let _ = if minutes <= 0 {
            0
        } else {
            (minutes as i64).saturating_mul(60_000).min(i32::MAX as i64)
        };
        if self.inner.checker.has_pending() && self.inner.auto_install() {
            self.inner.deferred.set(true);
            self.inner.maybe_start();
        }
    }

    pub fn on_window_shown(&self) {
        if self.inner.initial_done.get() || self.inner.stopped.get() {
            return;
        }
        self.inner.initial_done.set(true);
        self.silent_check();
    }

    pub fn stop(&self) {
        self.inner.stopped.set(true);
    }

    pub fn check_interactively(&self) {
        if self.inner.stopped.get() || self.inner.install_started.get() {
            return;
        }
        self.stop_sessions();
        self.inner.silent.set(false);
        self.inner.checker.check(CheckMode::Interactive);
    }

    pub fn on_button_clicked(&self) {
        if self.inner.stopped.get() || self.inner.install_started.get() {
            return;
        }
        if !self.inner.checker.has_pending() {
            self.check_interactively();
            return;
        }
        self.stop_sessions();
        if !self.inner.host.has_window {
            return;
        }
        self.inner.install_started.set(true);
        self.inner.checker.install_pending();
    }

    pub fn maybe_start(&self) {
        self.inner.maybe_start();
    }

    fn silent_check(&self) {
        if self.inner.stopped.get() || self.inner.install_started.get() {
            return;
        }
        if std::env::var("PIPBONG_SMOKE_TEST").ok().as_deref() == Some("1") {
            return;
        }
        self.inner.silent.set(true);
        self.inner.checker.check(CheckMode::Silent);
    }

    fn stop_sessions(&self) {
        self.inner.stop_sessions();
    }
}

impl ControllerInner {
    fn finish_check(&self, success: bool, available: bool, _error: &str) {
        let silent = self.silent.replace(false);
        if success && available && silent && self.auto_install() {
            self.deferred.set(true);
            self.maybe_start();
        }
    }

    fn maybe_start(&self) {
        if self.stopped.get()
            || self.install_started.get()
            || !self.deferred.get()
            || !self.checker.has_pending()
            || !self.auto_install()
        {
            return;
        }
        self.stop_sessions();
        if self.engine_active() {
            return;
        }
        self.deferred.set(false);
        self.install_started.set(true);
        let version = self
            .checker
            .pending()
            .map(|release| release.version)
            .unwrap_or_default();
        if let Some(show) = self.host.show_status.clone() {
            show(&format!("v{version} 자동 업데이트를 시작합니다."), 5000);
        }
        self.checker.install_pending();
    }

    fn auto_install(&self) -> bool {
        self.host
            .auto_install
            .clone()
            .map(|hook| hook())
            .unwrap_or(false)
    }

    fn engine_active(&self) -> bool {
        self.host
            .has_active_engine
            .clone()
            .map(|hook| hook())
            .unwrap_or(false)
    }

    fn stop_sessions(&self) {
        if let Some(stop) = self.host.stop_sessions.clone() {
            stop();
        }
    }
}

fn version_is_newer(release: &str, current: &str) -> bool {
    let left = version_parts(release);
    let right = version_parts(current);
    if left.is_empty() {
        return false;
    }
    let width = left.len().max(right.len());
    for index in 0..width {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

fn version_parts(text: &str) -> Vec<i32> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    if text.is_empty() {
        return Vec::new();
    }
    text.split('.')
        .map(|part| part.parse::<i32>().unwrap_or(0))
        .collect()
}

fn parse_release(text: &str) -> Result<ReleaseInfo, String> {
    if !json_balanced(text) {
        return Err("업데이트 정보를 해석하지 못했습니다.".to_string());
    }
    let tag = json_string(text, "tag_name").unwrap_or_default();
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let notes = json_string(text, "body").unwrap_or_default();
    let Some(asset) = first_asset(text) else {
        return Err("릴리즈에 PIPBONG-win64.zip 파일이 없습니다.".to_string());
    };
    let url = json_string(&asset, "browser_download_url").unwrap_or_default();
    if url.is_empty() || version.is_empty() {
        return Err("릴리즈에 PIPBONG-win64.zip 파일이 없습니다.".to_string());
    }
    let digest = json_string(&asset, "digest").unwrap_or_default();
    let sha = digest
        .strip_prefix("sha256:")
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(ReleaseInfo {
        version,
        download_url: url,
        notes: notes.trim().to_string(),
        asset_size: json_number(&asset, "size").unwrap_or(0),
        sha256: sha,
    })
}

fn first_asset(text: &str) -> Option<String> {
    let key = "\"assets\"";
    let start = text.find(key)? + key.len();
    let rest = &text[start..];
    let open = rest.find('[')?;
    let array = balanced_slice(&rest[open..], '[', ']')?;
    let mut cursor = array;
    while let Some(open) = cursor.find('{') {
        let object = balanced_slice(&cursor[open..], '{', '}')?;
        let name = json_string(object, "name").unwrap_or_default();
        if name.eq_ignore_ascii_case(ASSET_NAME) {
            return Some(object.to_string());
        }
        cursor = &cursor[open + object.len()..];
    }
    None
}

fn json_balanced(text: &str) -> bool {
    let text = text.trim();
    if !text.starts_with('{') {
        return false;
    }
    balanced_slice(text, '{', '}').is_some() && text.ends_with('}')
}

fn balanced_slice(text: &str, open: char, close: char) -> Option<&str> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            value if value == open => depth += 1,
            value if value == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[..=index]);
                }
            }
            _ => {}
        }
    }
    None
}

fn json_string(object: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let start = object.find(&pattern)? + pattern.len();
    let rest = object[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
            continue;
        }
        if ch == '"' {
            return Some(out);
        }
        out.push(ch);
    }
    None
}

fn json_number(object: &str, key: &str) -> Option<i64> {
    let pattern = format!("\"{key}\"");
    let start = object.find(&pattern)? + pattern.len();
    let rest = object[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(message: &str) -> bool {
        eprintln!("Update controller FAILED: {message}");
        false
    }

    #[test]
    fn update_checks_keep_one_reply_and_wait_for_the_run() {
        let checker = UpdateChecker::scripted("0.8.402");
        checker.record_installs();
        let finished = Rc::new(Cell::new(0));
        let failed = Rc::new(Cell::new(0));
        let finished_slot = Rc::clone(&finished);
        let failed_slot = Rc::clone(&failed);
        checker.on_check_finished(Rc::new(move |success, _available, _error| {
            finished_slot.set(finished_slot.get() + 1);
            if !success {
                failed_slot.set(failed_slot.get() + 1);
            }
        }));
        let payload = br#"{"tag_name":"v99.0.0","body":"fixture","assets":[{"name":"PIPBONG-win64.zip","browser_download_url":"https://example.invalid/update.zip","size":123,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#;
        checker.set_payload(payload);
        checker.check(CheckMode::Silent);
        checker.check(CheckMode::Silent);
        checker.pump();
        let pending = checker.pending();
        if finished.get() != 1
            || failed.get() != 0
            || pending.as_ref().map(|item| item.version.as_str()) != Some("99.0.0")
            || pending.as_ref().map(|item| item.asset_size) != Some(123)
        {
            assert!(fail("replaced request abort cannot finish the new request"));
        }
        let active = Rc::new(Cell::new(true));
        let auto_install = Rc::new(Cell::new(true));
        let stops = Rc::new(Cell::new(0));
        let active_flag = Rc::clone(&active);
        let auto_flag = Rc::clone(&auto_install);
        let stop_count = Rc::clone(&stops);
        let controller = UpdateController::new(
            checker.clone(),
            UpdateHost {
                stop_sessions: Some(Rc::new(move || stop_count.set(stop_count.get() + 1))),
                has_active_engine: Some(Rc::new(move || active_flag.get())),
                auto_install: Some(Rc::new(move || auto_flag.get())),
                show_status: Some(Rc::new(|_text, _ms| {})),
                has_window: false,
            },
        );
        controller.apply_settings(0);
        if checker.installs() != 0 || stops.get() != 1 {
            assert!(fail("defer automatic install while engine lives"));
        }
        active.set(false);
        controller.maybe_start();
        controller.maybe_start();
        if checker.installs() != 1 {
            assert!(fail("start deferred install once"));
        }
        checker.emit_install_failed();
        controller.maybe_start();
        if checker.installs() != 1 {
            assert!(fail("failure does not create retry loop"));
        }
        controller.apply_settings(0);
        if checker.installs() != 2 {
            assert!(fail("new request can retry after failure"));
        }
        checker.emit_install_failed();
        auto_install.set(false);
        controller.apply_settings(0);
        controller.maybe_start();
        if checker.installs() != 2 {
            assert!(fail("automatic install honors disabled setting"));
        }
        checker.set_payload(b"{invalid");
        checker.check(CheckMode::Silent);
        checker.pump();
        if finished.get() != 2 || failed.get() != 1 || !checker.has_pending() {
            assert!(fail(
                "malformed metadata fails without clearing known pending release"
            ));
        }
        let requests_before_stop = checker.requests();
        controller.stop();
        controller.on_window_shown();
        controller.check_interactively();
        controller.on_button_clicked();
        controller.apply_settings(1);
        if checker.requests() != requests_before_stop {
            assert!(fail("stopped controller cannot start requests"));
        }

        let download = UpdateChecker::scripted("0.8.402");
        download.record_launches();
        let bytes = vec![b'x'; 6 * 1024 * 1024];
        download.set_payload(&bytes);
        let mut release = ReleaseInfo {
            version: "99.0.0".to_string(),
            download_url: "https://example.invalid/fixture.zip".to_string(),
            notes: String::new(),
            asset_size: bytes.len() as i64,
            sha256: sha256(&bytes),
        };
        let failures = Rc::new(Cell::new(0));
        let preflights = Rc::new(Cell::new(0));
        let failure_count = Rc::clone(&failures);
        download.on_install_failed(Rc::new(move || failure_count.set(failure_count.get() + 1)));
        let preflight_count = Rc::clone(&preflights);
        download.set_preflight(Rc::new(move || {
            preflight_count.set(preflight_count.get() + 1);
            false
        }));
        download.download_and_install(&release);
        download.pump();
        if failures.get() != 1 || preflights.get() != 1 || download.launches() != 0 {
            assert!(fail(
                "verified real download path blocks launcher when data save fails"
            ));
        }
        let preflight_count = Rc::clone(&preflights);
        download.set_preflight(Rc::new(move || {
            preflight_count.set(preflight_count.get() + 1);
            true
        }));
        release.sha256 = sha256(&bytes);
        download.download_and_install(&release);
        download.pump();
        if failures.get() != 2 || preflights.get() != 2 || download.launches() != 1 {
            assert!(fail(
                "retry reaches recording launcher after save succeeds; no process spawned"
            ));
        }
    }
}
