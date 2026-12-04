//! ROI preview ownership. A native window stays behind the recorded backend.
//! An older caller cannot close, select, or edit the preview that replaced it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Weak;

thread_local! {
    static CONTROL: RefCell<Control> = RefCell::new(Control::new());
}

struct Control {
    generation: u64,
    current: u64,
    owner: Weak<()>,
    owned: bool,
    published: bool,
    backend: Backend,
}

struct Backend {
    show: Rc<dyn Fn(&NativeRequest) -> bool>,
    visible: Rc<dyn Fn() -> bool>,
    editable: Rc<dyn Fn() -> bool>,
    dismiss: Rc<dyn Fn()>,
    select: Rc<dyn Fn(i32)>,
}

fn noop_show(_: &NativeRequest) -> bool {
    false
}
fn noop_bool() -> bool {
    false
}
fn noop() {}
fn noop_index(_: i32) {}

impl Control {
    fn new() -> Self {
        Self {
            generation: 0,
            current: 0,
            owner: Weak::new(),
            owned: false,
            published: false,
            backend: Backend {
                show: Rc::new(noop_show),
                visible: Rc::new(noop_bool),
                editable: Rc::new(noop_bool),
                dismiss: Rc::new(noop),
                select: Rc::new(noop_index),
            },
        }
    }
}

fn retire(state: &mut Control) {
    state.generation = state.generation.wrapping_add(1);
    state.current = 0;
    state.owner = Weak::new();
    state.owned = false;
    state.published = false;
}

fn allows(state: &Control, candidate: Option<&std::sync::Arc<()>>) -> bool {
    let Some(candidate) = candidate else {
        return true;
    };
    state.current != 0
        && state.owned
        && state
            .owner
            .upgrade()
            .is_some_and(|owner| std::sync::Arc::ptr_eq(&owner, candidate))
}

/// One editor or first-ROI controller. Dropping it releases only this preview.
pub struct PreviewLease {
    owner: std::sync::Arc<()>,
}

impl PreviewLease {
    pub fn new() -> Self {
        Self {
            owner: std::sync::Arc::new(()),
        }
    }

    pub fn owner(&self) -> std::sync::Arc<()> {
        std::sync::Arc::clone(&self.owner)
    }

    pub fn dismiss_owned(&self) {
        dismiss(Some(std::sync::Arc::clone(&self.owner)));
    }
}

impl Default for PreviewLease {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PreviewLease {
    fn drop(&mut self) {
        dismiss(Some(std::sync::Arc::clone(&self.owner)));
    }
}

/// A block editor closes its own image-find preview, not every preview.
pub struct BlockEditorLease {
    preview: PreviewLease,
}

impl BlockEditorLease {
    pub fn new() -> Self {
        Self {
            preview: PreviewLease::new(),
        }
    }

    pub fn reject(&self) {
        self.preview.dismiss_owned();
    }
}

impl Default for BlockEditorLease {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BlockEditorLease {
    fn drop(&mut self) {
        self.preview.dismiss_owned();
    }
}

/// First-ROI presentation uses its own lease. A shared host does not share it.
pub struct FirstRoiPresenter {
    lease: PreviewLease,
    pending: bool,
}

impl FirstRoiPresenter {
    pub fn new() -> Self {
        Self {
            lease: PreviewLease::new(),
            pending: false,
        }
    }

    pub fn begin(&mut self, options: EditableOptions) -> bool {
        self.pending = true;
        let mut options = options;
        options.owner = Some(self.lease.owner());
        show(options)
    }
}

impl Default for FirstRoiPresenter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FirstRoiPresenter {
    fn drop(&mut self) {
        if self.pending {
            self.pending = false;
            self.lease.dismiss_owned();
        }
    }
}

#[derive(Clone)]
pub struct EditableOptions {
    pub owner: Option<std::sync::Arc<()>>,
    pub on_visibility: Rc<dyn Fn(bool)>,
    pub on_edited: Rc<dyn Fn(i32, [i32; 4])>,
    pub on_selected: Rc<dyn Fn(i32)>,
    pub on_confirm: Rc<dyn Fn()>,
    pub on_add: Rc<dyn Fn()>,
    pub on_delete: Rc<dyn Fn()>,
}

impl Default for EditableOptions {
    fn default() -> Self {
        Self {
            owner: None,
            on_visibility: Rc::new(|_| {}),
            on_edited: Rc::new(|_, _| {}),
            on_selected: Rc::new(|_| {}),
            on_confirm: Rc::new(|| {}),
            on_add: Rc::new(|| {}),
            on_delete: Rc::new(|| {}),
        }
    }
}

#[derive(Clone)]
pub struct NativeRequest {
    pub current: Rc<dyn Fn() -> bool>,
    pub visibility: Rc<dyn Fn(bool)>,
    pub on_edited: Rc<dyn Fn(i32, [i32; 4])>,
    pub on_selected: Rc<dyn Fn(i32)>,
    pub on_confirm: Rc<dyn Fn()>,
    pub on_add: Rc<dyn Fn()>,
    pub on_delete: Rc<dyn Fn()>,
}

pub fn is_visible(owner: Option<&std::sync::Arc<()>>) -> bool {
    let (generation, query, allowed) = CONTROL.with(|control| {
        let state = control.borrow();
        let allowed = allows(&state, owner) && (owner.is_none() || state.published);
        (state.generation, Rc::clone(&state.backend.visible), allowed)
    });
    if !allowed {
        return false;
    }
    let visible = query();
    CONTROL.with(|control| {
        let state = control.borrow();
        generation == state.generation && allows(&state, owner) && visible
    })
}

pub fn is_editable(owner: Option<&std::sync::Arc<()>>) -> bool {
    let (generation, query, allowed) = CONTROL.with(|control| {
        let state = control.borrow();
        let allowed = allows(&state, owner) && (owner.is_none() || state.published);
        (
            state.generation,
            Rc::clone(&state.backend.editable),
            allowed,
        )
    });
    if !allowed {
        return false;
    }
    let editable = query();
    CONTROL.with(|control| {
        let state = control.borrow();
        generation == state.generation && allows(&state, owner) && editable
    })
}

pub fn show(options: EditableOptions) -> bool {
    let (id, backend, owner_weak, owned) = CONTROL.with(|control| {
        let mut state = control.borrow_mut();
        state.generation = state.generation.wrapping_add(1);
        let id = state.generation;
        state.current = id;
        state.owned = options.owner.is_some();
        state.owner = options
            .owner
            .as_ref()
            .map(std::sync::Arc::downgrade)
            .unwrap_or_else(Weak::new);
        state.published = false;
        (
            id,
            Rc::clone(&state.backend.show),
            state.owner.clone(),
            state.owned,
        )
    });
    let current: Rc<dyn Fn() -> bool> = Rc::new(move || {
        CONTROL.with(|control| {
            let state = control.borrow();
            state.current == id && (!owned || owner_weak.upgrade().is_some())
        })
    });
    let user_visibility = Rc::clone(&options.on_visibility);
    let visibility = {
        let current_id = id;
        let owner_weak = CONTROL.with(|control| control.borrow().owner.clone());
        Rc::new(move |visible: bool| {
            let notify = CONTROL.with(|control| {
                let mut state = control.borrow_mut();
                if visible && state.current != current_id {
                    return false;
                }
                if visible {
                    state.published = true;
                }
                if !visible && state.current == current_id {
                    retire(&mut state);
                }
                true
            });
            if notify && (!owned || owner_weak.upgrade().is_some()) {
                user_visibility(visible);
            }
        })
    };
    let edited_body = Rc::clone(&options.on_edited);
    let selected_body = Rc::clone(&options.on_selected);
    let confirm_body = Rc::clone(&options.on_confirm);
    let add_body = Rc::clone(&options.on_add);
    let delete_body = Rc::clone(&options.on_delete);
    let edited_current = Rc::clone(&current);
    let selected_current = Rc::clone(&current);
    let confirm_current = Rc::clone(&current);
    let add_current = Rc::clone(&current);
    let delete_current = Rc::clone(&current);
    let request = NativeRequest {
        current: Rc::clone(&current),
        visibility,
        on_edited: Rc::new(move |index, region| {
            if edited_current() {
                edited_body(index, region);
            }
        }),
        on_selected: Rc::new(move |index| {
            if selected_current() {
                selected_body(index);
            }
        }),
        on_confirm: Rc::new(move || {
            if confirm_current() {
                confirm_body();
            }
        }),
        on_add: Rc::new(move || {
            if add_current() {
                add_body();
            }
        }),
        on_delete: Rc::new(move || {
            if delete_current() {
                delete_body();
            }
        }),
    };
    // The backend envelope does not keep the caller's owner lease.
    let _dropped_owner = options.owner;
    let shown = backend(&request);
    let still_current = CONTROL.with(|control| control.borrow().current == id);
    if !still_current {
        return false;
    }
    if !shown || !(request.current)() {
        let dismiss_backend = CONTROL.with(|control| {
            let mut state = control.borrow_mut();
            let dismiss_backend = Rc::clone(&state.backend.dismiss);
            retire(&mut state);
            dismiss_backend
        });
        dismiss_backend();
        return false;
    }
    CONTROL.with(|control| control.borrow_mut().published = true);
    true
}

pub fn dismiss(owner: Option<std::sync::Arc<()>>) {
    let dismiss_backend = CONTROL.with(|control| {
        let state = control.borrow();
        if !allows(&state, owner.as_ref()) {
            return None;
        }
        Some(Rc::clone(&state.backend.dismiss))
    });
    let Some(dismiss_backend) = dismiss_backend else {
        return;
    };
    CONTROL.with(|control| retire(&mut control.borrow_mut()));
    dismiss_backend();
}

pub fn dismiss_all() {
    dismiss(None);
}

pub fn hide(owner: Option<&std::sync::Arc<()>>) -> bool {
    let generation = CONTROL.with(|control| control.borrow().generation);
    let visible = is_visible(owner);
    let same = CONTROL.with(|control| control.borrow().generation == generation);
    if same {
        dismiss(owner.cloned());
    }
    visible
}

pub fn set_active_roi_index(index: i32, owner: Option<&std::sync::Arc<()>>) {
    let select = CONTROL.with(|control| {
        let state = control.borrow();
        if !allows(&state, owner) || (owner.is_some() && !state.published) {
            return None;
        }
        Some(Rc::clone(&state.backend.select))
    });
    if let Some(select) = select {
        select(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    struct InstalledBackend {
        show: Rc<dyn Fn(&NativeRequest) -> bool>,
        visible: Rc<dyn Fn() -> bool>,
        editable: Rc<dyn Fn() -> bool>,
        dismiss: Rc<dyn Fn()>,
        select: Rc<dyn Fn(i32)>,
    }

    fn replace_backend(backend: InstalledBackend) -> InstalledBackend {
        CONTROL.with(|control| {
            let mut state = control.borrow_mut();
            let old = InstalledBackend {
                show: Rc::clone(&state.backend.show),
                visible: Rc::clone(&state.backend.visible),
                editable: Rc::clone(&state.backend.editable),
                dismiss: Rc::clone(&state.backend.dismiss),
                select: Rc::clone(&state.backend.select),
            };
            retire(&mut state);
            state.backend = Backend {
                show: backend.show,
                visible: backend.visible,
                editable: backend.editable,
                dismiss: backend.dismiss,
                select: backend.select,
            };
            old
        })
    }

    struct Fixture {
        visible: bool,
        editable: bool,
        show_result: bool,
        selections: i32,
        dismissals: i32,
        last_index: i32,
        active: Option<NativeRequest>,
        shown: Vec<NativeRequest>,
        hidden: Vec<Rc<dyn Fn(bool)>>,
        on_show: Option<Rc<dyn Fn()>>,
        on_dismiss: Option<Rc<dyn Fn()>>,
        on_query: Option<Rc<dyn Fn()>>,
        previous: Option<InstalledBackend>,
    }

    impl Fixture {
        fn install() -> Guard {
            let fixture = Rc::new(RefCell::new(Self {
                visible: false,
                editable: false,
                show_result: true,
                selections: 0,
                dismissals: 0,
                last_index: -1,
                active: None,
                shown: Vec::new(),
                hidden: Vec::new(),
                on_show: None,
                on_dismiss: None,
                on_query: None,
                previous: None,
            }));
            let show_fixture = Rc::clone(&fixture);
            let visible_fixture = Rc::clone(&fixture);
            let editable_fixture = Rc::clone(&fixture);
            let dismiss_fixture = Rc::clone(&fixture);
            let select_fixture = Rc::clone(&fixture);
            let previous = replace_backend(InstalledBackend {
                show: Rc::new(move |request| {
                    let callback = show_fixture.borrow().on_show.clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                    if !(request.current)() {
                        return false;
                    }
                    let previous = {
                        let fixture = show_fixture.borrow();
                        fixture
                            .active
                            .as_ref()
                            .filter(|_| fixture.visible)
                            .map(|active| Rc::clone(&active.visibility))
                    };
                    let mut fixture = show_fixture.borrow_mut();
                    if let Some(visibility) = previous {
                        fixture.hidden.push(visibility);
                    }
                    fixture.visible = false;
                    fixture.shown.push(request.clone());
                    if !fixture.show_result {
                        return false;
                    }
                    fixture.editable = true;
                    fixture.active = Some(request.clone());
                    fixture.visible = true;
                    true
                }),
                visible: Rc::new(move || {
                    let callback = visible_fixture.borrow().on_query.clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                    visible_fixture.borrow().visible
                }),
                editable: Rc::new(move || {
                    let fixture = editable_fixture.borrow();
                    fixture.visible && fixture.editable
                }),
                dismiss: Rc::new(move || {
                    let callback = {
                        let mut fixture = dismiss_fixture.borrow_mut();
                        fixture.dismissals += 1;
                        let callback = if fixture.visible {
                            fixture
                                .active
                                .as_ref()
                                .map(|active| Rc::clone(&active.visibility))
                        } else {
                            None
                        };
                        fixture.visible = false;
                        fixture.editable = false;
                        callback
                    };
                    let after = dismiss_fixture.borrow().on_dismiss.clone();
                    if let Some(after) = after {
                        after();
                    }
                    if let Some(callback) = callback {
                        callback(false);
                    }
                }),
                select: Rc::new(move |index| {
                    let mut fixture = select_fixture.borrow_mut();
                    fixture.selections += 1;
                    fixture.last_index = index;
                }),
            });
            fixture.borrow_mut().previous = Some(previous);
            Guard { fixture }
        }
    }

    struct Guard {
        fixture: Rc<RefCell<Fixture>>,
    }

    impl std::ops::Deref for Guard {
        type Target = Rc<RefCell<Fixture>>;

        fn deref(&self) -> &Self::Target {
            &self.fixture
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            {
                let mut fixture = self.fixture.borrow_mut();
                fixture.on_show = None;
                fixture.on_dismiss = None;
                fixture.on_query = None;
            }
            dismiss_all();
            if let Some(previous) = self.fixture.borrow_mut().previous.take() {
                replace_backend(previous);
            }
        }
    }

    fn options_with(
        owner: Arc<()>,
        edited: Rc<Cell<i32>>,
        selected: Rc<Cell<i32>>,
        confirmed: Rc<Cell<i32>>,
        added: Rc<Cell<i32>>,
        deleted: Rc<Cell<i32>>,
    ) -> EditableOptions {
        EditableOptions {
            owner: Some(owner),
            on_visibility: Rc::new(|_| {}),
            on_edited: Rc::new(move |_, _| {
                edited.set(edited.get() + 1);
            }),
            on_selected: Rc::new(move |_| {
                selected.set(selected.get() + 1);
            }),
            on_confirm: Rc::new(move || {
                confirmed.set(confirmed.get() + 1);
            }),
            on_add: Rc::new(move || {
                added.set(added.get() + 1);
            }),
            on_delete: Rc::new(move || {
                deleted.set(deleted.get() + 1);
            }),
        }
    }

    fn fail(text: &str) -> bool {
        eprintln!("ROI preview ownership FAILED: {text}");
        false
    }

    fn probe() -> bool {
        {
            let fixture = Fixture::install();
            let a = Arc::new(());
            let b = Arc::new(());
            let a_hidden = Rc::new(Cell::new(0));
            let edited = Rc::new(Cell::new(0));
            let selected = Rc::new(Cell::new(0));
            let confirmed = Rc::new(Cell::new(0));
            let added = Rc::new(Cell::new(0));
            let deleted = Rc::new(Cell::new(0));
            let mut options_a = options_with(
                Arc::clone(&a),
                Rc::clone(&edited),
                Rc::clone(&selected),
                Rc::clone(&confirmed),
                Rc::clone(&added),
                Rc::clone(&deleted),
            );
            let hidden_count = Rc::clone(&a_hidden);
            options_a.on_visibility = Rc::new(move |visible| {
                if !visible {
                    hidden_count.set(hidden_count.get() + 1);
                }
            });
            if !show(options_a) {
                return fail("first show");
            }
            let old = fixture.borrow().active.clone().expect("active");
            let options_b = options_with(
                Arc::clone(&b),
                Rc::clone(&edited),
                Rc::clone(&selected),
                Rc::clone(&confirmed),
                Rc::clone(&added),
                Rc::clone(&deleted),
            );
            if !show(options_b) {
                return fail("replacement show");
            }
            if is_visible(Some(&a))
                || is_editable(Some(&a))
                || !is_visible(Some(&b))
                || !is_editable(Some(&b))
            {
                return fail("visibility/editability owner isolation");
            }
            set_active_roi_index(3, Some(&a));
            dismiss(Some(Arc::clone(&a)));
            if fixture.borrow().selections != 0
                || fixture.borrow().dismissals != 0
                || !fixture.borrow().visible
            {
                return fail("old owner cannot select/dismiss replacement");
            }
            (old.on_edited)(0, [1, 2, 3, 4]);
            (old.on_selected)(0);
            (old.on_confirm)();
            (old.on_add)();
            (old.on_delete)();
            if edited.get() != 0
                || selected.get() != 0
                || confirmed.get() != 0
                || added.get() != 0
                || deleted.get() != 0
            {
                return fail("retired action callbacks inert");
            }
            let hidden = fixture.borrow().hidden.first().map(Rc::clone);
            let Some(hidden) = hidden else {
                return fail("replaced visibility retained");
            };
            hidden(false);
            if a_hidden.get() != 1 || !is_visible(Some(&b)) || fixture.borrow().dismissals != 0 {
                return fail("late hidden event cannot retire replacement");
            }
            let current = fixture.borrow().active.clone().expect("current");
            (current.on_edited)(0, [1, 2, 3, 4]);
            (current.on_selected)(0);
            (current.on_confirm)();
            (current.on_add)();
            (current.on_delete)();
            set_active_roi_index(2, Some(&b));
            if edited.get() != 1
                || selected.get() != 1
                || confirmed.get() != 1
                || added.get() != 1
                || deleted.get() != 1
                || fixture.borrow().last_index != 2
            {
                return fail("current actions and selection retained");
            }
            dismiss_all();
            if is_visible(None) || fixture.borrow().visible {
                return fail("explicit global shutdown retained");
            }
        }
        {
            let fixture = Fixture::install();
            let b = Arc::new(());
            let leaked = Rc::new(Cell::new(0));
            let leaked_show = Rc::clone(&leaked);
            let b_show = Arc::clone(&b);
            fixture.borrow_mut().on_show = Some(Rc::new(move || {
                if is_visible(Some(&b_show)) || is_editable(Some(&b_show)) {
                    leaked_show.set(leaked_show.get() + 1);
                }
                set_active_roi_index(9, Some(&b_show));
            }));
            let published = show(EditableOptions {
                owner: Some(Arc::clone(&b)),
                ..EditableOptions::default()
            });
            let selections = fixture.borrow().selections;
            if !published || leaked.get() != 0 || selections != 0 || !is_visible(Some(&b)) {
                return fail("show is not visible until publication");
            }
            dismiss_all();
            fixture.borrow_mut().selections = 0;
            fixture.borrow_mut().dismissals = 0;
            fixture.borrow_mut().shown.clear();
            let nested = Rc::new(Cell::new(false));
            let nested_flag = Rc::clone(&nested);
            let b_owner = Arc::clone(&b);
            fixture.borrow_mut().on_show = Some(Rc::new(move || {
                if !nested_flag.get() {
                    nested_flag.set(true);
                    show(EditableOptions {
                        owner: Some(Arc::clone(&b_owner)),
                        ..EditableOptions::default()
                    });
                }
            }));
            let a = Arc::new(());
            let started = show(EditableOptions {
                owner: Some(Arc::clone(&a)),
                ..EditableOptions::default()
            });
            let shown_count = fixture.borrow().shown.len();
            let b_visible = is_visible(Some(&b));
            let a_visible = is_visible(Some(&a));
            if started || !b_visible || a_visible || shown_count != 1 {
                return fail("reentrant show cannot publish obsolete window");
            }
            fixture.borrow_mut().on_show = None;
            let fixture_re = Rc::clone(&fixture);
            let a_re = Arc::new(());
            fixture.borrow_mut().on_dismiss = Some(Rc::new(move || {
                fixture_re.borrow_mut().on_dismiss = None;
                show(EditableOptions {
                    owner: Some(Arc::clone(&a_re)),
                    ..EditableOptions::default()
                });
            }));
            dismiss(Some(b));
            if !fixture.borrow().visible {
                return fail("dismissal reentry preserves new owner");
            }
        }
        {
            let fixture = Fixture::install();
            let owner = Arc::new(());
            if !show(EditableOptions {
                owner: Some(Arc::clone(&owner)),
                ..EditableOptions::default()
            }) {
                return fail("query setup");
            }
            let fixture_q = Rc::clone(&fixture);
            let owner_q = Arc::clone(&owner);
            fixture.borrow_mut().on_query = Some(Rc::new(move || {
                fixture_q.borrow_mut().on_query = None;
                show(EditableOptions {
                    owner: Some(Arc::clone(&owner_q)),
                    ..EditableOptions::default()
                });
            }));
            if hide(Some(&owner)) || !is_visible(Some(&owner)) || fixture.borrow().dismissals != 0 {
                return fail("stale hide query cannot close newer same-owner generation");
            }
        }
        {
            let fixture = Fixture::install();
            let owner = Arc::new(());
            let confirmed = Rc::new(Cell::new(0));
            let confirmed_body = Rc::clone(&confirmed);
            if !show(EditableOptions {
                owner: Some(Arc::clone(&owner)),
                on_confirm: Rc::new(move || confirmed_body.set(confirmed_body.get() + 1)),
                ..EditableOptions::default()
            }) {
                return fail("lease setup");
            }
            let old = fixture.borrow().active.clone().expect("lease request");
            drop(owner);
            if (old.current)() {
                return fail("backend must not retain caller owner");
            }
            (old.on_confirm)();
            if confirmed.get() != 0 {
                return fail("expired owner callback");
            }
            let fresh = Arc::new(());
            fixture.borrow_mut().show_result = false;
            if show(EditableOptions {
                owner: Some(fresh.clone()),
                ..EditableOptions::default()
            }) || fixture.borrow().visible
                || is_visible(Some(&fresh))
                || is_editable(Some(&fresh))
            {
                return fail("failed replacement clears partial native resource");
            }
        }
        {
            let fixture = Fixture::install();
            let editor_a = PreviewLease::new();
            let editor_b = PreviewLease::new();
            let edited = Rc::new(Cell::new(0));
            let edited_body = Rc::clone(&edited);
            if !show(EditableOptions {
                owner: Some(editor_a.owner()),
                on_edited: Rc::new(move |_, _| edited_body.set(edited_body.get() + 1)),
                ..EditableOptions::default()
            }) {
                return fail("editor show");
            }
            let old = fixture.borrow().active.clone().expect("editor request");
            if !show(EditableOptions {
                owner: Some(editor_b.owner()),
                ..EditableOptions::default()
            }) {
                return fail("second editor show");
            }
            editor_a.dismiss_owned();
            drop(editor_a);
            if !is_visible(Some(&editor_b.owner())) || fixture.borrow().dismissals != 0 {
                return fail("unrelated editor rebind/destructor cannot close preview");
            }
            (old.on_edited)(0, [1, 2, 30, 40]);
            (old.on_confirm)();
            if edited.get() != 0 || !is_visible(Some(&editor_b.owner())) {
                return fail("destroyed editor callbacks cannot edit/close current document");
            }
            drop(editor_b);
            if fixture.borrow().visible || fixture.borrow().dismissals != 1 {
                return fail("owning editor destructor releases its preview");
            }
        }
        {
            let fixture = Fixture::install();
            let other = Arc::new(());
            if !show(EditableOptions {
                owner: Some(Arc::clone(&other)),
                ..EditableOptions::default()
            }) {
                return fail("dialog setup");
            }
            let dialog = BlockEditorLease::new();
            dialog.reject();
            drop(dialog);
            if !is_visible(Some(&other)) || fixture.borrow().dismissals != 0 {
                return fail("block-dialog reject/teardown cannot close unrelated preview");
            }
        }
        {
            let fixture = Fixture::install();
            let mut first = FirstRoiPresenter::new();
            let mut second = FirstRoiPresenter::new();
            if !first.begin(EditableOptions::default())
                || !second.begin(EditableOptions::default())
                || !fixture.borrow().visible
            {
                return fail("controller presentation");
            }
            drop(first);
            if !fixture.borrow().visible || fixture.borrow().dismissals != 0 {
                return fail("same host controller owners stay independent");
            }
            drop(second);
            if fixture.borrow().visible || fixture.borrow().dismissals != 1 {
                return fail("owning first-ROI controller destructor releases preview");
            }
        }
        true
    }

    #[test]
    fn roi_preview_ownership_matches_scripted_probe() {
        assert!(probe());
    }
}
