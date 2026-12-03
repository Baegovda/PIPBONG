//! Repeat continuation and the delay copied for a worker.
//! The worker reads this snapshot. It does not read a feature, a window, or the session map.
//! A real repeat timer and workflow engine stay in C++.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

use pipbong_model::Feature;
use pipbong_policy::{
    should_continue_session, FeatureRunMode, HotkeyBinding, SessionRunPolicyInput,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RepeatOptions {
    pub failure_limit: i32,
    pub fixed_delay_ms: i32,
    pub random_delay: bool,
    pub minimum_delay_ms: i32,
    pub maximum_delay_ms: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct RepeatConfig {
    pub policy: SessionRunPolicyInput,
    pub initial_failures: i32,
    pub options: RepeatOptions,
}

impl Default for RepeatConfig {
    fn default() -> Self {
        Self {
            policy: SessionRunPolicyInput::default(),
            initial_failures: 0,
            options: RepeatOptions::default(),
        }
    }
}

/// Remaining successes and the stop bit from `ExecutionContext`.
pub struct RepeatBudget {
    remaining: AtomicI32,
    stop: AtomicBool,
}

impl RepeatBudget {
    pub fn new(remaining: i32) -> Self {
        Self {
            remaining: AtomicI32::new(remaining),
            stop: AtomicBool::new(false),
        }
    }

    pub fn remaining(&self) -> i32 {
        self.remaining.load(Ordering::Relaxed)
    }

    pub fn set_remaining(&self, count: i32) {
        self.remaining.store(count, Ordering::Relaxed);
    }

    pub fn decrement_after_success(&self) {
        self.remaining.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn reset_stop(&self) {
        self.stop.store(false, Ordering::Relaxed);
    }
}

/// Copies share one latch. A worker never sees the hook's container.
#[derive(Clone, Debug)]
pub struct SharedHoldLatch {
    value: Arc<AtomicBool>,
}

impl SharedHoldLatch {
    pub fn new(value: bool) -> Self {
        Self {
            value: Arc::new(AtomicBool::new(value)),
        }
    }

    pub fn get(&self) -> bool {
        self.value.load(Ordering::Relaxed)
    }

    pub fn set(&self, value: bool) {
        self.value.store(value, Ordering::Relaxed);
    }

    pub fn state(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.value)
    }
}

/// Latch and registration copied for a worker. The host supplies the physical reading.
#[derive(Clone, Debug)]
pub struct HoldStateSnapshot {
    pub binding: HotkeyBinding,
    pub allow_extra_modifiers: bool,
    latched: Option<Arc<AtomicBool>>,
    registered: Option<Arc<AtomicBool>>,
}

impl HoldStateSnapshot {
    pub fn new(
        binding: HotkeyBinding,
        allow_extra_modifiers: bool,
        latched: Arc<AtomicBool>,
        registered: Arc<AtomicBool>,
    ) -> Self {
        Self {
            binding,
            allow_extra_modifiers,
            latched: Some(latched),
            registered: Some(registered),
        }
    }

    pub fn active_with(&self, physical_query: impl FnOnce() -> bool) -> bool {
        self.active(Some(physical_query))
    }

    fn active(&self, physical_query: Option<impl FnOnce() -> bool>) -> bool {
        let Some(registered) = &self.registered else {
            return false;
        };
        if !registered.load(Ordering::Relaxed) {
            return false;
        }
        let physical = physical_query.map(|query| query()).unwrap_or(false);
        let _ = self.allow_extra_modifiers;
        let _ = &self.binding;
        physical
            || self
                .latched
                .as_ref()
                .map(|latched| latched.load(Ordering::Relaxed))
                .unwrap_or(false)
    }
}

pub struct WorkerRepeatController {
    policy: SessionRunPolicyInput,
    options: Mutex<Arc<RepeatOptions>>,
    context: Weak<RepeatBudget>,
    hold_reader: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    foreground_allowed: AtomicBool,
    failures: AtomicI32,
}

impl WorkerRepeatController {
    pub fn new(
        config: RepeatConfig,
        context: Weak<RepeatBudget>,
        hold_reader: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    ) -> Self {
        Self {
            policy: config.policy,
            options: Mutex::new(Arc::new(config.options)),
            context,
            hold_reader,
            foreground_allowed: AtomicBool::new(true),
            failures: AtomicI32::new(config.initial_failures),
        }
    }

    pub fn should_continue(&self, success: bool, detection_failed: bool) -> bool {
        let Some(context) = self.context.upgrade() else {
            return false;
        };
        if context.should_stop() {
            return false;
        }
        let mode = self.policy.running_mode;
        let options = self.options_snapshot();
        if options.failure_limit > 0
            && (mode == FeatureRunMode::RepeatInfinite || mode == FeatureRunMode::Hold)
        {
            if success {
                self.failures.store(0, Ordering::Relaxed);
            } else if !detection_failed {
                return false;
            } else if self.failures.fetch_add(1, Ordering::Relaxed) + 1 >= options.failure_limit {
                return false;
            }
        }
        if mode == FeatureRunMode::RepeatCount {
            if !success {
                return false;
            }
            if self.policy.repeat_session {
                context.decrement_after_success();
            }
        }
        if !self.foreground_allowed.load(Ordering::Relaxed) {
            return false;
        }
        let mut policy = self.policy;
        policy.repeat_remaining = context.remaining();
        let hold_active = mode != FeatureRunMode::Hold
            || self
                .hold_reader
                .as_ref()
                .map(|reader| reader())
                .unwrap_or(false);
        should_continue_session(&policy, hold_active)
    }

    pub fn delay_ms(&self) -> i32 {
        let options = self.options_snapshot();
        let low = options.minimum_delay_ms.min(options.maximum_delay_ms);
        let high = options.minimum_delay_ms.max(options.maximum_delay_ms);
        if !options.random_delay || (low <= 0 && high <= 0) {
            return options.fixed_delay_ms.max(0);
        }
        let sampled = sample_inclusive(low, high);
        if sampled < 0 {
            0
        } else {
            sampled
        }
    }

    pub fn options_from_feature(feature: &Feature) -> RepeatOptions {
        RepeatOptions {
            failure_limit: narrow(feature.infinite_exit_after_consecutive_misses()),
            fixed_delay_ms: narrow(feature.loop_interval_ms()),
            random_delay: feature.loop_interval_random_range(),
            minimum_delay_ms: narrow(feature.loop_interval_min_ms()),
            maximum_delay_ms: narrow(feature.loop_interval_max_ms()),
        }
    }

    pub fn update_options(&self, options: RepeatOptions) {
        let mut slot = self
            .options
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = slot.as_ref();
        if before.failure_limit == options.failure_limit
            && before.fixed_delay_ms == options.fixed_delay_ms
            && before.random_delay == options.random_delay
            && before.minimum_delay_ms == options.minimum_delay_ms
            && before.maximum_delay_ms == options.maximum_delay_ms
        {
            return;
        }
        *slot = Arc::new(options);
    }

    pub fn set_foreground_allowed(&self, allowed: bool) {
        self.foreground_allowed.store(allowed, Ordering::Relaxed);
    }

    pub fn consecutive_failures(&self) -> i32 {
        self.failures.load(Ordering::Relaxed)
    }

    fn options_snapshot(&self) -> Arc<RepeatOptions> {
        Arc::clone(
            &self
                .options
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
}

fn narrow(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value > 0 { i32::MAX } else { i32::MIN })
}

fn next_u64() -> u64 {
    thread_local! {
        static STATE: Cell<u64> = const { Cell::new(0x9E37_79B9_7F4A_7C15) };
    }
    STATE.with(|state| {
        let mut bits = state.get();
        bits ^= bits << 13;
        bits ^= bits >> 7;
        bits ^= bits << 17;
        if bits == 0 {
            bits = 0x9E37_79B9_7F4A_7C15;
        }
        state.set(bits);
        bits
    })
}

fn sample_inclusive(low: i32, high: i32) -> i32 {
    if high <= low {
        return low;
    }
    let count = u64::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(1);
    if count <= 1 {
        return low;
    }
    let zone = u64::MAX - (u64::MAX % count);
    loop {
        let value = next_u64();
        if value < zone {
            return i32::try_from(i64::from(low) + i64::try_from(value % count).unwrap_or(0))
                .unwrap_or(low);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn fail(label: &str) -> bool {
        panic!("Worker repeat check failed: {label}");
    }

    fn expect(value: bool, label: &str) -> bool {
        if !value {
            fail(label);
        }
        true
    }

    #[test]
    fn worker_repeat_matches_scripted_probe() {
        let context = Arc::new(RepeatBudget::new(4));
        let mut config = RepeatConfig {
            policy: SessionRunPolicyInput {
                repeat_session: true,
                running_mode: FeatureRunMode::RepeatCount,
                ..SessionRunPolicyInput::default()
            },
            ..RepeatConfig::default()
        };
        let count = WorkerRepeatController::new(config, Arc::downgrade(&context), None);
        if !expect(
            count.should_continue(true, false)
                && count.should_continue(true, false)
                && count.should_continue(true, false)
                && !count.should_continue(true, false)
                && context.remaining() == 0,
            "finite repeat count stops exactly at zero",
        ) {
            return;
        }
        context.set_remaining(4);
        if !expect(
            !count.should_continue(false, false) && context.remaining() == 4,
            "failed finite iteration does not consume a success count",
        ) {
            return;
        }

        config.policy.running_mode = FeatureRunMode::RepeatInfinite;
        config.options.failure_limit = 3;
        config.options.random_delay = true;
        config.options.minimum_delay_ms = 9;
        config.options.maximum_delay_ms = 4;
        let infinite = WorkerRepeatController::new(config, Arc::downgrade(&context), None);
        if !expect(
            infinite.should_continue(false, true)
                && infinite.consecutive_failures() == 1
                && infinite.should_continue(true, false)
                && infinite.consecutive_failures() == 0
                && infinite.should_continue(false, true)
                && infinite.should_continue(false, true)
                && !infinite.should_continue(false, true)
                && infinite.consecutive_failures() == 3,
            "consecutive detection failure limit and reset",
        ) {
            return;
        }
        for _ in 0..100 {
            let delay = infinite.delay_ms();
            if delay < 4 || delay > 9 {
                panic!("Unexpected captured delay: {delay} (expected 4..9)");
            }
            if !expect(
                delay >= 4 && delay <= 9,
                "random delay uses captured normalized bounds",
            ) {
                return;
            }
        }

        config.options.minimum_delay_ms = 0;
        config.options.maximum_delay_ms = 0;
        config.options.fixed_delay_ms = 17;
        let fallback = WorkerRepeatController::new(config, Arc::downgrade(&context), None);
        config.options.fixed_delay_ms = 999;
        if !expect(
            fallback.delay_ms() == 17,
            "immutable configuration and unset-random fallback",
        ) {
            return;
        }
        let mut updated = RepeatOptions::default();
        updated.fixed_delay_ms = 23;
        fallback.update_options(updated);
        if !expect(
            fallback.delay_ms() == 23,
            "GUI-published option change replaces complete worker snapshot",
        ) {
            return;
        }

        let latch = SharedHoldLatch::new(true);
        let registered = Arc::new(AtomicBool::new(true));
        let snapshot = HoldStateSnapshot::new(
            HotkeyBinding::key(0),
            false,
            latch.state(),
            Arc::clone(&registered),
        );
        if !expect(
            snapshot.active_with(|| false),
            "latched hold survives synthetic physical-up gap",
        ) {
            return;
        }
        latch.set(false);
        if !expect(
            snapshot.active_with(|| true) && !snapshot.active_with(|| false),
            "physical hold and release",
        ) {
            return;
        }
        registered.store(false, Ordering::Relaxed);
        if !expect(
            !snapshot.active_with(|| true),
            "unregistered binding cannot remain active",
        ) {
            return;
        }
        registered.store(true, Ordering::Relaxed);
        latch.set(true);

        config.policy.running_mode = FeatureRunMode::Hold;
        config.policy.hold_run_active = true;
        config.options.failure_limit = 0;
        let snapshot_for_hold = snapshot.clone();
        let hold = WorkerRepeatController::new(
            config,
            Arc::downgrade(&context),
            Some(Arc::new(move || snapshot_for_hold.active_with(|| false))),
        );
        if !expect(
            hold.should_continue(true, false),
            "hold policy uses lifetime-safe latch snapshot",
        ) {
            return;
        }
        hold.set_foreground_allowed(false);
        if !expect(
            !hold.should_continue(true, false),
            "atomic GUI gate stops worker continuation",
        ) {
            return;
        }
        hold.set_foreground_allowed(true);
        context.request_stop();
        if !expect(
            !hold.should_continue(true, false),
            "stop wins over active hold and foreground",
        ) {
            return;
        }
        context.reset_stop();

        let reader_snapshot = snapshot.clone();
        let reader = thread::spawn(move || {
            for _ in 0..10_000 {
                let _ = reader_snapshot.active_with(|| false);
            }
        });
        for index in 0..10_000 {
            latch.set(index % 2 != 0);
        }
        reader.join().unwrap();

        let mut feature = Feature::new("repeat");
        feature.set_infinite_exit_after_consecutive_misses(3);
        feature.set_loop_interval_ms(15);
        feature.set_loop_interval_random_range(true);
        feature.set_loop_interval_min_ms(10);
        feature.set_loop_interval_max_ms(20);
        let copied = WorkerRepeatController::options_from_feature(&feature);
        expect(
            copied.failure_limit == 3
                && copied.fixed_delay_ms == 15
                && copied.random_delay
                && copied.minimum_delay_ms == 10
                && copied.maximum_delay_ms == 20,
            "feature timing is copied as a complete worker snapshot",
        );
    }
}
