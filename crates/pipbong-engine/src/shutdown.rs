//! One save pass, then optional teardown. A failed save or a coordinator that
//! disappears during the pass leaves the app usable. Repeated close finalizes once.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

const BUSY_ERROR: &str = "현재 작업을 마친 뒤 다시 시도해 주세요.";
const PROJECT_ERROR: &str = "프로젝트 내용을 저장하지 못했어요.";
const SETTINGS_ERROR: &str = "프로필 설정을 저장하지 못했어요.";
const MEMO_ERROR: &str = "메모를 저장하지 못했어요.";
const RESTART_ERROR: &str =
    "관리자 권한으로 다시 시작하지 못했어요. 현재 창에서 계속 사용할 수 있어요.";

#[derive(Clone, Default)]
pub struct ShutdownHost {
    pub can_begin: Option<Rc<dyn Fn() -> bool>>,
    pub quiesce: Option<Rc<dyn Fn()>>,
    pub save_project: Option<Rc<dyn Fn() -> bool>>,
    pub save_settings: Option<Rc<dyn Fn() -> bool>>,
    pub save_memo: Option<Rc<dyn Fn() -> bool>>,
    pub finalize: Option<Rc<dyn Fn()>>,
}

struct State {
    error: String,
    busy: bool,
    ready: bool,
    host: ShutdownHost,
}

#[derive(Clone)]
pub struct ShutdownCoordinator {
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

impl ShutdownCoordinator {
    pub fn new(host: ShutdownHost) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                error: String::new(),
                busy: false,
                ready: false,
                host,
            })),
        }
    }

    pub fn busy(&self) -> bool {
        self.state.borrow().busy
    }

    pub fn ready(&self) -> bool {
        self.state.borrow().ready
    }

    pub fn last_error(&self) -> String {
        self.state.borrow().error.clone()
    }

    pub fn checkpoint(&self) -> bool {
        checkpoint_detached(&Rc::downgrade(&self.state))
    }

    pub fn prepare(&self) -> bool {
        prepare_detached(&Rc::downgrade(&self.state))
    }

    pub fn handoff(&self, launch: Option<Rc<dyn Fn() -> bool>>) -> bool {
        handoff_detached(&Rc::downgrade(&self.state), launch)
    }
}

fn checkpoint_detached(weak: &Weak<RefCell<State>>) -> bool {
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        let state = state.borrow();
        if state.ready {
            return true;
        }
        if state.busy {
            return false;
        }
    }
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        state.borrow_mut().busy = true;
    }
    let _guard = BusyGuard { weak: weak.clone() };
    persist(weak)
}

fn prepare_detached(weak: &Weak<RefCell<State>>) -> bool {
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        let state = state.borrow();
        if state.ready {
            return true;
        }
        if state.busy {
            return false;
        }
    }
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        state.borrow_mut().busy = true;
    }
    let _guard = BusyGuard { weak: weak.clone() };
    if !persist(weak) {
        return false;
    }
    let Some(state) = weak.upgrade() else {
        return false;
    };
    let finalize = state.borrow().host.finalize.clone();
    drop(state);
    if let Some(finalize) = finalize {
        finalize();
    }
    let Some(state) = weak.upgrade() else {
        return false;
    };
    state.borrow_mut().ready = true;
    true
}

fn handoff_detached(weak: &Weak<RefCell<State>>, launch: Option<Rc<dyn Fn() -> bool>>) -> bool {
    let Some(launch) = launch else {
        return false;
    };
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        let state = state.borrow();
        if state.busy || state.ready {
            return false;
        }
    }
    {
        let Some(state) = weak.upgrade() else {
            return false;
        };
        state.borrow_mut().busy = true;
    }
    let _guard = BusyGuard { weak: weak.clone() };
    if !persist(weak) || weak.upgrade().is_none() {
        return false;
    }
    let launched = launch();
    let Some(state) = weak.upgrade() else {
        return false;
    };
    if !launched {
        state.borrow_mut().error = RESTART_ERROR.to_string();
        return false;
    }
    let finalize = state.borrow().host.finalize.clone();
    drop(state);
    if let Some(finalize) = finalize {
        finalize();
    }
    let Some(state) = weak.upgrade() else {
        return false;
    };
    state.borrow_mut().ready = true;
    true
}

fn persist(weak: &Weak<RefCell<State>>) -> bool {
    let Some(state) = weak.upgrade() else {
        return false;
    };
    let host = {
        let mut state = state.borrow_mut();
        state.error.clear();
        state.host.clone()
    };
    drop(state);
    if let Some(can_begin) = host.can_begin.clone() {
        let allowed = can_begin();
        let Some(state) = weak.upgrade() else {
            return false;
        };
        if !allowed {
            state.borrow_mut().error = BUSY_ERROR.to_string();
            return false;
        }
    }
    if let Some(quiesce) = host.quiesce.clone() {
        quiesce();
        if weak.upgrade().is_none() {
            return false;
        }
    }
    save(weak, &host.save_project, PROJECT_ERROR)
        && save(weak, &host.save_settings, SETTINGS_ERROR)
        && save(weak, &host.save_memo, MEMO_ERROR)
}

fn save(weak: &Weak<RefCell<State>>, writer: &Option<Rc<dyn Fn() -> bool>>, error: &str) -> bool {
    let ok = writer.as_ref().map(|writer| writer()).unwrap_or(false);
    let Some(state) = weak.upgrade() else {
        return false;
    };
    if !ok {
        state.borrow_mut().error = error.to_string();
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn fail(label: &str) -> ! {
        panic!("Shutdown check failed: {label}");
    }

    fn fail_handoff(detail: &str) -> ! {
        panic!("Program settings FAILED: save-once shutdown handoff and lifetime: {detail}");
    }

    #[test]
    fn shutdown_matches_scripted_ports() {
        let allowed = Rc::new(Cell::new(false));
        let writes = Rc::new(Cell::new(0));
        let host = ShutdownHost {
            can_begin: Some({
                let allowed = Rc::clone(&allowed);
                Rc::new(move || allowed.get())
            }),
            quiesce: Some({
                let writes = Rc::clone(&writes);
                Rc::new(move || writes.set(writes.get() + 1))
            }),
            save_project: Some(Rc::new(|| true)),
            save_settings: Some(Rc::new(|| true)),
            save_memo: Some(Rc::new(|| true)),
            finalize: Some(Rc::new(|| {})),
        };
        let coordinator = ShutdownCoordinator::new(host);
        if coordinator.checkpoint() || coordinator.prepare() || writes.get() != 0 {
            fail("active transaction prevents quiescence, saves and teardown");
        }
        allowed.set(true);
        if !coordinator.checkpoint() || writes.get() != 1 {
            fail("transaction release permits later checkpoint");
        }

        for failure in 1..=3 {
            let calls = Rc::new(RefCell::new(Vec::<i32>::new()));
            let allow = Rc::new(Cell::new(false));
            let nested = Rc::new(Cell::new(false));
            let slot: Rc<RefCell<Option<ShutdownCoordinator>>> = Rc::new(RefCell::new(None));
            let host = ShutdownHost {
                can_begin: None,
                quiesce: Some({
                    let calls = Rc::clone(&calls);
                    let nested = Rc::clone(&nested);
                    let slot = Rc::clone(&slot);
                    Rc::new(move || {
                        calls.borrow_mut().push(0);
                        let rejected = !slot.borrow().as_ref().unwrap().prepare();
                        nested.set(rejected);
                    })
                }),
                save_project: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(1);
                        failure != 1 || allow.get()
                    })
                }),
                save_settings: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(2);
                        failure != 2 || allow.get()
                    })
                }),
                save_memo: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(3);
                        failure != 3 || allow.get()
                    })
                }),
                finalize: Some({
                    let calls = Rc::clone(&calls);
                    Rc::new(move || calls.borrow_mut().push(4))
                }),
            };
            let coordinator = ShutdownCoordinator::new(host);
            *slot.borrow_mut() = Some(coordinator.clone());
            let failed = !coordinator.prepare()
                && !coordinator.ready()
                && !coordinator.busy()
                && calls.borrow().last().copied() == Some(failure)
                && nested.get()
                && !coordinator.last_error().is_empty();
            if !failed {
                fail("save failure prevents teardown and rejects reentry");
            }
            let expected = match failure {
                1 => PROJECT_ERROR,
                2 => SETTINGS_ERROR,
                _ => MEMO_ERROR,
            };
            if coordinator.last_error() != expected {
                fail("save failure prevents teardown and rejects reentry");
            }
            allow.set(true);
            calls.borrow_mut().clear();
            if !coordinator.checkpoint()
                || coordinator.ready()
                || *calls.borrow() != vec![0, 1, 2, 3]
            {
                fail("update checkpoint persists without teardown");
            }
            calls.borrow_mut().clear();
            if !coordinator.prepare()
                || !coordinator.ready()
                || *calls.borrow() != vec![0, 1, 2, 3, 4]
            {
                fail("retry saves all data before finalizing");
            }
            calls.borrow_mut().clear();
            if !coordinator.prepare() || !coordinator.checkpoint() || !calls.borrow().is_empty() {
                fail("repeated close finalizes once");
            }
        }
    }

    #[test]
    fn shutdown_handoff_matches_scripted_ports() {
        for failure in 0..5 {
            let calls = Rc::new(RefCell::new(Vec::<i32>::new()));
            let launches = Rc::new(Cell::new(0));
            let finalized = Rc::new(Cell::new(0));
            let allow = Rc::new(Cell::new(false));
            let nested = Rc::new(Cell::new(false));
            let slot: Rc<RefCell<Option<ShutdownCoordinator>>> = Rc::new(RefCell::new(None));
            let host = ShutdownHost {
                can_begin: Some(Rc::new(|| true)),
                quiesce: Some({
                    let calls = Rc::clone(&calls);
                    Rc::new(move || calls.borrow_mut().push(0))
                }),
                save_project: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(1);
                        failure != 1 || allow.get()
                    })
                }),
                save_settings: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(2);
                        failure != 2 || allow.get()
                    })
                }),
                save_memo: Some({
                    let calls = Rc::clone(&calls);
                    let allow = Rc::clone(&allow);
                    Rc::new(move || {
                        calls.borrow_mut().push(3);
                        failure != 3 || allow.get()
                    })
                }),
                finalize: Some({
                    let calls = Rc::clone(&calls);
                    let finalized = Rc::clone(&finalized);
                    Rc::new(move || {
                        calls.borrow_mut().push(5);
                        finalized.set(finalized.get() + 1);
                    })
                }),
            };
            let coordinator = ShutdownCoordinator::new(host);
            *slot.borrow_mut() = Some(coordinator.clone());
            let start = {
                let calls = Rc::clone(&calls);
                let launches = Rc::clone(&launches);
                let nested = Rc::clone(&nested);
                let slot = Rc::clone(&slot);
                let allow = Rc::clone(&allow);
                Rc::new(move || {
                    calls.borrow_mut().push(4);
                    launches.set(launches.get() + 1);
                    let nested_now = {
                        let borrowed = slot.borrow();
                        let current = borrowed.as_ref().unwrap();
                        current.busy()
                            && !current.prepare()
                            && !current.handoff(Some(Rc::new(|| true)))
                    };
                    nested.set(nested_now);
                    failure != 4 || allow.get()
                }) as Rc<dyn Fn() -> bool>
            };
            let ok = coordinator.handoff(Some(start.clone()));
            if failure == 0 {
                if !ok
                    || finalized.get() != 1
                    || launches.get() != 1
                    || !nested.get()
                    || !coordinator.ready()
                    || *calls.borrow() != vec![0, 1, 2, 3, 4, 5]
                {
                    fail_handoff("success path");
                }
                if coordinator.handoff(Some(start))
                    || !coordinator.prepare()
                    || !coordinator.checkpoint()
                    || launches.get() != 1
                {
                    fail_handoff("ready close does not launch again");
                }
            } else {
                if ok
                    || coordinator.ready()
                    || coordinator.busy()
                    || finalized.get() != 0
                    || coordinator.last_error().is_empty()
                    || calls.borrow().last().copied() != Some(failure)
                    || (failure < 4 && launches.get() != 0)
                {
                    fail_handoff("failed save or launch");
                }
                let expected = match failure {
                    1 => PROJECT_ERROR,
                    2 => SETTINGS_ERROR,
                    3 => MEMO_ERROR,
                    _ => RESTART_ERROR,
                };
                if coordinator.last_error() != expected {
                    fail_handoff("failed save or launch");
                }
                calls.borrow_mut().clear();
                allow.set(true);
                if !coordinator.handoff(Some(start))
                    || *calls.borrow() != vec![0, 1, 2, 3, 4, 5]
                    || finalized.get() != 1
                    || !coordinator.ready()
                    || !nested.get()
                {
                    fail_handoff("retry after failure");
                }
            }
        }

        for stage in 0..6 {
            let slot: Rc<RefCell<Option<ShutdownCoordinator>>> = Rc::new(RefCell::new(None));
            let drop_here = |at: i32| {
                let slot = Rc::clone(&slot);
                Rc::new(move || {
                    if stage == at {
                        slot.borrow_mut().take();
                    }
                }) as Rc<dyn Fn()>
            };
            let host = ShutdownHost {
                can_begin: Some({
                    let drop_here = drop_here(0);
                    Rc::new(move || {
                        drop_here();
                        true
                    })
                }),
                quiesce: Some(drop_here(1)),
                save_project: Some({
                    let drop_here = drop_here(2);
                    Rc::new(move || {
                        drop_here();
                        true
                    })
                }),
                save_settings: Some({
                    let drop_here = drop_here(3);
                    Rc::new(move || {
                        drop_here();
                        true
                    })
                }),
                save_memo: Some({
                    let drop_here = drop_here(4);
                    Rc::new(move || {
                        drop_here();
                        true
                    })
                }),
                finalize: Some(drop_here(5)),
            };
            let coordinator = ShutdownCoordinator::new(host);
            let weak = Rc::downgrade(&coordinator.state);
            *slot.borrow_mut() = Some(coordinator);
            if handoff_detached(&weak, Some(Rc::new(|| true))) || slot.borrow().is_some() {
                fail_handoff("deletion during handoff");
            }
        }

        let slot: Rc<RefCell<Option<ShutdownCoordinator>>> = Rc::new(RefCell::new(None));
        let host = ShutdownHost {
            can_begin: None,
            quiesce: None,
            save_project: Some(Rc::new(|| true)),
            save_settings: Some(Rc::new(|| true)),
            save_memo: Some(Rc::new(|| true)),
            finalize: Some(Rc::new(|| {})),
        };
        let coordinator = ShutdownCoordinator::new(host);
        let weak = Rc::downgrade(&coordinator.state);
        *slot.borrow_mut() = Some(coordinator);
        let launch = {
            let slot = Rc::clone(&slot);
            Rc::new(move || {
                slot.borrow_mut().take();
                true
            }) as Rc<dyn Fn() -> bool>
        };
        if handoff_detached(&weak, Some(launch)) || slot.borrow().is_some() {
            fail_handoff("deletion during launch");
        }
    }
}
