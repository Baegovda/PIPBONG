//! Workflow execution with the same control flow as `WorkflowRunner`.
//! Screen capture and Win32 input stay behind [`Platform`].
//! Supplied gray or BGR pixels are matched with `pipbong-vision`.
//! A later search skips an already used hit only when another distinct copy exists.
//! Color templates reject a grayscale region; Grayscale mode rejects a saturated one.
//! When position memory is enabled, loop 1 stores every distinct hit as a percentage of the target frame and later loops replay that list without another capture. ROI correction keeps later loops inside the expanded first-match rectangle. A primed trigger action reuses the monitor match without another capture. Supplied window metrics turn a match center into a client click and a screen point. A closed target gate waits out the poll interval without counting a capture. Several search areas are tried in order inside one poll; a black area is skipped and the message stays inside the area that matched. A click message stays on the client point, including a relative offset. The pointer uses the match screen point, then clamps it inside the client. A key block presses Ctrl, then Alt, then Shift, sends the main key, and releases a pressed modifier only after a main tap, in reverse order. A modifier that is already down is left alone. Tapping that same modifier as the main key sends nothing. A click presses Ctrl, then Alt, then Shift only when that modifier is up, and a tap releases them in reverse. A click that holds the button leaves those modifiers down. A tap repeats only the button. Down and Up send it once. A wheel repeats its count even for hold or release. The gap between repeats is not a workflow wait. Holding a mouse button records that button until a tracked release. A tap does not leave it held, but the button stays marked as injected until the mouse session ends. Wheel buttons are not recorded. Releasing a started session sends one untracked up per held button and per held key, except a modifier that was already down when the session started. A second start keeps the first snapshot. Ending a session that never started clears the holds without sending ups. A tracked press or release keeps the key marked as injected and ignores it as user input for 300 ms after it is no longer held. An untracked pulse does not extend that window. The host advances the clock. A hold release uses the hotkey and window copied at the start. A mouse button is sent to that window only when this run injected it and the found window still matches. A keyboard hotkey is a global cleanup. A second release does nothing. Posting that mouse-up checks the process before and after the cursor point, clears only that button's key-state bit, and keeps a side button's identity in the high word. A failed check or post records one untracked button-up instead. A keyboard hotkey records one untracked key-up, and a modifier the user is still holding is left down. Entering pause publishes the pause bit before those held keys are released. A second pause, or clearing pause, does not release again. A resume token works only while that exact pause word is still current. A newline or tab in typed text is an Enter or Tab tap. Every other character is a Unicode down and up for that UTF-16 unit, and it is not tracked as a held key. A known key is sent as a set-1 scancode with the virtual-key field cleared. An extended key sets that flag. An unknown key keeps the virtual key. A client-only cursor move posts a mouse-move whose key word contains Shift, Ctrl, and the left, right, and middle buttons. Alt and the side buttons are left out. A screen click places the cursor once, then sends button flags with no movement in the packet. Release skips that placement, except a wheel. A screen tap is a separate down and up. A cursor tap sends both together. When a target window is known, a current-position tap of the left, right, or middle button posts into that window instead: button down, then button up. The key word carries Shift, Ctrl, and the other held standard buttons, and the point is clamped inside the client. A missing cursor point stops the remaining taps. The 1 ms gap still sits between taps. Hold, release, a wheel, a side button, and a tap with no window stay on cursor packets. Side buttons carry XBUTTON1 or XBUTTON2, and a wheel carries plus or minus 120. A fresh placement waits 16 ms, a screen tap holds 12 ms and waits 8 ms before the next tap, a cursor tap waits 1 ms, and a wheel waits 10 ms. A point already within 2 px is not placed again. A key tap waits 35 ms between its down and up. A same-key pulse waits 30 ms after the untracked release, including when the finger is still down and the press is not repeated. A plain press or release does not wait. These waits are not workflow sleeps. Real `SendInput` is still C++. Tapping a key this run already holds records an untracked release, then an untracked press only when the user is not holding it. A finger on a key this run did not press still records a normal tap. The gap is not a workflow wait.

mod blocks;
mod context;
mod hold_release;
mod keyboard;
mod mouse;
mod platform;
mod runner;

pub use hold_release::{
    capture_cursor, mouse_move_key_state, release_hold, release_to_target, restore_cursor,
    HoldReleaseOutcome, HoldReleasePorts, HoldReleaseSession, HoldTargetBackend, InjectedMarks,
    TargetWindow, WindowBinding,
};

pub use context::{ProgressKind, RunContext, RunEvent, TargetFrame, WindowMetrics};
pub use keyboard::{keyboard_input, KeyboardInput};
pub use mouse::MouseInput;
pub use platform::{
    ClickCommand, ClientButton, FindResult, ImageFindSources, KeyCommand, KeyEdge, ModifierDown,
    MouseMove, Platform, TextUnit, UnicodeStroke,
};
pub use runner::{run, RunResult};
