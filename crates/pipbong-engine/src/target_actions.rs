//! User-started window picking. The workspace still owns the saved binding.
//! Real hooks, window lists, and highlight overlays stay in C++.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

thread_local! {
    pub(super) static HOTKEY_BLOCKS: Cell<i32> = Cell::new(0);
}

pub(super) struct FeatureHotkeyScope;

impl FeatureHotkeyScope {
    fn new() -> Self {
        HOTKEY_BLOCKS.with(|count| count.set(count.get() + 1));
        Self
    }
}

impl Drop for FeatureHotkeyScope {
    fn drop(&mut self) {
        HOTKEY_BLOCKS.with(|count| count.set(count.get() - 1));
    }
}

const NO_PROJECT: &str = "프로젝트를 먼저 열어 주세요.";
const DEFAULT_PROFILE: &str = "전역 기본 프로필은 타겟을 지정할 수 없습니다.";
const WINDOWS_ONLY: &str = "타겟 지정은 Windows에서만 지원됩니다.";
const PICK_MAIN: &str = "메인 창을 클릭하세요. 우클릭 또는 Esc로 취소";
const PICK_SUB: &str = "서브 창을 클릭하세요. 우클릭 또는 Esc로 취소";
const PICK_CANCELLED: &str = "타겟 지정이 취소되었습니다.";
const DOCUMENT_CHANGED: &str = "프로필이나 프로젝트가 바뀌었어요. 타겟을 다시 선택해 주세요.";
const WINDOW_REPLACED: &str =
    "선택한 창이 닫혔거나 다른 프로그램으로 바뀌었어요. 다시 선택해 주세요.";
const CHECKPOINT_FAILED: &str = "현재 내용을 보관하지 못해 타겟 지정을 중단했어요.";
const CHANGED_DURING: &str = "선택 중 프로젝트나 창이 바뀌었어요. 타겟을 다시 선택해 주세요.";
const TITLE_UNREADABLE: &str = "창 제목을 읽을 수 없어요. 다른 창을 선택해 주세요.";
const COMMIT_MISSING: &str = "타겟 저장 기능을 사용할 수 없어요.";
const MAIN_BOUND: &str = "메인 창을 지정했습니다.";
const SUB_BOUND: &str = "서브 창을 지정했습니다.";
const MAIN_MISSING: &str = "메인 창이 지정되지 않았습니다.";
const SUB_MISSING: &str = "서브 창이 지정되지 않았습니다. 먼저 지정 또는 서브 목록에서 선택하세요.";
const WINDOW_NOT_FOUND: &str =
    "연결된 창을 찾을 수 없어요. 해당 프로그램이 실행 중인지 확인해 주세요.";
const MAIN_SHOWN: &str = "메인 창을 표시했습니다.";
const SUB_SHOWN: &str = "서브 창을 표시했습니다.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetRole {
    Main,
    Sub,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSelection {
    pub hwnd: u64,
    pub title: String,
    pub process_path: String,
    pub process_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetSnapshot {
    pub profile_id: String,
    pub main_title: String,
    pub sub_title: String,
    pub main_process_path: String,
    pub sub_process_path: String,
    pub generation: u64,
    pub global_default: bool,
    pub preferred: u64,
}

type Completion = Rc<dyn Fn(Option<TargetSelection>)>;

#[derive(Clone)]
pub struct TargetActionPorts {
    pub pick: Option<Rc<dyn Fn(TargetRole, Completion)>>,
    pub cancel: Option<Rc<dyn Fn()>>,
    pub list: Option<Rc<dyn Fn(&TargetSnapshot, TargetRole) -> Option<TargetSelection>>>,
    pub read: Option<Rc<dyn Fn(u64) -> Option<TargetSelection>>>,
    pub find: Option<Rc<dyn Fn(&str, &str) -> u64>>,
    pub flash: Option<Rc<dyn Fn(&TargetSelection, TargetRole, bool) -> bool>>,
}

#[derive(Clone)]
pub struct TargetActionHost {
    pub snapshot: Option<Rc<dyn Fn() -> TargetSnapshot>>,
    pub blocked: Option<Rc<dyn Fn(bool) -> String>>,
    pub checkpoint: Option<Rc<dyn Fn() -> bool>>,
    pub commit: Option<Rc<dyn Fn(&TargetSnapshot, TargetRole, &TargetSelection) -> String>>,
    pub committed: Option<Rc<dyn Fn(&TargetSelection, TargetRole)>>,
    pub persistent: Option<Rc<dyn Fn(String)>>,
    pub status: Option<Rc<dyn Fn(String)>>,
    pub warning: Option<Rc<dyn Fn(String)>>,
}

struct Wave {
    installed: TargetSnapshot,
    value: TargetSelection,
    role: TargetRole,
}

struct State {
    ports: TargetActionPorts,
    host: TargetActionHost,
    sequence: u64,
    pending: bool,
    gate: Option<FeatureHotkeyScope>,
    waves: Vec<Wave>,
}

pub struct TargetWindowActions {
    state: Rc<RefCell<State>>,
}

impl TargetWindowActions {
    pub fn new(ports: TargetActionPorts, host: TargetActionHost) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                ports,
                host,
                sequence: 0,
                pending: false,
                gate: None,
                waves: Vec::new(),
            })),
        }
    }

    pub fn pending(&self) -> bool {
        self.state.borrow().pending
    }

    pub fn cancel(&self) {
        cancel_state(&self.state);
    }

    pub fn drain_waves(&self) {
        let waves = {
            let mut state = self.state.borrow_mut();
            std::mem::take(&mut state.waves)
        };
        for wave in waves {
            run_wave(&self.state, wave);
        }
    }

    pub fn pick(&self, role: TargetRole, from_list: bool) {
        let pending = self.state.borrow().pending;
        if pending {
            self.cancel();
        }
        let reason = blocked(&self.state, true);
        if !reason.is_empty() {
            self.status(reason);
            return;
        }
        let ports = self.state.borrow().ports.clone();
        if (from_list && ports.list.is_none()) || (!from_list && ports.pick.is_none()) {
            self.warning(WINDOWS_ONLY.to_string());
            return;
        }
        let Some(source) = snapshot(&self.state) else {
            return;
        };
        let sequence = {
            let mut state = self.state.borrow_mut();
            state.sequence += 1;
            state.pending = true;
            state.gate = Some(FeatureHotkeyScope::new());
            state.sequence
        };
        if from_list {
            let list = ports.list.unwrap();
            let selected = list(&source, role);
            finish(
                &Rc::downgrade(&self.state),
                sequence,
                source,
                role,
                true,
                selected,
            );
        } else {
            let prompt = if role == TargetRole::Sub {
                PICK_SUB
            } else {
                PICK_MAIN
            };
            self.persistent(prompt.to_string());
            let weak = Rc::downgrade(&self.state);
            let pick = ports.pick.unwrap();
            let source = source.clone();
            pick(
                role,
                Rc::new(move |selected| {
                    finish(&weak, sequence, source.clone(), role, false, selected);
                }),
            );
        }
    }

    pub fn show(&self, role: TargetRole) {
        let reason = blocked(&self.state, false);
        if !reason.is_empty() {
            self.status(reason);
            return;
        }
        let Some(current) = snapshot(&self.state) else {
            return;
        };
        let (title, path) = match role {
            TargetRole::Sub => (&current.sub_title, &current.sub_process_path),
            TargetRole::Main => (&current.main_title, &current.main_process_path),
        };
        if title.is_empty() {
            self.status(
                if role == TargetRole::Sub {
                    SUB_MISSING
                } else {
                    MAIN_MISSING
                }
                .to_string(),
            );
            return;
        }
        let ports = self.state.borrow().ports.clone();
        let hwnd = ports
            .find
            .as_ref()
            .map(|find| find(title, path))
            .unwrap_or(0);
        let live = ports.read.as_ref().and_then(|read| read(hwnd));
        let path_matches = live
            .as_ref()
            .is_some_and(|live| path.is_empty() || path.eq_ignore_ascii_case(&live.process_path));
        if !path_matches {
            self.warning(WINDOW_NOT_FOUND.to_string());
            return;
        }
        let live = live.unwrap();
        if ports
            .flash
            .as_ref()
            .is_some_and(|flash| flash(&live, role, false))
        {
            self.status(
                if role == TargetRole::Sub {
                    SUB_SHOWN
                } else {
                    MAIN_SHOWN
                }
                .to_string(),
            );
        }
    }

    fn status(&self, text: String) {
        let host = self.state.borrow().host.status.clone();
        if let Some(status) = host {
            status(text);
        }
    }

    fn warning(&self, text: String) {
        let host = self.state.borrow().host.warning.clone();
        if let Some(warning) = host {
            warning(text);
        }
    }

    fn persistent(&self, text: String) {
        let host = self.state.borrow().host.persistent.clone();
        if let Some(persistent) = host {
            persistent(text);
        }
    }
}

impl Drop for TargetWindowActions {
    fn drop(&mut self) {
        if Rc::strong_count(&self.state) == 1 {
            cancel_state(&self.state);
        }
    }
}

fn cancel_state(state: &Rc<RefCell<State>>) {
    let (active, cancel, persistent) = {
        let mut state = state.borrow_mut();
        let active = state.pending;
        state.pending = false;
        state.sequence += 1;
        state.gate = None;
        (
            active,
            state.ports.cancel.clone(),
            state.host.persistent.clone(),
        )
    };
    if active {
        if let Some(cancel) = cancel {
            cancel();
        }
        if let Some(persistent) = persistent {
            persistent(String::new());
        }
    }
}

fn snapshot(state: &Rc<RefCell<State>>) -> Option<TargetSnapshot> {
    let read = state.borrow().host.snapshot.clone();
    read.map(|read| read())
}

fn blocked(state: &Rc<RefCell<State>>, changing: bool) -> String {
    let read = state.borrow().host.snapshot.clone();
    let Some(read) = read else {
        return NO_PROJECT.to_string();
    };
    if read().global_default {
        return DEFAULT_PROFILE.to_string();
    }
    let reason = state.borrow().host.blocked.clone();
    reason.map(|reason| reason(changing)).unwrap_or_default()
}

fn same_document(state: &Rc<RefCell<State>>, source: &TargetSnapshot) -> bool {
    let Some(current) = snapshot(state) else {
        return false;
    };
    !current.global_default
        && current.profile_id == source.profile_id
        && current.generation == source.generation
}

fn same_process(expected: &TargetSelection, actual: &TargetSelection) -> bool {
    expected.hwnd == actual.hwnd
        && (expected.process_id == 0 || expected.process_id == actual.process_id)
        && (expected.process_path.is_empty()
            || expected
                .process_path
                .eq_ignore_ascii_case(&actual.process_path))
}

fn finish(
    weak: &Weak<RefCell<State>>,
    sequence: u64,
    source: TargetSnapshot,
    role: TargetRole,
    from_list: bool,
    selected: Option<TargetSelection>,
) {
    let Some(state) = weak.upgrade() else {
        return;
    };
    let (host, ports) = {
        let mut state = state.borrow_mut();
        if !state.pending || sequence != state.sequence {
            return;
        }
        state.pending = false;
        state.gate = None;
        (state.host.clone(), state.ports.clone())
    };
    if let Some(persistent) = host.persistent.clone() {
        persistent(String::new());
    }
    let Some(selected) = selected else {
        if !from_list {
            if let Some(status) = host.status.clone() {
                status(PICK_CANCELLED.to_string());
            }
        }
        return;
    };
    let reason = blocked(&state, true);
    if !reason.is_empty() {
        if let Some(status) = host.status.clone() {
            status(reason);
        }
        return;
    }
    if !same_document(&state, &source) {
        if let Some(warning) = host.warning.clone() {
            warning(DOCUMENT_CHANGED.to_string());
        }
        return;
    }
    let live = ports.read.as_ref().and_then(|read| read(selected.hwnd));
    if !live
        .as_ref()
        .is_some_and(|live| same_process(&selected, live))
    {
        if let Some(warning) = host.warning.clone() {
            warning(WINDOW_REPLACED.to_string());
        }
        return;
    }
    let live = live.unwrap();
    drop(state);
    let saved = host
        .checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint())
        .unwrap_or(true);
    let Some(state) = weak.upgrade() else {
        return;
    };
    if state.borrow().sequence != sequence {
        return;
    }
    if !saved {
        if let Some(warning) = host.warning.clone() {
            warning(CHECKPOINT_FAILED.to_string());
        }
        return;
    }
    let reason = blocked(&state, true);
    if !reason.is_empty() {
        if let Some(status) = host.status.clone() {
            status(reason);
        }
        return;
    }
    let checked = ports.read.as_ref().and_then(|read| read(live.hwnd));
    if !same_document(&state, &source)
        || !checked
            .as_ref()
            .is_some_and(|checked| same_process(&live, checked))
    {
        if let Some(warning) = host.warning.clone() {
            warning(CHANGED_DURING.to_string());
        }
        return;
    }
    let mut value = checked.unwrap();
    if value.title.trim().is_empty() {
        value.title = selected.title;
    }
    value.title = value.title.trim().to_string();
    if value.title.is_empty() {
        if let Some(warning) = host.warning.clone() {
            warning(TITLE_UNREADABLE.to_string());
        }
        return;
    }
    let Some(commit) = host.commit.clone() else {
        if let Some(warning) = host.warning.clone() {
            warning(COMMIT_MISSING.to_string());
        }
        return;
    };
    let error = commit(&source, role, &value);
    if !error.is_empty() {
        if let Some(warning) = host.warning.clone() {
            warning(error);
        }
        return;
    }
    if let Some(committed) = host.committed.clone() {
        committed(&value, role);
    }
    if let Some(status) = host.status.clone() {
        status(
            if role == TargetRole::Sub {
                SUB_BOUND
            } else {
                MAIN_BOUND
            }
            .to_string(),
        );
    }
    let Some(state) = weak.upgrade() else {
        return;
    };
    if state.borrow().sequence != sequence {
        return;
    }
    let Some(installed) = snapshot(&state) else {
        return;
    };
    state.borrow_mut().waves.push(Wave {
        installed,
        value,
        role,
    });
}

fn run_wave(state: &Rc<RefCell<State>>, wave: Wave) {
    if !same_document(state, &wave.installed) || !blocked(state, false).is_empty() {
        return;
    }
    let Some(current) = snapshot(state) else {
        return;
    };
    let title = match wave.role {
        TargetRole::Sub => &current.sub_title,
        TargetRole::Main => &current.main_title,
    };
    if title != &wave.value.title {
        return;
    }
    let ports = state.borrow().ports.clone();
    let live = ports.read.as_ref().and_then(|read| read(wave.value.hwnd));
    if let Some(live) = live.as_ref() {
        if same_process(&wave.value, live) {
            if let Some(flash) = ports.flash.as_ref() {
                flash(live, wave.role, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{Completion, FeatureHotkeyScope, HOTKEY_BLOCKS};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    struct Fix {
        actions: RefCell<Option<TargetWindowActions>>,
        source: RefCell<TargetSnapshot>,
        picked: TargetSelection,
        live: RefCell<TargetSelection>,
        completions: RefCell<Vec<Completion>>,
        persistent: RefCell<String>,
        warnings: RefCell<Vec<String>>,
        attempts: Cell<i32>,
        commits: Cell<i32>,
        flashes: Cell<i32>,
        cancels: Cell<i32>,
        gate_observed: Cell<bool>,
        readable: Cell<bool>,
        checkpoint: Cell<bool>,
        error: RefCell<String>,
        flashed_role: Cell<Option<TargetRole>>,
        found_title: RefCell<String>,
        found_path: RefCell<String>,
        during_checkpoint: RefCell<Option<Rc<dyn Fn()>>>,
    }

    struct ResetGate;
    impl Drop for ResetGate {
        fn drop(&mut self) {
            HOTKEY_BLOCKS.with(|count| count.set(0));
        }
    }

    fn fail(label: &str) -> bool {
        eprintln!("Target actions FAILED: {label}");
        false
    }

    fn hotkeys_blocked() -> bool {
        HOTKEY_BLOCKS.with(|count| count.get() > 0)
    }

    fn picked() -> TargetSelection {
        TargetSelection {
            hwnd: 1,
            title: "New".to_string(),
            process_path: "new.exe".to_string(),
            process_id: 42,
        }
    }

    fn initial_source() -> TargetSnapshot {
        TargetSnapshot {
            profile_id: "one".to_string(),
            main_title: "Old".to_string(),
            sub_title: "OldSub".to_string(),
            main_process_path: "old.exe".to_string(),
            sub_process_path: "old-sub.exe".to_string(),
            generation: 7,
            global_default: false,
            preferred: 99,
        }
    }

    fn install(fix: &Rc<Fix>) {
        let ports = TargetActionPorts {
            pick: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_role, done| {
                    fix.gate_observed.set(hotkeys_blocked());
                    fix.completions.borrow_mut().push(done);
                })
            }),
            cancel: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.cancels.set(fix.cancels.get() + 1))
            }),
            list: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_source, _role| {
                    fix.gate_observed.set(hotkeys_blocked());
                    Some(fix.picked.clone())
                })
            }),
            read: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_hwnd| {
                    if fix.readable.get() {
                        Some(fix.live.borrow().clone())
                    } else {
                        None
                    }
                })
            }),
            find: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |title, path| {
                    *fix.found_title.borrow_mut() = title.to_string();
                    *fix.found_path.borrow_mut() = path.to_string();
                    fix.live.borrow().hwnd
                })
            }),
            flash: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_selection, role, _wave| {
                    fix.flashes.set(fix.flashes.get() + 1);
                    fix.flashed_role.set(Some(role));
                    true
                })
            }),
        };
        let host = TargetActionHost {
            snapshot: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || fix.source.borrow().clone())
            }),
            blocked: Some(Rc::new(|_changing| {
                if hotkeys_blocked() {
                    "blocked".to_string()
                } else {
                    String::new()
                }
            })),
            checkpoint: Some({
                let fix = Rc::clone(fix);
                Rc::new(move || {
                    let action = fix.during_checkpoint.borrow().clone();
                    if let Some(action) = action {
                        action();
                    }
                    fix.checkpoint.get()
                })
            }),
            commit: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_source, role, value| {
                    fix.attempts.set(fix.attempts.get() + 1);
                    let error = fix.error.borrow().clone();
                    if !error.is_empty() {
                        return error;
                    }
                    let mut source = fix.source.borrow_mut();
                    if role == TargetRole::Sub {
                        source.sub_title = value.title.clone();
                        source.sub_process_path = value.process_path.clone();
                    } else {
                        source.main_title = value.title.clone();
                        source.main_process_path = value.process_path.clone();
                    }
                    String::new()
                })
            }),
            committed: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |_value, _role| fix.commits.set(fix.commits.get() + 1))
            }),
            persistent: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |text| *fix.persistent.borrow_mut() = text)
            }),
            status: Some(Rc::new(|_text| {})),
            warning: Some({
                let fix = Rc::clone(fix);
                Rc::new(move |text| fix.warnings.borrow_mut().push(text))
            }),
        };
        *fix.actions.borrow_mut() = Some(TargetWindowActions::new(ports, host));
    }

    fn fresh() -> Rc<Fix> {
        let picked = picked();
        Rc::new(Fix {
            actions: RefCell::new(None),
            source: RefCell::new(initial_source()),
            picked: picked.clone(),
            live: RefCell::new(picked),
            completions: RefCell::new(Vec::new()),
            persistent: RefCell::new(String::new()),
            warnings: RefCell::new(Vec::new()),
            attempts: Cell::new(0),
            commits: Cell::new(0),
            flashes: Cell::new(0),
            cancels: Cell::new(0),
            gate_observed: Cell::new(false),
            readable: Cell::new(true),
            checkpoint: Cell::new(true),
            error: RefCell::new(String::new()),
            flashed_role: Cell::new(None),
            found_title: RefCell::new(String::new()),
            found_path: RefCell::new(String::new()),
            during_checkpoint: RefCell::new(None),
        })
    }

    fn complete(fix: &Fix) {
        let done = fix.completions.borrow().last().cloned();
        if let Some(done) = done {
            done(Some(fix.picked.clone()));
        }
    }

    #[test]
    fn target_actions_matches_scripted_probe() {
        assert!(probe());
    }

    fn probe() -> bool {
        let _reset = ResetGate;
        let fix = fresh();
        install(&fix);
        {
            let actions = fix.actions.borrow();
            let actions = actions.as_ref().unwrap();
            actions.pick(TargetRole::Main, false);
            if !(actions.pending()
                && fix.gate_observed.get()
                && !fix.persistent.borrow().is_empty())
            {
                return fail("click picker pins hotkeys and owns persistent prompt");
            }
        }
        complete(&fix);
        fix.actions.borrow().as_ref().unwrap().drain_waves();
        if fix.actions.borrow().as_ref().unwrap().pending()
            || hotkeys_blocked()
            || !fix.persistent.borrow().is_empty()
            || fix.attempts.get() != 1
            || fix.commits.get() != 1
            || fix.flashes.get() != 1
        {
            return fail("successful commit releases gate and queues one wave");
        }
        let baseline = fix.attempts.get();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        fix.source.borrow_mut().generation += 1;
        complete(&fix);
        if fix.attempts.get() != baseline {
            return fail("same-profile reload rejects stale completion");
        }
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        fix.source.borrow_mut().profile_id = "other".to_string();
        complete(&fix);
        fix.source.borrow_mut().profile_id = "one".to_string();
        if fix.attempts.get() != baseline {
            return fail("different profile rejects stale completion");
        }
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        let old = fix.completions.borrow().last().cloned().unwrap();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Sub, false);
        old(Some(fix.picked.clone()));
        if !fix.actions.borrow().as_ref().unwrap().pending()
            || !hotkeys_blocked()
            || fix.attempts.get() != baseline
        {
            return fail("older completion cannot clear newer pending gate");
        }
        fix.actions.borrow().as_ref().unwrap().cancel();
        complete(&fix);
        if fix.attempts.get() != baseline
            || fix.actions.borrow().as_ref().unwrap().pending()
            || hotkeys_blocked()
        {
            return fail("cancelled completion is inert");
        }
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        {
            let _editor = FeatureHotkeyScope::new();
            complete(&fix);
        }
        if fix.attempts.get() != baseline {
            return fail("editor opened during pick rejects completion");
        }
        fix.live.borrow_mut().process_id = 43;
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        if fix.attempts.get() != baseline {
            return fail("HWND reused by another process is rejected");
        }
        *fix.live.borrow_mut() = fix.picked.clone();
        fix.live.borrow_mut().process_path = "other.exe".to_string();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        if fix.attempts.get() != baseline {
            return fail("list executable identity is revalidated");
        }
        *fix.live.borrow_mut() = fix.picked.clone();
        fix.readable.set(false);
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        fix.readable.set(true);
        if fix.attempts.get() != baseline {
            return fail("closed/unreadable window cannot commit");
        }
        fix.checkpoint.set(false);
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        fix.checkpoint.set(true);
        if fix.attempts.get() != baseline {
            return fail("snapshot failure aborts binding");
        }
        *fix.during_checkpoint.borrow_mut() = Some({
            let fix = Rc::clone(&fix);
            Rc::new(move || fix.source.borrow_mut().generation += 1)
        });
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        *fix.during_checkpoint.borrow_mut() = None;
        if fix.attempts.get() != baseline {
            return fail("document change inside checkpoint event loop is rejected");
        }
        *fix.during_checkpoint.borrow_mut() = Some({
            let fix = Rc::clone(&fix);
            Rc::new(move || fix.live.borrow_mut().process_id = 44)
        });
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        *fix.during_checkpoint.borrow_mut() = None;
        *fix.live.borrow_mut() = fix.picked.clone();
        if fix.attempts.get() != baseline {
            return fail("window identity change inside checkpoint is rejected");
        }
        *fix.error.borrow_mut() = "save refused".to_string();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        fix.actions.borrow().as_ref().unwrap().drain_waves();
        if fix.attempts.get() != baseline + 1
            || fix.commits.get() != 1
            || fix.flashes.get() != 1
            || fix.warnings.borrow().last().map(String::as_str) != Some("save refused")
        {
            return fail("save failure emits no success or highlight");
        }
        *fix.error.borrow_mut() = String::new();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Sub, true);
        fix.actions.borrow().as_ref().unwrap().drain_waves();
        if fix.commits.get() != 2
            || !fix.gate_observed.get()
            || fix.flashed_role.get() != Some(TargetRole::Sub)
        {
            return fail("list picker uses same gated commit path");
        }
        fix.actions.borrow().as_ref().unwrap().show(TargetRole::Sub);
        if fix.found_title.borrow().as_str() != fix.source.borrow().sub_title
            || fix.found_path.borrow().as_str() != fix.source.borrow().sub_process_path
            || fix.flashed_role.get() != Some(TargetRole::Sub)
        {
            return fail("sub show passes executable constraint");
        }
        fix.live.borrow_mut().process_path = "wrong.exe".to_string();
        let flashes = fix.flashes.get();
        fix.actions.borrow().as_ref().unwrap().show(TargetRole::Sub);
        if fix.flashes.get() != flashes {
            return fail("wrong-process show result is not highlighted");
        }
        *fix.live.borrow_mut() = fix.picked.clone();
        fix.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&fix);
        fix.source.borrow_mut().generation += 1;
        fix.actions.borrow().as_ref().unwrap().drain_waves();
        if fix.flashes.get() != flashes {
            return fail("queued wave is dropped after model change");
        }

        let dead = fresh();
        install(&dead);
        dead.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        let callback = dead.completions.borrow().last().cloned().unwrap();
        dead.actions.borrow_mut().take();
        callback(Some(dead.picked.clone()));
        if dead.attempts.get() != 0 || dead.cancels.get() != 1 || hotkeys_blocked() {
            return fail("destroyed owner cancels pick and drops completion");
        }

        let dead = fresh();
        install(&dead);
        *dead.during_checkpoint.borrow_mut() = Some({
            let dead = Rc::clone(&dead);
            Rc::new(move || {
                dead.actions.borrow_mut().take();
            })
        });
        dead.actions
            .borrow()
            .as_ref()
            .unwrap()
            .pick(TargetRole::Main, false);
        complete(&dead);
        if dead.actions.borrow().is_some() || dead.attempts.get() != 0 {
            return fail("owner destruction during nested checkpoint is safe");
        }
        true
    }
}
