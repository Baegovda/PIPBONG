//! Program settings publish cached values even when a save fails, and restart
//! only after one successful elevated handoff. A changed profile or a deleted
//! owner stops the pass. The dialog, registry, and process launch stay C++.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

const STALE: &str = "프로필이 바뀌었어요. 설정 창을 다시 열어 현재 설정을 확인해 주세요.";
const SAVE_FAILED: &str =
    "현재 적용된 설정을 저장하지 못했어요. 저장 위치와 여유 공간을 확인한 뒤 다시 시도해 주세요.";
const LAUNCH_FAILED: &str = "관리자 권한으로 다시 시작하지 못했어요.";

#[derive(Clone, Default, PartialEq, Eq)]
pub struct SettingsSource {
    pub project: usize,
    pub owner: String,
    pub generation: u64,
}

#[derive(Clone, Default)]
pub struct SettingsHost {
    pub allowed: Option<Rc<dyn Fn() -> bool>>,
    pub source: Option<Rc<dyn Fn() -> SettingsSource>>,
    pub save_profile: Option<Rc<dyn Fn() -> bool>>,
    pub worker: Option<Rc<dyn Fn()>>,
    pub close_policy: Option<Rc<dyn Fn()>>,
    pub update_policy: Option<Rc<dyn Fn()>>,
    pub log_limit: Option<Rc<dyn Fn()>>,
    pub handoff: Option<Rc<dyn Fn(&dyn Fn() -> bool) -> bool>>,
    pub last_error: Option<Rc<dyn Fn() -> String>>,
    pub quit: Option<Rc<dyn Fn()>>,
}

#[derive(Clone, Default)]
pub struct SettingsPorts {
    pub edit: Option<Rc<dyn Fn(&dyn Fn() -> bool) -> bool>>,
    pub sync: Option<Rc<dyn Fn() -> bool>>,
    pub elevated: Option<Rc<dyn Fn() -> bool>>,
    pub confirm_restart: Option<Rc<dyn Fn() -> bool>>,
    pub launch_elevated: Option<Rc<dyn Fn() -> bool>>,
    pub warning: Option<Rc<dyn Fn(&str)>>,
}

struct State {
    busy: bool,
    hotkeys_blocked: bool,
    admin: bool,
    host: SettingsHost,
    ports: SettingsPorts,
}

#[derive(Clone)]
pub struct ProgramSettings {
    state: Rc<RefCell<State>>,
}

struct BusyGuard {
    weak: Weak<RefCell<State>>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if let Some(state) = self.weak.upgrade() {
            state.borrow_mut().busy = false;
        }
    }
}

struct HotkeyGuard {
    weak: Weak<RefCell<State>>,
}

impl Drop for HotkeyGuard {
    fn drop(&mut self) {
        if let Some(state) = self.weak.upgrade() {
            state.borrow_mut().hotkeys_blocked = false;
        }
    }
}

impl ProgramSettings {
    pub fn new(host: SettingsHost, ports: SettingsPorts) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                busy: false,
                hotkeys_blocked: false,
                admin: false,
                host,
                ports,
            })),
        }
    }

    pub fn busy(&self) -> bool {
        self.state.borrow().busy
    }

    pub fn hotkeys_blocked(&self) -> bool {
        self.state.borrow().hotkeys_blocked
    }

    pub fn set_admin_requested(&self, admin: bool) {
        self.state.borrow_mut().admin = admin;
    }

    pub fn open(&self) {
        open_detached(&Rc::downgrade(&self.state));
    }
}

fn open_detached(weak: &Weak<RefCell<State>>) {
    let (host, ports) = {
        let Some(state) = weak.upgrade() else {
            return;
        };
        let state = state.borrow();
        if state.busy {
            return;
        }
        (state.host.clone(), state.ports.clone())
    };
    if let Some(allowed) = &host.allowed {
        if !allowed() {
            return;
        }
    }
    {
        let Some(state) = weak.upgrade() else {
            return;
        };
        state.borrow_mut().busy = true;
    }
    let _busy = BusyGuard { weak: weak.clone() };
    {
        let Some(state) = weak.upgrade() else {
            return;
        };
        state.borrow_mut().hotkeys_blocked = true;
    }
    let _hotkeys = HotkeyGuard { weak: weak.clone() };
    let source = host.source.as_ref().map(|read| read()).unwrap_or_default();
    if weak.upgrade().is_none() {
        return;
    }
    let current = current_check(weak, &host, source);
    let accepted = ports
        .edit
        .as_ref()
        .map(|edit| edit(current.as_ref()))
        .unwrap_or(false);
    if weak.upgrade().is_none() {
        return;
    }
    if !current() {
        if let Some(warning) = &ports.warning {
            warning(STALE);
        }
        return;
    }
    if !accepted {
        return;
    }
    let profile_saved = host
        .save_profile
        .as_ref()
        .map(|save| save())
        .unwrap_or(false);
    if !current() {
        return;
    }
    let settings_saved = ports.sync.as_ref().map(|sync| sync()).unwrap_or(false);
    if !current() {
        return;
    }
    for apply in [
        &host.worker,
        &host.close_policy,
        &host.update_policy,
        &host.log_limit,
    ] {
        if let Some(apply) = apply {
            apply();
        }
        if !current() {
            return;
        }
    }
    if !profile_saved || !settings_saved {
        if let Some(warning) = &ports.warning {
            warning(SAVE_FAILED);
        }
        return;
    }
    let Some(state) = weak.upgrade() else {
        return;
    };
    let admin = state.borrow().admin;
    drop(state);
    if !admin {
        return;
    }
    let Some(elevated) = &ports.elevated else {
        return;
    };
    if elevated() {
        return;
    }
    if !current() {
        return;
    }
    let Some(confirm) = &ports.confirm_restart else {
        return;
    };
    if !confirm() || !current() {
        return;
    }
    let launch = ports.launch_elevated.clone();
    let launched = host
        .handoff
        .as_ref()
        .map(|handoff| handoff(&|| launch.as_ref().map(|start| start()).unwrap_or(false)));
    if weak.upgrade().is_none() {
        return;
    }
    if launched != Some(true) {
        let error = host
            .last_error
            .as_ref()
            .map(|read| read())
            .unwrap_or_default();
        if weak.upgrade().is_some() {
            if let Some(warning) = &ports.warning {
                if error.is_empty() {
                    warning(LAUNCH_FAILED);
                } else {
                    warning(&error);
                }
            }
        }
        return;
    }
    if let Some(quit) = &host.quit {
        quit();
    }
}

fn current_check(
    weak: &Weak<RefCell<State>>,
    host: &SettingsHost,
    source: SettingsSource,
) -> Rc<dyn Fn() -> bool> {
    let weak = weak.clone();
    let read = host.source.clone();
    Rc::new(move || {
        if weak.upgrade().is_none() {
            return false;
        }
        let value = read.as_ref().map(|read| read()).unwrap_or_default();
        if weak.upgrade().is_none() {
            return false;
        }
        source.project == value.project
            && source.owner == value.owner
            && source.generation == value.generation
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Fix {
        settings: RefCell<Option<ProgramSettings>>,
        calls: RefCell<Vec<&'static str>>,
        edits: Cell<i32>,
        warnings: Cell<i32>,
        quits: Cell<i32>,
        starts: Cell<i32>,
        generation: Cell<u64>,
        allowed: Cell<bool>,
        accept: Cell<bool>,
        profile: Cell<bool>,
        disk: Cell<bool>,
        elevated: Cell<bool>,
        confirm: Cell<bool>,
        launch: Cell<bool>,
        guarded: Cell<bool>,
        edit_action: RefCell<Option<Rc<dyn Fn()>>>,
        apply_action: RefCell<Option<Rc<dyn Fn()>>>,
    }

    fn fail(label: &str) -> bool {
        eprintln!("Program settings FAILED: {label}");
        false
    }

    fn source_of(fix: &Fix) -> SettingsSource {
        SettingsSource {
            project: 1,
            owner: "owner".to_string(),
            generation: fix.generation.get(),
        }
    }

    fn install(fix: &Rc<Fix>) {
        let host = SettingsHost {
            allowed: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.allowed.get())
            }),
            source: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || source_of(&fix))
            }),
            save_profile: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || {
                    fix.calls.borrow_mut().push("profile");
                    fix.profile.get()
                })
            }),
            worker: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || {
                    fix.calls.borrow_mut().push("worker");
                    if let Some(action) = fix.apply_action.borrow().clone() {
                        action();
                    }
                })
            }),
            close_policy: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.calls.borrow_mut().push("close"))
            }),
            update_policy: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.calls.borrow_mut().push("update"))
            }),
            log_limit: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.calls.borrow_mut().push("log"))
            }),
            handoff: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |start| {
                    fix.calls.borrow_mut().push("handoff");
                    start()
                })
            }),
            last_error: Some(Rc::new(|| "handoff failed".to_string())),
            quit: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.quits.set(fix.quits.get() + 1))
            }),
        };
        let ports = SettingsPorts {
            edit: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |current| {
                    fix.edits.set(fix.edits.get() + 1);
                    let blocked = fix
                        .settings
                        .borrow()
                        .as_ref()
                        .map(|settings| settings.hotkeys_blocked())
                        .unwrap_or(false);
                    fix.guarded.set(blocked && current());
                    if let Some(action) = fix.edit_action.borrow().clone() {
                        action();
                    }
                    fix.accept.get()
                })
            }),
            sync: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || {
                    fix.calls.borrow_mut().push("disk");
                    fix.disk.get()
                })
            }),
            elevated: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.elevated.get())
            }),
            confirm_restart: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.confirm.get())
            }),
            launch_elevated: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || {
                    fix.starts.set(fix.starts.get() + 1);
                    fix.launch.get()
                })
            }),
            warning: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_| fix.warnings.set(fix.warnings.get() + 1))
            }),
        };
        *fix.settings.borrow_mut() = Some(ProgramSettings::new(host, ports));
    }

    fn fresh() -> Rc<Fix> {
        let fix = Rc::new(Fix {
            settings: RefCell::new(None),
            calls: RefCell::new(Vec::new()),
            edits: Cell::new(0),
            warnings: Cell::new(0),
            quits: Cell::new(0),
            starts: Cell::new(0),
            generation: Cell::new(1),
            allowed: Cell::new(true),
            accept: Cell::new(true),
            profile: Cell::new(true),
            disk: Cell::new(true),
            elevated: Cell::new(true),
            confirm: Cell::new(false),
            launch: Cell::new(true),
            guarded: Cell::new(false),
            edit_action: RefCell::new(None),
            apply_action: RefCell::new(None),
        });
        install(&fix);
        fix
    }

    fn open(fix: &Fix) {
        let settings = fix.settings.borrow().clone();
        if let Some(settings) = settings {
            settings.open();
        }
    }

    const APPLY: [&str; 6] = ["profile", "disk", "worker", "close", "update", "log"];

    #[test]
    fn program_settings_matches_scripted_probe() {
        assert!(probe());
    }

    fn probe() -> bool {
        {
            let fix = fresh();
            fix.allowed.set(false);
            open(&fix);
            if fix.edits.get() != 0 {
                return fail("blocked open");
            }
            fix.allowed.set(true);
            fix.accept.set(false);
            open(&fix);
            if fix.edits.get() != 1
                || !fix.guarded.get()
                || !fix.calls.borrow().is_empty()
                || fix
                    .settings
                    .borrow()
                    .as_ref()
                    .map(|settings| settings.busy())
                    .unwrap_or(true)
            {
                return fail("cancel and hotkey scope");
            }
            fix.accept.set(true);
            let reenter = Rc::clone(&fix);
            *fix.edit_action.borrow_mut() = Some(Rc::new(move || open(&reenter)));
            open(&fix);
            if fix.edits.get() != 2 || fix.calls.borrow().as_slice() != APPLY {
                return fail("coherent apply order / reentry");
            }
            if fix
                .settings
                .borrow()
                .as_ref()
                .map(|settings| settings.busy())
                .unwrap_or(true)
            {
                return fail("coherent apply order / reentry");
            }
        }
        {
            let fix = fresh();
            let bump = Rc::clone(&fix);
            *fix.edit_action.borrow_mut() = Some(Rc::new(move || {
                bump.generation.set(bump.generation.get() + 1);
            }));
            open(&fix);
            if !fix.calls.borrow().is_empty() || fix.warnings.get() != 1 {
                return fail("stale modal owner");
            }
        }
        for profile_failure in [false, true] {
            let fix = fresh();
            fix.profile.set(!profile_failure);
            fix.disk.set(profile_failure);
            open(&fix);
            if fix.warnings.get() != 1
                || fix.calls.borrow().len() != 6
                || fix.quits.get() != 0
                || fix.starts.get() != 0
            {
                return fail(
                    "profile/global persistence failure still publishes cached values but cannot restart",
                );
            }
        }
        {
            let fix = fresh();
            let bump = Rc::clone(&fix);
            *fix.apply_action.borrow_mut() = Some(Rc::new(move || {
                bump.generation.set(bump.generation.get() + 1);
            }));
            open(&fix);
            if fix.calls.borrow().as_slice() != ["profile", "disk", "worker"] {
                return fail("owner replacement during application");
            }
        }
        {
            let fix = fresh();
            let slot = Rc::clone(&fix);
            *fix.apply_action.borrow_mut() = Some(Rc::new(move || {
                slot.settings.borrow_mut().take();
            }));
            let weak = Rc::downgrade(&fix.settings.borrow().as_ref().unwrap().state);
            open_detached(&weak);
            if fix.settings.borrow().is_some()
                || fix.calls.borrow().as_slice() != ["profile", "disk", "worker"]
            {
                return fail("deletion during runtime application");
            }
        }
        {
            let fix = fresh();
            let slot = Rc::clone(&fix);
            *fix.edit_action.borrow_mut() = Some(Rc::new(move || {
                slot.settings.borrow_mut().take();
            }));
            let weak = Rc::downgrade(&fix.settings.borrow().as_ref().unwrap().state);
            open_detached(&weak);
            if fix.settings.borrow().is_some() || !fix.calls.borrow().is_empty() {
                return fail("deletion during modal");
            }
        }
        {
            let fix = fresh();
            fix.settings
                .borrow()
                .as_ref()
                .unwrap()
                .set_admin_requested(true);
            fix.elevated.set(false);
            open(&fix);
            if fix.starts.get() != 0 || fix.quits.get() != 0 {
                return fail("declined elevation remains usable");
            }
            fix.confirm.set(true);
            fix.launch.set(false);
            open(&fix);
            if fix.starts.get() != 1 || fix.quits.get() != 0 || fix.warnings.get() != 1 {
                return fail("cancelled launcher no quit");
            }
            fix.launch.set(true);
            open(&fix);
            if fix.starts.get() != 2 || fix.quits.get() != 1 {
                return fail("successful handoff quits once");
            }
        }
        true
    }
}
