//! Workflow execution with the same control flow as `WorkflowRunner`.
//! Screen capture and Win32 input stay behind [`Platform`].
//! Supplied gray or BGR pixels are matched with `pipbong-vision`.
//! A later search skips an already used hit only when another distinct copy exists.
//! Color templates reject a grayscale region; Grayscale mode rejects a saturated one.
//! When position memory is enabled, loop 1 stores every distinct hit as a percentage of the target frame and later loops replay that list without another capture. ROI correction keeps later loops inside the expanded first-match rectangle. A primed trigger action reuses the monitor match without another capture. Supplied window metrics turn a match center into a client click and a screen point. A closed target gate waits out the poll interval without counting a capture. Several search areas are tried in order inside one poll; a black area is skipped and the message stays inside the area that matched. A click message stays on the client point, including a relative offset. The pointer uses the match screen point, then clamps it inside the client. A key block presses Ctrl, then Alt, then Shift, sends the main key, and releases a pressed modifier only after a main tap, in reverse order. A modifier that is already down is left alone. Tapping that same modifier as the main key sends nothing. A click presses Ctrl, then Alt, then Shift only when that modifier is up, and a tap releases them in reverse. A click that holds the button leaves those modifiers down. A tap repeats only the button. Down and Up send it once. A wheel repeats its count even for hold or release. The gap between repeats is not a workflow wait. Holding a mouse button records that button until a tracked release. A tap does not leave it held, but the button stays marked as injected until the mouse session ends. Wheel buttons are not recorded. Releasing a started session sends one untracked up per held button and per held key, except a modifier that was already down when the session started. A second start keeps the first snapshot. Ending a session that never started clears the holds without sending ups. A tracked press or release keeps the key marked as injected and ignores it as user input for 300 ms after it is no longer held. An untracked pulse does not extend that window. The host advances the clock. A hold release uses the hotkey and window copied at the start. A mouse button is sent to that window only when this run injected it and the found window still matches. A keyboard hotkey is a global cleanup. A second release does nothing. Posting that mouse-up checks the process before and after the cursor point, clears only that button's key-state bit, and keeps a side button's identity in the high word. A failed check or post records one untracked button-up instead. A keyboard hotkey records one untracked key-up, and a modifier the user is still holding is left down. Entering pause publishes the pause bit before those held keys are released. A second pause, or clearing pause, does not release again. A resume token works only while that exact pause word is still current. A newline or tab in typed text is an Enter or Tab tap. Every other character is a Unicode down and up for that UTF-16 unit, and it is not tracked as a held key. A known key is sent as a set-1 scancode with the virtual-key field cleared. An extended key sets that flag. An unknown key keeps the virtual key. A client-only cursor move posts a mouse-move whose key word contains Shift, Ctrl, and the left, right, and middle buttons. Alt and the side buttons are left out. A screen click places the cursor once, then sends button flags with no movement in the packet. Release skips that placement, except a wheel. A screen tap is a separate down and up. A cursor tap sends both together. When a target window is known, a current-position tap of the left, right, or middle button posts into that window instead: button down, then button up. The key word carries Shift, Ctrl, and the other held standard buttons, and the point is clamped inside the client. A missing cursor point stops the remaining taps. The 1 ms gap still sits between taps. Hold, release, a wheel, a side button, and a tap with no window stay on cursor packets. A window that is no longer open is not a known window: that tap stays on cursor packets, a client move is not posted, and a fixed client click sends nothing, including its modifiers. The block still reports success. On an open window, a client point that cannot become a screen point sends nothing, including its modifiers. A last-match screen point that cannot become a client point is a cursor click at that screen point, with no 16 ms placement wait. A requested custom or percent area that resolves below 2 pixels is an empty capture and is not searched as the whole image. When the live window frame differs from a template's capture frame by more than half a percent, and both axes stay between 0.1 and 4, that template is searched at the geometric-mean scale. A target-window search prefers a usable screen copy, then a usable full-screen crop, and otherwise keeps the window copy even when it is black; with no window the search runs only when running without a target is allowed, and a physical rectangle prefers a usable desktop copy before a usable bit-block copy, replacing a black physical result with the region fallback. Before each image search, pointer overlays this process still owns must hide within one shared 200 ms budget; a window it no longer owns is skipped, and a missed deadline or failed hide stops that search without a capture or a detection failure. Side buttons carry XBUTTON1 or XBUTTON2, and a wheel carries plus or minus 120. A fresh placement waits 16 ms, a screen tap holds 12 ms and waits 8 ms before the next tap, a cursor tap waits 1 ms, and a wheel waits 10 ms. A point already within 2 px is not placed again. A key tap waits 35 ms between its down and up. A same-key pulse waits 30 ms after the untracked release, including when the finger is still down and the press is not repeated. A plain press or release does not wait. These waits are not workflow sleeps. Real `SendInput` is still C++. A trigger pauses the other live runs and puts the cursor back only after its own pause ends. A newer trigger does not stay paused by the older one. A pause made by hand stays paused. Stopping the controller releases those pauses and does not move the cursor. Tapping a key this run already holds records an untracked release, then an untracked press only when the user is not holding it. A finger on a key this run did not press still records a normal tap. The gap is not a workflow wait. A saved trigger watch starts again only for an enabled trigger that still has an image search. A watch owned by another profile is left alone. A save that fails keeps the old list. Restarting a monitor waits until the list pass finishes, and a replaced run is not launched. A toggle hotkey starts or stops only while that same document is still current. A hold press is accepted once and is dropped when the document changes before it starts. Releasing a hold stops only the session that was released. A hold tap starts again only while the same session and the binding copied at the start are still current. A late completion cannot finish a replacement. A failed or replaced start stops only the token that was just returned. One worker schedules every hold tap. Replacing a lane stops the old run and keeps the new token. A tap still in flight cannot finish that replacement. A paused lane emits nothing while another lane keeps tapping, and releasing the key finishes the paused lane. An older match cannot move a newer mouse lock. Releasing the newer lock restores the older point, and a lost window drops only that lock. A first-template ROI edit stays on the frame captured for that session. A later edit, a replaced block, or a lost window cannot confirm it, and cancelling discards the staged rectangle. A capture target follows the focused window when that window matches the profile, keeps a live run on its locked window, and lets an idle or watching run move when that window is gone. A pointer pulse stays on the run that showed it. Moving that run retires only its old frame, and publication waits until the last capture copy is released. A window edge is chosen from physical half-open bounds. A caption uses the fractional client point, and a retired controller skips the rest of that read. A close saves the project, settings, and memo once. A failed save, or a coordinator that disappears during the save, leaves the app open. A context snapshot is published only on the cache's owner thread. Replacing the provider during that read keeps the new text, and a failed or retired read keeps the last good one. A repeat keeps the delay and failure limit from the last published snapshot. A finite count stops at zero, consecutive detection misses stop at that limit, and a closed gate or a stop ends a hold while its latch is still down. A repeat's worker updates coalesce into one GUI wake. A restarted session ignores the old channel, and destroying the publisher during timing or log skips the later batch. A live workflow keeps its cloned blocks until the run is idle. A background run with the same feature id keeps its own blocks, and a worker keeps the repeat snapshot after the configurator is gone. A same-profile foreground change resets the hotkey latch once per window. A newer foreground replaces a stale notice. A manual completion wins a burst of automatic ones, and a flush that starts a profile change does not resume in that same pass. A background profile keeps its own gate, and an explicit stop is not launched again. Center pin keeps the gap between the visible frame and the raw window. A failed save does not move the window. A burst defers the correction until the run is idle, and one queued pass handles repeated requests. A hidden, minimized, or wrong-process window is skipped. Two roles on one window move once. A changed document cancels the rest of that pass. The default profile cannot store the option, a closed editor gate or a locked settings file leaves the saved flags alone, and an older document generation cannot overwrite them. A target binding rejects the default profile, a stale ticket, and a closed editor. A locked project keeps the old title and unsaved edits. A locked settings file rolls the project file back. If that rollback cannot be written, the editor keeps the old title and the newer file stays on disk until a later save repairs it. The sub window is stored on its own. An empty program clears the old executable. Reloading the profile retires the previous ticket. Program settings ignore a blocked open and a cancelled dialog. A changed profile warns and saves nothing. A failed profile or global save still publishes the cached values and does not restart. Replacing or deleting the owner stops the rest of that pass. A declined or failed administrator restart stays in the current window, and a successful launch quits once. A cancelled or replaced window pick does not bind. A changed document or process rejects the pick. A failed save warns and does not flash the window. A queued highlight is dropped when the document changes. A missing tray leaves a failed close on screen. After that failure, closing again hides to the tray. A committed exit does not reopen. A timed status returns to the lasting one, and deleting the shell while the title is published does not restart that timer. A global or unbound profile does not read a window. A wrong process cannot replace the saved binding. A minimized window loses to a visible one. A running capture is not retargeted, and a missing program path is learned only while idle. Destroying the reader during a step skips every later step. A prepared run keeps the window title and program path together. A closed target gate or a burst that already fired does not activate again. Preparation leaves a stop or a pause in place, and a stop requested before that run is ready still stops it. An older ROI preview cannot close, select, or edit a newer one. A failed or reentered show drops the obsolete window, and a stale visibility check cannot hide the replacement. Closing an editor releases only that editor's preview. A locked profile list keeps the old name and the old profile. A locked package puts the moved folder back. An unlocked rename and delete stay, and the default profile cannot be deleted. A locked profile order or default role keeps the old list and files. A duplicate order is rejected. A locked removal backup stays until the lock clears, and a missing recovery folder blocks an empty profile from being created. Repeated package requests for one profile keep only the latest and run one at a time. A paused request can be discarded. A failed seal can be retried. Dropping the scheduler leaves a started seal free to finish. A package omits recovery history, and a locked archive keeps the previous bytes. A locked profile edit keeps the old files and the old name. A changed generation or a failed snapshot cancels the edit. A committed edit keeps the workflow and publishes once. Making it the default clears the window bindings. Adding and removing keep the current profile. Deleting the editor during the snapshot cancels safely. An interrupted edit restores the old files, and a locked backup keeps the new files. A copied feature keeps its repeat count and gets a new id. A matching image name leaves the old file and writes the new image beside it, and a group the destination does not have is cleared. A delete looks the feature up again after the stop, so an earlier row removed during that stop cannot erase the wrong feature. A replaced document, an edited feature, or a changed inactive file cancels the delete. A nested delete does not run. A retired controller reads nothing. A library save that already landed still counts when a warning deletes the controller, and it does not publish again. The new id is stored before the list refresh. Removing a feature stops only the run that belongs to that profile. A project-only undo puts the project file back and leaves the library file. A failed save keeps the history and the current files. A locked library folder moves the profile folder back and keeps that undo. A new edit clears redo. Undo stays within twenty steps. A path outside the data folder is rejected. A damaged snapshot does not erase the live files. Feature edits restore only the project file, while a library or unknown edit restores both trees. A copy in progress keeps the owner thread alive and rejects another undo. A repeated library save is stored once. Importing a missing entry fails and the next entry lands at the chosen row. A generation or profile change cancels before anything moves. A nested save sees the batch is busy and the outer save still finishes. A locked project file keeps its old bytes. Reordering the library follows the selected rows, a locked list file keeps the old order, and a removed entry cannot escape the library folder. A second update check drops the first reply. An automatic install waits until the run stops, and a failed install does not retry by itself. Bad release text keeps the known update. A stopped window cannot start another check. A download whose save fails never reaches the launcher, and the next try reaches the launcher without starting a program. A formula keeps multiply-before-add order and rejects leftover text, a double dot, or division by zero. A broken project file leaves the remembered folder alone. Eight older copies are kept, the newest is the copy from just before the last save, and a history path that is a file leaves the current project untouched. A matching download digest is accepted, and a wrong size, digest, or missing digest is not. An outside image is copied into the profile archive without changing the source project, and a later pack fails when that image is gone. An archive that points outside its own folder is refused. A Korean image still resolves after its source folder is gone. A missing project, broken text, a settings list, or plain text leaves the current profile alone. Unsafe names, a matching case alias, and a symlink are refused before any folder is created. A locked profile list rolls the new profile back, and a later open fills only missing files. The same feature in two profiles keeps separate run notes. A library preview does not keep those notes or the saved selection. A foreign run cannot overwrite them. Switching back restores the earlier note. A replaced document stays held until that refresh finishes, and a removed editor does not ask again. A save to another file also updates the profile copy. A locked profile copy keeps the other file and the unsaved edits. A read-only open updates the profile copy and leaves that file alone. A pinned editor does not switch, and the last request in a quick series is the one that loads. Deleting the editor during the save still leaves the new file, and a removed profile is not created again. A save under a new name updates both copies, and a cancelled export does not pack. Restoring a copy reloads that text. A changed document cancels the save, and a second command does not open another dialog. Closing the editor during the dialog does not write the file. A blocked import stays on the current profile, and a packed profile becomes the open one only after preparation finishes. A library save copies an external Korean image, refuses an unlisted choice, and cancels when the list or owner changes. A newer preview survives a failed one. A partial import reports the failure, and both copied images stay readable. An undo command keeps the reason copied before the save, so a later edit does not widen that undo. A failed save reports once and blocks another command. A retired command does not publish, and a restore that already finished stays finished. A memo and a package pause are put back only for the borrow this command took. A closed memo stays closed until it is opened. A failed save or read keeps the previous note and window. Closing for shutdown remembers that it was open, and a retired window cannot clear the one opened after it. A left or right modifier the user is already holding is not tapped, and ending the run releases only the keys this run pressed. The profile list uses the icon of the saved program. A title that matches more than one program keeps the plain icon. Rebuilding keeps the scroll when the same profile stays selected and does not publish a new selection. A separate data folder hides the error window only when a smoke test or an offscreen check is also on. A flag alone, or the folder alone, still shows it. Moving a copied formula shifts only its cell names, and a name that would leave the sheet clears that formula. Inserting a row or column shifts names at or after that line. Deleting a row or column marks a name in the cut as a broken reference and pulls later names back. A price sheet shows a number without trailing zeros, reads a formula from the cells it names, and saves borders, colors, and a per-cell price base. Inserting or deleting a row or column moves those cells and the names in every formula. Moving a block keeps its border and color, and undo puts back the sheet copied before the change. A favorite is added at the front and a saved list keeps the first copy of a repeated id. Listed prices follow the category order, then the name, and the base menu shows currency favorites before the other currency names. A screen drag includes both corners, and a box smaller than 2 pixels on either side is cancelled. The search box is clipped to the target window. The confirm dialog starts 16 pixels from the cursor, flips before it passes a screen edge, and then stays on that screen. A window pick accepts only a visible window from another program, and an empty title uses the class name. A minimized window, our own window, a right click, and Escape cancel the pick. A cursor recording waits at least one second, and Escape cancels it. The hint starts 18 pixels right and 6 pixels above the cursor, and moves left when it would pass the right edge. A point the window can convert is stored in client coordinates.

mod auxiliary_tools;
mod blocks;
mod capture;
mod capture_target;
mod center_pin;
mod context;
mod cursor_pick;
mod document_actions;
mod economy_list;
mod feature_batch;
mod feature_transfer;
mod feedback;
mod first_roi;
mod foreground_session;
mod gui_context;
mod history_actions;
mod hold_release;
mod hold_tap;
mod hotkey_dispatch;
mod keyboard;
mod library_actions;
mod mouse;
mod mouse_lock;
mod package_import;
mod passive_diagnostics;
mod platform;
mod pointer_feedback;
mod preempt;
mod profile_actions;
mod profile_list;
mod profile_mutation;
mod profile_package;
mod profile_storage;
mod program_settings;
mod project_workspace;
mod reliability;
mod roi_preview;
mod run_context;
mod run_resources;
mod run_ui;
mod runner;
mod screen_pick;
mod shutdown;
mod spreadsheet;
mod tap_mux;
mod target_actions;
mod target_binding;
mod target_details;
mod trigger_monitor;
mod update;
mod window_chrome;
mod window_pick;
mod window_shell;
mod worker_repeat;
mod workspace_editor;
mod workspace_history;

pub use auxiliary_tools::{AuxiliaryTools, ToolHost};
pub use hold_release::{
    capture_cursor, mouse_move_key_state, release_hold, release_to_target, restore_cursor,
    HoldReleaseOutcome, HoldReleasePorts, HoldReleaseSession, HoldTargetBackend, InjectedMarks,
    TargetWindow, WindowBinding,
};

pub use capture::{
    select_image_find_capture, ImageFindCaptureMode, ImageFindCaptureSet, PhysicalRectCapture,
    TargetWindowCapture,
};
pub use capture_target::{
    process_path_for_title, CaptureApplied, CaptureFeature, CaptureForeground, CaptureHost,
    CaptureProfile, CaptureSelection, CaptureSession, CaptureTarget, CaptureWindow, ProfileCatalog,
};
pub use center_pin::{
    placement, CenterPin, CenterPinPreferences, PinHost, PinPorts, PinRect, PinRole, PinSnapshot,
    PinWindow,
};
pub use context::{ProgressKind, RunContext, RunEvent, TargetFrame, WindowMetrics};
pub use cursor_pick::{
    cursor_pick_step, hint_near, minimum_delay, CursorPickEvent, CursorPickStep, CursorSample,
    RecordedPoint,
};
pub use document_actions::{DocHost, DocumentActions, PrepareState};
pub use economy_list::{
    base_currency_ids, base_selection, category_label, favorite_ids, picker_rows, sort_listed,
    FavoriteList, ListedRate, PickerRow,
};
pub use feature_batch::{
    BatchHost, BatchKind, BatchRequest, BatchResult, FeatureBatch, OrderResult,
};
pub use feature_transfer::FeatureTransfer;
pub use feedback::{hide_feedback_batch, FeedbackHideRequest};
pub use first_roi::{
    FirstTemplateRoi, PxRect, RoiContext, RoiHost, RoiPorts, RoiPreview, RoiSession, RoiWorkspace,
};
pub use foreground_session::{
    resume_scoped_waits, ForegroundFeature, ForegroundSession, ForegroundState,
    Host as ForegroundHost, OwnedGate, Ports as ForegroundPorts, ProfilePort, ScopedWaitSession,
    SessionGate, SessionSnapshot, TargetPort, WindowInfo,
};
pub use gui_context::GuiContextCache;
pub use history_actions::{CommandHost, HistoryCommands, MemoPad};
pub use hold_tap::{tap_virtual_key, HoldTap, TapSession, CONFIG_CHANGED, START_FAILED};
pub use hotkey_dispatch::{
    hotkey_block, registration_failure, DocumentTicket, HoldSession, HotkeyBlock, HotkeyDispatch,
    HotkeyGate, RegistrationReport, KEYBOARD_HOOK_WARNING, MOUSE_HOOK_WARNING,
};
pub use keyboard::{keyboard_input, KeyboardInput};
pub use library_actions::{DragSource, FeatureShelf, LibHost, LibraryActions, LibraryDrag};
pub use mouse::MouseInput;
pub use mouse_lock::{
    begin_synthetic_pointer_operation, early_window, end_synthetic_pointer_operation,
    synthetic_pointer_operation_active, FrameRect, LockContext, LockKind, LockPorts, LockSession,
    MouseLockClaims, MouseLockController, Owner,
};
pub use package_import::{pack_portable_archive, CommitOutcome, PreparedImport, ProfileLibrary};
pub use passive_diagnostics::{interactive_reports_allowed, interactive_reports_allowed_from};
pub use platform::{
    ClickCommand, ClientButton, FindResult, ImageFindSources, KeyCommand, KeyEdge, ModifierDown,
    MouseMove, Platform, TextUnit, UnicodeStroke,
};
pub use pointer_feedback::{
    owned_pointer_feedback_window, pointer_feedback_binding_matches, FeedbackCaptureBarrier,
    FeedbackCaptureLease, PointerFeedbackFrame, PointerFeedbackLayer, PointerFeedbackLayers,
    PointerFeedbackOwner, PointerFeedbackUpdate,
};
pub use preempt::{PreemptController, PreemptPorts};
pub use profile_actions::{ActionKind, ActionOutcome, ActionRequest, ProfileActions, ProfileEdit};
pub use profile_list::{ProfileList, ProfileRow, WindowMark};
pub use profile_mutation::ProfileStore;
pub use profile_package::{
    lock_archive, pack_directory, unlock_archive, unpack_to_directory, ProfilePackageController,
};
pub use profile_storage::ProfileStorage;
pub use program_settings::{ProgramSettings, SettingsHost, SettingsPorts, SettingsSource};
pub use project_workspace::{
    Automatic, ProfileBook, ProjectWorkspace, Transition, TransitionHost, WsHost, WsWeak,
};
pub use reliability::{
    cell_address, cell_reference, collect_cell_references, evaluate_formula, format_cell_range,
    load_project, save_project, shift_formula_references, shift_formula_references_at_or_after,
    shift_formula_references_for_column_delete, shift_formula_references_for_row_delete,
    shift_formula_references_in_region, FormulaError, FormulaResult,
};
pub use roi_preview::{
    dismiss, dismiss_all, hide, is_editable, is_visible, set_active_roi_index, show,
    BlockEditorLease, EditableOptions, FirstRoiPresenter, NativeRequest, PreviewLease,
};
pub use run_context::{
    apply as apply_run_context, prepare, process_path, IdleFeature, Preparation, PreparedRun,
    ProcessBinding, RunSession, WorkerContext, WorkerGates,
};
pub use run_resources::{
    Binding, FeatureRef, ResourceContext, ResourceHost, ResourceSession, RunSessionResources,
    Workspace,
};
pub use run_ui::{flush_all_owned, ChromeSlot, RunChrome, RunUiHost, RunUiPublisher, UiRunContext};
pub use runner::{run, RunResult};
pub use screen_pick::{
    accepted_selection, clamp_to_overlay, dialog_near, normalize_drag, roi_on_target,
    selection_client, PixelBox,
};
pub use shutdown::{ShutdownCoordinator, ShutdownHost};
pub use spreadsheet::{BorderPreset, CellKind, CellView, PriceSheet};
pub use tap_mux::{TapFinish, TapMux, DONE, STOPPED};
pub use target_actions::{
    TargetActionHost, TargetActionPorts, TargetRole, TargetSelection, TargetSnapshot,
    TargetWindowActions,
};
pub use target_binding::{BindingCatalog, TargetBinding};
pub use target_details::{
    DetailBindings, DetailData, DetailHost, DetailPorts, DetailRequest, DetailResult, DetailState,
    TargetWindowDetails,
};
pub use trigger_monitor::{TriggerMonitor, TriggerPhase, WatchSession};
pub use update::{CheckMode, ReleaseInfo, UpdateChecker, UpdateController, UpdateHost};
pub use window_chrome::{
    contains, hit_code, logical_client_point, resize_hit, ChromeBounds, ChromeHit, ChromeMessage,
    ChromePorts, ChromeState, WindowChrome,
};
pub use window_pick::{pick_step, PickInput, PickStep, PickWindow};
pub use window_shell::{ShellHost, ShellPorts, WindowShell};
pub use worker_repeat::{
    HoldStateSnapshot, RepeatBudget, RepeatConfig, RepeatOptions, SharedHoldLatch,
    WorkerRepeatController,
};
pub use workspace_editor::{
    preference_key, EditorHost, EditorPanel, EditorProject, Feat, FeatureList, RunVisual, Source,
    WorkspaceEditor,
};
pub use workspace_history::{HistoryHost, HistoryPaths, HistoryScope, WorkspaceHistory};
