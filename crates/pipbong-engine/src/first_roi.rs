//! First-template ROI confirmation, recorded without a native overlay.
//! The rectangle stays on the frame captured for that session.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use pipbong_model::{Block, ImageFindBlock, Project, Region};
use pipbong_policy::FeatureRunMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub struct RoiContext {
    pub title: String,
    pub path: String,
    pub stopped: bool,
}

impl RoiContext {
    fn binding(&self) -> (String, String) {
        (self.title.clone(), self.path.clone())
    }

    pub fn set_binding(&mut self, title: impl Into<String>, path: impl Into<String>) {
        self.title = title.into();
        self.path = path.into();
    }
}

pub struct RoiSession {
    pub feature_id: String,
    pub profile_id: String,
    pub context: Option<Rc<RefCell<RoiContext>>>,
    pub engine: Rc<()>,
    pub awaiting: bool,
    pub user_stop: bool,
    pub locked_title: String,
    pub locked_path: String,
}

#[derive(Clone)]
pub struct RoiWorkspace {
    pub project: Rc<RefCell<Project>>,
    pub owner: String,
    pub generation: u64,
}

#[derive(Clone)]
pub struct RoiHost {
    pub workspace: Rc<dyn Fn() -> RoiWorkspace>,
    pub session: Rc<dyn Fn(&str) -> Option<Rc<RefCell<RoiSession>>>>,
    pub cancel: Rc<dyn Fn(&str)>,
    pub changed: Rc<dyn Fn()>,
    pub launch: Rc<dyn Fn(&Rc<RefCell<RoiSession>>)>,
}

#[derive(Clone)]
pub struct RoiPreview {
    pub regions: Vec<PxRect>,
    pub bounds: PxRect,
    pub edit: Rc<dyn Fn(i32, PxRect)>,
    pub confirm: Rc<dyn Fn()>,
    pub hide: Rc<dyn Fn(bool)>,
}

#[derive(Clone)]
pub struct RoiPorts {
    pub bounds: Rc<dyn Fn(&Rc<RefCell<RoiContext>>) -> PxRect>,
    pub show: Rc<dyn Fn(&RoiPreview) -> bool>,
    pub dismiss: Rc<dyn Fn()>,
}

struct Request {
    core: Weak<Core>,
    id: String,
    source: RoiWorkspace,
    context: Weak<RefCell<RoiContext>>,
    engine: Weak<()>,
    mode: FeatureRunMode,
    block_index: usize,
    baseline: RefCell<ImageFindBlock>,
    binding: (String, String),
    bounds: PxRect,
    staged: RefCell<Vec<Region>>,
    indices: RefCell<Vec<usize>>,
    pending: Cell<bool>,
    confirming: Cell<bool>,
    edited: Cell<bool>,
    host: RoiHost,
    ports: RoiPorts,
}

struct Core {
    alive: Cell<bool>,
    current: RefCell<Option<Rc<Request>>>,
    host: RoiHost,
    ports: RoiPorts,
    deferred: RefCell<Vec<Rc<dyn Fn()>>>,
}

pub struct FirstTemplateRoi {
    core: Rc<Core>,
}

impl FirstTemplateRoi {
    pub fn new(host: RoiHost, ports: RoiPorts) -> Self {
        Self {
            core: Rc::new(Core {
                alive: Cell::new(true),
                current: RefCell::new(None),
                host,
                ports,
                deferred: RefCell::new(Vec::new()),
            }),
        }
    }

    pub fn begin(&self, project: &Rc<RefCell<Project>>, session: &Rc<RefCell<RoiSession>>) -> bool {
        let core = Rc::clone(&self.core);
        core.begin_session(project, session)
    }

    pub fn retire(&self, session: &Rc<RefCell<RoiSession>>) {
        let core = Rc::clone(&self.core);
        core.retire_session(session);
    }

    pub fn pump(&self) {
        let core = Rc::clone(&self.core);
        core.pump();
    }

    #[cfg(test)]
    fn core_rc(&self) -> Rc<Core> {
        Rc::clone(&self.core)
    }
}

impl Drop for FirstTemplateRoi {
    fn drop(&mut self) {
        self.core.retire_handle();
    }
}

impl Core {
    fn retire_handle(&self) {
        self.alive.set(false);
        let request = self.current.borrow().clone();
        let Some(request) = request else {
            return;
        };
        if request.pending.get() || request.confirming.get() {
            request.pending.set(false);
            request.confirming.set(false);
            (self.ports.dismiss)();
        }
    }

    fn begin_session(
        self: &Rc<Self>,
        project: &Rc<RefCell<Project>>,
        session: &Rc<RefCell<RoiSession>>,
    ) -> bool {
        let core = Rc::clone(self);
        let feature_id = session.borrow().feature_id.clone();
        let profile_id = session.borrow().profile_id.clone();
        {
            let project = project.borrow();
            let Some(feature) = project.feature_by_id(&feature_id) else {
                return false;
            };
            if !feature.enabled() || !feature.edit_first_template_roi_on_start() {
                return false;
            }
        }
        let host = core.host.clone();
        let ports = core.ports.clone();
        let source = (host.workspace)();
        if !core.alive.get() {
            return true;
        }
        if !Rc::ptr_eq(&source.project, project)
            || source.owner != profile_id
            || source.project.borrow().feature_by_id(&feature_id).is_none()
        {
            return false;
        }
        if core.same_pending_session(&feature_id, session) {
            return true;
        }
        let (mode, block_index, baseline) = {
            let project = source.project.borrow();
            let Some(feature) = project.feature_by_id(&feature_id) else {
                return false;
            };
            let mode = feature.run_mode();
            let mut found = None;
            for (index, block) in feature.workflow().blocks.iter().enumerate() {
                if let Block::ImageFind(block) = block {
                    if !block.templates.is_empty() && !block.custom_regions.is_empty() {
                        found = Some((index, block.clone()));
                        break;
                    }
                }
            }
            let Some((index, block)) = found else {
                return false;
            };
            (mode, index, block)
        };
        let (context, engine) = {
            let mut session = session.borrow_mut();
            if session.context.is_none() {
                let title = session.locked_title.clone();
                let path = session.locked_path.clone();
                session.context = Some(Rc::new(RefCell::new(RoiContext {
                    title,
                    path,
                    stopped: false,
                })));
            }
            let context = session.context.clone().expect("context");
            let engine = Rc::downgrade(&session.engine);
            (context, engine)
        };
        let binding = context.borrow().binding();
        let staged = baseline.custom_regions.clone();
        let bounds = (ports.bounds)(&context);
        if !core.alive.get() {
            return true;
        }
        let request = Rc::new(Request {
            core: Rc::downgrade(&core),
            id: feature_id,
            source,
            context: Rc::downgrade(&context),
            engine,
            mode,
            block_index,
            baseline: RefCell::new(baseline),
            binding,
            bounds,
            staged: RefCell::new(staged),
            indices: RefCell::new(Vec::new()),
            pending: Cell::new(true),
            confirming: Cell::new(false),
            edited: Cell::new(false),
            host,
            ports: ports.clone(),
        });
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, false);
            }
            return true;
        }
        if bounds.w <= 0 || bounds.h <= 0 {
            return false;
        }
        let staged = request.staged.borrow().clone();
        let mut regions = Vec::new();
        let mut indices = Vec::new();
        for (index, region) in staged.iter().enumerate() {
            let rect = physical(region, bounds);
            if rect.w < 2 || rect.h < 2 {
                continue;
            }
            regions.push(rect);
            indices.push(index);
        }
        if regions.is_empty() {
            return false;
        }
        *request.indices.borrow_mut() = indices;
        let preview = RoiPreview {
            regions,
            bounds,
            edit: edit_callback(&request),
            confirm: confirm_callback(&request),
            hide: hide_callback(&request),
        };
        let old = core.current.borrow().clone();
        if let Some(old) = old {
            core.cancel(&old, true);
        }
        if !core.alive.get() {
            return true;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, false);
            }
            return true;
        }
        *core.current.borrow_mut() = Some(Rc::clone(&request));
        if let Some(active) = owned(&request) {
            active.borrow_mut().awaiting = true;
        }
        let shown = (ports.show)(&preview);
        if !request.pending.get() {
            return true;
        }
        if !core.alive.get() {
            return true;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, true);
            }
            return true;
        }
        if !shown {
            request.pending.set(false);
            if let Some(active) = owned(&request) {
                active.borrow_mut().awaiting = false;
            }
            if is_current(&core, &request) {
                *core.current.borrow_mut() = None;
            }
            return false;
        }
        true
    }

    fn same_pending_session(&self, feature_id: &str, session: &Rc<RefCell<RoiSession>>) -> bool {
        let current = self.current.borrow();
        let Some(current) = current.as_ref() else {
            return false;
        };
        let session = session.borrow();
        (current.pending.get() || current.confirming.get())
            && current.id == feature_id
            && contexts_match(&current.context, &session.context)
    }

    fn retire_session(self: &Rc<Self>, session: &Rc<RefCell<RoiSession>>) {
        let core = Rc::clone(self);
        let request = core.current.borrow().clone();
        let Some(request) = request else {
            return;
        };
        let matches = {
            let session = session.borrow();
            (request.pending.get() || request.confirming.get())
                && request.id == session.feature_id
                && request.source.owner == session.profile_id
                && contexts_match(&request.context, &session.context)
        };
        if !matches {
            return;
        }
        request.pending.set(false);
        request.confirming.set(false);
        session.borrow_mut().awaiting = false;
        *core.current.borrow_mut() = None;
        let dismiss = Rc::clone(&request.ports.dismiss);
        let weak = Rc::downgrade(&core);
        core.deferred.borrow_mut().push(Rc::new(move || {
            let Some(core) = weak.upgrade() else {
                return;
            };
            if core.alive.get() && core.current.borrow().is_none() {
                dismiss();
            }
        }));
    }

    fn pump(self: &Rc<Self>) {
        let jobs = std::mem::take(&mut *self.deferred.borrow_mut());
        for job in jobs {
            job();
        }
    }

    fn cancel(self: &Rc<Self>, request: &Rc<Request>, dismiss: bool) {
        if !request.pending.get() && !request.confirming.get() {
            return;
        }
        request.pending.set(false);
        request.confirming.set(false);
        if is_current(self, request) {
            *self.current.borrow_mut() = None;
            if dismiss {
                (request.ports.dismiss)();
            }
        }
        if !self.alive.get() {
            return;
        }
        let replaced = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|current| weaks_match(&current.context, &request.context));
        if replaced {
            return;
        }
        if let Some(session) = owned(request) {
            session.borrow_mut().awaiting = false;
            (request.host.cancel)(&request.id);
        }
    }
}

fn is_current(core: &Core, request: &Rc<Request>) -> bool {
    core.current
        .borrow()
        .as_ref()
        .is_some_and(|current| Rc::ptr_eq(current, request))
}

fn contexts_match(
    request: &Weak<RefCell<RoiContext>>,
    session: &Option<Rc<RefCell<RoiContext>>>,
) -> bool {
    match (request.upgrade(), session) {
        (None, None) => true,
        (Some(left), Some(right)) => Rc::ptr_eq(&left, right),
        _ => false,
    }
}

fn weaks_match(left: &Weak<RefCell<RoiContext>>, right: &Weak<RefCell<RoiContext>>) -> bool {
    match (left.upgrade(), right.upgrade()) {
        (None, None) => true,
        (Some(left), Some(right)) => Rc::ptr_eq(&left, &right),
        _ => false,
    }
}

fn workspace_same(stored: &RoiWorkspace, latest: &RoiWorkspace) -> bool {
    Rc::ptr_eq(&stored.project, &latest.project)
        && stored.owner == latest.owner
        && stored.generation == latest.generation
}

fn owned(request: &Request) -> Option<Rc<RefCell<RoiSession>>> {
    let core = request.core.upgrade()?;
    if !core.alive.get() {
        return None;
    }
    let ctx = request.context.upgrade()?;
    let session = (request.host.session)(&request.id)?;
    let ok = {
        let session = session.borrow();
        session.profile_id == request.source.owner
            && session
                .context
                .as_ref()
                .is_some_and(|context| Rc::ptr_eq(context, &ctx))
            && request
                .engine
                .upgrade()
                .is_some_and(|engine| Rc::ptr_eq(&engine, &session.engine))
            && !session.user_stop
            && !ctx.borrow().stopped
    };
    if ok {
        Some(session)
    } else {
        None
    }
}

fn request_current(request: &Request) -> bool {
    let Some(ctx) = request.context.upgrade() else {
        return false;
    };
    let Some(core) = request.core.upgrade() else {
        return false;
    };
    if !core.alive.get() || ctx.borrow().binding() != request.binding {
        return false;
    }
    let first = (request.host.workspace)();
    if !core.alive.get() || !workspace_same(&request.source, &first) || owned(request).is_none() {
        return false;
    }
    let latest = (request.host.workspace)();
    if !core.alive.get() || !workspace_same(&request.source, &latest) {
        return false;
    }
    let matches = {
        let project = request.source.project.borrow();
        let Some(feature) = project.feature_by_id(&request.id) else {
            return false;
        };
        if !feature.enabled()
            || feature.run_mode() != request.mode
            || !feature.edit_first_template_roi_on_start()
        {
            return false;
        }
        let Some(Block::ImageFind(block)) = feature.workflow().blocks.get(request.block_index)
        else {
            return false;
        };
        *block == *request.baseline.borrow()
    };
    matches && ctx.borrow().binding() == request.binding
}

fn write_block(request: &Request) {
    let staged = request.staged.borrow().clone();
    let mut project = request.source.project.borrow_mut();
    let Some(feature) = project.feature_by_id_mut(&request.id) else {
        return;
    };
    let Some(Block::ImageFind(block)) = feature.workflow_mut().blocks.get_mut(request.block_index)
    else {
        return;
    };
    block.custom_regions = staged;
    block.custom_region = Region {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };
    block.search_area = "CustomRegion".into();
    *request.baseline.borrow_mut() = block.clone();
}

fn edit_callback(request: &Rc<Request>) -> Rc<dyn Fn(i32, PxRect)> {
    let request = Rc::clone(request);
    Rc::new(move |index, region| {
        let Some(core) = request.core.upgrade() else {
            return;
        };
        if !core.alive.get() || !request.pending.get() {
            return;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, true);
            }
            return;
        }
        let source = {
            let indices = request.indices.borrow();
            if index < 0 || index as usize >= indices.len() || region.w < 2 || region.h < 2 {
                return;
            }
            indices[index as usize]
        };
        let clipped = intersect(region, request.bounds);
        if clipped.w < 2 || clipped.h < 2 {
            return;
        }
        let bounds = request.bounds;
        request.staged.borrow_mut()[source] = Region {
            x: f64::from(clipped.x - bounds.x) * 100.0 / f64::from(bounds.w),
            y: f64::from(clipped.y - bounds.y) * 100.0 / f64::from(bounds.h),
            width: f64::from(clipped.w) * 100.0 / f64::from(bounds.w),
            height: f64::from(clipped.h) * 100.0 / f64::from(bounds.h),
        };
        request.edited.set(true);
    })
}

fn confirm_callback(request: &Rc<Request>) -> Rc<dyn Fn()> {
    let request = Rc::clone(request);
    Rc::new(move || {
        let Some(core) = request.core.upgrade() else {
            return;
        };
        if !core.alive.get() || !request.pending.get() {
            return;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, true);
            }
            return;
        }
        request.pending.set(false);
        request.confirming.set(true);
        (request.ports.dismiss)();
        if !core.alive.get() || !is_current(&core, &request) {
            return;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, false);
            }
            return;
        }
        if request.edited.get() {
            write_block(&request);
            (request.host.changed)();
        }
        if !core.alive.get() || !is_current(&core, &request) {
            return;
        }
        if !request_current(&request) {
            if core.alive.get() {
                core.cancel(&request, false);
            }
            return;
        }
        request.confirming.set(false);
        if let Some(active) = owned(&request) {
            active.borrow_mut().awaiting = false;
            (request.host.launch)(&active);
        }
        if core.alive.get() && is_current(&core, &request) {
            *core.current.borrow_mut() = None;
        }
    })
}

fn hide_callback(request: &Rc<Request>) -> Rc<dyn Fn(bool)> {
    let request = Rc::clone(request);
    Rc::new(move |visible| {
        if visible {
            return;
        }
        let Some(core) = request.core.upgrade() else {
            return;
        };
        if !core.alive.get() || !request.pending.get() {
            return;
        }
        core.cancel(&request, false);
    })
}

fn finite(region: &Region) -> bool {
    region.x.is_finite()
        && region.y.is_finite()
        && region.width.is_finite()
        && region.height.is_finite()
        && region.width > 0.0
        && region.height > 0.0
}

fn scale(span: i32, percent: f64) -> i32 {
    (f64::from(span) * percent / 100.0).round() as i32
}

fn physical(region: &Region, bounds: PxRect) -> PxRect {
    if !finite(region) {
        return PxRect::default();
    }
    let x = region.x.clamp(0.0, 100.0);
    let y = region.y.clamp(0.0, 100.0);
    let w = region.width.clamp(0.0, 100.0 - x);
    let h = region.height.clamp(0.0, 100.0 - y);
    PxRect {
        x: bounds.x + scale(bounds.w, x),
        y: bounds.y + scale(bounds.h, y),
        w: scale(bounds.w, w),
        h: scale(bounds.h, h),
    }
}

fn intersect(region: PxRect, bounds: PxRect) -> PxRect {
    let left = i64::from(region.x.max(bounds.x));
    let top = i64::from(region.y.max(bounds.y));
    let right =
        (i64::from(region.x) + i64::from(region.w)).min(i64::from(bounds.x) + i64::from(bounds.w));
    let bottom =
        (i64::from(region.y) + i64::from(region.h)).min(i64::from(bounds.y) + i64::from(bounds.h));
    if left < right && top < bottom {
        PxRect {
            x: left as i32,
            y: top as i32,
            w: (right - left) as i32,
            h: (bottom - top) as i32,
        }
    } else {
        PxRect::default()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    use pipbong_model::{Block, ImageFindBlock, Project, Region};

    use super::{
        FirstTemplateRoi, PxRect, RoiContext, RoiHost, RoiPorts, RoiPreview, RoiSession,
        RoiWorkspace,
    };

    const EDIT: PxRect = PxRect {
        x: -300,
        y: -60,
        w: 200,
        h: 160,
    };

    fn check(ok: bool, label: &str) {
        assert!(ok, "First template ROI FAILED: {label}");
    }

    struct Fix {
        project: Rc<RefCell<Rc<RefCell<Project>>>>,
        generation: Rc<Cell<u64>>,
        owner: String,
        sessions: Rc<RefCell<HashMap<String, Rc<RefCell<RoiSession>>>>>,
        previews: Rc<RefCell<Vec<RoiPreview>>>,
        bounds: Rc<Cell<PxRect>>,
        changed: Rc<Cell<i32>>,
        launched: Rc<Cell<i32>>,
        cancelled: Rc<Cell<i32>>,
        dismissed: Rc<Cell<i32>>,
        show_result: Rc<Cell<bool>>,
        on_changed: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        on_dismiss: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        on_show: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        on_workspace: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        on_launch: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        read_bounds: Rc<RefCell<Option<Rc<dyn Fn(&Rc<RefCell<RoiContext>>) -> PxRect>>>>,
        controller: Rc<RefCell<Option<FirstTemplateRoi>>>,
    }

    impl Fix {
        fn new() -> Self {
            let project = Rc::new(RefCell::new(Rc::new(RefCell::new(Project::default()))));
            let generation = Rc::new(Cell::new(1_u64));
            let owner = "owner".to_string();
            let sessions = Rc::new(RefCell::new(HashMap::new()));
            let previews = Rc::new(RefCell::new(Vec::new()));
            let bounds = Rc::new(Cell::new(PxRect {
                x: -500,
                y: -300,
                w: 1000,
                h: 800,
            }));
            let changed = Rc::new(Cell::new(0));
            let launched = Rc::new(Cell::new(0));
            let cancelled = Rc::new(Cell::new(0));
            let dismissed = Rc::new(Cell::new(0));
            let show_result = Rc::new(Cell::new(true));
            let on_changed: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let on_dismiss: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let on_show: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let on_workspace: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let on_launch: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let read_bounds: Rc<RefCell<Option<Rc<dyn Fn(&Rc<RefCell<RoiContext>>) -> PxRect>>>> =
                Rc::new(RefCell::new(None));
            let controller: Rc<RefCell<Option<FirstTemplateRoi>>> = Rc::new(RefCell::new(None));

            let host = RoiHost {
                workspace: {
                    let project = Rc::clone(&project);
                    let owner = owner.clone();
                    let generation = Rc::clone(&generation);
                    let on_workspace = Rc::clone(&on_workspace);
                    Rc::new(move || {
                        let callback = on_workspace.borrow().as_ref().map(Rc::clone);
                        if let Some(callback) = callback {
                            callback();
                        }
                        RoiWorkspace {
                            project: Rc::clone(&project.borrow()),
                            owner: owner.clone(),
                            generation: generation.get(),
                        }
                    })
                },
                session: {
                    let sessions = Rc::clone(&sessions);
                    Rc::new(move |id| sessions.borrow().get(id).cloned())
                },
                cancel: {
                    let sessions = Rc::clone(&sessions);
                    let cancelled = Rc::clone(&cancelled);
                    Rc::new(move |id| {
                        cancelled.set(cancelled.get() + 1);
                        sessions.borrow_mut().remove(id);
                    })
                },
                changed: {
                    let changed = Rc::clone(&changed);
                    let on_changed = Rc::clone(&on_changed);
                    Rc::new(move || {
                        changed.set(changed.get() + 1);
                        let callback = on_changed.borrow().as_ref().map(Rc::clone);
                        if let Some(callback) = callback {
                            callback();
                        }
                    })
                },
                launch: {
                    let launched = Rc::clone(&launched);
                    let on_launch = Rc::clone(&on_launch);
                    Rc::new(move |_| {
                        launched.set(launched.get() + 1);
                        let callback = on_launch.borrow().as_ref().map(Rc::clone);
                        if let Some(callback) = callback {
                            callback();
                        }
                    })
                },
            };
            let ports = RoiPorts {
                bounds: {
                    let bounds = Rc::clone(&bounds);
                    let read_bounds = Rc::clone(&read_bounds);
                    Rc::new(move |context| {
                        let reader = read_bounds.borrow().as_ref().map(Rc::clone);
                        if let Some(reader) = reader {
                            reader(context)
                        } else {
                            bounds.get()
                        }
                    })
                },
                show: {
                    let previews = Rc::clone(&previews);
                    let on_show = Rc::clone(&on_show);
                    let show_result = Rc::clone(&show_result);
                    Rc::new(move |preview| {
                        previews.borrow_mut().push(preview.clone());
                        let callback = on_show.borrow().as_ref().map(Rc::clone);
                        if let Some(callback) = callback {
                            callback();
                        }
                        show_result.get()
                    })
                },
                dismiss: {
                    let previews = Rc::clone(&previews);
                    let dismissed = Rc::clone(&dismissed);
                    let on_dismiss = Rc::clone(&on_dismiss);
                    Rc::new(move || {
                        dismissed.set(dismissed.get() + 1);
                        let hidden = previews
                            .borrow()
                            .last()
                            .map(|preview| Rc::clone(&preview.hide));
                        let callback = on_dismiss.borrow().as_ref().map(Rc::clone);
                        if let Some(callback) = callback {
                            callback();
                        }
                        if let Some(hidden) = hidden {
                            hidden(false);
                        }
                    })
                },
            };
            *controller.borrow_mut() = Some(FirstTemplateRoi::new(host, ports));
            Self {
                project,
                generation,
                owner,
                sessions,
                previews,
                bounds,
                changed,
                launched,
                cancelled,
                dismissed,
                show_result,
                on_changed,
                on_dismiss,
                on_show,
                on_workspace,
                on_launch,
                read_bounds,
                controller,
            }
        }

        fn add(&self, id: &str) {
            {
                let project = self.project.borrow();
                let mut project = project.borrow_mut();
                project.add_feature_with_id(id, id);
                let feature = project.feature_by_id_mut(id).unwrap();
                feature.set_edit_first_template_roi_on_start(true);
                let mut block = ImageFindBlock::default();
                block.templates = vec!["fixture-never-executed.png".into()];
                block.custom_regions = vec![
                    Region {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    },
                    Region {
                        x: 10.0,
                        y: 20.0,
                        width: 30.0,
                        height: 40.0,
                    },
                    Region {
                        x: 100.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    },
                ];
                feature.workflow_mut().blocks.push(Block::ImageFind(block));
            }
            self.reset_session(id);
        }

        fn reset_session(&self, id: &str) {
            self.sessions.borrow_mut().insert(
                id.into(),
                Rc::new(RefCell::new(RoiSession {
                    feature_id: id.into(),
                    profile_id: self.owner.clone(),
                    context: None,
                    engine: Rc::new(()),
                    awaiting: false,
                    user_stop: false,
                    locked_title: String::new(),
                    locked_path: String::new(),
                })),
            );
        }

        fn session(&self, id: &str) -> Rc<RefCell<RoiSession>> {
            Rc::clone(self.sessions.borrow().get(id).unwrap())
        }

        fn begin(&self, id: &str) -> bool {
            let core = self.controller.borrow().as_ref().unwrap().core_rc();
            let project = Rc::clone(&self.project.borrow());
            let session = self.session(id);
            core.begin_session(&project, &session)
        }

        fn retire(&self, id: &str) {
            let core = self.controller.borrow().as_ref().unwrap().core_rc();
            core.retire_session(&self.session(id));
        }

        fn pump(&self) {
            let core = self.controller.borrow().as_ref().unwrap().core_rc();
            core.pump();
        }

        fn image(&self, id: &str) -> ImageFindBlock {
            let project = self.project.borrow();
            let project = project.borrow();
            match &project.feature_by_id(id).unwrap().workflow().blocks[0] {
                Block::ImageFind(block) => block.clone(),
                _ => panic!("image"),
            }
        }

        fn last_preview(&self) -> RoiPreview {
            self.previews.borrow().last().unwrap().clone()
        }
    }

    #[test]
    fn first_template_roi_matches_recorded_ports() {
        let frame_a = PxRect {
            x: -800,
            y: -400,
            w: 1000,
            h: 600,
        };
        let frame_b = PxRect {
            x: 200,
            y: 100,
            w: 1200,
            h: 800,
        };
        {
            let fix = Fix::new();
            fix.add("roi");
            fix.add("other");
            {
                let session = fix.session("roi");
                let mut session = session.borrow_mut();
                session.locked_title = "owner-A".into();
                session.locked_path = "C:/A.exe".into();
            }
            {
                let session = fix.session("other");
                let mut session = session.borrow_mut();
                session.locked_title = "owner-B".into();
                session.locked_path = "C:/B.exe".into();
            }
            let reads = Rc::new(Cell::new(0));
            *fix.read_bounds.borrow_mut() = Some({
                let reads = Rc::clone(&reads);
                Rc::new(move |context| {
                    reads.set(reads.get() + 1);
                    if context.borrow().title == "owner-A" {
                        frame_a
                    } else {
                        frame_b
                    }
                })
            });
            assert!(fix.begin("roi"));
            let first = fix.last_preview();
            fix.bounds.set(PxRect {
                x: 9000,
                y: 9000,
                w: 10,
                h: 10,
            });
            assert!(fix.begin("other"));
            let path = fix
                .session("other")
                .borrow()
                .context
                .as_ref()
                .unwrap()
                .borrow()
                .path
                .clone();
            check(
                reads.get() == 2
                    && first.bounds == frame_a
                    && fix.last_preview().bounds == frame_b
                    && path == "C:/B.exe",
                "pending context binds frozen session target before owned frame query",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let bounds = Rc::clone(&fix.bounds);
            *fix.read_bounds.borrow_mut() = Some(Rc::new(move |context| {
                context
                    .borrow_mut()
                    .set_binding("replacement", "C:/new.exe");
                bounds.get()
            }));
            check(
                fix.begin("roi")
                    && fix.previews.borrow().is_empty()
                    && fix.cancelled.get() == 1
                    && fix.sessions.borrow().is_empty(),
                "binding replacement during frame read cancels only owned pending launch",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let old = fix.last_preview();
            let before = fix.image("roi");
            fix.session("roi")
                .borrow()
                .context
                .as_ref()
                .unwrap()
                .borrow_mut()
                .set_binding("replacement", "C:/new.exe");
            (old.edit)(0, EDIT);
            (old.confirm)();
            check(
                fix.cancelled.get() == 1
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0
                    && fix.sessions.borrow().is_empty()
                    && fix.image("roi") == before,
                "changed binding cannot commit a frozen ROI frame",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let sessions = Rc::clone(&fix.sessions);
            let bounds = Rc::clone(&fix.bounds);
            *fix.read_bounds.borrow_mut() = Some(Rc::new(move |_| {
                sessions.borrow().get("roi").unwrap().borrow_mut().context =
                    Some(Rc::new(RefCell::new(RoiContext {
                        title: String::new(),
                        path: String::new(),
                        stopped: false,
                    })));
                bounds.get()
            }));
            check(
                fix.begin("roi")
                    && fix.cancelled.get() == 0
                    && fix.previews.borrow().is_empty()
                    && fix.sessions.borrow().len() == 1,
                "frame callback replacement retains successor context",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let controller = Rc::downgrade(&fix.controller);
            let bounds = Rc::clone(&fix.bounds);
            *fix.read_bounds.borrow_mut() = Some(Rc::new(move |_| {
                if let Some(controller) = controller.upgrade() {
                    controller.borrow_mut().take();
                }
                bounds.get()
            }));
            check(
                fix.begin("roi")
                    && fix.controller.borrow().is_none()
                    && fix.previews.borrow().is_empty(),
                "frame callback controller retirement",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let before = fix.image("roi");
            let awaiting = fix.begin("roi") && fix.session("roi").borrow().awaiting;
            let preview = fix.last_preview();
            check(
                awaiting
                    && fix.previews.borrow().len() == 1
                    && preview.regions.len() == 1
                    && preview.regions[0].x == -400
                    && preview.regions[0].y == -140
                    && preview.bounds == fix.bounds.get(),
                "filtered source mapping and frozen negative-coordinate bounds",
            );
            (preview.edit)(-1, EDIT);
            (preview.edit)(99, EDIT);
            (preview.edit)(
                0,
                PxRect {
                    x: 1,
                    y: 1,
                    w: 0,
                    h: 0,
                },
            );
            fix.bounds.set(PxRect {
                x: 100,
                y: 100,
                w: 2000,
                h: 1000,
            });
            (preview.edit)(0, EDIT);
            check(
                fix.image("roi") == before && fix.changed.get() == 0 && fix.launched.get() == 0,
                "preview stages without model publication",
            );
            (preview.confirm)();
            (preview.confirm)();
            (preview.hide)(false);
            let block = fix.image("roi");
            check(
                fix.changed.get() == 1
                    && fix.launched.get() == 1
                    && fix.cancelled.get() == 0
                    && !fix.session("roi").borrow().awaiting
                    && block.custom_regions[0].width == 0.0
                    && block.custom_regions[1].x == 20.0
                    && block.custom_regions[1].y == 30.0
                    && block.custom_regions[1].width == 20.0
                    && block.custom_regions[1].height == 20.0
                    && block.custom_regions[2].x == 100.0
                    && block.search_area == "CustomRegion",
                "confirm commits original source index once in frozen frame",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let before = fix.image("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            (callbacks.edit)(0, EDIT);
            (callbacks.hide)(false);
            (callbacks.hide)(false);
            (callbacks.confirm)();
            check(
                fix.cancelled.get() == 1
                    && fix.sessions.borrow().is_empty()
                    && fix.image("roi") == before
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0,
                "cancel discards staged edits and stops owned wait once",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            fix.reset_session("roi");
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            (callbacks.hide)(false);
            check(
                fix.cancelled.get() == 0
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0
                    && fix.sessions.borrow().len() == 1,
                "same-id replacement session isolation",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            let next = Rc::new(RefCell::new(Project::default()));
            next.borrow_mut().add_feature_with_id("roi", "collision");
            *fix.project.borrow_mut() = Rc::clone(&next);
            fix.generation.set(2);
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            (callbacks.hide)(false);
            let empty = next
                .borrow()
                .feature_by_id("roi")
                .unwrap()
                .workflow()
                .blocks
                .is_empty();
            check(
                fix.cancelled.get() == 1
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0
                    && empty,
                "queued callbacks after actual source destruction",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            {
                let project = fix.project.borrow();
                let mut project = project.borrow_mut();
                let feature = project.feature_by_id_mut("roi").unwrap();
                feature.workflow_mut().blocks[0] = Block::ImageFind(ImageFindBlock::default());
            }
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            check(
                fix.cancelled.get() == 1 && fix.changed.get() == 0 && fix.launched.get() == 0,
                "replaced block cannot receive old pointer edits",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            fix.add("other");
            assert!(fix.begin("roi"));
            let old = fix.last_preview();
            assert!(fix.begin("other"));
            let fresh = fix.last_preview();
            (old.confirm)();
            (old.hide)(false);
            (fresh.confirm)();
            check(
                fix.cancelled.get() == 1
                    && fix.launched.get() == 1
                    && !fix.sessions.borrow().contains_key("roi")
                    && fix.sessions.borrow().contains_key("other"),
                "preview replacement isolates old callbacks",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            fix.show_result.set(false);
            check(
                !fix.begin("roi")
                    && !fix.sessions.borrow().is_empty()
                    && !fix.session("roi").borrow().awaiting,
                "unshown valid preview preserves normal launch fallback",
            );
            let old = fix.last_preview();
            (old.confirm)();
            check(fix.launched.get() == 0, "failed-show callbacks inert");
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let previews = Rc::clone(&fix.previews);
            *fix.on_show.borrow_mut() = Some(Rc::new(move || {
                let confirm = Rc::clone(&previews.borrow().last().unwrap().confirm);
                confirm();
            }));
            check(
                fix.begin("roi") && fix.launched.get() == 1,
                "synchronous confirm consumes launch once",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            fix.add("other");
            assert!(fix.begin("roi"));
            let old = fix.last_preview();
            let replaced = Rc::new(Cell::new(false));
            let slot = Rc::clone(&fix.controller);
            let project = Rc::clone(&fix.project);
            let sessions = Rc::clone(&fix.sessions);
            *fix.on_dismiss.borrow_mut() = Some({
                let replaced = Rc::clone(&replaced);
                Rc::new(move || {
                    if replaced.get() {
                        return;
                    }
                    replaced.set(true);
                    let core = slot.borrow().as_ref().unwrap().core_rc();
                    let project = Rc::clone(&project.borrow());
                    let session = Rc::clone(sessions.borrow().get("other").unwrap());
                    core.begin_session(&project, &session);
                })
            });
            (old.confirm)();
            check(
                replaced.get()
                    && fix.cancelled.get() == 1
                    && fix.launched.get() == 0
                    && fix.previews.borrow().len() == 2
                    && fix.sessions.borrow().contains_key("other"),
                "dismissal reentry cancels only old confirming session",
            );
            (fix.last_preview().confirm)();
            check(
                fix.launched.get() == 1,
                "dismissal replacement remains confirmable",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let old = fix.last_preview();
            let reentered = Rc::new(Cell::new(false));
            let slot = Rc::clone(&fix.controller);
            let project = Rc::clone(&fix.project);
            let sessions = Rc::clone(&fix.sessions);
            *fix.on_dismiss.borrow_mut() = Some({
                let reentered = Rc::clone(&reentered);
                Rc::new(move || {
                    if reentered.get() {
                        return;
                    }
                    reentered.set(true);
                    let core = slot.borrow().as_ref().unwrap().core_rc();
                    let project = Rc::clone(&project.borrow());
                    let session = Rc::clone(sessions.borrow().get("roi").unwrap());
                    core.begin_session(&project, &session);
                })
            });
            (old.confirm)();
            check(
                reentered.get()
                    && fix.cancelled.get() == 0
                    && fix.launched.get() == 1
                    && fix.previews.borrow().len() == 1,
                "same-session confirmation reentry does not duplicate preview or launch",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            let sessions = Rc::clone(&fix.sessions);
            let owner = fix.owner.clone();
            *fix.on_changed.borrow_mut() = Some(Rc::new(move || {
                sessions.borrow_mut().insert(
                    "roi".into(),
                    Rc::new(RefCell::new(RoiSession {
                        feature_id: "roi".into(),
                        profile_id: owner.clone(),
                        context: None,
                        engine: Rc::new(()),
                        awaiting: false,
                        user_stop: false,
                        locked_title: String::new(),
                        locked_path: String::new(),
                    })),
                );
            }));
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            check(
                fix.changed.get() == 1 && fix.launched.get() == 0 && fix.cancelled.get() == 0,
                "publication callback revalidates replacement context",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            fix.controller.borrow_mut().take();
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            (callbacks.hide)(false);
            check(
                fix.changed.get() == 0 && fix.launched.get() == 0 && fix.cancelled.get() == 0,
                "controller lifetime",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            fix.add("other");
            assert!(fix.begin("roi"));
            let old = fix.last_preview();
            fix.retire("roi");
            check(
                !fix.session("roi").borrow().awaiting && fix.cancelled.get() == 0,
                "lifecycle retirement clears owned gate without recursive erase",
            );
            fix.sessions.borrow_mut().remove("roi");
            assert!(fix.begin("other"));
            fix.pump();
            (old.edit)(0, EDIT);
            (old.confirm)();
            (old.hide)(false);
            check(
                fix.dismissed.get() == 0
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0
                    && fix.sessions.borrow().contains_key("other"),
                "queued retirement dismissal cannot close replacement preview",
            );
            (fix.last_preview().confirm)();
            check(
                fix.launched.get() == 1,
                "replacement survives old lifecycle retirement",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let slot = Rc::clone(&fix.controller);
            let sessions = Rc::clone(&fix.sessions);
            *fix.on_launch.borrow_mut() = Some(Rc::new(move || {
                let core = slot.borrow().as_ref().unwrap().core_rc();
                let session = Rc::clone(sessions.borrow().get("roi").unwrap());
                core.retire_session(&session);
            }));
            (fix.last_preview().confirm)();
            fix.pump();
            check(
                fix.launched.get() == 1 && fix.dismissed.get() == 1,
                "settled launch retirement does not schedule another global dismissal",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            assert!(fix.begin("roi"));
            let callbacks = fix.last_preview();
            let controller = Rc::downgrade(&fix.controller);
            *fix.on_workspace.borrow_mut() = Some(Rc::new(move || {
                if let Some(controller) = controller.upgrade() {
                    controller.borrow_mut().take();
                }
            }));
            (callbacks.edit)(0, EDIT);
            (callbacks.confirm)();
            check(
                fix.controller.borrow().is_none()
                    && fix.changed.get() == 0
                    && fix.launched.get() == 0
                    && fix.cancelled.get() == 0,
                "destruction during callback validation",
            );
        }
        {
            let fix = Fix::new();
            fix.add("roi");
            let controller = Rc::downgrade(&fix.controller);
            *fix.on_workspace.borrow_mut() = Some(Rc::new(move || {
                if let Some(controller) = controller.upgrade() {
                    controller.borrow_mut().take();
                }
            }));
            check(
                fix.begin("roi")
                    && fix.controller.borrow().is_none()
                    && fix.launched.get() == 0
                    && fix.previews.borrow().is_empty(),
                "initial source read lifetime consumes stale launch",
            );
        }
    }
}
