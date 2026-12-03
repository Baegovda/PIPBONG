//! Coalesce worker loop updates onto one GUI wake.
//! The real flush timer and workflow engine stay in C++.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::ThreadId;

use pipbong_policy::{fast_repeat_ui_flush_interval_ms, FeatureRunMode};

const LOG_GAP_MS: i64 = 500;

/// Context fields the publisher reads. Stop and pause survive the next iteration.
pub struct UiRunContext {
    pub suppress_repeat_ui: AtomicBool,
    pub repeat_remaining: AtomicI32,
    stop: AtomicBool,
    paused: AtomicBool,
    loop_number: AtomicI32,
}

impl UiRunContext {
    pub fn new() -> Self {
        Self {
            suppress_repeat_ui: AtomicBool::new(false),
            repeat_remaining: AtomicI32::new(0),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            loop_number: AtomicI32::new(1),
        }
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn run_loop_number(&self) -> i32 {
        self.loop_number.load(Ordering::Relaxed)
    }

    /// The next iteration keeps a stop or pause that arrived during the previous one.
    pub fn prepare_next_worker_repeat_iteration(&self) {
        self.loop_number.fetch_add(1, Ordering::Relaxed);
    }
}

impl Default for UiRunContext {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RunChrome {
    pub feature_id: String,
    pub profile_id: String,
    pub context: Option<Arc<UiRunContext>>,
    pub running_mode: FeatureRunMode,
    pub repeat_remaining: i32,
    pub session_iteration: i32,
    pub has_last_loop_timing: bool,
    pub last_loop_number: i32,
    pub last_loop_elapsed_ms: i64,
    pub last_loop_average_ms: i64,
    pub total_loop_elapsed_ms: i64,
    pub completed_loop_count: i32,
    pub last_loop_success: bool,
    pub loops_since_last_log_publish: i32,
    last_log_at_ms: Option<i64>,
}

impl RunChrome {
    pub fn new(feature_id: impl Into<String>, profile_id: impl Into<String>) -> Self {
        Self {
            feature_id: feature_id.into(),
            profile_id: profile_id.into(),
            context: None,
            running_mode: FeatureRunMode::RepeatCount,
            repeat_remaining: 0,
            session_iteration: 0,
            has_last_loop_timing: false,
            last_loop_number: 0,
            last_loop_elapsed_ms: 0,
            last_loop_average_ms: 0,
            total_loop_elapsed_ms: 0,
            completed_loop_count: 0,
            last_loop_success: true,
            loops_since_last_log_publish: 0,
            last_log_at_ms: None,
        }
    }
}

pub struct ChromeSlot {
    pub data: Mutex<RunChrome>,
}

impl ChromeSlot {
    pub fn new(chrome: RunChrome) -> Arc<Self> {
        Arc::new(Self {
            data: Mutex::new(chrome),
        })
    }
}

pub struct RunUiHost {
    pub session: Arc<dyn Fn(&str) -> Option<Arc<ChromeSlot>> + Send + Sync>,
    pub active_repeat_count: Arc<dyn Fn() -> i32 + Send + Sync>,
    pub is_displayed: Arc<dyn Fn(&ChromeSlot) -> bool + Send + Sync>,
    pub timing: Arc<dyn Fn() + Send + Sync>,
    pub log: Arc<dyn Fn(&ChromeSlot, &str, bool) + Send + Sync>,
    pub after_batch: Arc<dyn Fn(&ChromeSlot) + Send + Sync>,
    pub refresh_run_ui: Arc<dyn Fn() + Send + Sync>,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
}

struct Pending {
    retired: bool,
    wake_outstanding: bool,
    iterations: i32,
    total_ms: i64,
    success: bool,
    last_ms: i64,
    message: String,
}

struct ChannelState {
    pending: Mutex<Pending>,
    owner_bound: bool,
    had_context: bool,
    owner_profile: String,
    context: Weak<UiRunContext>,
    dispatcher: Arc<Dispatcher>,
}

/// Handle a worker can keep after the publisher is gone.
pub struct Channel {
    inner: Arc<ChannelState>,
}

impl Clone for Channel {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl Channel {
    pub fn record(&self, success: bool, elapsed_ms: i64, message: impl Into<String>) {
        let mut pending = lock_pending(&self.inner.pending);
        if pending.retired {
            return;
        }
        pending.iterations = pending.iterations.saturating_add(1);
        pending.total_ms = pending.total_ms.saturating_add(elapsed_ms);
        pending.success = success;
        pending.last_ms = elapsed_ms;
        pending.message = message.into();
        if pending.wake_outstanding {
            return;
        }
        pending.wake_outstanding = true;
        drop(pending);
        if !self.inner.dispatcher.alive.load(Ordering::Acquire) {
            return;
        }
        self.inner.dispatcher.wakes.fetch_add(1, Ordering::Relaxed);
    }
}

struct Dispatcher {
    alive: AtomicBool,
    wakes: AtomicU64,
}

struct Shared {
    alive: AtomicBool,
    owner_thread: ThreadId,
    channels: Mutex<HashMap<String, Arc<ChannelState>>>,
    dispatcher: Arc<Dispatcher>,
    host: RunUiHost,
    flush_interval_ms: AtomicI32,
}

pub struct RunUiPublisher {
    state: Arc<Shared>,
}

impl RunUiPublisher {
    pub fn new(host: RunUiHost) -> Self {
        let alive = AtomicBool::new(true);
        Self {
            state: Arc::new(Shared {
                alive: AtomicBool::new(true),
                owner_thread: std::thread::current().id(),
                channels: Mutex::new(HashMap::new()),
                dispatcher: Arc::new(Dispatcher {
                    alive,
                    wakes: AtomicU64::new(0),
                }),
                host,
                flush_interval_ms: AtomicI32::new(80),
            }),
        }
    }

    pub fn queued_wake_count(&self) -> u64 {
        self.state.dispatcher.wakes.load(Ordering::Relaxed)
    }

    pub fn on_owner_thread(&self) -> bool {
        std::thread::current().id() == self.state.owner_thread
    }

    pub fn flush_interval_ms(&self) -> i32 {
        self.state.flush_interval_ms.load(Ordering::Relaxed)
    }

    pub fn begin(self: &Arc<Self>, feature_id: &str) -> Channel {
        self.state.retire(feature_id);
        let found = (self.state.host.session)(feature_id);
        let (owner_bound, owner_profile, context, had_context) = match found {
            Some(slot) => {
                let data = lock_chrome(&slot.data);
                let had_context = data.context.is_some();
                let context = data
                    .context
                    .as_ref()
                    .map(Arc::downgrade)
                    .unwrap_or_else(Weak::new);
                (true, data.profile_id.clone(), context, had_context)
            }
            None => (false, String::new(), Weak::new(), false),
        };
        let inner = Arc::new(ChannelState {
            pending: Mutex::new(Pending {
                retired: false,
                wake_outstanding: false,
                iterations: 0,
                total_ms: 0,
                success: true,
                last_ms: 0,
                message: String::new(),
            }),
            owner_bound,
            had_context,
            owner_profile,
            context,
            dispatcher: Arc::clone(&self.state.dispatcher),
        });
        lock_map(&self.state.channels).insert(feature_id.to_string(), Arc::clone(&inner));
        Channel { inner }
    }

    pub fn retire(&self, feature_id: &str) {
        self.state.retire(feature_id);
    }

    pub fn flush(&self, feature_id: &str) {
        self.state.flush(feature_id);
    }

    pub fn flush_all(&self) {
        self.state.flush_all();
    }
}

/// Drop this handle before host callbacks so a callback can destroy the last owner.
pub fn flush_all_owned(publisher: Arc<RunUiPublisher>) {
    let state = Arc::clone(&publisher.state);
    drop(publisher);
    state.flush_all();
}

impl Drop for RunUiPublisher {
    fn drop(&mut self) {
        self.state.alive.store(false, Ordering::Release);
        self.state.dispatcher.alive.store(false, Ordering::Release);
        self.state.retire_all();
    }
}

impl Shared {
    fn retire(&self, feature_id: &str) {
        if let Some(channel) = lock_map(&self.channels).remove(feature_id) {
            lock_pending(&channel.pending).retired = true;
        }
    }

    fn retire_all(&self) {
        let map = lock_map(&self.channels);
        for channel in map.values() {
            lock_pending(&channel.pending).retired = true;
        }
    }

    fn flush(&self, feature_id: &str) {
        let channel = lock_map(&self.channels).get(feature_id).cloned();
        let Some(channel) = channel else {
            return;
        };
        let Some(slot) = self.accepted(feature_id, &channel) else {
            self.retire(feature_id);
            return;
        };
        let active = (self.host.active_repeat_count)();
        self.flush_interval_ms
            .store(fast_repeat_ui_flush_interval_ms(active), Ordering::Relaxed);
        let pending = {
            let mut pending = lock_pending(&channel.pending);
            let snap = PendingSnap {
                iterations: pending.iterations,
                total_ms: pending.total_ms,
                success: pending.success,
                last_ms: pending.last_ms,
                message: std::mem::take(&mut pending.message),
            };
            pending.iterations = 0;
            pending.total_ms = 0;
            pending.wake_outstanding = false;
            snap
        };
        if pending.iterations <= 0 {
            return;
        }
        let snap = {
            let mut data = lock_chrome(&slot.data);
            data.total_loop_elapsed_ms =
                data.total_loop_elapsed_ms.saturating_add(pending.total_ms);
            data.completed_loop_count =
                data.completed_loop_count.saturating_add(pending.iterations);
            data.session_iteration = data.session_iteration.saturating_add(pending.iterations);
            data.has_last_loop_timing = true;
            data.last_loop_number = data.session_iteration;
            data.last_loop_elapsed_ms = pending.last_ms;
            if data.completed_loop_count > 0 {
                data.last_loop_average_ms =
                    data.total_loop_elapsed_ms / i64::from(data.completed_loop_count);
            }
            data.last_loop_success = pending.success;
            data.loops_since_last_log_publish = data
                .loops_since_last_log_publish
                .saturating_add(pending.iterations);
            if data.running_mode == FeatureRunMode::RepeatCount {
                if let Some(context) = &data.context {
                    data.repeat_remaining = context.repeat_remaining.load(Ordering::Relaxed);
                }
            }
            PublishSnap {
                fast: data
                    .context
                    .as_ref()
                    .map(|context| context.suppress_repeat_ui.load(Ordering::Relaxed))
                    .unwrap_or(false),
                last_loop_number: data.last_loop_number,
                last_loop_elapsed_ms: data.last_loop_elapsed_ms,
                success: data.last_loop_success,
                message: pending.message,
                loops_since: data.loops_since_last_log_publish,
            }
        };
        self.publish(feature_id, &channel, &slot, &snap);
        if let Some(active) = self.current(feature_id, &channel, &slot) {
            (self.host.after_batch)(&active);
        }
    }

    fn flush_all(&self) {
        let ids: Vec<String> = lock_map(&self.channels).keys().cloned().collect();
        for id in ids {
            if !self.alive.load(Ordering::Acquire) {
                return;
            }
            self.flush(&id);
        }
        if self.alive.load(Ordering::Acquire) && (self.host.active_repeat_count)() >= 2 {
            (self.host.refresh_run_ui)();
        }
    }

    fn accepted(&self, feature_id: &str, channel: &ChannelState) -> Option<Arc<ChromeSlot>> {
        if !self.alive.load(Ordering::Acquire) || !channel.owner_bound {
            return None;
        }
        let slot = (self.host.session)(feature_id)?;
        let matches = {
            let data = lock_chrome(&slot.data);
            if data.profile_id != channel.owner_profile {
                false
            } else if channel.had_context {
                match (channel.context.upgrade(), data.context.as_ref()) {
                    (Some(bound), Some(current)) => Arc::ptr_eq(&bound, current),
                    _ => false,
                }
            } else {
                true
            }
        };
        if matches {
            Some(slot)
        } else {
            None
        }
    }

    fn current(
        &self,
        feature_id: &str,
        channel: &Arc<ChannelState>,
        original: &Arc<ChromeSlot>,
    ) -> Option<Arc<ChromeSlot>> {
        if !self.alive.load(Ordering::Acquire) {
            return None;
        }
        {
            let map = lock_map(&self.channels);
            let active = map.get(feature_id)?;
            if !Arc::ptr_eq(active, channel) {
                return None;
            }
        }
        self.accepted(feature_id, channel).and_then(|slot| {
            if Arc::ptr_eq(&slot, original) {
                Some(slot)
            } else {
                None
            }
        })
    }

    fn publish(
        &self,
        feature_id: &str,
        channel: &Arc<ChannelState>,
        slot: &Arc<ChromeSlot>,
        snap: &PublishSnap,
    ) {
        if self.current(feature_id, channel, slot).is_none() {
            return;
        }
        let active = (self.host.active_repeat_count)();
        if !self.alive.load(Ordering::Acquire) {
            return;
        }
        let displayed = (self.host.is_displayed)(slot);
        if !self.alive.load(Ordering::Acquire) {
            return;
        }
        let mut log = !(snap.fast && (active >= 2 || !displayed));
        if log && snap.fast {
            let mut data = lock_chrome(&slot.data);
            let now = (self.host.now_ms)();
            let too_soon = data
                .last_log_at_ms
                .map(|at| now.saturating_sub(at) < LOG_GAP_MS)
                .unwrap_or(false);
            if too_soon {
                log = false;
            } else {
                data.last_log_at_ms = Some(now);
            }
        }
        let line = loop_line(
            snap.last_loop_number,
            snap.last_loop_elapsed_ms,
            snap.success,
            &snap.message,
            snap.fast,
            snap.loops_since,
        );
        if displayed && active < 2 {
            (self.host.timing)();
        }
        if log && self.current(feature_id, channel, slot).is_some() {
            lock_chrome(&slot.data).loops_since_last_log_publish = 0;
            (self.host.log)(slot, &line, snap.success);
        }
    }
}

struct PendingSnap {
    iterations: i32,
    total_ms: i64,
    success: bool,
    last_ms: i64,
    message: String,
}

struct PublishSnap {
    fast: bool,
    last_loop_number: i32,
    last_loop_elapsed_ms: i64,
    success: bool,
    message: String,
    loops_since: i32,
}

fn loop_line(
    number: i32,
    elapsed_ms: i64,
    success: bool,
    message: &str,
    fast: bool,
    loops_since: i32,
) -> String {
    let status = if success { "성공" } else { "실패" };
    let mut line = format!("{number}회째 루프 · {elapsed_ms}ms · {status}");
    if !success && !message.is_empty() {
        line.push_str(" · ");
        line.push_str(message);
    }
    if fast && loops_since > 1 {
        line.push_str(&format!(" (+{}회)", loops_since - 1));
    }
    line
}

fn lock_map(
    map: &Mutex<HashMap<String, Arc<ChannelState>>>,
) -> std::sync::MutexGuard<'_, HashMap<String, Arc<ChannelState>>> {
    map.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn lock_pending(pending: &Mutex<Pending>) -> std::sync::MutexGuard<'_, Pending> {
    pending.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn lock_chrome(data: &Mutex<RunChrome>) -> std::sync::MutexGuard<'_, RunChrome> {
    data.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::thread;

    struct Probe {
        sessions: Mutex<HashMap<String, Arc<ChromeSlot>>>,
        active: AtomicI32,
        logs: AtomicU32,
        timings: AtomicU32,
        batches: AtomicU32,
        refreshes: AtomicU32,
        late_logs: AtomicU32,
        late_batches: AtomicU32,
        last_log: Mutex<String>,
        correct_thread: AtomicBool,
        owner: ThreadId,
    }

    impl Probe {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                sessions: Mutex::new(HashMap::new()),
                active: AtomicI32::new(1),
                logs: AtomicU32::new(0),
                timings: AtomicU32::new(0),
                batches: AtomicU32::new(0),
                refreshes: AtomicU32::new(0),
                late_logs: AtomicU32::new(0),
                late_batches: AtomicU32::new(0),
                last_log: Mutex::new(String::new()),
                correct_thread: AtomicBool::new(true),
                owner: thread::current().id(),
            })
        }

        fn note_thread(&self) {
            if thread::current().id() != self.owner {
                self.correct_thread.store(false, Ordering::Relaxed);
            }
        }

        fn reset(&self, feature_id: &str, profile_id: &str) -> Arc<ChromeSlot> {
            let context = Arc::new(UiRunContext::new());
            context.suppress_repeat_ui.store(true, Ordering::Relaxed);
            let mut chrome = RunChrome::new(feature_id, profile_id);
            chrome.context = Some(context);
            let slot = ChromeSlot::new(chrome);
            self.sessions
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .insert(feature_id.to_string(), Arc::clone(&slot));
            slot
        }

        fn chrome(&self, feature_id: &str) -> RunChrome {
            let sessions = self
                .sessions
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let slot = sessions.get(feature_id).expect("session");
            let data = lock_chrome(&slot.data);
            RunChrome {
                feature_id: data.feature_id.clone(),
                profile_id: data.profile_id.clone(),
                context: data.context.clone(),
                running_mode: data.running_mode,
                repeat_remaining: data.repeat_remaining,
                session_iteration: data.session_iteration,
                has_last_loop_timing: data.has_last_loop_timing,
                last_loop_number: data.last_loop_number,
                last_loop_elapsed_ms: data.last_loop_elapsed_ms,
                last_loop_average_ms: data.last_loop_average_ms,
                total_loop_elapsed_ms: data.total_loop_elapsed_ms,
                completed_loop_count: data.completed_loop_count,
                last_loop_success: data.last_loop_success,
                loops_since_last_log_publish: data.loops_since_last_log_publish,
                last_log_at_ms: data.last_log_at_ms,
            }
        }
    }

    fn expect(condition: bool, message: &str) {
        if !condition {
            panic!("Run UI publisher check failed: {message}");
        }
    }

    fn publisher_for(probe: &Arc<Probe>) -> Arc<RunUiPublisher> {
        let lookup = Arc::clone(probe);
        let active = Arc::clone(probe);
        let displayed = Arc::clone(probe);
        let timing = Arc::clone(probe);
        let log = Arc::clone(probe);
        let batch = Arc::clone(probe);
        let refresh = Arc::clone(probe);
        Arc::new(RunUiPublisher::new(RunUiHost {
            session: Arc::new(move |id| {
                lookup
                    .sessions
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .get(id)
                    .cloned()
            }),
            active_repeat_count: Arc::new(move || active.active.load(Ordering::Relaxed)),
            is_displayed: Arc::new(move |_| {
                displayed.note_thread();
                true
            }),
            timing: Arc::new(move || {
                timing.note_thread();
                timing.timings.fetch_add(1, Ordering::Relaxed);
            }),
            log: Arc::new(move |_slot, line, _success| {
                log.note_thread();
                *log.last_log
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = line.to_string();
                log.logs.fetch_add(1, Ordering::Relaxed);
            }),
            after_batch: Arc::new(move |_| {
                batch.note_thread();
                batch.batches.fetch_add(1, Ordering::Relaxed);
            }),
            refresh_run_ui: Arc::new(move || {
                refresh.note_thread();
                refresh.refreshes.fetch_add(1, Ordering::Relaxed);
            }),
            now_ms: Arc::new(|| 0),
        }))
    }

    #[test]
    fn run_ui_publisher_matches_scripted_probe() {
        let probe = Probe::new();
        probe.reset("feature", "");
        let publisher = publisher_for(&probe);
        let channel = publisher.begin("feature");
        let mut workers = Vec::new();
        for _ in 0..4 {
            let channel = Channel {
                inner: Arc::clone(&channel.inner),
            };
            workers.push(thread::spawn(move || {
                for _ in 0..25_000 {
                    channel.record(true, 1, "burst");
                }
            }));
        }
        for worker in workers {
            worker.join().expect("worker");
        }
        let before = probe.chrome("feature");
        expect(
            publisher.queued_wake_count() == 1 && before.completed_loop_count == 0,
            "100000 worker updates reduce to one queued GUI wake",
        );
        publisher.flush("feature");
        let reduced = probe.chrome("feature");
        let line = probe
            .last_log
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        expect(
            reduced.completed_loop_count == 100_000
                && reduced.last_loop_number == 100_000
                && reduced.total_loop_elapsed_ms == 100_000
                && reduced.last_loop_average_ms == 1
                && probe.logs.load(Ordering::Relaxed) == 1
                && probe.timings.load(Ordering::Relaxed) == 1
                && probe.batches.load(Ordering::Relaxed) == 1
                && probe.correct_thread.load(Ordering::Relaxed)
                && publisher.on_owner_thread()
                && line == "100000회째 루프 · 1ms · 성공 (+99999회)"
                && publisher.flush_interval_ms() == 80,
            "lossless GUI-thread reduction",
        );

        let old = channel;
        probe.reset("feature", "");
        let restarted = publisher.begin("feature");
        old.record(false, 999, "old");
        for _ in 0..20 {
            restarted.record(true, 3, "");
        }
        publisher.flush("feature");
        let restarted_chrome = probe.chrome("feature");
        expect(
            restarted_chrome.completed_loop_count == 20
                && restarted_chrome.total_loop_elapsed_ms == 60,
            "retired run cannot contaminate restarted feature",
        );

        let logs_before = probe.logs.load(Ordering::Relaxed);
        let timings_before = probe.timings.load(Ordering::Relaxed);
        probe.active.store(4, Ordering::Relaxed);
        for _ in 0..10 {
            restarted.record(true, 1, "");
        }
        publisher.flush_all();
        expect(
            probe.logs.load(Ordering::Relaxed) == logs_before
                && probe.timings.load(Ordering::Relaxed) == timings_before
                && probe.refreshes.load(Ordering::Relaxed) == 1,
            "multi-repeat batches suppress per-loop UI/log churn",
        );
        probe.active.store(1, Ordering::Relaxed);

        let detached = Probe::new();
        detached.reset("feature", "");
        let detached_publisher = publisher_for(&detached);
        let detached_channel = detached_publisher.begin("feature");
        let worker = thread::spawn(move || {
            for _ in 0..10_000 {
                detached_channel.record(true, 1, "");
            }
        });
        drop(detached_publisher);
        worker.join().expect("detached worker");

        let replaced = Probe::new();
        replaced.reset("feature", "");
        let replaced_publisher = publisher_for(&replaced);
        let stale = replaced_publisher.begin("feature");
        stale.record(true, 7, "");
        replaced.reset("feature", "");
        replaced_publisher.flush("feature");
        expect(
            replaced.chrome("feature").completed_loop_count == 0,
            "context replacement without begin rejects old channel",
        );

        let moved = Probe::new();
        let moved_slot = moved.reset("feature", "before");
        let moved_publisher = publisher_for(&moved);
        let moved_channel = moved_publisher.begin("feature");
        moved_channel.record(true, 7, "");
        lock_chrome(&moved_slot.data).profile_id = "after".to_string();
        moved_publisher.flush("feature");
        expect(
            moved.chrome("feature").completed_loop_count == 0,
            "profile ownership change rejects old channel",
        );

        let changing = Probe::new();
        changing.reset("reentry", "");
        let changing_probe = Arc::clone(&changing);
        let changing_publisher = Arc::new(RunUiPublisher::new(RunUiHost {
            session: Arc::new({
                let probe = Arc::clone(&changing);
                move |id| {
                    probe
                        .sessions
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .get(id)
                        .cloned()
                }
            }),
            active_repeat_count: Arc::new(|| 1),
            is_displayed: Arc::new(|_| true),
            timing: Arc::new(move || {
                changing_probe
                    .sessions
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .remove("reentry");
                changing_probe.reset("reentry", "");
            }),
            log: Arc::new({
                let probe = Arc::clone(&changing);
                move |_, _, _| {
                    probe.late_logs.fetch_add(1, Ordering::Relaxed);
                }
            }),
            after_batch: Arc::new({
                let probe = Arc::clone(&changing);
                move |_| {
                    probe.late_batches.fetch_add(1, Ordering::Relaxed);
                }
            }),
            refresh_run_ui: Arc::new(|| {}),
            now_ms: Arc::new(|| 0),
        }));
        let changing_channel = changing_publisher.begin("reentry");
        changing_channel.record(true, 4, "");
        changing_publisher.flush("reentry");
        expect(
            changing.chrome("reentry").completed_loop_count == 0
                && changing.late_logs.load(Ordering::Relaxed) == 0
                && changing.late_batches.load(Ordering::Relaxed) == 0,
            "timing replacement drops remaining log/afterBatch publication",
        );

        for delete_from_timing in [true, false] {
            let dying = Probe::new();
            dying.reset("dying", "");
            let slot: Arc<Mutex<Option<Arc<RunUiPublisher>>>> = Arc::new(Mutex::new(None));
            let publisher = Arc::new(RunUiPublisher::new(RunUiHost {
                session: Arc::new({
                    let probe = Arc::clone(&dying);
                    move |id| {
                        probe
                            .sessions
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .get(id)
                            .cloned()
                    }
                }),
                active_repeat_count: Arc::new(|| 1),
                is_displayed: Arc::new(|_| true),
                timing: Arc::new({
                    let slot = Arc::clone(&slot);
                    move || {
                        if delete_from_timing {
                            slot.lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .take();
                        }
                    }
                }),
                log: Arc::new({
                    let slot = Arc::clone(&slot);
                    move |_, _, _| {
                        if !delete_from_timing {
                            slot.lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .take();
                        }
                    }
                }),
                after_batch: Arc::new({
                    let probe = Arc::clone(&dying);
                    move |_| {
                        probe.late_batches.fetch_add(1, Ordering::Relaxed);
                    }
                }),
                refresh_run_ui: Arc::new(|| {}),
                now_ms: Arc::new(|| 0),
            }));
            slot.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .replace(Arc::clone(&publisher));
            let channel = publisher.begin("dying");
            channel.record(true, 5, "");
            flush_all_owned(publisher);
            expect(
                slot.lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .is_none()
                    && dying.late_batches.load(Ordering::Relaxed) == 0,
                "publisher destruction during timing/log has no later batch or flushAll access",
            );
        }

        let stopped = UiRunContext::new();
        stopped.request_stop();
        stopped.set_paused(true);
        stopped.prepare_next_worker_repeat_iteration();
        expect(
            stopped.should_stop() && stopped.is_paused() && stopped.run_loop_number() == 2,
            "iteration preparation preserves concurrent stop and pause requests",
        );
    }
}
