use std::collections::{HashMap, HashSet};

use crate::platform::{ClickCommand, KeyCommand, TextUnit};

pub const MAX_NESTING_DEPTH: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressKind {
    ImageFindMiss,
    ImageFindSuccess,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    Started {
        index: i64,
        summary: String,
    },
    Finished {
        index: i64,
        success: bool,
        message: String,
        duration_ms: i64,
        match_duration_ms: i64,
        poll_attempts: i64,
    },
    Progress {
        index: i64,
        kind: ProgressKind,
    },
    Attempt {
        index: i64,
        attempt: i64,
        threshold: f64,
        confidence: f64,
        matched: bool,
    },
    Match {
        index: i64,
        threshold: f64,
        confidence: f64,
        matched: bool,
        point: Option<(i64, i64)>,
    },
    FailureHandling {
        index: i64,
        return_count: i64,
        retry_count: i64,
    },
    ReturnToPrevious {
        source: i64,
        target: i64,
    },
    Pointer {
        x: i64,
        y: i64,
    },
    Log(String),
}

#[derive(Debug, Clone)]
pub struct RunContext {
    pub stop: bool,
    pub paused: bool,
    pub nesting_depth: i64,
    pub detection_failed: bool,
    pub has_last_match: bool,
    pub last_match: (i64, i64),
    pub last_match_confidence: f64,
    pub last_match_threshold: f64,
    pub has_screen_point: bool,
    pub screen_point: (i64, i64),
    pub has_attempt: bool,
    pub has_attempt_point: bool,
    pub attempt_point: (i64, i64),
    pub attempt_confidence: f64,
    pub attempt_threshold: f64,
    pub max_miss_attempts: i64,
    pub poll_attempt: i64,
    pub trigger_monitor_block: i64,
    pub active_block: i64,
    pub pointer_visual: bool,
    pub has_target_window: bool,
    pub events: Vec<RunEvent>,
    pub keys: Vec<KeyCommand>,
    pub clicks: Vec<ClickCommand>,
    pub text_units: Vec<TextUnit>,
    defer_retry: HashSet<i64>,
    return_counts: HashMap<i64, i64>,
    retry_counts: HashMap<i64, i64>,
}

impl Default for RunContext {
    fn default() -> Self {
        Self {
            stop: false,
            paused: false,
            nesting_depth: 0,
            detection_failed: false,
            has_last_match: false,
            last_match: (0, 0),
            last_match_confidence: 0.0,
            last_match_threshold: 0.0,
            has_screen_point: false,
            screen_point: (0, 0),
            has_attempt: false,
            has_attempt_point: false,
            attempt_point: (0, 0),
            attempt_confidence: 0.0,
            attempt_threshold: 0.0,
            max_miss_attempts: 0,
            poll_attempt: 0,
            trigger_monitor_block: -1,
            active_block: -1,
            pointer_visual: false,
            has_target_window: false,
            events: Vec::new(),
            keys: Vec::new(),
            clicks: Vec::new(),
            text_units: Vec::new(),
            defer_retry: HashSet::new(),
            return_counts: HashMap::new(),
            retry_counts: HashMap::new(),
        }
    }
}

impl RunContext {
    pub fn log(&mut self, message: impl Into<String>) {
        self.events.push(RunEvent::Log(message.into()));
    }

    pub fn enter_nesting(&mut self) -> bool {
        if self.nesting_depth >= MAX_NESTING_DEPTH {
            return false;
        }
        self.nesting_depth += 1;
        true
    }

    pub fn leave_nesting(&mut self) {
        if self.nesting_depth > 0 {
            self.nesting_depth -= 1;
        }
    }

    pub fn mark_detection_failure(&mut self) {
        self.detection_failed = true;
    }

    pub fn clear_detection_failed(&mut self) {
        self.detection_failed = false;
    }

    pub fn defer_retry_used(&self, index: i64) -> bool {
        self.defer_retry.contains(&index)
    }

    pub fn mark_defer_retry(&mut self, index: i64) {
        self.defer_retry.insert(index);
    }

    pub fn clear_defer_retry(&mut self, index: i64) {
        self.defer_retry.remove(&index);
    }

    pub fn increment_return_count(&mut self, index: i64) -> i64 {
        let count = self.return_counts.entry(index).or_insert(0);
        *count += 1;
        *count
    }

    pub fn increment_retry_count(&mut self, index: i64) -> i64 {
        let count = self.retry_counts.entry(index).or_insert(0);
        *count += 1;
        *count
    }

    pub fn return_count(&self, index: i64) -> i64 {
        self.return_counts.get(&index).copied().unwrap_or(0)
    }

    pub fn retry_count(&self, index: i64) -> i64 {
        self.retry_counts.get(&index).copied().unwrap_or(0)
    }

    pub fn record_text_unit(&mut self, unit: TextUnit) {
        self.text_units.push(unit);
    }

    pub fn record_key(&mut self, command: KeyCommand) {
        self.keys.push(command);
    }

    pub fn record_click(&mut self, command: ClickCommand) {
        self.clicks.push(command);
    }
}
