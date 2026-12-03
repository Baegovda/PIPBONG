//! Owner, frame, and capture-lease rules from `PointerFeedbackLayers` and
//! `FeedbackCaptureBarrier`.
//!
//! A pulse stays with the run that showed it. Moving that run retires only its
//! old frame. Copying pixels holds a lease, and publication waits until the
//! last lease is gone. Drawing the overlay is still C++.

use std::any::Any;
use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct PointerFeedbackOwner {
    pub profile: String,
    pub feature: String,
    pub lifetime: Option<Rc<dyn Any>>,
}

impl PointerFeedbackOwner {
    fn same(&self, other: &Self) -> bool {
        self.profile == other.profile
            && self.feature == other.feature
            && same_lifetime(&self.lifetime, &other.lifetime)
    }
}

fn same_lifetime(left: &Option<Rc<dyn Any>>, right: &Option<Rc<dyn Any>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => std::ptr::eq(
            left.as_ref() as *const dyn Any as *const (),
            right.as_ref() as *const dyn Any as *const (),
        ),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerFeedbackFrame {
    pub window: u64,
    pub process: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PointerFeedbackFrame {
    pub fn valid(self) -> bool {
        self.window != 0
            && self.process != 0
            && self.width > 0
            && self.height > 0
            && i64::from(self.x) + i64::from(self.width) <= i64::from(i32::MAX)
            && i64::from(self.y) + i64::from(self.height) <= i64::from(i32::MAX)
    }
}

pub fn owned_pointer_feedback_window(
    process: u64,
    current_process: u64,
    expected: u64,
    actual: u64,
    class_matches: bool,
) -> bool {
    process != 0
        && process == current_process
        && expected != 0
        && expected == actual
        && class_matches
}

pub fn pointer_feedback_binding_matches(
    binding_title: &str,
    binding_path: &str,
    title: &str,
    path: &str,
) -> bool {
    if binding_title.is_empty() || !title.contains(binding_title) {
        return false;
    }
    if binding_path.is_empty() {
        return true;
    }
    !path.is_empty() && clean_windows_path(binding_path) == clean_windows_path(path)
}

fn clean_windows_path(path: &str) -> String {
    let slash = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in slash.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
            continue;
        }
        parts.push(part);
    }
    parts.join("/").to_lowercase()
}

#[derive(Clone, Debug)]
pub struct PointerFeedbackLayer {
    pub owner: PointerFeedbackOwner,
    pub frame: PointerFeedbackFrame,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerFeedbackUpdate {
    pub token: u64,
    pub retired: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct PointerFeedbackLayers {
    next: u64,
    layers: BTreeMap<u64, PointerFeedbackLayer>,
}

impl PointerFeedbackLayers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(
        &mut self,
        owner: PointerFeedbackOwner,
        frame: PointerFeedbackFrame,
    ) -> PointerFeedbackUpdate {
        let mut result = PointerFeedbackUpdate {
            token: 0,
            retired: Vec::new(),
        };
        if !frame.valid() || self.next == u64::MAX {
            return result;
        }
        let previous = self
            .layers
            .iter()
            .find(|(_, layer)| layer.owner.same(&owner))
            .map(|(token, _)| *token);
        if let Some(token) = previous {
            if self
                .layers
                .get(&token)
                .map(|layer| layer.frame == frame)
                .unwrap_or(false)
            {
                result.token = token;
                return result;
            }
            result.retired.push(token);
            self.layers.remove(&token);
        }
        if self.layers.len() >= 16 {
            if let Some(oldest) = self.layers.keys().next().copied() {
                result.retired.push(oldest);
                self.layers.remove(&oldest);
            }
        }
        self.next += 1;
        result.token = self.next;
        self.layers
            .insert(result.token, PointerFeedbackLayer { owner, frame });
        result
    }

    pub fn retire(&mut self, token: u64) {
        self.layers.remove(&token);
    }

    pub fn find(&self, token: u64) -> Option<&PointerFeedbackLayer> {
        self.layers.get(&token)
    }

    pub fn len(&self) -> usize {
        self.layers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }
}

struct CaptureState {
    captures: Mutex<usize>,
}

/// A copy of the overlay pixels. Publication stays closed until the last lease drops.
pub struct FeedbackCaptureLease {
    state: Option<Arc<CaptureState>>,
}

impl Drop for FeedbackCaptureLease {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            let mut captures = state
                .captures
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            *captures = captures.saturating_sub(1);
        }
    }
}

#[derive(Clone)]
pub struct FeedbackCaptureBarrier {
    state: Arc<CaptureState>,
}

impl Default for FeedbackCaptureBarrier {
    fn default() -> Self {
        Self::new()
    }
}

impl FeedbackCaptureBarrier {
    pub fn new() -> Self {
        Self {
            state: Arc::new(CaptureState {
                captures: Mutex::new(0),
            }),
        }
    }

    pub fn publish(&self, publish: impl FnOnce()) -> bool {
        let captures = self
            .state
            .captures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *captures != 0 {
            return false;
        }
        publish();
        true
    }

    pub fn capture<T>(&self, snapshot: impl FnOnce() -> T) -> (FeedbackCaptureLease, T) {
        let mut captures = self
            .state
            .captures
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *captures += 1;
        let mut lease = FeedbackCaptureLease {
            state: Some(Arc::clone(&self.state)),
        };
        match panic::catch_unwind(AssertUnwindSafe(snapshot)) {
            Ok(value) => {
                drop(captures);
                (lease, value)
            }
            Err(payload) => {
                *captures -= 1;
                lease.state.take();
                drop(captures);
                panic::resume_unwind(payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hide_feedback_batch, FeedbackHideRequest};
    use std::cell::Cell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::thread;

    fn check(value: bool, what: &str) {
        if !value {
            panic!("Pointer feedback FAILED: {what}");
        }
    }

    fn frame(
        window: u64,
        process: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> PointerFeedbackFrame {
        PointerFeedbackFrame {
            window,
            process,
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn pointer_feedback_matches_scripted_ports() {
        check(
            owned_pointer_feedback_window(42, 42, 7, 7, true)
                && !owned_pointer_feedback_window(43, 42, 7, 7, true)
                && !owned_pointer_feedback_window(0, 42, 7, 7, true)
                && !owned_pointer_feedback_window(42, 42, 7, 8, true)
                && !owned_pointer_feedback_window(42, 42, 0, 0, true)
                && !owned_pointer_feedback_window(42, 42, 7, 7, false),
            "foreign/reused/invalid overlay HWND identity rejected before render/hide/destroy",
        );
        let mut layers = PointerFeedbackLayers::new();
        let first = Rc::new(1i32);
        let second = Rc::new(2i32);
        let weak = Rc::downgrade(&first);
        let mut owner_a = PointerFeedbackOwner {
            profile: "profile-A".to_string(),
            feature: "same".to_string(),
            lifetime: Some(Rc::clone(&first) as Rc<dyn Any>),
        };
        let owner_b = PointerFeedbackOwner {
            profile: "profile-B".to_string(),
            feature: "same".to_string(),
            lifetime: Some(second as Rc<dyn Any>),
        };
        let left = frame(11, 101, -1900, -1000, 1280, 720);
        let right = frame(22, 202, 100, 200, 1600, 900);
        let one = layers.observe(owner_a.clone(), left);
        let two = layers.observe(owner_b, right);
        check(
            one.token != 0
                && two.token != one.token
                && layers.len() == 2
                && layers.find(one.token).map(|layer| layer.frame) == Some(left)
                && layers.find(two.token).map(|layer| layer.frame) == Some(right)
                && layers.observe(owner_a.clone(), left).token == one.token,
            "negative-origin peer frames and stable owner identity",
        );
        let mut moved = left;
        moved.x += 90;
        moved.y += 80;
        let successor = layers.observe(owner_a.clone(), moved);
        check(
            successor.retired == vec![one.token]
                && layers.find(one.token).is_none()
                && layers.find(two.token).is_some()
                && layers.find(successor.token).map(|layer| layer.frame) == Some(moved),
            "moving one owner retires only its old frame",
        );
        let replacement = PointerFeedbackOwner {
            profile: "profile-A".to_string(),
            feature: "same".to_string(),
            lifetime: Some(Rc::new(3i32)),
        };
        let fresh = layers.observe(replacement, moved);
        check(
            fresh.token != successor.token && layers.find(successor.token).is_some(),
            "new context with same profile/feature/frame gets its own layer",
        );
        let mut invalid = moved;
        invalid.process = 0;
        let count = layers.len();
        check(
            layers.observe(owner_a.clone(), invalid).token == 0 && layers.len() == count,
            "invalid frame cannot retire valid peers",
        );
        owner_a.lifetime = None;
        drop(first);
        check(
            weak.upgrade().is_some(),
            "visible old run retains owner lease against address reuse",
        );
        layers.retire(successor.token);
        check(
            weak.upgrade().is_none(),
            "retired layer releases context lease",
        );
        for index in 0..20 {
            layers.observe(
                PointerFeedbackOwner {
                    profile: index.to_string(),
                    feature: "feature".to_string(),
                    lifetime: None,
                },
                right,
            );
        }
        check(
            layers.len() == 16 && layers.find(two.token).is_none(),
            "bounded layer count evicts oldest token",
        );
        check(
            pointer_feedback_binding_matches(
                "Game",
                "C:\\APP\\game.exe",
                "My Game Window",
                "c:/app/game.exe",
            ) && !pointer_feedback_binding_matches(
                "Game",
                "C:\\APP\\game.exe",
                "Other",
                "c:/app/game.exe",
            ) && !pointer_feedback_binding_matches(
                "Game",
                "C:\\APP\\game.exe",
                "Game",
                "c:/other/game.exe",
            ) && !pointer_feedback_binding_matches("Game", "C:\\APP\\game.exe", "Game", "")
                && !pointer_feedback_binding_matches("", "", "Game", ""),
            "title/process constraints reject stale/foreign/unreadable targets",
        );

        let barrier = FeedbackCaptureBarrier::new();
        let published = Cell::new(0);
        {
            let (lease, value) = barrier.capture(|| vec![1, 2]);
            check(
                value.len() == 2 && !barrier.publish(|| published.set(published.get() + 1)),
                "capture registration blocks later publication",
            );
            {
                let _other = barrier.capture(|| 3);
                let worker = thread::spawn({
                    let barrier = barrier.clone();
                    move || barrier.publish(|| {})
                });
                check(
                    !worker.join().unwrap(),
                    "concurrent capture blocks worker publication without waiting on GUI",
                );
            }
            check(
                !barrier.publish(|| published.set(published.get() + 1)),
                "one remaining capture lease still blocks",
            );
            drop(lease);
        }
        check(
            barrier.publish(|| published.set(published.get() + 1)) && published.get() == 1,
            "last capture release permits publication",
        );
        let thrown = catch_unwind(AssertUnwindSafe(|| {
            barrier.capture(|| -> i32 { panic!("snapshot") });
        }));
        check(
            thrown.is_err() && barrier.publish(|| {}),
            "throwing snapshot releases capture registration",
        );
        {
            let (lease, _) = barrier.capture(|| 0);
            thread::spawn(move || drop(lease)).join().unwrap();
            check(
                barrier.publish(|| {}),
                "capture lease may retire on another thread",
            );
        }

        let now = Cell::new(1000u64);
        let mut waits = Vec::new();
        let mut tokens = Vec::new();
        let windows = [
            FeedbackHideRequest {
                window: 99,
                token: 1,
            },
            FeedbackHideRequest {
                window: 11,
                token: 2,
            },
            FeedbackHideRequest {
                window: 22,
                token: 3,
            },
        ];
        check(
            hide_feedback_batch(
                &windows,
                || now.get(),
                |window| window != 99,
                |request, remaining| {
                    waits.push(remaining);
                    tokens.push(request.token);
                    now.set(now.get() + 80);
                    true
                },
            ) && waits == [200, 120]
                && tokens == [2, 3],
            "retired HWND skipped; batch shares one timeout budget and owned tokens",
        );
        waits.clear();
        now.set(1000);
        let four = [
            FeedbackHideRequest {
                window: 11,
                token: 1,
            },
            FeedbackHideRequest {
                window: 22,
                token: 2,
            },
            FeedbackHideRequest {
                window: 33,
                token: 3,
            },
            FeedbackHideRequest {
                window: 44,
                token: 4,
            },
        ];
        check(
            !hide_feedback_batch(
                &four,
                || now.get(),
                |_| true,
                |_, remaining| {
                    waits.push(remaining);
                    now.set(now.get() + 80);
                    true
                },
            ) && waits == [200, 120, 40],
            "deadline exhausted before fourth hide",
        );
        now.set(1000);
        check(
            !hide_feedback_batch(
                &[FeedbackHideRequest {
                    window: 11,
                    token: 1,
                }],
                || now.get(),
                |_| true,
                |_, _| false,
            ),
            "failed hide rejects capture readiness",
        );
    }
}
