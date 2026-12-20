//! Actions, envelopes, and application state traits.
//!
//! This module defines the core data-flow primitives:
//!
//! - [`Action`] -- a strongly-typed, serialisable event payload.
//! - [`ActionEnvelope`] -- the type-erased transport format dispatched through
//!   the [`Runtime`](crate::Runtime).
//! - [`ActionId`] -- a stable, content-addressed identifier derived from the
//!   action's type name.
//! - [`GlobalState`] -- trait for application state managed by the runtime.

use crate::{env::RouteLocation, ActionInput};
use blake3;
use downcast_rs::{impl_downcast, Downcast};
use fission_ir::WidgetId;
// use fission_macros::Action;
use lazy_static::lazy_static;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json;
use std::any::Any;

pub mod video;

pub use video::{
    VideoPause, VideoPlay, VideoSeek, VideoSetMuted, VideoSetRate, VideoSetVolume, VideoStop,
};

/// Built-in action dispatched by shells when the host route changes.
///
/// Applications opt in by registering a reducer with
/// `DesktopApp::with_route_handler(...)` or the equivalent shell API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellRouteChanged {
    pub location: RouteLocation,
}

impl ShellRouteChanged {
    pub fn new(pathname: impl Into<String>) -> Self {
        Self {
            location: RouteLocation::new(pathname),
        }
    }
}

impl From<RouteLocation> for ShellRouteChanged {
    fn from(location: RouteLocation) -> Self {
        Self { location }
    }
}

impl Action for ShellRouteChanged {
    fn static_id() -> ActionId {
        lazy_static! {
            pub static ref SHELL_ROUTE_CHANGED_ACTION_ID: ActionId =
                ActionId::from_name("fission_core::ShellRouteChanged");
        }
        *SHELL_ROUTE_CHANGED_ACTION_ID
    }
}

/// Built-in action to trigger an undo operation.
///
/// Applications that support undo/redo should register a reducer for this
/// action on their state type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo;

impl Action for Undo {
    fn static_id() -> ActionId {
        lazy_static! {
            pub static ref UNDO_ACTION_ID: ActionId = ActionId::from_name("fission_core::Undo");
        }
        *UNDO_ACTION_ID
    }
}

/// Built-in action to trigger a redo operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redo;

impl Action for Redo {
    fn static_id() -> ActionId {
        lazy_static! {
            pub static ref REDO_ACTION_ID: ActionId = ActionId::from_name("fission_core::Redo");
        }
        *REDO_ACTION_ID
    }
}

/// A stable, globally unique identifier for an [`Action`] type.
///
/// `ActionId` is computed as the first 128 bits of a BLAKE3 hash of the
/// action's fully-qualified type name, making it deterministic across
/// compilations and platforms.
///
/// # Example
///
/// ```rust,ignore
/// let id = ActionId::from_name("my_app::IncrementCounter");
/// assert_eq!(id, ActionId::from_name("my_app::IncrementCounter")); // stable
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, PartialOrd, Ord)]
pub struct ActionId(u128);

impl ActionId {
    /// Creates an `ActionId` from a raw `u128` value.
    pub const fn from_u128(val: u128) -> Self {
        Self(val)
    }

    /// Returns the underlying `u128` value.
    pub fn as_u128(&self) -> u128 {
        self.0
    }

    /// Derives a deterministic `ActionId` from a human-readable name string.
    ///
    /// The name is hashed with BLAKE3; the first 16 bytes become the id.
    pub fn from_name(name: &str) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(name.as_bytes());
        let hash = hasher.finalize();
        ActionId(u128::from_le_bytes(
            hash.as_bytes()[0..16].try_into().unwrap(),
        ))
    }
}

/// A stable scope identifier for raw action dispatch.
///
/// Scopes let a host register raw handlers for action IDs that are meaningful
/// only inside a mounted subtree. The envelope remains unchanged; dispatch
/// carries the nearest enclosing scope in [`ActionInput`](crate::ActionInput).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, PartialOrd, Ord)]
pub struct ActionScopeId(u128);

impl ActionScopeId {
    /// Creates an `ActionScopeId` from a raw `u128` value.
    pub const fn from_u128(val: u128) -> Self {
        Self(val)
    }

    /// Returns the underlying `u128` value.
    pub fn as_u128(&self) -> u128 {
        self.0
    }

    /// Derives a deterministic `ActionScopeId` from a stable name.
    pub fn from_name(name: &str) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"fission.action_scope.v1:");
        hasher.update(name.as_bytes());
        let hash = hasher.finalize();
        ActionScopeId(u128::from_le_bytes(
            hash.as_bytes()[0..16].try_into().unwrap(),
        ))
    }
}

/// Structured details for a text-input edit.
///
/// Every [`TextInput`](crate::ui::TextInput) binding receives this value through
/// [`ActionInput::text_change`](crate::ActionInput::text_change), while the
/// bound action payload continues to carry the application's stable context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTextInput {
    /// The widget identity of the text input that changed.
    pub node_id: WidgetId,
    /// The complete new text value.
    pub new_text: String,
    /// Byte offset of the caret (insertion point).
    pub new_caret: usize,
    /// Byte offset of the selection anchor (equals `new_caret` when no
    /// selection is active).
    pub new_anchor: usize,
    /// Complete value before the transaction. Older shell boundaries may not
    /// know it and use an empty value until they adopt the complete-value API.
    #[serde(default)]
    pub old_value: crate::text_editing::TextEditingValue,
    /// Complete value after the transaction.
    #[serde(default)]
    pub new_value: crate::text_editing::TextEditingValue,
    /// Origin of this edit.
    #[serde(default)]
    pub source: crate::text_editing::TextEditSource,
    /// Lifecycle phase represented by this action.
    #[serde(default)]
    pub phase: crate::text_editing::TextEditPhase,
    /// Configured software-keyboard action for submit/completion events.
    #[serde(default)]
    pub editing_action: Option<fission_ir::semantics::TextInputAction>,
    /// Validation state when `phase` is [`TextEditPhase::Validated`](crate::TextEditPhase::Validated).
    #[serde(default)]
    pub validation_state: Option<fission_ir::semantics::TextFieldValidationState>,
    /// Accessible validation detail associated with `validation_state`.
    #[serde(default)]
    pub validation_message: Option<String>,
}

impl Default for UpdateTextInput {
    fn default() -> Self {
        Self {
            node_id: WidgetId::from_u128(0),
            new_text: String::new(),
            new_caret: 0,
            new_anchor: 0,
            old_value: crate::TextEditingValue::default(),
            new_value: crate::TextEditingValue::default(),
            source: crate::TextEditSource::Programmatic,
            phase: crate::TextEditPhase::Committed,
            editing_action: None,
            validation_state: None,
            validation_message: None,
        }
    }
}

impl UpdateTextInput {
    pub fn from_values(
        node_id: WidgetId,
        old_value: crate::TextEditingValue,
        new_value: crate::TextEditingValue,
        source: crate::TextEditSource,
        phase: crate::TextEditPhase,
    ) -> Self {
        Self {
            node_id,
            new_text: new_value.text.clone(),
            new_caret: new_value.selection.extent.utf8_offset(),
            new_anchor: new_value.selection.base.utf8_offset(),
            old_value,
            new_value,
            source,
            phase,
            editing_action: None,
            validation_state: None,
            validation_message: None,
        }
    }
}

/// Typed runtime input for a selection-only change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTextSelection {
    pub node_id: WidgetId,
    pub value: crate::text_editing::TextEditingValue,
    pub source: crate::text_editing::TextEditSource,
}

/// Payload dispatched when the caret/anchor position changes in a TextInput.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorChanged {
    pub caret: usize,
    pub anchor: usize,
}

impl Action for CursorChanged {
    fn static_id() -> ActionId {
        lazy_static! {
            pub static ref CURSOR_CHANGED_ACTION_ID: ActionId =
                ActionId::from_name("fission_core::CursorChanged");
        }
        *CURSOR_CHANGED_ACTION_ID
    }
}

/// A strongly-typed, serialisable event payload.
///
/// Every action type must be `Serialize + DeserializeOwned + Send + Sync + Debug`
/// and provide a stable [`ActionId`] via [`Action::static_id`]. The runtime
/// uses JSON serialisation internally, so actions travel across the
/// widget/reducer boundary without generics.
///
/// # Implementing `Action`
///
/// ```rust,ignore
/// use fission_core::{Action, ActionId};
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Debug, Clone, Serialize, Deserialize)]
/// struct SetName { name: String }
///
/// impl Action for SetName {
///     fn static_id() -> ActionId {
///         ActionId::from_name("my_app::SetName")
///     }
/// }
/// ```
pub trait Action: Serialize + DeserializeOwned + Any + Send + Sync + std::fmt::Debug {
    /// Opt in when this action itself is a control's typed event. A matching
    /// component input then supplies the value, even for a scoped binding with
    /// its own routing ID. Ordinary actions always keep their bound payload.
    const COMPONENT_EVENT_TYPE: Option<&'static str> = None;

    /// Returns the globally unique, deterministic identifier for this action type.
    fn static_id() -> ActionId
    where
        Self: Sized;

    /// Serialises the action to JSON bytes for transport inside an
    /// [`ActionEnvelope`].
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("Action serialization failed")
    }
}

/// A type-erased action envelope that can be stored in widget trees and
/// dispatched through the [`Runtime`](crate::Runtime).
///
/// `ActionEnvelope` pairs an [`ActionId`] with opaque JSON bytes so that the
/// reducer pipeline can route and deserialise actions without compile-time
/// knowledge of the concrete type.
///
/// # Creating an envelope
///
/// ```rust,ignore
/// let envelope: ActionEnvelope = my_action.into();
/// runtime.dispatch(envelope, widget_id)?;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionEnvelope {
    /// The identifier that routes this envelope to the correct reducer(s).
    pub id: ActionId,
    /// Opaque JSON-serialised payload bytes.
    pub payload: Vec<u8>,
}

/// Static semantic actions have a single envelope slot. Keep an authored
/// reducer's payload distinct from the event supplied by its control.
#[derive(Debug, Serialize, Deserialize)]
struct ComponentActivation {
    action: ActionEnvelope,
    event_type: String,
    payload: Vec<u8>,
}

impl Action for ComponentActivation {
    fn static_id() -> ActionId {
        lazy_static! {
            static ref ID: ActionId = ActionId::from_name("fission_core::ComponentActivation");
        }
        *ID
    }
}

impl ActionEnvelope {
    pub(crate) fn decode_for_handler<A: Action>(
        &self,
        input: &ActionInput,
    ) -> serde_json::Result<A> {
        let payload = A::COMPONENT_EVENT_TYPE
            .and_then(|kind| input.component_interaction(kind))
            .map_or(self.payload.as_slice(), |(_, event)| event);
        serde_json::from_slice(payload)
    }

    /// Attach a control event to a semantic action without replacing the bound
    /// action's payload. The reducer receives the event as
    /// [`ActionInput::ComponentInteraction`](crate::ActionInput::ComponentInteraction).
    pub fn with_component_input(&self, event_type: &str, payload: Vec<u8>) -> Self {
        ComponentActivation {
            action: self.clone(),
            event_type: event_type.to_owned(),
            payload,
        }
        .into()
    }

    pub(crate) fn component_activation(
        &self,
        target: WidgetId,
        input: &ActionInput,
    ) -> anyhow::Result<Option<(Self, ActionInput)>> {
        if self.id != ComponentActivation::static_id() {
            return Ok(None);
        }
        // This runs before reducer dispatch. Report corrupt semantic payloads
        // through the same redacted diagnostic as a malformed bound action.
        let activation: ComponentActivation = serde_json::from_slice(&self.payload)
            .map_err(crate::registry::ActionDeserializationError::new)
            .map_err(|error| {
                let error = anyhow::Error::new(error);
                crate::registry::emit_action_dispatch_failure(self.id, target, &error);
                error
            })?;
        let event = ActionInput::ComponentInteraction {
            source: target,
            event_type: activation.event_type,
            payload: activation.payload,
        };
        let input = match input {
            ActionInput::ScopedRaw {
                scope_id, target, ..
            } => ActionInput::scoped_raw(*scope_id, *target, event),
            _ => event,
        };
        Ok(Some((activation.action, input)))
    }

    /// Returns an envelope routed like this one that carries `action` instead.
    ///
    /// Widgets that report a value, such as a picked date, a chosen suggestion
    /// or a selected row, need a different payload for each value. Bind the
    /// action once, then build each value's envelope from the bound one:
    ///
    /// ```rust,ignore
    /// let pick = ctx.bind(SetDate(today), reduce_with!(set_date));
    /// let on_change = Arc::new(move |date| pick.with_action(&SetDate(date)));
    /// ```
    pub fn with_action<A: Action>(&self, action: &A) -> Self {
        Self {
            id: self.id,
            payload: action.encode(),
        }
    }
}

/// A typed wrapper around an [`Action`] value that converts into an
/// [`ActionEnvelope`] via `From`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRef<T: Action>(pub T);

impl<T: Action> From<ActionRef<T>> for ActionEnvelope {
    fn from(action_ref: ActionRef<T>) -> Self {
        ActionEnvelope {
            id: T::static_id(),
            payload: action_ref.0.encode(),
        }
    }
}

// Also allow direct conversion for convenience if desired?
impl<T: Action> From<T> for ActionEnvelope {
    fn from(action: T) -> Self {
        ActionEnvelope {
            id: T::static_id(),
            payload: action.encode(),
        }
    }
}

/// Trait for app-wide state managed by the [`Runtime`](crate::Runtime).
///
/// `GlobalState` is for domain state that belongs to the whole app or session:
/// documents, logged-in user data, navigation state, caches, settings, and
/// other data that should outlive an individual widget. Transient UI details
/// that should disappear with one widget instance belong in local widget state
/// instead.
///
/// # Example
///
/// ```rust,ignore
/// #[derive(Debug, Default)]
/// struct TodoList {
///     items: Vec<String>,
/// }
/// impl GlobalState for TodoList {}
///
/// // Register with the runtime:
/// runtime.add_global_state(Box::new(TodoList::default()))?;
/// ```
pub trait GlobalState: Any + Send + Sync + std::fmt::Debug + Downcast {}

impl GlobalState for () {}
impl GlobalState for bool {}
impl GlobalState for String {}
impl GlobalState for i8 {}
impl GlobalState for i16 {}
impl GlobalState for i32 {}
impl GlobalState for i64 {}
impl GlobalState for isize {}
impl GlobalState for u8 {}
impl GlobalState for u16 {}
impl GlobalState for u32 {}
impl GlobalState for u64 {}
impl GlobalState for usize {}
impl GlobalState for f32 {}
impl GlobalState for f64 {}

impl_downcast!(GlobalState);

/// Type alias for the legacy 3-argument reducer signature used by
/// [`Runtime::register_reducer`](crate::Runtime::register_reducer).
///
/// Prefer the modern handler signature via `ctx.bind(...)` from
/// [`build::current`](crate::build::current), which provides access to effects
/// and input context without exposing internal IR node identities.
pub type Reducer<S> = fn(&mut S, &ActionEnvelope, WidgetId) -> anyhow::Result<()>;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Pick(u32);

    impl Action for Pick {
        fn static_id() -> ActionId {
            ActionId::from_name("fission_core::action::tests::Pick")
        }
    }

    #[test]
    fn with_action_keeps_the_route_and_replaces_the_payload() {
        let bound = ActionEnvelope {
            id: ActionId::from_u128(7),
            payload: Pick(0).encode(),
        };
        let picked = bound.with_action(&Pick(42));
        assert_eq!(picked.id, bound.id);
        let decoded: Pick = serde_json::from_slice(&picked.payload).expect("payload decodes");
        assert_eq!(decoded, Pick(42));
    }

    #[test]
    fn a_malformed_component_event_never_includes_its_content_in_the_error() {
        let mut event = ActionEnvelope::from(Pick(42)).with_component_input("pick.v1", vec![]);
        event.payload = br#""private document path""#.to_vec();
        let mut runtime = crate::Runtime::default();
        let error = runtime.dispatch(event, WidgetId::from_u128(4)).unwrap_err();
        assert!(error.is::<crate::registry::ActionDeserializationError>());
        assert_eq!(error.to_string(), "failed to deserialize action payload");
    }

    #[test]
    fn a_semantic_component_event_preserves_the_scoped_reducer_payload_and_raw_scope() {
        use crate::{authoring::BuildCtx, Handler, ReducerContext};

        fn handle(result: &mut u32, owner: Pick, cx: &mut ReducerContext<u32>) {
            assert_eq!(cx.input.action_scope_id(), Some(91));
            assert_eq!(cx.input.scoped_target(), Some(WidgetId::from_u128(8)));
            let (source, selection) = cx
                .input
                .decode_component_interaction::<u32>("pick.v1")
                .unwrap();
            assert_eq!(source, WidgetId::from_u128(4));
            assert_eq!(owner, Pick(42));
            *result = selection;
        }

        let mut build = BuildCtx::<u32>::new();
        let owner = WidgetId::from_u128(2);
        let action = build.bind_scoped(owner, "choose", Pick(42), handle as Handler<u32, Pick>);
        let activation = action.with_component_input("pick.v1", b"16".to_vec());
        let input = ActionInput::scoped_raw(91, WidgetId::from_u128(8), ActionInput::None);
        let source = WidgetId::from_u128(4);
        let mut result = 0;
        build
            .registry
            .dispatch_with_input(&mut result, &activation, source, &input)
            .unwrap();
        assert_eq!(result, 16);
        let mut runtime = crate::Runtime::default().with_global_state(0u32);
        runtime.absorb_registry(build.registry);
        runtime
            .dispatch_with_input(activation, source, &input)
            .unwrap();
        assert_eq!(runtime.get_global_state::<u32>(), Some(&16));
    }
}
