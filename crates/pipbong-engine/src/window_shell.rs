//! Close, tray, topmost, and title decisions for the main window.
//!
//! A missing tray keeps a failed close visible. A later close can still hide
//! to the tray. A committed exit does not open the window again. Native tray
//! icons, window frames, and the status timer stay in C++.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

const KEEP_ON_SCREEN: &str =
    "\n현재 내용은 화면에 유지돼요. 저장 위치와 여유 공간을 확인한 뒤 다시 시도해 주세요.";

#[derive(Clone, Default)]
pub struct ShellHost {
    pub hide_auxiliary: Option<Rc<dyn Fn()>>,
    pub save_ui_state: Option<Rc<dyn Fn()>>,
    pub checkpoint: Option<Rc<dyn Fn() -> bool>>,
    pub last_error: Option<Rc<dyn Fn() -> String>>,
    pub warning: Option<Rc<dyn Fn(String)>>,
}

#[derive(Clone, Default)]
pub struct ShellPorts {
    pub tray_available: Option<Rc<dyn Fn() -> bool>>,
    pub tray_visible: Option<Rc<dyn Fn(bool)>>,
    pub notify_tray: Option<Rc<dyn Fn()>>,
    pub topmost: Option<Rc<dyn Fn(bool)>>,
    pub present: Option<Rc<dyn Fn()>>,
    pub set_title: Option<Rc<dyn Fn(&str)>>,
    pub hide_window: Option<Rc<dyn Fn()>>,
    pub set_quit: Option<Rc<dyn Fn(bool)>>,
    pub read_topmost: Option<Rc<dyn Fn() -> bool>>,
    pub write_topmost: Option<Rc<dyn Fn(bool)>>,
    pub set_checkbox: Option<Rc<dyn Fn(bool)>>,
    pub checkbox_checked: Option<Rc<dyn Fn() -> bool>>,
}

struct State {
    close_to_tray: bool,
    has_checkbox: bool,
    has_window: bool,
    explicit_quit: bool,
    closing: bool,
    exit_committed: bool,
    notified: bool,
    timer_armed: bool,
    previous_quit: bool,
    version: String,
    base_title: String,
    transient: String,
    persistent: String,
    host: ShellHost,
    ports: ShellPorts,
}

pub struct WindowShell {
    state: Rc<RefCell<State>>,
    retired: Rc<Cell<bool>>,
    owner: bool,
}

impl Clone for WindowShell {
    fn clone(&self) -> Self {
        Self {
            state: Rc::clone(&self.state),
            retired: Rc::clone(&self.retired),
            owner: false,
        }
    }
}

impl Drop for WindowShell {
    fn drop(&mut self) {
        if !self.owner {
            return;
        }
        self.retired.set(true);
        let (previous, set_quit) = {
            let state = self.state.borrow();
            (state.previous_quit, state.ports.set_quit.clone())
        };
        if let Some(set_quit) = set_quit {
            set_quit(previous);
        }
    }
}

impl WindowShell {
    pub fn new(
        version: &str,
        close_to_tray: bool,
        has_checkbox: bool,
        quit_policy: bool,
        host: ShellHost,
        ports: ShellPorts,
    ) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                close_to_tray,
                has_checkbox,
                has_window: true,
                explicit_quit: false,
                closing: false,
                exit_committed: false,
                notified: false,
                timer_armed: false,
                previous_quit: quit_policy,
                version: version.to_string(),
                base_title: String::new(),
                transient: String::new(),
                persistent: String::new(),
                host,
                ports,
            })),
            retired: Rc::new(Cell::new(false)),
            owner: true,
        }
    }

    pub fn set_close_to_tray(&self, enabled: bool) {
        if self.retired.get() {
            return;
        }
        self.state.borrow_mut().close_to_tray = enabled;
    }

    pub fn explicit_quit(&self) -> bool {
        self.state.borrow().explicit_quit
    }

    pub fn exit_committed(&self) -> bool {
        self.state.borrow().exit_committed
    }

    pub fn status_timer_active(&self) -> bool {
        self.state.borrow().timer_armed
    }

    pub fn apply_close_policy(&self) {
        if self.retired.get() {
            return;
        }
        let (exit_committed, close_to_tray, available, tray_visible, set_quit) = {
            let state = self.state.borrow();
            (
                state.exit_committed,
                state.close_to_tray,
                state.ports.tray_available.clone(),
                state.ports.tray_visible.clone(),
                state.ports.set_quit.clone(),
            )
        };
        let tray = !exit_committed
            && close_to_tray
            && available.as_ref().map(|read| read()).unwrap_or(false);
        if let Some(set_quit) = set_quit {
            set_quit(!tray);
        }
        if let Some(tray_visible) = tray_visible {
            tray_visible(tray);
        }
    }

    pub fn close_window(&self) -> bool {
        if !self.handle_close() {
            return false;
        }
        self.hide_window();
        true
    }

    pub fn handle_close(&self) -> bool {
        if self.retired.get() {
            return false;
        }
        {
            let mut state = self.state.borrow_mut();
            if state.closing {
                return false;
            }
            state.closing = true;
        }
        let accepted = self.finish_close();
        if !self.retired.get() {
            self.state.borrow_mut().closing = false;
        }
        accepted
    }

    pub fn request_quit(&self) {
        if self.retired.get() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            if state.explicit_quit || !state.has_window {
                return;
            }
            state.explicit_quit = true;
        }
        let _accepted = self.close_window();
        if !self.retired.get() {
            self.state.borrow_mut().explicit_quit = false;
        }
    }

    pub fn restore_from_tray(&self) {
        if self.retired.get() {
            return;
        }
        let (committed, present) = {
            let state = self.state.borrow();
            (state.exit_committed, state.ports.present.clone())
        };
        if !committed {
            if let Some(present) = present {
                present();
            }
        }
    }

    pub fn restore_topmost(&self) {
        if self.retired.get() {
            return;
        }
        let (has_checkbox, read, set_checkbox, topmost) = {
            let state = self.state.borrow();
            (
                state.has_checkbox,
                state.ports.read_topmost.clone(),
                state.ports.set_checkbox.clone(),
                state.ports.topmost.clone(),
            )
        };
        let enabled = read.as_ref().map(|read| read()).unwrap_or(false);
        if has_checkbox {
            if let Some(set_checkbox) = set_checkbox {
                set_checkbox(enabled);
            }
        }
        if let Some(topmost) = topmost {
            topmost(enabled);
        }
    }

    pub fn toggle_topmost(&self, enabled: bool) {
        if self.retired.get() {
            return;
        }
        let (topmost, write) = {
            let state = self.state.borrow();
            (
                state.ports.topmost.clone(),
                state.ports.write_topmost.clone(),
            )
        };
        if let Some(topmost) = topmost {
            topmost(enabled);
        }
        if let Some(write) = write {
            write(enabled);
        }
    }

    pub fn shown(&self) {
        if self.retired.get() {
            return;
        }
        let (has_checkbox, checked, topmost) = {
            let state = self.state.borrow();
            (
                state.has_checkbox,
                state.ports.checkbox_checked.clone(),
                state.ports.topmost.clone(),
            )
        };
        if has_checkbox {
            if let Some(checked) = checked {
                if let Some(topmost) = topmost {
                    topmost(checked());
                }
            }
        }
    }

    pub fn set_document(&self, path: &str, modified: bool) {
        if self.retired.get() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            let name = if path.is_empty() {
                "제목 없음".to_string()
            } else {
                file_name(path).to_string()
            };
            let star = if modified { " *" } else { "" };
            state.base_title = format!("PIPBONG {} - {name}{star}", state.version);
        }
        self.refresh_title();
    }

    pub fn transient(&self, message: &str, timeout_ms: i32) {
        if self.retired.get() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.timer_armed = false;
            state.transient = message.to_string();
        }
        self.refresh_title();
        if self.retired.get() {
            return;
        }
        if !message.is_empty() && timeout_ms > 0 {
            self.state.borrow_mut().timer_armed = true;
        }
    }

    pub fn persistent(&self, message: &str) {
        if self.retired.get() {
            return;
        }
        let text = message.trim().to_string();
        {
            let mut state = self.state.borrow_mut();
            if state.persistent == text {
                return;
            }
            state.persistent = text;
        }
        self.refresh_title();
    }

    pub fn clear_transient(&self) {
        if self.retired.get() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.timer_armed = false;
            state.transient.clear();
        }
        self.refresh_title();
    }

    pub fn fire_status_timer(&self) {
        if self.retired.get() {
            return;
        }
        let armed = self.state.borrow().timer_armed;
        if armed {
            self.clear_transient();
        }
    }

    fn finish_close(&self) -> bool {
        let (exit_committed, explicit_quit, close_to_tray, notified, host, ports) = {
            let state = self.state.borrow();
            (
                state.exit_committed,
                state.explicit_quit,
                state.close_to_tray,
                state.notified,
                state.host.clone(),
                state.ports.clone(),
            )
        };
        let available = ports
            .tray_available
            .as_ref()
            .map(|read| read())
            .unwrap_or(false);
        if !exit_committed && !explicit_quit && close_to_tray && available {
            if let Some(tray_visible) = &ports.tray_visible {
                tray_visible(true);
            }
            if self.retired.get() {
                return false;
            }
            if let Some(set_quit) = &ports.set_quit {
                set_quit(false);
            }
            if let Some(hide_auxiliary) = &host.hide_auxiliary {
                hide_auxiliary();
            }
            if self.retired.get() {
                return false;
            }
            if let Some(save_ui_state) = &host.save_ui_state {
                save_ui_state();
            }
            if self.retired.get() {
                return false;
            }
            if let Some(hide_window) = &ports.hide_window {
                hide_window();
            }
            if self.retired.get() {
                return false;
            }
            if !notified {
                self.state.borrow_mut().notified = true;
                if let Some(notify_tray) = &ports.notify_tray {
                    notify_tray();
                }
            }
            return false;
        }
        let saved = host.checkpoint.as_ref().map(|save| save()).unwrap_or(false);
        if !saved {
            if self.retired.get() {
                return false;
            }
            let error = host
                .last_error
                .as_ref()
                .map(|read| read())
                .unwrap_or_default();
            if !error.is_empty() {
                if let Some(warning) = &host.warning {
                    warning(format!("{error}{KEEP_ON_SCREEN}"));
                }
            }
            return false;
        }
        if self.retired.get() {
            return false;
        }
        self.commit_exit();
        true
    }

    fn commit_exit(&self) {
        let (set_quit, tray_visible) = {
            let mut state = self.state.borrow_mut();
            state.exit_committed = true;
            state.timer_armed = false;
            (
                state.ports.set_quit.clone(),
                state.ports.tray_visible.clone(),
            )
        };
        if let Some(set_quit) = set_quit {
            set_quit(true);
        }
        if let Some(tray_visible) = tray_visible {
            tray_visible(false);
        }
    }

    fn hide_window(&self) {
        let hide = self.state.borrow().ports.hide_window.clone();
        if let Some(hide) = hide {
            hide();
        }
    }

    fn refresh_title(&self) {
        let (title, set_title) = {
            let state = self.state.borrow();
            let status = if state.transient.is_empty() {
                state.persistent.clone()
            } else {
                state.transient.clone()
            };
            let title = if status.is_empty() {
                state.base_title.clone()
            } else {
                format!("{} - {status}", state.base_title)
            };
            (title, state.ports.set_title.clone())
        };
        if let Some(set_title) = set_title {
            set_title(&title);
        }
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or("제목 없음")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    fn fail(label: &str) -> bool {
        eprintln!("Window shell FAILED: {label}");
        false
    }

    fn probe() -> bool {
        let available = Rc::new(Cell::new(false));
        let tray = Rc::new(Cell::new(false));
        let quit = Rc::new(Cell::new(true));
        let visible = Rc::new(Cell::new(false));
        let title = Rc::new(RefCell::new(String::new()));
        let save_ok = Rc::new(Cell::new(false));
        let nested = Rc::new(Cell::new(false));
        let nested_rejected = Rc::new(Cell::new(false));
        let notices = Rc::new(Cell::new(0i32));
        let presents = Rc::new(Cell::new(0i32));
        let saves = Rc::new(Cell::new(0i32));
        let hidden = Rc::new(Cell::new(0i32));
        let checkpoints = Rc::new(Cell::new(0i32));
        let warnings = Rc::new(Cell::new(0i32));
        let top_changes = Rc::new(Cell::new(0i32));
        let last_top = Rc::new(Cell::new(false));
        let checked = Rc::new(Cell::new(false));
        let toggles = Rc::new(Cell::new(0i32));
        let stored_top = Rc::new(Cell::new(false));
        let slot: Rc<RefCell<Option<WindowShell>>> = Rc::new(RefCell::new(None));

        let mut host = ShellHost::default();
        let hidden_cb = Rc::clone(&hidden);
        host.hide_auxiliary = Some(Rc::new(move || hidden_cb.set(hidden_cb.get() + 1)));
        let saves_cb = Rc::clone(&saves);
        host.save_ui_state = Some(Rc::new(move || saves_cb.set(saves_cb.get() + 1)));
        let slot_cb = Rc::clone(&slot);
        let nested_cb = Rc::clone(&nested);
        let nested_rejected_cb = Rc::clone(&nested_rejected);
        let checkpoints_cb = Rc::clone(&checkpoints);
        let save_ok_cb = Rc::clone(&save_ok);
        host.checkpoint = Some(Rc::new(move || {
            checkpoints_cb.set(checkpoints_cb.get() + 1);
            if nested_cb.get() {
                let shell = slot_cb.borrow().as_ref().cloned();
                let rejected = shell.map(|shell| !shell.handle_close()).unwrap_or(true);
                nested_rejected_cb.set(rejected);
            }
            save_ok_cb.get()
        }));
        host.last_error = Some(Rc::new(|| "locked".to_string()));
        let warnings_cb = Rc::clone(&warnings);
        host.warning = Some(Rc::new(move |_text| warnings_cb.set(warnings_cb.get() + 1)));

        let mut ports = ShellPorts::default();
        let available_cb = Rc::clone(&available);
        ports.tray_available = Some(Rc::new(move || available_cb.get()));
        let tray_cb = Rc::clone(&tray);
        ports.tray_visible = Some(Rc::new(move |value| tray_cb.set(value)));
        let notices_cb = Rc::clone(&notices);
        ports.notify_tray = Some(Rc::new(move || notices_cb.set(notices_cb.get() + 1)));
        let presents_cb = Rc::clone(&presents);
        let visible_cb = Rc::clone(&visible);
        ports.present = Some(Rc::new(move || {
            presents_cb.set(presents_cb.get() + 1);
            visible_cb.set(true);
        }));
        let top_changes_cb = Rc::clone(&top_changes);
        let last_top_cb = Rc::clone(&last_top);
        ports.topmost = Some(Rc::new(move |value| {
            top_changes_cb.set(top_changes_cb.get() + 1);
            last_top_cb.set(value);
        }));
        let title_cb = Rc::clone(&title);
        ports.set_title = Some(Rc::new(move |value| {
            title_cb.replace(value.to_string());
        }));
        let visible_hide = Rc::clone(&visible);
        ports.hide_window = Some(Rc::new(move || visible_hide.set(false)));
        let quit_cb = Rc::clone(&quit);
        ports.set_quit = Some(Rc::new(move |value| quit_cb.set(value)));
        let stored_read = Rc::clone(&stored_top);
        ports.read_topmost = Some(Rc::new(move || stored_read.get()));
        let stored_write = Rc::clone(&stored_top);
        ports.write_topmost = Some(Rc::new(move |value| stored_write.set(value)));
        let checked_set = Rc::clone(&checked);
        ports.set_checkbox = Some(Rc::new(move |value| checked_set.set(value)));
        let checked_get = Rc::clone(&checked);
        ports.checkbox_checked = Some(Rc::new(move || checked_get.get()));

        let owner = WindowShell::new("0.8.402", true, true, quit.get(), host, ports.clone());
        let shell = owner.clone();
        *slot.borrow_mut() = Some(owner);
        let show = |visible: &Cell<bool>| visible.set(true);

        shell.apply_close_policy();
        show(&visible);
        if tray.get()
            || !quit.get()
            || shell.close_window()
            || !visible.get()
            || checkpoints.get() != 1
            || warnings.get() != 1
        {
            return fail("unavailable tray cannot hide blocked close");
        }
        available.set(true);
        shell.apply_close_policy();
        if !tray.get() || quit.get() {
            return fail("available tray policy");
        }
        shell.request_quit();
        if !visible.get()
            || checkpoints.get() != 2
            || warnings.get() != 2
            || shell.explicit_quit()
            || shell.exit_committed()
            || !tray.get()
        {
            return fail("failed explicit exit retains restore surface and clears intent");
        }
        if shell.close_window()
            || visible.get()
            || checkpoints.get() != 2
            || saves.get() != 1
            || hidden.get() != 1
            || notices.get() != 1
        {
            return fail("X after failed exit returns to tray");
        }
        shell.restore_from_tray();
        if !visible.get() || presents.get() != 1 {
            return fail("restore port");
        }
        let _closed = shell.close_window();
        shell.restore_from_tray();
        if notices.get() != 1 || saves.get() != 2 || hidden.get() != 2 {
            return fail("single tray notice");
        }
        available.set(false);
        shell.apply_close_policy();
        if tray.get()
            || !quit.get()
            || shell.close_window()
            || !visible.get()
            || checkpoints.get() != 3
        {
            return fail("tray loss falls back to checkpoint");
        }
        stored_top.set(true);
        shell.restore_topmost();
        if !checked.get() || !last_top.get() || toggles.get() != 0 || top_changes.get() != 1 {
            return fail("topmost restore blocks user signal");
        }
        checked.set(false);
        toggles.set(toggles.get() + 1);
        shell.toggle_topmost(false);
        shell.shown();
        if last_top.get() || stored_top.get() || top_changes.get() != 3 || toggles.get() != 1 {
            return fail("topmost persistence and shown reapply");
        }
        shell.set_document("C:/fixture/demo.json", true);
        shell.persistent("  running  ");
        shell.transient("temporary", 10);
        if !title.borrow().ends_with("demo.json * - temporary") {
            return fail("transient title precedence");
        }
        shell.fire_status_timer();
        if shell.status_timer_active() || !title.borrow().ends_with("demo.json * - running") {
            return fail("real timer restores persistent status");
        }
        shell.transient("indefinite", 0);
        shell.persistent("new persistent");
        shell.set_document("", false);
        if !title.borrow().ends_with("제목 없음 - indefinite") || shell.status_timer_active() {
            return fail("title update preserves indefinite status");
        }
        shell.clear_transient();
        if !title.borrow().ends_with("제목 없음 - new persistent") {
            return fail("clear transient reveals current persistent");
        }
        available.set(true);
        shell.apply_close_policy();
        save_ok.set(true);
        nested.set(true);
        shell.request_quit();
        if visible.get()
            || tray.get()
            || !quit.get()
            || !nested_rejected.get()
            || checkpoints.get() != 4
            || !shell.exit_committed()
        {
            return fail("accepted explicit exit commits quit policy after one checkpoint");
        }
        shell.restore_from_tray();
        if presents.get() != 2 {
            return fail("committed exit cannot reopen");
        }
        {
            let life: Rc<RefCell<Option<WindowShell>>> = Rc::new(RefCell::new(None));
            let life_drop = Rc::clone(&life);
            let mut disposable_ports = ShellPorts::default();
            disposable_ports.set_title = Some(Rc::new(move |_title| {
                life_drop.borrow_mut().take();
            }));
            disposable_ports.set_quit = Some(Rc::new({
                let quit = Rc::clone(&quit);
                move |value| quit.set(value)
            }));
            let disposable = WindowShell::new(
                "0.8.402",
                true,
                false,
                quit.get(),
                ShellHost::default(),
                disposable_ports,
            );
            let handle = disposable.clone();
            *life.borrow_mut() = Some(disposable);
            handle.transient("delete during title publication", 10);
            if life.borrow().is_some() || handle.status_timer_active() {
                return fail("title callback lifetime");
            }
        }
        true
    }

    #[test]
    fn window_shell_matches_scripted_probe() {
        assert!(probe());
    }
}
