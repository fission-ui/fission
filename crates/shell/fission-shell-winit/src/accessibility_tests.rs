use super::*;
use fission_core::{
    Action as FissionAction, ActionId as FissionActionId, ActionRegistry, GlobalState,
    ReducerContext, UpdateTextInput,
};
use fission_ir::{ActionEntry, ActionSet, CoreIR, CoreNode, Op};
use fission_layout::{LayoutNodeGeometry, LayoutPoint, LayoutSize};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[test]
fn accessibility_character_geometry_comes_from_resolved_unicode_clusters() {
    let paragraph = ResolvedParagraphLayout {
        constraint_width: Some(40.0),
        size: LayoutSize::new(40.0, 16.0),
        lines: Vec::new(),
        inline_boxes: Vec::new(),
        clusters: vec![
            fission_layout::ParagraphCluster {
                start_index: 0,
                end_index: 1,
                line_index: 0,
                rect: LayoutRect::new(2.0, 0.0, 5.0, 16.0),
                is_rtl: false,
            },
            fission_layout::ParagraphCluster {
                start_index: 1,
                end_index: 3,
                line_index: 0,
                rect: LayoutRect::new(7.0, 0.0, 9.0, 16.0),
                is_rtl: false,
            },
        ],
        glyphs: Vec::new(),
        caret_stops: Vec::new(),
        selection_boxes: Vec::new(),
        display_breaks: Vec::new(),
    };

    let (positions, widths) =
        paragraph_character_geometry(&paragraph, "aé", fission_ir::op::TextDirection::Ltr);

    assert_eq!(positions, vec![2.0, 7.0]);
    assert_eq!(widths, vec![5.0, 9.0]);
}

#[derive(Debug)]
struct CustomTextGeometryProvider;

impl fission_core::authoring::CustomRenderObject for CustomTextGeometryProvider {
    fn accessibility_text_geometry(
        &self,
        text: &str,
        _node_rect: LayoutRect,
    ) -> Option<Vec<fission_core::authoring::CustomTextCharacterGeometry>> {
        let geometry = [
            (
                2.0,
                1.0,
                5.0,
                12.0,
                fission_core::authoring::CustomTextDirection::LeftToRight,
            ),
            (
                10.0,
                1.0,
                7.0,
                12.0,
                fission_core::authoring::CustomTextDirection::RightToLeft,
            ),
            (
                22.0,
                1.0,
                11.0,
                14.0,
                fission_core::authoring::CustomTextDirection::TopToBottom,
            ),
        ];
        Some(
            text.chars()
                .zip(geometry)
                .map(|(_, (x, y, width, height, direction))| {
                    fission_core::authoring::CustomTextCharacterGeometry {
                        bounds: LayoutRect::new(x, y, width, height),
                        direction,
                    }
                })
                .collect(),
        )
    }
}

#[derive(Debug)]
struct CustomTextSemanticsLowerer {
    render_node: WidgetId,
    semantics_node: WidgetId,
}

impl fission_core::authoring::LowerWidget for CustomTextSemanticsLowerer {
    fn lower_dyn(&self, cx: &mut fission_core::authoring::LoweringContext) -> WidgetId {
        fission_core::authoring::IrBuilder::new(
            self.semantics_node,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                label: Some("Notes".into()),
                value: Some("aé🙂".into()),
                text_selection: Some(("aé".len(), 1)),
                focusable: true,
                text_editable: true,
                ..Semantics::default()
            }),
        )
        .build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        Some(self.render_node)
    }
}

#[test]
fn custom_text_geometry_exposes_character_runs_and_selection_positions() {
    let render_node = WidgetId::explicit("custom-text-geometry-render");
    let semantics_node = WidgetId::explicit("custom-text-geometry-semantics");
    let widget = fission_core::authoring::custom_widget_with_render_object(
        "CustomTextGeometry",
        CustomTextSemanticsLowerer {
            render_node,
            semantics_node,
        },
        CustomTextGeometryProvider,
    );
    let env = fission_core::Env::default();
    let runtime_state = fission_core::RuntimeState::default();
    let mut lowering =
        fission_core::authoring::LoweringContext::new(&env, &runtime_state, None, None);
    let root = fission_core::authoring::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    let mut layout = LayoutSnapshot::new(LayoutSize::new(120.0, 40.0));
    for id in [render_node, semantics_node] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect: LayoutRect::new(10.0, 8.0, 80.0, 24.0),
                content_size: LayoutSize::new(80.0, 24.0),
            },
        );
    }

    let built = build_tree_update(&ir, &layout, &Runtime::default(), 2.0);
    let input = mapped_access_node(&built, semantics_node);
    let run_ids = input.children();
    assert_eq!(run_ids.len(), 3);
    let runs = run_ids
        .iter()
        .map(|run_id| {
            built
                .update
                .nodes
                .iter()
                .find_map(|(id, node)| (id == run_id).then_some(node))
                .expect("custom text run")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        runs.iter()
            .map(|run| run.value().expect("character value"))
            .collect::<Vec<_>>(),
        vec!["a", "é", "🙂"]
    );
    assert_eq!(runs[0].character_lengths(), &[1]);
    assert_eq!(runs[1].character_lengths(), &[2]);
    assert_eq!(runs[2].character_lengths(), &[4]);
    assert_eq!(runs[0].character_positions(), Some(&[0.0][..]));
    assert_eq!(runs[0].character_widths(), Some(&[10.0][..]));
    assert_eq!(runs[1].character_widths(), Some(&[14.0][..]));
    assert_eq!(runs[2].character_widths(), Some(&[28.0][..]));
    assert_eq!(
        runs[0].text_direction(),
        Some(AccessTextDirection::LeftToRight)
    );
    assert_eq!(
        runs[1].text_direction(),
        Some(AccessTextDirection::RightToLeft)
    );
    assert_eq!(
        runs[2].text_direction(),
        Some(AccessTextDirection::TopToBottom)
    );
    let bounds = runs[1].bounds().expect("character bounds");
    assert_eq!(
        (bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        (40.0, 18.0, 54.0, 42.0)
    );

    let selection = *input.text_selection().expect("custom text selection");
    assert_eq!(selection.anchor.node, run_ids[1]);
    assert_eq!(selection.anchor.character_index, 1);
    assert_eq!(selection.focus.node, run_ids[0]);
    assert_eq!(selection.focus.character_index, 1);

    let mut selection_runtime = Runtime::default();
    let semantics = semantics_for(&ir, semantics_node).expect("custom text semantics");
    assert!(set_text_selection(
        &mut selection_runtime,
        &ir,
        &layout,
        semantics_node,
        semantics,
        &selection,
        &built.text_run_map,
    ));
    let editing_state = selection_runtime
        .runtime_state
        .text_edit
        .get(semantics_node)
        .expect("custom text editing state");
    assert_eq!(editing_state.anchor, "aé".len());
    assert_eq!(editing_state.caret, "a".len());
}

#[test]
fn custom_text_character_bounds_follow_viewport_pan_and_partial_clipping() {
    let render_node = WidgetId::explicit("custom-text-pan-render");
    let semantics_node = WidgetId::explicit("custom-text-pan-semantics");
    let widget = fission_core::authoring::custom_widget_with_render_object(
        "CustomTextGeometry",
        CustomTextSemanticsLowerer {
            render_node,
            semantics_node,
        },
        CustomTextGeometryProvider,
    );
    let env = fission_core::Env::default();
    let runtime_state = fission_core::RuntimeState::default();
    let mut lowering =
        fission_core::authoring::LoweringContext::new(&env, &runtime_state, None, None);
    let content = fission_core::authoring::lower_widget(&widget, &mut lowering);
    lowering.set_root(content);
    let mut ir = lowering.into_ir();
    let viewport = WidgetId::explicit("custom-text-pan-viewport");
    ir.add_node(
        viewport,
        Op::Layout(LayoutOp::InteractiveViewport {
            initial_transform: fission_ir::ViewportTransform::default(),
            controlled_transform: None,
            pan_axis: fission_ir::ViewportPanAxis::Both,
            boundary: fission_ir::ViewportBoundary::Unbounded,
            clip: fission_ir::ViewportClip::HardEdge,
            zoom_policy: fission_ir::ViewportZoomPolicy::Disabled,
            min_scale: 1.0,
            max_scale: 8.0,
            friction: 0.0,
            on_interaction_start: None,
            on_interaction_update: None,
            on_interaction_end: None,
        }),
        vec![content],
    );
    ir.set_root(viewport);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(17.0, 20.0));
    for (id, rect) in [
        (viewport, LayoutRect::new(0.0, 0.0, 17.0, 20.0)),
        (render_node, LayoutRect::new(10.0, 8.0, 80.0, 24.0)),
        (semantics_node, LayoutRect::new(10.0, 8.0, 80.0, 24.0)),
    ] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    let mut runtime = Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    runtime.runtime_state.viewport.set_transform(
        viewport,
        fission_ir::ViewportTransform::new(-15.0, -5.0, 1.0),
    );
    let built = build_tree_update(&ir, &layout, &runtime, 1.0);
    let input = mapped_access_node(&built, semantics_node);
    let first_run = built
        .update
        .nodes
        .iter()
        .find_map(|(id, node)| (Some(*id) == input.children().first().copied()).then_some(node))
        .expect("first character run");
    let bounds = first_run.bounds().expect("partially clipped character bounds");
    assert!(bounds.x0 >= 0.0 && bounds.x1 <= 17.0);
    assert!(bounds.y0 >= 0.0 && bounds.y1 <= 20.0);
    assert!(bounds.x0 < bounds.x1);
    assert!(bounds.x1 - bounds.x0 < 5.0);
    let last_run = built
        .update
        .nodes
        .iter()
        .find_map(|(id, node)| (Some(*id) == input.children().get(2).copied()).then_some(node))
        .expect("last character run");
    let bounds = last_run.bounds().expect("clipped character bounds");
    assert_eq!(bounds.x0, bounds.x1);
    assert_eq!(bounds.y0, bounds.y1);
    assert!(bounds.x0 >= 0.0 && bounds.x0 <= 17.0);
    assert!(bounds.y0 >= 0.0 && bounds.y0 <= 20.0);
}

#[derive(Debug)]
struct StructuredTextGeometryProvider;

impl fission_core::authoring::CustomRenderObject for StructuredTextGeometryProvider {
    fn accessibility_text_geometry(
        &self,
        text: &str,
        _node_rect: LayoutRect,
    ) -> Option<Vec<fission_core::authoring::CustomTextCharacterGeometry>> {
        Some(
            text.chars()
                .enumerate()
                .map(|(index, _)| fission_core::authoring::CustomTextCharacterGeometry {
                    bounds: LayoutRect::new(index as f32 * 8.0, 2.0, 8.0, 16.0),
                    direction: fission_core::authoring::CustomTextDirection::LeftToRight,
                })
                .collect(),
        )
    }

    fn accessibility_text_semantic_spans(
        &self,
        text: &str,
    ) -> Option<Vec<fission_core::authoring::CustomTextSemanticSpan>> {
        let heading_start = text.find("Title")?;
        let heading = heading_start..heading_start + "Title".len();
        let list_start = text.find("item link")?;
        let list = list_start..text.len();
        let link_start = text.find("link")?;
        let link = link_start..text.len();
        let paragraph_id = WidgetId::explicit("structured-paragraph");
        let list_id = WidgetId::explicit("structured-list");
        let item_id = WidgetId::explicit("structured-list-item");
        let mut spans = vec![
            fission_core::authoring::CustomTextSemanticSpan {
                id: paragraph_id,
                identifier: Some("structured.paragraph".into()),
                parent: None,
                range: 0..text.len(),
                role: fission_core::authoring::CustomTextSemanticRole::Paragraph,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: WidgetId::explicit("structured-heading"),
                identifier: Some("structured.heading".into()),
                parent: Some(paragraph_id),
                range: heading,
                role: fission_core::authoring::CustomTextSemanticRole::Heading { level: 2 },
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: list_id,
                identifier: Some("structured.list".into()),
                parent: Some(paragraph_id),
                range: list.clone(),
                role: fission_core::authoring::CustomTextSemanticRole::List,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: item_id,
                identifier: Some("structured.list-item".into()),
                parent: Some(list_id),
                range: list,
                role: fission_core::authoring::CustomTextSemanticRole::ListItem,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: WidgetId::explicit("structured-link"),
                identifier: Some("structured.link".into()),
                parent: Some(item_id),
                range: link,
                role: fission_core::authoring::CustomTextSemanticRole::Link,
                accessible_name: None,
                hyperlink: Some(fission_ir::Hyperlink::new("https://example.com/section")),
            },
        ];
        if let Some(math_start) = text.find('\u{fffc}') {
            spans.insert(
                2,
                fission_core::authoring::CustomTextSemanticSpan {
                    id: WidgetId::explicit("structured-math"),
                    identifier: Some("structured.math".into()),
                    parent: Some(paragraph_id),
                    range: math_start..math_start + '\u{fffc}'.len_utf8(),
                    role: fission_core::authoring::CustomTextSemanticRole::Math,
                    accessible_name: Some("x squared plus y squared".into()),
                    hyperlink: None,
                },
            );
        }
        Some(spans)
    }
}

#[derive(Debug)]
struct StructuredTextSemanticsLowerer {
    render_node: WidgetId,
    semantics_node: WidgetId,
    text: String,
}

impl fission_core::authoring::LowerWidget for StructuredTextSemanticsLowerer {
    fn lower_dyn(&self, cx: &mut fission_core::authoring::LoweringContext) -> WidgetId {
        fission_core::authoring::IrBuilder::new(
            self.semantics_node,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                label: Some("Document text".into()),
                value: Some(self.text.clone()),
                text_selection: Some((0, 0)),
                focusable: true,
                text_editable: true,
                ..Semantics::default()
            }),
        )
        .build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        Some(self.render_node)
    }
}

fn build_structured_text_accessibility(text: &str) -> (BuiltTreeUpdate, WidgetId) {
    let render_node = WidgetId::explicit("structured-text-render");
    let semantics_node = WidgetId::explicit("structured-text-input");
    let widget = fission_core::authoring::custom_widget_with_render_object(
        "StructuredText",
        StructuredTextSemanticsLowerer {
            render_node,
            semantics_node,
            text: text.to_owned(),
        },
        StructuredTextGeometryProvider,
    );
    let env = fission_core::Env::default();
    let runtime_state = fission_core::RuntimeState::default();
    let mut lowering =
        fission_core::authoring::LoweringContext::new(&env, &runtime_state, None, None);
    let root = fission_core::authoring::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    let rect = LayoutRect::new(8.0, 6.0, 240.0, 24.0);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    for id in [render_node, semantics_node] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    (
        build_tree_update(&ir, &layout, &Runtime::default(), 1.0),
        semantics_node,
    )
}

#[test]
fn custom_text_semantic_ranges_group_existing_runs_and_follow_insertions() {
    let (initial, input_id) = build_structured_text_accessibility("Title 🙂 item link");
    let (inserted, inserted_input_id) =
        build_structured_text_accessibility("New Title 🙂 item link");
    assert_eq!(input_id, inserted_input_id);

    let span_node = |built: &BuiltTreeUpdate, role| {
        built
            .update
            .nodes
            .iter()
            .find_map(|(id, node)| (node.role() == role).then_some((*id, node)))
            .expect("semantic range node")
    };
    let (paragraph_id, paragraph) = span_node(&initial, AccessRole::Paragraph);
    let (heading_id, heading) = span_node(&initial, AccessRole::Heading);
    let (list_id, list) = span_node(&initial, AccessRole::List);
    let (item_id, item) = span_node(&initial, AccessRole::ListItem);
    let (link_id, link) = span_node(&initial, AccessRole::Link);
    assert!(paragraph.children().contains(&heading_id));
    assert!(paragraph.children().contains(&list_id));
    assert!(list.children().contains(&item_id));
    assert!(item.children().contains(&link_id));
    assert_eq!(heading.level(), Some(2));
    assert_eq!(link.url(), Some("https://example.com/section"));

    let heading_bounds = heading.bounds().expect("heading bounds");
    let inserted_heading = span_node(&inserted, AccessRole::Heading);
    let inserted_heading_bounds = inserted_heading.1.bounds().expect("updated heading bounds");
    assert_eq!(heading_id, inserted_heading.0);
    assert!(inserted_heading_bounds.x0 > heading_bounds.x0);
    assert!(heading_bounds.x1 > heading_bounds.x0);
    assert!(heading_bounds.y1 > heading_bounds.y0);

    for (built, expected_characters) in [(&initial, 17), (&inserted, 21)] {
        assert_eq!(
            built
                .update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == AccessRole::TextRun)
                .count(),
            expected_characters
        );
        assert_eq!(
            built
                .update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == AccessRole::TextInput)
                .count(),
            1
        );
        let input = mapped_access_node(built, input_id);
        let selection = input.text_selection().expect("editable selection");
        let first_run = built
            .text_run_map
            .iter()
            .find_map(|(run_id, position)| (position.scalar_index == 0).then_some(*run_id))
            .expect("first character run");
        assert_eq!(selection.anchor.node, first_run);
        assert_eq!(selection.focus.node, first_run);
    }
}

#[test]
fn custom_text_math_span_exposes_a_named_math_accessibility_node() {
    let (built, input_id) = build_structured_text_accessibility("Title \u{fffc} item link");
    let (math_id, math) = built
        .update
        .nodes
        .iter()
        .find_map(|(id, node)| (node.role() == AccessRole::Math).then_some((*id, node)))
        .expect("math semantic node");

    assert_eq!(math.label(), Some("x squared plus y squared"));
    assert!(mapped_access_node(&built, input_id).children().contains(&math_id));
}

#[test]
fn custom_text_geometry_defaults_to_existing_accessibility_shape() {
    let target = WidgetId::explicit("default-text-geometry");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        target,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            value: Some("text".into()),
            text_selection: Some((1, 2)),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.root = Some(target);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(80.0, 32.0));
    layout.nodes.insert(
        target,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, 80.0, 32.0),
            content_size: LayoutSize::new(80.0, 32.0),
        },
    );

    let built = build_tree_update(&ir, &layout, &Runtime::default(), 1.0);
    let input_id = mapped_access_id(&built, target);
    let input = mapped_access_node(&built, target);
    assert!(input.children().is_empty());
    let selection = input.text_selection().expect("default text selection");
    assert_eq!(selection.anchor.node, input_id);
    assert_eq!(selection.focus.node, input_id);
}

#[test]
fn rich_text_hyperlink_is_exposed_as_a_bounded_accesskit_link() {
    let root = WidgetId::explicit("rich-link-root");
    let paint = WidgetId::explicit("rich-link-paint");
    let link = WidgetId::explicit("rich-link-semantics");
    let hyperlink = fission_ir::Hyperlink::new("https://example.com/guide");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        link,
        Op::Semantics(Semantics {
            role: Role::Link,
            label: Some("docs".into()),
            identifier: Some("docs-link".into()),
            hyperlink: Some(hyperlink.clone()),
            focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    add_node(
        &mut ir,
        paint,
        Op::Paint(fission_ir::PaintOp::DrawRichText {
            runs: vec![fission_ir::op::TextRun {
                text: "Read docs".into(),
                style: fission_ir::op::TextStyle {
                    font_size: 16.0,
                    color: fission_ir::op::Color::BLACK,
                    underline: false,
                    font_family: None,
                    locale: None,
                    font_weight: 400,
                    font_style: fission_ir::op::FontStyle::Normal,
                    line_height: None,
                    letter_spacing: 0.0,
                    background_color: None,
                    typography: Default::default(),
                },
            }],
            display_breaks: Vec::new(),
            paragraph_styles: Vec::new(),
            wrap: true,
            caret_index: None,
            caret_color: None,
            caret_width: None,
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        }),
        vec![link],
    );
    add_node(
        &mut ir,
        root,
        Op::Layout(fission_ir::LayoutOp::Box {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
            aspect_ratio: None,
        }),
        vec![paint],
    );
    ir.root = Some(root);
    ir.custom_render_objects.insert(
        paint,
        Arc::new(vec![fission_ir::op::RichTextAnnotation {
            range: 5..9,
            semantics_label: Some("docs".into()),
            semantics_identifier: Some("docs-link".into()),
            spell_out: None,
            mouse_cursor: Some(fission_ir::op::MouseCursor::Pointer),
            actions: Vec::new(),
            hyperlink: Some(hyperlink.clone()),
        }]),
    );

    let mut layout = LayoutSnapshot::new(LayoutSize::new(160.0, 40.0));
    for (id, rect, content_size) in [
        (
            root,
            LayoutRect::new(0.0, 0.0, 160.0, 40.0),
            LayoutSize::new(160.0, 40.0),
        ),
        (
            paint,
            LayoutRect::new(10.0, 8.0, 100.0, 20.0),
            LayoutSize::new(100.0, 20.0),
        ),
    ] {
        layout
            .nodes
            .insert(id, LayoutNodeGeometry { rect, content_size });
    }
    layout.paragraphs.insert(
        paint,
        ResolvedParagraphLayout {
            constraint_width: Some(100.0),
            size: LayoutSize::new(100.0, 20.0),
            lines: Vec::new(),
            inline_boxes: Vec::new(),
            clusters: Vec::new(),
            glyphs: Vec::new(),
            caret_stops: Vec::new(),
            selection_boxes: vec![fission_layout::ParagraphSelectionBox {
                start_index: 5,
                end_index: 9,
                line_index: 0,
                rect: LayoutRect::new(50.0, 0.0, 40.0, 16.0),
            }],
            display_breaks: Vec::new(),
        },
    );

    let built = build_tree_update(&ir, &layout, &Runtime::default(), 1.0);
    let node = mapped_access_node(&built, link);
    assert_eq!(node.role(), AccessRole::Link);
    assert_eq!(node.url(), Some("https://example.com/guide"));
    assert!(node.supports_action(Action::Click));
    assert_eq!(node.bounds(), Some(Rect::new(60.0, 8.0, 100.0, 24.0)));

    let semantics = match &ir.nodes[&link].op {
        Op::Semantics(semantics) => semantics,
        _ => unreachable!("link semantics node"),
    };
    let mut runtime = Runtime::default();
    assert!(dispatch_semantics_action(
        &mut runtime,
        &ir,
        link,
        semantics,
        ActionTrigger::Default,
        ActionInput::None,
    ));
    assert_eq!(
        runtime.take_pending_navigation(),
        vec![fission_core::NavigationCommand::Open(hyperlink)]
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateField(String);

impl FissionAction for UpdateField {
    fn static_id() -> FissionActionId {
        FissionActionId::from_name("accessibility_tests::UpdateField")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordedContextualEdit {
    change: UpdateTextInput,
    scoped_target: Option<WidgetId>,
}

#[derive(Debug, Default)]
struct TextDispatchState {
    contextual: BTreeMap<(u128, String), RecordedContextualEdit>,
}

impl GlobalState for TextDispatchState {}

fn record_contextual_edit(
    state: &mut TextDispatchState,
    action: UpdateField,
    ctx: &mut ReducerContext<TextDispatchState>,
) {
    let change = if let Some(change) = ctx.input.text_change() {
        change.clone()
    } else {
        let selection = ctx
            .input
            .text_selection_change()
            .expect("contextual text or selection input");
        UpdateTextInput::from_values(
            selection.node_id,
            selection.value.clone(),
            selection.value.clone(),
            selection.source,
            fission_core::TextEditPhase::Selection,
        )
    };
    state.contextual.insert(
        (ctx.input.action_scope_id().unwrap_or_default(), action.0),
        RecordedContextualEdit {
            change,
            scoped_target: ctx.input.scoped_target(),
        },
    );
}

fn text_dispatch_runtime() -> Runtime {
    let mut runtime = Runtime::default();
    runtime
        .add_app_state(Box::new(TextDispatchState::default()))
        .expect("register text dispatch test state");
    let mut registry = ActionRegistry::<TextDispatchState>::new();
    registry.register(
        record_contextual_edit
            as fn(&mut TextDispatchState, UpdateField, &mut ReducerContext<TextDispatchState>),
    );
    runtime.absorb_registry(registry);
    runtime
}

fn contextual_text_semantics(field: &str) -> Semantics {
    Semantics {
        role: Role::TextInput,
        focusable: true,
        value: Some(String::new()),
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::TextChanged,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(UpdateField(field.to_string()).encode()),
            }],
        },
        ..Semantics::default()
    }
}

fn dispatch_set_value_request(
    runtime: &mut Runtime,
    ir: &CoreIR,
    target: WidgetId,
    value: impl Into<Box<str>>,
) -> bool {
    dispatch_set_value_data(
        runtime,
        ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 80.0)),
        target,
        ActionData::Value(value.into()),
    )
}

fn dispatch_set_value_data(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    target: WidgetId,
    data: ActionData,
) -> bool {
    let access_node = NodeId((target.as_u128() as u64).max(2));
    let node_map = HashMap::from([(access_node, target)]);
    let request = ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: access_node,
        data: Some(data),
    };
    dispatch_mapped_accessibility_action(request, runtime, ir, layout, &node_map, &HashMap::new())
}

fn add_scoped_text_input(
    ir: &mut CoreIR,
    target: WidgetId,
    scope_node: WidgetId,
    scope_id: u128,
    semantics: Semantics,
) {
    add_node(ir, target, Op::Semantics(semantics), vec![]);
    add_node(
        ir,
        scope_node,
        Op::Semantics(Semantics {
            action_scope_id: Some(scope_id),
            ..Semantics::default()
        }),
        vec![target],
    );
}

fn add_node(ir: &mut CoreIR, id: WidgetId, op: Op, children: Vec<WidgetId>) {
    ir.nodes.insert(
        id,
        CoreNode {
            id,
            op,
            composite: Default::default(),
            children: children.clone(),
            parent: None,
            hash: 0,
        },
    );
    for child in children {
        ir.nodes.get_mut(&child).unwrap().parent = Some(id);
    }
}

fn mapped_access_id(built: &BuiltTreeUpdate, widget_id: WidgetId) -> NodeId {
    built
        .node_map
        .iter()
        .find_map(|(access_id, mapped)| (*mapped == widget_id).then_some(*access_id))
        .expect("mapped accessibility node")
}

fn mapped_access_node(built: &BuiltTreeUpdate, widget_id: WidgetId) -> &Node {
    let expected = mapped_access_id(built, widget_id);
    built
        .update
        .nodes
        .iter()
        .find_map(|(id, node)| (*id == expected).then_some(node))
        .expect("accessibility node in update")
}

#[test]
fn current_item_semantics_map_to_aria_current_without_marking_selection() {
    let root = WidgetId::explicit("current-item-root");
    let active = WidgetId::explicit("current-item-active");
    let inactive = WidgetId::explicit("current-item-inactive");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        active,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Current section".into()),
            focusable: true,
            current_item: Some(fission_ir::semantics::CurrentItem::Location),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        inactive,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Previous section".into()),
            focusable: true,
            current_item: Some(fission_ir::semantics::CurrentItem::False),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 1 }),
        vec![active, inactive],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &text_dispatch_runtime(),
        1.0,
    );

    let active_node = mapped_access_node(&built, active);
    assert_eq!(active_node.aria_current(), Some(accesskit::AriaCurrent::Location));
    assert_eq!(active_node.is_selected(), None);
    assert_eq!(
        mapped_access_node(&built, inactive).aria_current(),
        Some(accesskit::AriaCurrent::False)
    );
}

#[test]
fn interaction_inert_subtrees_are_absent_from_the_accessibility_tree() {
    let root = WidgetId::explicit("root");
    let inert = WidgetId::explicit("exiting-content");
    let button = WidgetId::explicit("exiting-button");
    let mut ir = CoreIR::default();
    add_node(
        &mut ir,
        button,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Exiting action".into()),
            focusable: true,
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        inert,
        Op::Structural(fission_ir::StructuralOp::InteractionInert { stable_hash: 1 }),
        vec![button],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 2 }),
        vec![inert],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &Runtime::default(),
        1.0,
    );
    assert_eq!(built.update.nodes.len(), 1, "only the host window remains");
    assert!(built.node_map.is_empty());
}

#[test]
fn native_accessibility_tree_contains_only_the_active_responsive_branch() {
    let root = WidgetId::explicit("responsive-root");
    let compact_branch = WidgetId::explicit("compact-branch");
    let compact_input = WidgetId::explicit("compact-input");
    let expanded_branch = WidgetId::explicit("expanded-branch");
    let expanded_input = WidgetId::explicit("expanded-input");
    let input_semantics = || {
        Op::Semantics(Semantics {
            role: Role::TextInput,
            identifier: Some("slide.text.input".into()),
            label: Some("Slide text".into()),
            focusable: true,
            ..Semantics::default()
        })
    };
    let box_op = || {
        Op::Layout(LayoutOp::Box {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
            aspect_ratio: None,
        })
    };

    let mut ir = CoreIR::new();
    ir.add_node(compact_input, input_semantics(), Vec::new());
    ir.add_node(compact_branch, box_op(), vec![compact_input]);
    ir.add_node(expanded_input, input_semantics(), Vec::new());
    ir.add_node(expanded_branch, box_op(), vec![expanded_input]);
    ir.add_node(
        root,
        Op::Layout(LayoutOp::Responsive {
            query: fission_ir::op::ResponsiveQuery::Viewport,
            cases: vec![fission_ir::op::ResponsiveCondition {
                min_width: None,
                max_width: Some(600.0),
            }],
        }),
        vec![compact_branch, expanded_branch],
    );
    ir.set_root(root);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(1_100.0, 700.0));
    for (id, rect) in [
        (root, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_branch, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_input, LayoutRect::new(20.0, 20.0, 320.0, 36.0)),
    ] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }

    let built = build_tree_update(&ir, &layout, &Runtime::default(), 1.0);
    let expanded_access = mapped_access_id(&built, expanded_input);
    assert!(built
        .update
        .nodes
        .iter()
        .any(|(id, _)| *id == expanded_access));
    assert!(!built
        .node_map
        .values()
        .any(|widget_id| *widget_id == compact_input));
}

#[test]
fn derives_button_label_from_descendant_text() {
    let root = WidgetId::from_u128(10);
    let button = WidgetId::from_u128(11);
    let text = WidgetId::from_u128(12);
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        text,
        Op::Paint(PaintOp::DrawText {
            text: "Save".into(),
            size: 14.0,
            color: fission_ir::op::Color::BLACK,
            underline: false,
            locale: None,
            wrap: true,
            caret_index: None,
            caret_color: None,
            caret_width: None,
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        }),
        vec![],
    );
    add_node(
        &mut ir,
        button,
        Op::Semantics(Semantics {
            role: Role::Button,
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: 42,
                    payload_data: Some(Vec::new()),
                }],
            },
            focusable: true,
            ..Semantics::default()
        }),
        vec![text],
    );
    add_node(
        &mut ir,
        root,
        Op::Layout(fission_ir::LayoutOp::Box {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
            aspect_ratio: None,
        }),
        vec![button],
    );
    ir.root = Some(root);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 50.0));
    layout.nodes.insert(
        button,
        LayoutNodeGeometry {
            rect: LayoutRect::new(10.0, 5.0, 80.0, 30.0),
            content_size: LayoutSize::new(80.0, 30.0),
        },
    );
    layout.nodes.insert(
        text,
        LayoutNodeGeometry {
            rect: LayoutRect {
                origin: LayoutPoint::new(12.0, 8.0),
                size: LayoutSize::new(40.0, 20.0),
            },
            content_size: LayoutSize::new(40.0, 20.0),
        },
    );

    let runtime = Runtime::default();
    let update = build_tree_update(&ir, &layout, &runtime, 2.0).update;
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessRole::Button)
        .expect("button node");
    assert_eq!(node.label(), Some("Save"));
    assert!(node.supports_action(Action::Click));
    assert_eq!(node.bounds(), Some(Rect::new(20.0, 10.0, 180.0, 70.0)));
}

#[test]
fn maps_radio_semantics_to_accesskit_radio_button() {
    let semantics = Semantics {
        role: Role::Radio,
        checked: Some(true),
        ..Semantics::default()
    };

    assert_eq!(access_role_for(&semantics), AccessRole::RadioButton);
}

#[test]
fn maps_row_header_semantics_to_accesskit_row_header() {
    let semantics = Semantics {
        role: Role::RowHeader,
        ..Semantics::default()
    };

    assert_eq!(access_role_for(&semantics), AccessRole::RowHeader);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateRange(String);

impl FissionAction for UpdateRange {
    fn static_id() -> FissionActionId {
        FissionActionId::from_name("accessibility_tests::UpdateRange")
    }
}

#[derive(Debug, Default)]
struct RangeDispatchState {
    field: Option<String>,
    changes: Vec<fission_core::RangeSliderChanged>,
}

impl GlobalState for RangeDispatchState {}

fn record_range_change(
    state: &mut RangeDispatchState,
    action: UpdateRange,
    ctx: &mut ReducerContext<RangeDispatchState>,
) {
    state.field = Some(action.0);
    state.changes.push(
        ctx.input
            .range_slider_change()
            .expect("range input")
            .clone(),
    );
}

fn accessible_range_slider() -> (CoreIR, LayoutSnapshot, WidgetId, WidgetId) {
    let range_id = WidgetId::explicit("accessible-range");
    let widget: fission_core::Widget = fission_widgets::RangeSlider {
        id: Some(range_id),
        semantics_identifier: Some("filters.price".into()),
        start: 20.0,
        end: 80.0,
        min: 0.0,
        max: 100.0,
        step: Some(5.0),
        on_change: Some(ActionEnvelope {
            id: UpdateRange::static_id(),
            payload: UpdateRange("price".into()).encode(),
        }),
    }
    .into();
    let env = fission_core::Env::default();
    let runtime = fission_core::RuntimeState::default();
    let mut lowering = fission_core::internal::LoweringContext::new(&env, &runtime, None, None);
    let root = fission_core::internal::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let input = fission_core::internal::build_layout_tree(lowering.ir(), &env);
    let mut engine = fission_layout::LayoutEngine::new();
    engine.rebuild(&input).unwrap();
    let layout = engine
        .compute_layout(&input, root, LayoutSize::new(400.0, 80.0), &|_| 0.0)
        .unwrap();
    let find = |identifier: &str| {
        lowering
            .ir()
            .nodes
            .iter()
            .find_map(|(id, node)| match &node.op {
                Op::Semantics(semantics) if semantics.identifier.as_deref() == Some(identifier) => {
                    Some(*id)
                }
                _ => None,
            })
            .unwrap()
    };
    let start = find("filters.price.start");
    let end = find("filters.price.end");
    (lowering.into_ir(), layout, start, end)
}

fn range_dispatch_runtime() -> Runtime {
    let mut runtime = Runtime::default();
    runtime
        .add_app_state(Box::new(RangeDispatchState::default()))
        .unwrap();
    let mut registry = ActionRegistry::<RangeDispatchState>::new();
    registry.register(
        record_range_change
            as fn(&mut RangeDispatchState, UpdateRange, &mut ReducerContext<RangeDispatchState>),
    );
    runtime.absorb_registry(registry);
    runtime
}

#[test]
fn accesskit_range_thumbs_set_and_increment_with_contextual_input() {
    let (ir, layout, start, end) = accessible_range_slider();
    let runtime = Runtime::default();
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let slider_nodes = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessRole::Slider)
        .map(|(_, node)| node)
        .collect::<Vec<_>>();
    assert_eq!(slider_nodes.len(), 2);
    assert!(slider_nodes.iter().all(|node| {
        node.supports_action(Action::SetValue)
            && node.supports_action(Action::Increment)
            && node.supports_action(Action::Decrement)
    }));

    let mut runtime = range_dispatch_runtime();
    assert!(dispatch_set_value_data(
        &mut runtime,
        &ir,
        &layout,
        start,
        ActionData::NumericValue(35.0),
    ));

    let access_node = NodeId((end.as_u128() as u64).max(2));
    let node_map = HashMap::from([(access_node, end)]);
    assert!(dispatch_mapped_accessibility_action(
        ActionRequest {
            action: Action::Increment,
            target_tree: TreeId::ROOT,
            target_node: access_node,
            data: None,
        },
        &mut runtime,
        &ir,
        &layout,
        &node_map,
        &HashMap::new(),
    ));

    let state = runtime.get_app_state::<RangeDispatchState>().unwrap();
    assert_eq!(state.field.as_deref(), Some("price"));
    assert_eq!(state.changes.len(), 2);
    assert_eq!((state.changes[0].start, state.changes[0].end), (35.0, 80.0));
    assert_eq!(
        state.changes[0].active_thumb,
        fission_core::RangeSliderThumb::Start
    );
    assert_eq!(
        state.changes[0].source,
        fission_core::RangeSliderChangeSource::Accessibility
    );
    assert_eq!((state.changes[1].start, state.changes[1].end), (20.0, 85.0));
    assert_eq!(
        state.changes[1].active_thumb,
        fission_core::RangeSliderThumb::End
    );
}

#[test]
fn text_input_value_prefers_lowered_semantics_over_retained_runtime_buffer() {
    let input = WidgetId::from_u128(20);
    let mut runtime = Runtime::default();
    runtime.runtime_state.text_edit.sync_from_runtime(
        input,
        "Stale retained buffer",
        None,
        None,
        false,
    );

    let semantics = Semantics {
        role: Role::TextInput,
        value: Some("Lowered model value".into()),
        ..Semantics::default()
    };
    assert_eq!(
        semantic_value(&runtime, input, &semantics).as_deref(),
        Some("Lowered model value")
    );

    let fallback_semantics = Semantics {
        role: Role::TextInput,
        ..Semantics::default()
    };
    assert_eq!(
        semantic_value(&runtime, input, &fallback_semantics).as_deref(),
        Some("Stale retained buffer")
    );
}

#[test]
fn editable_combobox_uses_editable_platform_role_and_text_editing_actions() {
    let target = WidgetId::explicit("editable-combobox");
    let mut semantics = contextual_text_semantics("destination");
    semantics.role = Role::ComboBox;
    semantics.text_editable = true;
    semantics.label = Some("Destination".into());
    semantics.value = Some("Lon".into());
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    ir.root = Some(target);
    let mut runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::EditableComboBox)
        .expect("editable combobox accessibility node");
    assert_eq!(node.value().as_deref(), Some("Lon"));
    assert!(node.supports_action(Action::SetValue));
    assert!(node.supports_action(Action::ReplaceSelectedText));

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "London",
    ));
    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let edit = state
        .contextual
        .get(&(0, "destination".into()))
        .expect("combobox text change");
    assert_eq!(edit.change.new_text, "London");
}

#[test]
fn noneditable_combobox_never_exposes_text_editing_actions() {
    let target = WidgetId::explicit("noneditable-combobox");
    let mut semantics = contextual_text_semantics("destination");
    semantics.role = Role::ComboBox;
    semantics.required = true;
    semantics.validation_state = fission_ir::TextFieldValidationState::Invalid;
    semantics.validation_message = Some("Choose a destination".into());
    semantics.expanded = Some(false);
    semantics.has_popup = Some(PopupKind::ListBox);
    semantics.orientation = Some(SemanticOrientation::Vertical);
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    ir.root = Some(target);
    let mut runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::ComboBox)
        .expect("noneditable combobox accessibility node");
    assert!(!node.supports_action(Action::SetValue));
    assert!(!node.supports_action(Action::ReplaceSelectedText));
    assert!(node.is_required());
    assert_eq!(node.invalid(), Some(AccessInvalid::True));
    assert_eq!(node.description(), Some("Choose a destination"));
    assert_eq!(node.is_expanded(), Some(false));
    assert_eq!(node.has_popup(), Some(AccessHasPopup::Listbox));
    assert_eq!(node.orientation(), Some(AccessOrientation::Vertical));
    assert!(
        !node.supports_action(Action::Expand),
        "expanded state must not manufacture an action the widget cannot dispatch"
    );
    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "must-not-dispatch",
    ));
    assert!(runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state")
        .contextual
        .is_empty());
}

#[test]
fn composite_states_and_relationships_map_to_accesskit_nodes() {
    let root = WidgetId::explicit("composite-root");
    let label = WidgetId::explicit("composite-label");
    let description = WidgetId::explicit("composite-description");
    let combo = WidgetId::explicit("composite-combobox");
    let listbox = WidgetId::explicit("composite-listbox");
    let option = WidgetId::explicit("composite-option");
    let dialog = WidgetId::explicit("composite-dialog");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        label,
        Op::Semantics(Semantics {
            role: Role::Text,
            label: Some("Destination".into()),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        description,
        Op::Semantics(Semantics {
            role: Role::Text,
            label: Some("Choose one destination".into()),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        option,
        Op::Semantics(Semantics {
            role: Role::Option,
            label: Some("London".into()),
            selected: Some(true),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        listbox,
        Op::Semantics(Semantics {
            role: Role::ListBox,
            orientation: Some(SemanticOrientation::Vertical),
            ..Semantics::default()
        }),
        vec![option],
    );
    add_node(
        &mut ir,
        combo,
        Op::Semantics(Semantics {
            role: Role::ComboBox,
            label: Some("Destination".into()),
            focusable: true,
            expanded: Some(false),
            has_popup: Some(PopupKind::ListBox),
            controls: vec![listbox],
            labelled_by: vec![label],
            described_by: vec![description],
            active_descendant: Some(option),
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: 1,
                    payload_data: None,
                }],
            },
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        dialog,
        Op::Semantics(Semantics {
            role: Role::Dialog,
            modal: true,
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 1 }),
        vec![label, description, combo, listbox, dialog],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &text_dispatch_runtime(),
        1.0,
    );
    let combo_node = mapped_access_node(&built, combo);
    assert_eq!(combo_node.role(), AccessRole::ComboBox);
    assert_eq!(combo_node.is_expanded(), Some(false));
    assert_eq!(combo_node.has_popup(), Some(AccessHasPopup::Listbox));
    assert!(combo_node.supports_action(Action::Expand));
    assert_eq!(combo_node.controls(), &[mapped_access_id(&built, listbox)]);
    assert_eq!(combo_node.labelled_by(), &[mapped_access_id(&built, label)]);
    assert_eq!(
        combo_node.described_by(),
        &[mapped_access_id(&built, description)]
    );
    assert_eq!(
        combo_node.active_descendant(),
        Some(mapped_access_id(&built, option))
    );
    assert_eq!(
        mapped_access_node(&built, listbox).orientation(),
        Some(AccessOrientation::Vertical)
    );
    assert_eq!(mapped_access_node(&built, option).is_selected(), Some(true));
    assert!(mapped_access_node(&built, dialog).is_modal());
}

#[test]
fn accesskit_set_value_preserves_context_and_edit_geometry_across_fields() {
    let first = WidgetId::explicit("first-field");
    let second = WidgetId::explicit("second-field");
    let first_scope_node = WidgetId::explicit("first-scope");
    let second_scope_node = WidgetId::explicit("second-scope");
    let first_scope = 0xabc;
    let second_scope = 0xdef;
    let first_semantics = contextual_text_semantics("smtp_host");
    let second_semantics = contextual_text_semantics("smtp_port");
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        first,
        first_scope_node,
        first_scope,
        first_semantics.clone(),
    );
    add_scoped_text_input(
        &mut ir,
        second,
        second_scope_node,
        second_scope,
        second_semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        first,
        "greenmail",
    ));
    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        second,
        "3025",
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let first_edit = state
        .contextual
        .get(&(first_scope, "smtp_host".into()))
        .expect("first contextual edit");
    assert_eq!(first_edit.change.node_id, first);
    assert_eq!(first_edit.change.new_text, "greenmail");
    assert_eq!(first_edit.change.new_caret, "greenmail".len());
    assert_eq!(first_edit.change.new_anchor, "greenmail".len());
    assert_eq!(first_edit.scoped_target, Some(first));
    let second_edit = state
        .contextual
        .get(&(second_scope, "smtp_port".into()))
        .expect("second contextual edit");
    assert_eq!(second_edit.change.node_id, second);
    assert_eq!(second_edit.change.new_text, "3025");
    assert_eq!(second_edit.change.new_caret, 4);
    assert_eq!(second_edit.change.new_anchor, 4);
    assert_eq!(second_edit.scoped_target, Some(second));
}

#[test]
fn native_ime_and_accesskit_set_value_share_the_text_edit_contract() {
    let target = WidgetId::explicit("ime-accessibility-parity");
    let scope_node = WidgetId::explicit("ime-accessibility-scope");
    let scope_id = 0x717;
    let semantics = contextual_text_semantics("display_name");
    let mut ir = CoreIR::new();
    add_scoped_text_input(&mut ir, target, scope_node, scope_id, semantics.clone());
    ir.root = Some(scope_node);
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let mut native_runtime = text_dispatch_runtime();
    native_runtime
        .runtime_state
        .interaction
        .set_focused(Some(target));
    native_runtime
        .handle_input(
            InputEvent::Ime(ImeEvent::Commit {
                text: "café".into(),
            }),
            &ir,
            &layout,
        )
        .expect("native IME dispatch");
    let native_edit = native_runtime
        .get_app_state::<TextDispatchState>()
        .and_then(|state| state.contextual.get(&(scope_id, "display_name".into())))
        .cloned()
        .expect("native contextual edit");

    let mut accessibility_runtime = text_dispatch_runtime();
    assert!(dispatch_set_value_request(
        &mut accessibility_runtime,
        &ir,
        target,
        "café",
    ));
    let accessibility_edit = accessibility_runtime
        .get_app_state::<TextDispatchState>()
        .and_then(|state| state.contextual.get(&(scope_id, "display_name".into())))
        .cloned()
        .expect("accessibility contextual edit");

    assert_eq!(
        native_edit.change.node_id,
        accessibility_edit.change.node_id
    );
    assert_eq!(
        native_edit.change.new_text,
        accessibility_edit.change.new_text
    );
    assert_eq!(
        native_edit.change.new_value,
        accessibility_edit.change.new_value
    );
    assert_eq!(native_edit.scoped_target, accessibility_edit.scoped_target);
    assert_eq!(native_edit.change.source, fission_core::TextEditSource::Ime);
    assert_eq!(
        accessibility_edit.change.source,
        fission_core::TextEditSource::Accessibility
    );
    assert_eq!(native_edit.change.new_caret, "café".len());
    assert_eq!(native_edit.change.new_anchor, "café".len());
}

#[test]
fn identically_named_contextual_fields_remain_isolated_by_scope() {
    let first = WidgetId::explicit("account-one-host");
    let second = WidgetId::explicit("account-two-host");
    let first_scope = 0x111;
    let second_scope = 0x222;
    let semantics = contextual_text_semantics("host");
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        first,
        WidgetId::explicit("account-one"),
        first_scope,
        semantics.clone(),
    );
    add_scoped_text_input(
        &mut ir,
        second,
        WidgetId::explicit("account-two"),
        second_scope,
        semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        first,
        "mail-one",
    ));
    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        second,
        "mail-two",
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    assert_eq!(
        state
            .contextual
            .get(&(first_scope, "host".into()))
            .map(|edit| edit.change.new_text.as_str()),
        Some("mail-one")
    );
    assert_eq!(
        state
            .contextual
            .get(&(second_scope, "host".into()))
            .map(|edit| edit.change.new_text.as_str()),
        Some("mail-two")
    );
}

#[test]
fn accesskit_numeric_text_input_preserves_context_and_transitional_text() {
    let number = WidgetId::explicit("numeric-text-input");
    let scope_node = WidgetId::explicit("numeric-text-scope");
    let scope_id = 0x515;
    let mut number_semantics = contextual_text_semantics("retry_count");
    number_semantics.text_input_type = TextInputType::Number;
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        number,
        scope_node,
        scope_id,
        number_semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(&mut runtime, &ir, number, "-",));
    assert_eq!(
        runtime
            .get_app_state::<TextDispatchState>()
            .and_then(|state| { state.contextual.get(&(scope_id, "retry_count".into())) })
            .map(|edit| edit.change.new_text.as_str()),
        Some("-")
    );
    assert!(dispatch_set_value_data(
        &mut runtime,
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 80.0)),
        number,
        ActionData::NumericValue(12.5),
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let edit = state
        .contextual
        .get(&(scope_id, "retry_count".into()))
        .expect("numeric contextual edit");
    assert_eq!(edit.change.new_text, "12.5");
    assert_eq!(edit.change.node_id, number);
    assert_eq!(edit.scoped_target, Some(number));
}

#[test]
fn accesskit_rejects_and_does_not_advertise_edits_for_disabled_or_read_only_inputs() {
    let disabled = WidgetId::explicit("disabled-text-input");
    let read_only = WidgetId::explicit("read-only-text-input");
    let root = WidgetId::explicit("text-input-root");
    let mut disabled_semantics = contextual_text_semantics("disabled");
    disabled_semantics.disabled = true;
    let mut read_only_semantics = contextual_text_semantics("read_only");
    read_only_semantics.read_only = true;
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        disabled,
        Op::Semantics(disabled_semantics.clone()),
        vec![],
    );
    add_node(
        &mut ir,
        read_only,
        Op::Semantics(read_only_semantics.clone()),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Semantics(Semantics::default()),
        vec![disabled, read_only],
    );
    ir.root = Some(root);
    let mut runtime = text_dispatch_runtime();

    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        disabled,
        "must-not-dispatch",
    ));
    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        read_only,
        "must-not-dispatch",
    ));
    assert!(runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state")
        .contextual
        .is_empty());
    assert!(runtime.runtime_state.text_edit.get(disabled).is_none());
    assert!(runtime.runtime_state.text_edit.get(read_only).is_none());

    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let text_inputs = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessRole::TextInput)
        .map(|(_, node)| node)
        .collect::<Vec<_>>();
    assert_eq!(text_inputs.len(), 2);
    assert!(text_inputs.iter().all(|node| {
        !node.supports_action(Action::SetValue)
            && !node.supports_action(Action::ReplaceSelectedText)
    }));
}

#[test]
fn accessibility_selection_dispatches_unicode_byte_offsets_in_scope() {
    let target = WidgetId::explicit("unicode-selection");
    let scope_node = WidgetId::explicit("unicode-scope");
    let scope_id = 0x404;
    let semantics = Semantics {
        role: Role::TextInput,
        focusable: true,
        value: Some("aé🦀z".into()),
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::CursorChange,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(UpdateField("selection".into()).encode()),
            }],
        },
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_scoped_text_input(&mut ir, target, scope_node, scope_id, semantics.clone());
    let mut runtime = text_dispatch_runtime();
    let access_node = NodeId(77);
    let selection = TextSelection {
        anchor: TextPosition {
            node: access_node,
            character_index: 1,
        },
        focus: TextPosition {
            node: access_node,
            character_index: 3,
        },
    };

    assert!(set_text_selection(
        &mut runtime,
        &ir,
        &LayoutSnapshot::default(),
        target,
        &semantics,
        &selection,
        &HashMap::new(),
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let recorded = state
        .contextual
        .get(&(scope_id, "selection".into()))
        .expect("contextual selection action");
    assert_eq!(recorded.change.new_caret, 7);
    assert_eq!(recorded.change.new_anchor, 1);
    assert_eq!(
        recorded.change.source,
        fission_core::TextEditSource::Accessibility
    );
    assert_eq!(
        recorded.change.phase,
        fission_core::TextEditPhase::Selection
    );
    assert_eq!(recorded.scoped_target, Some(target));
}

#[test]
fn accessibility_selection_updates_a_coordinated_read_only_region() {
    let region = WidgetId::explicit("accessible-selection-region");
    let first = WidgetId::explicit("accessible-selection-first");
    let second = WidgetId::explicit("accessible-selection-second");
    let semantics = Semantics {
        role: Role::Text,
        value: Some("aé\n🦀z".into()),
        focusable: true,
        read_only: true,
        selection_region: Some(fission_ir::SelectionRegionSemantics {
            excluded: false,
            separator: "\n".into(),
        }),
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    for (id, value) in [(first, "aé"), (second, "🦀z")] {
        add_node(
            &mut ir,
            id,
            Op::Semantics(Semantics {
                role: Role::Text,
                value: Some(value.into()),
                selectable_text: true,
                read_only: true,
                ..Semantics::default()
            }),
            vec![],
        );
    }
    add_node(
        &mut ir,
        region,
        Op::Semantics(semantics.clone()),
        vec![first, second],
    );
    ir.root = Some(region);
    let mut runtime = Runtime::default();
    let selection = TextSelection {
        anchor: TextPosition {
            node: NodeId(77),
            character_index: 1,
        },
        focus: TextPosition {
            node: NodeId(77),
            character_index: 4,
        },
    };

    assert!(set_text_selection(
        &mut runtime,
        &ir,
        &LayoutSnapshot::default(),
        region,
        &semantics,
        &selection,
        &HashMap::new(),
    ));
    let selected = SelectionRegionController::new(region)
        .selection(&runtime.runtime_state)
        .expect("region selection");
    assert_eq!(selected.base.node_id, first);
    assert_eq!(selected.base.offset.utf8_offset(), 1);
    assert_eq!(selected.extent.node_id, second);
    assert_eq!(selected.extent.offset.utf8_offset(), "🦀".len());

    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let region_node = update
        .nodes
        .iter()
        .find_map(|(_, node)| (node.value().as_deref() == Some("aé\n🦀z")).then_some(node))
        .expect("selection region accessibility node");
    assert!(region_node.supports_action(Action::SetTextSelection));
    assert!(region_node.children().is_empty());
}

#[test]
fn text_input_accessibility_exposes_validation_without_masked_value() {
    let target = WidgetId::explicit("validated-password");
    let semantics = Semantics {
        role: Role::TextInput,
        label: Some("Password".into()),
        value: Some("do-not-expose".into()),
        masked: true,
        required: true,
        validation_state: fission_ir::semantics::TextFieldValidationState::Invalid,
        validation_message: Some("Password is required".into()),
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics), vec![]);
    ir.root = Some(target);
    let runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::PasswordInput)
        .expect("password input node");

    assert!(node.is_required());
    assert_eq!(node.invalid(), Some(AccessInvalid::True));
    assert_eq!(node.description(), Some("Password is required"));
    assert_eq!(node.live(), Some(Live::Polite));
    assert!(node.is_live_atomic());
    assert_eq!(node.value(), None);
}

#[test]
fn alert_accessibility_is_atomic_and_assertive() {
    let target = WidgetId::explicit("status-alert");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        target,
        Op::Semantics(Semantics {
            role: Role::Alert,
            ..Semantics::default()
        }),
        vec![],
    );
    ir.root = Some(target);
    let runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::Alert)
        .expect("alert accessibility node");

    assert_eq!(node.live(), Some(Live::Assertive));
    assert!(node.is_live_atomic());
}

#[test]
fn accesskit_set_value_reports_dispatch_failure_and_restores_editor_state() {
    let target = WidgetId::explicit("bad-contextual-payload");
    let semantics = Semantics {
        role: Role::TextInput,
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::TextChanged,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(b"not-json".to_vec()),
            }],
        },
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    let mut runtime = text_dispatch_runtime();

    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "value",
    ));
    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    assert!(state.contextual.is_empty());
    assert!(runtime.runtime_state.text_edit.get(target).is_none());
}
