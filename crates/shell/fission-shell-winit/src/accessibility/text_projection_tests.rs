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
    let bounds = first_run
        .bounds()
        .expect("partially clipped character bounds");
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
                .map(
                    |(index, _)| fission_core::authoring::CustomTextCharacterGeometry {
                        bounds: LayoutRect::new(index as f32 * 8.0, 2.0, 8.0, 16.0),
                        direction: fission_core::authoring::CustomTextDirection::LeftToRight,
                    },
                )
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
                text_selection: Some((0, self.text.len())),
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

    fn span_node(built: &BuiltTreeUpdate, role: AccessRole) -> (NodeId, &Node) {
        built
            .update
            .nodes
            .iter()
            .find_map(|(id, node)| (node.role() == role).then_some((*id, node)))
            .expect("semantic range node")
    }
    let (_, paragraph) = span_node(&initial, AccessRole::Paragraph);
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
        let last_run = built
            .text_run_map
            .iter()
            .find_map(|(run_id, position)| {
                (position.scalar_index == expected_characters - 1).then_some(*run_id)
            })
            .expect("last character run");
        assert_eq!(selection.anchor.node, first_run);
        assert_eq!(selection.anchor.character_index, 0);
        assert_eq!(selection.focus.node, last_run);
        assert_eq!(selection.focus.character_index, 1);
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
    let input = mapped_access_node(&built, input_id);
    let (_, paragraph) = built
        .update
        .nodes
        .iter()
        .find(|(id, node)| node.role() == AccessRole::Paragraph && input.children().contains(id))
        .expect("editable input contains the authored paragraph");
    assert!(paragraph.children().contains(&math_id));
    assert!(!input.children().contains(&math_id));
    let math_bounds = math.bounds().expect("math bounds");
    assert!(math_bounds.x1 > math_bounds.x0 && math_bounds.y1 > math_bounds.y0);
    assert!(built.update.nodes.iter().any(|(id, node)| {
        math.children().contains(id)
            && node.role() == AccessRole::TextRun
            && node.value() == Some("\u{fffc}")
    }));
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
