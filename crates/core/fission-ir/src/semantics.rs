//! Accessibility and interaction semantics.
//!
//! The [`Semantics`] struct describes what a node *means* to assistive technology
//! and to the event system. It carries a [`Role`] (button, text input, slider, ...),
//! an optional human-readable label, a set of [`ActionEntry`]s that map input
//! triggers to framework actions, and flags for focus, drag-and-drop, scrollability,
//! and more.
//!
//! Semantics nodes appear in the IR as `Op::Semantics(semantics)`.

use crate::WidgetId;
use serde::{Deserialize, Serialize};

/// A keyboard key, independent of layout and platform.
///
/// This lives in the IR rather than in the runtime because a semantic node can
/// declare that it responds to a key. Without that, only the runtime's built-in
/// contracts could handle keys, and no application or third-party widget could
/// author a keyboard-driven control of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    Space,
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// A printable character.
    Char(char),
    /// A Shift modifier key press, exposed to app-level keyboard handlers.
    ///
    /// This is not a text input and does not declare Shift as a shortcut
    /// modifier; the current modifier bitmask still carries that information.
    /// It is appended to preserve the serialized indices of existing keys.
    Shift,
    /// The Insert key.
    Insert,
    // Append named function keys to keep the serialized indices of older keys.
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
}

impl KeyCode {
    const FUNCTION_KEYS: [Self; 24] = [
        Self::F1,
        Self::F2,
        Self::F3,
        Self::F4,
        Self::F5,
        Self::F6,
        Self::F7,
        Self::F8,
        Self::F9,
        Self::F10,
        Self::F11,
        Self::F12,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
        Self::F17,
        Self::F18,
        Self::F19,
        Self::F20,
        Self::F21,
        Self::F22,
        Self::F23,
        Self::F24,
    ];

    /// Returns the key for a numbered function key (F1 through F24).
    pub fn from_function_number(number: u8) -> Option<Self> {
        Self::FUNCTION_KEYS
            .get(usize::from(number.checked_sub(1)?))
            .cloned()
    }

    /// Returns the number of a function key, or `None` for other keys.
    pub fn function_number(&self) -> Option<u8> {
        Self::FUNCTION_KEYS
            .iter()
            .position(|key| key == self)
            .map(|index| index as u8 + 1)
    }
}

/// Shift modifier bit.
pub const MOD_SHIFT: u8 = 1;
/// Alt/Option modifier bit.
pub const MOD_ALT: u8 = 2;
/// Control modifier bit.
pub const MOD_CTRL: u8 = 4;
/// Super/Meta/Command modifier bit.
pub const MOD_SUPER: u8 = 8;

/// A key plus the modifiers that must be held with it.
///
/// `modifiers` is an exact match, so a binding for Enter does not fire for
/// Ctrl+Enter. Use [`MOD_SHIFT`] and friends to build the mask.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyBinding {
    /// The key that triggers this action.
    pub key: KeyCode,
    /// Exact modifier bitmask required alongside the key.
    pub modifiers: u8,
}

impl KeyBinding {
    /// A binding with no modifiers held.
    pub fn new(key: KeyCode) -> Self {
        Self { key, modifiers: 0 }
    }

    /// A binding requiring an exact modifier mask.
    pub fn with_modifiers(key: KeyCode, modifiers: u8) -> Self {
        Self { key, modifiers }
    }

    /// Whether a key press matches this binding.
    pub fn matches(&self, key: &KeyCode, modifiers: u8) -> bool {
        self.key == *key && self.modifiers == modifiers
    }
}

/// The accessibility role of a node.
///
/// Roles tell screen readers and other assistive technology what kind of control a
/// node represents. Choose the most specific role that applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// A clickable button that triggers an action.
    Button,
    /// A navigational link.
    Link,
    /// An actionable item inside a menu.
    MenuItem,
    /// A read-only text label.
    Text,
    /// An editable text field (single or multi-line).
    TextInput,
    /// A raster or vector image.
    Image,
    /// A toggle that is either checked or unchecked.
    Checkbox,
    /// A one-of-many selectable option in a radio group.
    Radio,
    /// A toggle switch (on/off).
    Switch,
    /// A modal or non-modal dialog overlay.
    Dialog,
    /// A continuous range input (e.g., volume control).
    Slider,
    /// A generic form input that does not fit the other roles.
    Input,
    /// A scrollable list container.
    List,
    /// An individual item inside a [`List`](Role::List).
    ListItem,
    /// A node with no specific semantic role. The default.
    Generic,
    /// A container of commands or choices presented as a menu.
    Menu,
    /// A container whose children are selectable options.
    ListBox,
    /// A selectable item inside a [`ListBox`](Role::ListBox).
    Option,
    /// An editable or read-only input that controls a popup list of options.
    ComboBox,
    /// A container whose children are tabs.
    TabList,
    /// A tab that selects one associated panel.
    Tab,
    /// The content panel associated with a tab.
    TabPanel,
    /// An important message announced when it appears or changes.
    Alert,
    /// A semantically related group of controls or content.
    Group,
    /// A visual or structural separator between adjacent groups or items.
    Separator,
    /// A hierarchical list of expandable items.
    Tree,
    /// One item in a [`Tree`](Role::Tree), which may own child items.
    TreeItem,
    /// A grouped set of controls sharing one tab stop, such as a formatting bar.
    Toolbar,
    /// A set of radios where exactly one is selected at a time.
    RadioGroup,
    /// A grid of data arranged in rows and columns.
    Table,
    /// One row of a [`Table`](Role::Table).
    TableRow,
    /// One data cell inside a [`TableRow`](Role::TableRow).
    TableCell,
    /// A header cell naming a column.
    ColumnHeader,
    /// A determinate or indeterminate measure of progress.
    ProgressBar,
    /// Supplementary text describing the control it is attached to.
    Tooltip,
    /// A region whose updates are announced without taking focus.
    Status,
    /// A numeric field adjusted by stepping controls.
    SpinButton,
    /// A playable video surface.
    ///
    /// Distinct from [`Image`](Self::Image) because assistive technology
    /// announces time-based media differently and offers transport controls
    /// for it.
    Video,
    /// A header cell naming a row.
    RowHeader,
}

/// The kind of popup controlled by a semantic node.
///
/// This is kept separate from [`Role`] because the controlling node and the
/// popup are distinct semantic nodes. For example, a button can control a
/// menu, while a combobox can control a list box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PopupKind {
    /// A menu of commands or choices.
    Menu,
    /// A list of selectable options.
    ListBox,
    /// A hierarchical tree popup.
    Tree,
    /// A grid popup.
    Grid,
    /// A dialog popup.
    Dialog,
}

/// The semantic orientation of a composite widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SemanticOrientation {
    /// Items are arranged and navigated horizontally.
    Horizontal,
    /// Items are arranged and navigated vertically.
    Vertical,
}

/// Identifies the current item within a set of related items.
///
/// HTML renderers expose this state through `aria-current`. Use `selected` for
/// actual selectable controls such as tabs and options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CurrentItem {
    /// The current item without a more specific category.
    True,
    /// Explicitly marks this item as not current.
    False,
    /// The current page in a set of pages.
    Page,
    /// The current step in a process.
    Step,
    /// The current location in a context.
    Location,
    /// The current date in a calendar.
    Date,
    /// The current time in a schedule.
    Time,
}

impl CurrentItem {
    /// Returns the `aria-current` value represented by this state.
    pub const fn as_aria_value(self) -> &'static str {
        match self {
            Self::True => "true",
            Self::False => "false",
            Self::Page => "page",
            Self::Step => "step",
            Self::Location => "location",
            Self::Date => "date",
            Self::Time => "time",
        }
    }
}

/// Where a hyperlink should open its destination.
///
/// Shells map the standard variants to the host's native navigation model. HTML
/// renderers use the corresponding `_self`, `_blank`, `_parent`, and `_top`
/// targets, while [`Named`](Self::Named) preserves an application-provided
/// browsing-context name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LinkTarget {
    /// Reuse the active browsing context or native application window.
    #[default]
    Current,
    /// Open a new browser tab/window or the closest native equivalent.
    NewWindow,
    /// Navigate the parent browsing context.
    Parent,
    /// Navigate the top-level browsing context.
    Top,
    /// Navigate a named browsing context.
    Named(String),
}

impl LinkTarget {
    /// Returns the HTML `target` value represented by this target.
    pub fn as_html_target(&self) -> &str {
        match self {
            Self::Current => "_self",
            Self::NewWindow => "_blank",
            Self::Parent => "_parent",
            Self::Top => "_top",
            Self::Named(name) => name,
        }
    }
}

/// Declarative hyperlink metadata understood by every shell.
///
/// This lives on semantic nodes rather than on one concrete `Link` widget so
/// application and third-party widgets can expose genuine navigation without
/// inheriting Fission's visual link treatment.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hyperlink {
    /// Destination URL or logical application route.
    pub href: String,
    /// Browsing context in which the destination opens.
    #[serde(default)]
    pub target: LinkTarget,
    /// Optional HTML relationship tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
    /// Optional download filename; presence requests download behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download: Option<String>,
}

impl Hyperlink {
    pub fn new(href: impl Into<String>) -> Self {
        Self {
            href: href.into(),
            target: LinkTarget::Current,
            rel: None,
            download: None,
        }
    }

    pub fn target(mut self, target: LinkTarget) -> Self {
        self.target = target;
        self
    }

    pub fn rel(mut self, rel: impl Into<String>) -> Self {
        self.rel = Some(rel.into());
        self
    }

    pub fn download(mut self, filename: impl Into<String>) -> Self {
        self.download = Some(filename.into());
        self
    }
}

/// Action requested from an HTML popover invocation target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum PopoverAction {
    /// Toggle the target popover's visibility.
    #[default]
    Toggle,
    /// Show the target popover.
    Show,
    /// Hide the target popover.
    Hide,
}

impl PopoverAction {
    pub fn as_html_action(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Show => "show",
            Self::Hide => "hide",
        }
    }
}

/// Declarative relationship between an invoker and an HTML popover.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PopoverTarget {
    /// DOM id of the popover controlled by this invoker.
    pub id: String,
    /// Visibility operation requested on activation.
    #[serde(default)]
    pub action: PopoverAction,
}

/// How a focusable node responds to pointer focus.
///
/// `FocusPolicy` only changes pointer-driven focus assignment. Keyboard focus,
/// accessibility focus, and semantic activation still work for focusable nodes.
///
/// # Example
///
/// A toolbar button can run its action without taking focus from an editor:
///
/// ```rust
/// use fission_ir::semantics::{FocusPolicy, Role};
/// use fission_ir::Semantics;
///
/// let semantics = Semantics {
///     role: Role::Button,
///     focusable: true,
///     focus_policy: FocusPolicy::PreserveCurrentOnPointer,
///     ..Semantics::default()
/// };
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusPolicy {
    /// Pointer-down focuses this node when it is focusable. This is the normal
    /// behavior for buttons, text inputs, and other controls.
    #[default]
    FocusOnPointer,
    /// Pointer-down keeps the currently focused node focused while still letting
    /// this node receive pointer state and activation actions.
    PreserveCurrentOnPointer,
}

/// What user interaction triggers an action.
///
/// Each [`ActionEntry`] pairs an `ActionTrigger` with an action ID so the event
/// system knows which callback to invoke for a given input gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionTrigger {
    /// Primary activation: tap, click, or Enter key.
    Default,
    /// The user began dragging this node.
    DragStart,
    /// The drag position changed (fires continuously).
    DragUpdate,
    /// The user released the drag.
    DragEnd,
    /// The pointer entered the node's hit area.
    HoverEnter,
    /// The pointer left the node's hit area.
    HoverExit,
    /// A semantic cursor request applied while the pointer hovers this node.
    ///
    /// This is metadata, not a dispatched reducer action.
    HoverCursor,
    /// The node received keyboard focus.
    Focus,
    /// The node lost keyboard focus.
    Blur,
    /// A pointer-down happened outside the active text field.
    TapOutside,
    /// The node's value changed (for example, a slider moved).
    Change,
    /// Reserved legacy numeric text-change trigger.
    ///
    /// Fission 0.11 `TextInput` never emits this trigger and shells must not
    /// interpret it. It remains in place to preserve serialized IR enum
    /// discriminants for the variants that follow it.
    #[deprecated(
        since = "0.11.0",
        note = "TextInput uses TextChanged and carries live edits in ActionInput"
    )]
    NumberChange,
    /// Text editing was explicitly completed by the current input method.
    EditingComplete,
    /// The user submitted a text field.
    Submit,
    /// The caret or selection anchor position changed in a text field.
    CursorChange,
    /// A dragged payload was dropped onto this node.
    Drop,
    /// A drag entered this node's hit area (for drop targets).
    DragEnter,
    /// A drag left this node's hit area (for drop targets).
    DragLeave,
    /// Right-click or secondary mouse button.
    SecondaryClick,
    /// A text field changed.
    ///
    /// The bound action payload remains unchanged. The edited value, widget
    /// identity, caret, and anchor are delivered as runtime action input.
    TextChanged,
    /// An interactive viewport began a pan or zoom gesture.
    ViewportInteractionStart,
    /// An interactive viewport's camera changed during a gesture.
    ViewportInteractionUpdate,
    /// An interactive viewport gesture ended; configured inertia may continue.
    ViewportInteractionEnd,
    /// A text field's validation state was requested or changed.
    Validation,
    /// A dismissible surface was asked to close, normally via Escape.
    Dismiss,
    /// A declared key was pressed while this node held focus.
    ///
    /// The binding travels on the [`ActionEntry`], so a node can declare several
    /// keys with different actions. Unlike [`Default`](Self::Default), which
    /// means "activate", this says nothing about what the key does — that is
    /// the application's to decide.
    Key,
    /// The primary pointer remained pressed for the platform long-press interval.
    LongPress,
    /// An active drag ended without committing, for example after pointer cancellation.
    DragCancel,
    /// Platform-produced text was committed to a focused non-editing control,
    /// or its IME composition changed.
    TextEntry,
    /// The pointer moved within this node's hit area.
    ///
    /// This is continuous input and should be used sparingly. Text inputs use
    /// it to report the text position beneath the pointer for editor-style
    /// symbol hover.
    HoverMove,
}

#[cfg(test)]
mod tests {
    use super::{
        ActionTrigger, CurrentItem, KeyCode, PopupKind, Role, SemanticOrientation, Semantics,
    };
    use crate::WidgetId;

    #[test]
    fn function_keys_round_trip_with_stable_names() {
        for number in 1..=24 {
            let key = KeyCode::from_function_number(number).unwrap();
            let name = format!("\"F{number}\"");
            assert_eq!(key.function_number(), Some(number));
            assert_eq!(serde_json::to_string(&key).unwrap(), name);
            assert_eq!(serde_json::from_str::<KeyCode>(&name).unwrap(), key);
        }
        assert_eq!(KeyCode::from_function_number(0), None);
        assert_eq!(KeyCode::from_function_number(25), None);
        assert_eq!(KeyCode::Char('F').function_number(), None);
    }

    #[test]
    fn text_changed_round_trips_through_ir_serialization() {
        let encoded = serde_json::to_string(&ActionTrigger::TextChanged).unwrap();
        assert_eq!(encoded, "\"TextChanged\"");
        let decoded: ActionTrigger = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, ActionTrigger::TextChanged);
    }

    #[test]
    fn dismiss_round_trips_through_ir_serialization() {
        let encoded = serde_json::to_string(&ActionTrigger::Dismiss).unwrap();
        assert_eq!(encoded, "\"Dismiss\"");
        let decoded: ActionTrigger = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, ActionTrigger::Dismiss);
    }

    #[test]
    #[allow(deprecated)]
    fn existing_action_trigger_discriminants_remain_stable() {
        assert_eq!(ActionTrigger::Change as u8, 10);
        assert_eq!(ActionTrigger::NumberChange as u8, 11);
        assert_eq!(ActionTrigger::EditingComplete as u8, 12);
        assert_eq!(ActionTrigger::SecondaryClick as u8, 18);
        assert_eq!(ActionTrigger::TextChanged as u8, 19);
        assert_eq!(ActionTrigger::ViewportInteractionStart as u8, 20);
        assert_eq!(ActionTrigger::ViewportInteractionUpdate as u8, 21);
        assert_eq!(ActionTrigger::ViewportInteractionEnd as u8, 22);
        assert_eq!(ActionTrigger::Validation as u8, 23);
        assert_eq!(ActionTrigger::Dismiss as u8, 24);
        assert_eq!(ActionTrigger::Key as u8, 25);
        assert_eq!(ActionTrigger::LongPress as u8, 26);
        assert_eq!(ActionTrigger::DragCancel as u8, 27);
        assert_eq!(ActionTrigger::TextEntry as u8, 28);
    }

    #[test]
    fn appended_action_triggers_round_trip_through_ir_serialization() {
        for trigger in [
            ActionTrigger::LongPress,
            ActionTrigger::DragCancel,
            ActionTrigger::TextEntry,
        ] {
            let encoded = serde_json::to_string(&trigger).expect("serialize gesture trigger");
            let decoded: ActionTrigger =
                serde_json::from_str(&encoded).expect("deserialize gesture trigger");
            assert_eq!(decoded, trigger);
        }
    }

    #[test]
    fn new_role_discriminants_are_appended_after_existing_roles() {
        assert_eq!(Role::Generic as u8, 14);
        assert_eq!(Role::Menu as u8, 15);
        assert_eq!(Role::ListBox as u8, 16);
        assert_eq!(Role::Option as u8, 17);
        assert_eq!(Role::ComboBox as u8, 18);
        assert_eq!(Role::TabList as u8, 19);
        assert_eq!(Role::Tab as u8, 20);
        assert_eq!(Role::TabPanel as u8, 21);
        assert_eq!(Role::Alert as u8, 22);
        assert_eq!(Role::Group as u8, 23);
        assert_eq!(Role::Separator as u8, 24);
        assert_eq!(Role::Tree as u8, 25);
        assert_eq!(Role::TreeItem as u8, 26);
        assert_eq!(Role::Toolbar as u8, 27);
        assert_eq!(Role::RadioGroup as u8, 28);
        assert_eq!(Role::Table as u8, 29);
        assert_eq!(Role::TableRow as u8, 30);
        assert_eq!(Role::TableCell as u8, 31);
        assert_eq!(Role::ColumnHeader as u8, 32);
        assert_eq!(Role::ProgressBar as u8, 33);
        assert_eq!(Role::Tooltip as u8, 34);
        assert_eq!(Role::Status as u8, 35);
        assert_eq!(Role::SpinButton as u8, 36);
        assert_eq!(Role::Video as u8, 37);
        assert_eq!(Role::RowHeader as u8, 38);
    }

    #[test]
    fn added_semantic_fields_round_trip() {
        let controls = WidgetId::from_u128(11);
        let label = WidgetId::from_u128(12);
        let description = WidgetId::from_u128(13);
        let active_option = WidgetId::from_u128(14);
        let semantics = Semantics {
            role: Role::ComboBox,
            text_editable: true,
            selected: Some(true),
            current_item: Some(CurrentItem::Page),
            expanded: Some(true),
            has_popup: Some(PopupKind::ListBox),
            orientation: Some(SemanticOrientation::Vertical),
            modal: true,
            controls: vec![controls],
            labelled_by: vec![label],
            described_by: vec![description],
            active_descendant: Some(active_option),
            sequential_focusable: false,
            ..Semantics::default()
        };

        let encoded = serde_json::to_string(&semantics).unwrap();
        let decoded: Semantics = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, semantics);
    }

    #[test]
    fn added_semantic_fields_default_when_deserializing_older_ir() {
        let added_fields = [
            "selected",
            "expanded",
            "has_popup",
            "orientation",
            "modal",
            "controls",
            "labelled_by",
            "described_by",
            "active_descendant",
            "sequential_focusable",
            "text_editable",
        ];
        let mut encoded = serde_json::to_value(Semantics::default()).unwrap();
        let object = encoded.as_object_mut().unwrap();
        for field in added_fields {
            assert!(object.remove(field).is_some(), "missing test field {field}");
        }
        // None is intentionally omitted from serialized scene targets. Supply
        // a real target in its own round-trip tests; an old-IR fixture must not
        // require an omitted optional field to have existed in the first place.
        assert!(!object.contains_key("scene_target"));

        let decoded: Semantics = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.selected, None);
        assert_eq!(decoded.current_item, None);
        assert_eq!(decoded.expanded, None);
        assert_eq!(decoded.has_popup, None);
        assert_eq!(decoded.orientation, None);
        assert!(!decoded.modal);
        assert!(decoded.controls.is_empty());
        assert!(decoded.labelled_by.is_empty());
        assert!(decoded.described_by.is_empty());
        assert_eq!(decoded.active_descendant, None);
        assert!(decoded.sequential_focusable);
        assert!(
            !decoded.is_sequentially_focusable(),
            "the compatibility default must not make an unfocusable legacy node a Tab target"
        );
        assert!(!decoded.text_editable);
        assert_eq!(decoded.scene_target, None);

        let mut legacy_focusable = serde_json::to_value(Semantics {
            focusable: true,
            ..Semantics::default()
        })
        .unwrap();
        legacy_focusable
            .as_object_mut()
            .unwrap()
            .remove("sequential_focusable");
        let legacy_focusable: Semantics = serde_json::from_value(legacy_focusable).unwrap();
        assert!(legacy_focusable.is_sequentially_focusable());
    }

    #[test]
    fn text_editing_capability_is_independent_of_accessibility_role() {
        let editable_combobox = Semantics {
            role: Role::ComboBox,
            text_editable: true,
            ..Semantics::default()
        };
        let noneditable_combobox = Semantics {
            role: Role::ComboBox,
            ..Semantics::default()
        };
        let legacy_text_input = Semantics {
            role: Role::TextInput,
            ..Semantics::default()
        };
        let legacy_generic_input = Semantics {
            role: Role::Input,
            ..Semantics::default()
        };

        assert!(editable_combobox.supports_text_editing());
        assert!(!noneditable_combobox.supports_text_editing());
        assert!(legacy_text_input.supports_text_editing());
        assert!(legacy_generic_input.supports_text_editing());
    }
}

impl Default for ActionTrigger {
    fn default() -> Self {
        ActionTrigger::Default
    }
}

/// Semantic cursor requests that shells map onto platform cursor icons.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MouseCursor {
    #[default]
    Default = 0,
    Pointer = 1,
    Text = 2,
    Crosshair = 3,
    Move = 4,
    NotAllowed = 5,
    Grab = 6,
    Grabbing = 7,
    Wait = 8,
    Help = 9,
    VerticalText = 10,
}

impl MouseCursor {
    pub fn from_repr(value: u128) -> Option<Self> {
        match value {
            0 => Some(Self::Default),
            1 => Some(Self::Pointer),
            2 => Some(Self::Text),
            3 => Some(Self::Crosshair),
            4 => Some(Self::Move),
            5 => Some(Self::NotAllowed),
            6 => Some(Self::Grab),
            7 => Some(Self::Grabbing),
            8 => Some(Self::Wait),
            9 => Some(Self::Help),
            10 => Some(Self::VerticalText),
            _ => None,
        }
    }
}

/// Preferred software keyboard / input modality for a text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextInputType {
    #[default]
    Text,
    Multiline,
    Number,
    EmailAddress,
    Url,
    Phone,
    Name,
}

/// Editable multiline wrapping and submission behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextWrapMode {
    /// Wrap visually without inserting line breaks into submitted text.
    #[default]
    Soft,
    /// Wrap visually and allow HTML textarea targets to submit hard line breaks.
    Hard,
    /// Do not wrap; overflow scrolls horizontally.
    NoWrap,
}

/// Preferred action for the return/submit key on software keyboards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextInputAction {
    #[default]
    Done,
    Go,
    Search,
    Send,
    Next,
    Previous,
    Continue,
    Join,
    Route,
    EmergencyCall,
    Newline,
}

/// Automatic capitalization strategy for inserted text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextCapitalization {
    #[default]
    None,
    Characters,
    Words,
    Sentences,
}

/// Whether the framework should enforce `max_length` during editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MaxLengthEnforcement {
    None,
    Enforced,
    /// Allow the active composing value to exceed the limit and enforce it
    /// once the input method commits.
    #[default]
    AfterComposition,
}

/// Structured formatter primitives applied to inserted text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputFormatter {
    DigitsOnly,
    AsciiOnly,
    InternalLowercase,
    Uppercase,
    TrimWhitespace,
    SingleLine,
}

/// Marks a semantic subtree as one coordinated read-only text selection region.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SelectionRegionSemantics {
    /// Excluded regions prevent an ancestor region from selecting this subtree.
    pub excluded: bool,
    /// Text inserted between selectable descendants when copying or exposing
    /// the region as one accessibility value.
    pub separator: String,
}

/// Declarative validity of an editable field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextFieldValidationState {
    #[default]
    Unvalidated,
    Valid,
    Invalid,
}

/// A single action binding: a trigger, an action ID, and optional payload.
///
/// When the event system detects the input described by `trigger`, it dispatches
/// the action identified by `action_id`. If the action carries data (e.g., drag
/// coordinates), `payload_data` holds the serialized payload.
///
/// # Example
///
/// ```rust
/// use fission_ir::semantics::{ActionEntry, ActionTrigger};
///
/// let entry = ActionEntry {
///     trigger: ActionTrigger::Default,
///     action_id: 42,
///     payload_data: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActionEntry {
    /// Which input gesture triggers this action.
    pub trigger: ActionTrigger,
    /// The raw 128-bit action ID dispatched to the widget's action handler.
    pub action_id: u128,
    /// Optional serialized payload. `None` for actions with no data.
    pub payload_data: Option<Vec<u8>>,
}

/// A key press a node declares it responds to.
///
/// Fission's built-in keyboard contracts cover the keys a role implies — Space
/// and Enter activate, arrows move within a composite, Escape dismisses. They
/// cannot cover a key whose meaning only the application knows. Without a way
/// to declare one, an application that wants `Ctrl+K` to open a command palette
/// has to reach around the framework for raw key events, losing focus scoping
/// and the shell's own key routing along with it.
///
/// A declared binding is scoped to focus: it fires when its node, or a
/// descendant of it, holds focus. That makes the enclosing node the scope, so a
/// dialog can bind a key for its whole subtree without every child knowing.
///
/// # Example
///
/// ```rust
/// use fission_ir::semantics::{ActionEntry, ActionTrigger, KeyAction, KeyBinding};
/// use fission_ir::{KeyCode, MOD_CTRL};
///
/// let palette = KeyAction {
///     binding: KeyBinding::with_modifiers(KeyCode::Char('k'), MOD_CTRL),
///     action: ActionEntry {
///         trigger: ActionTrigger::Key,
///         action_id: 7,
///         payload_data: None,
///     },
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyAction {
    /// The key and exact modifier mask that fire this action.
    pub binding: KeyBinding,
    /// The action dispatched on a match. Its trigger is [`ActionTrigger::Key`].
    pub action: ActionEntry,
}

impl KeyAction {
    /// Binds a key with no modifiers to an action ID.
    pub fn new(key: KeyCode, action_id: u128) -> Self {
        Self::with_modifiers(key, 0, action_id)
    }

    /// Binds a key with an exact modifier mask to an action ID.
    pub fn with_modifiers(key: KeyCode, modifiers: u8, action_id: u128) -> Self {
        Self {
            binding: KeyBinding::with_modifiers(key, modifiers),
            action: ActionEntry {
                trigger: ActionTrigger::Key,
                action_id,
                payload_data: None,
            },
        }
    }

    /// Attaches a serialized payload to the dispatched action.
    pub fn payload(mut self, payload: Vec<u8>) -> Self {
        self.action.payload_data = Some(payload);
        self
    }

    /// Whether a key press matches this binding.
    pub fn matches(&self, key: &KeyCode, modifiers: u8) -> bool {
        self.binding.matches(key, modifiers)
    }
}

/// Canvas-specific semantic target used by the shared gesture controller.
///
/// This keeps stable document identity and geometry in backend-neutral IR while
/// action payloads remain entirely application-defined.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasTarget {
    pub canvas_id: u128,
    pub kind: CanvasTargetKind,
    pub selection_policy: CanvasSelectionPolicy,
    pub snap_spacing: Option<f32>,
    pub snap_threshold: f32,
}

/// Scene-specific semantic target used to attach stable retained-scene
/// identity and coordinate conversion to ordinary Fission actions.
///
/// The runtime always reports viewport-local coordinates. Two-dimensional
/// scenes additionally provide an affine conversion into scene coordinates;
/// three-dimensional scenes use the local point as the input to their public
/// viewport-ray and picking APIs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneTarget {
    pub viewport_id: u128,
    pub scene_id: u64,
    pub presentation_id: u64,
    pub node_id: Option<u64>,
    pub instance: Option<u32>,
    pub dimension: SceneDimension,
    /// Origin of the declared logical scene viewport.
    pub viewport_origin: [f32; 2],
    /// Declared logical viewport extent used to map a resized layout rectangle
    /// back into stable scene coordinates.
    pub viewport_size: [f32; 2],
    /// View-to-scene affine matrix `[a, b, c, d, tx, ty]` for 2D scenes.
    pub view_to_scene: Option<[f32; 6]>,
}

impl std::hash::Hash for SceneTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.viewport_id.hash(state);
        self.scene_id.hash(state);
        self.presentation_id.hash(state);
        self.node_id.hash(state);
        self.instance.hash(state);
        self.dimension.hash(state);
        self.viewport_origin.map(f32::to_bits).hash(state);
        self.viewport_size.map(f32::to_bits).hash(state);
        self.view_to_scene
            .map(|matrix| matrix.map(f32::to_bits))
            .hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SceneDimension {
    Two,
    Three,
}

impl std::hash::Hash for CanvasTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.canvas_id.hash(state);
        self.kind.hash(state);
        self.selection_policy.hash(state);
        self.snap_spacing.map(f32::to_bits).hash(state);
        self.snap_threshold.to_bits().hash(state);
    }
}

/// Declarative selection behavior requested by an infinite canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanvasSelectionPolicy {
    None,
    Single,
    Toggle,
    Marquee,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CanvasTargetKind {
    Node {
        node_id: u128,
        bounds: [f32; 4],
        /// Deterministically ordered nodes moved with the primary node.
        #[serde(default)]
        move_members: Vec<CanvasNodeMoveTarget>,
    },
    ResizeHandle {
        node_id: u128,
        handle: u8,
        bounds: [f32; 4],
    },
    Edge {
        edge_id: u128,
        points: Vec<[f32; 2]>,
        cubic: bool,
        hit_tolerance: f32,
    },
    Marquee,
    Port {
        node_id: u128,
        port_id: u128,
    },
}

impl std::hash::Hash for CanvasTargetKind {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Node {
                node_id,
                bounds,
                move_members,
            } => {
                node_id.hash(state);
                bounds.iter().for_each(|value| value.to_bits().hash(state));
                move_members.hash(state);
            }
            Self::Port { node_id, port_id } => {
                node_id.hash(state);
                port_id.hash(state);
            }
            Self::ResizeHandle {
                node_id,
                handle,
                bounds,
            } => {
                node_id.hash(state);
                handle.hash(state);
                bounds.iter().for_each(|value| value.to_bits().hash(state));
            }
            Self::Edge {
                edge_id,
                points,
                cubic,
                hit_tolerance,
            } => {
                edge_id.hash(state);
                for point in points {
                    point[0].to_bits().hash(state);
                    point[1].to_bits().hash(state);
                }
                cubic.hash(state);
                hit_tolerance.to_bits().hash(state);
            }
            Self::Marquee => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CanvasNodeMoveTarget {
    pub node_id: u128,
    pub bounds: [f32; 4],
}

impl std::hash::Hash for CanvasNodeMoveTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.node_id.hash(state);
        self.bounds
            .iter()
            .for_each(|value| value.to_bits().hash(state));
    }
}

impl ActionEntry {
    /// Creates a non-dispatched cursor request consumed by hover handling.
    pub fn hover_cursor(cursor: MouseCursor) -> Self {
        Self {
            trigger: ActionTrigger::HoverCursor,
            action_id: cursor as u128,
            payload_data: None,
        }
    }

    /// Returns the semantic cursor encoded by this entry, if any.
    pub fn as_hover_cursor(&self) -> Option<MouseCursor> {
        (self.trigger == ActionTrigger::HoverCursor)
            .then(|| MouseCursor::from_repr(self.action_id))
            .flatten()
    }
}

const fn default_sequential_focusable() -> bool {
    true
}

/// One machine-valued option in a server-rendered HTML select control.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FormSelectOption {
    /// User-facing option label after localisation has been resolved.
    pub label: String,
    /// Stable machine value submitted by the surrounding form.
    pub value: String,
    /// Whether the option remains visible but cannot be selected.
    #[serde(default)]
    pub disabled: bool,
}

/// Accessibility and interaction metadata for a node.
///
/// `Semantics` is the IR's way of describing *what a node means* rather than how it
/// looks or where it is positioned. It is consumed by:
///
/// * Assistive technology (screen readers, switch control) via the accessibility tree.
/// * The event/focus system, which uses `focusable`, `actions`, and `disabled` to
///   route input.
/// * The drag-and-drop subsystem, which reads `draggable` and `drag_payload`.
///
/// Most fields default to "inert" values (see [`Default`] impl), so you only need to
/// set the fields that matter for a given widget.
///
/// # Example
///
/// ```rust
/// use fission_ir::Semantics;
/// use fission_ir::semantics::Role;
///
/// let sem = Semantics {
///     role: Role::Button,
///     label: Some("Submit".into()),
///     focusable: true,
///     ..Semantics::default()
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Semantics {
    /// The accessibility role. Defaults to [`Role::Generic`].
    pub role: Role,
    /// A human-readable label for assistive technology (e.g., "Close" for a button).
    pub label: Option<String>,
    /// Stable semantic identifier for tooling and automation.
    pub identifier: Option<String>,
    /// Widget regions that should receive pointer input through this overlay.
    ///
    /// This is used by dismissal surfaces that cover the screen while keeping
    /// selected anchors interactive. It affects hit testing, not accessibility.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pointer_passthrough: Vec<WidgetId>,
    /// The current value as a string (e.g., the text in an input field).
    pub value: Option<String>,
    /// Optional hyperlink destination for this semantic region.
    ///
    /// When no `Default` action is declared, activating the region requests
    /// navigation to this destination. An explicit `Default` action owns
    /// activation instead, while the hyperlink remains available to native and
    /// web semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hyperlink: Option<Hyperlink>,
    /// Optional HTML popover invocation metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popover_target: Option<PopoverTarget>,
    /// The set of actions this node responds to.
    pub actions: ActionSet,
    /// Keys this node declares, dispatched while it or a descendant has focus.
    ///
    /// Checked before the framework's own handling for that key, so a node that
    /// explicitly asks for Enter gets Enter rather than default activation.
    /// Ordinary bindings cannot override Tab traversal. A focused text editor
    /// may explicitly opt in through `TextInput::on_tab`; ancestor bindings
    /// cannot capture Tab for the whole subtree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_actions: Vec<KeyAction>,
    /// Structured InfiniteCanvas target metadata for contextual gesture input.
    #[serde(default)]
    pub canvas_target: Option<CanvasTarget>,
    /// Structured 2D/3D scene target metadata for contextual action input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_target: Option<SceneTarget>,
    /// Optional raw action dispatch scope inherited by descendant actions.
    #[serde(default)]
    pub action_scope_id: Option<u128>,
    /// Whether this node can receive keyboard focus.
    pub focusable: bool,
    /// Native desktop title-bar drag surface. Interactive descendants take precedence.
    #[serde(default)]
    pub window_drag_region: bool,
    /// Whether a focusable, enabled node opts into sequential focus traversal.
    ///
    /// Set this to `false` for controls that receive focus programmatically or
    /// through composite-widget navigation without adding another Tab stop.
    /// This flag is ignored when [`Self::focusable`] is `false` or
    /// [`Self::disabled`] is `true`; use [`Self::is_sequentially_focusable`] when
    /// consuming the effective state.
    #[serde(default = "default_sequential_focusable")]
    pub sequential_focusable: bool,
    /// How pointer-down should affect focus for this node.
    #[serde(default)]
    pub focus_policy: FocusPolicy,
    /// Whether this node owns a text-editing session, independent of its role.
    ///
    /// Composite editable controls can retain roles such as [`Role::ComboBox`]
    /// while opting into the same editing, IME, and selection behavior as a
    /// [`Role::TextInput`]. Current state remains governed by [`Self::disabled`]
    /// and [`Self::read_only`].
    #[serde(default)]
    pub text_editable: bool,
    /// Whether this text input supports multiple lines.
    pub multiline: bool,
    /// Editable multiline wrapping and submission behavior.
    #[serde(default)]
    pub text_wrap_mode: TextWrapMode,
    /// Whether the value should be obscured (password fields).
    pub masked: bool,
    /// An optional input mask that restricts which characters are accepted.
    pub input_mask: Option<InputMask>,
    /// The byte range of IME pre-edit (composition) text, if any.
    pub ime_preedit_range: Option<(usize, usize)>,
    /// The active byte range within [`Semantics::ime_preedit_range`], if the
    /// platform IME exposes a pre-edit cursor or marked sub-range.
    #[serde(default)]
    pub ime_preedit_cursor_range: Option<(usize, usize)>,
    /// Editable or selectable text selection as byte offsets `(anchor, focus)`.
    #[serde(default)]
    pub text_selection: Option<(usize, usize)>,
    /// Whether this read-only text node supports pointer/keyboard selection.
    #[serde(default)]
    pub selectable_text: bool,
    /// Coordinated selection metadata for this semantic subtree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_region: Option<SelectionRegionSemantics>,
    /// Whether this node can open a framework-managed context menu.
    #[serde(default)]
    pub context_menu: bool,
    /// For checkboxes, radios, and switches: `Some(true)` = checked or selected,
    /// `Some(false)` = unchecked or unselected, and `None` = no checked state.
    pub checked: Option<bool>,
    /// Selection state for options, tabs, and other selectable descendants.
    #[serde(default)]
    pub selected: Option<bool>,
    /// Current-item state exposed through `aria-current` by HTML renderers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_item: Option<CurrentItem>,
    /// Expansion state for controls that reveal or control another surface.
    #[serde(default)]
    pub expanded: Option<bool>,
    /// Whether work this node started is still running, such as a button
    /// waiting for its request. Assistive technology announces it as busy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
    /// Kind of popup controlled by this node, when present.
    #[serde(default)]
    pub has_popup: Option<PopupKind>,
    /// Semantic orientation of this composite widget, when applicable.
    #[serde(default)]
    pub orientation: Option<SemanticOrientation>,
    /// Whether this node is a modal surface.
    #[serde(default)]
    pub modal: bool,
    /// Semantic nodes whose content or visibility this node controls.
    #[serde(default)]
    pub controls: Vec<WidgetId>,
    /// Semantic nodes that provide this node's accessible label.
    #[serde(default)]
    pub labelled_by: Vec<WidgetId>,
    /// Semantic nodes that provide this node's accessible description.
    #[serde(default)]
    pub described_by: Vec<WidgetId>,
    /// Active descendant within a composite widget that retains DOM/platform focus.
    #[serde(default)]
    pub active_descendant: Option<WidgetId>,
    /// Whether the node is disabled (grayed out, non-interactive).
    pub disabled: bool,
    /// Whether the node can be focused and selected but not edited.
    pub read_only: bool,
    /// Whether this node should receive focus automatically when mounted.
    pub autofocus: bool,
    /// Whether this node can be dragged.
    pub draggable: bool,
    /// Whether the node scrolls horizontally.
    pub scrollable_x: bool,
    /// Whether the node scrolls vertically.
    pub scrollable_y: bool,
    /// Minimum value for range inputs (sliders).
    pub min_value: Option<f32>,
    /// Maximum value for range inputs (sliders).
    pub max_value: Option<f32>,
    /// Current numeric value for range inputs (sliders).
    pub current_value: Option<f32>,
    /// Positive increment used by discrete numeric controls. `None` means the
    /// control accepts any value within its range.
    #[serde(default)]
    pub step_value: Option<f32>,
    /// When `true`, this node creates a new focus scope (like a dialog or panel).
    pub is_focus_scope: bool,
    /// When `true`, Tab traversal does not leave this subtree.
    pub is_focus_barrier: bool,
    /// Serialized payload attached to a drag operation.
    pub drag_payload: Option<Vec<u8>>,
    /// An identifier for hero/shared-element transitions.
    pub hero_tag: Option<String>,
    /// Explicit tab order index. Lower values receive focus first. `None` means
    /// the node follows document order.
    pub focus_index: Option<i32>,
    /// Preferred keyboard/input modality for text entry.
    pub text_input_type: TextInputType,
    /// Preferred submit/return key action.
    pub text_input_action: TextInputAction,
    /// Automatic capitalization strategy for inserted text.
    pub text_capitalization: TextCapitalization,
    /// Maximum number of user-perceived grapheme clusters allowed in the field.
    pub max_length: Option<usize>,
    /// Whether `max_length` should be enforced during editing.
    pub max_length_enforcement: MaxLengthEnforcement,
    /// Structured input formatters applied to inserted text.
    pub input_formatters: Vec<InputFormatter>,
    /// Name submitted by semantic form targets.
    #[serde(default)]
    pub text_field_name: Option<String>,
    /// Logical form membership for coordinated validation/submission.
    #[serde(default)]
    pub text_form_id: Option<String>,
    /// Explicit value submitted by a successful server-rendered form control.
    ///
    /// Checkable controls without this value retain the HTML default of `on`.
    /// Composite controls such as a retained select use it as the selected
    /// machine value of their native or hidden successful control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_value: Option<String>,
    /// Native choices exposed when a retained select is rendered as an HTML
    /// successful control.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form_select_options: Vec<FormSelectOption>,
    /// Autofill session/group shared by related fields.
    #[serde(default)]
    pub autofill_group: Option<String>,
    /// Whether a non-empty value is required.
    #[serde(default)]
    pub required: bool,
    /// Minimum number of user-perceived graphemes.
    #[serde(default)]
    pub min_length: Option<usize>,
    /// Pattern constraint for targets with pattern-validation support.
    #[serde(default)]
    pub validation_pattern: Option<String>,
    /// Application-authoritative field validity.
    #[serde(default)]
    pub validation_state: TextFieldValidationState,
    /// Accessible validation message, independent of visual decoration.
    #[serde(default)]
    pub validation_message: Option<String>,
    /// Hint to the platform IME whether autocorrect should be enabled.
    pub autocorrect: bool,
    /// Hint to the platform IME whether suggestions should be enabled.
    pub enable_suggestions: bool,
    /// Hint to the platform IME whether spell checking should be enabled.
    pub spell_check: bool,
    /// Hint to the platform IME whether smart dashes should be enabled.
    pub smart_dashes: bool,
    /// Hint to the platform IME whether smart quotes should be enabled.
    pub smart_quotes: bool,
    /// Platform autofill categories associated with this field.
    pub autofill_hints: Vec<String>,
    /// Extra padding to keep around the caret/selection when auto-scrolling `[left, right, top, bottom]`.
    pub scroll_padding: Option<[f32; 4]>,
    /// When true, Tab key inserts spaces instead of moving focus.
    pub capture_tab: bool,
    /// When true, Enter copies leading whitespace from the current line.
    pub auto_indent: bool,
}

impl std::hash::Hash for Semantics {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.role.hash(state);
        self.label.hash(state);
        self.identifier.hash(state);
        self.value.hash(state);
        self.hyperlink.hash(state);
        self.popover_target.hash(state);
        self.actions.hash(state);
        self.canvas_target.hash(state);
        self.scene_target.hash(state);
        self.action_scope_id.hash(state);
        self.focusable.hash(state);
        self.window_drag_region.hash(state);
        self.sequential_focusable.hash(state);
        self.focus_policy.hash(state);
        self.text_editable.hash(state);
        self.multiline.hash(state);
        self.text_wrap_mode.hash(state);
        self.masked.hash(state);
        self.input_mask.hash(state);
        self.ime_preedit_range.hash(state);
        self.ime_preedit_cursor_range.hash(state);
        self.text_selection.hash(state);
        self.selectable_text.hash(state);
        self.selection_region.hash(state);
        self.context_menu.hash(state);
        self.checked.hash(state);
        self.selected.hash(state);
        self.current_item.hash(state);
        self.expanded.hash(state);
        self.has_popup.hash(state);
        self.orientation.hash(state);
        self.modal.hash(state);
        self.controls.hash(state);
        self.labelled_by.hash(state);
        self.described_by.hash(state);
        self.active_descendant.hash(state);
        self.disabled.hash(state);
        self.read_only.hash(state);
        self.autofocus.hash(state);
        self.draggable.hash(state);
        self.scrollable_x.hash(state);
        self.scrollable_y.hash(state);
        self.min_value.map(|f| f.to_bits()).hash(state);
        self.max_value.map(|f| f.to_bits()).hash(state);
        self.current_value.map(|f| f.to_bits()).hash(state);
        self.step_value.map(|f| f.to_bits()).hash(state);
        self.is_focus_scope.hash(state);
        self.is_focus_barrier.hash(state);
        self.drag_payload.hash(state);
        self.hero_tag.hash(state);
        self.focus_index.hash(state);
        self.text_input_type.hash(state);
        self.text_input_action.hash(state);
        self.text_capitalization.hash(state);
        self.max_length.hash(state);
        self.max_length_enforcement.hash(state);
        self.input_formatters.hash(state);
        self.text_field_name.hash(state);
        self.text_form_id.hash(state);
        self.form_value.hash(state);
        self.form_select_options.hash(state);
        self.autofill_group.hash(state);
        self.required.hash(state);
        self.min_length.hash(state);
        self.validation_pattern.hash(state);
        self.validation_state.hash(state);
        self.validation_message.hash(state);
        self.autocorrect.hash(state);
        self.enable_suggestions.hash(state);
        self.spell_check.hash(state);
        self.smart_dashes.hash(state);
        self.smart_quotes.hash(state);
        self.autofill_hints.hash(state);
        self.scroll_padding
            .map(|padding| padding.map(f32::to_bits))
            .hash(state);
        self.capture_tab.hash(state);
        self.auto_indent.hash(state);
    }
}

impl Default for Semantics {
    fn default() -> Self {
        Self {
            role: Role::Generic,
            label: None,
            identifier: None,
            pointer_passthrough: Vec::new(),
            value: None,
            hyperlink: None,
            popover_target: None,
            actions: ActionSet::default(),
            key_actions: Vec::new(),
            canvas_target: None,
            scene_target: None,
            action_scope_id: None,
            focusable: false,
            window_drag_region: false,
            sequential_focusable: true,
            focus_policy: FocusPolicy::FocusOnPointer,
            text_editable: false,
            multiline: false,
            text_wrap_mode: TextWrapMode::Soft,
            masked: false,
            input_mask: None,
            ime_preedit_range: None,
            ime_preedit_cursor_range: None,
            text_selection: None,
            selectable_text: false,
            selection_region: None,
            context_menu: false,
            checked: None,
            selected: None,
            current_item: None,
            expanded: None,
            busy: false,
            has_popup: None,
            orientation: None,
            modal: false,
            controls: Vec::new(),
            labelled_by: Vec::new(),
            described_by: Vec::new(),
            active_descendant: None,
            disabled: false,
            read_only: false,
            autofocus: false,
            draggable: false,
            scrollable_x: false,
            scrollable_y: false,
            min_value: None,
            max_value: None,
            current_value: None,
            step_value: None,
            is_focus_scope: false,
            is_focus_barrier: false,
            drag_payload: None,
            hero_tag: None,
            focus_index: None,
            text_input_type: TextInputType::Text,
            text_input_action: TextInputAction::Done,
            text_capitalization: TextCapitalization::None,
            max_length: None,
            max_length_enforcement: MaxLengthEnforcement::AfterComposition,
            input_formatters: Vec::new(),
            text_field_name: None,
            text_form_id: None,
            form_value: None,
            form_select_options: Vec::new(),
            autofill_group: None,
            required: false,
            min_length: None,
            validation_pattern: None,
            validation_state: TextFieldValidationState::Unvalidated,
            validation_message: None,
            autocorrect: true,
            enable_suggestions: true,
            spell_check: true,
            smart_dashes: true,
            smart_quotes: true,
            autofill_hints: Vec::new(),
            scroll_padding: None,
            capture_tab: false,
            auto_indent: false,
        }
    }
}

impl Semantics {
    /// Returns whether this node is an enabled sequential-focus target.
    ///
    /// `sequential_focusable` defaults to `true` when reading version-1 IR so
    /// legacy focusable controls retain their historical Tab behavior. Keeping
    /// the focusability and participation checks here prevents that compatibility
    /// default from turning non-focusable or disabled nodes into Tab targets.
    pub const fn is_sequentially_focusable(&self) -> bool {
        self.focusable && self.sequential_focusable && !self.disabled
    }

    /// Returns whether this semantic node participates in text editing.
    ///
    /// The role checks preserve serialized IR and manually authored semantics
    /// from before `text_editable` was introduced. New composite controls should
    /// set `text_editable` explicitly instead of relying on their role.
    pub const fn supports_text_editing(&self) -> bool {
        self.text_editable || matches!(self.role, Role::TextInput | Role::Input)
    }
}

/// A collection of [`ActionEntry`]s attached to a semantics node.
///
/// `ActionSet` is a simple wrapper around a `Vec<ActionEntry>`. It exists as a
/// named type so that serialization and hashing are straightforward.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ActionSet {
    /// The action entries. Order does not matter for dispatch; the event system
    /// matches on [`ActionTrigger`].
    pub entries: Vec<ActionEntry>,
}

/// Restricts which characters a text input accepts.
///
/// Apply an `InputMask` to a [`Semantics`] node to filter keystrokes before they
/// reach the text editing logic.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputMask {
    /// Accept only ASCII digits (`0`-`9`).
    Numeric,
    /// Accept only ASCII letters and digits (`a`-`z`, `A`-`Z`, `0`-`9`).
    Alphanumeric,
}

impl InputMask {
    /// Returns `true` if `ch` is accepted by this mask.
    ///
    /// # Example
    ///
    /// ```rust
    /// use fission_ir::semantics::InputMask;
    /// assert!(InputMask::Numeric.is_valid_char('5'));
    /// assert!(!InputMask::Numeric.is_valid_char('a'));
    /// ```
    pub fn is_valid_char(&self, ch: char) -> bool {
        match self {
            InputMask::Numeric => ch.is_ascii_digit(),
            InputMask::Alphanumeric => ch.is_ascii_alphanumeric(),
        }
    }
}
