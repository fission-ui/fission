use crate::{
    action::GlobalState, motion::MotionStateMap, state::LocalStateStore, ui::VideoAudioOptions,
};
use fission_i18n::{I18nRegistry, Locale};
use fission_ir::op::RichTextAnnotation;
use fission_ir::semantics::MouseCursor;
pub use fission_ir::LayoutDirection;
use fission_ir::WidgetId;
use fission_layout::{LayoutPoint, LayoutSize};
use fission_text_engine::{EditTransaction, TextBuffer, TextEdit};
use fission_theme::{DesignMode, Theme};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Effective motion preference used by every declarative animation surface.
///
/// Shells seed this from the host accessibility setting when that setting is
/// available. Applications may also set it through their normal `Env`
/// configuration or synchronization hook.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPreference {
    /// Play declared transitions and decorative motion normally.
    #[default]
    Standard,
    /// Resolve state changes immediately and suppress decorative motion.
    Reduced,
}

/// Whether widgets play their built-in motion when an app leaves it unset.
///
/// Unlike [`MotionPreference`], shells never change this: it is the app's own
/// choice. Widgets whose `motion` is set explicitly still play it; use
/// [`MotionPreference::Reduced`] to make every animation instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetMotion {
    /// Widgets without explicit motion play their subtle built-in motion.
    #[default]
    Standard,
    /// Widgets without explicit motion render without animation.
    Off,
}

impl WidgetMotion {
    /// Returns whether widgets play their built-in motion by default.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::Standard)
    }
}

impl MotionPreference {
    /// Returns whether declarative motion must be reduced for this environment.
    pub const fn is_reduced(self) -> bool {
        matches!(self, Self::Reduced)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct WindowInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum WindowTitle {
    Plain(String),
    // Rich(WindowTitleContent),
}

impl Default for WindowTitle {
    fn default() -> Self {
        Self::Plain("Fission".into())
    }
}

impl WindowTitle {
    pub fn plain(title: impl Into<String>) -> Self {
        Self::Plain(title.into())
    }

    pub fn plain_text(&self) -> &str {
        match self {
            Self::Plain(title) => title,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowEnv {
    pub title: WindowTitle,
    /// Observed native maximization state, or `None` on other targets.
    #[serde(default)]
    pub maximized: Option<bool>,
}

/// Browser-compatible route location supplied by the host shell.
///
/// Only `pathname` is required. The remaining fields mirror `window.location`
/// so desktop, web, and embedded hosts can pass richer navigation context
/// without coupling applications to a specific shell implementation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RouteLocation {
    pub pathname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
}

impl Default for RouteLocation {
    fn default() -> Self {
        Self::new("/")
    }
}

impl RouteLocation {
    pub fn new(pathname: impl Into<String>) -> Self {
        Self {
            pathname: pathname.into(),
            host: None,
            hash: None,
            hostname: None,
            href: None,
            origin: None,
            port: None,
            protocol: None,
            search: None,
        }
    }

    /// Parses a logical route into pathname, query, and fragment fields.
    ///
    /// Both `/projects/42` and `#/projects/42` produce the same pathname. This
    /// parser is intentionally origin-free; browser shells populate the host,
    /// origin, protocol, and full href from `window.location`.
    pub fn from_route(route: impl AsRef<str>) -> Self {
        let route = route.as_ref().trim();
        let logical = route.strip_prefix("#/").map_or(route, |path| {
            if path.is_empty() {
                "/"
            } else {
                // Preserve the leading slash removed as part of `#/`.
                route.strip_prefix('#').unwrap_or(route)
            }
        });
        let (path_and_query, fragment) = logical.split_once('#').unwrap_or((logical, ""));
        let (path, query) = path_and_query
            .split_once('?')
            .unwrap_or((path_and_query, ""));
        let pathname = if path.is_empty() {
            "/".to_string()
        } else if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        Self {
            pathname,
            hash: (!fragment.is_empty()).then(|| format!("#{fragment}")),
            search: (!query.is_empty()).then(|| format!("?{query}")),
            ..Self::default()
        }
    }

    /// Returns the origin-free logical route represented by this location.
    pub fn logical_route(&self) -> String {
        let mut route = if self.pathname.is_empty() {
            "/".to_string()
        } else {
            self.pathname.clone()
        };
        if let Some(search) = &self.search {
            if !search.is_empty() {
                if !search.starts_with('?') {
                    route.push('?');
                }
                route.push_str(search);
            }
        }
        if let Some(hash) = &self.hash {
            // In Web hash-routing mode the browser hash is the transport for
            // `pathname` and `search`, both of which are already represented
            // above. Only append an ordinary fragment.
            if !hash.is_empty() && !hash.starts_with("#/") {
                if !hash.starts_with('#') {
                    route.push('#');
                }
                route.push_str(hash);
            }
        }
        route
    }
}

// Static environment data (Theme, I18n)
#[derive(Clone)]
pub struct Env {
    pub theme: Theme,
    /// App-wide logical direction for horizontal layout and interaction.
    pub layout_direction: LayoutDirection,
    /// App-wide accessibility preference for declarative motion.
    pub motion_preference: MotionPreference,
    /// App-wide default for widgets' built-in motion. Shells never override it.
    pub widget_motion: WidgetMotion,
    /// Whether the app uses Fission's own look everywhere (the default) or its
    /// host platform's native look. Shells set this through `with_platform_look`.
    pub platform_look: fission_theme::PlatformLook,
    /// The platform the app runs on.
    pub host_platform: fission_theme::HostPlatform,
    /// Current light/dark appearance reported by the host platform.
    ///
    /// Applications that offer a "System" preference can select their generated
    /// design-system theme from this value during environment synchronization.
    pub system_theme_mode: DesignMode,
    pub i18n: I18nRegistry,
    pub locale: Locale,
    pub window: WindowEnv,
    pub current_route: RouteLocation,
    pub window_insets: WindowInsets,
    pub viewport_size: LayoutSize,
    /// Host accessibility text scaling applied when a text widget does not
    /// provide an explicit scaler.
    pub text_scaler: crate::ui::TextScaler,
    pub measurer: Option<Arc<dyn fission_layout::TextMeasurer>>,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            layout_direction: LayoutDirection::default(),
            motion_preference: MotionPreference::default(),
            widget_motion: WidgetMotion::default(),
            platform_look: fission_theme::PlatformLook::default(),
            host_platform: fission_theme::HostPlatform::current(),
            system_theme_mode: DesignMode::Light,
            i18n: I18nRegistry::new(),
            locale: Locale::default(),
            window: WindowEnv::default(),
            current_route: RouteLocation::default(),
            window_insets: WindowInsets::default(),
            viewport_size: LayoutSize::default(),
            text_scaler: crate::ui::TextScaler::default(),
            measurer: None,
        }
    }
}

impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Env")
            .field("theme", &self.theme)
            .field("layout_direction", &self.layout_direction)
            .field("motion_preference", &self.motion_preference)
            .field("widget_motion", &self.widget_motion)
            .field("system_theme_mode", &self.system_theme_mode)
            .field("locale", &self.locale)
            .field("window", &self.window)
            .field("current_route", &self.current_route)
            .field("window_insets", &self.window_insets)
            .field("viewport_size", &self.viewport_size)
            .field("text_scaler", &self.text_scaler)
            .finish()
    }
}

impl Env {
    /// Returns the translation of `key` for the current locale, or `key` itself
    /// when the active translations do not define it.
    ///
    /// Falling back to the key keeps a missing translation visible and
    /// searchable instead of rendering an empty label.
    pub fn tr(&self, key: &str) -> String {
        self.i18n
            .get(&self.locale, key)
            .map_or_else(|| key.to_string(), str::to_string)
    }

    pub fn new(measurer: Arc<dyn fission_layout::TextMeasurer>) -> Self {
        Self {
            theme: Theme::default(),
            layout_direction: LayoutDirection::default(),
            motion_preference: MotionPreference::default(),
            widget_motion: WidgetMotion::default(),
            platform_look: fission_theme::PlatformLook::default(),
            host_platform: fission_theme::HostPlatform::current(),
            system_theme_mode: DesignMode::Light,
            i18n: I18nRegistry::new(),
            locale: Locale::default(),
            window: WindowEnv::default(),
            current_route: RouteLocation::default(),
            window_insets: WindowInsets::default(),
            viewport_size: LayoutSize::default(),
            text_scaler: crate::ui::TextScaler::default(),
            measurer: Some(measurer),
        }
    }
}

pub trait Clipboard: Send + Sync {
    fn get_text(&self) -> Option<String>;
    fn set_text(&self, text: &str);
}

pub trait ImeHandler: Send + Sync {
    fn set_ime_allowed(&self, allowed: bool);
    fn set_ime_cursor_area(&self, rect: fission_layout::LayoutRect);
    /// Synchronizes the complete authoritative value for the focused editing
    /// session. Platform adapters must not retain an independent text value.
    fn set_editing_value(&self, _value: &crate::TextEditingValue) {}
}

// Runtime state managed by framework (Interaction)
#[derive(Clone, Debug, Default)]
pub struct RuntimeState {
    pub local_widget_state: LocalStateStore,
    pub scroll: ScrollStateMap,
    pub viewport: crate::input::viewport::ViewportStateMap,
    pub range_slider: crate::input::range_slider::RangeSliderStateMap,
    pub video: VideoStateMap,
    pub web: WebStateMap,
    pub motion: MotionStateMap,
    pub interaction: InteractionStateMap,
    pub text_edit: TextEditStateMap,
    /// Scroll snapshots for TextInputs opted in through
    /// [`crate::build::BuildCtxHandle::mark_text_input_scroll_dependency`].
    pub text_input_scroll: TextInputScrollStateMap,
    pub selectable_text: SelectableTextStateMap,
    pub context_menu: ContextMenuState,
    pub clipboard: String,
    pub caret_visible: HashMap<WidgetId, bool>,
    pub gesture: GestureState,
    pub hero: HeroState,
}

#[derive(Clone, Debug, Default)]
pub struct HeroState {
    // tag -> (Last Known WidgetId, Last Known Rect)
    pub positions: HashMap<String, (WidgetId, fission_layout::LayoutRect)>,
}

#[derive(Clone, Debug, Default)]
pub struct GestureState {
    pub start_point: Option<LayoutPoint>,
    pub last_point: Option<LayoutPoint>,
    /// Monotonic millisecond timestamp for the active primary press.
    pub press_started_at: Option<crate::time::CurrentTime>,
    /// Prevents a completed long press or selectable-text drag from becoming a tap.
    pub long_press_dispatched: bool,
    pub is_panning: bool,
    pub target_node: Option<WidgetId>,
    pub dragging_payload: Option<Vec<u8>>,
    pub pressed_button: Option<crate::event::PointerButton>,
    pub pointer_kind: crate::event::PointerKind,
    /// Modifier bitmask for the active pointer sequence.
    pub modifiers: u8,
    pub scrollbar_drag: Option<crate::scrollbar::ScrollbarDragState>,
    /// Runtime drag state used by widgets to render previews and hovered
    /// drop-target feedback during the current frame.
    pub drag_session: Option<DragSessionState>,
}

/// Payload currently carried by a drag session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragSessionPayload {
    /// Opaque bytes from an in-app drag source.
    Internal(Vec<u8>),
    /// Files supplied by the host platform during an external drag.
    ExternalFiles(Vec<String>),
}

impl DragSessionPayload {
    /// Human-readable payload family used by demos and diagnostics.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Internal(_) => "internal",
            Self::ExternalFiles(_) => "files",
        }
    }
}

/// Runtime-only state for a drag gesture currently in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct DragSessionState {
    /// Semantics node that started the drag, when this is an internal drag.
    pub source_node: Option<WidgetId>,
    /// Stable source identifier, if supplied by the drag source widget.
    pub source_identifier: Option<String>,
    /// Payload carried by the drag.
    pub payload: DragSessionPayload,
    /// Pointer position in layout coordinates.
    pub point: LayoutPoint,
    /// Target currently under the pointer that advertises a drop action.
    pub target_node: Option<WidgetId>,
    /// Stable target identifier, if supplied by the drop target widget.
    pub target_identifier: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ScrollStateMap {
    pub offsets: HashMap<WidgetId, f32>,
}

impl ScrollStateMap {
    pub fn get_offset(&self, id: WidgetId) -> f32 {
        *self.offsets.get(&id).unwrap_or(&0.0)
    }

    pub fn set_offset(&mut self, id: WidgetId, offset: f32) {
        self.offsets.insert(id, offset);
    }

    pub fn retain_active(&mut self, active: &std::collections::HashSet<WidgetId>) {
        self.offsets.retain(|id, _| active.contains(id));
    }
}

/// Scroll position and extents for an opted-in [`crate::ui::TextInput`].
///
/// The snapshot is keyed by the public TextInput ID, not the internal scroll
/// node ID used by layout and rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextInputScrollSnapshot {
    /// Current offset along the TextInput's scroll axis.
    pub offset: f32,
    /// Visible extent along the scroll axis.
    pub viewport_extent: f32,
    /// Full content extent along the scroll axis.
    pub content_extent: f32,
}

/// Runtime scroll observations for TextInputs that have a stable public ID.
#[derive(Clone, Debug, Default)]
pub struct TextInputScrollStateMap {
    snapshots: HashMap<WidgetId, TextInputScrollSnapshot>,
}

impl TextInputScrollStateMap {
    /// Returns the current scroll snapshot for `input_id`, when the input has
    /// been laid out and its scroll position observed.
    pub fn get(&self, input_id: WidgetId) -> Option<&TextInputScrollSnapshot> {
        self.snapshots.get(&input_id)
    }

    pub(crate) fn set(&mut self, input_id: WidgetId, snapshot: TextInputScrollSnapshot) -> bool {
        if self.snapshots.get(&input_id) == Some(&snapshot) {
            return false;
        }
        self.snapshots.insert(input_id, snapshot);
        true
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(WidgetId) -> bool) -> bool {
        let previous_len = self.snapshots.len();
        self.snapshots.retain(|input_id, _| keep(*input_id));
        previous_len != self.snapshots.len()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContextMenuState {
    pub owner: Option<WidgetId>,
    pub anchor: Option<LayoutPoint>,
}

impl ContextMenuState {
    pub fn open(&mut self, owner: WidgetId, anchor: LayoutPoint) {
        self.owner = Some(owner);
        self.anchor = Some(anchor);
    }

    pub fn close(&mut self) {
        self.owner = None;
        self.anchor = None;
    }
}

#[derive(Clone, Debug, Default)]
pub struct SelectableTextStateMap {
    pub states: HashMap<WidgetId, SelectableTextState>,
    pub(crate) regions: HashMap<WidgetId, SelectionRegionState>,
}

impl SelectableTextStateMap {
    pub fn get(&self, id: WidgetId) -> Option<&SelectableTextState> {
        self.states.get(&id)
    }

    pub fn get_mut_or_default(&mut self, id: WidgetId) -> &mut SelectableTextState {
        self.states.entry(id).or_default()
    }

    pub fn selection_range(&self, id: WidgetId) -> Option<(usize, usize)> {
        self.states
            .get(&id)
            .and_then(SelectableTextState::selection_range)
    }

    pub fn region_selection(&self, id: WidgetId) -> Option<crate::selection::TextRegionSelection> {
        self.regions.get(&id).and_then(|state| state.selection)
    }

    pub(crate) fn region(&self, id: WidgetId) -> Option<&SelectionRegionState> {
        self.regions.get(&id)
    }

    pub(crate) fn region_mut_or_default(&mut self, id: WidgetId) -> &mut SelectionRegionState {
        self.regions.entry(id).or_default()
    }

    pub(crate) fn clear_region(
        &mut self,
        id: WidgetId,
        document: &crate::selection::RegionDocument,
    ) {
        for member in &document.members {
            self.states.remove(&member.node_id);
        }
        if let Some(state) = self.regions.get_mut(&id) {
            *state = SelectionRegionState::default();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SelectionGranularity {
    #[default]
    Character,
    Word,
    Paragraph,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SelectionRegionState {
    pub selection: Option<crate::selection::TextRegionSelection>,
    pub selecting: bool,
    pub granularity: SelectionGranularity,
    pub pointer_down_at: Option<crate::time::CurrentTime>,
    pub pointer_down_point: Option<LayoutPoint>,
    pub pointer_kind: crate::event::PointerKind,
    pub last_click_at: Option<crate::time::CurrentTime>,
    pub last_click_point: Option<LayoutPoint>,
    pub click_count: u8,
    pub drag_started: bool,
    pub caret_handle: Option<LayoutPoint>,
    pub selection_start_handle: Option<LayoutPoint>,
    pub selection_end_handle: Option<LayoutPoint>,
    pub active_handle: Option<TextSelectionHandleKind>,
    pub magnifier_visible: bool,
    pub magnifier_anchor: Option<LayoutPoint>,
}

#[derive(Clone, Debug, Default)]
pub struct SelectableTextState {
    pub anchor: usize,
    pub caret: usize,
    pub selecting: bool,
}

impl SelectableTextState {
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        if self.anchor == self.caret {
            None
        } else {
            Some((self.anchor, self.caret))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TextEditStateMap {
    pub states: HashMap<WidgetId, TextEditState>,
    pub restoration: HashMap<String, TextRestorationSnapshot>,
}

#[derive(Clone, Debug)]
pub struct TextEditState {
    pub buffer: TextBuffer,
    pub caret: usize,  // byte index into value
    pub anchor: usize, // selection anchor; if equal to caret then no selection
    pub history: TextEditHistory,
    pub preedit: Option<TextPreeditState>,
    /// Composing range when a platform adapter synchronizes a complete value
    /// whose composing text is already present in `buffer`.
    pub platform_composing: Option<crate::TextRange>,
    pub composition_base: Option<crate::TextEditingValue>,
    pub pending_model_sync: bool, // True when edits are newer than the currently lowered semantics value
    /// Last semantic model value observed for this input.
    ///
    /// While a local edit is pending, this lets the input distinguish "the app
    /// has not observed the edit yet" from "the app observed it and produced a
    /// transformed value".
    pub last_model_text: String,
    /// Last cursor position that was dispatched as a CursorChanged action.
    /// Used to deduplicate dispatches and prevent unnecessary model updates
    /// that could cause extra rebuild cycles.
    pub last_dispatched_cursor: Option<(usize, usize)>,
    pub affordances: TextInputAffordanceState,
}

impl Default for TextEditState {
    fn default() -> Self {
        Self {
            buffer: TextBuffer::new(),
            caret: 0,
            anchor: 0,
            history: TextEditHistory::default(),
            preedit: None,
            platform_composing: None,
            composition_base: None,
            pending_model_sync: false,
            last_model_text: String::new(),
            last_dispatched_cursor: None,
            affordances: TextInputAffordanceState::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextSelectionHandleKind {
    #[default]
    Caret,
    Start,
    End,
}

#[derive(Clone, Debug, Default)]
pub struct TextInputAffordanceState {
    /// Whether selection handles are shown. Handles belong to touch and stylus input; a mouse or
    /// keyboard selection shows only the highlight.
    pub touch_handles: bool,
    pub toolbar_visible: bool,
    pub toolbar_anchor: Option<LayoutPoint>,
    pub caret_handle: Option<LayoutPoint>,
    pub selection_start_handle: Option<LayoutPoint>,
    pub selection_end_handle: Option<LayoutPoint>,
    pub active_handle: Option<TextSelectionHandleKind>,
    pub magnifier_visible: bool,
    pub magnifier_anchor: Option<LayoutPoint>,
}

#[derive(Clone, Debug)]
pub struct TextPreeditState {
    pub text: String,
    pub range: (usize, usize),
    pub cursor: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct TextHistoryEntry {
    pub transaction: EditTransaction,
    pub before_caret: usize,
    pub before_anchor: usize,
    pub after_caret: usize,
    pub after_anchor: usize,
}

#[derive(Clone, Debug)]
pub struct TextRestorationSnapshot {
    pub value: String,
    pub caret: usize,
    pub anchor: usize,
}

#[derive(Clone, Debug)]
pub struct TextEditHistory {
    pub undo_stack: Vec<TextHistoryEntry>,
    pub redo_stack: Vec<TextHistoryEntry>,
    pub capacity: usize, // Max undo steps
}

impl Default for TextEditHistory {
    fn default() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            capacity: 100,
        }
    }
}

impl TextEditHistory {
    pub fn record(&mut self, entry: TextHistoryEntry) {
        self.undo_stack.push(entry);
        if self.undo_stack.len() > self.capacity {
            let overflow = self.undo_stack.len() - self.capacity;
            self.undo_stack.drain(0..overflow);
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, buffer: &mut TextBuffer) -> Option<(usize, usize)> {
        let entry = self.undo_stack.pop()?;
        apply_transaction(buffer, &entry.transaction.inverse());
        let caret = entry.before_caret;
        let anchor = entry.before_anchor;
        self.redo_stack.push(entry);
        Some((caret, anchor))
    }

    pub fn redo(&mut self, buffer: &mut TextBuffer) -> Option<(usize, usize)> {
        let entry = self.redo_stack.pop()?;
        apply_transaction(buffer, &entry.transaction);
        let caret = entry.after_caret;
        let anchor = entry.after_anchor;
        self.undo_stack.push(entry);
        Some((caret, anchor))
    }
}

fn apply_transaction(buffer: &mut TextBuffer, transaction: &EditTransaction) {
    for edit in &transaction.edits {
        buffer.replace(edit.range.clone(), &edit.new_text);
    }
}

impl TextEditStateMap {
    pub fn get_mut_or_default(&mut self, id: WidgetId) -> &mut TextEditState {
        self.states.entry(id).or_default()
    }
    pub fn get(&self, id: WidgetId) -> Option<&TextEditState> {
        self.states.get(&id)
    }
    pub fn sync_from_runtime(
        &mut self,
        id: WidgetId,
        semantic_value: &str,
        restoration_id: Option<&str>,
        undo_capacity: Option<usize>,
        masked: bool,
    ) {
        let restoration_snapshot = (!masked)
            .then_some(restoration_id)
            .flatten()
            .and_then(|rid| {
                if semantic_value.is_empty() {
                    self.restoration.get(rid).cloned()
                } else {
                    None
                }
            });
        let st = self.states.entry(id).or_default();
        st.sync_from_model(semantic_value);
        if semantic_value.is_empty() && st.buffer.len_bytes() == 0 {
            if let Some(snapshot) = restoration_snapshot.as_ref() {
                st.restore_snapshot(snapshot);
            }
        }
        if let Some(capacity) = undo_capacity {
            st.set_history_capacity(capacity);
        }
        if masked {
            if let Some(rid) = restoration_id {
                self.restoration.remove(rid);
            }
        } else if let Some(rid) = restoration_id {
            self.restoration.insert(rid.to_string(), st.snapshot());
        }
    }

    /// Synchronizes a complete custom text value, including selection and
    /// platform composition state, without creating an edit-history entry.
    pub fn sync_from_editing_value(&mut self, id: WidgetId, value: &crate::TextEditingValue) {
        let state = self.states.entry(id).or_default();
        if state.buffer.to_string() != value.text {
            state.buffer = TextBuffer::from_str(&value.text);
            state.history = TextEditHistory::default();
            state.composition_base = None;
        }
        state.anchor = crate::TextPosition::floor(&value.text, value.selection.base.utf8_offset())
            .utf8_offset();
        state.caret = crate::TextPosition::floor(&value.text, value.selection.extent.utf8_offset())
            .utf8_offset();
        state.preedit = None;
        state.platform_composing = value.composing;
        state.pending_model_sync = false;
        state.last_model_text = value.text.clone();
        if value.composing.is_none() {
            state.composition_base = None;
        }
    }

    /// Synchronizes an app-controlled selection after the text input's newly
    /// lowered semantic value has been accepted. The document remains owned by
    /// the text input model; this updates the retained editing session so the
    /// next keyboard or IME event starts from the same selection as the paint
    /// tree.
    pub(crate) fn sync_controlled_selection(
        &mut self,
        id: WidgetId,
        semantic_value: &str,
        anchor: usize,
        caret: usize,
    ) -> bool {
        let state = self.states.entry(id).or_default();
        let previous_selection = (state.anchor, state.caret);
        state.sync_from_model(semantic_value);
        state.anchor = crate::TextPosition::floor(semantic_value, anchor).utf8_offset();
        state.caret = crate::TextPosition::floor(semantic_value, caret).utf8_offset();
        previous_selection != (state.anchor, state.caret)
    }

    pub fn persist_restoration(
        &mut self,
        id: WidgetId,
        restoration_id: Option<&str>,
        masked: bool,
    ) {
        let Some(rid) = restoration_id else {
            return;
        };
        if masked {
            self.restoration.remove(rid);
            return;
        }
        if let Some(st) = self.states.get(&id) {
            self.restoration.insert(rid.to_string(), st.snapshot());
        }
    }
    pub fn set_caret(&mut self, id: WidgetId, caret: usize, anchor: Option<usize>) {
        let st = self.states.entry(id).or_default();
        st.caret = caret;
        st.anchor = anchor.unwrap_or(caret);
        st.pending_model_sync = false;
    }
}

impl TextEditState {
    /// Returns the complete authoritative value for this editing session.
    pub fn editing_value(&self) -> crate::TextEditingValue {
        let (text, legacy_preedit_range) = self.display_text();
        let (anchor, caret) = self
            .preedit
            .as_ref()
            .map_or((self.anchor, self.caret), |preedit| {
                let start = preedit.range.0.min(self.buffer.len_bytes());
                preedit.cursor.map_or(
                    (start + preedit.text.len(), start + preedit.text.len()),
                    |(anchor, caret)| (start + anchor, start + caret),
                )
            });
        let selection =
            crate::TextSelection::new(&text, anchor, caret, crate::TextAffinity::Downstream)
                .unwrap_or_else(|_| {
                    crate::TextSelection::collapsed(crate::TextPosition::at_end(&text))
                });
        let composing = self.platform_composing.or_else(|| {
            legacy_preedit_range
                .and_then(|(start, end)| crate::TextRange::new(&text, start, end).ok())
        });
        crate::TextEditingValue {
            text,
            selection,
            composing,
        }
    }

    /// Atomically commits a complete value while recording one undo entry.
    pub fn apply_editing_value(&mut self, value: crate::TextEditingValue) -> String {
        if value.composing.is_none() {
            if let Some(base) = self.composition_base.take() {
                self.buffer = TextBuffer::from_str(&base.text);
                self.caret = base.selection.extent.utf8_offset();
                self.anchor = base.selection.base.utf8_offset();
                self.platform_composing = None;
            }
        }
        let old_len = self.buffer.len_bytes();
        let caret = value.selection.extent.utf8_offset();
        let anchor = value.selection.base.utf8_offset();
        let composing = value.composing;
        let text = self.apply_edit(0..old_len, &value.text, caret, anchor);
        self.platform_composing = composing;
        text
    }

    /// Synchronizes an in-progress platform composition without creating an
    /// undo entry; the eventual composition commit is the atomic history step.
    pub fn sync_composing_value(&mut self, value: crate::TextEditingValue) {
        if self.composition_base.is_none() {
            self.composition_base = Some(self.editing_value());
        }
        self.buffer = TextBuffer::from_str(&value.text);
        self.caret = value.selection.extent.utf8_offset();
        self.anchor = value.selection.base.utf8_offset();
        self.preedit = None;
        self.platform_composing = value.composing;
        self.pending_model_sync = true;
    }

    pub fn snapshot(&self) -> TextRestorationSnapshot {
        TextRestorationSnapshot {
            value: self.buffer.to_string(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    pub fn restore_snapshot(&mut self, snapshot: &TextRestorationSnapshot) {
        self.buffer = TextBuffer::from_str(&snapshot.value);
        self.caret = snapshot.caret.min(snapshot.value.len());
        self.anchor = snapshot.anchor.min(snapshot.value.len());
        self.preedit = None;
        self.platform_composing = None;
        self.composition_base = None;
        self.pending_model_sync = false;
        self.last_model_text = snapshot.value.clone();
        self.last_dispatched_cursor = None;
        self.history = TextEditHistory::default();
    }

    pub fn set_history_capacity(&mut self, capacity: usize) {
        let capacity = capacity.max(1);
        self.history.capacity = capacity;
        if self.history.undo_stack.len() > capacity {
            let overflow = self.history.undo_stack.len() - capacity;
            self.history.undo_stack.drain(0..overflow);
        }
        if self.history.redo_stack.len() > capacity {
            let overflow = self.history.redo_stack.len() - capacity;
            self.history.redo_stack.drain(0..overflow);
        }
    }

    pub fn committed_text(&self) -> String {
        self.buffer.to_string()
    }

    pub fn sync_from_model(&mut self, semantic_value: &str) {
        let buffer_text = self.buffer.to_string();
        if self.pending_model_sync {
            if buffer_text == semantic_value {
                self.pending_model_sync = false;
                self.last_model_text = semantic_value.to_string();
                return;
            }
            if semantic_value == self.last_model_text {
                return;
            }

            let selection_was_collapsed = self.caret == self.anchor;
            self.buffer = TextBuffer::from_str(semantic_value);
            if selection_was_collapsed {
                self.caret = semantic_value.len();
                self.anchor = semantic_value.len();
            } else {
                self.caret = self.caret.min(semantic_value.len());
                self.anchor = self.anchor.min(semantic_value.len());
            }
            self.preedit = None;
            self.platform_composing = None;
            self.composition_base = None;
            self.history = TextEditHistory::default();
            self.pending_model_sync = false;
            self.last_model_text = semantic_value.to_string();
            return;
        }

        if buffer_text != semantic_value {
            self.buffer = TextBuffer::from_str(semantic_value);
            self.caret = self.caret.min(semantic_value.len());
            self.anchor = self.anchor.min(semantic_value.len());
            self.preedit = None;
            self.platform_composing = None;
            self.composition_base = None;
            self.history = TextEditHistory::default();
        }
        self.last_model_text = semantic_value.to_string();
    }

    pub fn selection_range(&self) -> (usize, usize) {
        if self.caret <= self.anchor {
            (self.caret, self.anchor)
        } else {
            (self.anchor, self.caret)
        }
    }

    pub fn clear_preedit(&mut self) {
        if let Some(base) = self.composition_base.take() {
            self.buffer = TextBuffer::from_str(&base.text);
            self.caret = base.selection.extent.utf8_offset();
            self.anchor = base.selection.base.utf8_offset();
        }
        self.preedit = None;
        self.platform_composing = None;
    }

    pub fn set_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) {
        self.platform_composing = None;
        self.composition_base = None;
        if text.is_empty() {
            self.preedit = None;
            return;
        }
        let cursor = normalize_preedit_cursor(&text, cursor);

        if let Some(preedit) = &mut self.preedit {
            preedit.text = text;
            preedit.cursor = cursor;
            return;
        }

        self.preedit = Some(TextPreeditState {
            text,
            range: self.selection_range(),
            cursor,
        });
    }

    pub fn display_text(&self) -> (String, Option<(usize, usize)>) {
        let committed = self.buffer.to_string();
        let Some(preedit) = &self.preedit else {
            return (committed, None);
        };

        let start = preedit.range.0.min(committed.len());
        let end = preedit.range.1.min(committed.len());

        let mut display = String::with_capacity(
            committed.len() - (end.saturating_sub(start)) + preedit.text.len(),
        );
        display.push_str(&committed[..start]);
        display.push_str(&preedit.text);
        display.push_str(&committed[end..]);
        (display, Some((start, start + preedit.text.len())))
    }

    pub fn display_preedit_cursor_range(&self) -> Option<(usize, usize)> {
        let preedit = self.preedit.as_ref()?;
        let cursor = preedit.cursor?;
        let start = preedit.range.0.min(self.buffer.len_bytes());
        Some((start + cursor.0, start + cursor.1))
    }

    pub fn apply_edit(
        &mut self,
        range: std::ops::Range<usize>,
        new_text: &str,
        next_caret: usize,
        next_anchor: usize,
    ) -> String {
        let buffer_len = self.buffer.len_bytes();
        let start = range.start.min(buffer_len);
        let end = range.end.min(buffer_len).max(start);
        let range = start..end;
        let old_text = self.buffer.slice(range.clone()).to_string();
        let mut txn = EditTransaction::new();
        txn.push(TextEdit::new(range, new_text, old_text));
        apply_transaction(&mut self.buffer, &txn);
        self.history.record(TextHistoryEntry {
            transaction: txn,
            before_caret: self.caret,
            before_anchor: self.anchor,
            after_caret: next_caret,
            after_anchor: next_anchor,
        });
        self.caret = next_caret;
        self.anchor = next_anchor;
        self.preedit = None;
        self.platform_composing = None;
        self.composition_base = None;
        self.pending_model_sync = true;
        self.buffer.to_string()
    }

    pub fn undo(&mut self) -> Option<(String, usize, usize)> {
        let (caret, anchor) = self.history.undo(&mut self.buffer)?;
        self.caret = caret;
        self.anchor = anchor;
        self.preedit = None;
        self.platform_composing = None;
        self.composition_base = None;
        self.pending_model_sync = true;
        Some((self.buffer.to_string(), caret, anchor))
    }

    pub fn redo(&mut self) -> Option<(String, usize, usize)> {
        let (caret, anchor) = self.history.redo(&mut self.buffer)?;
        self.caret = caret;
        self.anchor = anchor;
        self.preedit = None;
        self.platform_composing = None;
        self.composition_base = None;
        self.platform_composing = None;
        self.pending_model_sync = true;
        Some((self.buffer.to_string(), caret, anchor))
    }
}

fn normalize_preedit_cursor(text: &str, cursor: Option<(usize, usize)>) -> Option<(usize, usize)> {
    let (mut start, mut end) = cursor?;
    start = start.min(text.len());
    end = end.min(text.len());
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    start = floor_char_boundary(text, start);
    end = floor_char_boundary(text, end);
    Some((start, end))
}

fn floor_char_boundary(text: &str, mut idx: usize) -> usize {
    idx = idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

#[derive(Clone, Debug, Default)]
pub struct InteractionStateMap {
    pub hovered: HashMap<WidgetId, bool>,
    pub hover_path: Vec<WidgetId>,
    pub hover_rich_text_annotation: Option<HoveredRichTextAnnotation>,
    /// Last mouse or stylus position over the window, used to refresh hover after the tree or
    /// layout changes beneath a stationary pointer.
    pub pointer_position: Option<LayoutPoint>,
    /// Last text-input pointer position reported to a `HoverMove` action.
    /// Repeated motion events inside the same character do not need to rebuild
    /// the editor UI or re-run the text hit test.
    pub text_pointer_hover: Option<(WidgetId, usize)>,
    pub pressed: HashMap<WidgetId, bool>,
    pub focused: Option<WidgetId>,
    /// Whether focus should be drawn: true after keyboard focus movement, false after pointer
    /// focus, and unchanged by programmatic focus.
    pub focus_visible: bool,
    active_descendants: HashMap<WidgetId, WidgetId>,
    pub cursor: MouseCursor,
    pub last_down_point: Option<LayoutPoint>,
    /// Pointer that started the active gesture, even if its painted hit is replaced.
    pub(crate) gesture_pointer: Option<crate::event::PointerId>,
    /// Stable semantic drag owner and original pan route, independent of tap capture.
    pub(crate) gesture_drag_owner: Option<WidgetId>,
    pub(crate) gesture_pan_anchor: Option<WidgetId>,
    /// Original node and group geometry for a canvas drag, independent of repaint frequency.
    pub(crate) canvas_drag_origin: Option<Box<(WidgetId, fission_ir::CanvasTarget)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoveredRichTextAnnotation {
    pub node_id: WidgetId,
    pub annotation: RichTextAnnotation,
}

impl InteractionStateMap {
    pub fn is_hovered(&self, id: WidgetId) -> bool {
        self.hovered.get(&id).copied().unwrap_or(false)
    }
    pub fn is_pressed(&self, id: WidgetId) -> bool {
        self.pressed.get(&id).copied().unwrap_or(false)
    }
    pub fn is_focused(&self, id: WidgetId) -> bool {
        self.focused == Some(id) || self.active_descendants.values().any(|target| *target == id)
    }

    /// Whether `id` is focused and its focus should be drawn, as it is after keyboard
    /// navigation but not after a click.
    pub fn is_focus_visible(&self, id: WidgetId) -> bool {
        self.focus_visible && self.is_focused(id)
    }

    /// Returns the runtime-owned active descendant for a composite controller.
    ///
    /// Editable composites keep platform focus on their text controller while
    /// projecting the currently keyboard-active option through semantics.
    pub fn active_descendant(&self, owner: WidgetId) -> Option<WidgetId> {
        self.active_descendants.get(&owner).copied()
    }

    pub fn hovered_path(&self) -> &[WidgetId] {
        &self.hover_path
    }

    pub fn hovered_rich_text_annotation(&self) -> Option<&HoveredRichTextAnnotation> {
        self.hover_rich_text_annotation.as_ref()
    }

    pub fn cursor(&self) -> MouseCursor {
        self.cursor
    }

    pub fn set_hovered(&mut self, id: WidgetId, value: bool) {
        if value {
            self.hovered.insert(id, true);
        } else {
            self.hovered.remove(&id);
        }
    }

    pub fn set_hover_path(&mut self, path: Vec<WidgetId>) {
        self.hover_path = path;
    }

    pub fn set_hovered_rich_text_annotation(
        &mut self,
        annotation: Option<HoveredRichTextAnnotation>,
    ) {
        self.hover_rich_text_annotation = annotation;
    }

    pub fn set_pressed(&mut self, id: WidgetId, value: bool) {
        if value {
            self.pressed.insert(id, true);
        } else {
            self.pressed.remove(&id);
        }
    }

    pub fn set_focused(&mut self, id: Option<WidgetId>) {
        if self.focused != id {
            self.active_descendants
                .retain(|owner, _| Some(*owner) == id);
        }
        self.focused = id;
    }

    pub(crate) fn set_active_descendant(&mut self, owner: WidgetId, target: Option<WidgetId>) {
        if let Some(target) = target {
            self.active_descendants.insert(owner, target);
        } else {
            self.active_descendants.remove(&owner);
        }
    }

    pub(crate) fn clear_active_descendant(&mut self, owner: WidgetId) {
        self.active_descendants.remove(&owner);
    }

    pub(crate) fn retain_active_descendants(
        &mut self,
        mut predicate: impl FnMut(WidgetId, WidgetId) -> bool,
    ) {
        self.active_descendants
            .retain(|owner, target| predicate(*owner, *target));
    }

    pub fn set_cursor(&mut self, cursor: MouseCursor) {
        self.cursor = cursor;
    }
}

#[derive(Clone, Debug, Default)]
pub struct VideoStateMap {
    pub states: HashMap<WidgetId, VideoState>,
}

#[derive(Clone, Debug, Default)]
pub struct WebState {
    pub url: String,
    pub user_agent: Option<String>,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct WebStateMap {
    pub states: HashMap<WidgetId, WebState>,
}

// Static environment data (Theme, I18n)

impl GlobalState for VideoStateMap {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoState {
    pub status: VideoStatus,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub rate: f32,
    pub volume: f32,
    pub muted: bool,
    pub looped: bool,
    pub asset_source: String,
    pub audio: VideoAudioOptions,
    pub surface_id: Option<u64>,
    pub pending_seek: Option<u64>,
}

impl Default for VideoState {
    fn default() -> Self {
        Self {
            status: VideoStatus::Stopped,
            position_ms: 0,
            duration_ms: None,
            rate: 1.0,
            volume: 1.0,
            muted: false,
            looped: false,
            asset_source: String::new(),
            audio: VideoAudioOptions::default(),
            surface_id: None,
            pending_seek: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum VideoStatus {
    Stopped,
    Playing,
    Paused,
    Buffering,
    Ended,
    Error,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_exposes_a_safe_light_system_theme_default() {
        assert_eq!(Env::default().system_theme_mode, DesignMode::Light);
    }

    #[test]
    fn logical_routes_parse_path_hash_and_query_consistently() {
        let path = RouteLocation::from_route("/projects/42?tab=activity#comments");
        assert_eq!(path.pathname, "/projects/42");
        assert_eq!(path.search.as_deref(), Some("?tab=activity"));
        assert_eq!(path.hash.as_deref(), Some("#comments"));

        let hash = RouteLocation::from_route("#/projects/42?tab=activity");
        assert_eq!(hash.pathname, "/projects/42");
        assert_eq!(hash.search.as_deref(), Some("?tab=activity"));
        assert_eq!(hash.hash, None);
    }

    #[test]
    fn logical_route_does_not_duplicate_a_browser_hash_route() {
        let location = RouteLocation {
            pathname: "/account".into(),
            search: Some("?tab=billing".into()),
            hash: Some("#/account?tab=billing".into()),
            ..RouteLocation::default()
        };

        assert_eq!(location.logical_route(), "/account?tab=billing");
    }

    #[test]
    fn complete_platform_composition_cancels_or_commits_as_one_undo_step() {
        let mut state = TextEditState::default();
        state.sync_from_model("ab");
        let composing_text = "a界b";
        let composing = crate::TextEditingValue::new(
            composing_text,
            crate::TextSelection::collapsed(
                crate::TextPosition::from_utf8(composing_text, 4).unwrap(),
            ),
            Some(crate::TextRange::new(composing_text, 1, 4).unwrap()),
        )
        .unwrap();
        state.sync_composing_value(composing.clone());
        assert_eq!(state.committed_text(), composing_text);
        state.clear_preedit();
        assert_eq!(state.committed_text(), "ab");

        state.sync_composing_value(composing);
        let committed = crate::TextEditingValue::from_text(composing_text);
        state.apply_editing_value(committed);
        assert_eq!(state.committed_text(), composing_text);
        assert_eq!(state.undo().unwrap().0, "ab");
    }
}
