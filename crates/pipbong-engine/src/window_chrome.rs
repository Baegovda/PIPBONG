//! Physical window-edge hit testing and native message routing.
//!
//! A resize edge uses half-open screen bounds. A caption uses the fractional
//! client point after that edge misses. Drawing the frame and the title bar
//! stay in C++.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const HTLEFT: i64 = 10;
pub const HTRIGHT: i64 = 11;
pub const HTTOP: i64 = 12;
pub const HTTOPLEFT: i64 = 13;
pub const HTTOPRIGHT: i64 = 14;
pub const HTBOTTOM: i64 = 15;
pub const HTBOTTOMLEFT: i64 = 16;
pub const HTBOTTOMRIGHT: i64 = 17;
pub const HTCAPTION: i64 = 2;
const WM_NCHITTEST: u32 = 0x0084;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeHit {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Caption,
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeBounds {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeState {
    pub maximized: bool,
    pub width: bool,
    pub height: bool,
    pub border: i32,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            maximized: false,
            width: true,
            height: true,
            border: 10,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeMessage {
    pub hwnd: u64,
    pub message: u32,
    pub lparam: isize,
}

#[derive(Clone)]
pub struct ChromePorts {
    pub handle: Rc<dyn Fn() -> u64>,
    pub rectangle: Rc<dyn Fn(u64) -> Option<ChromeBounds>>,
    pub frame: Option<Rc<dyn Fn(u64)>>,
    pub round: Option<Rc<dyn Fn(u64)>>,
    pub client_point: Option<Rc<dyn Fn(u64, i32, i32) -> Option<(i32, i32)>>>,
    pub ratio: Rc<dyn Fn() -> f64>,
    pub caption: Option<Rc<dyn Fn(f64, f64) -> bool>>,
}

pub struct WindowChrome {
    alive: Rc<Cell<bool>>,
    state: ChromeState,
    ports: RefCell<ChromePorts>,
}

pub fn contains(bounds: &ChromeBounds, x: i32, y: i32) -> bool {
    let (x, y) = (x as i64, y as i64);
    bounds.left < bounds.right
        && bounds.top < bounds.bottom
        && x >= bounds.left
        && x < bounds.right
        && y >= bounds.top
        && y < bounds.bottom
}

pub fn resize_hit(bounds: &ChromeBounds, x: i32, y: i32, state: &ChromeState) -> Option<ChromeHit> {
    if state.maximized || state.border <= 0 || !contains(bounds, x, y) {
        return None;
    }
    let (x, y, border) = (x as i64, y as i64, state.border as i64);
    let left = x - bounds.left < border;
    let right = bounds.right - x <= border;
    let top = y - bounds.top < border;
    let bottom = bounds.bottom - y <= border;
    if state.width && state.height {
        if top && left {
            return Some(ChromeHit::TopLeft);
        }
        if top && right {
            return Some(ChromeHit::TopRight);
        }
        if bottom && left {
            return Some(ChromeHit::BottomLeft);
        }
        if bottom && right {
            return Some(ChromeHit::BottomRight);
        }
    }
    if state.width {
        if left {
            return Some(ChromeHit::Left);
        }
        if right {
            return Some(ChromeHit::Right);
        }
    }
    if state.height {
        if top {
            return Some(ChromeHit::Top);
        }
        if bottom {
            return Some(ChromeHit::Bottom);
        }
    }
    None
}

pub fn logical_client_point(x: i32, y: i32, ratio: f64) -> Option<(f64, f64)> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let point = (x as f64 / ratio, y as f64 / ratio);
    let limit = i32::MAX as f64;
    if !point.0.is_finite()
        || !point.1.is_finite()
        || point.0.abs() > limit
        || point.1.abs() > limit
    {
        return None;
    }
    Some(point)
}

pub fn hit_code(hit: ChromeHit) -> i64 {
    match hit {
        ChromeHit::Left => HTLEFT,
        ChromeHit::Right => HTRIGHT,
        ChromeHit::Top => HTTOP,
        ChromeHit::Bottom => HTBOTTOM,
        ChromeHit::TopLeft => HTTOPLEFT,
        ChromeHit::TopRight => HTTOPRIGHT,
        ChromeHit::BottomLeft => HTBOTTOMLEFT,
        ChromeHit::BottomRight => HTBOTTOMRIGHT,
        ChromeHit::Caption => HTCAPTION,
    }
}

fn split_lparam(lparam: isize) -> (i32, i32) {
    let value = lparam as u32;
    let x = (value & 0xffff) as u16 as i16 as i32;
    let y = ((value >> 16) & 0xffff) as u16 as i16 as i32;
    (x, y)
}

impl WindowChrome {
    pub fn new(ports: ChromePorts) -> Self {
        Self {
            alive: Rc::new(Cell::new(true)),
            state: ChromeState::default(),
            ports: RefCell::new(ports),
        }
    }

    pub fn alive_flag(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.alive)
    }

    pub fn set_ports(&self, ports: ChromePorts) {
        *self.ports.borrow_mut() = ports;
    }

    pub fn shown(&self) {
        let ports = self.ports.borrow().clone();
        if !self.alive.get() {
            return;
        }
        let handle = (ports.handle)();
        if !self.alive.get() || handle == 0 {
            return;
        }
        if let Some(frame) = &ports.frame {
            frame(handle);
        }
        if !self.alive.get() || (ports.handle)() != handle {
            return;
        }
        if let Some(round) = &ports.round {
            round(handle);
        }
    }

    pub fn native_event(
        &self,
        kind: &str,
        message: Option<&ChromeMessage>,
        result: Option<&mut i64>,
    ) -> bool {
        let Some(result) = result else { return false };
        let Some(message) = message else { return false };
        if !self.alive.get() || (kind != "windows_generic_MSG" && kind != "windows_dispatch_MSG") {
            return false;
        }
        if message.message != WM_NCHITTEST {
            return false;
        }
        let ports = self.ports.borrow().clone();
        let handle = (ports.handle)();
        if !self.alive.get() || handle == 0 || handle != message.hwnd {
            return false;
        }
        let bounds = (ports.rectangle)(handle);
        if !self.alive.get() || bounds.is_none() || (ports.handle)() != handle {
            return false;
        }
        let bounds = bounds.expect("checked");
        let (x, y) = split_lparam(message.lparam);
        if !contains(&bounds, x, y) {
            return false;
        }
        let mut hit = resize_hit(&bounds, x, y, &self.state);
        if hit.is_none() {
            if let (Some(client_point), Some(caption)) = (&ports.client_point, &ports.caption) {
                let client = client_point(handle, x, y);
                if !self.alive.get() || (ports.handle)() != handle || client.is_none() {
                    return false;
                }
                let (client_x, client_y) = client.expect("checked");
                let ratio = (ports.ratio)();
                if !self.alive.get() || (ports.handle)() != handle {
                    return false;
                }
                let Some((logical_x, logical_y)) = logical_client_point(client_x, client_y, ratio)
                else {
                    return false;
                };
                let drag = caption(logical_x, logical_y);
                if !self.alive.get() || (ports.handle)() != handle {
                    return false;
                }
                if drag {
                    hit = Some(ChromeHit::Caption);
                }
            }
        }
        let Some(hit) = hit else { return false };
        *result = hit_code(hit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(label: &str) -> ! {
        panic!("Window chrome FAILED: {label}");
    }

    fn make_lparam(x: i32, y: i32) -> isize {
        let low = (x as u16) as u32;
        let high = (y as u16) as u32;
        ((high << 16) | low) as i32 as isize
    }

    fn q_round(value: f64) -> i32 {
        (if value >= 0.0 {
            value + 0.5
        } else {
            value - 0.5
        }) as i32
    }

    #[test]
    fn window_chrome_matches_scripted_ports() {
        let bounds = ChromeBounds {
            left: -1800,
            top: -200,
            right: -800,
            bottom: 600,
        };
        let open = ChromeState::default();
        let edges = [
            (-1800, -200, ChromeHit::TopLeft),
            (-801, -200, ChromeHit::TopRight),
            (-1800, 599, ChromeHit::BottomLeft),
            (-801, 599, ChromeHit::BottomRight),
            (-1800, 200, ChromeHit::Left),
            (-801, 200, ChromeHit::Right),
            (-1300, -200, ChromeHit::Top),
            (-1300, 599, ChromeHit::Bottom),
        ];
        for (x, y, hit) in edges {
            if resize_hit(&bounds, x, y, &open) != Some(hit) {
                fail("eight physical edges on negative monitor");
            }
        }
        for (x, y) in [
            (-1801, 0),
            (-800, 0),
            (-1800, -201),
            (-1800, 600),
            (-1300, 0),
            (-1790, -190),
        ] {
            if resize_hit(&bounds, x, y, &open).is_some() {
                fail("half-open exterior/interior/border endpoint");
            }
        }
        let blocked = [
            ChromeState {
                maximized: true,
                ..open
            },
            ChromeState {
                width: false,
                height: true,
                ..open
            },
            ChromeState {
                width: true,
                height: false,
                ..open
            },
            ChromeState {
                width: false,
                height: false,
                ..open
            },
        ];
        if resize_hit(&bounds, -1800, -200, &blocked[0]).is_some()
            || resize_hit(&bounds, -1800, 200, &blocked[1]).is_some()
            || resize_hit(&bounds, -1300, -200, &blocked[2]).is_some()
            || resize_hit(&bounds, -1800, -200, &blocked[3]).is_some()
            || resize_hit(
                &ChromeBounds {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                0,
                0,
                &open,
            )
            .is_some()
            || resize_hit(
                &ChromeBounds {
                    left: 4,
                    top: 4,
                    right: 0,
                    bottom: 0,
                },
                2,
                2,
                &open,
            )
            .is_some()
        {
            fail("maximized/fixed axes/invalid rectangle");
        }
        if resize_hit(&bounds, -1800, -200, &blocked[1]) != Some(ChromeHit::Top)
            || resize_hit(&bounds, -1800, -200, &blocked[2]) != Some(ChromeHit::Left)
            || resize_hit(
                &ChromeBounds {
                    left: i32::MIN as i64,
                    top: i32::MIN as i64,
                    right: i32::MAX as i64,
                    bottom: i32::MAX as i64,
                },
                i32::MAX - 1,
                0,
                &open,
            ) != Some(ChromeHit::Right)
        {
            fail("fixed-axis corner fallback and widened arithmetic");
        }

        let handle = Rc::new(Cell::new(7u64));
        let frames = Rc::new(Cell::new(0));
        let rounds = Rc::new(Cell::new(0));
        let reads = Rc::new(Cell::new(0));
        let captions = Rc::new(Cell::new(0));
        let valid = Rc::new(Cell::new(true));
        let ports = ChromePorts {
            handle: {
                let handle = Rc::clone(&handle);
                Rc::new(move || handle.get())
            },
            rectangle: {
                let reads = Rc::clone(&reads);
                let valid = Rc::clone(&valid);
                Rc::new(move |_| {
                    reads.set(reads.get() + 1);
                    valid.get().then_some(bounds)
                })
            },
            frame: Some({
                let frames = Rc::clone(&frames);
                Rc::new(move |_| frames.set(frames.get() + 1))
            }),
            round: Some({
                let rounds = Rc::clone(&rounds);
                Rc::new(move |_| rounds.set(rounds.get() + 1))
            }),
            client_point: Some(Rc::new(move |_, x, y| {
                Some((x - bounds.left as i32, y - bounds.top as i32))
            })),
            ratio: Rc::new(|| 1.0),
            caption: Some({
                let captions = Rc::clone(&captions);
                Rc::new(move |_, y| {
                    captions.set(captions.get() + 1);
                    y < 50.0
                })
            }),
        };
        let chrome = WindowChrome::new(ports);
        chrome.shown();
        if frames.get() != 1 || rounds.get() != 1 {
            fail("show delegates native setup once per invocation");
        }
        let mut result = 99;
        let mut message = ChromeMessage {
            hwnd: 7,
            message: WM_NCHITTEST,
            lparam: make_lparam(-1800, -200),
        };
        if !chrome.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || result != HTTOPLEFT
            || captions.get() != 0
        {
            fail("adapter edge priority / signed negative LPARAM");
        }
        message.lparam = make_lparam(-1300, -175);
        if !chrome.native_event("windows_dispatch_MSG", Some(&message), Some(&mut result))
            || result != HTCAPTION
        {
            fail("caption fallback");
        }
        message.lparam = make_lparam(-1800, -201);
        result = 99;
        if chrome.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || result != 99
        {
            fail("exterior caption/edge rejection");
        }
        let before = reads.get();
        message.message = 0x0200;
        if chrome.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || chrome.native_event("unrelated", Some(&message), Some(&mut result))
            || reads.get() != before
        {
            fail("unrelated messages are read-free");
        }
        message.message = WM_NCHITTEST;
        message.hwnd = 99;
        if chrome.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || reads.get() != before
        {
            fail("foreign HWND is read-free");
        }
        message.hwnd = 7;
        valid.set(false);
        result = 99;
        if chrome.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || result != 99
            || chrome.native_event("windows_generic_MSG", None, Some(&mut result))
            || chrome.native_event("windows_generic_MSG", Some(&message), None)
        {
            fail("failed rectangle/null input preserves output");
        }
        let current = chrome.ports.borrow().clone();
        chrome.set_ports(ChromePorts {
            handle: {
                let handle = Rc::clone(&handle);
                Rc::new(move || handle.get())
            },
            rectangle: current.rectangle.clone(),
            frame: Some({
                let handle = Rc::clone(&handle);
                Rc::new(move |_| handle.set(handle.get() + 1))
            }),
            round: Some({
                let rounds = Rc::clone(&rounds);
                Rc::new(move |_| rounds.set(rounds.get() + 1))
            }),
            client_point: current.client_point.clone(),
            ratio: Rc::clone(&current.ratio),
            caption: current.caption.clone(),
        });
        chrome.shown();
        if rounds.get() != 1 {
            fail("recreated handle skips stale corner setup");
        }

        let retired = WindowChrome::new(ChromePorts {
            handle: Rc::new(|| 7),
            rectangle: Rc::new(move |_| Some(bounds)),
            frame: None,
            round: Some({
                let rounds = Rc::clone(&rounds);
                Rc::new(move |_| rounds.set(rounds.get() + 1))
            }),
            client_point: None,
            ratio: Rc::new(|| 1.0),
            caption: None,
        });
        let life = retired.alive_flag();
        retired.set_ports(ChromePorts {
            handle: Rc::new(|| 7),
            rectangle: Rc::new(move |_| Some(bounds)),
            frame: Some({
                let life = Rc::clone(&life);
                Rc::new(move |_| life.set(false))
            }),
            round: Some({
                let rounds = Rc::clone(&rounds);
                Rc::new(move |_| rounds.set(rounds.get() + 1))
            }),
            client_point: None,
            ratio: Rc::new(|| 1.0),
            caption: None,
        });
        let rounds_before = rounds.get();
        retired.shown();
        if life.get() || rounds.get() != rounds_before {
            fail("deletion during frame setup");
        }
        let during_read = WindowChrome::new(ChromePorts {
            handle: Rc::new(|| 7),
            rectangle: Rc::new(move |_| Some(bounds)),
            frame: None,
            round: None,
            client_point: None,
            ratio: Rc::new(|| 1.0),
            caption: None,
        });
        let life = during_read.alive_flag();
        during_read.set_ports(ChromePorts {
            handle: Rc::new(|| 7),
            rectangle: {
                let life = Rc::clone(&life);
                Rc::new(move |_| {
                    life.set(false);
                    Some(bounds)
                })
            },
            frame: None,
            round: None,
            client_point: None,
            ratio: Rc::new(|| 1.0),
            caption: None,
        });
        message.hwnd = 7;
        message.message = WM_NCHITTEST;
        message.lparam = make_lparam(-1300, -175);
        result = 99;
        if during_read.native_event("windows_generic_MSG", Some(&message), Some(&mut result))
            || result != 99
            || life.get()
        {
            fail("deletion during rectangle read");
        }

        let origin = (-2400, 700);
        let id = Rc::new(Cell::new(9u64));
        let dpr = Rc::new(Cell::new(1.25f64));
        let conversions = Rc::new(Cell::new(0));
        let calls = Rc::new(Cell::new(0));
        let observed = Rc::new(Cell::new(0.0f64));
        let scaled = WindowChrome::new(ChromePorts {
            handle: {
                let id = Rc::clone(&id);
                Rc::new(move || id.get())
            },
            rectangle: Rc::new(move |_| {
                Some(ChromeBounds {
                    left: origin.0,
                    top: origin.1,
                    right: origin.0 + 1500,
                    bottom: origin.1 + 1000,
                })
            }),
            frame: None,
            round: None,
            client_point: Some({
                let conversions = Rc::clone(&conversions);
                Rc::new(move |_, x, y| {
                    conversions.set(conversions.get() + 1);
                    Some((x - origin.0 as i32, y - origin.1 as i32))
                })
            }),
            ratio: {
                let dpr = Rc::clone(&dpr);
                Rc::new(move || dpr.get())
            },
            caption: Some({
                let calls = Rc::clone(&calls);
                let observed = Rc::clone(&observed);
                Rc::new(move |x, y| {
                    calls.set(calls.get() + 1);
                    observed.set(x);
                    x >= 100.0 && x < 200.0 && y >= 20.0 && y < 40.0
                })
            }),
        });
        let mut event = ChromeMessage {
            hwnd: 9,
            message: WM_NCHITTEST,
            lparam: 0,
        };
        let at =
            |chrome: &WindowChrome, event: &mut ChromeMessage, result: &mut i64, x: i32, y: i32| {
                event.lparam = make_lparam(origin.0 as i32 + x, origin.1 as i32 + y);
                *result = 99;
                chrome.native_event("windows_generic_MSG", Some(event), Some(result))
            };
        for ratio in [1.0, 1.25, 1.5, 2.0] {
            dpr.set(ratio);
            if !at(
                &scaled,
                &mut event,
                &mut result,
                q_round(100.0 * ratio),
                q_round(30.0 * ratio),
            ) || result != HTCAPTION
                || (observed.get() - 100.0).abs() > 0.001
            {
                fail("native-screen to local logical caption across DPRs");
            }
            if at(
                &scaled,
                &mut event,
                &mut result,
                q_round(100.0 * ratio) - 1,
                q_round(30.0 * ratio),
            ) {
                fail("fractional client coordinates must not round across caption edge");
            }
        }
        let converted = conversions.get();
        if !at(&scaled, &mut event, &mut result, 0, 0)
            || result != HTTOPLEFT
            || conversions.get() != converted
        {
            fail("resize edges stay physical and skip caption conversion");
        }
        for invalid in [0.0, -1.0, f64::INFINITY, f64::NAN] {
            dpr.set(invalid);
            let before = calls.get();
            if at(&scaled, &mut event, &mut result, 150, 30)
                || result != 99
                || calls.get() != before
            {
                fail("invalid DPR fails closed");
            }
        }
        dpr.set(1.25);
        let current = scaled.ports.borrow().clone();
        scaled.set_ports(ChromePorts {
            handle: {
                let id = Rc::clone(&id);
                Rc::new(move || id.get())
            },
            rectangle: current.rectangle.clone(),
            frame: None,
            round: None,
            client_point: Some(Rc::new(|_, _, _| None)),
            ratio: {
                let dpr = Rc::clone(&dpr);
                Rc::new(move || dpr.get())
            },
            caption: current.caption.clone(),
        });
        if at(&scaled, &mut event, &mut result, 150, 30) || result != 99 {
            fail("failed client conversion");
        }
        let current = scaled.ports.borrow().clone();
        scaled.set_ports(ChromePorts {
            handle: {
                let id = Rc::clone(&id);
                Rc::new(move || id.get())
            },
            rectangle: current.rectangle.clone(),
            frame: None,
            round: None,
            client_point: Some({
                let id = Rc::clone(&id);
                Rc::new(move |_, x, y| {
                    id.set(id.get() + 1);
                    Some((x - origin.0 as i32, y - origin.1 as i32))
                })
            }),
            ratio: {
                let dpr = Rc::clone(&dpr);
                Rc::new(move || dpr.get())
            },
            caption: current.caption.clone(),
        });
        if at(&scaled, &mut event, &mut result, 150, 30) || result != 99 {
            fail("recreated HWND during conversion");
        }
    }
}
