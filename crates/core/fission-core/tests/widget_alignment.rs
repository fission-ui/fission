use fission_core::authoring::LoweringContext;
use fission_core::env::{Env, RuntimeState};
use fission_core::internal::build_layout_tree;
use fission_core::ui::widgets::text::{InlineWidgetSpan, RichTextChild, RichTextSpan};
use fission_core::ui::{
    Button, ButtonVariant, Checkbox, Container, LazyColumn, LazyColumnBuilder, Positioned, Radio,
    RichText, Row, Scroll, SemanticsRegion, Slider, Spacer, Text, Widget, ZStack,
};
use fission_ir::op::{FlexDirection, Length};
use fission_ir::{CoreIR, LayoutOp, Op, Role, WidgetId};
use fission_layout::{
    LayoutEngine, LayoutSize, RichTextInlineBox, RichTextLayoutInfo, TextMeasurer,
};
use std::collections::HashMap;
use std::sync::Arc;

struct SimpleMeasurer;

impl TextMeasurer for SimpleMeasurer {
    fn measure(&self, text: &str, _font_size: f32, available_width: Option<f32>) -> (f32, f32) {
        let char_width = 8.0;
        let line_height = 16.0;
        let width = text.len() as f32 * char_width;
        if let Some(max_w) = available_width {
            if max_w > 0.0 && width > max_w {
                let lines = (width / max_w).ceil();
                return (max_w, lines * line_height);
            }
        }
        (width, line_height)
    }

    fn measure_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        available_width: Option<f32>,
    ) -> (f32, f32) {
        let text: String = runs.iter().map(|r| r.text.clone()).collect();
        self.measure(&text, 16.0, available_width)
    }
}

struct TwentyPointTextMeasurer;

impl TextMeasurer for TwentyPointTextMeasurer {
    fn measure(&self, text: &str, _font_size: f32, available_width: Option<f32>) -> (f32, f32) {
        (
            (text.len() as f32 * 8.0).min(available_width.unwrap_or(f32::MAX)),
            20.0,
        )
    }

    fn measure_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        available_width: Option<f32>,
    ) -> (f32, f32) {
        let width = runs.iter().map(|run| run.text.len()).sum::<usize>() as f32 * 8.0;
        (width.min(available_width.unwrap_or(f32::MAX)), 20.0)
    }
}

struct InlineWidgetMeasurer;

impl TextMeasurer for InlineWidgetMeasurer {
    fn measure(&self, text: &str, _font_size: f32, available_width: Option<f32>) -> (f32, f32) {
        SimpleMeasurer.measure(text, 16.0, available_width)
    }

    fn measure_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        available_width: Option<f32>,
    ) -> (f32, f32) {
        layout_info_size(self.layout_rich_text(runs, available_width))
    }

    fn layout_rich_text(
        &self,
        _runs: &[fission_ir::op::TextRun],
        _available_width: Option<f32>,
    ) -> RichTextLayoutInfo {
        RichTextLayoutInfo {
            width: 72.0,
            height: 20.0,
            inline_boxes: vec![RichTextInlineBox {
                id: 0,
                x: 14.0,
                y: 6.0,
                width: 18.0,
                height: 10.0,
            }],
        }
    }
}

fn layout_info_size(value: RichTextLayoutInfo) -> (f32, f32) {
    (value.width, value.height)
}

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

fn parent_map(ir: &CoreIR) -> HashMap<WidgetId, WidgetId> {
    let mut map = HashMap::new();
    for (id, node) in &ir.nodes {
        for child in &node.children {
            map.insert(*child, *id);
        }
    }
    map
}

fn find_boxes_by_size(ir: &CoreIR, width: f32, height: f32) -> Vec<WidgetId> {
    let mut out = Vec::new();
    for (id, node) in &ir.nodes {
        if let Op::Layout(LayoutOp::Box {
            width: Some(w),
            height: Some(h),
            ..
        }) = &node.op
        {
            if approx_eq(*w, width) && approx_eq(*h, height) {
                out.push(*id);
            }
        }
    }
    out
}

fn layout_from_widget(node: Widget) -> (CoreIR, fission_layout::LayoutSnapshot) {
    layout_from_widget_with_measurer(node, Arc::new(SimpleMeasurer))
}

fn layout_from_widget_with_measurer(
    node: Widget,
    measurer: Arc<dyn TextMeasurer>,
) -> (CoreIR, fission_layout::LayoutSnapshot) {
    layout_from_widget_at_size(node, measurer, LayoutSize::new(200.0, 200.0))
}

fn layout_from_widget_at_size(
    node: Widget,
    measurer: Arc<dyn TextMeasurer>,
    viewport: LayoutSize,
) -> (CoreIR, fission_layout::LayoutSnapshot) {
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let measurer_ref = measurer.clone();

    let mut cx = LoweringContext::new(&env, &runtime_state, Some(&measurer_ref), None);
    let root_id = fission_core::internal::lower_widget(&node, &mut cx);
    cx.set_root(root_id);
    let input_nodes = build_layout_tree(cx.ir(), &env);

    let mut engine = LayoutEngine::new().with_measurer(measurer);
    engine.rebuild(&input_nodes).unwrap();
    let snapshot = engine
        .compute_layout(&input_nodes, root_id, viewport, &|_| 0.0)
        .unwrap();
    (cx.into_ir(), snapshot)
}

fn rect_center(rect: fission_layout::LayoutRect) -> (f32, f32) {
    (
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    )
}

#[test]
fn recipe_button_height_is_a_minimum_for_taller_custom_content() {
    let button_id = WidgetId::explicit("alignment.button.intrinsic-height");
    let button = Button {
        id: Some(button_id),
        child: Some(Text::new("Copy").into()),
        semantics: Some(fission_ir::Semantics {
            role: Role::Button,
            ..Default::default()
        }),
        variant: ButtonVariant::Ghost,
        padding: Some([10.0, 10.0, 8.0, 8.0]),
        ..Default::default()
    };
    let (ir, snapshot) =
        layout_from_widget_with_measurer(button.into(), Arc::new(TwentyPointTextMeasurer));

    let button_rect = snapshot
        .get_node_geometry(button_id)
        .expect("button geometry")
        .rect;
    assert!(
        button_rect.height() >= 36.0,
        "the recipe height must not clip custom padding plus text: {button_rect:?}"
    );

    let text_paint_id = ir
        .nodes
        .values()
        .find_map(|node| match &node.op {
            Op::Paint(fission_ir::PaintOp::DrawText { text, .. }) if text == "Copy" => {
                Some(node.id)
            }
            Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. })
                if runs.iter().any(|run| run.text == "Copy") =>
            {
                Some(node.id)
            }
            _ => None,
        })
        .expect("button text paint");
    let text_parent = ir.nodes[&text_paint_id].parent.expect("text layout parent");
    let text_rect = snapshot
        .get_node_geometry(text_parent)
        .expect("text parent geometry")
        .rect;
    assert!(
        text_rect.width() > 0.0 && text_rect.height() >= 20.0,
        "render queries must observe non-empty text geometry: {text_rect:?}"
    );
}

#[test]
fn percentage_width_button_owns_the_full_painted_and_interactive_row() {
    let button_id = WidgetId::explicit("alignment.button.full-row");
    let button = Button {
        id: Some(button_id),
        child: Some(Text::new("Inbox").into()),
        semantics: Some(fission_ir::Semantics {
            role: Role::Button,
            focusable: true,
            ..Default::default()
        }),
        variant: ButtonVariant::Ghost,
        content_align: fission_core::ui::ButtonContentAlign::Start,
        ..Default::default()
    }
    .width_length(Length::percent(100.0));

    let (_ir, snapshot) = layout_from_widget_at_size(
        button.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(320.0, 100.0),
    );
    let rect = snapshot
        .get_node_geometry(button_id)
        .expect("button semantic geometry")
        .rect;

    assert!(
        approx_eq(rect.width(), 320.0),
        "a 100% button must paint and hit across its available row: {rect:?}"
    );
}

/// Checkbox and radio indicators are sized by the design system's medium icon
/// token, so these tests follow the token rather than a fixed pixel size.
fn indicator_size() -> f32 {
    fission_theme::Tokens::default().sizing.icon_md
}

#[test]
fn checkbox_checkmark_centered() {
    let checkbox = Checkbox {
        checked: true,
        ..Default::default()
    };
    let (ir, snapshot) = layout_from_widget(checkbox.into());
    let parents = parent_map(&ir);

    let check_id = find_boxes_by_size(&ir, 10.0, 10.0)
        .into_iter()
        .next()
        .expect("checkbox check box");
    let mut current = Some(check_id);
    let mut square_id = None;
    while let Some(id) = current {
        if let Op::Layout(LayoutOp::Box {
            width: Some(w),
            height: Some(h),
            ..
        }) = &ir.nodes.get(&id).unwrap().op
        {
            if approx_eq(*w, indicator_size()) && approx_eq(*h, indicator_size()) {
                square_id = Some(id);
                break;
            }
        }
        current = parents.get(&id).copied();
    }
    let square_id = square_id.expect("checkbox square box");

    let square_rect = snapshot.get_node_geometry(square_id).unwrap().rect;
    let check_rect = snapshot.get_node_geometry(check_id).unwrap().rect;

    let (sx, sy) = rect_center(square_rect);
    let (cx, cy) = rect_center(check_rect);

    assert!(
        approx_eq(sx, cx) && approx_eq(sy, cy),
        "checkbox checkmark should be centered"
    );
}

#[test]
fn radio_dot_centered() {
    let radio = Radio {
        checked: true,
        ..Default::default()
    };
    let (ir, snapshot) = layout_from_widget(radio.into());
    let parents = parent_map(&ir);

    let dot_id = find_boxes_by_size(&ir, indicator_size() * 0.5, indicator_size() * 0.5)
        .into_iter()
        .next()
        .expect("radio dot box");

    let mut current = Some(dot_id);
    let mut container_id = None;
    while let Some(id) = current {
        if let Op::Layout(LayoutOp::Box {
            width: Some(w),
            height: Some(h),
            ..
        }) = &ir.nodes.get(&id).unwrap().op
        {
            if approx_eq(*w, indicator_size()) && approx_eq(*h, indicator_size()) {
                container_id = Some(id);
                break;
            }
        }
        current = parents.get(&id).copied();
    }

    let container_id = container_id.expect("radio dot container");
    let container_rect = snapshot.get_node_geometry(container_id).unwrap().rect;
    let dot_rect = snapshot.get_node_geometry(dot_id).unwrap().rect;

    let (sx, sy) = rect_center(container_rect);
    let (cx, cy) = rect_center(dot_rect);

    assert!(
        approx_eq(sx, cx) && approx_eq(sy, cy),
        "radio dot should be centered"
    );
}

#[test]
fn rich_text_inline_widget_uses_layout_inline_box_positions() {
    let rich_text = RichText::from_spans(vec![
        RichTextChild::from(RichTextSpan::new("Before ")),
        RichTextChild::from(InlineWidgetSpan::new(
            Spacer {
                width: Some(18.0),
                height: Some(10.0),
                ..Default::default()
            },
            18.0,
            10.0,
        )),
        RichTextChild::from(RichTextSpan::new(" after")),
    ]);

    let (ir, snapshot) =
        layout_from_widget_with_measurer(rich_text.into(), Arc::new(InlineWidgetMeasurer));

    let paint_node = ir
        .nodes
        .iter()
        .find_map(|(id, node)| match &node.op {
            Op::Paint(fission_ir::PaintOp::DrawRichText { .. }) => Some((*id, node)),
            _ => None,
        })
        .expect("rich text paint node");

    assert_eq!(paint_node.1.children.len(), 1);
    let inline_widget_id = paint_node.1.children[0];
    let inline_rect = snapshot
        .get_node_geometry(inline_widget_id)
        .expect("inline widget geometry")
        .rect;

    assert!(approx_eq(inline_rect.x(), 14.0));
    assert!(approx_eq(inline_rect.y(), 6.0));
    assert!(approx_eq(inline_rect.width(), 18.0));
    assert!(approx_eq(inline_rect.height(), 10.0));
}

#[test]
fn slider_semantics_and_track_fill_the_declared_width() {
    let slider_id = WidgetId::explicit("alignment.slider");
    let slider = Container::new(Row {
        children: vec![Container::new(Slider {
            id: Some(slider_id),
            value: 0.5,
            ..Default::default()
        })
        .width(160.0)
        .into()],
        ..Default::default()
    })
    .width(200.0)
    .height(40.0);
    let (ir, snapshot) = layout_from_widget_at_size(
        slider.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(800.0, 200.0),
    );

    let semantics = ir.nodes.get(&slider_id).expect("slider semantics node");
    assert!(matches!(
        semantics.op,
        Op::Semantics(ref semantics) if semantics.role == Role::Slider
    ));
    let slider_rect = snapshot
        .get_node_geometry(slider_id)
        .expect("slider geometry")
        .rect;
    let visual_id = *semantics.children.first().expect("slider visual root");
    let visual_rect = snapshot
        .get_node_geometry(visual_id)
        .expect("slider visual geometry")
        .rect;

    assert!(
        approx_eq(slider_rect.width(), 160.0),
        "slider should fill its 160 point container: {slider_rect:?}"
    );
    assert!(
        approx_eq(visual_rect.width(), 160.0) && approx_eq(visual_rect.height(), indicator_size()),
        "slider visual should fill the track width at thumb height: {visual_rect:?}"
    );
}

#[test]
fn slider_semantics_fill_a_clamped_typed_width_inside_a_row() {
    let slider_id = WidgetId::explicit("alignment.typed-slider");
    let slider = Container::new(Row {
        children: vec![
            Text::new("Slider:").into(),
            Container::new(Slider {
                id: Some(slider_id),
                value: 0.5,
                ..Default::default()
            })
            .width_length(Length::clamp(
                Length::points(220.0),
                Length::percent(100.0),
                Length::points(420.0),
            ))
            .into(),
            Text::new("50").into(),
        ],
        ..Default::default()
    })
    .width(800.0)
    .height(40.0);
    let (ir, snapshot) = layout_from_widget_at_size(
        slider.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(800.0, 200.0),
    );

    assert!(matches!(
        ir.nodes.get(&slider_id).map(|node| &node.op),
        Some(Op::Semantics(semantics)) if semantics.role == Role::Slider
    ));
    let slider_rect = snapshot
        .get_node_geometry(slider_id)
        .expect("typed slider geometry")
        .rect;
    assert!(
        approx_eq(slider_rect.width(), 420.0),
        "slider should fill the clamped typed width: {slider_rect:?}"
    );
}

#[test]
fn slider_semantics_include_an_accessible_name_and_label_relation() {
    let slider_id = WidgetId::explicit("alignment.named-slider");
    let label_id = WidgetId::explicit("alignment.zoom-label");
    let slider = Slider {
        id: Some(slider_id),
        label: Some("Zoom level".into()),
        labelled_by: vec![label_id],
        ..Default::default()
    };

    let (ir, _) = layout_from_widget(slider.into());
    let semantics = match &ir.nodes.get(&slider_id).expect("slider semantics").op {
        Op::Semantics(semantics) => semantics,
        other => panic!("expected slider semantics, got {other:?}"),
    };
    assert_eq!(semantics.label.as_deref(), Some("Zoom level"));
    assert_eq!(semantics.labelled_by, [label_id]);
}

#[test]
fn lazy_column_builds_only_visible_rows_from_a_large_data_set() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let built_rows = Arc::new(AtomicUsize::new(0));
    let build_counter = built_rows.clone();
    let list = LazyColumn::with_item_builder(26_000, 24.0, move |index| {
        build_counter.fetch_add(1, Ordering::Relaxed);
        Text::new(format!("Row {index}")).into()
    });

    let _ = layout_from_widget_at_size(
        list.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(400.0, 120.0),
    );

    let built = built_rows.load(Ordering::Relaxed);
    assert!(
        built < 100,
        "expected a viewport-sized build, got {built} rows"
    );
    assert!(built < 26_000);
}

#[test]
fn keyed_lazy_column_rows_keep_their_widget_identity_when_reordered() {
    let list_id = WidgetId::explicit("alignment.keyed-lazy-list");
    let build = |rows: Vec<(&'static str, &'static str)>| {
        let keys = rows.clone();
        LazyColumn::with_keyed_item_builder(
            rows.len(),
            24.0,
            move |index| WidgetId::explicit(keys[index].0),
            move |index| Text::new(rows[index].1).into(),
        )
        .id(list_id)
    };
    let paint_id = |list: LazyColumnBuilder| {
        let (ir, _) = layout_from_widget(list.into());
        ir.nodes
            .values()
            .find_map(|node| match &node.op {
                Op::Paint(fission_ir::PaintOp::DrawText { text, .. }) if text == "A" => {
                    Some(node.id)
                }
                Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. })
                    if runs.iter().any(|run| run.text == "A") =>
                {
                    Some(node.id)
                }
                _ => None,
            })
            .expect("row A text node")
    };

    assert_eq!(
        paint_id(build(vec![("row-a", "A"), ("row-b", "B")])),
        paint_id(build(vec![("row-b", "B"), ("row-a", "A")]))
    );
}

#[test]
fn lazy_scroll_region_fills_only_the_space_after_a_fixed_header() {
    let list_id = WidgetId::explicit("alignment.lazy-viewport");
    for count in [1, 26_000] {
        let list = LazyColumn::with_keyed_item_builder(
            count,
            20.0,
            |index| WidgetId::derived(42, &[index as u32]),
            |_| Container::default().height(20.0).into(),
        )
        .id(list_id)
        .semantic_label("Results");
        let panel = fission_core::ui::Column::default()
            .children(vec![Container::default().height(40.0).into(), list.into()]);
        let (ir, layout) = layout_from_widget(panel.into());
        let viewport = layout.get_node_geometry(list_id).unwrap().rect;
        let region = ir.nodes[&list_id].parent.unwrap();
        assert_eq!(layout.get_node_geometry(region).unwrap().rect, viewport);
        assert!(approx_eq(viewport.y(), 40.0), "{count} rows: {viewport:?}");
        assert!(
            approx_eq(viewport.height(), 160.0),
            "{count} rows: {viewport:?}"
        );
        assert!(
            approx_eq(viewport.width(), 200.0),
            "{count} rows: {viewport:?}"
        );
    }
}

#[test]
fn lazy_column_keeps_wide_content_inside_a_horizontal_scroller() {
    let outer_scroll_id = WidgetId::explicit("alignment.outer-horizontal-scroll");
    let list_id = WidgetId::explicit("alignment.wide-lazy-list");
    let list = LazyColumn::with_item_builder(1, 24.0, |_| {
        Container::new(Text::new("Wide row"))
            .width(720.0)
            .height(24.0)
            .into()
    })
    .id(list_id);
    let outer = Scroll {
        id: Some(outer_scroll_id),
        direction: FlexDirection::Row,
        width: Some(320.0),
        height: Some(100.0),
        show_scrollbar: false,
        child: Some(list.into()),
        ..Default::default()
    };

    let (_, snapshot) = layout_from_widget_at_size(
        outer.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(1000.0, 500.0),
    );
    let viewport = snapshot
        .get_node_geometry(outer_scroll_id)
        .expect("horizontal viewport")
        .rect;
    let list_content = snapshot
        .get_node_geometry(list_id)
        .expect("lazy list viewport")
        .rect;

    assert!(approx_eq(viewport.width(), 320.0));
    assert!(
        list_content.width() >= 700.0,
        "wide list content should extend beyond the horizontal viewport: {list_content:?}"
    );
}

#[test]
fn overlay_backdrop_passes_pointer_input_to_registered_anchor() {
    let anchor_id = WidgetId::explicit("alignment.popover-sibling-trigger");
    let backdrop_id = WidgetId::explicit("alignment.popover-backdrop");
    let anchor = Button {
        id: Some(anchor_id),
        child: Some(Text::new("Font size").into()),
        on_press: Some(fission_core::ActionEnvelope {
            id: fission_core::ActionId::from_u128(3),
            payload: Vec::new(),
        }),
        semantics: Some(fission_ir::Semantics {
            role: Role::Button,
            ..Default::default()
        }),
        ..Default::default()
    };
    let backdrop = SemanticsRegion {
        id: Some(backdrop_id),
        pointer_passthrough: vec![anchor_id],
        actions: fission_ir::ActionSet {
            entries: vec![fission_ir::ActionEntry {
                trigger: fission_ir::ActionTrigger::Default,
                action_id: 7,
                payload_data: Some(Vec::new()),
            }],
        },
        child: Some(
            Container::new(Spacer::default())
                .width(300.0)
                .height(100.0)
                .into(),
        ),
        ..Default::default()
    };
    let overlay = Positioned {
        left: Some(0.0),
        top: Some(0.0),
        right: Some(0.0),
        bottom: Some(0.0),
        child: Some(backdrop.into()),
        ..Default::default()
    };
    let root = Container::new(ZStack {
        children: vec![anchor.into(), overlay.into()],
        ..Default::default()
    })
    .width(300.0)
    .height(100.0);
    let (ir, snapshot) = layout_from_widget_at_size(
        root.into(),
        Arc::new(SimpleMeasurer),
        LayoutSize::new(300.0, 100.0),
    );
    let anchor_rect = snapshot
        .get_node_geometry(anchor_id)
        .expect("anchor geometry")
        .rect;
    let (x, y) = rect_center(anchor_rect);
    let scroll_map = RuntimeState::default().scroll;

    let hit = fission_core::hit_test::hit_test(
        &ir,
        &snapshot,
        &scroll_map,
        fission_layout::LayoutPoint::new(x, y),
    )
    .expect("pointer hit");
    let parents = parent_map(&ir);
    let mut node_id = Some(hit);
    let mut action_owner = None;
    while let Some(id) = node_id {
        if matches!(
            ir.nodes.get(&id).map(|node| &node.op),
            Some(Op::Semantics(semantics)) if !semantics.actions.entries.is_empty()
        ) {
            action_owner = Some(id);
            break;
        }
        node_id = parents.get(&id).copied();
    }
    assert_eq!(
        action_owner,
        Some(anchor_id),
        "tap should reach the registered trigger action; direct hit={hit:?}, op={:?}",
        ir.nodes.get(&hit).map(|node| &node.op)
    );
}
