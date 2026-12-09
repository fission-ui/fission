//! Custom render object trait for custom-render-backed widgets.
//!
//! Allows third-party or application-specific nodes to participate in
//! hit-testing, event handling, and painting without requiring changes to the
//! core IR enum variants.

use crate::action::ActionEnvelope;
use crate::authoring::LowerWidget;
use crate::event::{PointerEvent, PointerId};
use crate::text_editing::{TextEditResult, TextEditingValue};
use crate::ui::node::InternalRenderNode;
use crate::ui::Widget;
use fission_ir::{AnyRenderObject, Role, Semantics, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect};
use std::fmt::Debug;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Result types
// ---------------------------------------------------------------------------

/// Result of a custom hit-test.
///
/// `byte_offset` is intentionally generic -- for a text-like custom node it is
/// the byte offset into the content at the hit point; for other widgets it can
/// be any application-defined index (or `None` when the point is simply
/// "inside the widget").
#[derive(Debug, Clone)]
pub struct CustomHitResult {
    /// Whether the point is inside the custom render object at all.
    pub hit: bool,
    /// Optional byte/content offset at the hit point.
    pub byte_offset: Option<usize>,
}

impl CustomHitResult {
    /// Convenience: the point was inside the node.
    pub fn inside(byte_offset: Option<usize>) -> Self {
        Self {
            hit: true,
            byte_offset,
        }
    }

    /// Convenience: the point was outside the node.
    pub fn miss() -> Self {
        Self {
            hit: false,
            byte_offset: None,
        }
    }
}

/// Pointer input delivered to a custom render object.
///
/// `event` keeps the original point in runtime window-layout coordinates.
/// `local_point` is relative to the custom node's layout origin after ancestor
/// scroll, transform, and viewport mapping have been inverted. `hit_result` is
/// refreshed for each event; it can report a miss while `captured` is true
/// when a captured drag has moved outside the custom node.
#[derive(Debug, Clone)]
pub struct CustomPointerEvent {
    /// Original pointer event, whose point remains in runtime window-layout coordinates.
    pub event: PointerEvent,
    /// Event position in the custom node's local layout coordinates.
    pub local_point: LayoutPoint,
    /// Result from the custom object's hit test at `local_point`.
    pub hit_result: CustomHitResult,
    /// Whether this event is being delivered to the node that captured its pointer.
    pub captured: bool,
}

impl CustomPointerEvent {
    /// Pointer identity for contact events; scroll and magnify events have no
    /// pointer lifecycle identity.
    pub fn pointer_id(&self) -> Option<PointerId> {
        match &self.event {
            PointerEvent::Down { pointer_id, .. }
            | PointerEvent::Move { pointer_id, .. }
            | PointerEvent::Up { pointer_id, .. }
            | PointerEvent::Cancel { pointer_id, .. } => Some(*pointer_id),
            PointerEvent::Scroll { .. } | PointerEvent::Magnify { .. } => None,
        }
    }
}

/// Result of custom event handling.
#[derive(Debug, Clone)]
pub struct CustomEventResult {
    /// If `true` the event was consumed and should not propagate further.
    pub handled: bool,
    /// Zero or more actions to dispatch as a consequence of the event.
    pub actions: Vec<(WidgetId, ActionEnvelope)>,
    /// Actions whose application payload is accompanied by runtime interaction
    /// data. This is the custom-control equivalent of text and viewport input.
    pub input_actions: Vec<(WidgetId, ActionEnvelope, crate::ActionInput)>,
}

impl CustomEventResult {
    /// The event was not consumed.
    pub fn ignored() -> Self {
        Self {
            handled: false,
            actions: Vec::new(),
            input_actions: Vec::new(),
        }
    }

    /// The event was consumed with no resulting actions.
    pub fn consumed() -> Self {
        Self {
            handled: true,
            actions: Vec::new(),
            input_actions: Vec::new(),
        }
    }

    /// The event was consumed and produced actions.
    pub fn consumed_with(actions: Vec<(WidgetId, ActionEnvelope)>) -> Self {
        Self {
            handled: true,
            actions,
            input_actions: Vec::new(),
        }
    }

    /// The event was consumed and produced actions with contextual runtime input.
    pub fn consumed_with_input(
        actions: Vec<(WidgetId, ActionEnvelope, crate::ActionInput)>,
    ) -> Self {
        Self {
            handled: true,
            actions: Vec::new(),
            input_actions: actions,
        }
    }

    /// Requests pointer capture when returned by [`CustomRenderObject::handle_pointer_event`].
    pub fn capture_pointer(self) -> CustomPointerEventResult {
        CustomPointerEventResult {
            result: self,
            capture_pointer: true,
            focus_target: None,
        }
    }
}

impl Default for CustomEventResult {
    fn default() -> Self {
        Self::ignored()
    }
}

/// Result of handling a pointer event, including an optional capture request.
///
/// Keeping pointer capture separate from [`CustomEventResult`] preserves the
/// existing result shape for custom keyboard, text, and accessibility events.
#[derive(Debug, Clone)]
pub struct CustomPointerEventResult {
    /// Whether the event was consumed and any actions it produced.
    pub result: CustomEventResult,
    /// Capture a handled `Down` event and route its `Move`, `Up`, and `Cancel`
    /// events to this node even when they fall outside its bounds.
    pub capture_pointer: bool,
    /// Optional enabled focus target to focus when this object handles a
    /// primary pointer down. This can point to an editable control elsewhere
    /// in the widget tree when the custom surface only supplies pointer input.
    pub focus_target: Option<WidgetId>,
}

/// Direction used to interpret a custom text character's caret and selection
/// geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomTextDirection {
    /// Text advances from left to right.
    LeftToRight,
    /// Text advances from right to left.
    RightToLeft,
    /// Text advances from top to bottom.
    TopToBottom,
    /// Text advances from bottom to top.
    BottomToTop,
}

/// Bounds and direction for one selectable Unicode scalar in a custom text
/// surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomTextCharacterGeometry {
    /// Character bounds in runtime window-layout coordinates, after ancestor
    /// scrolling and transforms. The rectangle also defines the caret edges
    /// and selection highlight area for this character.
    pub bounds: LayoutRect,
    /// Logical text direction within these bounds.
    pub direction: CustomTextDirection,
}

impl CustomPointerEventResult {
    /// The pointer event was not consumed.
    pub fn ignored() -> Self {
        CustomEventResult::ignored().into()
    }

    /// The pointer event was consumed without resulting actions.
    pub fn consumed() -> Self {
        CustomEventResult::consumed().into()
    }

    /// Requests capture of this pointer after a handled `Down` event.
    pub fn capture_pointer(mut self) -> Self {
        self.capture_pointer = true;
        self
    }

    /// Requests focus for an enabled semantic node when this result handles a
    /// primary pointer down. Invalid or disabled targets fall back to the
    /// custom render node's usual focus target.
    pub fn focus_target(mut self, target: WidgetId) -> Self {
        self.focus_target = Some(target);
        self
    }
}

impl Default for CustomPointerEventResult {
    fn default() -> Self {
        Self::ignored()
    }
}

impl From<CustomEventResult> for CustomPointerEventResult {
    fn from(result: CustomEventResult) -> Self {
        Self {
            result,
            capture_pointer: false,
            focus_target: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Trait
// ---------------------------------------------------------------------------

/// Extension point for custom nodes that need to participate in rendering,
/// hit-testing, and event handling.
///
/// Implementors are stored behind `Arc<dyn CustomRenderObject>` so they must
/// be `Send + Sync`.  The trait is object-safe.
pub trait CustomRenderObject: Send + Sync + Debug {
    /// Whether this render object should be treated as runtime-dynamic by the
    /// retained pipeline even when the surrounding widget tree is otherwise
    /// static.
    fn is_runtime_dynamic(&self) -> bool {
        false
    }

    /// Whether this custom render object participates in text input / IME.
    fn accepts_text_input(&self) -> bool {
        self.uses_text_edit_pipeline()
    }

    /// Opts this custom surface into Fission's normalized text-edit pipeline.
    ///
    /// When enabled, keyboard, editing, text-edit, and IME events for this
    /// surface are normalized by Fission's text-edit pipeline and delivered
    /// to [`Self::on_text_edit_result`]. Implementations should also return an
    /// authoritative value from [`Self::editing_value`] and apply each result
    /// synchronously before returning from the callback. Custom objects that
    /// keep handling text events themselves should leave this disabled.
    fn receives_text_edit_results(&self) -> bool {
        false
    }

    /// Returns whether this object can participate in Fission's normalized
    /// text-edit pipeline with a complete value and semantics configuration.
    fn uses_text_edit_pipeline(&self) -> bool {
        self.receives_text_edit_results() && self.text_input_semantics().is_some()
    }

    /// Input configuration used when no semantic text-input ancestor is
    /// present.
    ///
    /// Override this to provide input constraints for a custom text surface.
    /// The default exposes the current value as an editable multiline input.
    /// This does not add a semantic node to the tree; author a semantic text
    /// input separately when the surface needs an accessible label. Returning
    /// `None` opts out of text editing.
    fn text_input_semantics(&self) -> Option<Semantics> {
        if !self.receives_text_edit_results() {
            return None;
        }
        let value = self.editing_value()?;
        Some(Semantics {
            role: Role::TextInput,
            value: Some(value.text),
            focusable: true,
            text_editable: true,
            multiline: true,
            ..Semantics::default()
        })
    }

    /// Hit-test the custom content.
    ///
    /// `local_point` is relative to the top-left corner of the node's layout
    /// rect, before ancestor scroll, transform, or viewport mapping.
    /// `node_rect` is that absolute layout rect in the same untransformed space.
    ///
    /// The default implementation returns a hit whenever the point is inside
    /// `node_rect`.
    fn hit_test(&self, local_point: LayoutPoint, node_rect: LayoutRect) -> CustomHitResult {
        if local_point.x >= 0.0
            && local_point.y >= 0.0
            && local_point.x < node_rect.width()
            && local_point.y < node_rect.height()
        {
            CustomHitResult::inside(None)
        } else {
            CustomHitResult::miss()
        }
    }

    /// Handle an input event targeted at (or bubbling through) this node.
    ///
    /// `node_id` is the IR node that owns this render object.
    /// `event` is the original input event.
    ///
    /// Returning `CustomEventResult { handled: true, .. }` prevents further
    /// propagation through the standard controller chain.
    fn handle_event(
        &self,
        node_id: WidgetId,
        event: &crate::event::InputEvent,
        node_rect: LayoutRect,
    ) -> CustomEventResult {
        let _ = (node_id, event, node_rect);
        CustomEventResult::ignored()
    }

    /// Handle pointer input with its custom hit result and node-local position.
    ///
    /// `node_rect` is the node's visual, axis-aligned bounds after ancestor
    /// scroll, transform, and viewport mapping, in runtime window-layout
    /// coordinates. Use `event.local_point` for geometry in the node's layout
    /// space.
    ///
    /// The default implementation forwards the original event to
    /// [`Self::handle_event`], preserving existing custom render objects.
    fn handle_pointer_event(
        &self,
        node_id: WidgetId,
        event: &CustomPointerEvent,
        node_rect: LayoutRect,
    ) -> CustomPointerEventResult {
        self.handle_event(
            node_id,
            &crate::event::InputEvent::Pointer(event.event.clone()),
            node_rect,
        )
        .into()
    }

    /// Authoritative text, selection, and composition state for a custom text
    /// surface. The runtime publishes it to the platform IME after input and
    /// focus changes. Return `None` when this object does not own editable text.
    fn editing_value(&self) -> Option<TextEditingValue> {
        None
    }

    /// Receives a normalized edit after Fission has applied it to its editing
    /// session. The result carries the complete old and new values, including
    /// selection and composing ranges, together with the source and lifecycle
    /// phase. Selection-only and composition lifecycle transitions are
    /// delivered even when the text is unchanged. Return actions to update
    /// application state from the edit; the runtime dispatches them after the
    /// text controller finishes processing the input event.
    fn on_text_edit_result(
        &self,
        _node_id: WidgetId,
        _result: &TextEditResult,
    ) -> CustomEventResult {
        CustomEventResult::ignored()
    }

    /// Platform IME cursor area for this render object, in runtime window-layout
    /// coordinates. `node_rect` is the visual, axis-aligned bounds after
    /// ancestor scroll, transform, and viewport mapping.
    fn ime_cursor_area(&self, _node_rect: LayoutRect) -> Option<LayoutRect> {
        None
    }

    /// Per-character geometry for an accessible custom text surface.
    ///
    /// Return one entry for each Unicode scalar in `text`, in logical text
    /// order. The returned rectangles must be in runtime window-layout
    /// coordinates, after ancestor scrolling and transforms. AccessKit uses
    /// each rectangle to locate caret positions and selection highlights.
    /// Returning `None` preserves the default geometry lookup from resolved
    /// paragraph layout. Returning `Some` with a different number of entries
    /// is ignored and also preserves that fallback.
    fn accessibility_text_geometry(
        &self,
        _text: &str,
        _node_rect: LayoutRect,
    ) -> Option<Vec<CustomTextCharacterGeometry>> {
        None
    }

    /// Actions to dispatch if this render object loses focus.
    fn blur_actions(&self, _node_id: WidgetId) -> Vec<(WidgetId, ActionEnvelope)> {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Type-erasure helpers for storing in CoreIR
// ---------------------------------------------------------------------------

/// Wrapper that allows `Arc<dyn CustomRenderObject>` to be stored as
/// `Arc<dyn Any + Send + Sync>` inside the dependency-free `fission-ir` crate.
#[derive(Debug, Clone)]
pub struct RenderObjectHolder(pub Arc<dyn CustomRenderObject>);

/// Try to recover an `Arc<dyn CustomRenderObject>` from an
/// `AnyRenderObject` stored in `CoreIR::custom_render_objects`.
///
/// Returns `None` when the erased value is not a `RenderObjectHolder`.
pub fn downcast_render_object(any: &AnyRenderObject) -> Option<&Arc<dyn CustomRenderObject>> {
    any.downcast_ref::<RenderObjectHolder>()
        .map(|holder| &holder.0)
}

/// Widget adapter for a custom render object.
///
/// Most applications should compose the built-in widgets instead of using this
/// low-level extension point. Use `CustomRender` only when a component needs to
/// provide its own lowering, paint, hit-test, or input behavior while still
/// participating in the normal Fission widget tree.
#[derive(Clone)]
pub struct CustomRender {
    debug_tag: String,
    lowerer: Arc<dyn LowerWidget>,
    render_object: Option<Arc<dyn CustomRenderObject>>,
}

impl CustomRender {
    /// Creates a custom-render-backed widget.
    pub fn new(debug_tag: impl Into<String>, lowerer: Arc<dyn LowerWidget>) -> Self {
        Self {
            debug_tag: debug_tag.into(),
            lowerer,
            render_object: None,
        }
    }

    /// Attaches a runtime render object used for paint, hit-testing, and input.
    pub fn with_render_object(mut self, render_object: Arc<dyn CustomRenderObject>) -> Self {
        self.render_object = Some(render_object);
        self
    }
}

impl From<CustomRender> for Widget {
    fn from(widget: CustomRender) -> Self {
        Widget::custom(InternalRenderNode {
            debug_tag: widget.debug_tag,
            lowerer: Some(widget.lowerer),
            render_object: widget.render_object,
        })
    }
}
