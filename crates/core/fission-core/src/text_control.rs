//! Programmatic control of retained editable text sessions.

use crate::{
    RuntimeState, ScrollStateMap, TextEditingValue, TextInputScrollSnapshot, TextRange,
    TextSelection,
};
use fission_ir::{op::FlexDirection, CoreIR, LayoutOp, Op, WidgetId};
use fission_layout::LayoutSnapshot;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextEditingCommand {
    Focus,
    Unfocus,
    SelectAll,
    SetSelection(TextSelection),
    SetValue(TextEditingValue),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextEditingController {
    id: WidgetId,
}

impl TextEditingController {
    pub const fn new(id: WidgetId) -> Self {
        Self { id }
    }

    pub const fn id(self) -> WidgetId {
        self.id
    }

    pub fn value(self, state: &RuntimeState) -> Option<TextEditingValue> {
        state
            .text_edit
            .get(self.id)
            .map(|state| state.editing_value())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextScrollCommand {
    Caret,
    Range(TextRange),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextScrollController {
    id: WidgetId,
}

impl TextScrollController {
    pub const fn new(id: WidgetId) -> Self {
        Self { id }
    }

    pub const fn id(self) -> WidgetId {
        self.id
    }

    pub fn apply(
        self,
        state: &mut RuntimeState,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        command: TextScrollCommand,
    ) -> Result<(), TextControlError> {
        self.apply_changed(state, ir, layout, command).map(|_| ())
    }

    pub(crate) fn apply_changed(
        self,
        state: &mut RuntimeState,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        command: TextScrollCommand,
    ) -> Result<bool, TextControlError> {
        let (scroll_id, text_id, direction) =
            text_scroll_nodes(ir, self.id).ok_or(TextControlError::MissingTextInput(self.id))?;
        let source_index = match command {
            TextScrollCommand::Caret => state
                .text_edit
                .get(self.id)
                .map(|value| value.caret)
                .unwrap_or(0),
            TextScrollCommand::Range(range) => range.end.utf8_offset(),
        };
        let index = scroll_display_index(state, ir, self.id, source_index)?;
        let paragraph = layout
            .get_resolved_paragraph(text_id)
            .ok_or(TextControlError::ParagraphNotResolved(self.id))?;
        let caret = paragraph
            .caret(index, false)
            .ok_or(TextControlError::InvalidRange(self.id))?;
        let viewport = layout
            .get_node_geometry(scroll_id)
            .ok_or(TextControlError::ParagraphNotResolved(self.id))?;
        let current = state.scroll.get_offset(scroll_id);
        let (leading, trailing, viewport_extent, content_extent) = match direction {
            FlexDirection::Row => (
                caret.position.x,
                caret.position.x + 2.0,
                viewport.rect.width(),
                viewport.content_size.width,
            ),
            FlexDirection::Column => (
                caret.position.y,
                caret.position.y + caret.height.max(1.0),
                viewport.rect.height(),
                viewport.content_size.height,
            ),
        };
        let next = reveal_axis(
            current,
            leading..trailing,
            viewport_extent,
            content_extent,
            [0.0, 0.0],
        );
        let mut changed = next != current;
        if changed {
            state.scroll.set_offset(scroll_id, next);
        }
        if direction == FlexDirection::Row {
            let padding = ir
                .nodes
                .get(&self.id)
                .and_then(|node| match &node.op {
                    Op::Semantics(semantics) => semantics.scroll_padding,
                    _ => None,
                })
                .map_or([2.0, 3.0], |padding| [padding[2], padding[3]]);
            changed |= reveal_caret_in_vertical_scroll_ancestors(
                ir,
                layout,
                &mut state.scroll,
                text_id,
                caret.position.y..caret.position.y + caret.height.max(1.0),
                padding,
            );
        }
        changed |= update_text_input_scroll_snapshots(state, ir, layout);
        Ok(changed)
    }
}

pub(crate) fn update_text_input_scroll_snapshots(
    state: &mut RuntimeState,
    ir: &CoreIR,
    layout: &LayoutSnapshot,
) -> bool {
    if ir.scroll_build_dependencies.is_empty() {
        return state.text_input_scroll.retain(|_| false);
    }
    let mut changed = false;
    let mut active_inputs = HashSet::new();
    for (input_id, node) in &ir.nodes {
        let Op::Semantics(semantics) = &node.op else {
            continue;
        };
        if !semantics.supports_text_editing() {
            continue;
        }
        let Some((scroll_id, _, direction)) = text_scroll_nodes(ir, *input_id) else {
            continue;
        };
        if !ir.scroll_build_dependencies.contains(&scroll_id) {
            continue;
        }
        let Some(geometry) = layout.get_node_geometry(scroll_id) else {
            continue;
        };
        let (viewport_extent, content_extent) = match direction {
            FlexDirection::Row => (geometry.rect.width(), geometry.content_size.width),
            FlexDirection::Column => (geometry.rect.height(), geometry.content_size.height),
        };
        changed |= state.text_input_scroll.set(
            *input_id,
            TextInputScrollSnapshot {
                offset: state.scroll.get_offset(scroll_id),
                viewport_extent,
                content_extent,
            },
        );
        active_inputs.insert(*input_id);
    }
    changed |= state
        .text_input_scroll
        .retain(|input_id| active_inputs.contains(&input_id));
    changed
}

/// Programmatic commands use source byte offsets. Layout only knows about
/// visible glyphs, which can be much shorter than the source after folding.
fn scroll_display_index(
    state: &RuntimeState,
    ir: &CoreIR,
    input: WidgetId,
    offset: usize,
) -> Result<usize, TextControlError> {
    let Some(Op::Semantics(semantics)) = ir.nodes.get(&input).map(|node| &node.op) else {
        return Ok(offset);
    };
    let session = state.text_edit.get(input);
    if semantics.masked
        || semantics.ime_preedit_range.is_some()
        || session.is_some_and(|s| s.preedit.is_some() || s.platform_composing.is_some())
    {
        return Ok(offset);
    }
    let configured = ir
        .custom_render_objects
        .get(&input)
        .and_then(crate::ui::widgets::text_input::downcast_text_input_runtime_config)
        .and_then(|config| config.editor.as_ref());
    let folds = match (session, configured) {
        (Some(state), Some(config))
            if state.editor.config_initialized && state.editor.configured_folds == config.folds =>
        {
            &state.editor.folds
        }
        (_, Some(config)) => &config.folds,
        _ => return Ok(offset),
    };
    if !folds.iter().any(|fold| fold.collapsed) {
        return Ok(offset);
    }
    let source = semantics.value.as_deref().unwrap_or_default();
    let Ok(projection) = crate::TextFoldProjection::new(source, folds) else {
        // Invalid fold sets are not projected by the widget either.
        return Ok(offset);
    };
    match projection.source_to_display(source, offset, crate::TextAffinity::Downstream) {
        Ok(crate::TextFoldDisplayOffset::Display(position)) => Ok(position.utf8_offset()),
        _ => Err(TextControlError::InvalidRange(input)),
    }
}

pub(crate) fn text_scroll_nodes(
    ir: &CoreIR,
    root: WidgetId,
) -> Option<(WidgetId, WidgetId, FlexDirection)> {
    let text_id = crate::ui::widgets::text_input::text_input_text_node_id(root);
    if let Some(text_node) = ir.nodes.get(&text_id) {
        // Built-in TextInput owns this stable paint node. A custom suffix or
        // prefix can contain a separate scrollable widget; never use its
        // geometry to place the caret in this input.
        let mut scroll = None;
        let mut parent = text_node.parent;
        while let Some(id) = parent {
            if id == root {
                return scroll.map(|(scroll_id, axis)| (scroll_id, text_id, axis));
            }
            let node = ir.nodes.get(&id)?;
            if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &node.op {
                scroll.get_or_insert((id, *direction));
            }
            parent = node.parent;
        }
        return None;
    }

    // Keep supporting semantic editors that supply their own text scroller.
    let mut stack = vec![(root, None)];
    while let Some((id, enclosing_scroll)) = stack.pop() {
        let Some(node) = ir.nodes.get(&id) else {
            continue;
        };
        let enclosing_scroll = match &node.op {
            Op::Layout(LayoutOp::Scroll { direction, .. }) => Some((id, *direction)),
            _ => enclosing_scroll,
        };
        if let (
            Op::Paint(
                fission_ir::PaintOp::DrawText { .. } | fission_ir::PaintOp::DrawRichText { .. },
            ),
            Some((scroll_id, direction)),
        ) = (&node.op, enclosing_scroll)
        {
            return Some((scroll_id, id, direction));
        }
        stack.extend(node.children.iter().map(|id| (*id, enclosing_scroll)));
    }
    None
}

pub(crate) fn text_input_scroll_node_id(ir: &CoreIR, root: WidgetId) -> Option<WidgetId> {
    let Op::Semantics(semantics) = &ir.nodes.get(&root)?.op else {
        return None;
    };
    if !semantics.supports_text_editing() {
        return None;
    }
    text_scroll_nodes(ir, root).map(|(scroll_id, _, _)| scroll_id)
}

pub(crate) fn scroll_ancestors(
    ir: &CoreIR,
    child: WidgetId,
    direction: FlexDirection,
) -> impl Iterator<Item = WidgetId> + '_ {
    std::iter::successors(ir.nodes.get(&child).and_then(|node| node.parent), |id| {
        ir.nodes.get(id).and_then(|node| node.parent)
    })
    .filter(move |id| {
        matches!(
            ir.nodes.get(id).map(|node| &node.op),
            Some(Op::Layout(LayoutOp::Scroll { direction: axis, .. })) if *axis == direction
        )
    })
}

/// A no-wrap text input scrolls horizontally. Reveal its caret in the vertical
/// document viewport(s) as well, from the innermost to the outermost viewport.
pub(crate) fn reveal_caret_in_vertical_scroll_ancestors(
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    scroll: &mut ScrollStateMap,
    text_id: WidgetId,
    line: std::ops::Range<f32>,
    padding: [f32; 2],
) -> bool {
    let Some(text) = layout.get_node_geometry(text_id) else {
        return false;
    };
    let mut caret_top = text.rect.y() + line.start;
    let height = (line.end - line.start).max(1.0);
    let mut changed = false;
    for id in scroll_ancestors(ir, text_id, FlexDirection::Column) {
        let previous = scroll.get_offset(id);
        let offset = layout.get_node_geometry(id).map_or(previous, |geometry| {
            let local_top = caret_top - geometry.rect.y();
            reveal_axis(
                previous,
                local_top..local_top + height,
                geometry.rect.height(),
                geometry.content_size.height,
                padding,
            )
        });
        if offset != previous {
            scroll.set_offset(id, offset);
            changed = true;
        }
        caret_top -= offset;
    }
    changed
}

fn reveal_axis(
    current: f32,
    caret: std::ops::Range<f32>,
    viewport: f32,
    content: f32,
    [leading_padding, trailing_padding]: [f32; 2],
) -> f32 {
    let leading = leading_padding.max(0.0);
    let trailing = viewport - trailing_padding.max(0.0);
    let offset = if caret.end - current > trailing {
        caret.end - trailing
    } else if caret.start - current < leading {
        caret.start - leading
    } else {
        current
    };
    offset.clamp(0.0, (content - viewport).max(0.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextControlError {
    MissingTextInput(WidgetId),
    InvalidRange(WidgetId),
    ParagraphNotResolved(WidgetId),
}

impl fmt::Display for TextControlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTextInput(id) => write!(formatter, "text input {id} is not in the tree"),
            Self::InvalidRange(id) => {
                write!(formatter, "text input {id} received an invalid range")
            }
            Self::ParagraphNotResolved(id) => {
                write!(formatter, "text input {id} has no resolved paragraph")
            }
        }
    }
}

impl Error for TextControlError {}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextFormController {
    id: String,
}

impl TextFormController {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn validation(&self, ir: &CoreIR) -> TextFormValidation {
        let mut fields = Vec::new();
        let mut invalid = Vec::new();
        for (node_id, node) in &ir.nodes {
            let Op::Semantics(semantics) = &node.op else {
                continue;
            };
            if !semantics.supports_text_editing()
                || semantics.text_form_id.as_deref() != Some(self.id.as_str())
            {
                continue;
            }
            fields.push(*node_id);
            if semantics.validation_state
                == fission_ir::semantics::TextFieldValidationState::Invalid
            {
                invalid.push(*node_id);
            }
        }
        TextFormValidation { fields, invalid }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextFormValidation {
    pub fields: Vec<WidgetId>,
    pub invalid: Vec<WidgetId>,
}

impl TextFormValidation {
    pub fn is_valid(&self) -> bool {
        self.invalid.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_ir::{CompositeStyle, CoreNode, Role, Semantics};
    use fission_layout::{
        LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, ParagraphCaretStop,
        ResolvedParagraphLayout,
    };

    fn text_input(ir: &mut CoreIR, id: WidgetId, value: &str) {
        ir.nodes.insert(
            id,
            CoreNode {
                id,
                parent: None,
                children: Vec::new(),
                op: Op::Semantics(Semantics {
                    role: Role::TextInput,
                    value: Some(value.to_owned()),
                    focusable: true,
                    ..Semantics::default()
                }),
                composite: CompositeStyle::default(),
                hash: 0,
            },
        );
    }

    #[test]
    fn editing_controller_targets_one_stable_widget() {
        let first = WidgetId::explicit("form.first");
        let second = WidgetId::explicit("form.second");
        let mut ir = CoreIR::default();
        text_input(&mut ir, first, "alpha");
        text_input(&mut ir, second, "beta");
        let mut state = RuntimeState::default();
        let controller = TextEditingController::new(first);
        state
            .text_edit
            .sync_from_runtime(first, "alpha", None, None, false);
        state.text_edit.set_caret(first, 5, Some(0));

        assert_eq!(
            controller.value(&state).unwrap().selection_range(),
            TextRange::new("alpha", 0, 5).unwrap()
        );
        assert!(state.text_edit.get(second).is_none());
    }

    #[test]
    fn text_input_finds_nearest_vertical_scroll_ancestor() {
        let outer = WidgetId::explicit("editor.outer-scroll");
        let inner = WidgetId::explicit("editor.inner-scroll");
        let input = WidgetId::explicit("editor.text-input");
        let mut ir = CoreIR::default();
        text_input(&mut ir, input, "editable text");
        ir.add_node(
            inner,
            Op::Layout(LayoutOp::Scroll {
                direction: FlexDirection::Row,
                show_scrollbar: false,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            }),
            vec![input],
        );
        ir.add_node(
            outer,
            Op::Layout(LayoutOp::Scroll {
                direction: FlexDirection::Column,
                show_scrollbar: false,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            }),
            vec![inner],
        );

        assert_eq!(
            scroll_ancestors(&ir, input, FlexDirection::Column).next(),
            Some(outer),
        );
        assert_eq!(
            scroll_ancestors(&ir, input, FlexDirection::Row).next(),
            Some(inner),
        );
    }

    #[test]
    fn programmatic_reveal_uses_projected_offsets_except_during_composition() {
        use crate::ui::widgets::{TextInput, TextInputEditor};
        let id = WidgetId::explicit("folded-scroll");
        let source = "a hidden text b";
        let fold = crate::TextFoldRange::new("body", TextRange::new(source, 2, 13).unwrap(), "…");
        let editor = TextInputEditor::new(id, TextInput::default().value(source)).folds(vec![fold]);
        let env = crate::Env::default();
        let mut state = RuntimeState::default();
        let mut lowering = crate::internal::LoweringContext::new(&env, &state, None, None);
        let root = crate::internal::lower_widget(&editor.into(), &mut lowering);
        lowering.set_root(root);
        let ir = lowering.into_ir();
        assert_eq!(scroll_display_index(&state, &ir, id, 13).unwrap(), 5);
        assert_eq!(scroll_display_index(&state, &ir, id, 14).unwrap(), 6);
        let session = state.text_edit.get_mut_or_default(id);
        session.sync_from_model(source);
        session.set_preedit("x".into(), None);
        assert_eq!(scroll_display_index(&state, &ir, id, 14).unwrap(), 14);
    }

    #[test]
    fn text_input_scroll_snapshot_tracks_programmatic_caret_reveal() {
        let outer = WidgetId::explicit("editor.outer");
        let inner = WidgetId::explicit("editor.inner");
        let horizontal = WidgetId::explicit("editor.horizontal");
        let input = WidgetId::explicit("editor.input");
        let paint = crate::ui::widgets::text_input::text_input_text_node_id(input);
        let suffix_scroll = WidgetId::explicit("editor.suffix-scroll");
        let suffix_paint = WidgetId::explicit("editor.suffix-text");
        let scroll = |direction| {
            Op::Layout(LayoutOp::Scroll {
                direction,
                show_scrollbar: false,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            })
        };
        let text = |value: &str| {
            Op::Paint(fission_ir::PaintOp::DrawText {
                text: value.into(),
                size: 12.0,
                color: fission_ir::op::Color::BLACK,
                underline: false,
                locale: None,
                wrap: false,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            })
        };
        let mut ir = CoreIR::new();
        ir.add_node(paint, text("ab"), Vec::new());
        ir.add_node(suffix_paint, text("status"), Vec::new());
        ir.add_node(
            suffix_scroll,
            scroll(FlexDirection::Column),
            vec![suffix_paint],
        );
        ir.add_node(horizontal, scroll(FlexDirection::Row), vec![paint]);
        ir.add_node(
            input,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                value: Some("ab".into()),
                ..Semantics::default()
            }),
            vec![horizontal, suffix_scroll],
        );
        ir.add_node(inner, scroll(FlexDirection::Column), vec![input]);
        ir.add_node(outer, scroll(FlexDirection::Column), vec![inner]);
        ir.scroll_build_dependencies.insert(horizontal);
        ir.set_root(outer);
        assert_eq!(
            text_scroll_nodes(&ir, input),
            Some((horizontal, paint, FlexDirection::Row))
        );

        let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 100.0));
        for (id, rect, content_size) in [
            (
                outer,
                LayoutRect::new(0.0, 0.0, 40.0, 35.0),
                LayoutSize::new(40.0, 130.0),
            ),
            (
                inner,
                LayoutRect::new(0.0, 50.0, 40.0, 60.0),
                LayoutSize::new(40.0, 205.0),
            ),
            (
                horizontal,
                LayoutRect::new(0.0, 50.0, 40.0, 200.0),
                LayoutSize::new(100.0, 200.0),
            ),
            (
                paint,
                LayoutRect::new(0.0, 50.0, 100.0, 200.0),
                LayoutSize::new(100.0, 200.0),
            ),
        ] {
            layout
                .nodes
                .insert(id, LayoutNodeGeometry { rect, content_size });
        }
        let mut paragraph = ResolvedParagraphLayout::empty(None);
        paragraph.caret_stops.push(ParagraphCaretStop {
            index: 2,
            upstream: false,
            position: LayoutPoint::new(60.0, 130.0),
            height: 10.0,
        });
        layout.paragraphs.insert(paint, paragraph);
        let mut state = RuntimeState::default();
        state
            .text_edit
            .sync_from_runtime(input, "ab", None, None, false);
        state.text_edit.set_caret(input, 2, None);
        let scroll = TextScrollController::new(input);

        assert!(scroll
            .apply_changed(&mut state, &ir, &layout, TextScrollCommand::Caret)
            .unwrap());
        assert_eq!(state.scroll.get_offset(horizontal), 22.0);
        assert_eq!(state.scroll.get_offset(inner), 83.0);
        assert_eq!(state.scroll.get_offset(outer), 75.0);
        assert_eq!(state.scroll.get_offset(suffix_scroll), 0.0);
        assert_eq!(
            state.text_input_scroll.get(input),
            Some(&TextInputScrollSnapshot {
                offset: 22.0,
                viewport_extent: 40.0,
                content_extent: 100.0,
            })
        );
        assert!(!scroll
            .apply_changed(&mut state, &ir, &layout, TextScrollCommand::Caret)
            .unwrap());
    }

    #[test]
    fn form_controller_reports_only_invalid_members_of_its_form() {
        let valid = WidgetId::explicit("account.name");
        let invalid = WidgetId::explicit("account.email");
        let unrelated = WidgetId::explicit("search.query");
        let mut ir = CoreIR::default();
        for (id, form, state) in [
            (
                valid,
                "account",
                fission_ir::semantics::TextFieldValidationState::Valid,
            ),
            (
                invalid,
                "account",
                fission_ir::semantics::TextFieldValidationState::Invalid,
            ),
            (
                unrelated,
                "search",
                fission_ir::semantics::TextFieldValidationState::Invalid,
            ),
        ] {
            text_input(&mut ir, id, "value");
            let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&id).unwrap().op else {
                unreachable!();
            };
            semantics.text_form_id = Some(form.to_owned());
            semantics.validation_state = state;
            if id == invalid {
                semantics.role = Role::ComboBox;
                semantics.text_editable = true;
            }
        }

        let result = TextFormController::new("account").validation(&ir);
        assert_eq!(result.fields.len(), 2);
        assert_eq!(result.invalid, vec![invalid]);
        assert!(!result.is_valid());
    }
}
