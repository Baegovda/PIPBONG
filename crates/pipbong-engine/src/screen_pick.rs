//! Screen-region pick geometry from `ScreenRegionOverlay` and confirm-dialog
//! placement from `positionDialogNearGlobalPoint`.
//!
//! Rectangles use Qt's inclusive corners: the right edge is `x + width - 1`.
//! A drag from one point to another includes both pixels. A box smaller than
//! 2×2 is cancelled. The confirm dialog is not a window handle.

/// One Qt rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelBox {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PixelBox {
    fn right(self) -> i32 {
        self.x + self.width - 1
    }

    fn bottom(self) -> i32 {
        self.y + self.height - 1
    }
}

/// Inclusive drag box. Both endpoints are inside the result.
pub fn normalize_drag(start: (i32, i32), end: (i32, i32)) -> PixelBox {
    let left = start.0.min(end.0);
    let top = start.1.min(end.1);
    let right = start.0.max(end.0);
    let bottom = start.1.max(end.1);
    PixelBox {
        x: left,
        y: top,
        width: right - left + 1,
        height: bottom - top + 1,
    }
}

/// Keep a point inside the overlay, including the right and bottom edges.
/// An empty overlay returns the point unchanged.
pub fn clamp_to_overlay(point: (i32, i32), bounds: PixelBox) -> (i32, i32) {
    if bounds.width < 1 || bounds.height < 1 {
        return point;
    }
    (
        point.0.clamp(bounds.x, bounds.right()),
        point.1.clamp(bounds.y, bounds.bottom()),
    )
}

/// Drag box in overlay-client pixels.
pub fn selection_client(start: (i32, i32), end: (i32, i32), bounds: PixelBox) -> PixelBox {
    let selection = normalize_drag(start, end);
    PixelBox {
        x: selection.x - bounds.x,
        y: selection.y - bounds.y,
        width: selection.width,
        height: selection.height,
    }
}

/// `None` when the drag is smaller than 2×2, which cancels the pick.
pub fn accepted_selection(start: (i32, i32), end: (i32, i32)) -> Option<PixelBox> {
    let selection = normalize_drag(start, end);
    if selection.width < 2 || selection.height < 2 {
        None
    } else {
        Some(selection)
    }
}

/// Clip a physical search box onto the target window's client area.
/// No overlap is an empty box at the origin.
pub fn roi_on_target(roi: PixelBox, target: PixelBox) -> PixelBox {
    let moved = PixelBox {
        x: roi.x - target.x,
        y: roi.y - target.y,
        width: roi.width,
        height: roi.height,
    };
    let client = PixelBox {
        x: 0,
        y: 0,
        width: target.width,
        height: target.height,
    };
    intersect(moved, client).unwrap_or(PixelBox {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    })
}

/// Top-left of a confirm dialog near the cursor.
/// `None` when no screen is known. The dialog flips before its far edge
/// passes the screen's inclusive edge, then stays inside that screen.
pub fn dialog_near(
    anchor: (i32, i32),
    size: (i32, i32),
    screen: Option<PixelBox>,
    offset: i32,
) -> Option<(i32, i32)> {
    let avail = screen?;
    let mut x = anchor.0 + offset;
    let mut y = anchor.1 + offset;
    if x + size.0 > avail.right() {
        x = anchor.0 - size.0 - offset;
    }
    if y + size.1 > avail.bottom() {
        y = anchor.1 - size.1 - offset;
    }
    let max_x = avail.x.max(avail.right() - size.0 + 1);
    let max_y = avail.y.max(avail.bottom() - size.1 + 1);
    Some((x.clamp(avail.x, max_x), y.clamp(avail.y, max_y)))
}

fn intersect(left: PixelBox, right: PixelBox) -> Option<PixelBox> {
    if left.width <= 0 || left.height <= 0 || right.width <= 0 || right.height <= 0 {
        return None;
    }
    let x = left.x.max(right.x);
    let y = left.y.max(right.y);
    let far_x = left.right().min(right.right());
    let far_y = left.bottom().min(right.bottom());
    if far_x < x || far_y < y {
        return None;
    }
    Some(PixelBox {
        x,
        y,
        width: far_x - x + 1,
        height: far_y - y + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        accepted_selection, clamp_to_overlay, dialog_near, normalize_drag, roi_on_target,
        selection_client, PixelBox,
    };

    #[test]
    fn screen_drag_and_confirm_dialog_follow_the_cursor() {
        let bounds = PixelBox {
            x: 100,
            y: 40,
            width: 200,
            height: 100,
        };
        let drag = normalize_drag((110, 50), (101, 42));
        assert_eq!(
            drag,
            PixelBox {
                x: 101,
                y: 42,
                width: 10,
                height: 9
            }
        );
        assert_eq!(accepted_selection((4, 4), (4, 4)), None);
        assert_eq!(accepted_selection((4, 4), (5, 4)), None);
        assert_eq!(
            accepted_selection((4, 4), (5, 5)),
            Some(PixelBox {
                x: 4,
                y: 4,
                width: 2,
                height: 2
            })
        );
        assert_eq!(clamp_to_overlay((90, 200), bounds), (100, 139));
        assert_eq!(clamp_to_overlay((150, 80), bounds), (150, 80));
        assert_eq!(
            selection_client((110, 50), (101, 42), bounds),
            PixelBox {
                x: 1,
                y: 2,
                width: 10,
                height: 9
            }
        );

        let target = PixelBox {
            x: 100,
            y: 50,
            width: 200,
            height: 100,
        };
        assert_eq!(
            roi_on_target(
                PixelBox {
                    x: 90,
                    y: 40,
                    width: 30,
                    height: 30
                },
                target
            ),
            PixelBox {
                x: 0,
                y: 0,
                width: 20,
                height: 20
            }
        );
        assert_eq!(
            roi_on_target(
                PixelBox {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10
                },
                target
            ),
            PixelBox {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            }
        );

        let screen = PixelBox {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        assert_eq!(dialog_near((90, 90), (40, 30), None, 16), None);
        // 106+40 passes the inclusive right edge 99, so the dialog flips left.
        assert_eq!(
            dialog_near((90, 90), (40, 30), Some(screen), 16),
            Some((34, 44))
        );
        // A dialog larger than the screen stays on the screen origin.
        assert_eq!(
            dialog_near((0, 0), (200, 200), Some(screen), 16),
            Some((0, 0))
        );
        // Ending exactly on the inclusive edge still flips, matching Qt.
        assert_eq!(
            dialog_near((90, 10), (10, 10), Some(screen), 0),
            Some((80, 10))
        );
    }
}
