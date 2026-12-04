//! Scoped workflow notes, preview lifetime, and running-feature selection.
//!
//! A feature id is not an execution note. Profile and library scopes keep
//! separate loop timing, and a library preview must not replace the saved
//! selection. The real editor window and its settings file stay outside this
//! decision.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use pipbong_policy::{
    is_session_active, FeatureRunMode, SessionRunPolicyInput, TriggerSessionPhase,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunVisual {
    ActiveRun,
    TriggerWatch,
    TriggerCooldown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feat {
    pub id: String,
    pub name: String,
}

impl Feat {
    pub fn new(name: impl Into<String>) -> Rc<Self> {
        Self::with_id("same", name)
    }

    pub fn with_id(id: impl Into<String>, name: impl Into<String>) -> Rc<Self> {
        Rc::new(Self {
            id: id.into(),
            name: name.into(),
        })
    }
}

#[derive(Debug, Default)]
pub struct EditorProject {
    features: Vec<Rc<Feat>>,
}

impl EditorProject {
    pub fn add(&mut self, feature: Rc<Feat>) -> Rc<Feat> {
        self.features.push(Rc::clone(&feature));
        feature
    }

    pub fn feature_by_id(&self, id: &str) -> Option<Rc<Feat>> {
        self.features
            .iter()
            .find(|feature| feature.id == id)
            .cloned()
    }

    pub fn first_id(&self) -> Option<String> {
        self.features.first().map(|feature| feature.id.clone())
    }

    pub fn contains(&self, id: &str) -> bool {
        self.feature_by_id(id).is_some()
    }
}

#[derive(Clone)]
struct Feedback {
    durations: Vec<i64>,
    active: i32,
    has_loop: bool,
    loop_number: i32,
}

#[derive(Default)]
struct EditorState {
    epoch: u64,
    scope: String,
    bound_id: String,
    feature: Option<Weak<Feat>>,
    lifetime: Option<Rc<Feat>>,
    pick: bool,
    pick_listener: Option<Rc<dyn Fn(bool)>>,
    feedback: BTreeMap<String, Feedback>,
    durations: Vec<i64>,
    active: i32,
    has_loop: bool,
    loop_number: i32,
    editing: bool,
    directory: String,
    profile_name: String,
}

impl EditorState {
    fn feedback_key(&self, feature_id: &str) -> String {
        format!("{}:{}{}", self.scope.len(), self.scope, feature_id)
    }

    fn save(&mut self) {
        if self.bound_id.is_empty() {
            return;
        }
        let key = self.feedback_key(&self.bound_id);
        self.feedback.insert(
            key,
            Feedback {
                durations: self.durations.clone(),
                active: self.active,
                has_loop: self.has_loop,
                loop_number: self.loop_number,
            },
        );
    }

    fn restore(&mut self, feature_id: &str) {
        let key = self.feedback_key(feature_id);
        let Some(saved) = self.feedback.get(&key).cloned() else {
            self.clear_view();
            return;
        };
        self.durations = saved.durations;
        self.active = saved.active;
        self.has_loop = saved.has_loop;
        self.loop_number = if saved.has_loop { saved.loop_number } else { 0 };
    }

    fn clear_view(&mut self) {
        self.durations.clear();
        self.active = -1;
        self.has_loop = false;
        self.loop_number = 0;
    }
}

pub struct EditorPanel {
    state: RefCell<EditorState>,
}

impl Default for EditorPanel {
    fn default() -> Self {
        Self {
            state: RefCell::new(EditorState {
                active: -1,
                editing: true,
                ..EditorState::default()
            }),
        }
    }
}

impl EditorPanel {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn set_pick_listener(&self, listener: Rc<dyn Fn(bool)>) {
        self.state.borrow_mut().pick_listener = Some(listener);
    }

    pub fn bind_feature(&self, feature: Option<Rc<Feat>>, lifetime: Option<Rc<Feat>>, scope: &str) {
        let epoch = {
            let mut state = self.state.borrow_mut();
            state.epoch += 1;
            state.epoch
        };
        let changed = {
            let mut state = self.state.borrow_mut();
            let stored = state.feature.clone();
            let old = stored.as_ref().and_then(Weak::upgrade);
            if old.is_some() {
                state.save();
            }
            let pointer_changed = match (&old, &feature) {
                (Some(left), Some(right)) => !Rc::ptr_eq(left, right),
                (None, None) => stored.is_some(),
                _ => true,
            };
            let changed = pointer_changed || state.scope != scope;
            if changed {
                state.feature = None;
            }
            changed
        };
        if changed {
            self.set_pick(false);
            if self.state.borrow().epoch != epoch {
                return;
            }
        }
        let mut state = self.state.borrow_mut();
        if state.epoch != epoch {
            return;
        }
        state.scope = scope.to_string();
        state.lifetime = lifetime;
        state.bound_id = feature
            .as_ref()
            .map(|feature| feature.id.clone())
            .unwrap_or_default();
        state.feature = feature.as_ref().map(Rc::downgrade);
        if let Some(feature) = feature {
            let id = feature.id.clone();
            state.restore(&id);
        } else {
            state.clear_view();
        }
    }

    pub fn set_feature(&self, feature: Option<Rc<Feat>>) {
        let (lifetime, scope) = {
            let state = self.state.borrow();
            let old = state.feature.as_ref().and_then(Weak::upgrade);
            let lifetime = if same_feat(old.as_ref(), feature.as_ref()) {
                state.lifetime.clone()
            } else {
                None
            };
            (lifetime, state.scope.clone())
        };
        self.bind_feature(feature, lifetime, &scope);
    }

    pub fn set_pick(&self, active: bool) {
        let listener = {
            let mut state = self.state.borrow_mut();
            if state.pick == active {
                return;
            }
            state.pick = active;
            state.pick_listener.clone()
        };
        if let Some(listener) = listener {
            listener(active);
        }
    }

    pub fn set_loop_timing(&self, loop_number: i32) {
        let mut state = self.state.borrow_mut();
        state.has_loop = true;
        state.loop_number = loop_number;
    }

    pub fn clear_loop(&self) {
        let mut state = self.state.borrow_mut();
        state.has_loop = false;
        state.loop_number = 0;
    }

    pub fn set_active(&self, index: i32) {
        self.state.borrow_mut().active = index;
    }

    pub fn clear_highlight(&self) {
        self.state.borrow_mut().active = -1;
    }

    pub fn set_block_duration(&self, index: usize, ms: i64) {
        let mut state = self.state.borrow_mut();
        if state.durations.len() <= index {
            state.durations.resize(index + 1, 0);
        }
        state.durations[index] = ms;
    }

    pub fn block_duration(&self, index: usize) -> i64 {
        self.state
            .borrow()
            .durations
            .get(index)
            .copied()
            .unwrap_or(0)
    }

    pub fn displayed_feature(&self) -> Option<Rc<Feat>> {
        self.state.borrow().feature.as_ref().and_then(Weak::upgrade)
    }

    pub fn scope(&self) -> String {
        self.state.borrow().scope.clone()
    }

    pub fn pick(&self) -> bool {
        self.state.borrow().pick
    }

    pub fn has_loop(&self) -> bool {
        self.state.borrow().has_loop
    }

    pub fn loop_number(&self) -> i32 {
        self.state.borrow().loop_number
    }

    pub fn active(&self) -> i32 {
        self.state.borrow().active
    }

    pub fn editing(&self) -> bool {
        self.state.borrow().editing
    }

    pub fn set_editing(&self, enabled: bool) {
        self.state.borrow_mut().editing = enabled;
    }

    pub fn set_directory(&self, directory: &str) {
        self.state.borrow_mut().directory = directory.to_string();
    }

    pub fn set_profile_name(&self, name: &str) {
        self.state.borrow_mut().profile_name = name.to_string();
    }
}

fn same_feat(left: Option<&Rc<Feat>>, right: Option<&Rc<Feat>>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => Rc::ptr_eq(left, right),
        (None, None) => true,
        _ => false,
    }
}

#[derive(Clone)]
pub struct Source {
    pub project: Rc<RefCell<EditorProject>>,
    pub owner: String,
    pub model_owner: String,
    pub generation: u64,
    pub path: String,
    pub directory: String,
    pub profile_name: String,
    pub preview_directory: String,
    pub selected_id: String,
    pub selected: Option<Rc<Feat>>,
    pub preview: Option<Rc<Feat>>,
    pub preview_id: String,
}

impl Source {
    fn ready(&self) -> bool {
        self.model_owner.is_empty() || self.model_owner == self.owner
    }
}

pub struct EditorHost {
    pub source: Rc<dyn Fn() -> Source>,
    pub session: Rc<dyn Fn(&str) -> Option<RunSession>>,
    pub timing: Rc<dyn Fn(&RunSession)>,
    pub changed: Rc<dyn Fn()>,
    pub clear_preview: Rc<dyn Fn()>,
    pub auto_select: Rc<dyn Fn() -> bool>,
    pub pending: Rc<dyn Fn(&str) -> Vec<String>>,
}

#[derive(Clone)]
pub struct RunSession {
    pub feature_id: String,
    pub profile_id: String,
    pub context: u64,
    pub engine: u64,
    pub hold_repeat_generation: u64,
    pub running_block_index: i32,
    pub last_loop_number: i32,
    pub running_mode: FeatureRunMode,
    pub repeat_session: bool,
    pub hold_run_active: bool,
    pub trigger_phase: TriggerSessionPhase,
}

impl RunSession {
    fn policy(&self) -> SessionRunPolicyInput {
        SessionRunPolicyInput {
            running_mode: self.running_mode,
            trigger_phase: self.trigger_phase,
            repeat_session: self.repeat_session,
            hold_run_active: self.hold_run_active,
            ..SessionRunPolicyInput::default()
        }
    }

    fn same_identity(&self, other: &RunSession) -> bool {
        self.context == other.context
            && self.profile_id == other.profile_id
            && self.engine == other.engine
            && self.hold_repeat_generation == other.hold_repeat_generation
    }
}

struct ListState {
    project: Option<Rc<RefCell<EditorProject>>>,
    selected: Option<Rc<Feat>>,
    listener: Option<Rc<dyn Fn()>>,
}

pub struct FeatureList {
    state: RefCell<ListState>,
}

impl FeatureList {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            state: RefCell::new(ListState {
                project: None,
                selected: None,
                listener: None,
            }),
        })
    }

    pub fn set_listener(&self, listener: Rc<dyn Fn()>) {
        self.state.borrow_mut().listener = Some(listener);
    }

    pub fn set_project(&self, project: Rc<RefCell<EditorProject>>) {
        self.state.borrow_mut().project = Some(project);
    }

    pub fn selected_id(&self) -> String {
        self.state
            .borrow()
            .selected
            .as_ref()
            .map(|feature| feature.id.clone())
            .unwrap_or_default()
    }

    pub fn selected(&self) -> Option<Rc<Feat>> {
        self.state.borrow().selected.clone()
    }

    pub fn select_id(&self, id: &str) {
        let (selected, listener) = {
            let state = self.state.borrow();
            let selected = state
                .project
                .as_ref()
                .and_then(|project| project.borrow().feature_by_id(id));
            (selected, state.listener.clone())
        };
        self.state.borrow_mut().selected = selected;
        if let Some(listener) = listener {
            listener();
        }
    }
}

struct Ticket {
    source: Source,
    editor: Rc<EditorPanel>,
    list: Rc<FeatureList>,
    valid: bool,
}

struct Inner {
    editor: Weak<EditorPanel>,
    list: Weak<FeatureList>,
    host: EditorHost,
    settings: RefCell<BTreeMap<String, String>>,
}

pub struct WorkspaceEditor {
    inner: Rc<Inner>,
}

pub struct EditorHandle {
    inner: Weak<Inner>,
}

impl Clone for EditorHandle {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl WorkspaceEditor {
    pub fn open(
        editor: &Rc<EditorPanel>,
        list: &Rc<FeatureList>,
        host: EditorHost,
    ) -> (Self, EditorHandle) {
        let inner = Rc::new(Inner {
            editor: Rc::downgrade(editor),
            list: Rc::downgrade(list),
            host,
            settings: RefCell::new(BTreeMap::new()),
        });
        (
            Self {
                inner: Rc::clone(&inner),
            },
            EditorHandle {
                inner: Rc::downgrade(&inner),
            },
        )
    }

    pub fn set_saved(&self, key: &str, value: &str) {
        self.inner
            .settings
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
    }

    pub fn saved(&self, key: &str) -> String {
        self.inner
            .settings
            .borrow()
            .get(key)
            .cloned()
            .unwrap_or_default()
    }
}

impl EditorHandle {
    pub fn refresh(&self) {
        refresh(&self.inner);
    }

    pub fn save_selection(&self) {
        save_selection(&self.inner);
    }

    pub fn restore_selection(&self) {
        restore_selection(&self.inner);
    }

    pub fn select_running(&self, feature: Option<Rc<Feat>>) {
        select_running(&self.inner, feature);
    }

    pub fn visuals(&self) -> BTreeMap<String, RunVisual> {
        visuals(&self.inner)
    }

    pub fn displayed(&self, session: Option<&RunSession>) -> bool {
        displayed(&self.inner, session)
    }

    pub fn selection_changed(&self) {
        selection_changed(&self.inner);
    }
}

fn ticket(inner: &Weak<Inner>) -> Option<Ticket> {
    let strong = inner.upgrade()?;
    let editor = strong.editor.upgrade()?;
    let list = strong.list.upgrade()?;
    let source = (strong.host.source)();
    let again = (strong.host.source)();
    let valid = same_source(&source, &again);
    Some(Ticket {
        source,
        editor,
        list,
        valid,
    })
}

fn same_source(left: &Source, right: &Source) -> bool {
    Rc::ptr_eq(&left.project, &right.project)
        && left.owner == right.owner
        && left.model_owner == right.model_owner
        && left.generation == right.generation
        && left.path == right.path
        && same_feat(left.selected.as_ref(), right.selected.as_ref())
        && left.selected_id == right.selected_id
        && same_feat(left.preview.as_ref(), right.preview.as_ref())
        && left.preview_id == right.preview_id
        && left.directory == right.directory
        && left.profile_name == right.profile_name
        && left.preview_directory == right.preview_directory
}

fn owns(source: &Source, session: &RunSession) -> bool {
    if !source.ready() {
        return false;
    }
    if !session.profile_id.is_empty() {
        return session.profile_id == source.owner;
    }
    source.project.borrow().contains(&session.feature_id)
}

fn refresh(inner: &Weak<Inner>) {
    let Some(ticket) = ticket(inner) else {
        return;
    };
    if !ticket.valid || !ticket.source.ready() {
        return;
    }
    let strong = inner.upgrade();
    let Some(strong) = strong else {
        return;
    };
    let host_changed = Rc::clone(&strong.host.changed);
    let host_timing = Rc::clone(&strong.host.timing);
    let host_session = Rc::clone(&strong.host.session);
    drop(strong);

    let preview = ticket.source.preview.is_some() && !ticket.source.preview_id.is_empty();
    let owner = if preview {
        ticket.source.preview_id.clone()
    } else {
        ticket.source.owner.clone()
    };
    let scope = format!(
        "{}{}:{}{}:{}",
        if preview { "library:" } else { "profile:" },
        owner.len(),
        owner,
        ticket.source.path.len(),
        ticket.source.path
    );
    let directory = if preview {
        ticket.source.preview_directory.clone()
    } else {
        ticket.source.directory.clone()
    };
    ticket.editor.set_directory(&directory);
    if inner.upgrade().is_none() || !still(inner, &ticket.source) {
        return;
    }
    let profile_name = if preview {
        "라이브러리".to_string()
    } else {
        ticket.source.profile_name.clone()
    };
    ticket.editor.set_profile_name(&profile_name);
    if inner.upgrade().is_none() || !still(inner, &ticket.source) {
        return;
    }
    let feature = if preview {
        ticket.source.preview.clone()
    } else {
        ticket.source.selected.clone()
    };
    ticket
        .editor
        .bind_feature(feature.clone(), feature.clone(), &scope);
    if inner.upgrade().is_none() || !still(inner, &ticket.source) {
        return;
    }
    if preview {
        ticket.editor.clear_loop();
        ticket.editor.clear_highlight();
        ticket.editor.set_editing(false);
    } else if let Some(feature_id) = feature.as_ref().map(|feature| feature.id.clone()) {
        if let Some(session) = host_session(&feature_id) {
            if owns(&ticket.source, &session) {
                if session.running_block_index >= 0 {
                    ticket.editor.set_active(session.running_block_index);
                    if inner.upgrade().is_none() || !still(inner, &ticket.source) {
                        return;
                    }
                }
                let identity = session.clone();
                host_timing(&session);
                if inner.upgrade().is_none() {
                    return;
                }
                let Some(now) = host_session(&feature_id) else {
                    return;
                };
                if !now.same_identity(&identity) || !still(inner, &ticket.source) {
                    return;
                }
            }
        }
    } else {
        ticket.editor.clear_loop();
        ticket.editor.clear_highlight();
    }
    if inner.upgrade().is_some() && still(inner, &ticket.source) {
        host_changed();
    }
}

fn still(inner: &Weak<Inner>, pinned: &Source) -> bool {
    let Some(strong) = inner.upgrade() else {
        return false;
    };
    let editor_alive = strong.editor.upgrade().is_some();
    let list_alive = strong.list.upgrade().is_some();
    if !editor_alive || !list_alive {
        return false;
    }
    let now = (strong.host.source)();
    same_source(pinned, &now)
}

fn selection_changed(inner: &Weak<Inner>) {
    let Some(ticket) = ticket(inner) else {
        return;
    };
    if !ticket.valid || !ticket.source.ready() {
        return;
    }
    let clear = {
        let Some(strong) = inner.upgrade() else {
            return;
        };
        Rc::clone(&strong.host.clear_preview)
    };
    clear();
    if !still(inner, &ticket.source) {
        return;
    }
    save_selection(inner);
    if inner.upgrade().is_some() {
        refresh(inner);
    }
}

fn save_selection(inner: &Weak<Inner>) {
    let Some(strong) = inner.upgrade() else {
        return;
    };
    let Some(ticket) = ticket(inner) else {
        return;
    };
    if !ticket.valid
        || !ticket.source.ready()
        || ticket.source.path.is_empty()
        || ticket.source.selected_id.is_empty()
        || ticket.source.preview.is_some()
    {
        return;
    }
    let key = preference_key(&ticket.source.path);
    strong
        .settings
        .borrow_mut()
        .insert(key, ticket.source.selected_id);
}

fn restore_selection(inner: &Weak<Inner>) {
    let Some(ticket) = ticket(inner) else {
        return;
    };
    if !ticket.valid || !ticket.source.ready() || ticket.source.path.is_empty() {
        return;
    }
    let key = preference_key(&ticket.source.path);
    let Some(strong) = inner.upgrade() else {
        return;
    };
    let saved = strong
        .settings
        .borrow()
        .get(&key)
        .cloned()
        .unwrap_or_default();
    drop(strong);
    let chosen = if ticket.source.project.borrow().contains(&saved) {
        saved
    } else {
        ticket
            .source
            .project
            .borrow()
            .first_id()
            .unwrap_or_default()
    };
    if chosen.is_empty() {
        return;
    }
    ticket.list.select_id(&chosen);
}

fn select_running(inner: &Weak<Inner>, feature: Option<Rc<Feat>>) {
    let Some(feature) = feature else {
        return;
    };
    let Some(ticket) = ticket(inner) else {
        return;
    };
    if !ticket.valid || !ticket.source.ready() {
        return;
    }
    let inside = ticket.source.project.borrow().feature_by_id(&feature.id);
    let Some(inside) = inside else {
        return;
    };
    if !Rc::ptr_eq(&inside, &feature) {
        return;
    }
    let allow = {
        let Some(strong) = inner.upgrade() else {
            return;
        };
        (strong.host.auto_select)()
    };
    if !allow {
        return;
    }
    let had_preview = ticket.source.preview.is_some();
    if had_preview {
        let Some(strong) = inner.upgrade() else {
            return;
        };
        let clear = Rc::clone(&strong.host.clear_preview);
        drop(strong);
        clear();
    }
    let Some(strong) = inner.upgrade() else {
        return;
    };
    if strong.editor.upgrade().is_none() || strong.list.upgrade().is_none() {
        return;
    }
    let now = (strong.host.source)();
    drop(strong);
    if !Rc::ptr_eq(&now.project, &ticket.source.project)
        || now.owner != ticket.source.owner
        || now.generation != ticket.source.generation
        || !now
            .project
            .borrow()
            .feature_by_id(&feature.id)
            .is_some_and(|found| Rc::ptr_eq(&found, &feature))
    {
        return;
    }
    if ticket.list.selected_id() != feature.id {
        ticket.list.select_id(&feature.id);
    } else if had_preview {
        refresh(inner);
    }
}

fn displayed(inner: &Weak<Inner>, session: Option<&RunSession>) -> bool {
    let Some(session) = session else {
        return false;
    };
    let Some(ticket) = ticket(inner) else {
        return false;
    };
    if !ticket.valid || ticket.source.preview.is_some() || !owns(&ticket.source, session) {
        return false;
    }
    if ticket.source.selected_id != session.feature_id {
        return false;
    }
    let Some(selected) = ticket.source.selected else {
        return false;
    };
    ticket
        .editor
        .displayed_feature()
        .is_some_and(|shown| Rc::ptr_eq(&shown, &selected))
}

fn visuals(inner: &Weak<Inner>) -> BTreeMap<String, RunVisual> {
    let Some(ticket) = ticket(inner) else {
        return BTreeMap::new();
    };
    if !ticket.valid || !ticket.source.ready() {
        return BTreeMap::new();
    }
    let Some(strong) = inner.upgrade() else {
        return BTreeMap::new();
    };
    let mut visuals = BTreeMap::new();
    if let Some(session) = (strong.host.session)(&ticket.source.selected_id) {
        if owns(&ticket.source, &session) {
            let kind = visual_kind(&session);
            if let Some(kind) = kind {
                visuals.insert(session.feature_id.clone(), kind);
            }
        }
    }
    for id in (strong.host.pending)(&ticket.source.selected_id) {
        visuals.entry(id).or_insert(RunVisual::ActiveRun);
    }
    if !still(inner, &ticket.source) {
        return BTreeMap::new();
    }
    visuals
}

fn visual_kind(session: &RunSession) -> Option<RunVisual> {
    if session.running_mode == FeatureRunMode::Hold {
        return if session.hold_run_active {
            Some(RunVisual::ActiveRun)
        } else {
            None
        };
    }
    if !is_session_active(&session.policy()) {
        return None;
    }
    if session.running_mode != FeatureRunMode::Trigger || !session.repeat_session {
        return Some(RunVisual::ActiveRun);
    }
    match session.trigger_phase {
        TriggerSessionPhase::Monitoring => Some(RunVisual::TriggerWatch),
        TriggerSessionPhase::Cooldown => Some(RunVisual::TriggerCooldown),
        TriggerSessionPhase::RunningAction => Some(RunVisual::ActiveRun),
        TriggerSessionPhase::None => None,
    }
}

pub fn preference_key(path: &str) -> String {
    format!("project/selectedFeatureId/{}", fnv(path))
}

fn fnv(text: &str) -> u32 {
    let mut hash = 2166136261u32;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn fail(message: &str) -> ! {
        panic!("Workspace editor FAILED: {message}");
    }

    fn check(condition: bool, message: &str) {
        if !condition {
            fail(message);
        }
    }

    #[test]
    fn workspace_editor_matches_the_scripted_checks() {
        bindings();
        projection();
        preferences();
        deleted_views();
    }

    fn bindings() {
        let panel = EditorPanel::new();
        let first = Feat::new("A");
        let second = Feat::new("B");
        panel.bind_feature(
            Some(Rc::clone(&first)),
            Some(Rc::clone(&first)),
            "profile:A",
        );
        panel.set_loop_timing(7);
        panel.set_active(0);
        panel.set_block_duration(0, 91);
        panel.bind_feature(
            Some(Rc::clone(&second)),
            Some(Rc::clone(&second)),
            "profile:B",
        );
        check(
            !panel.has_loop() && panel.active() == -1 && panel.block_duration(0) == 0,
            "a different scope starts without the other profile's notes",
        );
        panel.set_loop_timing(9);
        panel.bind_feature(
            Some(Rc::clone(&first)),
            Some(Rc::clone(&first)),
            "profile:A",
        );
        check(
            panel.loop_number() == 7 && panel.active() == 0 && panel.block_duration(0) == 91,
            "returning to a profile restores its own notes",
        );
        panel.set_loop_timing(11);
        panel.set_feature(Some(Rc::clone(&first)));
        check(
            panel.loop_number() == 11,
            "refreshing the same binding keeps the newest note",
        );
        panel.bind_feature(
            Some(Rc::clone(&second)),
            Some(Rc::clone(&second)),
            "library:A",
        );
        check(
            !panel.has_loop() && panel.active() == -1,
            "a library scope does not reuse profile notes",
        );

        let retired = Feat::new("retired");
        let watch = Rc::downgrade(&retired);
        panel.bind_feature(
            Some(Rc::clone(&retired)),
            Some(Rc::clone(&retired)),
            "library:retired",
        );
        panel.set_pick(true);
        drop(retired);
        check(
            watch.upgrade().is_some() && panel.pick(),
            "a preview stays while its binding is current",
        );
        panel.bind_feature(
            Some(Rc::clone(&first)),
            Some(Rc::clone(&first)),
            "profile:A",
        );
        check(
            watch.upgrade().is_none() && !panel.pick(),
            "rebinding releases the preview and the pick",
        );

        let raw = Feat::new("raw");
        panel.set_feature(Some(Rc::clone(&raw)));
        panel.set_pick(true);
        drop(raw);
        panel.set_feature(None);
        check(
            panel.displayed_feature().is_none(),
            "a retired feature detaches from the cached binding",
        );

        let replaced = Rc::new(Cell::new(false));
        let panel_for_pick = Rc::clone(&panel);
        let second_for_pick = Rc::clone(&second);
        let replaced_for_pick = Rc::clone(&replaced);
        panel.set_pick_listener(Rc::new(move |active| {
            if !active && !replaced_for_pick.get() {
                replaced_for_pick.set(true);
                panel_for_pick.bind_feature(
                    Some(Rc::clone(&second_for_pick)),
                    Some(Rc::clone(&second_for_pick)),
                    "profile:B",
                );
            }
        }));
        panel.bind_feature(
            Some(Rc::clone(&first)),
            Some(Rc::clone(&first)),
            "profile:A",
        );
        panel.set_pick(true);
        panel.bind_feature(Some(first), None, "replacement:outer");
        let shown = panel
            .displayed_feature()
            .map(|feature| feature.name.clone())
            .unwrap_or_else(|| "none".to_string());
        check(
            replaced.get()
                && shown == "B"
                && panel.scope() == "profile:B"
                && panel.loop_number() == 9,
            &format!(
                "a pick release rebinding replaces the outer bind (replaced={} shown={} scope={} loop={} pick={})",
                replaced.get(),
                shown,
                panel.scope(),
                panel.loop_number(),
                panel.pick()
            ),
        );
    }

    struct Fixture {
        source: RefCell<Source>,
        sessions: RefCell<BTreeMap<String, RunSession>>,
        pending: RefCell<Vec<String>>,
        auto_select: Rc<Cell<bool>>,
        timing_count: Rc<Cell<i32>>,
        changed: Rc<Cell<i32>>,
        reads: Rc<Cell<i32>>,
        on_timing: RefCell<Option<Rc<dyn Fn()>>>,
        editor: Rc<EditorPanel>,
        list: Rc<FeatureList>,
        controller: RefCell<Option<WorkspaceEditor>>,
        handle: RefCell<Option<EditorHandle>>,
    }

    impl Fixture {
        fn open() -> Rc<Self> {
            let mut project = EditorProject::default();
            let owned = Feat::new("owned");
            let second = Feat::with_id("second", "second");
            project.add(Rc::clone(&owned));
            project.add(second);
            let project = Rc::new(RefCell::new(project));
            let editor = EditorPanel::new();
            let list = FeatureList::new();
            list.set_project(Rc::clone(&project));
            list.select_id("same");
            let source = Source {
                project: Rc::clone(&project),
                owner: "owner".to_string(),
                model_owner: "owner".to_string(),
                generation: 1,
                path: "C:/profiles/owner/project.json".to_string(),
                directory: "C:/profiles/owner".to_string(),
                profile_name: "Owner".to_string(),
                preview_directory: "C:/library".to_string(),
                selected_id: "same".to_string(),
                selected: Some(owned),
                preview: None,
                preview_id: String::new(),
            };
            let fixture = Rc::new(Fixture {
                source: RefCell::new(source),
                sessions: RefCell::new(BTreeMap::new()),
                pending: RefCell::new(Vec::new()),
                auto_select: Rc::new(Cell::new(true)),
                timing_count: Rc::new(Cell::new(0)),
                changed: Rc::new(Cell::new(0)),
                reads: Rc::new(Cell::new(0)),
                on_timing: RefCell::new(None),
                editor,
                list,
                controller: RefCell::new(None),
                handle: RefCell::new(None),
            });
            let host = host_for(&fixture);
            let (controller, handle) = WorkspaceEditor::open(&fixture.editor, &fixture.list, host);
            let handle_for_list = handle.clone();
            fixture
                .list
                .set_listener(Rc::new(move || handle_for_list.selection_changed()));
            *fixture.controller.borrow_mut() = Some(controller);
            *fixture.handle.borrow_mut() = Some(handle);
            fixture
        }

        fn handle(&self) -> EditorHandle {
            self.handle
                .borrow()
                .as_ref()
                .expect("editor handle")
                .clone()
        }
    }

    fn host_for(fixture: &Rc<Fixture>) -> EditorHost {
        let source_fix = Rc::clone(fixture);
        let session_fix = Rc::clone(fixture);
        let timing_fix = Rc::clone(fixture);
        let changed_fix = Rc::clone(fixture);
        let clear_fix = Rc::clone(fixture);
        let auto_fix = Rc::clone(fixture);
        let pending_fix = Rc::clone(fixture);
        EditorHost {
            source: Rc::new(move || {
                source_fix.reads.set(source_fix.reads.get() + 1);
                let mut source = source_fix.source.borrow().clone();
                source.selected = source_fix.list.selected();
                source.selected_id = source_fix.list.selected_id();
                source
            }),
            session: Rc::new(move |id| session_fix.sessions.borrow().get(id).cloned()),
            timing: Rc::new(move |session| {
                timing_fix
                    .timing_count
                    .set(timing_fix.timing_count.get() + 1);
                timing_fix.editor.set_loop_timing(session.last_loop_number);
                let call = timing_fix.on_timing.borrow_mut().take();
                if let Some(call) = call {
                    call();
                }
            }),
            changed: Rc::new(move || {
                changed_fix.changed.set(changed_fix.changed.get() + 1);
            }),
            clear_preview: Rc::new(move || {
                let mut source = clear_fix.source.borrow_mut();
                source.preview = None;
                source.preview_id.clear();
            }),
            auto_select: Rc::new(move || auto_fix.auto_select.get()),
            pending: Rc::new(move |_| pending_fix.pending.borrow().clone()),
        }
    }

    fn projection() {
        let fixture = Fixture::open();
        fixture.handle().refresh();
        fixture.editor.set_loop_timing(3);
        fixture.sessions.borrow_mut().insert(
            "same".to_string(),
            RunSession {
                feature_id: "same".to_string(),
                profile_id: "foreign".to_string(),
                context: 1,
                engine: 1,
                hold_repeat_generation: 1,
                running_block_index: 0,
                last_loop_number: 12,
                running_mode: FeatureRunMode::Trigger,
                repeat_session: true,
                hold_run_active: false,
                trigger_phase: TriggerSessionPhase::Monitoring,
            },
        );
        fixture.handle().refresh();
        check(
            fixture.timing_count.get() == 0 && fixture.editor.loop_number() == 3,
            "a foreign profile cannot overwrite the shown notes",
        );
        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .profile_id = "owner".to_string();
        fixture.handle().refresh();
        check(
            fixture.timing_count.get() == 1
                && fixture.editor.loop_number() == 12
                && fixture.editor.active() == 0
                && fixture.handle().displayed(Some(
                    &fixture.sessions.borrow().get("same").unwrap().clone(),
                )),
            "an owned run publishes its loop once",
        );
        let preview = Feat::new("library");
        {
            let mut source = fixture.source.borrow_mut();
            source.preview = Some(Rc::clone(&preview));
            source.preview_id = "library-entry".to_string();
        }
        fixture.handle().refresh();
        check(
            !fixture.editor.editing()
                && !fixture.editor.has_loop()
                && fixture.editor.active() == -1
                && !fixture.handle().displayed(Some(
                    &fixture.sessions.borrow().get("same").unwrap().clone(),
                ))
                && fixture.timing_count.get() == 1,
            "a library preview hides run notes",
        );
        let foreign = Feat::new("foreign");
        fixture.handle().select_running(Some(foreign));
        fixture.auto_select.set(false);
        let owned = fixture
            .source
            .borrow()
            .project
            .borrow()
            .feature_by_id("same")
            .expect("owned");
        fixture.handle().select_running(Some(Rc::clone(&owned)));
        check(
            fixture.source.borrow().preview.is_some(),
            "selection stays on the preview until auto-select is allowed",
        );
        fixture.auto_select.set(true);
        fixture.handle().select_running(Some(Rc::clone(&owned)));
        check(
            fixture.source.borrow().preview.is_none()
                && fixture
                    .editor
                    .displayed_feature()
                    .is_some_and(|feature| Rc::ptr_eq(&feature, &owned))
                && fixture.handle().displayed(Some(
                    &fixture.sessions.borrow().get("same").unwrap().clone(),
                )),
            "auto-select leaves the preview and shows the owned feature",
        );

        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .trigger_phase = TriggerSessionPhase::Monitoring;
        check(
            fixture.handle().visuals().get("same") == Some(&RunVisual::TriggerWatch),
            "monitoring shows a watch",
        );
        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .trigger_phase = TriggerSessionPhase::Cooldown;
        check(
            fixture.handle().visuals().get("same") == Some(&RunVisual::TriggerCooldown),
            "cooldown shows a cooldown",
        );
        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .trigger_phase = TriggerSessionPhase::RunningAction;
        check(
            fixture.handle().visuals().get("same") == Some(&RunVisual::ActiveRun),
            "a running action shows an active run",
        );
        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .profile_id = "foreign".to_string();
        check(
            fixture.handle().visuals().is_empty(),
            "a foreign profile has no run visuals",
        );
        {
            let mut sessions = fixture.sessions.borrow_mut();
            let session = sessions.get_mut("same").unwrap();
            session.profile_id = "owner".to_string();
            session.running_mode = FeatureRunMode::Hold;
            session.hold_run_active = false;
        }
        fixture.pending.borrow_mut().push("queued".to_string());
        let shown = fixture.handle().visuals();
        check(
            !shown.contains_key("same") && shown.get("queued") == Some(&RunVisual::ActiveRun),
            "a queued hold is shown before the key is down",
        );
        fixture
            .sessions
            .borrow_mut()
            .get_mut("same")
            .unwrap()
            .hold_run_active = true;
        check(
            fixture.handle().visuals().get("same") == Some(&RunVisual::ActiveRun),
            "a held key shows an active run",
        );
        fixture.source.borrow_mut().model_owner = "old-model".to_string();
        let before = fixture.editor.loop_number();
        fixture.handle().refresh();
        check(
            fixture.editor.loop_number() == before
                && !fixture.handle().displayed(Some(
                    &fixture.sessions.borrow().get("same").unwrap().clone(),
                ))
                && fixture.handle().visuals().is_empty(),
            "an unfinished model change freezes the shown run",
        );
        fixture.source.borrow_mut().model_owner = "owner".to_string();
        let changed = fixture.changed.get();
        let fixture_for_timing = Rc::clone(&fixture);
        *fixture.on_timing.borrow_mut() = Some(Rc::new(move || {
            fixture_for_timing
                .sessions
                .borrow_mut()
                .get_mut("same")
                .unwrap()
                .context = 99;
        }));
        fixture.handle().refresh();
        check(
            fixture.changed.get() == changed,
            "a replaced session does not publish a stale refresh",
        );

        let old = Rc::downgrade(&fixture.source.borrow().project);
        let old_during = old.clone();
        let held = Rc::new(Cell::new(false));
        let held_flag = Rc::clone(&held);
        let fixture_for_project = Rc::clone(&fixture);
        *fixture.on_timing.borrow_mut() = Some(Rc::new(move || {
            let mut next_project = EditorProject::default();
            let next = Feat::new("next");
            next_project.add(next);
            let next_project = Rc::new(RefCell::new(next_project));
            fixture_for_project.source.borrow_mut().project = Rc::clone(&next_project);
            fixture_for_project.source.borrow_mut().generation += 1;
            fixture_for_project.list.set_project(next_project);
            fixture_for_project.list.select_id("same");
            fixture_for_project.handle().refresh();
            held_flag.set(old_during.upgrade().is_some());
        }));
        fixture.handle().refresh();
        check(
            held.get()
                && old.upgrade().is_none()
                && fixture
                    .editor
                    .displayed_feature()
                    .is_some_and(|feature| feature.name == "next"),
            "a replaced document stays held until the refresh finishes",
        );

        let fixture_for_drop = Rc::clone(&fixture);
        *fixture.on_timing.borrow_mut() = Some(Rc::new(move || {
            fixture_for_drop.controller.borrow_mut().take();
        }));
        fixture.handle().refresh();
        check(
            fixture.controller.borrow().is_none(),
            "dropping the editor during timing is safe",
        );
    }

    fn preferences() {
        let fixture = Fixture::open();
        let path = fixture.source.borrow().path.clone();
        let key = preference_key(&path);
        fixture
            .controller
            .borrow()
            .as_ref()
            .unwrap()
            .set_saved(&key, "deleted-feature");
        fixture.handle().restore_selection();
        check(
            fixture.list.selected_id() == "same",
            "a missing saved feature falls back to the first one",
        );
        fixture.list.select_id("second");
        check(
            fixture.controller.borrow().as_ref().unwrap().saved(&key) == "second",
            "selecting a feature saves that id",
        );
        let preview = Feat::new("preview");
        {
            let mut source = fixture.source.borrow_mut();
            source.preview = Some(preview);
            source.preview_id = "library-entry".to_string();
        }
        fixture.handle().save_selection();
        check(
            fixture.controller.borrow().as_ref().unwrap().saved(&key) == "second",
            "a preview does not replace the saved selection",
        );
        {
            let mut source = fixture.source.borrow_mut();
            source.preview = None;
            source.preview_id.clear();
            source.model_owner = "partial".to_string();
        }
        fixture
            .controller
            .borrow()
            .as_ref()
            .unwrap()
            .set_saved(&key, "same");
        fixture.handle().restore_selection();
        check(
            fixture.list.selected_id() == "second",
            "an unfinished model does not restore selection",
        );
        fixture.source.borrow_mut().model_owner = "owner".to_string();
        fixture.handle().restore_selection();
        check(
            fixture.list.selected_id() == "same",
            "a ready model restores the saved feature",
        );
    }

    fn deleted_views() {
        let editor = EditorPanel::new();
        let list = FeatureList::new();
        let reads = Rc::new(Cell::new(0));
        let reads_for_host = Rc::clone(&reads);
        let project = Rc::new(RefCell::new(EditorProject::default()));
        let host = EditorHost {
            source: Rc::new(move || {
                reads_for_host.set(reads_for_host.get() + 1);
                Source {
                    project: Rc::clone(&project),
                    owner: "owner".to_string(),
                    model_owner: "owner".to_string(),
                    generation: 1,
                    path: "C:/unused.json".to_string(),
                    directory: String::new(),
                    profile_name: String::new(),
                    preview_directory: String::new(),
                    selected_id: String::new(),
                    selected: None,
                    preview: None,
                    preview_id: String::new(),
                }
            }),
            session: Rc::new(|_| None),
            timing: Rc::new(|_| {}),
            changed: Rc::new(|| {}),
            clear_preview: Rc::new(|| {}),
            auto_select: Rc::new(|| true),
            pending: Rc::new(|_| Vec::new()),
        };
        let (controller, handle) = WorkspaceEditor::open(&editor, &list, host);
        drop(editor);
        drop(list);
        drop(controller);
        handle.refresh();
        handle.save_selection();
        handle.restore_selection();
        handle.select_running(None);
        let _ = handle.visuals();
        check(
            reads.get() == 0 && !handle.displayed(None) && handle.visuals().is_empty(),
            "a removed editor does not ask for the document again",
        );
    }
}
