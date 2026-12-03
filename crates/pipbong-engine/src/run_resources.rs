//! A live workflow keeps its cloned blocks until the run is idle.
//! A background run with the same feature id keeps its own blocks.
//! Worker hooks keep that snapshot after this configurator is gone.
//! The real wait engine and the window stay in C++.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pipbong_model::Workflow;
use pipbong_policy::{
    workflow_refresh_on_project_edit, FeatureRunMode, SessionRunPolicyInput, TriggerSessionPhase,
    WorkflowRefreshDecision,
};

use crate::run_ui::RunUiPublisher;
use crate::worker_repeat::{RepeatBudget, RepeatConfig, RepeatOptions, WorkerRepeatController};

const WORKFLOW_REFRESH_WARNING: &str = "워크플로 변경은 현재 감시·동작이 끝난 뒤 반영됩니다";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub project_key: u64,
    pub owner: String,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub title: String,
    pub process: String,
    pub directory: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRef {
    pub project_key: u64,
    pub id: String,
}

#[derive(Clone)]
pub struct ResourceHost {
    pub workspace: Arc<dyn Fn() -> Workspace + Send + Sync>,
    pub sessions: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    pub session: Arc<dyn Fn(&str) -> Option<Arc<ResourceSession>> + Send + Sync>,
    pub feature: Arc<dyn Fn(&ResourceSession) -> Option<FeatureRef> + Send + Sync>,
    pub project_feature: Arc<dyn Fn(u64, &str) -> Option<FeatureRef> + Send + Sync>,
    pub workflow: Arc<dyn Fn(&FeatureRef) -> Option<Workflow> + Send + Sync>,
    pub options: Arc<dyn Fn(&FeatureRef) -> Option<RepeatOptions> + Send + Sync>,
    pub binding: Arc<dyn Fn(&ResourceSession, bool) -> Binding + Send + Sync>,
    pub target_allowed: Arc<dyn Fn(&ResourceSession, &FeatureRef) -> bool + Send + Sync>,
    pub capture_allowed: Arc<dyn Fn(&ResourceSession) -> bool + Send + Sync>,
    pub repeat_allowed: Arc<dyn Fn(&ResourceSession, &FeatureRef) -> bool + Send + Sync>,
    pub hold_reader: Arc<dyn Fn(&str) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> + Send + Sync>,
    pub warning: Arc<dyn Fn(&str) + Send + Sync>,
    pub after_batch: Arc<dyn Fn(&ResourceSession, Option<&FeatureRef>) + Send + Sync>,
}

struct WorkerGates {
    flags: AtomicU32,
}

impl WorkerGates {
    fn new() -> Self {
        Self {
            flags: AtomicU32::new(0),
        }
    }

    fn publish(&self, target: bool, capture: bool) {
        let bits = u32::from(target) | (u32::from(capture) << 1);
        self.flags.store(bits, Ordering::Release);
    }

    fn target_allowed(&self) -> bool {
        self.flags.load(Ordering::Acquire) & 1 != 0
    }

    fn capture_allowed(&self) -> bool {
        self.flags.load(Ordering::Acquire) & 2 != 0
    }
}

struct RepeatHooks {
    delay: Option<Arc<dyn Fn() -> i32 + Send + Sync>>,
    should_continue: Option<Arc<dyn Fn(bool, bool) -> bool + Send + Sync>>,
    on_iteration: Option<Arc<dyn Fn(bool, i64, String) + Send + Sync>>,
}

pub struct ResourceContext {
    binding: Mutex<Binding>,
    gates: Mutex<Option<Arc<WorkerGates>>>,
    hooks: Mutex<RepeatHooks>,
    max_miss: AtomicI32,
    yield_gate: AtomicBool,
}

impl ResourceContext {
    pub fn new() -> Self {
        Self {
            binding: Mutex::new(Binding {
                title: String::new(),
                process: String::new(),
                directory: String::new(),
            }),
            gates: Mutex::new(None),
            hooks: Mutex::new(RepeatHooks {
                delay: None,
                should_continue: None,
                on_iteration: None,
            }),
            max_miss: AtomicI32::new(0),
            yield_gate: AtomicBool::new(false),
        }
    }

    pub fn directory(&self) -> String {
        lock(&self.binding).directory.clone()
    }

    pub fn title(&self) -> String {
        lock(&self.binding).title.clone()
    }

    pub fn process(&self) -> String {
        lock(&self.binding).process.clone()
    }

    pub fn set_directory(&self, directory: impl Into<String>) {
        lock(&self.binding).directory = directory.into();
    }

    fn set_binding(&self, binding: Binding) {
        *lock(&self.binding) = binding;
    }

    fn install_gates(&self, gates: Arc<WorkerGates>) {
        *lock(&self.gates) = Some(gates);
    }

    pub fn scoped_poll_allowed(&self) -> bool {
        let gates = lock(&self.gates).clone();
        match gates {
            Some(gates) => gates.target_allowed(),
            None => true,
        }
    }

    pub fn capture_allowed(&self) -> bool {
        let gates = lock(&self.gates).clone();
        match gates {
            Some(gates) => gates.capture_allowed(),
            None => false,
        }
    }

    pub fn max_miss(&self) -> i32 {
        self.max_miss.load(Ordering::Acquire)
    }

    pub fn yield_gate(&self) -> bool {
        self.yield_gate.load(Ordering::Acquire)
    }

    fn set_limits(&self, max_miss: i32, yield_gate: bool) {
        self.max_miss.store(max_miss, Ordering::Release);
        self.yield_gate.store(yield_gate, Ordering::Release);
    }

    pub fn delay_ms(&self) -> i32 {
        let delay = lock(&self.hooks).delay.clone();
        delay.map(|delay| delay().max(0)).unwrap_or(0)
    }

    pub fn should_continue(&self, success: bool, detection_failed: bool) -> bool {
        let hook = lock(&self.hooks).should_continue.clone();
        hook.map(|hook| hook(success, detection_failed))
            .unwrap_or(false)
    }

    pub fn has_fast_repeat(&self) -> bool {
        lock(&self.hooks).on_iteration.is_some()
    }

    pub fn notify(&self, success: bool, elapsed_ms: i64, message: &str) {
        let hook = lock(&self.hooks).on_iteration.clone();
        if let Some(hook) = hook {
            hook(success, elapsed_ms, message.to_string());
        }
    }

    fn set_hooks(
        &self,
        delay: Arc<dyn Fn() -> i32 + Send + Sync>,
        should_continue: Arc<dyn Fn(bool, bool) -> bool + Send + Sync>,
        on_iteration: Arc<dyn Fn(bool, i64, String) + Send + Sync>,
    ) {
        let mut hooks = lock(&self.hooks);
        hooks.delay = Some(delay);
        hooks.should_continue = Some(should_continue);
        hooks.on_iteration = Some(on_iteration);
    }

    fn clear_hooks(&self) {
        let mut hooks = lock(&self.hooks);
        hooks.delay = None;
        hooks.should_continue = None;
        hooks.on_iteration = None;
    }
}

impl Default for ResourceContext {
    fn default() -> Self {
        Self::new()
    }
}

struct SessionBody {
    profile: String,
    feature_id: String,
    mode: FeatureRunMode,
    phase: TriggerSessionPhase,
    repeat_session: bool,
    hold_run_active: bool,
    hold_lane: bool,
    repeat_remaining: i32,
    consecutive_failures: i32,
    engine_running: bool,
    engine_id: u64,
    workflow: Option<Workflow>,
    deferred: bool,
    context: Option<Arc<ResourceContext>>,
    worker: Option<Arc<WorkerRepeatController>>,
    budget: Option<Arc<RepeatBudget>>,
    gates: Option<Arc<WorkerGates>>,
}

pub struct ResourceSession {
    body: Mutex<SessionBody>,
    chrome: Arc<crate::run_ui::ChromeSlot>,
}

impl ResourceSession {
    pub fn new(feature_id: impl Into<String>, profile: impl Into<String>) -> Arc<Self> {
        static NEXT_ENGINE: AtomicU64 = AtomicU64::new(1);
        let feature_id = feature_id.into();
        let profile = profile.into();
        let chrome = crate::run_ui::ChromeSlot::new(crate::run_ui::RunChrome::new(
            feature_id.clone(),
            profile.clone(),
        ));
        Arc::new(Self {
            chrome,
            body: Mutex::new(SessionBody {
                profile,
                feature_id,
                mode: FeatureRunMode::RepeatCount,
                phase: TriggerSessionPhase::None,
                repeat_session: true,
                hold_run_active: false,
                hold_lane: false,
                repeat_remaining: 4,
                consecutive_failures: 0,
                engine_running: false,
                engine_id: NEXT_ENGINE.fetch_add(1, Ordering::Relaxed),
                workflow: None,
                deferred: false,
                context: None,
                worker: None,
                budget: None,
                gates: None,
            }),
        })
    }

    pub fn chrome(&self) -> Arc<crate::run_ui::ChromeSlot> {
        Arc::clone(&self.chrome)
    }

    pub fn profile_id(&self) -> String {
        lock(&self.body).profile.clone()
    }

    pub fn feature_id(&self) -> String {
        lock(&self.body).feature_id.clone()
    }

    pub fn engine_id(&self) -> u64 {
        lock(&self.body).engine_id
    }

    pub fn mode(&self) -> FeatureRunMode {
        lock(&self.body).mode
    }

    pub fn phase(&self) -> TriggerSessionPhase {
        lock(&self.body).phase
    }

    pub fn repeat_session(&self) -> bool {
        lock(&self.body).repeat_session
    }

    pub fn set_repeat_session(&self, enabled: bool) {
        lock(&self.body).repeat_session = enabled;
    }

    pub fn set_engine_running(&self, running: bool) {
        lock(&self.body).engine_running = running;
    }

    pub fn deferred(&self) -> bool {
        lock(&self.body).deferred
    }

    pub fn set_deferred(&self, deferred: bool) {
        lock(&self.body).deferred = deferred;
    }

    pub fn idle(&self) -> bool {
        let body = lock(&self.body);
        !body.hold_lane && !body.engine_running
    }

    pub fn policy(&self) -> SessionRunPolicyInput {
        let body = lock(&self.body);
        SessionRunPolicyInput {
            running_mode: body.mode,
            trigger_phase: body.phase,
            repeat_session: body.repeat_session,
            hold_run_active: body.hold_run_active,
            repeat_remaining: body.repeat_remaining,
            engine_running: body.engine_running || body.hold_lane,
            run_loop_number: 1,
            ..SessionRunPolicyInput::default()
        }
    }

    pub fn context(&self) -> Option<Arc<ResourceContext>> {
        lock(&self.body).context.as_ref().map(Arc::clone)
    }

    pub fn has_context(&self) -> bool {
        lock(&self.body).context.is_some()
    }

    pub fn install_context(&self, context: Arc<ResourceContext>) {
        lock(&self.body).context = Some(context);
    }

    pub fn has_workflow(&self) -> bool {
        lock(&self.body).workflow.is_some()
    }

    pub fn wait_ms(&self) -> Option<i64> {
        let body = lock(&self.body);
        let workflow = body.workflow.as_ref()?;
        match workflow.blocks.first()? {
            pipbong_model::Block::Wait(wait) => Some(wait.ms),
            _ => None,
        }
    }

    pub fn loop_region_count(&self) -> usize {
        lock(&self.body)
            .workflow
            .as_ref()
            .map(|workflow| workflow.loop_regions.len())
            .unwrap_or(0)
    }

    pub fn directory(&self) -> String {
        self.context()
            .map(|context| context.directory())
            .unwrap_or_default()
    }

    pub fn binding_title(&self) -> String {
        self.context()
            .map(|context| context.title())
            .unwrap_or_default()
    }

    pub fn binding_process(&self) -> String {
        self.context()
            .map(|context| context.process())
            .unwrap_or_default()
    }

    pub fn has_worker(&self) -> bool {
        lock(&self.body).worker.is_some()
    }

    pub fn keeps_repeat_budget(&self) -> bool {
        lock(&self.body).budget.is_some()
    }

    pub fn has_fast_repeat(&self) -> bool {
        self.context()
            .map(|context| context.has_fast_repeat())
            .unwrap_or(false)
    }

    pub fn delay_ms(&self) -> i32 {
        self.context()
            .map(|context| context.delay_ms())
            .unwrap_or(0)
    }

    pub fn scoped_poll_allowed(&self) -> bool {
        self.context()
            .map(|context| context.scoped_poll_allowed())
            .unwrap_or(true)
    }

    pub fn capture_allowed(&self) -> bool {
        self.context()
            .map(|context| context.capture_allowed())
            .unwrap_or(false)
    }

    pub fn max_miss(&self) -> i32 {
        self.context()
            .map(|context| context.max_miss())
            .unwrap_or(0)
    }

    pub fn yield_gate(&self) -> bool {
        self.context()
            .map(|context| context.yield_gate())
            .unwrap_or(false)
    }

    pub fn completed_loops(&self) -> i32 {
        lock(&self.chrome.data).completed_loop_count
    }

    fn set_workflow(&self, workflow: Workflow) {
        let mut body = lock(&self.body);
        body.workflow = Some(workflow);
        body.deferred = false;
    }

    fn repeat_remaining(&self) -> i32 {
        lock(&self.body).repeat_remaining
    }

    fn consecutive_failures(&self) -> i32 {
        lock(&self.body).consecutive_failures
    }

    fn gates_or_create(&self) -> Arc<WorkerGates> {
        let mut body = lock(&self.body);
        if body.gates.is_none() {
            body.gates = Some(Arc::new(WorkerGates::new()));
        }
        Arc::clone(body.gates.as_ref().expect("gates"))
    }

    fn gates(&self) -> Option<Arc<WorkerGates>> {
        lock(&self.body).gates.as_ref().map(Arc::clone)
    }

    fn worker(&self) -> Option<Arc<WorkerRepeatController>> {
        lock(&self.body).worker.as_ref().map(Arc::clone)
    }

    fn store_repeat(&self, worker: Arc<WorkerRepeatController>, budget: Arc<RepeatBudget>) {
        let mut body = lock(&self.body);
        body.worker = Some(worker);
        body.budget = Some(budget);
    }

    fn clear_repeat(&self) {
        let mut body = lock(&self.body);
        body.worker = None;
        body.budget = None;
    }
}

struct Ticket {
    alive: Arc<AtomicBool>,
    host: ResourceHost,
    id: String,
    owner: String,
    original: Arc<ResourceSession>,
    context: Option<Arc<ResourceContext>>,
    engine_id: u64,
    workspace: Workspace,
}

impl Ticket {
    fn current(&self) -> Option<Arc<ResourceSession>> {
        if !self.alive.load(Ordering::Acquire) {
            return None;
        }
        let found = (self.host.session)(&self.id)?;
        if !Arc::ptr_eq(&found, &self.original) {
            return None;
        }
        if found.profile_id() != self.owner || found.engine_id() != self.engine_id {
            return None;
        }
        if !same_context(&found.context(), &self.context) {
            return None;
        }
        Some(found)
    }

    fn workspace(&self) -> bool {
        if !self.alive.load(Ordering::Acquire) {
            return false;
        }
        let now = (self.host.workspace)();
        now.project_key == self.workspace.project_key
            && now.owner == self.workspace.owner
            && now.generation == self.workspace.generation
    }

    fn feature(&self) -> Option<FeatureRef> {
        self.current()?;
        let feature = (self.host.feature)(&self.original)?;
        if self.current().is_none() || !self.workspace() {
            return None;
        }
        Some(feature)
    }
}

fn same_context(left: &Option<Arc<ResourceContext>>, right: &Option<Arc<ResourceContext>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

struct Inner {
    alive: Arc<AtomicBool>,
    host: ResourceHost,
    publisher: Arc<RunUiPublisher>,
}

pub struct RunSessionResources {
    inner: Arc<Inner>,
}

impl RunSessionResources {
    pub fn new(publisher: Arc<RunUiPublisher>, host: ResourceHost) -> Self {
        Self {
            inner: Arc::new(Inner {
                alive: Arc::new(AtomicBool::new(true)),
                host,
                publisher,
            }),
        }
    }

    fn ticket(&self, session: &Arc<ResourceSession>) -> Ticket {
        Ticket {
            alive: Arc::clone(&self.inner.alive),
            host: self.inner.host.clone(),
            id: session.feature_id(),
            owner: session.profile_id(),
            original: Arc::clone(session),
            context: session.context(),
            engine_id: session.engine_id(),
            workspace: (self.inner.host.workspace)(),
        }
    }

    pub fn refresh_workflow(&self, session: &Arc<ResourceSession>) -> bool {
        let ticket = self.ticket(session);
        let Some(feature) = ticket.feature() else {
            return false;
        };
        let Some(workflow) = (self.inner.host.workflow)(&feature) else {
            return false;
        };
        if ticket.current().is_none() || !ticket.workspace() {
            return false;
        }
        session.set_workflow(workflow);
        true
    }

    pub fn apply_deferred(&self, session: &Arc<ResourceSession>) -> bool {
        if !session.deferred() || !session.idle() {
            return false;
        }
        self.refresh_workflow(session)
    }

    pub fn request_refresh(&self, id: &str) {
        let Some(session) = (self.inner.host.session)(id) else {
            return;
        };
        let ticket = self.ticket(&session);
        if !ticket.workspace() {
            return;
        }
        let owner = session.profile_id();
        let workspace = (self.inner.host.workspace)();
        if workspace.project_key == 0 || (!owner.is_empty() && owner != workspace.owner) {
            return;
        }
        let active = (self.inner.host.project_feature)(workspace.project_key, id);
        let current = ticket.feature();
        if active.is_none() || current.as_ref() != active.as_ref() {
            return;
        }
        match workflow_refresh_on_project_edit(&session.policy()) {
            WorkflowRefreshDecision::SkipInactive => {}
            WorkflowRefreshDecision::Defer => {
                let notify = !session.deferred();
                session.set_deferred(true);
                if notify {
                    (self.inner.host.warning)(WORKFLOW_REFRESH_WARNING);
                }
            }
            WorkflowRefreshDecision::Immediate => {
                let _ = self.refresh_workflow(&session);
            }
        }
    }

    pub fn ensure(&self, session: &Arc<ResourceSession>, refresh: bool, defer_clone: bool) -> bool {
        let ticket = self.ticket(session);
        if ticket.feature().is_none() {
            return false;
        }
        if (refresh || !session.has_workflow()) && !defer_clone {
            let Some(feature) = ticket.feature() else {
                return false;
            };
            let Some(workflow) = (self.inner.host.workflow)(&feature) else {
                return false;
            };
            session.set_workflow(workflow);
        }
        if !session.has_context() {
            session.install_context(Arc::new(ResourceContext::new()));
        }
        self.sync_context(session, true)
    }

    pub fn sync_context(&self, session: &Arc<ResourceSession>, refresh_binding: bool) -> bool {
        let Some(context) = session.context() else {
            return false;
        };
        if !self.inner.alive.load(Ordering::Acquire) {
            return false;
        }
        let ticket = self.ticket(session);
        let registered = (self.inner.host.session)(&ticket.id)
            .map(|found| Arc::ptr_eq(&found, session))
            .unwrap_or(false);
        let binding = (self.inner.host.binding)(session, refresh_binding);
        if !self.inner.alive.load(Ordering::Acquire)
            || !ticket.workspace()
            || (registered && ticket.current().is_none())
        {
            return false;
        }
        context.set_binding(binding);
        true
    }

    pub fn apply_policies(&self, session: &Arc<ResourceSession>) -> bool {
        let ticket = self.ticket(session);
        let Some(feature) = ticket.feature() else {
            return false;
        };
        if !session.idle() || session.context().is_none() {
            return false;
        }
        let Some(options) = (self.inner.host.options)(&feature) else {
            return false;
        };
        self.install_gates(session, &options);
        self.synchronize();
        true
    }

    fn install_gates(&self, session: &ResourceSession, options: &RepeatOptions) {
        let mode = session.mode();
        let phase = session.phase();
        let monitoring =
            mode == FeatureRunMode::Trigger && phase == TriggerSessionPhase::Monitoring;
        let fail_on_miss = !monitoring
            && options.failure_limit > 0
            && (mode == FeatureRunMode::RepeatInfinite || mode == FeatureRunMode::Hold);
        let gates = session.gates_or_create();
        if let Some(context) = session.context() {
            context.install_gates(gates);
            context.set_limits(if fail_on_miss { 1 } else { 0 }, monitoring);
        }
    }

    pub fn configure_repeat(&self, session: &Arc<ResourceSession>) -> bool {
        let ticket = self.ticket(session);
        if session.context().is_none() || !session.idle() || ticket.feature().is_none() {
            return false;
        }
        let mode = session.mode();
        let repeatable = session.repeat_session()
            && (mode == FeatureRunMode::Hold
                || mode == FeatureRunMode::RepeatInfinite
                || mode == FeatureRunMode::RepeatCount);
        if !repeatable {
            session.clear_repeat();
            if let Some(context) = session.context() {
                context.clear_hooks();
            }
            self.inner.publisher.retire(&session.feature_id());
            return true;
        }
        let Some(feature) = ticket.feature() else {
            return false;
        };
        let Some(options) = (self.inner.host.options)(&feature) else {
            return false;
        };
        let policy = session.policy();
        let failures = session.consecutive_failures();
        let reader = (self.inner.host.hold_reader)(&session.feature_id());
        if ticket.current().is_none() || !ticket.workspace() {
            return false;
        }
        let foreground = (self.inner.host.repeat_allowed)(session, &feature);
        if ticket.current().is_none() || !ticket.workspace() {
            return false;
        }
        let remaining = if mode == FeatureRunMode::RepeatCount {
            session.repeat_remaining()
        } else {
            0
        };
        let budget = Arc::new(RepeatBudget::new(remaining));
        let control = Arc::new(WorkerRepeatController::new(
            RepeatConfig {
                policy,
                initial_failures: failures,
                options,
            },
            Arc::downgrade(&budget),
            reader,
        ));
        control.set_foreground_allowed(foreground);
        session.store_repeat(Arc::clone(&control), budget);
        let channel = self.inner.publisher.begin(&session.feature_id());
        let Some(context) = session.context() else {
            return false;
        };
        let delay_control = Arc::clone(&control);
        let continue_control = Arc::clone(&control);
        let record = channel;
        context.set_hooks(
            Arc::new(move || delay_control.delay_ms()),
            Arc::new(move |success, failed| continue_control.should_continue(success, failed)),
            Arc::new(move |success, elapsed, message| record.record(success, elapsed, message)),
        );
        true
    }

    pub fn synchronize(&self) {
        if !self.inner.alive.load(Ordering::Acquire) {
            return;
        }
        let ids = (self.inner.host.sessions)();
        for id in ids {
            if !self.inner.alive.load(Ordering::Acquire) {
                return;
            }
            let Some(session) = (self.inner.host.session)(&id) else {
                continue;
            };
            let ticket = self.ticket(&session);
            let feature = ticket.feature();
            if ticket.current().is_none() || !ticket.workspace() {
                continue;
            }
            let gates = session.gates();
            let worker = session.worker();
            let target = if let Some(feature) = feature.as_ref() {
                (self.inner.host.target_allowed)(&session, feature)
            } else {
                false
            };
            if ticket.current().is_none() || !ticket.workspace() {
                continue;
            }
            let capture = (self.inner.host.capture_allowed)(&session);
            if ticket.current().is_none() || !ticket.workspace() {
                continue;
            }
            let foreground = if let Some(feature) = feature.as_ref() {
                (self.inner.host.repeat_allowed)(&session, feature)
            } else {
                false
            };
            if ticket.current().is_none() || !ticket.workspace() {
                continue;
            }
            if let Some(gates) = gates {
                gates.publish(target, capture);
            }
            if let Some(worker) = worker {
                worker.set_foreground_allowed(foreground);
                if let Some(feature) = feature.as_ref() {
                    if let Some(options) = (self.inner.host.options)(feature) {
                        worker.update_options(options);
                    }
                }
            }
        }
    }

    pub fn after_batch(&self, session: &Arc<ResourceSession>) {
        let ticket = self.ticket(session);
        let feature = ticket.feature();
        if ticket.current().is_none() || !ticket.workspace() {
            return;
        }
        if let Some(worker) = session.worker() {
            let allowed = if let Some(feature) = feature.as_ref() {
                (self.inner.host.repeat_allowed)(session, feature)
            } else {
                false
            };
            if ticket.current().is_none() || !ticket.workspace() {
                return;
            }
            worker.set_foreground_allowed(allowed);
            if let Some(feature) = feature.as_ref() {
                if let Some(options) = (self.inner.host.options)(feature) {
                    worker.update_options(options);
                }
            }
        }
        if ticket.current().is_some() && ticket.workspace() {
            (self.inner.host.after_batch)(session, feature.as_ref());
        }
    }
}

impl Drop for RunSessionResources {
    fn drop(&mut self) {
        self.inner.alive.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, Weak};
    use std::thread;

    use super::{
        Binding, FeatureRef, ResourceContext, ResourceHost, ResourceSession, RunSessionResources,
        Workspace, WORKFLOW_REFRESH_WARNING,
    };
    use crate::run_ui::{RunUiHost, RunUiPublisher};
    use crate::worker_repeat::{RepeatOptions, WorkerRepeatController};
    use pipbong_model::{Block, LoopRegion, Project, WaitBlock};

    const ACTIVE: u64 = 1;
    const BACKGROUND: u64 = 2;

    fn expect(condition: bool, label: &str) {
        if !condition {
            panic!("Run resources FAILED: {label}");
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    struct World {
        sessions: Mutex<HashMap<String, Arc<ResourceSession>>>,
        active: Mutex<Project>,
        background: Mutex<Project>,
        target_ok: AtomicBool,
        capture_ok: AtomicBool,
        repeat_ok: AtomicBool,
        warnings: AtomicU32,
        last_warning: Mutex<String>,
        marked: AtomicBool,
        batch_owner: Mutex<String>,
        on_bind: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        on_warning: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    }

    impl World {
        fn new() -> Self {
            Self {
                sessions: Mutex::new(HashMap::new()),
                active: Mutex::new(Project::new()),
                background: Mutex::new(Project::new()),
                target_ok: AtomicBool::new(true),
                capture_ok: AtomicBool::new(true),
                repeat_ok: AtomicBool::new(true),
                warnings: AtomicU32::new(0),
                last_warning: Mutex::new(String::new()),
                marked: AtomicBool::new(false),
                batch_owner: Mutex::new(String::new()),
                on_bind: Mutex::new(None),
                on_warning: Mutex::new(None),
            }
        }

        fn project(&self, key: u64) -> &Mutex<Project> {
            if key == BACKGROUND {
                &self.background
            } else {
                &self.active
            }
        }

        fn add(&self, key: u64, id: &str, name: &str, ms: i64) -> FeatureRef {
            let mut project = lock(self.project(key));
            project.add_feature_with_id(id, name);
            let feature = project.feature_by_id_mut(id).expect("feature");
            feature.workflow_mut().blocks.push(Block::Wait(WaitBlock {
                ms,
                min_ms: 0,
                max_ms: 0,
                random_range: false,
            }));
            FeatureRef {
                project_key: key,
                id: id.to_string(),
            }
        }

        fn set_wait(&self, key: u64, id: &str, ms: i64) {
            let mut project = lock(self.project(key));
            let feature = project.feature_by_id_mut(id).expect("feature");
            if let Some(Block::Wait(wait)) = feature.workflow_mut().blocks.first_mut() {
                wait.ms = ms;
            }
        }

        fn push_region(&self, key: u64, id: &str) {
            let mut project = lock(self.project(key));
            let feature = project.feature_by_id_mut(id).expect("feature");
            feature.workflow_mut().loop_regions.push(LoopRegion {
                id: "probe".into(),
                start_index: 1,
                end_index: 1,
                exit_condition: "DetectionFailed".into(),
                detection_miss_limit: 1,
            });
        }

        fn pop_region(&self, key: u64, id: &str) {
            let mut project = lock(self.project(key));
            let feature = project.feature_by_id_mut(id).expect("feature");
            feature.workflow_mut().loop_regions.pop();
        }

        fn set_interval(&self, key: u64, id: &str, ms: i64) {
            let mut project = lock(self.project(key));
            project
                .feature_by_id_mut(id)
                .expect("feature")
                .set_loop_interval_ms(ms);
        }

        fn make(self: &Arc<Self>, id: &str, profile: &str) -> Arc<ResourceSession> {
            let session = ResourceSession::new(id, profile);
            lock(&self.sessions).insert(id.to_string(), Arc::clone(&session));
            session
        }

        fn find(&self, id: &str) -> Option<Arc<ResourceSession>> {
            lock(&self.sessions).get(id).map(Arc::clone)
        }

        fn owner_feature(&self, session: &ResourceSession) -> Option<FeatureRef> {
            let key = if session.profile_id() == "background" {
                BACKGROUND
            } else {
                ACTIVE
            };
            let id = session.feature_id();
            let project = lock(self.project(key));
            project.feature_by_id(&id).map(|_| FeatureRef {
                project_key: key,
                id,
            })
        }

        fn project_feature(&self, key: u64, id: &str) -> Option<FeatureRef> {
            if key != ACTIVE && key != BACKGROUND {
                return None;
            }
            let project = lock(self.project(key));
            project.feature_by_id(id).map(|_| FeatureRef {
                project_key: key,
                id: id.to_string(),
            })
        }

        fn workflow_of(&self, feature: &FeatureRef) -> Option<pipbong_model::Workflow> {
            if feature.project_key != ACTIVE && feature.project_key != BACKGROUND {
                return None;
            }
            let project = lock(self.project(feature.project_key));
            project
                .feature_by_id(&feature.id)
                .map(|feature| feature.workflow().clone())
        }

        fn options_of(&self, feature: &FeatureRef) -> Option<RepeatOptions> {
            if feature.project_key != ACTIVE && feature.project_key != BACKGROUND {
                return None;
            }
            let project = lock(self.project(feature.project_key));
            project
                .feature_by_id(&feature.id)
                .map(WorkerRepeatController::options_from_feature)
        }

        fn feature_name(&self, feature: &FeatureRef) -> Option<String> {
            if feature.project_key != ACTIVE && feature.project_key != BACKGROUND {
                return None;
            }
            let project = lock(self.project(feature.project_key));
            project
                .feature_by_id(&feature.id)
                .map(|feature| feature.name().to_string())
        }

        fn ui_host(self: &Arc<Self>) -> RunUiHost {
            let world = Arc::clone(self);
            RunUiHost {
                session: Arc::new(move |id| world.find(id).map(|session| session.chrome())),
                active_repeat_count: Arc::new(|| 1),
                is_displayed: Arc::new(|_| true),
                timing: Arc::new(|| {}),
                log: Arc::new(|_, _, _| {}),
                after_batch: Arc::new(|_| {}),
                refresh_run_ui: Arc::new(|| {}),
                now_ms: Arc::new(|| 0),
            }
        }

        fn resource_host(self: &Arc<Self>) -> ResourceHost {
            let sessions = Arc::clone(self);
            let session = Arc::clone(self);
            let feature = Arc::clone(self);
            let project_feature = Arc::clone(self);
            let workflow = Arc::clone(self);
            let options = Arc::clone(self);
            let binding = Arc::clone(self);
            let target = Arc::clone(self);
            let capture = Arc::clone(self);
            let repeat = Arc::clone(self);
            let warning = Arc::clone(self);
            let after_batch = Arc::clone(self);
            ResourceHost {
                workspace: Arc::new(move || Workspace {
                    project_key: ACTIVE,
                    owner: "active".into(),
                    generation: 1,
                }),
                sessions: Arc::new(move || lock(&sessions.sessions).keys().cloned().collect()),
                session: Arc::new(move |id| session.find(id)),
                feature: Arc::new(move |session| feature.owner_feature(session)),
                project_feature: Arc::new(move |key, id| project_feature.project_feature(key, id)),
                workflow: Arc::new(move |feature| workflow.workflow_of(feature)),
                options: Arc::new(move |feature| options.options_of(feature)),
                binding: Arc::new(move |session, _refresh| {
                    let value = Binding {
                        title: "owned-title".into(),
                        process: "C:/owned.exe".into(),
                        directory: format!("{}/directory", session.profile_id()),
                    };
                    let callback = lock(&binding.on_bind).clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                    value
                }),
                target_allowed: Arc::new(move |_session, _feature| {
                    target.target_ok.load(Ordering::Relaxed)
                }),
                capture_allowed: Arc::new(move |_session| {
                    capture.capture_ok.load(Ordering::Relaxed)
                }),
                repeat_allowed: Arc::new(move |_session, _feature| {
                    repeat.repeat_ok.load(Ordering::Relaxed)
                }),
                hold_reader: Arc::new(|_id| Some(Arc::new(|| true))),
                warning: Arc::new(move |message| {
                    warning.warnings.fetch_add(1, Ordering::Relaxed);
                    *lock(&warning.last_warning) = message.to_string();
                    let callback = lock(&warning.on_warning).clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                }),
                after_batch: Arc::new(move |session, feature| {
                    let _ = session;
                    if let Some(feature) = feature {
                        if let Some(name) = after_batch.feature_name(feature) {
                            *lock(&after_batch.batch_owner) = name;
                        }
                    }
                }),
            }
        }
    }

    struct Harness {
        world: Arc<World>,
        publisher: Arc<RunUiPublisher>,
        controller: RunSessionResources,
    }

    impl Harness {
        fn new() -> Self {
            let world = Arc::new(World::new());
            let publisher = Arc::new(RunUiPublisher::new(world.ui_host()));
            let controller =
                RunSessionResources::new(Arc::clone(&publisher), world.resource_host());
            Self {
                world,
                publisher,
                controller,
            }
        }
    }

    #[test]
    fn run_resources_matches_scripted_probe() {
        let harness = Harness::new();
        let feature = harness.world.add(ACTIVE, "run", "owner", 25);
        expect(
            feature.project_key == ACTIVE,
            "clone/context/binding ownership",
        );
        let session = harness.world.make("run", "active");
        expect(
            harness.controller.ensure(&session, true, false)
                && session.wait_ms() == Some(25)
                && session.directory() == "active/directory"
                && session.binding_title() == "owned-title"
                && session.binding_process() == "C:/owned.exe",
            "clone/context/binding ownership",
        );
        harness.world.push_region(ACTIVE, "run");
        expect(
            session.loop_region_count() == 0,
            "clone/context/binding ownership",
        );
        harness.world.pop_region(ACTIVE, "run");

        harness.world.set_wait(ACTIVE, "run", 99);
        expect(
            session.wait_ms() == Some(25),
            "running snapshot isolated from model edits",
        );
        harness.world.set_interval(ACTIVE, "run", 35);
        harness.world.set_interval(ACTIVE, "run", 45);

        harness.controller.request_refresh("run");
        expect(
            session.wait_ms() == Some(99) && !session.deferred(),
            "idle owner refresh",
        );

        session.set_engine_running(true);
        harness.controller.request_refresh("run");
        harness.controller.request_refresh("run");
        expect(
            session.deferred()
                && harness.world.warnings.load(Ordering::Relaxed) == 1
                && lock(&harness.world.last_warning).as_str() == WORKFLOW_REFRESH_WARNING
                && !harness.controller.apply_deferred(&session)
                && !harness.controller.apply_policies(&session),
            "live engine defers clone/policy mutation once",
        );

        session.set_engine_running(false);
        expect(
            harness.controller.apply_deferred(&session)
                && session.wait_ms() == Some(99)
                && !session.deferred()
                && harness.controller.apply_policies(&session),
            "idle deferred application and gates",
        );
        harness.world.target_ok.store(false, Ordering::Relaxed);
        harness.world.capture_ok.store(true, Ordering::Relaxed);
        harness.controller.synchronize();
        expect(
            !session.scoped_poll_allowed()
                && session.capture_allowed()
                && session.max_miss() == 0
                && !session.yield_gate(),
            "atomic worker gates",
        );

        let background = Harness::new();
        background
            .world
            .add(BACKGROUND, "run", "background owner", 222);
        background.world.set_interval(BACKGROUND, "run", 35);
        background.world.add(ACTIVE, "run", "active collision", 900);
        let other = background.world.make("run", "background");
        expect(
            background.controller.ensure(&other, true, false)
                && background.controller.apply_policies(&other)
                && background.controller.configure_repeat(&other),
            "background resource configuration",
        );
        background.controller.request_refresh("run");
        expect(
            other.wait_ms() == Some(222) && !other.deferred(),
            "active same-id edit cannot replace background workflow",
        );
        expect(
            other.delay_ms() == 35 && other.has_fast_repeat(),
            "background repeat options",
        );
        background.world.set_interval(BACKGROUND, "run", 45);
        background.controller.after_batch(&other);
        expect(
            other.delay_ms() == 45
                && lock(&background.world.batch_owner).as_str() == "background owner",
            "batch owner is not active same-id feature",
        );
        drop(background.controller);
        let context = other.context().expect("context");
        thread::spawn(move || {
            for _ in 0..10 {
                context.notify(true, 2, "detached control");
            }
        })
        .join()
        .expect("worker");
        background.publisher.flush("run");
        expect(
            other.completed_loops() == 10 && other.delay_ms() == 45,
            "worker callbacks own values after configuration controller destruction",
        );

        let replaced = Harness::new();
        replaced.world.add(ACTIVE, "run", "owner", 25);
        let original = replaced.world.make("run", "active");
        expect(
            replaced.controller.ensure(&original, true, false),
            "binding callback replacement isolation",
        );
        let old = original.context().expect("old context");
        let weak = Arc::downgrade(&replaced.world);
        *lock(&replaced.world.on_bind) = Some(Arc::new(move || {
            let Some(world) = weak.upgrade() else {
                return;
            };
            let next = world.make("run", "active");
            let context = Arc::new(ResourceContext::new());
            context.set_directory("replacement");
            next.install_context(context);
        }));
        expect(
            !replaced.controller.sync_context(&original, false),
            "binding callback replacement isolation",
        );
        let current = replaced.world.find("run").expect("replacement");
        expect(
            current.directory() == "replacement" && old.directory() == "active/directory",
            "binding callback replacement isolation",
        );

        let deferred = Harness::new();
        deferred.world.add(ACTIVE, "run", "owner", 25);
        let live = deferred.world.make("run", "active");
        expect(
            deferred.controller.ensure(&live, true, false),
            "defer mutation completes before reentrant status publication",
        );
        live.set_engine_running(true);
        let weak: Weak<World> = Arc::downgrade(&deferred.world);
        *lock(&deferred.world.on_warning) = Some(Arc::new(move || {
            let Some(world) = weak.upgrade() else {
                return;
            };
            if let Some(current) = world.find("run") {
                world.marked.store(current.deferred(), Ordering::Relaxed);
            }
            let _ = world.make("run", "active");
        }));
        deferred.controller.request_refresh("run");
        let published = deferred.world.find("run").expect("replacement");
        expect(
            deferred.world.marked.load(Ordering::Relaxed)
                && !published.deferred()
                && deferred.world.warnings.load(Ordering::Relaxed) == 1,
            "defer mutation completes before reentrant status publication",
        );

        let setup = Harness::new();
        setup.world.add(ACTIVE, "run", "owner", 25);
        let waiting = setup.world.make("run", "active");
        expect(
            setup.controller.ensure(&waiting, true, true)
                && !waiting.has_workflow()
                && waiting.has_context(),
            "worker-deferred clone does not force GUI clone",
        );
        expect(
            setup.controller.ensure(&waiting, true, false)
                && setup.controller.configure_repeat(&waiting)
                && waiting.has_workflow()
                && waiting.has_fast_repeat()
                && waiting.keeps_repeat_budget()
                && waiting
                    .context()
                    .expect("context")
                    .should_continue(true, false),
            "repeat setup",
        );
        waiting.set_repeat_session(false);
        expect(
            setup.controller.configure_repeat(&waiting)
                && !waiting.has_fast_repeat()
                && !waiting.has_worker(),
            "nonrepeat clears control/channel",
        );
    }
}
