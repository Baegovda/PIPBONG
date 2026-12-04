//! Last published diagnostic text.
//! The owner thread stands in for the Qt GUI thread. A callback may replace
//! the provider or drop the cache. Background readers only copy the last text.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};

struct Entry {
    token: u64,
    callback: Option<Arc<dyn Fn() -> String + Send + Sync>>,
    refreshing: AtomicBool,
}

struct State {
    entry: Option<Arc<Entry>>,
    next: u64,
    cached: String,
    closed: bool,
}

struct Shared {
    gui_thread: ThreadId,
    state: Mutex<State>,
}

impl Shared {
    fn on_gui(&self) -> bool {
        thread::current().id() == self.gui_thread
    }

    fn set(&self, callback: impl Fn() -> String + Send + Sync + 'static) -> u64 {
        if !self.on_gui() {
            return 0;
        }
        let token = {
            let mut guard = self.state.lock().expect("context cache lock");
            if guard.closed {
                return 0;
            }
            guard.next = guard.next.wrapping_add(1);
            if guard.next == 0 {
                guard.next = guard.next.wrapping_add(1);
            }
            let token = guard.next;
            let entry = Arc::new(Entry {
                token,
                callback: Some(Arc::new(callback)),
                refreshing: AtomicBool::new(false),
            });
            let retired = guard.entry.replace(entry);
            drop(guard);
            drop(retired);
            token
        };
        self.refresh();
        token
    }

    fn retire(&self, token: u64) -> bool {
        let retired = {
            let mut guard = self.state.lock().expect("context cache lock");
            match guard.entry.as_ref() {
                Some(entry) if token != 0 && entry.token == token => guard.entry.take(),
                _ => return false,
            }
        };
        drop(retired);
        true
    }

    fn refresh(&self) -> bool {
        if !self.on_gui() {
            return false;
        }
        let entry = {
            let guard = self.state.lock().expect("context cache lock");
            let Some(entry) = guard.entry.clone() else {
                return false;
            };
            if entry.callback.is_none() || entry.refreshing.load(Ordering::SeqCst) {
                return false;
            }
            entry.refreshing.store(true, Ordering::SeqCst);
            entry
        };
        let snapshot = catch_unwind(AssertUnwindSafe(|| entry.callback.as_ref().unwrap()()));
        let mut guard = self.state.lock().expect("context cache lock");
        entry.refreshing.store(false, Ordering::SeqCst);
        let Ok(snapshot) = snapshot else {
            return false;
        };
        let same = guard
            .entry
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &entry));
        if !same {
            return false;
        }
        guard.cached = snapshot;
        true
    }

    fn cached(&self) -> String {
        self.state
            .lock()
            .expect("context cache lock")
            .cached
            .clone()
    }
}

pub struct GuiContextCache {
    shared: Arc<Shared>,
}

impl GuiContextCache {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                gui_thread: thread::current().id(),
                state: Mutex::new(State {
                    entry: None,
                    next: 0,
                    cached: String::new(),
                    closed: false,
                }),
            }),
        }
    }

    pub fn set(&self, callback: impl Fn() -> String + Send + Sync + 'static) -> u64 {
        self.shared.set(callback)
    }

    pub fn retire(&self, token: u64) -> bool {
        self.shared.retire(token)
    }

    pub fn refresh(&self) -> bool {
        self.shared.refresh()
    }

    pub fn cached(&self) -> String {
        self.shared.cached()
    }
}

impl Drop for GuiContextCache {
    fn drop(&mut self) {
        let shared = Arc::clone(&self.shared);
        let retired = {
            let mut guard = shared.state.lock().expect("context cache lock");
            guard.closed = true;
            guard.entry.take()
        };
        drop(retired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct Cleanup {
        call: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl Cleanup {
        fn new(call: Box<dyn FnOnce() + Send>) -> Self {
            Self {
                call: Mutex::new(Some(call)),
            }
        }
    }

    impl Drop for Cleanup {
        fn drop(&mut self) {
            let call = self.call.lock().expect("cleanup lock").take();
            if let Some(call) = call {
                call();
            }
        }
    }

    struct OwnerFlag(Arc<AtomicBool>);

    impl Drop for OwnerFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn gui_context_cache_matches_scripted_probe() {
        let fail = |label: &str| -> ! { panic!("Gui context cache FAILED: {label}") };
        let cache = GuiContextCache::new();
        let shared = Arc::clone(&cache.shared);

        let first = cache.set(|| "first".to_string());
        let second = cache.set(|| "second".to_string());
        if first == 0
            || first == second
            || cache.retire(first)
            || cache.cached() != "second"
            || !cache.refresh()
            || !cache.retire(second)
            || cache.refresh()
            || cache.cached() != "second"
        {
            fail("owned retire and retained last-good snapshot");
        }

        let replace = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicU64::new(0));
        let old = cache.set({
            let replace = Arc::clone(&replace);
            let next = Arc::clone(&next);
            let shared = Arc::clone(&shared);
            move || {
                if replace.load(Ordering::SeqCst) {
                    let token = shared.set(|| "new-owner".to_string());
                    next.store(token, Ordering::SeqCst);
                    return "late-old".to_string();
                }
                "old-owner".to_string()
            }
        });
        replace.store(true, Ordering::SeqCst);
        if cache.refresh()
            || next.load(Ordering::SeqCst) == 0
            || cache.cached() != "new-owner"
            || cache.retire(old)
        {
            fail("replacement inside unlocked refresh rejects old publication");
        }

        let recursive_rejected = Arc::new(AtomicBool::new(false));
        let _recursive = cache.set({
            let recursive_rejected = Arc::clone(&recursive_rejected);
            let shared = Arc::clone(&shared);
            move || {
                let rejected = !shared.refresh();
                recursive_rejected.store(rejected, Ordering::SeqCst);
                "recursive".to_string()
            }
        });
        if !recursive_rejected.load(Ordering::SeqCst) || cache.cached() != "recursive" {
            fail("same-provider recursive refresh is bounded");
        }

        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let throwing = cache.set(|| panic!("fixture"));
        let failed_again = cache.refresh();
        std::panic::set_hook(previous_hook);
        if failed_again || cache.cached() != "recursive" || !cache.retire(throwing) {
            fail("provider failure preserves last-good text");
        }

        let owner_gone = Arc::new(AtomicBool::new(false));
        let owner = Arc::new(Mutex::new(Some(OwnerFlag(Arc::clone(&owner_gone)))));
        let retire_owner = Arc::new(AtomicBool::new(false));
        let owned = Arc::new(AtomicU64::new(0));
        let token = cache.set({
            let owner = Arc::clone(&owner);
            let retire_owner = Arc::clone(&retire_owner);
            let owned = Arc::clone(&owned);
            let shared = Arc::clone(&shared);
            move || {
                if retire_owner.load(Ordering::SeqCst) {
                    owner.lock().expect("owner lock").take();
                    shared.retire(owned.load(Ordering::SeqCst));
                    return "late-owner".to_string();
                }
                "live-owner".to_string()
            }
        });
        owned.store(token, Ordering::SeqCst);
        retire_owner.store(true, Ordering::SeqCst);
        if cache.refresh() || !owner_gone.load(Ordering::SeqCst) || cache.cached() != "live-owner" {
            fail("owner deletion plus retirement during callback");
        }

        let destroyed = Arc::new(AtomicUsize::new(0));
        let cleanup = Arc::new(Cleanup::new({
            let destroyed = Arc::clone(&destroyed);
            let shared = Arc::clone(&shared);
            Box::new(move || {
                destroyed.fetch_add(1, Ordering::SeqCst);
                let _ = shared.cached();
            })
        }));
        let hold = Arc::clone(&cleanup);
        let cleanup_token = cache.set(move || {
            let _keep = &hold;
            "cleanup".to_string()
        });
        drop(cleanup);
        if !cache.retire(cleanup_token) || destroyed.load(Ordering::SeqCst) != 1 {
            fail("retired callback destructor is outside mutex");
        }

        let cleanup = Arc::new(Cleanup::new({
            let destroyed = Arc::clone(&destroyed);
            let shared = Arc::clone(&shared);
            Box::new(move || {
                destroyed.fetch_add(1, Ordering::SeqCst);
                let _ = shared.cached();
            })
        }));
        let hold = Arc::clone(&cleanup);
        cache.set(move || {
            let _keep = &hold;
            "replace-cleanup".to_string()
        });
        drop(cleanup);
        let sequence = Arc::new(AtomicUsize::new(0));
        let gui = cache.set({
            let sequence = Arc::clone(&sequence);
            move || {
                let next = sequence.fetch_add(1, Ordering::SeqCst) + 1;
                format!("gui-{next}")
            }
        });
        if destroyed.load(Ordering::SeqCst) != 2 {
            fail("replaced callback destructor is outside mutex");
        }

        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                if cache.set(|| "worker-bad".to_string()) != 0 || cache.refresh() {
                    return false;
                }
                for _ in 0..20000 {
                    if !cache.cached().starts_with("gui-") {
                        return false;
                    }
                }
                true
            });
            for _ in 0..500 {
                if !cache.refresh() {
                    fail("GUI publication");
                }
            }
            let worker_ok = worker.join().expect("context reader");
            if !worker_ok || !cache.retire(gui) {
                fail("background readers never invoke/replace GUI provider");
            }
        });

        let closed = Arc::new(AtomicBool::new(false));
        let kept = Arc::new(Mutex::new(String::new()));
        let dying = GuiContextCache::new();
        let dying_shared = Arc::clone(&dying.shared);
        let cleanup = Arc::new(Cleanup::new({
            let closed = Arc::clone(&closed);
            let kept = Arc::clone(&kept);
            Box::new(move || {
                closed.store(dying_shared.set(|| String::new()) == 0, Ordering::SeqCst);
                *kept.lock().expect("kept text") = dying_shared.cached();
            })
        }));
        let hold = Arc::clone(&cleanup);
        dying.set(move || {
            let _keep = &hold;
            "destructor".to_string()
        });
        drop(cleanup);
        drop(dying);
        if !closed.load(Ordering::SeqCst)
            || kept.lock().expect("kept text").as_str() != "destructor"
        {
            fail("cache destruction rejects re-registration without holding mutex");
        }
    }
}
