use std::sync::Arc;

use fission_core::authoring::LoweringContext;
use fission_core::env::{Env, RuntimeState};
use fission_core::event::{InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent};
use fission_core::ui::widgets::text::{
    rich_text_link_rects, InlineWidgetSpan, RichTextChild, RichTextSpan,
};
use fission_core::ui::{RichText, RichTextRun, Spacer};
use fission_core::{NavigationCommand, Runtime};
use fission_ir::{CoreIR, CoreNode, LayoutOp, Op, Role, Semantics, WidgetId};
use fission_layout::{
    LayoutEngine, LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LineMetric,
    ParagraphSelectionBox, ResolvedParagraphLayout, RichTextInlineBox, TextMeasurer,
};

const LINK_URL: &str = "https://example.com/guide";

#[derive(Debug)]
struct LinkTextMeasurer;

impl TextMeasurer for LinkTextMeasurer {
    fn measure(&self, text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (text.chars().count() as f32 * 10.0, 20.0)
    }

    fn hit_test(&self, text: &str, _: f32, _: Option<f32>, x: f32, _: f32) -> usize {
        text.char_indices()
            .nth((x / 10.0) as usize)
            .map_or(text.len(), |(index, _)| index)
    }

    fn resolve_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        let mut inline_boxes = Vec::new();
        let mut text = String::new();
        for run in runs {
            if run.text.is_empty() {
                if let Some(marker) =
                    fission_ir::op::decode_inline_widget_marker(run.style.font_family.as_deref())
                {
                    inline_boxes.push(RichTextInlineBox {
                        id: marker.id,
                        x: text.len() as f32 * 10.0,
                        y: 15.0 - marker.height,
                        width: marker.width,
                        height: marker.height,
                    });
                }
            }
            text.push_str(&run.text);
        }
        let selection_boxes = text
            .char_indices()
            .map(|(start, character)| ParagraphSelectionBox {
                start_index: start,
                end_index: start + character.len_utf8(),
                line_index: 0,
                rect: LayoutRect::new(start as f32 * 10.0, 0.0, 10.0, 20.0),
            })
            .collect::<Vec<_>>();

        ResolvedParagraphLayout {
            constraint_width: available_width,
            size: LayoutSize::new(text.chars().count() as f32 * 10.0, 20.0),
            lines: vec![LineMetric {
                start_index: 0,
                end_index: text.len(),
                baseline: 15.0,
                height: 20.0,
                width: text.chars().count() as f32 * 10.0,
            }],
            inline_boxes,
            clusters: Vec::new(),
            glyphs: Vec::new(),
            caret_stops: Vec::new(),
            selection_boxes,
            display_breaks: Vec::new(),
        }
    }

    fn resolve_rich_text_annotation_at_point(
        &self,
        _runs: &[fission_ir::op::TextRun],
        _available_width: Option<f32>,
        x: f32,
        y: f32,
        _paragraph_style: fission_ir::op::TextParagraphStyle,
        annotations: &[fission_ir::op::RichTextAnnotation],
    ) -> Option<fission_ir::op::RichTextAnnotation> {
        (50.0..100.0)
            .contains(&x)
            .then(|| {
                annotations
                    .iter()
                    .find(|annotation| annotation.hyperlink.is_some())
            })
            .flatten()
            .filter(|_| (0.0..20.0).contains(&y))
            .cloned()
    }
}

fn linked_text_frame(
    selectable: bool,
) -> (
    CoreIR,
    fission_layout::LayoutSnapshot,
    Arc<dyn TextMeasurer>,
) {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(LinkTextMeasurer);
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, Some(&measurer), None);
    let root = fission_core::internal::lower_widget(
        &RichText::new(vec![
            RichTextRun::new("Read "),
            RichTextRun::new("guide")
                .semantics_identifier("rich-text-guide")
                .hyperlink(fission_ir::Hyperlink::new(LINK_URL)),
        ])
        .selectable(selectable)
        .width(200.0)
        .into(),
        &mut cx,
    );
    cx.set_root(root);
    let input_nodes = fission_core::internal::build_layout_tree(cx.ir(), &env);
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    engine
        .rebuild(&input_nodes)
        .expect("build text layout input");
    let layout = engine
        .compute_layout(&input_nodes, root, LayoutSize::new(220.0, 40.0), &|_| 0.0)
        .expect("layout linked rich text");
    (cx.into_ir(), layout, measurer)
}

fn link_semantics_id(ir: &CoreIR) -> WidgetId {
    ir.nodes
        .iter()
        .find_map(|(id, node)| match &node.op {
            Op::Semantics(semantics)
                if semantics.role == Role::Link
                    && semantics.identifier.as_deref() == Some("rich-text-guide") =>
            {
                Some(*id)
            }
            _ => None,
        })
        .expect("lowered link semantics")
}

#[test]
fn inline_overlays_do_not_turn_virtual_link_semantics_into_layout_children() {
    for selection in [None, Some((1, 11))] {
        let env = Env::default();
        let runtime_state = RuntimeState::default();
        let measurer: Arc<dyn TextMeasurer> = Arc::new(LinkTextMeasurer);
        let rich_text = RichText::from_spans(vec![
            RichTextChild::from(RichTextSpan::new("Read ")),
            RichTextChild::from(InlineWidgetSpan::new(Spacer::default(), 12.0, 24.0).overlay()),
            RichTextChild::from(RichTextSpan::new("the ")),
            RichTextChild::from(
                RichTextSpan::new("guide")
                    .semantics_identifier("rich-text-guide")
                    .hyperlink(fission_ir::Hyperlink::new(LINK_URL)),
            ),
        ]);
        let rich_text = if let Some(range) = selection {
            rich_text.selection_range(range)
        } else {
            rich_text
        };
        let mut cx = LoweringContext::new(&env, &runtime_state, Some(&measurer), None);
        let root = fission_core::internal::lower_widget(&rich_text.into(), &mut cx);
        cx.set_root(root);
        let ir = cx.into_ir();
        let input = fission_core::internal::build_layout_tree(&ir, &env);

        let (paint_id, paint) = ir
            .nodes
            .iter()
            .find(|(_, node)| {
                matches!(node.op, Op::Paint(fission_ir::PaintOp::DrawRichText { .. }))
            })
            .expect("paragraph paint");
        let hyperlink = link_semantics_id(&ir);
        assert_eq!(paint.children.len(), 2);
        assert_eq!(paint.children[1], hyperlink, "link remains in the IR tree");
        let embedded_widget = paint.children[0];
        let paragraph = input.iter().find(|node| node.id == *paint_id).unwrap();
        assert_eq!(paragraph.children_ids, [embedded_widget]);

        let layout = LayoutEngine::new()
            .with_measurer(measurer)
            .compute_layout(&input, root, LayoutSize::new(220.0, 40.0), &|_| 0.0)
            .expect("layout of paragraph with a hyperlink and embedded widget");
        assert_eq!(
            layout.get_node_rect(embedded_widget),
            Some(LayoutRect::new(50.0, -9.0, 12.0, 24.0)),
            "use the generated position, letting the overlay extend outside the line box"
        );
        assert!(layout.get_node_rect(hyperlink).is_none());
        assert_eq!(
            rich_text_link_rects(&ir, &layout, hyperlink),
            Some((*paint_id, vec![LayoutRect::new(90.0, 0.0, 50.0, 20.0)])),
            "native/browser semantics consumers can still project the link from text"
        );
    }
}

fn linked_text_overlay_frame_with_text_input() -> (
    CoreIR,
    fission_layout::LayoutSnapshot,
    Arc<dyn TextMeasurer>,
    WidgetId,
    WidgetId,
) {
    let (mut ir, mut layout, measurer) = linked_text_frame(false);
    let root = ir.root.expect("rich text root");
    let input = WidgetId::explicit("underlying-text-input");
    let overlay_children = ir
        .nodes
        .get(&root)
        .expect("rich text root node")
        .children
        .clone();
    {
        let root_node = ir.nodes.get_mut(&root).expect("rich text root node");
        root_node.op = Op::Layout(LayoutOp::ZStack);
        root_node.children = std::iter::once(input)
            .chain(overlay_children.iter().copied())
            .collect();
    }
    for child in &overlay_children {
        ir.nodes.get_mut(child).expect("root child").parent = Some(root);
    }
    ir.nodes.insert(
        input,
        CoreNode {
            id: input,
            parent: Some(root),
            children: Vec::new(),
            op: Op::Semantics(Semantics {
                role: Role::TextInput,
                value: Some("Read guide".into()),
                focusable: true,
                focus_policy: fission_ir::FocusPolicy::FocusOnPointer,
                text_editable: true,
                multiline: true,
                ..Semantics::default()
            }),
            composite: fission_ir::CompositeStyle::default(),
            hash: 0,
        },
    );
    let root_rect = LayoutRect::new(0.0, 0.0, 220.0, 40.0);
    layout.nodes.insert(
        root,
        LayoutNodeGeometry {
            rect: root_rect,
            content_size: LayoutSize::new(220.0, 40.0),
        },
    );
    layout.nodes.insert(
        input,
        LayoutNodeGeometry {
            rect: root_rect,
            content_size: root_rect.size,
        },
    );
    let paint = ir
        .nodes
        .iter()
        .find_map(|(id, node)| {
            matches!(node.op, Op::Paint(fission_ir::PaintOp::DrawRichText { .. })).then_some(*id)
        })
        .expect("rich text paint node");
    (ir, layout, measurer, input, paint)
}

#[test]
fn unannotated_rich_text_keeps_its_existing_hit_blocking_behavior() {
    let (mut ir, layout, _, input, paint) = linked_text_overlay_frame_with_text_input();
    ir.custom_render_objects.remove(&paint);
    let runtime = Runtime::default();
    let hit = fission_core::hit_test::hit_test_with_scroll(
        &ir,
        &layout,
        &runtime.runtime_state.scroll,
        LayoutPoint::new(20.0, 10.0),
    );
    assert_ne!(
        hit,
        Some(input),
        "plain rich text must not expose a control behind it"
    );
    assert_eq!(hit, Some(paint));
}

#[test]
fn rich_text_overlay_passes_non_link_and_blank_taps_to_underlying_text_input() {
    let (ir, layout, measurer, input, paint) = linked_text_overlay_frame_with_text_input();
    let runtime = Runtime::default();
    let hit = |x| {
        fission_core::hit_test::hit_test_with_scroll(
            &ir,
            &layout,
            &runtime.runtime_state.scroll,
            LayoutPoint::new(x, 10.0),
        )
    };

    assert_eq!(hit(20.0), Some(input), "ordinary text should pass through");
    assert_eq!(
        hit(180.0),
        Some(input),
        "blank overlay space should pass through"
    );
    assert_eq!(
        hit(75.0),
        Some(paint),
        "the linked range remains interactive"
    );

    let tap = |runtime: &mut Runtime, point: LayoutPoint| {
        runtime
            .handle_input(
                InputEvent::Pointer(PointerEvent::Down {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                &ir,
                &layout,
            )
            .expect("pointer down");
        runtime
            .handle_input(
                InputEvent::Pointer(PointerEvent::Up {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                &ir,
                &layout,
            )
            .expect("pointer up");
    };

    for (x, label) in [(20.0, "ordinary text"), (180.0, "blank overlay space")] {
        let mut runtime = Runtime::default().with_measurer(measurer.clone());
        tap(&mut runtime, LayoutPoint::new(x, 10.0));
        assert_eq!(
            runtime.runtime_state.interaction.focused,
            Some(input),
            "a tap on {label} should focus the underlying TextInput"
        );
    }

    let mut runtime = Runtime::default().with_measurer(measurer);
    tap(&mut runtime, LayoutPoint::new(75.0, 10.0));
    assert_eq!(
        runtime.take_pending_navigation(),
        vec![NavigationCommand::Open(fission_ir::Hyperlink::new(
            LINK_URL
        ))],
        "a tap on the annotated hyperlink should still navigate"
    );
}

fn press_link(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &fission_layout::LayoutSnapshot,
    drag_to: Option<LayoutPoint>,
) {
    let point = LayoutPoint::new(75.0, 10.0);

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            ir,
            layout,
        )
        .expect("pointer down");
    if let Some(point) = drag_to {
        runtime
            .handle_input(
                InputEvent::Pointer(PointerEvent::Move {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    modifiers: 0,
                }),
                ir,
                layout,
            )
            .expect("pointer move");
    }
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: Default::default(),
                kind: Default::default(),
                point: drag_to.unwrap_or(point),
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            ir,
            layout,
        )
        .expect("pointer up");
}

#[test]
fn pointer_activation_opens_link_from_rich_text_annotation() {
    for selectable in [false, true] {
        let (ir, layout, measurer) = linked_text_frame(selectable);
        let mut runtime = Runtime::default().with_measurer(measurer);
        press_link(&mut runtime, &ir, &layout, None);
        assert_eq!(
            runtime.take_pending_navigation(),
            vec![NavigationCommand::Open(fission_ir::Hyperlink::new(
                LINK_URL
            ))]
        );
    }
}

#[test]
fn dragging_from_a_selectable_link_selects_instead_of_opening_it() {
    let (ir, layout, measurer) = linked_text_frame(true);
    let mut runtime = Runtime::default().with_measurer(measurer);
    press_link(
        &mut runtime,
        &ir,
        &layout,
        Some(LayoutPoint::new(5.0, 10.0)),
    );
    assert!(runtime.take_pending_navigation().is_empty());
    assert_eq!(
        runtime
            .runtime_state
            .selectable_text
            .selection_range(ir.root.unwrap()),
        Some((0, 7)),
    );
}

#[test]
fn keyboard_focus_and_enter_activate_rich_text_link() {
    let (ir, layout, measurer) = linked_text_frame(false);
    let link = link_semantics_id(&ir);
    assert!(
        fission_core::ui::widgets::text::rich_text_link_rects(&ir, &layout, link).is_some(),
        "the retained link must resolve its visual range in the shaped paragraph"
    );
    let mut runtime = Runtime::default().with_measurer(measurer);

    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Tab,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .expect("tab to the link");
    assert_eq!(runtime.runtime_state.interaction.focused, Some(link));

    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Enter,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .expect("activate focused link");
    assert_eq!(
        runtime.take_pending_navigation(),
        vec![NavigationCommand::Open(fission_ir::Hyperlink::new(
            LINK_URL
        ))]
    );
}
