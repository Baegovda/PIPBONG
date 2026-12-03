//! Physical keyboard and mouse interruption. The host owns the 32 ms poll,
//! the key-state read, and the queued call back onto the interface thread.
//! This module remembers edges, the 300 ms cooldown, and whether a queued
//! interruption still belongs to the same run.
//!
//! A hold subscription ignores keyboard edges and still accepts mouse buttons.
//! Replacing the run, the handler, or the subscription drops an interruption
//! that was already queued. Asking whether a run should pause or stop does
//! not read the keyboard.

use super::hotkey_latch::{
    HotkeyBinding, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
};
use super::run_mode::FeatureRunMode;
use std::collections::BTreeSet;

pub const INTERRUPT_COOLDOWN_MS: u64 = 300;

const MOUSE_BUTTONS: [i32; 5] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptMode {
    Pause,
    Stop,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBind {
    pub feature_id: String,
    pub mode: InterruptMode,
    pub hotkey: HotkeyBinding,
    pub context: u64,
    pub keyboard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptDelivery {
    pub feature_id: String,
    pub context: u64,
}

#[derive(Debug, Clone)]
struct ContextState {
    alive: bool,
    stopped: bool,
    suppressed: BTreeSet<i32>,
}

#[derive(Debug, Clone)]
struct Session {
    feature_id: String,
    mode: InterruptMode,
    hotkey: HotkeyBinding,
    context: u64,
    keyboard: bool,
    registration: u64,
    last_at: Option<u64>,
}

#[derive(Debug, Clone)]
struct Queued {
    feature_id: String,
    registration: u64,
    revision: u64,
}

/// Edge memory and queued interruptions for one process.
#[derive(Debug)]
pub struct InterruptMonitor {
    sessions: Vec<Session>,
    contexts: std::collections::BTreeMap<u64, ContextState>,
    queue: Vec<Queued>,
    mouse_down: [bool; 5],
    key_down: [bool; 256],
    next_registration: u64,
    revision: u64,
    handler: bool,
}

impl Default for InterruptMonitor {
    fn default() -> Self {
        Self {
            sessions: Vec::new(),
            contexts: std::collections::BTreeMap::new(),
            queue: Vec::new(),
            mouse_down: [false; 5],
            key_down: [false; 256],
            next_registration: 1,
            revision: 0,
            handler: false,
        }
    }
}

impl InterruptMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn watching(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn keyboard_poll_enabled(&self) -> bool {
        self.sessions.iter().any(|session| session.keyboard)
    }

    /// Remember whether this run context is still alive, already stopped, or
    /// currently ignoring a key because the workflow itself pressed it.
    pub fn set_context(&mut self, token: u64, alive: bool, stopped: bool, suppressed: &[i32]) {
        self.contexts.insert(
            token,
            ContextState {
                alive,
                stopped,
                suppressed: suppressed.iter().copied().collect(),
            },
        );
    }

    /// Installing or clearing the delivery callback drops interruptions that
    /// were queued for the previous callback.
    pub fn set_handler(&mut self, present: bool) {
        self.revision = self.revision.wrapping_add(1);
        self.handler = present;
    }

    pub fn register(&mut self, bind: SessionBind) {
        if bind.feature_id.is_empty() {
            return;
        }
        if bind.context == 0 || bind.mode == InterruptMode::None {
            self.unregister(&bind.feature_id);
            return;
        }
        if let Some(index) = self
            .sessions
            .iter()
            .position(|session| session.feature_id == bind.feature_id)
        {
            let existing = &self.sessions[index];
            if existing.context == bind.context
                && existing.mode == bind.mode
                && same_hotkey(&existing.hotkey, &bind.hotkey)
                && existing.keyboard == bind.keyboard
            {
                return;
            }
            let registration = self.allocate();
            let existing = &mut self.sessions[index];
            existing.mode = bind.mode;
            existing.hotkey = bind.hotkey;
            existing.context = bind.context;
            existing.keyboard = bind.keyboard;
            existing.registration = registration;
            existing.last_at = None;
            return;
        }
        let registration = self.allocate();
        self.sessions.push(Session {
            feature_id: bind.feature_id,
            mode: bind.mode,
            hotkey: bind.hotkey,
            context: bind.context,
            keyboard: bind.keyboard,
            registration,
            last_at: None,
        });
    }

    pub fn unregister(&mut self, feature_id: &str) {
        self.sessions
            .retain(|session| session.feature_id != feature_id);
    }

    pub fn unregister_all(&mut self) {
        self.sessions.clear();
        self.mouse_down = [false; 5];
        self.key_down = [false; 256];
    }

    pub fn poll_mouse(
        &mut self,
        down: [bool; 5],
        blocked: bool,
        now_ms: u64,
        exempt: &dyn Fn(i32) -> bool,
    ) {
        if blocked {
            return;
        }
        for (index, vk) in MOUSE_BUTTONS.into_iter().enumerate() {
            let was_down = self.mouse_down[index];
            self.mouse_down[index] = down[index];
            if down[index] && !was_down && !self.suppressed(vk) {
                self.notify(vk, now_ms, false, exempt);
            }
        }
    }

    pub fn poll_keyboard(
        &mut self,
        state: Option<&[bool; 256]>,
        blocked: bool,
        now_ms: u64,
        exempt: &dyn Fn(i32) -> bool,
    ) {
        if !self.keyboard_poll_enabled() || blocked {
            return;
        }
        let Some(state) = state else {
            return;
        };
        for vk in 0x08..256 {
            if is_modifier_only(vk as i32) {
                continue;
            }
            let was_down = self.key_down[vk];
            self.key_down[vk] = state[vk];
            if state[vk] && !was_down && !exempt(vk as i32) && !self.suppressed(vk as i32) {
                self.notify(vk as i32, now_ms, false, exempt);
            }
        }
    }

    pub fn notify(&mut self, vk: i32, now_ms: u64, blocked: bool, exempt: &dyn Fn(i32) -> bool) {
        if blocked || !self.handler || exempt(vk) {
            return;
        }
        let mouse = is_mouse_button(vk);
        let revision = self.revision;
        let views: Vec<(bool, bool)> = self
            .sessions
            .iter()
            .map(|session| {
                self.contexts
                    .get(&session.context)
                    .map(|context| (context.alive, context.stopped))
                    .unwrap_or((true, false))
            })
            .collect();
        let mut queued = Vec::new();
        for (session, (alive, stopped)) in self.sessions.iter_mut().zip(views) {
            if !alive || stopped || (!mouse && !session.keyboard) {
                continue;
            }
            if session
                .last_at
                .is_some_and(|last| now_ms.saturating_sub(last) < INTERRUPT_COOLDOWN_MS)
            {
                continue;
            }
            session.last_at = Some(now_ms);
            queued.push(Queued {
                feature_id: session.feature_id.clone(),
                registration: session.registration,
                revision,
            });
        }
        self.queue.extend(queued);
    }

    pub fn dispatch(&mut self) -> Vec<InterruptDelivery> {
        let queued = std::mem::take(&mut self.queue);
        let mut delivered = Vec::new();
        for item in queued {
            if item.revision != self.revision {
                continue;
            }
            let Some(session) = self
                .sessions
                .iter()
                .find(|session| session.feature_id == item.feature_id)
            else {
                continue;
            };
            if session.registration != item.registration {
                continue;
            }
            let (alive, stopped) = self
                .contexts
                .get(&session.context)
                .map(|context| (context.alive, context.stopped))
                .unwrap_or((true, false));
            if !alive || stopped {
                continue;
            }
            delivered.push(InterruptDelivery {
                feature_id: session.feature_id.clone(),
                context: session.context,
            });
        }
        delivered
    }

    fn allocate(&mut self) -> u64 {
        let id = self.next_registration;
        self.next_registration = self.next_registration.wrapping_add(1);
        id
    }

    fn suppressed(&self, vk: i32) -> bool {
        self.sessions.iter().any(|session| {
            self.contexts
                .get(&session.context)
                .is_some_and(|context| context.alive && context.suppressed.contains(&vk))
        })
    }
}

fn same_hotkey(left: &HotkeyBinding, right: &HotkeyBinding) -> bool {
    left.virtual_key == right.virtual_key
        && left.ctrl == right.ctrl
        && left.alt == right.alt
        && left.shift == right.shift
}

fn is_mouse_button(vk: i32) -> bool {
    MOUSE_BUTTONS.contains(&vk)
}

fn is_modifier_only(vk: i32) -> bool {
    matches!(
        vk,
        0x10 | 0xA0 | 0xA1 | 0x11 | 0xA2 | 0xA3 | 0x12 | 0xA4 | 0xA5 | 0x5B | 0x5C
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptOutcome {
    Ignored,
    Stopped,
    Paused,
    Resumed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptFeature {
    pub present: bool,
    pub name: String,
    pub mode: InterruptMode,
    pub run_mode: FeatureRunMode,
    pub hotkey: HotkeyBinding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInterruptState {
    pub feature_id: String,
    pub profile_id: String,
    pub context: u64,
    pub user_stop_requested: bool,
    pub context_stopped: bool,
    pub context_paused: bool,
    pub running_mode: FeatureRunMode,
    pub repeat_session: bool,
    pub hold_run_active: bool,
    pub hold_repeat_generation: u64,
    pub disarm_persisted_trigger: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncInterrupt {
    Unsubscribe,
    Subscribe(SessionBind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptDecision {
    pub outcome: InterruptOutcome,
    pub state: RunInterruptState,
    pub unsubscribe: bool,
    pub stop_engine: bool,
    pub disarm: bool,
    pub reported_name: Option<String>,
}

pub fn sync_interrupt(state: &RunInterruptState, feature: &InterruptFeature) -> SyncInterrupt {
    if !feature.present
        || state.context == 0
        || feature.mode == InterruptMode::None
        || state.user_stop_requested
        || state.context_stopped
    {
        return SyncInterrupt::Unsubscribe;
    }
    SyncInterrupt::Subscribe(SessionBind {
        feature_id: state.feature_id.clone(),
        mode: feature.mode,
        hotkey: feature.hotkey.clone(),
        context: state.context,
        keyboard: feature.run_mode != FeatureRunMode::Hold,
    })
}

pub fn apply_interrupt(
    state: &RunInterruptState,
    feature: &InterruptFeature,
    expected_context: u64,
) -> InterruptDecision {
    let ignored = InterruptDecision {
        outcome: InterruptOutcome::Ignored,
        state: state.clone(),
        unsubscribe: false,
        stop_engine: false,
        disarm: false,
        reported_name: None,
    };
    if expected_context == 0
        || state.context != expected_context
        || state.user_stop_requested
        || state.context_stopped
        || !feature.present
        || feature.mode == InterruptMode::None
    {
        return ignored;
    }
    let mut next = state.clone();
    let outcome = if feature.mode == InterruptMode::Stop {
        let trigger = next.running_mode == FeatureRunMode::Trigger;
        next.disarm_persisted_trigger |= trigger;
        next.user_stop_requested = true;
        next.repeat_session = false;
        next.hold_run_active = false;
        next.hold_repeat_generation = next.hold_repeat_generation.wrapping_add(1);
        next.context_stopped = true;
        InterruptDecision {
            outcome: InterruptOutcome::Stopped,
            state: next,
            unsubscribe: true,
            stop_engine: true,
            disarm: trigger,
            reported_name: Some(feature.name.clone()),
        }
    } else {
        next.context_paused = !next.context_paused;
        InterruptDecision {
            outcome: if next.context_paused {
                InterruptOutcome::Paused
            } else {
                InterruptOutcome::Resumed
            },
            state: next,
            unsubscribe: false,
            stop_engine: false,
            disarm: false,
            reported_name: Some(feature.name.clone()),
        }
    };
    outcome
}

#[cfg(test)]
fn bind(feature: &str, context: u64, keyboard: bool, mode: InterruptMode) -> SessionBind {
    SessionBind {
        feature_id: feature.to_string(),
        mode,
        hotkey: HotkeyBinding::key(0),
        context,
        keyboard,
    }
}

#[cfg(test)]
fn no_exempt(_: i32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_run_drops_the_queued_interruption_and_the_same_run_keeps_it() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        monitor.register(bind("same-id", 1, true, InterruptMode::Pause));
        monitor.notify(b'A' as i32, 1_000, false, &no_exempt);
        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        assert!(monitor.dispatch().is_empty());

        monitor.notify(b'A' as i32, 1_000, false, &no_exempt);
        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        let delivered = monitor.dispatch();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].context, 2);

        monitor.notify(b'A' as i32, 1_000, false, &no_exempt);
        assert!(monitor.dispatch().is_empty());
        monitor.notify(b'A' as i32, 1_300, false, &no_exempt);
        assert_eq!(monitor.dispatch().len(), 1);
    }

    #[test]
    fn unregistering_or_replacing_the_handler_cancels_a_queued_interruption() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        monitor.register(bind("same-id", 1, true, InterruptMode::Pause));
        monitor.notify(VK_LBUTTON, 1_000, false, &no_exempt);
        monitor.unregister("same-id");
        assert!(monitor.dispatch().is_empty());

        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        monitor.notify(VK_LBUTTON, 1_000, false, &no_exempt);
        monitor.unregister("same-id");
        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        assert!(monitor.dispatch().is_empty());

        monitor.register(bind("same-id", 1, true, InterruptMode::Pause));
        monitor.notify(VK_LBUTTON, 2_000, false, &no_exempt);
        monitor.set_handler(true);
        assert!(monitor.dispatch().is_empty());

        monitor.notify(VK_LBUTTON, 3_000, false, &no_exempt);
        monitor.set_context(1, false, false, &[]);
        assert!(monitor.dispatch().is_empty());
    }

    #[test]
    fn a_hold_ignores_keys_but_keeps_mouse_buttons_and_none_removes_the_queue() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        monitor.register(bind("same-id", 2, false, InterruptMode::Pause));
        assert!(!monitor.keyboard_poll_enabled());
        monitor.notify(b'B' as i32, 1_000, false, &no_exempt);
        assert!(monitor.dispatch().is_empty());
        monitor.notify(VK_LBUTTON, 1_000, false, &no_exempt);
        assert_eq!(monitor.dispatch().len(), 1);

        monitor.notify(VK_LBUTTON, 2_000, false, &no_exempt);
        monitor.register(bind("same-id", 2, true, InterruptMode::None));
        assert!(!monitor.watching());
        assert!(monitor.dispatch().is_empty());

        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        monitor.notify(VK_LBUTTON, 3_000, false, &no_exempt);
        monitor.set_context(2, true, true, &[]);
        assert!(monitor.dispatch().is_empty());
    }

    #[test]
    fn a_bound_hotkey_or_a_blocked_window_does_not_dispatch() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        monitor.register(bind("same-id", 2, true, InterruptMode::Pause));
        let exempt = |key: i32| key == b'C' as i32;
        monitor.notify(b'C' as i32, 1_000, false, &exempt);
        monitor.notify(VK_LBUTTON, 1_000, true, &no_exempt);
        assert!(monitor.dispatch().is_empty());
        monitor.notify(b'A' as i32, 1_000, false, &exempt);
        assert_eq!(
            monitor.dispatch().len(),
            1,
            "an exempt or blocked input does not start the cooldown"
        );
    }

    #[test]
    fn polling_uses_rising_edges_and_a_blocked_sample_does_not_consume_them() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        monitor.register(bind("run", 7, true, InterruptMode::Stop));
        let mut down = [false; 5];
        monitor.poll_mouse(down, true, 1_000, &no_exempt);
        down[0] = true;
        monitor.poll_mouse(down, false, 1_000, &no_exempt);
        assert_eq!(monitor.dispatch().len(), 1);
        monitor.poll_mouse(down, false, 1_000, &no_exempt);
        assert!(monitor.dispatch().is_empty());

        let mut keys = [false; 256];
        keys[0x10] = true;
        monitor.poll_keyboard(Some(&keys), false, 2_000, &no_exempt);
        assert!(monitor.dispatch().is_empty());
        keys[b'Q' as usize] = true;
        monitor.poll_keyboard(None, false, 2_000, &no_exempt);
        monitor.poll_keyboard(Some(&keys), false, 2_000, &no_exempt);
        let delivered = monitor.dispatch();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].context, 7);

        monitor.set_context(7, true, false, &[b'Q' as i32]);
        keys[b'Q' as usize] = false;
        monitor.poll_keyboard(Some(&keys), false, 3_000, &no_exempt);
        keys[b'Q' as usize] = true;
        monitor.poll_keyboard(Some(&keys), false, 3_000, &no_exempt);
        assert!(monitor.dispatch().is_empty());
    }

    #[test]
    fn an_unchanged_registration_keeps_its_cooldown_even_if_extra_modifiers_differ() {
        let mut monitor = InterruptMonitor::new();
        monitor.set_handler(true);
        let mut first = bind("run", 4, true, InterruptMode::Pause);
        first.hotkey.allow_extra_modifiers = false;
        monitor.register(first.clone());
        monitor.notify(b'A' as i32, 5_000, false, &no_exempt);
        first.hotkey.allow_extra_modifiers = true;
        monitor.register(first);
        monitor.notify(b'A' as i32, 5_100, false, &no_exempt);
        assert!(monitor.dispatch().len() == 1);
        assert!(monitor.dispatch().is_empty());
    }

    #[test]
    fn hold_sync_leaves_keyboard_off_and_pause_toggles_before_stop() {
        let state = RunInterruptState {
            feature_id: "session".to_string(),
            profile_id: "owner".to_string(),
            context: 9,
            user_stop_requested: false,
            context_stopped: false,
            context_paused: false,
            running_mode: FeatureRunMode::Hold,
            repeat_session: true,
            hold_run_active: true,
            hold_repeat_generation: 8,
            disarm_persisted_trigger: false,
        };
        let mut feature = InterruptFeature {
            present: true,
            name: "owner feature".to_string(),
            mode: InterruptMode::Pause,
            run_mode: FeatureRunMode::Hold,
            hotkey: HotkeyBinding::key(0x51),
        };
        match sync_interrupt(&state, &feature) {
            SyncInterrupt::Subscribe(bind) => assert!(!bind.keyboard),
            SyncInterrupt::Unsubscribe => panic!("hold still subscribes"),
        }
        feature.run_mode = FeatureRunMode::Trigger;
        match sync_interrupt(&state, &feature) {
            SyncInterrupt::Subscribe(bind) => assert!(bind.keyboard),
            SyncInterrupt::Unsubscribe => panic!("trigger still subscribes"),
        }
        feature.present = false;
        assert_eq!(sync_interrupt(&state, &feature), SyncInterrupt::Unsubscribe);
        feature.present = true;
        feature.mode = InterruptMode::None;
        assert_eq!(sync_interrupt(&state, &feature), SyncInterrupt::Unsubscribe);

        feature.mode = InterruptMode::Pause;
        assert_eq!(
            apply_interrupt(&state, &feature, 3).outcome,
            InterruptOutcome::Ignored
        );
        let paused = apply_interrupt(&state, &feature, 9);
        assert_eq!(paused.outcome, InterruptOutcome::Paused);
        assert!(paused.state.context_paused);
        assert_eq!(paused.reported_name.as_deref(), Some("owner feature"));
        let resumed = apply_interrupt(&paused.state, &feature, 9);
        assert_eq!(resumed.outcome, InterruptOutcome::Resumed);
        assert!(!resumed.state.context_paused);

        feature.mode = InterruptMode::Stop;
        let mut stopping = resumed.state;
        stopping.running_mode = FeatureRunMode::Trigger;
        let stopped = apply_interrupt(&stopping, &feature, 9);
        assert_eq!(stopped.outcome, InterruptOutcome::Stopped);
        assert!(stopped.unsubscribe && stopped.stop_engine && stopped.disarm);
        assert!(stopped.state.user_stop_requested);
        assert!(stopped.state.context_stopped);
        assert!(!stopped.state.repeat_session);
        assert!(!stopped.state.hold_run_active);
        assert_eq!(stopped.state.hold_repeat_generation, 9);
        assert!(stopped.state.disarm_persisted_trigger);
        assert_eq!(
            apply_interrupt(&stopped.state, &feature, 9).outcome,
            InterruptOutcome::Ignored
        );
    }
}
