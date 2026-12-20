//! Side-effect primitives for async operations.
//!
//! Reducers are pure functions -- they must not perform I/O. When a reducer
//! needs to trigger a host capability, async job, or runtime-control effect, it
//! pushes an [`EffectEnvelope`] through the [`Effects`](crate::Effects) builder.
//! The platform executor fulfils the effect outside the deterministic core and
//! dispatches the `on_ok` / `on_err` callback actions back into the pipeline.

use crate::action::{ActionEnvelope, UpdateTextInput};
use crate::async_runtime::{
    JobRef, JobRequestPayload, JobSpec, ResourceExecutionContext, ServiceBindings,
    ServiceCommandPayload, ServiceSpec, ServiceStartPayload, ServiceStopPayload, ServiceType,
};
use crate::capability::CapabilityInvocationPayload;
use crate::capability::{CapabilityType, OperationCapability};
use crate::env::RouteLocation;
use crate::navigation::NavigationCommand;
use fission_ir::{KeyCode, WidgetId};
use serde::{Deserialize, Serialize};

/// An opaque request identifier assigned to each emitted effect.
///
/// The platform executor returns this id when delivering the result so the
/// runtime can correlate responses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReqId(pub u64);

/// Logical key details delivered with a declared semantic key action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPressInput {
    /// The platform-independent logical key used to match the binding.
    pub key_code: KeyCode,
    /// Exact modifier bitmask held when the key was pressed.
    pub modifiers: u8,
    /// Text produced by the platform, when available.
    ///
    /// This can contain multiple Unicode scalars, such as a composed grapheme.
    /// It is absent for `KeyEvent::Down`, which carries no produced text.
    pub text: Option<String>,
}

/// Lifecycle phase for platform-produced text delivered to a non-editing control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextEntryPhase {
    /// A platform keyboard event committed text.
    Committed,
    /// An IME supplied or updated its active preedit text.
    CompositionPreedit,
    /// An IME committed its composition.
    CompositionCommitted,
    /// An IME cancelled its active composition.
    CompositionCancelled,
}

/// Platform-produced text delivered to a focused non-TextInput control.
///
/// `cursor` is an optional byte range inside `text`, as reported by the IME;
/// it is populated for `CompositionPreedit` and absent for other phases.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEntryInput {
    /// Complete platform-produced text, without splitting Unicode sequences.
    pub text: String,
    /// Input method that produced this event.
    pub source: crate::TextEditSource,
    /// Commit, preedit update, or cancellation phase.
    pub phase: TextEntryPhase,
    /// Optional marked range supplied by the IME, measured in UTF-8 bytes.
    pub cursor: Option<(usize, usize)>,
}

/// An opaque handle to a platform-managed resource (e.g. a large binary blob).
///
/// Resources live outside the action pipeline to avoid copying large payloads.
/// Use [`RuntimeEffect::ReleaseResource`] to free them when no longer needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceId(pub u64);

/// Axis selection for runtime scroll positioning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollAxis {
    /// Adjust vertical scroll offsets.
    Vertical,
    /// Adjust horizontal scroll offsets.
    Horizontal,
    /// Adjust any matching scroll axis.
    Both,
}

/// Desired placement of a target inside a scroll viewport.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ScrollAlignment {
    /// Align the target's leading edge with the viewport's leading edge.
    Start,
    /// Center the target in the viewport.
    Center,
    /// Align the target's trailing edge with the viewport's trailing edge.
    End,
    /// Use the smallest scroll delta that makes the target visible.
    Nearest,
    /// Place the target at a fractional position in the viewport.
    ///
    /// `0.0` behaves like [`ScrollAlignment::Start`], `0.5` centers the target,
    /// and `1.0` behaves like [`ScrollAlignment::End`].
    Fraction(f32),
}

/// Runtime behavior for a scroll request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollBehavior {
    /// Apply the computed offset immediately.
    Instant,
    /// Reserve a smooth-scroll request. Current shells resolve this immediately.
    Smooth,
}

/// Request a post-layout scroll adjustment that reveals a target widget.
///
/// Reducers can emit this as a runtime effect when application state changes.
/// The runtime resolves it after the next layout pass, when target and container
/// rectangles are available, then mutates the scroll state and schedules another
/// frame so paint, hit testing, and semantics see the new offset.
///
/// # Example
///
/// ```rust,ignore
/// ctx.effects.scroll_into_view(ScrollIntoViewRequest {
///     container: Some(WidgetId::explicit("document.canvas.scroll")),
///     target: WidgetId::explicit("document.page.3"),
///     axis: ScrollAxis::Vertical,
///     alignment: ScrollAlignment::Start,
///     padding: [24.0, 24.0, 24.0, 24.0],
///     behavior: ScrollBehavior::Instant,
///     if_needed: false,
/// });
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScrollIntoViewRequest {
    /// Explicit scroll container, or `None` to use the nearest matching scroll ancestor.
    pub container: Option<WidgetId>,
    /// Descendant widget that should become visible.
    pub target: WidgetId,
    /// Axis to scroll.
    pub axis: ScrollAxis,
    /// Alignment to use when computing the new offset.
    pub alignment: ScrollAlignment,
    /// Reveal margin as `[left, right, top, bottom]`.
    pub padding: [f32; 4],
    /// Whether to jump immediately or request smooth behavior.
    pub behavior: ScrollBehavior,
    /// If `true`, leave the offset unchanged when the target is already fully visible.
    pub if_needed: bool,
}

/// Runtime-managed effects that are not host capabilities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RuntimeEffect {
    /// Cancel a previously issued effect by its request id.
    Cancel { req_id: u64 },
    /// Release a platform-managed resource.
    ReleaseResource { resource_id: u64 },
    /// Reveal a widget inside a scroll container after the next layout pass.
    ScrollIntoView(ScrollIntoViewRequest),
    /// Ask the active shell to update its navigation model.
    Navigate(NavigationCommand),
    /// Update a coordinated read-only text selection after the tree is lowered.
    SelectionRegion {
        region_id: WidgetId,
        command: crate::SelectionRegionCommand,
    },
    /// Update a retained editable session after the next lowered tree is available.
    TextEditing {
        input_id: WidgetId,
        command: crate::TextEditingCommand,
    },
    /// Reveal an editable caret or range after paragraph layout resolves.
    TextScroll {
        input_id: WidgetId,
        command: crate::TextScrollCommand,
    },
    /// Validate every editable field belonging to a logical form.
    TextFormValidation { form_id: String },
}

/// A side-effect emitted by a reducer.
///
/// `Runtime` variants are handled by the runtime itself.
/// All host-facing work is expressed as typed capabilities, jobs, or services.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Effect {
    /// A runtime-managed effect (cancellation, resource release).
    Runtime(RuntimeEffect),
    /// A typed one-shot host capability invocation.
    Capability(CapabilityInvocationPayload),
    /// A typed one-shot async job.
    Job(JobRequestPayload),
    /// Start a long-lived service for a logical slot.
    StartService(ServiceStartPayload),
    /// Send a command to an already-running service slot.
    ServiceCommand(ServiceCommandPayload),
    /// Stop a running service slot.
    StopService(ServiceStopPayload),
}

/// A queued effect with optional success/failure callbacks.
///
/// The platform executor processes the [`Effect`], then dispatches either
/// `on_ok` or `on_err` back into the runtime. The `req_id` is assigned
/// automatically by the runtime and is globally unique within a session.
///
/// # Example
///
/// ```rust,ignore
/// // Built via the Effects builder -- you rarely construct this manually.
/// ctx.effects.capability(MY_CAPABILITY, request)
///     .on_ok(ok_envelope)
///     .on_err(err_envelope);
/// ```
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EffectEnvelope {
    /// Unique request identifier (assigned by the runtime).
    pub req_id: u64,
    /// The effect to execute.
    pub effect: Effect,
    /// Action dispatched when the effect completes successfully.
    pub on_ok: Option<ActionEnvelope>,
    /// Action dispatched when the effect fails.
    pub on_err: Option<ActionEnvelope>,
    /// Additional bindings used by service lifecycle operations.
    pub service_bindings: Option<ServiceBindings>,
    /// Optional resource ownership metadata used to suppress stale completions.
    pub resource: Option<ResourceExecutionContext>,
}

/// Extra input data passed alongside an action dispatch.
///
/// When the platform delivers an effect result or a drag-and-drop event, it
/// attaches an `ActionInput` so the reducer can access the associated data
/// without encoding it in the action payload.
///
/// # Example
///
/// ```rust,ignore
/// fn on_file_loaded(
///     state: &mut MyState,
///     _action: FileLoaded,
///     ctx: &mut ReducerContext<MyState>,
/// ) {
///     if let Some(bytes) = ctx.input.as_bytes() {
///         state.file_contents = String::from_utf8_lossy(bytes).into_owned();
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ActionInput {
    /// No extra input.
    None,
    /// The host shell delivered a route/navigation change.
    RouteChanged { location: RouteLocation },
    /// A declared semantic key action claimed a keyboard press.
    KeyPress(KeyPressInput),
    /// A typed async job completed successfully.
    JobOk {
        job_name: String,
        req_id: u64,
        payload: Vec<u8>,
    },
    /// A typed async job failed.
    JobErr {
        job_name: String,
        req_id: u64,
        payload: Option<Vec<u8>>,
        message: Option<String>,
    },
    /// A service slot started successfully.
    ServiceStarted {
        service_name: String,
        slot_key: String,
        instance_id: u64,
    },
    /// A service slot failed to start.
    ServiceStartFailed {
        service_name: String,
        slot_key: String,
        payload: Option<Vec<u8>>,
        message: Option<String>,
    },
    /// A running service emitted an event.
    ServiceEvent {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        payload: Vec<u8>,
    },
    /// A running service stopped.
    ServiceStopped {
        service_name: String,
        slot_key: String,
        instance_id: u64,
    },
    /// A service command completed successfully.
    ServiceCommandOk {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        req_id: u64,
        payload: Option<Vec<u8>>,
    },
    /// A service command failed.
    ServiceCommandErr {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        req_id: u64,
        payload: Option<Vec<u8>>,
        message: Option<String>,
    },
    /// A typed capability operation succeeded.
    CapabilityOk {
        capability: String,
        req_id: u64,
        payload: Vec<u8>,
    },
    /// A typed capability operation failed.
    CapabilityErr {
        capability: String,
        req_id: u64,
        payload: Option<Vec<u8>>,
        message: Option<String>,
    },
    /// A timer resource fired.
    TimerTick { payload: Vec<u8> },
    /// Pointer coordinates and deltas (used by drag/gesture handlers).
    Pointer {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
    },
    /// A pointer activation whose platform modifier keys were held for the
    /// complete click. Ordinary pointer actions keep using [`Self::Pointer`]
    /// so existing handlers that do not care about modifiers remain simple.
    PointerWithModifiers {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        /// Modifier bitmask (`Shift=1`, `Alt=2`, `Ctrl=4`, `Super=8`).
        modifiers: u8,
    },
    /// Runtime details accompanying a text-input action.
    ///
    /// The action envelope retains the application-defined payload, while this
    /// input carries the edited value and selection independently.
    TextChanged(UpdateTextInput),
    /// Runtime details accompanying a selection/caret-only action.
    TextSelectionChanged(crate::action::UpdateTextSelection),
    /// Runtime details accompanying an interactive viewport action.
    ViewportInteraction(crate::input::viewport::ViewportInteraction),
    /// Proposed values from a two-thumb range slider interaction.
    ///
    /// The application-defined action payload is preserved independently;
    /// reducers read the live values and originating thumb through
    /// [`ActionInput::range_slider_change`].
    RangeSliderChanged(crate::input::range_slider::RangeSliderChanged),
    /// Runtime details accompanying an InfiniteCanvas action.
    CanvasInteraction(crate::input::canvas::CanvasInteraction),
    /// Runtime details accompanying a retained 2D or 3D scene action.
    SceneInteraction(crate::input::scene::SceneInteraction),
    /// External file drop (e.g. from the OS file manager).
    Drop {
        paths: Vec<String>,
        x: f32,
        y: f32,
        /// Modifier bitmask active during the drop (Shift=1, Alt=2,
        /// Ctrl=4, Super=8).
        modifiers: u8,
    },
    /// Internal drag-and-drop with an opaque byte payload.
    InternalDrop {
        payload: Vec<u8>,
        x: f32,
        y: f32,
        /// Modifier bitmask active during the drop (Shift=1, Alt=2,
        /// Ctrl=4, Super=8).
        modifiers: u8,
    },
    /// Runtime details emitted by a composed or custom-rendered control.
    ///
    /// The configured action envelope remains unchanged so reducers can retain
    /// their application-defined context. `event_type` names the versioned
    /// event schema carried by `payload`, while `source` identifies the
    /// retained control that produced it.
    ComponentInteraction {
        source: WidgetId,
        event_type: String,
        payload: Vec<u8>,
    },
    /// The action was dispatched from a subtree with a raw action scope.
    ScopedRaw {
        scope_id: u128,
        target: WidgetId,
        input: Box<ActionInput>,
    },
    /// Platform-produced text and IME composition for an opted-in non-editing control.
    TextEntry(TextEntryInput),
    /// The pointer moved over editable text.
    ///
    /// `byte_offset` is a UTF-8 byte offset into the committed text value;
    /// `x` and `y` are pointer coordinates in the current viewport.
    TextPointerMoved { byte_offset: usize, x: f32, y: f32 },
    /// Full directional selection set from a `TextInputEditor`. Native text
    /// accessibility still exposes the primary selection through the existing
    /// `TextSelectionChanged` contract.
    TextSelectionSetChanged(crate::TextSelectionSet),
    /// A collapsed source fold was activated by clicking its visible
    /// placeholder. The app owns the updated fold configuration.
    TextFoldToggled { identifier: String, collapsed: bool },
}

impl ActionInput {
    /// Encodes this runtime input into an opaque representation suitable for
    /// storage or transport.
    pub fn encode_opaque(&self) -> Result<Vec<u8>, ActionInputCodecError> {
        serde_json::to_vec(self).map_err(ActionInputCodecError)
    }

    /// Decodes an input previously produced by [`Self::encode_opaque`].
    pub fn decode_opaque(bytes: &[u8]) -> Result<Self, ActionInputCodecError> {
        serde_json::from_slice(bytes).map_err(ActionInputCodecError)
    }

    pub fn scoped_raw(scope_id: u128, target: WidgetId, input: ActionInput) -> Self {
        Self::ScopedRaw {
            scope_id,
            target: target.into(),
            input: Box::new(input),
        }
    }

    pub fn action_scope_id(&self) -> Option<u128> {
        match self {
            ActionInput::ScopedRaw { scope_id, .. } => Some(*scope_id),
            _ => None,
        }
    }

    pub fn scoped_target(&self) -> Option<WidgetId> {
        match self {
            ActionInput::ScopedRaw { target, .. } => Some(*target),
            _ => None,
        }
    }

    pub fn unscoped(&self) -> &ActionInput {
        match self {
            ActionInput::ScopedRaw { input, .. } => input.unscoped(),
            _ => self,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self.unscoped() {
            ActionInput::JobOk { payload, .. } => Some(payload),
            ActionInput::CapabilityOk { payload, .. } => Some(payload),
            ActionInput::TimerTick { payload } => Some(payload),
            ActionInput::InternalDrop { payload, .. } => Some(payload),
            _ => None,
        }
    }

    pub fn as_pointer(&self) -> Option<(f32, f32, f32, f32)> {
        match self.unscoped() {
            ActionInput::Pointer {
                x,
                y,
                delta_x,
                delta_y,
            }
            | ActionInput::PointerWithModifiers {
                x,
                y,
                delta_x,
                delta_y,
                ..
            } => Some((*x, *y, *delta_x, *delta_y)),
            ActionInput::Drop { x, y, .. } => Some((*x, *y, 0.0, 0.0)),
            ActionInput::InternalDrop { x, y, .. } => Some((*x, *y, 0.0, 0.0)),
            _ => None,
        }
    }

    /// Returns pointer modifiers for pointer actions. Older pointer actions
    /// that carry no modifier data return `Some(0)`; non-pointer actions return
    /// `None`. Scoped actions are unwrapped automatically.
    pub fn pointer_modifiers(&self) -> Option<u8> {
        match self.unscoped() {
            ActionInput::Pointer { .. } => Some(0),
            ActionInput::PointerWithModifiers { modifiers, .. } => Some(*modifiers),
            _ => None,
        }
    }

    /// Returns the logical key and produced text for a declared key action.
    ///
    /// Scoped actions are unwrapped automatically.
    pub fn key_press(&self) -> Option<&KeyPressInput> {
        match self.unscoped() {
            ActionInput::KeyPress(input) => Some(input),
            _ => None,
        }
    }

    /// Returns committed text or IME composition for a non-editing control.
    ///
    /// Scoped actions are unwrapped automatically.
    pub fn text_entry(&self) -> Option<&TextEntryInput> {
        match self.unscoped() {
            ActionInput::TextEntry(input) => Some(input),
            _ => None,
        }
    }

    /// Returns the text position and viewport coordinates accompanying a
    /// pointer-move action on an editable text input.
    pub fn text_pointer_move(&self) -> Option<(usize, f32, f32)> {
        match self.unscoped() {
            ActionInput::TextPointerMoved { byte_offset, x, y } => Some((*byte_offset, *x, *y)),
            _ => None,
        }
    }

    /// Returns the edit accompanying a text-input action.
    ///
    /// Scoped actions are unwrapped automatically, matching the other typed
    /// input accessors.
    pub fn text_change(&self) -> Option<&UpdateTextInput> {
        match self.unscoped() {
            ActionInput::TextChanged(change) => Some(change),
            _ => None,
        }
    }

    pub fn text_selection_change(&self) -> Option<&crate::action::UpdateTextSelection> {
        match self.unscoped() {
            ActionInput::TextSelectionChanged(change) => Some(change),
            _ => None,
        }
    }

    /// Returns the full directional selection set from an editor widget.
    pub fn text_selection_set_change(&self) -> Option<&crate::TextSelectionSet> {
        match self.unscoped() {
            ActionInput::TextSelectionSetChanged(change) => Some(change),
            _ => None,
        }
    }

    /// Returns the fold placeholder activation, if this action came from one.
    pub fn text_fold_toggle(&self) -> Option<(&str, bool)> {
        match self.unscoped() {
            ActionInput::TextFoldToggled {
                identifier,
                collapsed,
            } => Some((identifier, *collapsed)),
            _ => None,
        }
    }

    /// Returns the camera change accompanying an interactive-viewport action.
    pub fn viewport_interaction(&self) -> Option<&crate::input::viewport::ViewportInteraction> {
        match self.unscoped() {
            ActionInput::ViewportInteraction(interaction) => Some(interaction),
            _ => None,
        }
    }

    /// Returns the proposed range accompanying a range-slider action.
    pub fn range_slider_change(&self) -> Option<&crate::input::range_slider::RangeSliderChanged> {
        match self.unscoped() {
            ActionInput::RangeSliderChanged(change) => Some(change),
            _ => None,
        }
    }

    /// Returns the node, edge, resize, or marquee change for a canvas action.
    pub fn canvas_interaction(&self) -> Option<&crate::input::canvas::CanvasInteraction> {
        match self.unscoped() {
            ActionInput::CanvasInteraction(interaction) => Some(interaction),
            _ => None,
        }
    }

    /// Returns retained-scene identity and coordinates for a scene action.
    pub fn scene_interaction(&self) -> Option<&crate::input::scene::SceneInteraction> {
        match self.unscoped() {
            ActionInput::SceneInteraction(interaction) => Some(interaction),
            _ => None,
        }
    }

    pub fn as_drop_paths(&self) -> Option<&[String]> {
        match self.unscoped() {
            ActionInput::Drop { paths, .. } => Some(paths),
            _ => None,
        }
    }

    pub fn as_internal_drop(&self) -> Option<&[u8]> {
        match self.unscoped() {
            ActionInput::InternalDrop { payload, .. } => Some(payload),
            _ => None,
        }
    }

    /// Returns an encoded component interaction when its schema name matches.
    pub fn component_interaction(&self, event_type: &str) -> Option<(WidgetId, &[u8])> {
        match self.unscoped() {
            ActionInput::ComponentInteraction {
                source,
                event_type: actual,
                payload,
            } if actual == event_type => Some((*source, payload.as_slice())),
            _ => None,
        }
    }

    /// Decodes a versioned component interaction into its public event type.
    pub fn decode_component_interaction<T: serde::de::DeserializeOwned>(
        &self,
        event_type: &str,
    ) -> Option<(WidgetId, T)> {
        let (source, payload) = self.component_interaction(event_type)?;
        serde_json::from_slice(payload)
            .ok()
            .map(|event| (source, event))
    }

    /// Modifier bitmask active during a drop action.
    ///
    /// This lets app reducers choose copy/move/link semantics without binding
    /// that product rule into the drag runtime itself.
    pub fn as_drop_modifiers(&self) -> Option<u8> {
        match self.unscoped() {
            ActionInput::Drop { modifiers, .. } => Some(*modifiers),
            ActionInput::InternalDrop { modifiers, .. } => Some(*modifiers),
            _ => None,
        }
    }

    pub fn job_ok<J: JobSpec>(&self, job: JobRef<J>) -> Option<J::Ok> {
        match self.unscoped() {
            ActionInput::JobOk {
                job_name, payload, ..
            } if job_name == job.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn job_err<J: JobSpec>(&self, job: JobRef<J>) -> Option<J::Err> {
        match self.unscoped() {
            ActionInput::JobErr {
                job_name,
                payload: Some(payload),
                ..
            } if job_name == job.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn job_error_message<J: JobSpec>(&self, job: JobRef<J>) -> Option<&str> {
        match self.unscoped() {
            ActionInput::JobErr {
                job_name,
                message: Some(message),
                ..
            } if job_name == job.name => Some(message.as_str()),
            _ => None,
        }
    }

    pub fn capability_ok<C: OperationCapability>(
        &self,
        capability: CapabilityType<C>,
    ) -> Option<C::Ok> {
        match self.unscoped() {
            ActionInput::CapabilityOk {
                capability: actual,
                payload,
                ..
            } if actual == capability.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn capability_error<C: OperationCapability>(
        &self,
        capability: CapabilityType<C>,
    ) -> Option<C::Err> {
        match self.unscoped() {
            ActionInput::CapabilityErr {
                capability: actual,
                payload: Some(payload),
                ..
            } if actual == capability.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn capability_error_message<C: OperationCapability>(
        &self,
        capability: CapabilityType<C>,
    ) -> Option<&str> {
        match self.unscoped() {
            ActionInput::CapabilityErr {
                capability: actual,
                message: Some(message),
                ..
            } if actual == capability.name => Some(message),
            _ => None,
        }
    }

    /// Decodes a typed value returned by [`Effects::store`](crate::Effects::store).
    #[cfg(feature = "store")]
    pub fn store_value<T: serde::de::DeserializeOwned>(
        &self,
    ) -> Option<Result<T, fission_store::StoreError>> {
        self.capability_ok(crate::storage::STORE_GET).map(|value| {
            value
                .ok_or_else(|| {
                    fission_store::StoreError::new(
                        fission_store::StoreErrorKind::InvalidRequest,
                        "store key was not found",
                    )
                })
                .and_then(|value| value.decode())
        })
    }

    #[cfg(feature = "store")]
    pub fn store_error(&self) -> Option<fission_store::StoreError> {
        self.capability_error(crate::storage::STORE_GET)
            .or_else(|| self.capability_error(crate::storage::STORE_SET))
            .or_else(|| self.capability_error(crate::storage::STORE_CONTAINS))
            .or_else(|| self.capability_error(crate::storage::STORE_REMOVE))
            .or_else(|| self.capability_error(crate::storage::STORE_BATCH))
            .or_else(|| self.capability_error(crate::storage::STORE_LIST_PREFIX))
    }

    #[cfg(feature = "store")]
    pub fn store_contains(&self) -> Option<bool> {
        self.capability_ok(crate::storage::STORE_CONTAINS)
    }

    #[cfg(feature = "store")]
    pub fn store_removed(&self) -> Option<bool> {
        self.capability_ok(crate::storage::STORE_REMOVE)
    }

    #[cfg(feature = "store")]
    pub fn store_batch_result(&self) -> Option<fission_store::StoreBatchResult> {
        self.capability_ok(crate::storage::STORE_BATCH)
    }

    #[cfg(feature = "store")]
    pub fn store_entries(&self) -> Option<Vec<fission_store::StoreEntry>> {
        self.capability_ok(crate::storage::STORE_LIST_PREFIX)
    }

    #[cfg(feature = "store-sql")]
    pub fn sql_rows(&self) -> Option<fission_store::SqlRows> {
        self.capability_ok(crate::storage::SQL_QUERY)
    }

    #[cfg(feature = "store-sql")]
    pub fn sql_execute_result(&self) -> Option<fission_store::SqlExecuteResult> {
        self.capability_ok(crate::storage::SQL_EXECUTE)
    }

    #[cfg(feature = "store-sql")]
    pub fn sql_transaction_result(&self) -> Option<fission_store::SqlTransactionResult> {
        self.capability_ok(crate::storage::SQL_TRANSACTION)
    }

    #[cfg(feature = "store-sql")]
    pub fn sql_migration_result(&self) -> Option<fission_store::SqlMigrationResult> {
        self.capability_ok(crate::storage::SQL_MIGRATE)
    }

    #[cfg(feature = "store-sql")]
    pub fn sql_error(&self) -> Option<fission_store::SqlError> {
        self.capability_error(crate::storage::SQL_EXECUTE)
            .or_else(|| self.capability_error(crate::storage::SQL_QUERY))
            .or_else(|| self.capability_error(crate::storage::SQL_TRANSACTION))
            .or_else(|| self.capability_error(crate::storage::SQL_MIGRATE))
    }

    pub fn service_event<S: ServiceSpec>(&self, service: ServiceType<S>) -> Option<S::Event> {
        match self.unscoped() {
            ActionInput::ServiceEvent {
                service_name,
                payload,
                ..
            } if service_name == service.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn service_start_err<S: ServiceSpec>(
        &self,
        service: ServiceType<S>,
    ) -> Option<S::StartErr> {
        match self.unscoped() {
            ActionInput::ServiceStartFailed {
                service_name,
                payload: Some(payload),
                ..
            } if service_name == service.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn service_start_error_message<S: ServiceSpec>(
        &self,
        service: ServiceType<S>,
    ) -> Option<&str> {
        match self.unscoped() {
            ActionInput::ServiceStartFailed {
                service_name,
                message: Some(message),
                ..
            } if service_name == service.name => Some(message.as_str()),
            _ => None,
        }
    }

    pub fn service_command_ok<S: ServiceSpec>(
        &self,
        service: ServiceType<S>,
    ) -> Option<S::CommandOk> {
        match self.unscoped() {
            ActionInput::ServiceCommandOk {
                service_name,
                payload: Some(payload),
                ..
            } if service_name == service.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn service_command_err<S: ServiceSpec>(
        &self,
        service: ServiceType<S>,
    ) -> Option<S::CommandErr> {
        match self.unscoped() {
            ActionInput::ServiceCommandErr {
                service_name,
                payload: Some(payload),
                ..
            } if service_name == service.name => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn timer_tick<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        match self.unscoped() {
            ActionInput::TimerTick { payload } => serde_json::from_slice(payload).ok(),
            _ => None,
        }
    }

    pub fn service_slot_key(&self) -> Option<&str> {
        match self.unscoped() {
            ActionInput::ServiceStarted { slot_key, .. }
            | ActionInput::ServiceStartFailed { slot_key, .. }
            | ActionInput::ServiceEvent { slot_key, .. }
            | ActionInput::ServiceStopped { slot_key, .. }
            | ActionInput::ServiceCommandOk { slot_key, .. }
            | ActionInput::ServiceCommandErr { slot_key, .. } => Some(slot_key.as_str()),
            _ => None,
        }
    }

    pub fn service_instance_id(&self) -> Option<u64> {
        match self.unscoped() {
            ActionInput::ServiceStarted { instance_id, .. }
            | ActionInput::ServiceEvent { instance_id, .. }
            | ActionInput::ServiceStopped { instance_id, .. }
            | ActionInput::ServiceCommandOk { instance_id, .. }
            | ActionInput::ServiceCommandErr { instance_id, .. } => Some(*instance_id),
            _ => None,
        }
    }
}

/// Failure to encode or decode an opaque [`ActionInput`] representation.
#[derive(Debug)]
pub struct ActionInputCodecError(serde_json::Error);

impl std::fmt::Display for ActionInputCodecError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("action input codec failed")
    }
}

impl std::error::Error for ActionInputCodecError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(test)]
mod action_input_codec_tests {
    use super::*;
    use crate::event::{PointerKind, MOD_CTRL};
    use crate::input::canvas::{
        CanvasInteraction, CanvasInteractionKind, CanvasInteractionPhase, CanvasNodeBoundsChange,
    };
    use crate::input::scene::{SceneInteraction, SceneInteractionPhase};
    use crate::input::viewport::{
        ViewportInputKind, ViewportInteraction, ViewportInteractionPhase,
    };
    use fission_ir::{CanvasSelectionPolicy, SceneDimension, ViewportTransform};
    use fission_layout::{LayoutPoint, LayoutRect};

    #[test]
    fn scoped_pointer_activation_preserves_modifiers_and_coordinates() {
        let input = ActionInput::scoped_raw(
            7,
            WidgetId::from_u128(8),
            ActionInput::PointerWithModifiers {
                x: 17.0,
                y: 29.0,
                delta_x: 0.0,
                delta_y: 0.0,
                modifiers: MOD_CTRL,
            },
        );

        assert_eq!(input.pointer_modifiers(), Some(MOD_CTRL));
        assert_eq!(input.as_pointer(), Some((17.0, 29.0, 0.0, 0.0)));

        let bytes = input.encode_opaque().expect("input should encode");
        let decoded = ActionInput::decode_opaque(&bytes).expect("input should decode");
        assert_eq!(decoded, input);
    }

    #[test]
    fn opaque_codec_round_trips_scoped_text_entry() {
        let input = ActionInput::scoped_raw(
            99,
            WidgetId::from_u128(100),
            ActionInput::TextEntry(TextEntryInput {
                text: "👩‍💻".into(),
                source: crate::TextEditSource::Ime,
                phase: TextEntryPhase::CompositionPreedit,
                cursor: Some((0, "👩‍💻".len())),
            }),
        );

        let bytes = input.encode_opaque().expect("input should encode");
        let decoded = ActionInput::decode_opaque(&bytes).expect("input should decode");
        assert_eq!(decoded, input);
        assert_eq!(decoded.text_entry().unwrap().text, "👩‍💻");
    }

    #[test]
    fn opaque_codec_round_trips_full_width_scope_ids() {
        let input = ActionInput::scoped_raw(
            u128::MAX - 1,
            WidgetId::from_u128(u128::MAX - 2),
            ActionInput::TextChanged(UpdateTextInput {
                node_id: WidgetId::from_u128(7),
                new_text: "hello".into(),
                new_caret: 4,
                new_anchor: 1,
                ..Default::default()
            }),
        );
        let bytes = input.encode_opaque().expect("input should encode");
        let decoded = ActionInput::decode_opaque(&bytes).expect("input should decode");
        assert_eq!(decoded, input);
    }

    #[test]
    fn opaque_codec_round_trips_viewport_interactions() {
        let input = ActionInput::ViewportInteraction(ViewportInteraction {
            node_id: WidgetId::from_u128(9),
            phase: ViewportInteractionPhase::Update,
            transform: ViewportTransform::new(12.0, -4.0, 1.5),
            viewport_focal_point: LayoutPoint::new(40.0, 50.0),
            world_focal_point: LayoutPoint::new(18.0, 36.0),
            pan_delta: LayoutPoint::new(3.0, -2.0),
            scale_factor: 1.1,
            input_kind: ViewportInputKind::Touch,
            modifiers: 1,
        });

        let bytes = input.encode_opaque().expect("input should encode");
        let decoded = ActionInput::decode_opaque(&bytes).expect("input should decode");
        assert_eq!(decoded, input);
    }

    #[test]
    fn opaque_codec_round_trips_canvas_interactions() {
        let input = ActionInput::CanvasInteraction(CanvasInteraction {
            canvas_id: WidgetId::from_u128(10),
            target_id: WidgetId::from_u128(11),
            kind: CanvasInteractionKind::MoveNode { node_id: 12 },
            selection_policy: CanvasSelectionPolicy::Toggle,
            phase: CanvasInteractionPhase::Update,
            input_kind: PointerKind::Mouse,
            modifiers: 8,
            screen_point: LayoutPoint::new(42.0, 24.0),
            world_point: LayoutPoint::new(21.0, 12.0),
            screen_delta: LayoutPoint::new(6.0, -4.0),
            world_delta: LayoutPoint::new(3.0, -2.0),
            bounds_before: Some(LayoutRect::new(1.0, 2.0, 30.0, 40.0)),
            bounds_after: Some(LayoutRect::new(4.0, 0.0, 30.0, 40.0)),
            node_changes: vec![CanvasNodeBoundsChange {
                node_id: 12,
                before: LayoutRect::new(1.0, 2.0, 30.0, 40.0),
                after: LayoutRect::new(4.0, 0.0, 30.0, 40.0),
            }],
            marquee: None,
        });

        let bytes = input.encode_opaque().expect("input should encode");
        let decoded = ActionInput::decode_opaque(&bytes).expect("input should decode");
        assert_eq!(decoded, input);
    }

    #[test]
    fn opaque_codec_round_trips_scene_interactions() {
        let input = ActionInput::SceneInteraction(SceneInteraction {
            viewport_id: WidgetId::from_u128(20),
            target_id: WidgetId::from_u128(21),
            scene_id: 22,
            presentation_id: 24,
            node_id: Some(23),
            instance: Some(4),
            dimension: SceneDimension::Two,
            phase: SceneInteractionPhase::Update,
            input_kind: PointerKind::Touch,
            modifiers: 1,
            screen_point: LayoutPoint::new(40.0, 30.0),
            viewport_point: LayoutPoint::new(20.0, 10.0),
            screen_delta: LayoutPoint::new(4.0, 2.0),
            viewport_delta: LayoutPoint::new(4.0, 2.0),
            scene_point: Some(LayoutPoint::new(10.0, 5.0)),
            scene_delta: Some(LayoutPoint::new(2.0, 1.0)),
        });

        let bytes = input.encode_opaque().expect("input should encode");
        assert_eq!(ActionInput::decode_opaque(&bytes).unwrap(), input);
    }

    #[test]
    fn component_interaction_is_versioned_and_decodes_typed_payload() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Event {
            value: u32,
        }

        let source = WidgetId::from_u128(42);
        let input = ActionInput::ComponentInteraction {
            source,
            event_type: "example.control.changed.v1".into(),
            payload: serde_json::to_vec(&Event { value: 7 }).unwrap(),
        };

        let decoded = input
            .decode_component_interaction::<Event>("example.control.changed.v1")
            .expect("matching event schema");
        assert_eq!(decoded, (source, Event { value: 7 }));
        assert!(input
            .decode_component_interaction::<Event>("example.control.changed.v2")
            .is_none());

        let scoped = ActionInput::scoped_raw(91, source, input);
        let scoped_decoded = scoped
            .decode_component_interaction::<Event>("example.control.changed.v1")
            .expect("component input should remain typed inside an action scope");
        assert_eq!(scoped.action_scope_id(), Some(91));
        assert_eq!(scoped.scoped_target(), Some(source));
        assert_eq!(scoped_decoded, (source, Event { value: 7 }));
    }
}
