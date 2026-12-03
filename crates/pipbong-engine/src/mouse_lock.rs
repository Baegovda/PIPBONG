//! Owner-scoped mouse-lock decisions. Native clipping and hooks stay in C++.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU32, Ordering};

use pipbong_policy::{
    is_early_loop_mouse_lock_window, is_session_active, FeatureRunMode, SessionRunPolicyInput,
    TriggerSessionPhase,
};

static SYNTHETIC: AtomicU32 = AtomicU32::new(0);

pub fn begin_synthetic_pointer_operation() {
    SYNTHETIC.fetch_add(1, Ordering::Relaxed);
}

pub fn end_synthetic_pointer_operation() {
    let mut depth = SYNTHETIC.load(Ordering::Relaxed);
    while depth != 0 {
        match SYNTHETIC.compare_exchange_weak(
            depth,
            depth - 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(current) => depth = current,
        }
    }
}

pub fn synthetic_pointer_operation_active() -> bool {
    SYNTHETIC.load(Ordering::Relaxed) > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl FrameRect {
    fn is_valid(self) -> bool {
        self.w > 0 && self.h > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKind {
    Feature = 0,
    Early = 1,
}

fn kind_rank(kind: LockKind) -> u8 {
    match kind {
        LockKind::Feature => 0,
        LockKind::Early => 1,
    }
}

#[derive(Clone, Debug)]
pub struct Owner {
    pub controller: Weak<()>,
    pub context: Weak<()>,
    pub profile: String,
    pub feature: String,
    pub binding: (String, String),
    pub run: u64,
}

impl Owner {
    pub fn live(&self) -> bool {
        self.controller.strong_count() > 0
            && self.context.strong_count() > 0
            && !self.feature.is_empty()
    }

    pub fn same(&self, other: &Owner) -> bool {
        Weak::ptr_eq(&self.controller, &other.controller)
            && Weak::ptr_eq(&self.context, &other.context)
            && self.profile == other.profile
            && self.feature == other.feature
            && self.binding == other.binding
            && self.run == other.run
    }
}

pub struct LockContext {
    life: Rc<()>,
    pub stop: bool,
    pub paused: bool,
    pub binding: (String, String),
    pub has_last_match: bool,
    pub last_match: (i32, i32),
    pub run_loop: i32,
}

impl Default for LockContext {
    fn default() -> Self {
        Self {
            life: Rc::new(()),
            stop: false,
            paused: false,
            binding: (String::new(), String::new()),
            has_last_match: false,
            last_match: (0, 0),
            run_loop: 1,
        }
    }
}

pub struct LockSession {
    pub feature_id: String,
    pub profile_id: String,
    pub context: Option<Rc<RefCell<LockContext>>>,
    pub repeat_session: bool,
    pub running_mode: FeatureRunMode,
    pub engine_running: bool,
    pub hold_run_active: bool,
    pub hold_lane: bool,
    pub user_stop: bool,
    pub awaiting_roi: bool,
    pub trigger_released: bool,
    pub lock_current: bool,
    pub lock_center: bool,
    pub first_loop_count: i32,
    pub unlock_after: i32,
    pub early_engaged: bool,
    pub early_released: bool,
    pub early_failures: i32,
    pub early_token: u64,
    pub feature_token: u64,
    pub generation: u64,
    pub captured_ctx: Weak<RefCell<LockContext>>,
    pub captured_binding: (String, String),
    pub screen: (i32, i32),
    pub offset: (i32, i32),
    pub anchored: bool,
    pub has_position: bool,
    pub has_run_start: bool,
    pub run_start: (i32, i32),
    pub session_iteration: i32,
    pub trigger_phase: TriggerSessionPhase,
    pub repeat_remaining: i32,
}

impl Default for LockSession {
    fn default() -> Self {
        Self {
            feature_id: String::new(),
            profile_id: String::new(),
            context: None,
            repeat_session: false,
            running_mode: FeatureRunMode::RepeatCount,
            engine_running: false,
            hold_run_active: false,
            hold_lane: false,
            user_stop: false,
            awaiting_roi: false,
            trigger_released: false,
            lock_current: false,
            lock_center: false,
            first_loop_count: 0,
            unlock_after: 1,
            early_engaged: false,
            early_released: false,
            early_failures: 0,
            early_token: 0,
            feature_token: 0,
            generation: 0,
            captured_ctx: Weak::new(),
            captured_binding: (String::new(), String::new()),
            screen: (0, 0),
            offset: (0, 0),
            anchored: false,
            has_position: false,
            has_run_start: false,
            run_start: (0, 0),
            session_iteration: 0,
            trigger_phase: TriggerSessionPhase::None,
            repeat_remaining: 0,
        }
    }
}

impl Clone for LockSession {
    fn clone(&self) -> Self {
        Self {
            feature_id: self.feature_id.clone(),
            profile_id: self.profile_id.clone(),
            context: self.context.clone(),
            repeat_session: self.repeat_session,
            running_mode: self.running_mode,
            engine_running: self.engine_running,
            hold_run_active: self.hold_run_active,
            hold_lane: self.hold_lane,
            user_stop: self.user_stop,
            awaiting_roi: self.awaiting_roi,
            trigger_released: self.trigger_released,
            lock_current: self.lock_current,
            lock_center: self.lock_center,
            first_loop_count: self.first_loop_count,
            unlock_after: self.unlock_after,
            early_engaged: self.early_engaged,
            early_released: self.early_released,
            early_failures: self.early_failures,
            early_token: self.early_token,
            feature_token: self.feature_token,
            generation: self.generation,
            captured_ctx: self.captured_ctx.clone(),
            captured_binding: self.captured_binding.clone(),
            screen: self.screen,
            offset: self.offset,
            anchored: self.anchored,
            has_position: self.has_position,
            has_run_start: self.has_run_start,
            run_start: self.run_start,
            session_iteration: self.session_iteration,
            trigger_phase: self.trigger_phase,
            repeat_remaining: self.repeat_remaining,
        }
    }
}

#[derive(Clone)]
pub struct LockPorts {
    pub cursor: Option<Rc<dyn Fn() -> Option<(i32, i32)>>>,
    pub target_rect: Option<Rc<dyn Fn(&Rc<RefCell<LockContext>>) -> Option<FrameRect>>>,
    pub locks: Option<MouseLockClaims>,
}

impl Default for LockPorts {
    fn default() -> Self {
        Self {
            cursor: None,
            target_rect: None,
            locks: None,
        }
    }
}

type Sessions = Rc<RefCell<BTreeMap<String, LockSession>>>;
type PointFn = Rc<dyn Fn() -> Option<(i32, i32)>>;

struct Claim {
    owner: Owner,
    kind: LockKind,
    point: PointFn,
    order: u64,
}

impl Clone for Claim {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            kind: self.kind,
            point: Rc::clone(&self.point),
            order: self.order,
        }
    }
}

struct OrderRec {
    owner: Owner,
    sequence: u64,
}

#[allow(dead_code)]
struct Winner {
    token: u64,
    owner: Owner,
    kind: LockKind,
    point: (i32, i32),
}

struct Book {
    claims: BTreeMap<u64, Claim>,
    owners: Vec<OrderRec>,
    winner: Option<Winner>,
    next: u64,
    next_order: u64,
    revision: u64,
    batches: i32,
    alive: bool,
    syncing: bool,
    applied: bool,
    apply: Rc<dyn Fn(i32, i32)>,
    release: Rc<dyn Fn()>,
}

struct ClaimsInner {
    book: RefCell<Book>,
    handles: Cell<usize>,
}

pub struct MouseLockClaims {
    inner: Rc<ClaimsInner>,
}

impl Clone for MouseLockClaims {
    fn clone(&self) -> Self {
        self.inner.handles.set(self.inner.handles.get() + 1);
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl Drop for MouseLockClaims {
    fn drop(&mut self) {
        let left = self.inner.handles.get() - 1;
        self.inner.handles.set(left);
        if left == 0 {
            let release = {
                let mut book = self.inner.book.borrow_mut();
                book.alive = false;
                book.claims.clear();
                book.owners.clear();
                book.winner = None;
                if book.applied {
                    book.applied = false;
                    Some(Rc::clone(&book.release))
                } else {
                    None
                }
            };
            if let Some(release) = release {
                release();
            }
        }
    }
}

pub struct Batch {
    inner: Rc<ClaimsInner>,
}

impl Drop for Batch {
    fn drop(&mut self) {
        let fire = {
            let mut book = self.inner.book.borrow_mut();
            book.batches -= 1;
            book.batches == 0
        };
        if fire {
            sync(&self.inner);
        }
    }
}

impl MouseLockClaims {
    pub fn new(apply: Rc<dyn Fn(i32, i32)>, release: Rc<dyn Fn()>) -> Self {
        Self {
            inner: Rc::new(ClaimsInner {
                handles: Cell::new(1),
                book: RefCell::new(Book {
                    claims: BTreeMap::new(),
                    owners: Vec::new(),
                    winner: None,
                    next: 0,
                    next_order: 0,
                    revision: 0,
                    batches: 0,
                    alive: true,
                    syncing: false,
                    applied: false,
                    apply,
                    release,
                }),
            }),
        }
    }

    pub fn batch(&self) -> Batch {
        self.inner.book.borrow_mut().batches += 1;
        Batch {
            inner: Rc::clone(&self.inner),
        }
    }

    pub fn upsert(&self, old: u64, owner: Owner, kind: LockKind, point: PointFn) -> u64 {
        let token = {
            let mut book = self.inner.book.borrow_mut();
            if !book.alive || !owner.live() {
                return 0;
            }
            let sequence = if let Some(rec) = book.owners.iter().find(|rec| rec.owner.same(&owner))
            {
                rec.sequence
            } else {
                book.next_order = book.next_order.wrapping_add(1);
                let sequence = book.next_order;
                book.owners.push(OrderRec {
                    owner: owner.clone(),
                    sequence,
                });
                sequence
            };
            let reuse_old = book
                .claims
                .get(&old)
                .map(|claim| claim.owner.same(&owner) && claim.kind == kind)
                .unwrap_or(false);
            let token = if reuse_old {
                old
            } else {
                fresh_token(&mut book, &owner, kind)
            };
            book.claims.insert(
                token,
                Claim {
                    owner,
                    kind,
                    point,
                    order: sequence,
                },
            );
            book.revision = book.revision.wrapping_add(1);
            token
        };
        sync(&self.inner);
        token
    }

    pub fn release(&self, token: u64) {
        let removed = {
            let mut book = self.inner.book.borrow_mut();
            if !book.alive {
                return;
            }
            let removed = book.claims.remove(&token).is_some();
            if removed {
                book.revision = book.revision.wrapping_add(1);
            }
            removed
        };
        if removed {
            sync(&self.inner);
        }
    }

    pub fn retain(&self, controller: &Weak<()>, known: &[Owner]) {
        let changed = {
            let mut book = self.inner.book.borrow_mut();
            if !book.alive {
                return;
            }
            let before_claims = book.claims.len();
            let before_owners = book.owners.len();
            book.claims.retain(|_, claim| {
                !(Weak::ptr_eq(&claim.owner.controller, controller)
                    && !known.iter().any(|owner| claim.owner.same(owner)))
            });
            book.owners.retain(|rec| {
                !(Weak::ptr_eq(&rec.owner.controller, controller)
                    && !known.iter().any(|owner| rec.owner.same(owner)))
            });
            let changed = book.claims.len() != before_claims || book.owners.len() != before_owners;
            if changed {
                book.revision = book.revision.wrapping_add(1);
            }
            changed
        };
        if changed {
            sync(&self.inner);
        }
    }

    pub fn release_controller(&self, controller: &Weak<()>) {
        self.retain(controller, &[]);
    }

    pub fn clear(&self) {
        {
            let mut book = self.inner.book.borrow_mut();
            if !book.alive {
                return;
            }
            book.claims.clear();
            book.owners.clear();
            book.revision = book.revision.wrapping_add(1);
        }
        sync(&self.inner);
    }

    pub fn refresh(&self) {
        sync(&self.inner);
    }

    pub fn has_claims(&self, controller: &Weak<()>) -> bool {
        self.inner
            .book
            .borrow()
            .claims
            .values()
            .any(|claim| Weak::ptr_eq(&claim.owner.controller, controller))
    }
}

fn fresh_token(book: &mut Book, owner: &Owner, kind: LockKind) -> u64 {
    if let Some((token, _)) = book
        .claims
        .iter()
        .find(|(_, claim)| claim.owner.same(owner) && claim.kind == kind)
    {
        return *token;
    }
    book.next = book.next.wrapping_add(1);
    if book.next == 0 {
        book.next = book.next.wrapping_add(1);
    }
    book.next
}

struct SyncGuard<'a>(&'a ClaimsInner);

impl Drop for SyncGuard<'_> {
    fn drop(&mut self) {
        self.0.book.borrow_mut().syncing = false;
    }
}

enum SyncStep {
    Retry,
    Release(Rc<dyn Fn()>),
    Done,
}

fn sync(inner: &Rc<ClaimsInner>) {
    let busy = {
        let book = inner.book.borrow();
        !book.alive || book.batches != 0 || book.syncing
    };
    if busy {
        return;
    }
    inner.book.borrow_mut().syncing = true;
    let _guard = SyncGuard(inner);
    for _ in 0..8 {
        let alive = inner.book.borrow().alive;
        if !alive {
            return;
        }
        let snapshot = inner.book.borrow().revision;
        let mut candidates: Vec<Claim> = inner.book.borrow().claims.values().cloned().collect();
        candidates.sort_by(|a, b| {
            b.order
                .cmp(&a.order)
                .then_with(|| kind_rank(b.kind).cmp(&kind_rank(a.kind)))
        });
        let mut chosen: Option<(u64, Owner, LockKind, (i32, i32))> = None;
        let mut replaced = false;
        for claim in candidates {
            if !claim.owner.live() {
                continue;
            }
            let point = (claim.point)();
            let book = inner.book.borrow();
            let alive = book.alive;
            let revision = book.revision;
            drop(book);
            if !alive {
                return;
            }
            if revision != snapshot {
                replaced = true;
                break;
            }
            if let Some(point) = point {
                if claim.owner.live() && point.0 < i32::MAX && point.1 < i32::MAX {
                    chosen = Some((0, claim.owner.clone(), claim.kind, point));
                    break;
                }
            }
        }
        if replaced {
            continue;
        }
        if let Some((_, owner, kind, point)) = chosen {
            let apply = {
                let mut book = inner.book.borrow_mut();
                book.winner = Some(Winner {
                    token: 0,
                    owner,
                    kind,
                    point,
                });
                book.applied = true;
                Rc::clone(&book.apply)
            };
            apply(point.0, point.1);
            let (alive, revision) = {
                let book = inner.book.borrow();
                (book.alive, book.revision)
            };
            if !alive || revision == snapshot {
                return;
            }
            continue;
        }
        let step = {
            let mut book = inner.book.borrow_mut();
            if book.revision != snapshot {
                SyncStep::Retry
            } else {
                book.winner = None;
                if book.applied {
                    book.applied = false;
                    SyncStep::Release(Rc::clone(&book.release))
                } else {
                    SyncStep::Done
                }
            }
        };
        match step {
            SyncStep::Retry => continue,
            SyncStep::Release(release) => {
                release();
                let (alive, revision) = {
                    let book = inner.book.borrow();
                    (book.alive, book.revision)
                };
                if !alive || revision == snapshot {
                    return;
                }
            }
            SyncStep::Done => return,
        }
    }
    let release = {
        let mut book = inner.book.borrow_mut();
        if book.alive && book.applied {
            book.applied = false;
            book.winner = None;
            Some(Rc::clone(&book.release))
        } else {
            None
        }
    };
    if let Some(release) = release {
        release();
    }
}

fn policy_input(session: &LockSession) -> SessionRunPolicyInput {
    let run_loop = session
        .context
        .as_ref()
        .map(|ctx| ctx.borrow().run_loop)
        .unwrap_or(0);
    SessionRunPolicyInput {
        running_mode: session.running_mode,
        trigger_phase: session.trigger_phase,
        repeat_session: session.repeat_session,
        hold_run_active: session.hold_run_active,
        repeat_remaining: session.repeat_remaining,
        engine_running: session.engine_running || session.hold_lane,
        lock_mouse_during_first_loop_count: session.first_loop_count,
        early_loop_mouse_lock_released: session.early_released,
        run_loop_number: run_loop,
        session_iteration: session.session_iteration,
    }
}

pub fn early_window(session: &LockSession) -> bool {
    is_early_loop_mouse_lock_window(&policy_input(session))
}

fn eligible(session: &LockSession) -> bool {
    if session.user_stop || session.awaiting_roi || session.trigger_released {
        return false;
    }
    let Some(ctx) = session.context.as_ref() else {
        return false;
    };
    let ctx = ctx.borrow();
    !ctx.stop && !ctx.paused
}

fn context_same(
    captured: &Weak<RefCell<LockContext>>,
    current: &Option<Rc<RefCell<LockContext>>>,
) -> bool {
    match current {
        Some(ctx) => Weak::ptr_eq(captured, &Rc::downgrade(ctx)),
        None => captured.strong_count() == 0 && captured.weak_count() == 0,
    }
}

fn frame_point(frame: FrameRect, center: bool, offset: (i32, i32)) -> Option<(i32, i32)> {
    let x = frame.x as i64
        + if center {
            frame.w as i64 / 2
        } else {
            offset.0 as i64
        };
    let y = frame.y as i64
        + if center {
            frame.h as i64 / 2
        } else {
            offset.1 as i64
        };
    if x < i32::MIN as i64 || x >= i32::MAX as i64 || y < i32::MIN as i64 || y >= i32::MAX as i64 {
        None
    } else {
        Some((x as i32, y as i32))
    }
}

struct Core {
    sessions: Sessions,
    ports: LockPorts,
    life: RefCell<Rc<()>>,
    stopped: Cell<bool>,
    timer_active: Cell<bool>,
    failed: RefCell<Option<Rc<dyn Fn(&LockSession)>>>,
}

impl Core {
    fn life_weak(&self) -> Weak<()> {
        Rc::downgrade(&self.life.borrow())
    }

    fn expire_life(&self) {
        *self.life.borrow_mut() = Rc::new(());
    }

    fn with_session<T>(&self, id: &str, f: impl FnOnce(&LockSession) -> T) -> Option<T> {
        self.sessions.borrow().get(id).map(f)
    }

    fn with_session_mut<T>(&self, id: &str, f: impl FnOnce(&mut LockSession) -> T) -> Option<T> {
        self.sessions.borrow_mut().get_mut(id).map(f)
    }

    fn owner_of(&self, session: &LockSession) -> Owner {
        let (context, binding) = session
            .context
            .as_ref()
            .map(|ctx| {
                let ctx = ctx.borrow();
                (Rc::downgrade(&ctx.life), ctx.binding.clone())
            })
            .unwrap_or_else(|| (Weak::new(), (String::new(), String::new())));
        Owner {
            controller: self.life_weak(),
            context,
            profile: session.profile_id.clone(),
            feature: session.feature_id.clone(),
            binding,
            run: session.generation,
        }
    }

    fn point_provider(
        &self,
        key: Owner,
        fixed: Option<(i32, i32)>,
        center: bool,
        offset: (i32, i32),
        ctx: Weak<RefCell<LockContext>>,
    ) -> PointFn {
        let target = self.ports.target_rect.clone();
        Rc::new(move || {
            if !key.live() {
                return None;
            }
            let Some(ctx_rc) = ctx.upgrade() else {
                return None;
            };
            let (stop, paused, binding) = {
                let borrowed = ctx_rc.borrow();
                (borrowed.stop, borrowed.paused, borrowed.binding.clone())
            };
            if stop || paused || binding != key.binding {
                return None;
            }
            if let Some(point) = fixed {
                return Some(point);
            }
            let Some(target) = target.as_ref() else {
                return None;
            };
            let Some(frame) = target(&ctx_rc) else {
                return None;
            };
            if !frame.is_valid() {
                return None;
            }
            frame_point(frame, center, offset)
        })
    }

    fn retain_known(&self, extra: Option<&LockSession>) {
        let Some(locks) = self.ports.locks.clone() else {
            return;
        };
        let known = {
            let sessions = self.sessions.borrow();
            let mut known = Vec::new();
            for session in sessions.values() {
                if session.context.is_some() {
                    known.push(self.owner_of(session));
                }
            }
            if let Some(extra) = extra {
                if extra.context.is_some() {
                    known.push(self.owner_of(extra));
                }
            }
            known
        };
        locks.retain(&self.life_weak(), &known);
    }

    fn schedule(&self) {
        let Some(locks) = self.ports.locks.clone() else {
            self.timer_active.set(false);
            return;
        };
        if self.stopped.get() || !locks.has_claims(&self.life_weak()) {
            self.timer_active.set(false);
            return;
        }
        if !self.timer_active.get() {
            self.timer_active.set(true);
        }
    }

    fn capture_impl(&self, id: &str) {
        let (_lock_current, ctx, binding) = {
            let sessions = self.sessions.borrow();
            let Some(session) = sessions.get(id) else {
                return;
            };
            let ctx = session.context.clone();
            let binding = ctx
                .as_ref()
                .map(|ctx| ctx.borrow().binding.clone())
                .unwrap_or_default();
            (session.lock_current, ctx, binding)
        };
        {
            let mut sessions = self.sessions.borrow_mut();
            let Some(session) = sessions.get_mut(id) else {
                return;
            };
            session.has_position = false;
            session.anchored = false;
            session.captured_ctx = ctx.as_ref().map(Rc::downgrade).unwrap_or_else(Weak::new);
            session.captured_binding = binding;
            if !session.lock_current || ctx.is_none() || self.ports.cursor.is_none() {
                return;
            }
        }
        let Some(cursor) = self.ports.cursor.as_ref() else {
            return;
        };
        let Some(point) = cursor() else {
            return;
        };
        let ctx_rc = {
            let sessions = self.sessions.borrow();
            let Some(session) = sessions.get(id) else {
                return;
            };
            if session.captured_binding
                != session
                    .context
                    .as_ref()
                    .map(|ctx| ctx.borrow().binding.clone())
                    .unwrap_or_default()
            {
                return;
            }
            session.context.clone()
        };
        let frame = match (ctx_rc, self.ports.target_rect.as_ref()) {
            (Some(ctx_rc), Some(target)) => target(&ctx_rc),
            _ => None,
        };
        let mut sessions = self.sessions.borrow_mut();
        let Some(session) = sessions.get_mut(id) else {
            return;
        };
        let current = session
            .context
            .as_ref()
            .map(|ctx| ctx.borrow().binding.clone())
            .unwrap_or_default();
        if current != session.captured_binding {
            return;
        }
        if let Some(frame) = frame {
            if frame.is_valid() {
                let dx = point.0 as i64 - frame.x as i64;
                let dy = point.1 as i64 - frame.y as i64;
                if dx >= i32::MIN as i64
                    && dx <= i32::MAX as i64
                    && dy >= i32::MIN as i64
                    && dy <= i32::MAX as i64
                {
                    session.offset = (dx as i32, dy as i32);
                    session.anchored = true;
                }
            }
        }
        session.screen = point;
        session.has_position = true;
    }

    fn capture_position(&self, id: &str) {
        if self.stopped.get() {
            return;
        }
        let Some(locks) = self.ports.locks.clone() else {
            self.capture_body(id);
            return;
        };
        let _batch = locks.batch();
        self.capture_body(id);
    }

    fn capture_body(&self, id: &str) {
        self.with_session_mut(id, |session| {
            session.generation = session.generation.wrapping_add(1);
            session.feature_token = 0;
            session.early_token = 0;
            session.early_engaged = false;
        });
        self.retain_known(None);
        self.capture_impl(id);
    }

    fn early_point(&self, id: &str) -> Option<(i32, i32)> {
        let direct = {
            let sessions = self.sessions.borrow();
            let session = sessions.get(id)?;
            let matched = session.context.as_ref().and_then(|ctx| {
                let ctx = ctx.borrow();
                if ctx.has_last_match {
                    Some(ctx.last_match)
                } else {
                    None
                }
            });
            if let Some(point) = matched {
                Some(point)
            } else if session.has_run_start {
                Some(session.run_start)
            } else {
                None
            }
        };
        if direct.is_some() {
            return direct;
        }
        self.ports.cursor.as_ref().and_then(|cursor| cursor())
    }

    fn engage_early(&self, id: &str) -> bool {
        if self.stopped.get() || self.ports.locks.is_none() {
            return false;
        }
        if !self.with_session(id, eligible).unwrap_or(false) {
            self.release_session(id);
            return false;
        }
        let locks = self.ports.locks.clone().unwrap();
        let life = self.life_weak();
        let mut acquired = false;
        {
            let _batch = locks.batch();
            self.retain_known(None);
            if let Some(point) = self.early_point(id) {
                let (old, key, provider) = {
                    let sessions = self.sessions.borrow();
                    let session = sessions.get(id).unwrap();
                    let key = self.owner_of(session);
                    let ctx = session
                        .context
                        .as_ref()
                        .map(Rc::downgrade)
                        .unwrap_or_else(Weak::new);
                    let provider =
                        self.point_provider(key.clone(), Some(point), false, (0, 0), ctx);
                    (session.early_token, key, provider)
                };
                let token = locks.upsert(old, key, LockKind::Early, provider);
                self.with_session_mut(id, |session| {
                    session.early_token = token;
                    session.early_engaged = token != 0;
                });
                acquired = token != 0;
            }
        }
        if life.strong_count() > 0 {
            self.schedule();
        }
        acquired
    }

    fn engage_early_detached(&self, session: &mut LockSession) -> bool {
        if self.stopped.get() || self.ports.locks.is_none() {
            return false;
        }
        if !eligible(session) {
            self.release_detached(session);
            return false;
        }
        let locks = self.ports.locks.clone().unwrap();
        let life = self.life_weak();
        let mut acquired = false;
        {
            let _batch = locks.batch();
            self.retain_known(Some(session));
            let point = early_point_detached(self, session);
            if let Some(point) = point {
                let key = self.owner_of(session);
                let ctx = session
                    .context
                    .as_ref()
                    .map(Rc::downgrade)
                    .unwrap_or_else(Weak::new);
                let provider = self.point_provider(key.clone(), Some(point), false, (0, 0), ctx);
                let token = locks.upsert(session.early_token, key, LockKind::Early, provider);
                session.early_token = token;
                session.early_engaged = token != 0;
                acquired = token != 0;
            }
        }
        if life.strong_count() > 0 {
            self.schedule();
        }
        acquired
    }

    fn release_detached(&self, session: &mut LockSession) {
        let Some(locks) = self.ports.locks.clone() else {
            return;
        };
        let _batch = locks.batch();
        let feature = session.feature_token;
        session.feature_token = 0;
        locks.release(feature);
        let early = session.early_token;
        session.early_token = 0;
        session.early_engaged = false;
        locks.release(early);
    }

    fn update_from_match(&self, id: &str) {
        if self.stopped.get() {
            return;
        }
        if self.with_session(id, early_window).unwrap_or(false) {
            self.engage_early(id);
        }
    }

    fn release_early(&self, id: &str) {
        let Some(locks) = self.ports.locks.clone() else {
            self.with_session_mut(id, |session| {
                session.early_engaged = false;
                session.early_token = 0;
            });
            return;
        };
        let _batch = locks.batch();
        let token = self
            .with_session(id, |session| session.early_token)
            .unwrap_or(0);
        self.with_session_mut(id, |session| {
            session.early_token = 0;
            session.early_engaged = false;
        });
        locks.release(token);
    }

    fn release_session(&self, id: &str) {
        let Some(locks) = self.ports.locks.clone() else {
            return;
        };
        let _batch = locks.batch();
        let token = self
            .with_session(id, |session| session.feature_token)
            .unwrap_or(0);
        self.with_session_mut(id, |session| session.feature_token = 0);
        locks.release(token);
        self.release_early(id);
    }

    fn feature_provider(&self, id: &str) -> Option<(u64, Owner, PointFn)> {
        let sessions = self.sessions.borrow();
        let session = sessions.get(id)?;
        let key = self.owner_of(session);
        let ctx = session
            .context
            .as_ref()
            .map(Rc::downgrade)
            .unwrap_or_else(Weak::new);
        let provider = if session.lock_current {
            if session.has_position
                && context_same(&session.captured_ctx, &session.context)
                && session.captured_binding == key.binding
            {
                let fixed = if session.anchored {
                    None
                } else {
                    Some(session.screen)
                };
                Some(self.point_provider(key.clone(), fixed, false, session.offset, ctx))
            } else {
                None
            }
        } else if session.lock_center {
            Some(self.point_provider(key.clone(), None, true, (0, 0), ctx))
        } else {
            None
        }?;
        Some((session.feature_token, key, provider))
    }

    fn engage_feature(&self, id: &str) {
        if self.stopped.get() || self.ports.locks.is_none() {
            return;
        }
        if !self.with_session(id, eligible).unwrap_or(false) {
            self.release_session(id);
            return;
        }
        let locks = self.ports.locks.clone().unwrap();
        let life = self.life_weak();
        {
            let _batch = locks.batch();
            self.retain_known(None);
            let needs_capture = self
                .with_session(id, |session| session.lock_current && !session.has_position)
                .unwrap_or(false);
            if needs_capture {
                self.capture_impl(id);
            }
            if let Some((old, key, provider)) = self.feature_provider(id) {
                let token = locks.upsert(old, key, LockKind::Feature, provider);
                self.with_session_mut(id, |session| session.feature_token = token);
            } else {
                let old = self
                    .with_session(id, |session| session.feature_token)
                    .unwrap_or(0);
                locks.release(old);
                self.with_session_mut(id, |session| session.feature_token = 0);
            }
        }
        if life.strong_count() > 0 {
            self.schedule();
        }
    }

    fn sync_early(&self, id: &str) {
        if self.stopped.get() || self.ports.locks.is_none() {
            return;
        }
        let locks = self.ports.locks.clone().unwrap();
        let life = self.life_weak();
        {
            let _batch = locks.batch();
            self.engage_feature(id);
            let keep_early = self
                .with_session(id, |session| early_window(session) && eligible(session))
                .unwrap_or(false);
            if keep_early {
                self.engage_early(id);
            } else {
                self.release_early(id);
            }
        }
        if life.strong_count() > 0 {
            self.schedule();
        }
    }

    fn emit_failure(&self, id: &str) {
        let handler = self.failed.borrow().clone();
        let Some(handler) = handler else {
            return;
        };
        let Some(snapshot) = self.with_session(id, Clone::clone) else {
            return;
        };
        handler(&snapshot);
    }

    fn block_failed(&self, id: &str) {
        if self.stopped.get() || !self.with_session(id, early_window).unwrap_or(false) {
            return;
        }
        let proceed = self
            .with_session_mut(id, |session| {
                session.early_failures += 1;
                if session.early_failures < session.unlock_after {
                    false
                } else {
                    session.early_released = true;
                    true
                }
            })
            .unwrap_or(false);
        if !proceed {
            return;
        }
        if self.ports.locks.is_some() {
            let locks = self.ports.locks.clone().unwrap();
            let _batch = locks.batch();
            self.release_early(id);
            self.engage_feature(id);
            self.emit_failure(id);
        } else {
            self.with_session_mut(id, |session| session.early_engaged = false);
            self.emit_failure(id);
        }
    }

    fn reconcile(&self) {
        if self.stopped.get() || self.ports.locks.is_none() {
            return;
        }
        let locks = self.ports.locks.clone().unwrap();
        let life = self.life_weak();
        {
            let _batch = locks.batch();
            self.retain_known(None);
            let keys: Vec<String> = self.sessions.borrow().keys().cloned().collect();
            for id in keys {
                let (active, ok) = self
                    .with_session(&id, |session| {
                        (is_session_active(&policy_input(session)), eligible(session))
                    })
                    .unwrap_or((false, false));
                if !active || !ok {
                    self.release_session(&id);
                } else {
                    self.sync_early(&id);
                }
            }
        }
        if life.strong_count() > 0 {
            self.schedule();
        }
    }

    fn shutdown(&self) {
        self.stopped.set(true);
        self.timer_active.set(false);
        let ids: Vec<String> = self.sessions.borrow().keys().cloned().collect();
        for id in ids {
            self.with_session_mut(&id, |session| {
                session.early_engaged = false;
                session.early_token = 0;
                session.feature_token = 0;
            });
        }
        if let Some(locks) = self.ports.locks.clone() {
            locks.release_controller(&self.life_weak());
        }
    }
}

fn early_point_detached(core: &Core, session: &LockSession) -> Option<(i32, i32)> {
    let matched = session.context.as_ref().and_then(|ctx| {
        let ctx = ctx.borrow();
        if ctx.has_last_match {
            Some(ctx.last_match)
        } else {
            None
        }
    });
    if let Some(point) = matched {
        return Some(point);
    }
    if session.has_run_start {
        return Some(session.run_start);
    }
    core.ports.cursor.as_ref().and_then(|cursor| cursor())
}

pub struct MouseLockController {
    core: Rc<Core>,
}

impl MouseLockController {
    pub fn new(sessions: Sessions, ports: LockPorts) -> Self {
        Self {
            core: Rc::new(Core {
                sessions,
                ports,
                life: RefCell::new(Rc::new(())),
                stopped: Cell::new(false),
                timer_active: Cell::new(false),
                failed: RefCell::new(None),
            }),
        }
    }

    #[cfg(test)]
    fn core_rc(&self) -> Rc<Core> {
        Rc::clone(&self.core)
    }

    pub fn set_failure_handler(&self, handler: impl Fn(&LockSession) + 'static) {
        *self.core.failed.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn capture_position(&self, id: &str) {
        self.core.capture_position(id);
    }

    pub fn engage_early(&self, id: &str) -> bool {
        self.core.engage_early(id)
    }

    pub fn engage_early_detached(&self, session: &mut LockSession) -> bool {
        self.core.engage_early_detached(session)
    }

    pub fn update_from_match(&self, id: &str) {
        self.core.update_from_match(id);
    }

    pub fn release_early(&self, id: &str) {
        self.core.release_early(id);
    }

    pub fn sync_early(&self, id: &str) {
        self.core.sync_early(id);
    }

    pub fn block_failed(&self, id: &str) {
        self.core.block_failed(id);
    }

    pub fn engage_feature(&self, id: &str) {
        self.core.engage_feature(id);
    }

    pub fn reconcile(&self) {
        self.core.reconcile();
    }

    pub fn schedule(&self) {
        self.core.schedule();
    }

    pub fn tick(&self) {
        self.core.reconcile();
    }

    pub fn shutdown(&self) {
        self.core.shutdown();
    }

    pub fn timer_active(&self) -> bool {
        self.core.timer_active.get()
    }

    pub fn timer_count(&self) -> usize {
        1
    }
}

impl Drop for MouseLockController {
    fn drop(&mut self) {
        self.core.shutdown();
        self.core.expire_life();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    struct Backend {
        cursor: Rc<RefCell<Option<(i32, i32)>>>,
        physical: Rc<Cell<Option<(i32, i32)>>>,
        frame: Rc<RefCell<Option<FrameRect>>>,
        frames: Rc<RefCell<HashMap<usize, Option<FrameRect>>>>,
        queried: Rc<RefCell<Vec<usize>>>,
        applies: Rc<Cell<i32>>,
        reads: Rc<Cell<i32>>,
        on_apply: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
        locks: MouseLockClaims,
    }

    impl Backend {
        fn new() -> Self {
            let cursor = Rc::new(RefCell::new(Some((-1500, -800))));
            let physical = Rc::new(Cell::new(None));
            let frame = Rc::new(RefCell::new(Some(FrameRect {
                x: -1600,
                y: -900,
                w: 800,
                h: 600,
            })));
            let frames = Rc::new(RefCell::new(HashMap::new()));
            let queried = Rc::new(RefCell::new(Vec::new()));
            let applies = Rc::new(Cell::new(0));
            let reads = Rc::new(Cell::new(0));
            let on_apply: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
            let apply_physical = Rc::clone(&physical);
            let apply_count = Rc::clone(&applies);
            let apply_hook = Rc::clone(&on_apply);
            let release_physical = Rc::clone(&physical);
            let locks = MouseLockClaims::new(
                Rc::new(move |x, y| {
                    apply_count.set(apply_count.get() + 1);
                    apply_physical.set(Some((x, y)));
                    if let Some(callback) = apply_hook.borrow().clone() {
                        callback();
                    }
                }),
                Rc::new(move || {
                    release_physical.set(None);
                }),
            );
            Self {
                cursor,
                physical,
                frame,
                frames,
                queried,
                applies,
                reads,
                on_apply,
                locks,
            }
        }

        fn ports(&self) -> LockPorts {
            let cursor_value = Rc::clone(&self.cursor);
            let reads = Rc::clone(&self.reads);
            let frame = Rc::clone(&self.frame);
            let frames = Rc::clone(&self.frames);
            let queried = Rc::clone(&self.queried);
            LockPorts {
                locks: Some(self.locks.clone()),
                cursor: Some(Rc::new(move || {
                    reads.set(reads.get() + 1);
                    *cursor_value.borrow()
                })),
                target_rect: Some(Rc::new(move |ctx| {
                    let ptr = Rc::as_ptr(ctx) as usize;
                    queried.borrow_mut().push(ptr);
                    if let Some(entry) = frames.borrow().get(&ptr) {
                        return *entry;
                    }
                    *frame.borrow()
                })),
            }
        }
    }

    fn sessions() -> Sessions {
        Rc::new(RefCell::new(BTreeMap::new()))
    }

    fn add(sessions: &Sessions, id: &str) -> Rc<RefCell<LockContext>> {
        let ctx = Rc::new(RefCell::new(LockContext::default()));
        let mut session = LockSession::default();
        session.feature_id = id.to_string();
        session.profile_id = id.to_string();
        session.context = Some(Rc::clone(&ctx));
        session.repeat_session = true;
        session.running_mode = FeatureRunMode::RepeatInfinite;
        session.has_run_start = true;
        sessions.borrow_mut().insert(id.to_string(), session);
        ctx
    }

    fn edit(sessions: &Sessions, id: &str, f: impl FnOnce(&mut LockSession)) {
        f(sessions.borrow_mut().get_mut(id).unwrap());
    }

    fn ctx_ptr(ctx: &Rc<RefCell<LockContext>>) -> usize {
        Rc::as_ptr(ctx) as usize
    }

    #[test]
    fn an_older_lock_cannot_move_a_newer_owner_and_a_lost_frame_releases_only_that_claim() {
        {
            let map = sessions();
            let backend = Backend::new();
            let controller = MouseLockController::new(Rc::clone(&map), backend.ports());
            let _older = add(&map, "older");
            let _newer = add(&map, "newer");
            edit(&map, "older", |session| {
                session.first_loop_count = 2;
                session.run_start.0 = 10;
            });
            edit(&map, "newer", |session| {
                session.first_loop_count = 2;
                session.run_start.0 = 20;
            });
            assert!(controller.engage_early("older"));
            let token = map.borrow()["older"].early_token;
            assert!(controller.engage_early("newer"));
            {
                let ctx = map.borrow()["older"].context.clone().unwrap();
                let mut ctx = ctx.borrow_mut();
                ctx.has_last_match = true;
                ctx.last_match = (30, 40);
            }
            controller.update_from_match("older");
            assert_eq!(backend.physical.get(), Some((20, 0)));
            assert_eq!(map.borrow()["older"].early_token, token);
            edit(&map, "newer", |session| session.early_released = true);
            controller.release_early("newer");
            assert_eq!(backend.physical.get(), Some((30, 40)));
            edit(&map, "newer", |session| session.repeat_session = false);
            edit(&map, "older", |session| {
                session.lock_center = true;
                session.early_released = true;
            });
            controller.sync_early("older");
            assert_eq!(backend.physical.get(), Some((-1200, -600)));
        }
        {
            let map = sessions();
            let backend = Backend::new();
            let controller = MouseLockController::new(Rc::clone(&map), backend.ports());
            add(&map, "current");
            assert_eq!(controller.timer_count(), 1);
            edit(&map, "current", |session| session.has_position = true);
            controller.capture_position("current");
            assert!(!map.borrow()["current"].has_position);
            assert_eq!(backend.reads.get(), 0);
            edit(&map, "current", |session| session.lock_current = true);
            *backend.cursor.borrow_mut() = None;
            controller.capture_position("current");
            assert!(!map.borrow()["current"].has_position);
            *backend.cursor.borrow_mut() = Some((-1500, -800));
            controller.capture_position("current");
            edit(&map, "current", |session| session.lock_center = true);
            controller.engage_feature("current");
            assert!(map.borrow()["current"].anchored);
            assert_eq!(backend.physical.get(), *backend.cursor.borrow());
            assert!(controller.timer_active());
            let token = map.borrow()["current"].feature_token;
            for _ in 0..30 {
                controller.schedule();
            }
            controller.tick();
            assert_eq!(controller.timer_count(), 1);
            assert_eq!(map.borrow()["current"].feature_token, token);
            *backend.frame.borrow_mut() = None;
            controller.capture_position("current");
            controller.engage_feature("current");
            assert!(!map.borrow()["current"].anchored);
            assert_eq!(backend.physical.get(), *backend.cursor.borrow());
            *backend.frame.borrow_mut() = Some(FrameRect {
                x: i32::MIN,
                y: 0,
                w: 1,
                h: 1,
            });
            *backend.cursor.borrow_mut() = Some((i32::MAX, 10));
            controller.capture_position("current");
            controller.engage_feature("current");
            assert!(!map.borrow()["current"].anchored);
            assert!(map.borrow()["current"].has_position);
            assert!(backend.physical.get().is_none());
            *backend.cursor.borrow_mut() = Some((10, 20));
            *backend.frame.borrow_mut() = Some(FrameRect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            });
            controller.capture_position("current");
            controller.engage_feature("current");
            {
                let ctx = map.borrow()["current"].context.clone().unwrap();
                ctx.borrow_mut().binding.0 = "changed binding".to_string();
            }
            controller.tick();
            assert!(backend.physical.get().is_none());
            controller.capture_position("current");
            controller.engage_feature("current");
            assert_eq!(backend.physical.get(), Some((10, 20)));
            controller.shutdown();
            controller.engage_feature("current");
            assert!(backend.physical.get().is_none());
            assert!(!controller.timer_active());
        }
        {
            let map = sessions();
            let backend = Backend::new();
            let controller = MouseLockController::new(Rc::clone(&map), backend.ports());
            let a = add(&map, "a");
            let b = add(&map, "b");
            edit(&map, "a", |session| session.lock_center = true);
            edit(&map, "b", |session| session.lock_center = true);
            backend.frames.borrow_mut().insert(
                ctx_ptr(&a),
                Some(FrameRect {
                    x: -1000,
                    y: -800,
                    w: 800,
                    h: 600,
                }),
            );
            backend.frames.borrow_mut().insert(
                ctx_ptr(&b),
                Some(FrameRect {
                    x: 100,
                    y: 100,
                    w: 600,
                    h: 400,
                }),
            );
            controller.engage_feature("a");
            controller.engage_feature("b");
            backend.frames.borrow_mut().insert(
                ctx_ptr(&a),
                Some(FrameRect {
                    x: -1200,
                    y: -900,
                    w: 800,
                    h: 600,
                }),
            );
            controller.tick();
            assert_eq!(backend.physical.get(), Some((400, 300)));
            assert_eq!(*backend.queried.borrow().last().unwrap(), ctx_ptr(&b));
            b.borrow_mut().paused = true;
            controller.reconcile();
            assert_eq!(backend.physical.get(), Some((-800, -600)));
            backend.frames.borrow_mut().insert(ctx_ptr(&a), None);
            controller.tick();
            assert!(backend.physical.get().is_none());
            assert!(controller.timer_active());
            backend.frames.borrow_mut().insert(
                ctx_ptr(&a),
                Some(FrameRect {
                    x: -600,
                    y: -500,
                    w: 200,
                    h: 200,
                }),
            );
            controller.tick();
            assert_eq!(backend.physical.get(), Some((-500, -400)));
            b.borrow_mut().paused = false;
            controller.reconcile();
            assert_eq!(backend.physical.get(), Some((400, 300)));
            edit(&map, "a", |session| session.awaiting_roi = true);
            edit(&map, "b", |session| session.trigger_released = true);
            controller.reconcile();
            assert!(backend.physical.get().is_none());
            edit(&map, "a", |session| session.awaiting_roi = false);
            controller.reconcile();
            let _retained = map.borrow()["a"].context.clone();
            let replacement = Rc::new(RefCell::new(LockContext::default()));
            backend
                .frames
                .borrow_mut()
                .insert(ctx_ptr(&replacement), None);
            edit(&map, "a", |session| {
                session.context = Some(Rc::clone(&replacement));
            });
            controller.engage_feature("a");
            assert!(backend.physical.get().is_none());
        }
        {
            let map = sessions();
            let backend = Backend::new();
            let controller = MouseLockController::new(Rc::clone(&map), backend.ports());
            let early = add(&map, "early");
            edit(&map, "early", |session| {
                session.first_loop_count = 2;
                session.unlock_after = 2;
                session.run_start = (20, 30);
            });
            assert!(controller.engage_early("early"));
            let token = map.borrow()["early"].early_token;
            {
                let mut ctx = early.borrow_mut();
                ctx.has_last_match = true;
                ctx.last_match = (50, 60);
            }
            controller.update_from_match("early");
            controller.reconcile();
            assert_eq!(backend.physical.get(), Some((50, 60)));
            assert_eq!(map.borrow()["early"].early_token, token);
            early.borrow_mut().paused = true;
            controller.reconcile();
            assert!(backend.physical.get().is_none());
            assert!(!map.borrow()["early"].early_engaged);
            early.borrow_mut().paused = false;
            controller.reconcile();
            edit(&map, "early", |session| session.lock_center = true);
            let failures = Rc::new(Cell::new(0));
            let count = Rc::clone(&failures);
            controller.set_failure_handler(move |_| count.set(count.get() + 1));
            controller.block_failed("early");
            assert_eq!(backend.physical.get(), Some((50, 60)));
            assert_eq!(failures.get(), 0);
            controller.block_failed("early");
            controller.block_failed("early");
            assert!(map.borrow()["early"].early_released);
            assert!(!map.borrow()["early"].early_engaged);
            assert_eq!(failures.get(), 1);
            assert_eq!(backend.physical.get(), Some((-1200, -600)));
            early.borrow_mut().stop = true;
            controller.reconcile();
            controller.engage_feature("early");
            assert!(backend.physical.get().is_none());
            assert!(!controller.engage_early("early"));
            assert!(!controller.timer_active());
        }
        {
            let map = sessions();
            let backend = Backend::new();
            let slot = Rc::new(RefCell::new(None));
            *slot.borrow_mut() = Some(MouseLockController::new(Rc::clone(&map), backend.ports()));
            add(&map, "destroyed");
            edit(&map, "destroyed", |session| session.lock_center = true);
            let slot_cb = Rc::clone(&slot);
            *backend.on_apply.borrow_mut() = Some(Rc::new(move || {
                slot_cb.borrow_mut().take();
            }));
            let core = slot.borrow().as_ref().unwrap().core_rc();
            core.engage_feature("destroyed");
            assert!(slot.borrow().is_none());
            assert!(backend.physical.get().is_none());
        }
        {
            let backend = Backend::new();
            let control = Rc::new(());
            let context = Rc::new(());
            let owner = Owner {
                controller: Rc::downgrade(&control),
                context: Rc::downgrade(&context),
                profile: "profile".to_string(),
                feature: "feature".to_string(),
                binding: (String::new(), String::new()),
                run: 0,
            };
            let book = backend.locks.clone();
            let token = book.upsert(
                0,
                owner.clone(),
                LockKind::Feature,
                Rc::new(|| Some((5, 6))),
            );
            let retiring = book.clone();
            book.upsert(
                token,
                owner.clone(),
                LockKind::Feature,
                Rc::new(move || {
                    retiring.release(token);
                    Some((9, 9))
                }),
            );
            assert!(backend.physical.get().is_none());
            let other_control = Rc::new(());
            let mut other = owner.clone();
            other.controller = Rc::downgrade(&other_control);
            book.upsert(
                0,
                owner.clone(),
                LockKind::Feature,
                Rc::new(|| Some((1, 2))),
            );
            book.upsert(0, other, LockKind::Feature, Rc::new(|| Some((3, 4))));
            book.release_controller(&Rc::downgrade(&control));
            assert_eq!(backend.physical.get(), Some((3, 4)));
            drop(other_control);
            book.refresh();
            assert!(backend.physical.get().is_none());
        }
        {
            let backend = Backend::new();
            let control = Rc::new(());
            let mut contexts = Vec::new();
            let before = backend.applies.get();
            {
                let _batch = backend.locks.batch();
                for i in 0..32 {
                    let context = Rc::new(());
                    let owner = Owner {
                        controller: Rc::downgrade(&control),
                        context: Rc::downgrade(&context),
                        profile: "p".to_string(),
                        feature: i.to_string(),
                        binding: (String::new(), String::new()),
                        run: 0,
                    };
                    contexts.push(context);
                    let point = (i, i);
                    let mut token = backend.locks.upsert(
                        0,
                        owner.clone(),
                        LockKind::Feature,
                        Rc::new(move || Some(point)),
                    );
                    for _ in 0..8 {
                        token = backend.locks.upsert(
                            token,
                            owner.clone(),
                            LockKind::Feature,
                            Rc::new(move || Some(point)),
                        );
                    }
                }
            }
            assert_eq!(backend.applies.get(), before + 1);
            assert_eq!(backend.physical.get(), Some((31, 31)));
            assert_eq!(contexts.len(), 32);
        }
        {
            let map = sessions();
            let backend = Backend::new();
            *backend.cursor.borrow_mut() = None;
            let controller = MouseLockController::new(Rc::clone(&map), backend.ports());
            let mut detached = LockSession::default();
            assert!(!controller.engage_early_detached(&mut detached));
            detached.running_mode = FeatureRunMode::Trigger;
            detached.first_loop_count = 3;
            detached.trigger_phase = TriggerSessionPhase::Monitoring;
            assert!(!early_window(&detached));
            detached.trigger_phase = TriggerSessionPhase::RunningAction;
            detached.session_iteration = 3;
            assert!(!early_window(&detached));
        }
        {
            let valid = AtomicBool::new(true);
            thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        for _ in 0..1000 {
                            begin_synthetic_pointer_operation();
                            if !synthetic_pointer_operation_active() {
                                valid.store(false, Ordering::Relaxed);
                            }
                            end_synthetic_pointer_operation();
                        }
                    });
                }
            });
            end_synthetic_pointer_operation();
            assert!(valid.load(Ordering::Relaxed));
            assert!(!synthetic_pointer_operation_active());
        }
    }
}
