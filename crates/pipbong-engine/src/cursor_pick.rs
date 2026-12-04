//! Countdown and hint placement for recording the cursor.
//!
//! The hook and the tooltip still live in the existing program. This step
//! only decides the wait, the hint corner, and which point is stored.

use crate::screen_pick::PixelBox;

const HINT_OFFSET_X: i32 = 18;
const HINT_OFFSET_Y: i32 = -6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorPickEvent {
    Tick,
    Escape,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorSample {
    pub screen: (i32, i32),
    pub client: Option<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordedPoint {
    pub accepted: bool,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorPickStep {
    Wait { seconds_left: i32 },
    Done(RecordedPoint),
}

/// A delay below one second becomes one second.
pub fn minimum_delay(seconds: i32) -> i32 {
    seconds.max(1)
}

/// Hint corner. An absent screen leaves the offset unclamped.
/// The screen rectangle uses inclusive right and bottom edges.
pub fn hint_near(cursor: (i32, i32), hint: (i32, i32), screen: Option<PixelBox>) -> (i32, i32) {
    let mut x = cursor.0.saturating_add(HINT_OFFSET_X);
    let mut y = cursor.1.saturating_add(HINT_OFFSET_Y);
    let Some(avail) = screen else {
        return (x, y);
    };
    let right = avail.x.saturating_add(avail.width).saturating_sub(1);
    let bottom = avail.y.saturating_add(avail.height).saturating_sub(1);
    if x.saturating_add(hint.0) > right {
        x = cursor
            .0
            .saturating_sub(hint.0)
            .saturating_sub(HINT_OFFSET_X);
    }
    if y.saturating_add(hint.1) > bottom {
        y = bottom.saturating_sub(hint.1);
    }
    (x.max(avail.x), y.max(avail.y))
}

fn record_point(use_client: bool, sample: Option<CursorSample>) -> RecordedPoint {
    let Some(sample) = sample else {
        return RecordedPoint {
            accepted: false,
            x: 0,
            y: 0,
        };
    };
    if use_client {
        if let Some((x, y)) = sample.client {
            return RecordedPoint {
                accepted: true,
                x,
                y,
            };
        }
    }
    RecordedPoint {
        accepted: true,
        x: sample.screen.0,
        y: sample.screen.1,
    }
}

/// One countdown tick, Escape, or an outside cancel.
/// A tick that reaches zero stores the supplied point.
pub fn cursor_pick_step(
    seconds_left: i32,
    event: CursorPickEvent,
    use_client: bool,
    sample: Option<CursorSample>,
) -> CursorPickStep {
    match event {
        CursorPickEvent::Escape | CursorPickEvent::Cancel => CursorPickStep::Done(RecordedPoint {
            accepted: false,
            x: 0,
            y: 0,
        }),
        CursorPickEvent::Tick => {
            let next = seconds_left.saturating_sub(1);
            if next <= 0 {
                CursorPickStep::Done(record_point(use_client, sample))
            } else {
                CursorPickStep::Wait { seconds_left: next }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> PixelBox {
        PixelBox {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        }
    }

    #[test]
    fn cursor_recording_waits_then_stores_the_client_point() {
        assert_eq!(minimum_delay(0), 1);
        assert_eq!(minimum_delay(-3), 1);
        assert_eq!(minimum_delay(3), 3);

        assert_eq!(
            cursor_pick_step(3, CursorPickEvent::Tick, true, None),
            CursorPickStep::Wait { seconds_left: 2 }
        );
        let sample = CursorSample {
            screen: (40, 50),
            client: Some((8, 9)),
        };
        assert_eq!(
            cursor_pick_step(1, CursorPickEvent::Tick, true, Some(sample)),
            CursorPickStep::Done(RecordedPoint {
                accepted: true,
                x: 8,
                y: 9,
            })
        );
        assert_eq!(
            cursor_pick_step(1, CursorPickEvent::Tick, false, Some(sample)),
            CursorPickStep::Done(RecordedPoint {
                accepted: true,
                x: 40,
                y: 50,
            })
        );
        assert_eq!(
            cursor_pick_step(
                1,
                CursorPickEvent::Tick,
                true,
                Some(CursorSample {
                    screen: (40, 50),
                    client: None,
                })
            ),
            CursorPickStep::Done(RecordedPoint {
                accepted: true,
                x: 40,
                y: 50,
            })
        );
        assert_eq!(
            cursor_pick_step(1, CursorPickEvent::Tick, true, None),
            CursorPickStep::Done(RecordedPoint {
                accepted: false,
                x: 0,
                y: 0,
            })
        );
        for event in [CursorPickEvent::Escape, CursorPickEvent::Cancel] {
            assert_eq!(
                cursor_pick_step(2, event, true, Some(sample)),
                CursorPickStep::Done(RecordedPoint {
                    accepted: false,
                    x: 0,
                    y: 0,
                })
            );
        }

        assert_eq!(hint_near((10, 20), (30, 10), None), (28, 14));
        assert_eq!(hint_near((90, 10), (40, 20), Some(screen())), (32, 4));
        assert_eq!(hint_near((10, 90), (20, 30), Some(screen())), (28, 69));
        assert_eq!(hint_near((0, 0), (10, 10), Some(screen())), (18, 0));
        assert_eq!(hint_near((0, 0), (200, 200), Some(screen())), (0, 0));
    }
}
