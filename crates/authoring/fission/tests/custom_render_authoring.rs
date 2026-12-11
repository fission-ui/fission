use fission::prelude::*;

#[derive(Debug)]
struct SurfaceLowerer;

impl LowerWidget for SurfaceLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        IrBuilder::new(
            cx.next_node_id(),
            Op::Layout(LayoutOp::Box {
                width: Some(120.0),
                height: Some(80.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            }),
        )
        .build(cx)
    }
}

#[derive(Debug)]
struct SurfaceInput;

impl CustomRenderObject for SurfaceInput {
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn editing_value(&self) -> Option<TextEditingValue> {
        Some(TextEditingValue::from_text("draft"))
    }

    fn handle_pointer_event(
        &self,
        _node_id: WidgetId,
        event: &CustomPointerEvent,
        _node_rect: LayoutRect,
    ) -> CustomPointerEventResult {
        if event.hit_result.byte_offset.is_some() {
            CustomEventResult::consumed().capture_pointer()
        } else {
            CustomPointerEventResult::ignored()
        }
    }
}

#[test]
fn authoring_surface_lowers_and_keeps_its_runtime_object() {
    let widget = custom_widget_with_render_object("surface", SurfaceLowerer, SurfaceInput);
    let ir = authoring::lower_widget_to_ir(&widget);

    assert!(!ir.custom_render_objects.is_empty());
}
