//! A prepared run keeps the window title and program path as one snapshot.
//! Shared gate flags stay with the worker after the session is gone.
//! Preparation does not clear a stop or a pause, and it does not write shared capture.
//! A stop requested before the prepared run returns still stops that run.
//! The real workflow engine and window lookup stay in C++.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use pipbong_model::Workflow;
use pipbong_policy::{CaptureTargetScope, FeatureRunMode, TriggerSessionPhase};

use crate::capture_target::process_path_for_title;

#[derive(Debug, Clone, Copy)]
pub struct IdleFeature {
    pub mode: FeatureRunMode,
    pub repeat_count: i32,
    pub misses: i32,
    pub pointer_visual: bool,
    pub restore_mouse: bool,
    pub lock_center: bool,
    pub lock_current: bool,
    pub first_lock: i32,
    pub unlock_failures: i32,
    pub roi_global: bool,
    pub expand: i32,
}

impl Default for IdleFeature {
    fn default() -> Self {
        Self {
            mode: FeatureRunMode::RepeatCount,
            repeat_count: 1,
            misses: 0,
            pointer_visual: true,
            restore_mouse: false,
            lock_center: false,
            lock_current: false,
            first_lock: 0,
            unlock_failures: 1,
            roi_global: false,
            expand: 110,
        }
    }
}

#[derive(Clone)]
pub struct RunSession {
    pub feature: IdleFeature,
    pub iteration: i32,
    pub mode: FeatureRunMode,
    pub phase: TriggerSessionPhase,
    pub gates: Option<Arc<WorkerGates>>,
}

impl Default for RunSession {
    fn default() -> Self {
        Self {
            feature: IdleFeature::default(),
            iteration: 0,
            mode: FeatureRunMode::RepeatCount,
            phase: TriggerSessionPhase::None,
            gates: None,
        }
    }
}

/// Release stores and acquire loads share one word: bit 0 is the target gate, bit 1 is capture.
pub struct WorkerGates {
    bits: AtomicU32,
}

impl WorkerGates {
    pub fn new() -> Self {
        Self {
            bits: AtomicU32::new(0),
        }
    }

    pub fn publish(&self, target_allowed: bool, capture_allowed: bool) {
        let mut bits = 0u32;
        if target_allowed {
            bits |= 1;
        }
        if capture_allowed {
            bits |= 2;
        }
        self.bits.store(bits, Ordering::Release);
    }

    pub fn poll_allowed(&self) -> bool {
        self.bits.load(Ordering::Acquire) & 1 != 0
    }

    pub fn capture_allowed(&self) -> bool {
        self.bits.load(Ordering::Acquire) & 2 != 0
    }
}

impl Default for WorkerGates {
    fn default() -> Self {
        Self::new()
    }
}

pub struct WorkerContext {
    binding: Mutex<(String, String)>,
    project_directory: Mutex<String>,
    trigger_index: AtomicI32,
    primed: AtomicI32,
    stop: AtomicBool,
    pause: AtomicBool,
    pointer_visual: AtomicBool,
    restore_mouse: AtomicBool,
    lock_center: AtomicBool,
    lock_current: AtomicBool,
    first_lock: AtomicI32,
    unlock_failures: AtomicI32,
    roi_eligible: AtomicBool,
    roi_global: AtomicBool,
    expand: AtomicI32,
    loop_number: AtomicI32,
    max_miss: AtomicI32,
    poll_gate: Mutex<Option<Arc<WorkerGates>>>,
    yield_gate: Mutex<Option<Arc<WorkerGates>>>,
}

impl WorkerContext {
    pub fn new() -> Self {
        Self {
            binding: Mutex::new((String::new(), String::new())),
            project_directory: Mutex::new(String::new()),
            trigger_index: AtomicI32::new(-1),
            primed: AtomicI32::new(-1),
            stop: AtomicBool::new(false),
            pause: AtomicBool::new(false),
            pointer_visual: AtomicBool::new(true),
            restore_mouse: AtomicBool::new(false),
            lock_center: AtomicBool::new(false),
            lock_current: AtomicBool::new(false),
            first_lock: AtomicI32::new(0),
            unlock_failures: AtomicI32::new(1),
            roi_eligible: AtomicBool::new(false),
            roi_global: AtomicBool::new(false),
            expand: AtomicI32::new(110),
            loop_number: AtomicI32::new(1),
            max_miss: AtomicI32::new(0),
            poll_gate: Mutex::new(None),
            yield_gate: Mutex::new(None),
        }
    }

    pub fn set_binding(&self, title: &str, path: &str) {
        *self.binding.lock().expect("binding") = (title.to_string(), path.to_string());
    }

    pub fn binding(&self) -> (String, String) {
        self.binding.lock().expect("binding").clone()
    }

    pub fn set_project_directory(&self, directory: &str) {
        *self.project_directory.lock().expect("project") = directory.to_string();
    }

    pub fn project_directory(&self) -> String {
        self.project_directory.lock().expect("project").clone()
    }

    pub fn set_trigger_index(&self, index: i32) {
        self.trigger_index.store(index, Ordering::Release);
    }

    pub fn trigger_index(&self) -> i32 {
        self.trigger_index.load(Ordering::Acquire)
    }

    pub fn set_primed(&self, index: i32) {
        self.primed.store(index, Ordering::Release);
    }

    pub fn consume_primed(&self, index: i32) -> bool {
        if index < 0 {
            return false;
        }
        self.primed
            .compare_exchange(index, -1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn set_paused(&self, paused: bool) {
        self.pause.store(paused, Ordering::Release);
    }

    pub fn is_paused(&self) -> bool {
        self.pause.load(Ordering::Acquire)
    }

    pub fn reset_stop(&self) {
        self.stop.store(false, Ordering::Release);
        self.pause.store(false, Ordering::Release);
    }

    pub fn poll_allowed(&self) -> bool {
        self.poll_gate
            .lock()
            .expect("poll")
            .as_ref()
            .map(|gates| gates.poll_allowed())
            .unwrap_or(true)
    }

    pub fn capture_allowed(&self) -> bool {
        self.yield_gate
            .lock()
            .expect("yield")
            .as_ref()
            .map(|gates| gates.capture_allowed())
            .unwrap_or(true)
    }

    pub fn pointer_visual(&self) -> bool {
        self.pointer_visual.load(Ordering::Acquire)
    }

    pub fn restore_mouse(&self) -> bool {
        self.restore_mouse.load(Ordering::Acquire)
    }

    pub fn lock_center(&self) -> bool {
        self.lock_center.load(Ordering::Acquire)
    }

    pub fn lock_current(&self) -> bool {
        self.lock_current.load(Ordering::Acquire)
    }

    pub fn first_lock(&self) -> i32 {
        self.first_lock.load(Ordering::Acquire)
    }

    pub fn unlock_failures(&self) -> i32 {
        self.unlock_failures.load(Ordering::Acquire)
    }

    pub fn roi_session_eligible(&self) -> bool {
        self.roi_eligible.load(Ordering::Acquire)
    }

    pub fn roi_global(&self) -> bool {
        self.roi_global.load(Ordering::Acquire)
    }

    pub fn expand_percent(&self) -> i32 {
        self.expand.load(Ordering::Acquire)
    }

    pub fn loop_number(&self) -> i32 {
        self.loop_number.load(Ordering::Acquire)
    }

    pub fn max_miss(&self) -> i32 {
        self.max_miss.load(Ordering::Acquire)
    }

    fn install_gates(&self, gates: Arc<WorkerGates>, monitoring: bool) {
        *self.poll_gate.lock().expect("poll") = Some(Arc::clone(&gates));
        *self.yield_gate.lock().expect("yield") = if monitoring { Some(gates) } else { None };
    }
}

impl Default for WorkerContext {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProcessBinding {
    pub sub_title: String,
    pub main_process_path: String,
    pub sub_process_path: String,
    pub main_title: String,
}

pub fn process_path(
    binding: &ProcessBinding,
    scope: CaptureTargetScope,
    target_title: &str,
) -> String {
    process_path_for_title(
        &binding.main_title,
        &binding.sub_title,
        &binding.main_process_path,
        &binding.sub_process_path,
        scope,
        target_title,
    )
}

fn roi_session_eligible(feature: &IdleFeature) -> bool {
    feature.mode == FeatureRunMode::RepeatInfinite
        || feature.mode == FeatureRunMode::Trigger
        || (feature.mode == FeatureRunMode::RepeatCount && feature.repeat_count >= 2)
}

fn snap_expand(percent: i32) -> i32 {
    let percent = percent.clamp(50, 300);
    ((percent + 2) / 5) * 5
}

pub fn apply(session: &mut RunSession, context: &WorkerContext) {
    let feature = &session.feature;
    context
        .pointer_visual
        .store(feature.pointer_visual, Ordering::Release);
    context
        .restore_mouse
        .store(feature.restore_mouse, Ordering::Release);
    context
        .lock_center
        .store(feature.lock_center, Ordering::Release);
    context
        .lock_current
        .store(feature.lock_current, Ordering::Release);
    context
        .first_lock
        .store(feature.first_lock, Ordering::Release);
    context
        .unlock_failures
        .store(feature.unlock_failures, Ordering::Release);
    let monitoring =
        session.mode == FeatureRunMode::Trigger && session.phase == TriggerSessionPhase::Monitoring;
    let fail_on_miss = !monitoring
        && feature.misses > 0
        && matches!(
            session.mode,
            FeatureRunMode::RepeatInfinite | FeatureRunMode::Hold
        );
    context
        .max_miss
        .store(if fail_on_miss { 1 } else { 0 }, Ordering::Release);
    context
        .roi_eligible
        .store(roi_session_eligible(feature), Ordering::Release);
    context
        .roi_global
        .store(feature.roi_global, Ordering::Release);
    context
        .expand
        .store(snap_expand(feature.expand), Ordering::Release);
    let loop_number = session.iteration.saturating_add(1).max(1);
    context.loop_number.store(loop_number, Ordering::Release);
    if session.gates.is_none() {
        session.gates = Some(Arc::new(WorkerGates::new()));
    }
    let gates = Arc::clone(session.gates.as_ref().expect("gates"));
    context.install_gates(gates, monitoring);
}

pub struct Preparation {
    pub workflow: Option<Arc<Workflow>>,
    pub context: Option<Arc<WorkerContext>>,
    pub target_title: String,
    pub target_process_path: String,
    pub project_directory: String,
    pub configure_target: bool,
    pub activate_target: bool,
    pub require_target_gate: bool,
    pub configure_monitor: bool,
    pub trigger_block_index: i32,
    pub burst: Option<Arc<AtomicBool>>,
    pub global_capture: Option<Arc<dyn Fn(&str, &str) + Send + Sync>>,
}

impl Preparation {
    pub fn new(workflow: Arc<Workflow>, context: Arc<WorkerContext>) -> Self {
        Self {
            workflow: Some(workflow),
            context: Some(context),
            target_title: String::new(),
            target_process_path: String::new(),
            project_directory: String::new(),
            configure_target: true,
            activate_target: false,
            require_target_gate: false,
            configure_monitor: false,
            trigger_block_index: -1,
            burst: None,
            global_capture: None,
        }
    }
}

pub struct PreparedRun {
    pub workflow: Option<Arc<Workflow>>,
    pub context: Option<Arc<WorkerContext>>,
}

pub fn prepare(
    plan: Preparation,
    activate: Arc<dyn Fn() + Send + Sync>,
) -> Arc<dyn Fn() -> PreparedRun + Send + Sync> {
    Arc::new(move || {
        let _kept = plan.global_capture.as_ref();
        let workflow = plan.workflow.clone();
        let context = plan.context.clone();
        if let (Some(_workflow), Some(context)) = (&workflow, context.as_ref()) {
            if plan.configure_target {
                context.set_binding(&plan.target_title, &plan.target_process_path);
                context.set_project_directory(&plan.project_directory);
                if plan.configure_monitor {
                    context.set_trigger_index(plan.trigger_block_index);
                    context.set_primed(-1);
                }
            }
            let stopped = context.should_stop();
            let gate_open = !plan.require_target_gate || context.poll_allowed();
            if plan.activate_target && !stopped && gate_open {
                let first = match plan.burst.as_ref() {
                    None => true,
                    Some(flag) => !flag.swap(true, Ordering::AcqRel),
                };
                if first {
                    activate();
                }
            }
        }
        PreparedRun { workflow, context }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::Duration;

    use super::*;

    fn fail(message: &str) -> bool {
        eprintln!("Run context check failed: {message}");
        false
    }

    fn probe() -> bool {
        let binding = ProcessBinding {
            sub_title: "Launcher".to_string(),
            main_process_path: "main.exe".to_string(),
            sub_process_path: "launcher.exe".to_string(),
            main_title: String::new(),
        };
        if process_path(&binding, CaptureTargetScope::MainOnly, "Launcher") != "main.exe"
            || process_path(&binding, CaptureTargetScope::SubOnly, "Main") != "launcher.exe"
            || process_path(&binding, CaptureTargetScope::Auto, "App LAUNCHER") != "launcher.exe"
            || process_path(&binding, CaptureTargetScope::Auto, "Main") != "main.exe"
        {
            return fail("main/sub/auto target process routing");
        }

        let context = Arc::new(WorkerContext::new());
        let mut session = RunSession {
            feature: IdleFeature {
                mode: FeatureRunMode::Trigger,
                repeat_count: 1,
                misses: 3,
                pointer_visual: true,
                restore_mouse: false,
                lock_center: false,
                lock_current: false,
                first_lock: 0,
                unlock_failures: 1,
                roi_global: false,
                expand: 110,
            },
            iteration: 0,
            mode: FeatureRunMode::Trigger,
            phase: TriggerSessionPhase::Monitoring,
            gates: None,
        };
        apply(&mut session, &context);
        if context.max_miss() != 0
            || !context.roi_session_eligible()
            || context.roi_global()
            || context.expand_percent() != 110
            || context.loop_number() != 1
            || !context.pointer_visual()
            || context.restore_mouse()
            || context.lock_center()
            || context.lock_current()
            || context.first_lock() != 0
            || context.unlock_failures() != 1
        {
            return fail("idle trigger configuration copies the feature and installs shared gates");
        }
        let gates = Arc::clone(session.gates.as_ref().expect("gates"));
        gates.publish(true, false);

        let done = Arc::new(AtomicBool::new(false));
        let reader_done = Arc::clone(&done);
        let reader_gates = Arc::clone(&gates);
        let last_poll = Arc::new(AtomicBool::new(true));
        let last_capture = Arc::new(AtomicBool::new(false));
        let poll_slot = Arc::clone(&last_poll);
        let capture_slot = Arc::clone(&last_capture);
        let reader = thread::spawn(move || {
            while !reader_done.load(Ordering::Acquire) {
                poll_slot.store(reader_gates.poll_allowed(), Ordering::Release);
                capture_slot.store(reader_gates.capture_allowed(), Ordering::Release);
            }
            poll_slot.store(reader_gates.poll_allowed(), Ordering::Release);
            capture_slot.store(reader_gates.capture_allowed(), Ordering::Release);
        });
        for i in 0..20_000 {
            gates.publish(i % 2 != 0, i % 3 != 0);
        }
        gates.publish(false, true);
        done.store(true, Ordering::Release);
        reader.join().expect("gate reader");
        if last_poll.load(Ordering::Acquire)
            || !last_capture.load(Ordering::Acquire)
            || context.poll_allowed()
            || !context.capture_allowed()
        {
            return fail("concurrent atomic gate publication");
        }

        drop(session);
        if context.poll_allowed() || !context.capture_allowed() {
            return fail("callbacks retain gates after owning session is destroyed");
        }

        context.set_binding("first", "first.exe");
        let (started_tx, started_rx) = mpsc::channel();
        let binding_done = Arc::new(AtomicBool::new(false));
        let reader_done = Arc::clone(&binding_done);
        let reader_context = Arc::clone(&context);
        let reader = thread::spawn(move || {
            let mut started = false;
            while !reader_done.load(Ordering::Acquire) {
                let (title, path) = reader_context.binding();
                if path != format!("{title}.exe") {
                    return false;
                }
                if !started {
                    let _ = started_tx.send(());
                    started = true;
                }
            }
            true
        });
        if started_rx.recv_timeout(Duration::from_secs(3)).is_err() {
            binding_done.store(true, Ordering::Release);
            let _ = reader.join();
            return fail("binding reader starts within deadline");
        }
        for i in 0..20_000 {
            let title = if i % 2 == 0 { "first" } else { "second" };
            context.set_binding(title, &format!("{title}.exe"));
        }
        binding_done.store(true, Ordering::Release);
        if !reader.join().expect("binding reader") {
            return fail(
                "title and process path remain a coherent snapshot under concurrent updates",
            );
        }

        let workflow = Arc::new(Workflow::default());
        let source = Arc::clone(&workflow);
        let activations = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&activations);
        let activate: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            counter.fetch_add(1, Ordering::AcqRel);
        });
        let global_calls = Arc::new(AtomicUsize::new(0));
        let calls = Arc::clone(&global_calls);
        let mut plan = Preparation::new(Arc::clone(&source), Arc::clone(&context));
        plan.target_title = "owned-session-title".to_string();
        plan.target_process_path = "owned.exe".to_string();
        plan.project_directory = "owned/project".to_string();
        plan.configure_monitor = true;
        plan.trigger_block_index = 3;
        plan.activate_target = true;
        plan.require_target_gate = true;
        plan.burst = Some(Arc::new(AtomicBool::new(false)));
        plan.global_capture = Some(Arc::new(move |_title: &str, _path: &str| {
            calls.fetch_add(1, Ordering::AcqRel);
        }));
        let burst = Arc::clone(plan.burst.as_ref().expect("burst"));
        drop(workflow);
        let prepare_run = prepare(plan, Arc::clone(&activate));
        let prepared = prepare_run();
        let (prepared_workflow, prepared_context) =
            match (&prepared.workflow, &prepared.context) {
                (Some(workflow), Some(context)) => (Arc::clone(workflow), Arc::clone(context)),
                _ => return fail(
                    "preparer owns inputs, honors target gate and preserves global capture binding",
                ),
            };
        let (title, path) = context.binding();
        if !Arc::ptr_eq(&prepared_workflow, &source)
            || !Arc::ptr_eq(&prepared_context, &context)
            || activations.load(Ordering::Acquire) != 0
            || title != "owned-session-title"
            || path != "owned.exe"
            || context.project_directory() != "owned/project"
            || context.trigger_index() != 3
            || global_calls.load(Ordering::Acquire) != 0
        {
            return fail(
                "preparer owns inputs, honors target gate and preserves global capture binding",
            );
        }

        gates.publish(true, true);
        let mut joins = Vec::new();
        for _ in 0..8 {
            let workflow = Arc::clone(&source);
            let burst = Arc::clone(&burst);
            let activate = Arc::clone(&activate);
            joins.push(thread::spawn(move || {
                let mut plan = Preparation::new(workflow, Arc::new(WorkerContext::new()));
                plan.configure_target = false;
                plan.activate_target = true;
                plan.burst = Some(burst);
                prepare(plan, activate)();
            }));
        }
        for join in joins {
            join.join().expect("burst");
        }
        if activations.load(Ordering::Acquire) != 1 {
            return fail("burst token permits activation once");
        }

        context.request_stop();
        context.set_paused(true);
        prepare_run();
        if !context.should_stop()
            || !context.is_paused()
            || activations.load(Ordering::Acquire) != 1
        {
            return fail("worker preparation cannot erase pending stop or pause");
        }

        context.set_trigger_index(-1);
        context.set_primed(7);
        let action = prepare(
            Preparation::new(Arc::clone(&source), Arc::clone(&context)),
            Arc::clone(&activate),
        );
        action();
        let (title, path) = context.binding();
        if context.trigger_index() != -1
            || !title.is_empty()
            || !path.is_empty()
            || context.project_directory() != ""
            || !context.consume_primed(7)
        {
            return fail("ordinary action preparation preserves primed trigger handoff");
        }

        context.reset_stop();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (finished_tx, finished_rx) = mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop_flag);
        let delayed = Arc::clone(&prepare_run);
        thread::spawn(move || {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
            let prepared = delayed();
            if flag.load(Ordering::Acquire) {
                if let Some(context) = prepared.context {
                    context.request_stop();
                }
            }
            let _ = finished_tx.send(());
        });
        if entered_rx.recv_timeout(Duration::from_secs(3)).is_err() {
            let _ = release_tx.send(());
            return fail("engine preparation starts within deadline");
        }
        stop_flag.store(true, Ordering::Release);
        let _ = release_tx.send(());
        if finished_rx.recv_timeout(Duration::from_secs(4)).is_err() || !context.should_stop() {
            return fail("queued engine stop survives delayed owned preparation");
        }
        true
    }

    #[test]
    fn run_context_matches_scripted_probe() {
        assert!(probe());
    }
}
