//! Custom render object trait for custom-render-backed widgets.
//!
//! Allows third-party or application-specific nodes to participate in
//! hit-testing, event handling, and painting without requiring changes to the
//! core IR enum variants.

use crate::action::ActionEnvelope;
use crate::authoring::LowerWidget;
use crate::event::{PointerEvent, PointerId};
use crate::lowering::{IrBuilder, LoweringContext};
use crate::text_editing::{TextEditResult, TextEditingValue};
use crate::ui::node::InternalRenderNode;
use crate::ui::Widget;
use fission_ir::{AnyRenderObject, Hyperlink, Op, Role, Semantics, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect};
use std::sync::Arc;
use std::{fmt::Debug, ops::Range};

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
            forward_touch_to_viewport: false,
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
    /// Forward captured touch lifecycle events to the nearest interactive
    /// viewport. The viewport may claim a drag after its pan threshold; when
    /// that happens the runtime sends this object one `Cancel` and suppresses
    /// the remaining custom pointer events until the physical sequence ends.
    /// This is effective only when returned for a handled touch `Down` that
    /// also requests pointer capture.
    pub forward_touch_to_viewport: bool,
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
    /// Character bounds relative to the custom render owner's top-left before
    /// ancestor scrolling and transforms. The rectangle also defines the caret
    /// edges and selection highlight area for this character.
    pub bounds: LayoutRect,
    /// Logical text direction within these bounds.
    pub direction: CustomTextDirection,
}

/// Semantic role for a range of text exposed by a custom editable surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomTextSemanticRole {
    /// A paragraph of text.
    Paragraph,
    /// A heading with its document outline level, from 1 through 6.
    Heading { level: u8 },
    /// A list container.
    List,
    /// One item within a list.
    ListItem,
    /// A link within the text.
    Link,
    /// A mathematical object within the text.
    Math,
}

/// A structural semantic range within a custom editable text value.
///
/// Ranges use UTF-8 byte offsets into the authoritative editing value. The
/// descriptor contains no text copy: hosts derive its default accessible name
/// from the current value and bounds from
/// [`CustomRenderObject::accessibility_text_geometry`]. `accessible_name`
/// overrides that default for ranges whose stored text is not descriptive.
/// `parent` names another span in the same returned list, allowing nested
/// structures such as a list item containing a link. IDs must remain stable
/// when edits shift a span's range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomTextSemanticSpan {
    /// Stable identity for this span, scoped to the owning editable surface.
    pub id: WidgetId,
    /// Optional stable identifier for accessibility tooling.
    pub identifier: Option<String>,
    /// Optional ID of the containing span.
    pub parent: Option<WidgetId>,
    /// UTF-8 byte range into the current text value.
    pub range: Range<usize>,
    /// Structural role and heading level, when applicable.
    pub role: CustomTextSemanticRole,
    /// Optional accessible name override for this range.
    ///
    /// Math spans require a non-empty accessible name because their source
    /// text is typically an object replacement character.
    pub accessible_name: Option<String>,
    /// Optional destination for a link span.
    pub hyperlink: Option<Hyperlink>,
}

/// Checks that custom text semantic ranges are well-formed and properly nested.
///
/// Ranges must be non-empty UTF-8 character-boundary ranges. IDs are unique,
/// parents must exist and contain their children, and sibling ranges may not
/// overlap. The heading level must be in `1..=6`; math spans need a non-empty
/// accessible name; hyperlink metadata is only valid on link spans. Invalid
/// sets are ignored by host accessibility trees.
pub fn validate_custom_text_semantic_spans(text: &str, spans: &[CustomTextSemanticSpan]) -> bool {
    use std::collections::HashMap;

    let mut by_id = HashMap::with_capacity(spans.len());
    for (index, span) in spans.iter().enumerate() {
        if span.range.start >= span.range.end
            || span.range.end > text.len()
            || !text.is_char_boundary(span.range.start)
            || !text.is_char_boundary(span.range.end)
            || by_id.insert(span.id, index).is_some()
        {
            return false;
        }
        match span.role {
            CustomTextSemanticRole::Heading { level } if !(1..=6).contains(&level) => {
                return false;
            }
            CustomTextSemanticRole::Math => match span.accessible_name.as_deref() {
                Some(name) if !name.trim().is_empty() => {}
                _ => return false,
            },
            CustomTextSemanticRole::Heading { .. }
            | CustomTextSemanticRole::Paragraph
            | CustomTextSemanticRole::List
            | CustomTextSemanticRole::ListItem
            | CustomTextSemanticRole::Link => {}
        }
        if span.hyperlink.is_some() && span.role != CustomTextSemanticRole::Link {
            return false;
        }
    }

    let mut parent_indices = Vec::with_capacity(spans.len());
    for span in spans {
        if let Some(parent_id) = span.parent {
            let Some(parent_index) = by_id.get(&parent_id).copied() else {
                return false;
            };
            let parent = &spans[parent_index];
            if parent.range.start > span.range.start || parent.range.end < span.range.end {
                return false;
            }
            if matches!(span.role, CustomTextSemanticRole::ListItem)
                && !matches!(parent.role, CustomTextSemanticRole::List)
            {
                return false;
            }
            parent_indices.push(Some(parent_index));
        } else if matches!(span.role, CustomTextSemanticRole::ListItem) {
            return false;
        } else {
            parent_indices.push(None);
        }
    }

    let mut state = vec![0_u8; spans.len()];
    let mut path = Vec::new();
    for origin in 0..spans.len() {
        path.clear();
        let mut current = Some(origin);
        while let Some(index) = current {
            match state[index] {
                1 => return false,
                2 => break,
                _ => {
                    state[index] = 1;
                    path.push(index);
                    current = parent_indices[index];
                }
            }
        }
        for index in path.iter().copied() {
            state[index] = 2;
        }
    }

    let mut siblings = spans
        .iter()
        .map(|span| (span.parent, span.range.start, span.range.end))
        .collect::<Vec<_>>();
    siblings.sort_unstable();
    for pair in siblings.windows(2) {
        let (previous_parent, _, previous_end) = pair[0];
        let (current_parent, current_start, _) = pair[1];
        if previous_parent == current_parent && current_start < previous_end {
            return false;
        }
    }

    true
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

    /// Allows the nearest interactive viewport to claim a captured touch drag
    /// after the viewport's normal pan threshold, while preserving custom
    /// handling for taps and movement below that threshold.
    pub fn forward_touch_to_viewport(mut self) -> Self {
        self.forward_touch_to_viewport = true;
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
            forward_touch_to_viewport: false,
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
    /// `event` is the original input event. For keyboard shortcuts match
    /// both press variants via [`crate::event::KeyEvent::as_press`]. If a
    /// press carries host-produced text, use that text once rather than
    /// deriving a second character from the logical key. Text editors can
    /// opt into the normalized edit pipeline instead.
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

    /// Platform IME caret area for this render object, in coordinates local to
    /// the render object's layout bounds. `node_rect` is the untransformed
    /// layout rectangle of the owner; the runtime maps the returned rectangle
    /// through ancestor scrolling, transforms, and viewports before sending it
    /// to the platform. The caret is not clipped to ancestor viewports.
    fn ime_cursor_area(&self, _node_rect: LayoutRect) -> Option<LayoutRect> {
        None
    }

    /// Per-character geometry for an accessible custom text surface.
    ///
    /// Return one entry for each Unicode scalar in `text`, in logical text
    /// order. Each rectangle is local to the render object's layout bounds,
    /// with its origin at the owner's top-left. Hosts map each rectangle
    /// through ancestor scrolling, transforms, and viewports, then clip it to
    /// visible ancestors before exposing caret positions and selection
    /// highlights to accessibility services. The `node_rect` argument is the
    /// untransformed layout rectangle of the owner and can be used to scale
    /// local content coordinates to the owner's layout size.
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

    /// Structural semantics for UTF-8 byte ranges in a custom editable text
    /// value. Hosts derive each range's default label and bounds from `text`
    /// and the existing per-character geometry, preserving one authoritative
    /// editable value and the current selection/IME state. `accessible_name`
    /// overrides the label when the source range is not descriptive. Return
    /// stable span IDs when edits shift ranges. Invalid or overlapping ranges
    /// are ignored as a set.
    fn accessibility_text_semantic_spans(
        &self,
        _text: &str,
    ) -> Option<Vec<CustomTextSemanticSpan>> {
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
    semantics: Option<Semantics>,
}

impl CustomRender {
    /// Creates a custom-render-backed widget.
    pub fn new(debug_tag: impl Into<String>, lowerer: Arc<dyn LowerWidget>) -> Self {
        Self {
            debug_tag: debug_tag.into(),
            lowerer,
            render_object: None,
            semantics: None,
        }
    }

    /// Attaches a runtime render object used for paint, hit-testing, and input.
    pub fn with_render_object(mut self, render_object: Arc<dyn CustomRenderObject>) -> Self {
        self.render_object = Some(render_object);
        self
    }

    /// Exposes semantics for this surface *inside* the custom render wrapper.
    ///
    /// To make the surface a keyboard focus stop, set `semantics.focusable`
    /// and provide an accessible label. Keyboard routing can then reach the
    /// custom render object through the normal focus ancestry. An outside
    /// `SemanticsRegion` describes its own region and does not forward input
    /// down the subtree.
    ///
    /// The semantic node's identity is derived from the wrapper. Give the
    /// lowerer a stable [`LowerWidget::widget_id`] when this surface can move.
    /// The semantic node does not replace the render owner's identity or the
    /// content already emitted by the lowerer. Do not opt in if that content
    /// already has a semantic focus target for this surface.
    pub fn with_semantics(mut self, semantics: Semantics) -> Self {
        self.semantics = Some(semantics);
        self
    }
}

#[derive(Debug)]
struct SemanticRenderLowerer {
    lowerer: Arc<dyn LowerWidget>,
    semantics: Semantics,
}

impl LowerWidget for SemanticRenderLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        let owner = cx
            .current_identity_scope()
            .expect("custom render lowering runs inside its wrapper's identity scope");
        // Use a fixed sub-identity without consuming an allocation from the
        // lowerer's node sequence. Its existing content IDs remain unchanged.
        let semantic_id = WidgetId::derived(owner.as_u128(), &[0x4355_5354, 0x5345_4d41]);
        let child = self.lowerer.lower_dyn(cx);
        let mut builder = IrBuilder::new(semantic_id, Op::Semantics(self.semantics.clone()));
        builder.add_child(child);
        builder.build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        self.lowerer.widget_id()
    }

    fn stable_key(&self) -> u64 {
        self.lowerer.stable_key()
    }

    fn children(&self) -> Vec<&Widget> {
        self.lowerer.children()
    }
}

impl From<CustomRender> for Widget {
    fn from(widget: CustomRender) -> Self {
        let lowerer: Arc<dyn LowerWidget> = match widget.semantics {
            Some(semantics) => Arc::new(SemanticRenderLowerer {
                lowerer: widget.lowerer,
                semantics,
            }),
            None => widget.lowerer,
        };
        Widget::custom(InternalRenderNode {
            debug_tag: widget.debug_tag,
            lowerer: Some(lowerer),
            render_object: widget.render_object,
        })
    }
}

#[cfg(test)]
mod text_semantic_span_tests {
    use super::*;

    #[test]
    fn validates_nested_utf8_ranges_and_rejects_bad_boundaries_and_siblings() {
        let paragraph_id = WidgetId::explicit("span-test-paragraph");
        let list_id = WidgetId::explicit("span-test-list");
        let item_id = WidgetId::explicit("span-test-item");
        let link_id = WidgetId::explicit("span-test-link");
        let text = "Aé🙂 link";
        let list_start = text.find("link").unwrap_or(0);
        let spans = vec![
            CustomTextSemanticSpan {
                id: paragraph_id,
                identifier: None,
                parent: None,
                range: 0..text.len(),
                role: CustomTextSemanticRole::Paragraph,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: list_id,
                identifier: None,
                parent: Some(paragraph_id),
                range: list_start..text.len(),
                role: CustomTextSemanticRole::List,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: item_id,
                identifier: None,
                parent: Some(list_id),
                range: list_start..text.len(),
                role: CustomTextSemanticRole::ListItem,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: link_id,
                identifier: None,
                parent: Some(item_id),
                range: list_start..text.len(),
                role: CustomTextSemanticRole::Link,
                accessible_name: None,
                hyperlink: Some(Hyperlink::new("https://example.com")),
            },
        ];
        assert!(validate_custom_text_semantic_spans(text, &spans));

        let mut bad_boundary = spans.clone();
        bad_boundary[1].range = 2..text.len();
        assert!(!validate_custom_text_semantic_spans(text, &bad_boundary));

        let mut overlapping_siblings = spans.clone();
        overlapping_siblings.push(CustomTextSemanticSpan {
            id: WidgetId::explicit("span-test-overlap"),
            identifier: None,
            parent: Some(paragraph_id),
            range: list_start + 1..text.len(),
            role: CustomTextSemanticRole::Heading { level: 2 },
            accessible_name: None,
            hyperlink: None,
        });
        assert!(!validate_custom_text_semantic_spans(
            text,
            &overlapping_siblings
        ));

        let mut cycle = spans;
        for span in &mut cycle {
            span.range = 0..text.len();
        }
        cycle[0].parent = Some(link_id);
        assert!(!validate_custom_text_semantic_spans(text, &cycle));
    }

    #[test]
    fn math_semantics_require_an_accessible_name() {
        let text = "\u{fffc}";
        let mut span = CustomTextSemanticSpan {
            id: WidgetId::explicit("span-test-math"),
            identifier: None,
            parent: None,
            range: 0..text.len(),
            role: CustomTextSemanticRole::Math,
            accessible_name: None,
            hyperlink: None,
        };

        assert!(!validate_custom_text_semantic_spans(
            text,
            std::slice::from_ref(&span)
        ));

        span.accessible_name = Some("  ".into());
        assert!(!validate_custom_text_semantic_spans(
            text,
            std::slice::from_ref(&span)
        ));

        span.accessible_name = Some("x squared".into());
        assert!(validate_custom_text_semantic_spans(text, &[span]));
    }
}
