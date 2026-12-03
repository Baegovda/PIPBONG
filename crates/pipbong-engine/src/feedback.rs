//! Pointer-overlay hide budget from `hideFeedbackBatch`.
//!
//! One search shares 200 ms. A window this process no longer owns is skipped.
//! The clock is read again for each owned window, and a hide that returns false
//! or a deadline that is already spent rejects the capture.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackHideRequest {
    pub window: u64,
    pub token: u64,
}

pub fn hide_feedback_batch(
    windows: &[FeedbackHideRequest],
    mut clock: impl FnMut() -> u64,
    mut owned: impl FnMut(u64) -> bool,
    mut hide: impl FnMut(&FeedbackHideRequest, u32) -> bool,
) -> bool {
    let start = clock();
    for request in windows {
        if !owned(request.window) {
            continue;
        }
        let elapsed = clock().wrapping_sub(start);
        if elapsed >= 200 || !hide(request, (200 - elapsed) as u32) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn an_unowned_window_is_skipped_and_the_budget_is_shared() {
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
        let ready = hide_feedback_batch(
            &windows,
            || now.get(),
            |window| window != 99,
            |request, remaining| {
                waits.push(remaining);
                tokens.push(request.token);
                now.set(now.get() + 80);
                true
            },
        );
        assert!(ready);
        assert_eq!(waits, [200, 120]);
        assert_eq!(tokens, [2, 3]);
    }

    #[test]
    fn the_fourth_hide_is_past_the_deadline() {
        let now = Cell::new(1000u64);
        let mut waits = Vec::new();
        let windows = [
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
        let ready = hide_feedback_batch(
            &windows,
            || now.get(),
            |_| true,
            |_, remaining| {
                waits.push(remaining);
                now.set(now.get() + 80);
                true
            },
        );
        assert!(!ready);
        assert_eq!(waits, [200, 120, 40]);
    }

    #[test]
    fn a_failed_hide_rejects_the_capture() {
        let ready = hide_feedback_batch(
            &[FeedbackHideRequest {
                window: 11,
                token: 1,
            }],
            || 1000,
            |_| true,
            |_, _| false,
        );
        assert!(!ready);
    }
}
