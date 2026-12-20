use super::TextInputController;
use crate::input::ControllerContext;
use fission_ir::Op;
use fission_ir::WidgetId;
use std::borrow::Cow;

impl TextInputController {
    /// Resolves the text byte offset beneath a viewport pointer without
    /// changing the retained caret or selection.
    pub(crate) fn pointer_text_offset(
        ctx: &ControllerContext,
        input_id: WidgetId,
        point: fission_layout::LayoutPoint,
    ) -> Option<usize> {
        let semantics = match &ctx.ir.nodes.get(&input_id)?.op {
            Op::Semantics(semantics) if semantics.supports_text_editing() => semantics,
            _ => return None,
        };
        let (scroll_id, text_op_id, direction) =
            Self::find_scroll_container_and_text_op(ctx.ir, input_id)?;
        let scroll_geometry = ctx.layout.get_node_geometry(scroll_id)?;
        let measurer = ctx.measurer?;
        let value = semantics.value.as_deref().unwrap_or_default();
        let editing_state = ctx.text_edit.get(input_id);
        let source_value = editing_state
            .filter(|state| state.pending_model_sync || state.platform_composing.is_some())
            .map(|state| Cow::Owned(state.committed_text()))
            .unwrap_or(Cow::Borrowed(value));
        let display_value = editing_state
            .filter(|state| state.preedit.is_some())
            .map(|state| Cow::Owned(state.display_text().0))
            .unwrap_or_else(|| {
                Self::editor_fold_projection(ctx, input_id, source_value.as_ref())
                    .map(|projection| Cow::Owned(projection.display_text().to_owned()))
                    .unwrap_or_else(|| Cow::Borrowed(source_value.as_ref()))
            });
        let metric_text = if semantics.masked {
            Cow::Owned(Self::mask_text_for_metrics(&display_value))
        } else {
            Cow::Borrowed(display_value.as_ref())
        };
        let local_point =
            Self::text_local_point_from_screen(ctx, scroll_id, direction, scroll_geometry, point);
        let display_offset = Self::hit_test_text(
            measurer,
            ctx.layout,
            ctx.ir,
            input_id,
            text_op_id,
            semantics.masked,
            metric_text.as_ref(),
            scroll_geometry,
            local_point.x,
            local_point.y,
        )
        .min(metric_text.len());
        let display_offset = floor_char_boundary(metric_text.as_ref(), display_offset);
        let mut source_offset = if semantics.masked {
            Self::source_byte_offset_from_masked(
                display_value.as_ref(),
                metric_text.as_ref(),
                display_offset,
            )
        } else {
            display_offset
        };

        // A preedit string is visible but is not part of the committed source
        // value. Map positions after it back to the original range and map
        // positions inside it to the start of that range.
        if let Some(preedit) = editing_state.and_then(|state| state.preedit.as_ref()) {
            let preedit_start = preedit.range.0.min(source_value.len());
            let preedit_end = preedit.range.1.min(source_value.len()).max(preedit_start);
            let display_end = preedit_start + preedit.text.len();
            source_offset = if source_offset <= preedit_start {
                source_offset
            } else if source_offset < display_end {
                preedit_start
            } else {
                source_offset
                    .saturating_sub(preedit.text.len())
                    .saturating_add(preedit_end - preedit_start)
            };
        } else if !semantics.masked {
            source_offset = Self::display_offset_to_source(
                ctx,
                input_id,
                source_value.as_ref(),
                source_offset,
                crate::TextAffinity::Downstream,
            );
        }

        Some(floor_char_boundary(
            source_value.as_ref(),
            source_offset.min(source_value.len()),
        ))
    }
}

fn floor_char_boundary(value: &str, mut offset: usize) -> usize {
    while offset > 0 && !value.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{
        ContextMenuState, GestureState, InteractionStateMap, ScrollStateMap,
        SelectableTextStateMap, TextEditStateMap,
    };
    use crate::input::{viewport::ViewportStateMap, TextEditingConvention};
    use crate::ActionInput;
    use fission_ir::op::{Color, LayoutOp, PaintOp};
    use fission_ir::{FlexDirection, Role, Semantics};
    use fission_layout::{
        LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot, LineMetric,
        TextMeasurer,
    };
    use std::sync::Arc;

    struct FixedTextMeasurer;

    impl TextMeasurer for FixedTextMeasurer {
        fn measure(&self, text: &str, _font_size: f32, _width: Option<f32>) -> (f32, f32) {
            (text.len() as f32 * 10.0, 20.0)
        }

        fn hit_test(
            &self,
            text: &str,
            _font_size: f32,
            _width: Option<f32>,
            x: f32,
            _y: f32,
        ) -> usize {
            ((x.max(0.0) / 10.0).floor() as usize).min(text.len())
        }

        fn get_line_metrics(
            &self,
            text: &str,
            _font_size: f32,
            _width: Option<f32>,
        ) -> Vec<LineMetric> {
            vec![LineMetric {
                start_index: 0,
                end_index: text.len(),
                baseline: 15.0,
                height: 20.0,
                width: text.len() as f32 * 10.0,
            }]
        }
    }

    fn text_input_ir(value: &str) -> (fission_ir::CoreIR, WidgetId, WidgetId) {
        let input_id = WidgetId::explicit("pointer-hover.input");
        let scroll_id = WidgetId::explicit("pointer-hover.scroll");
        let text_id = WidgetId::explicit("pointer-hover.text");
        let mut ir = fission_ir::CoreIR::default();
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawText {
                text: value.into(),
                size: 16.0,
                color: Color::WHITE,
                underline: false,
                locale: None,
                wrap: false,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        ir.add_node(
            scroll_id,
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
                flex_shrink: 1.0,
            }),
            vec![text_id],
        );
        ir.add_node(
            input_id,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                value: Some(value.into()),
                text_editable: true,
                ..Semantics::default()
            }),
            vec![scroll_id],
        );
        ir.set_root(input_id);
        (ir, input_id, scroll_id)
    }

    fn geometry(rect: LayoutRect) -> LayoutNodeGeometry {
        LayoutNodeGeometry {
            rect,
            content_size: rect.size,
        }
    }

    #[test]
    fn text_pointer_hit_test_returns_a_utf8_boundary_without_changing_caret() {
        let value = "a🦀b";
        let (ir, input_id, scroll_id) = text_input_ir(value);
        let mut layout = LayoutSnapshot::new(LayoutSize::new(200.0, 100.0));
        layout
            .nodes
            .insert(input_id, geometry(LayoutRect::new(10.0, 20.0, 100.0, 24.0)));
        layout.nodes.insert(
            scroll_id,
            geometry(LayoutRect::new(10.0, 20.0, 100.0, 24.0)),
        );

        let mut text_edit = TextEditStateMap::default();
        let mut selectable_text = SelectableTextStateMap::default();
        let mut context_menu = ContextMenuState::default();
        let mut interaction = InteractionStateMap::default();
        let mut scroll = ScrollStateMap::default();
        let viewport = ViewportStateMap::default();
        let mut gesture = GestureState::default();
        let measurer: Arc<dyn TextMeasurer> = Arc::new(FixedTextMeasurer);
        let ctx = ControllerContext {
            ir: &ir,
            layout: &layout,
            text_edit: &mut text_edit,
            selectable_text: &mut selectable_text,
            context_menu: &mut context_menu,
            interaction: &mut interaction,
            scroll: &mut scroll,
            viewport: &viewport,
            gesture: &mut gesture,
            editing_convention: TextEditingConvention::Standard,
            current_time: 0,
            clipboard: None,
            measurer: Some(&measurer),
            dispatched_actions: Vec::<(WidgetId, crate::ActionEnvelope, ActionInput)>::new(),
        };

        let offset =
            TextInputController::pointer_text_offset(&ctx, input_id, LayoutPoint::new(30.0, 24.0))
                .expect("text hit test should resolve");

        assert_eq!(offset, 1, "offset must not point into the crab grapheme");
        assert!(
            text_edit.states.is_empty(),
            "hover must not create edit state"
        );
    }
}
