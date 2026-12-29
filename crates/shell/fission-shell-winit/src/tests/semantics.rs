mod nested_scroll;

use super::*;
use crate::semantic_records::{
    collect_semantic_records_with_runtime, web_text_semantic_children, web_text_semantic_role,
    SemanticRecord, WebTextSemanticChild,
};

fn assert_cached_geometry(
    ir: &fission_ir::CoreIR,
    snapshot: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
    cached: &mut Vec<SemanticRecord>,
    records: &[SemanticRecord],
) {
    // A scroll-only update must exactly match fresh geometry and must not
    // accumulate extra span links over successive frames.
    for _ in 0..2 {
        crate::semantic_records::refresh_web_semantic_records(ir, snapshot, runtime, cached);
        assert_eq!(cached.len(), records.len());
        for (current, fresh) in cached.iter().zip(records) {
            assert_eq!(current.id, fresh.id);
            assert_eq!(current.node.children, fresh.node.children);
            assert_eq!(current.node.visible_bounds, fresh.node.visible_bounds);
            assert_eq!(current.link_fragments, fresh.link_fragments);
        }
    }
}

#[derive(Debug, Default)]
struct NestedTapState(usize);

impl fission_core::GlobalState for NestedTapState {}

#[test]
fn pointer_selector_dispatches_row_action_through_nested_scroll_views() {
    use fission_core::action::ActionId;
    use fission_core::event::PointerButton;
    use fission_ir::semantics::{ActionEntry, ActionSet, ActionTrigger, Role, Semantics};
    use fission_ir::{FlexDirection, LayoutOp};

    let outer = WidgetId::explicit("nested-tap.outer-scroll");
    let inner = WidgetId::explicit("nested-tap.inner-scroll");
    let row = WidgetId::explicit("nested-tap.row");
    let label = WidgetId::explicit("nested-tap.label");
    let action_id = ActionId::from_name("tests::nested_scroll_row_pressed");
    let mut ir = CoreIR::new();
    ir.add_node(
        label,
        Op::Paint(fission_ir::PaintOp::DrawText {
            text: "group/one".into(),
            size: 14.0,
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
        }),
        Vec::new(),
    );
    ir.add_node(
        row,
        Op::Semantics(Semantics {
            role: Role::TreeItem,
            identifier: Some("tree.row.group/one".into()),
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: action_id.as_u128(),
                    payload_data: Some(Vec::new()),
                }],
            },
            ..Semantics::default()
        }),
        vec![label],
    );
    for (id, child) in [(inner, row), (outer, inner)] {
        ir.add_node(
            id,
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
                flex_grow: 1.0,
                flex_shrink: 1.0,
            }),
            vec![child],
        );
    }
    ir.set_root(outer);

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(220.0, 140.0));
    for (id, rect) in [
        (outer, LayoutRect::new(0.0, 0.0, 220.0, 140.0)),
        (inner, LayoutRect::new(0.0, 0.0, 220.0, 140.0)),
        (row, LayoutRect::new(8.0, 8.0, 204.0, 36.0)),
        (label, LayoutRect::new(16.0, 14.0, 100.0, 20.0)),
    ] {
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: rect.size,
            },
        );
    }

    let mut runtime = Runtime::default().with_global_state(NestedTapState::default());
    runtime
        .register_reducer::<NestedTapState>(action_id, |state, _, _| {
            state.0 += 1;
            if state.0 == 3 {
                return Err(anyhow::anyhow!("nested row activation failed"));
            }
            Ok(())
        })
        .unwrap();
    let mut pipeline = crate::pipeline::Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(snapshot);

    let response = crate::live_test_interaction::handle_pointer_selector(
        &fission_test_driver::SelectorQuery::semantic_identifier("tree.row.group/one"),
        &mut runtime,
        &pipeline,
        PointerButton::Primary,
        true,
    );

    assert!(matches!(response, TestResponse::Ok {}), "{response:?}");
    assert_eq!(runtime.get_global_state::<NestedTapState>().unwrap().0, 1);

    let response =
        crate::live_test_interaction::handle_tap_text("group/one", &mut runtime, &pipeline);
    assert!(matches!(response, TestResponse::Ok {}), "{response:?}");
    assert_eq!(runtime.get_global_state::<NestedTapState>().unwrap().0, 2);

    let response = crate::live_test_interaction::handle_pointer_selector(
        &fission_test_driver::SelectorQuery::semantic_identifier("tree.row.group/one"),
        &mut runtime,
        &pipeline,
        PointerButton::Primary,
        true,
    );
    assert!(matches!(response, TestResponse::Error { message }
        if message.contains("nested row activation failed")));
}

#[test]
fn tap_text_explains_why_text_below_the_viewport_can_be_missing() {
    let label = WidgetId::explicit("offscreen-text");
    let mut ir = CoreIR::new();
    ir.add_node(
        label,
        Op::Paint(fission_ir::PaintOp::DrawText {
            text: "Scroll to see this".into(),
            size: 14.0,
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
        }),
        Vec::new(),
    );
    ir.set_root(label);
    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(320.0, 240.0));
    snapshot.nodes.insert(
        label,
        LayoutNodeGeometry {
            rect: LayoutRect::new(20.0, 400.0, 160.0, 32.0),
            content_size: LayoutSize::new(160.0, 32.0),
        },
    );
    let mut pipeline = crate::pipeline::Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(snapshot);

    let response = crate::live_test_interaction::handle_tap_text(
        "Scroll to see this",
        &mut Runtime::default(),
        &pipeline,
    );
    assert!(matches!(response, TestResponse::Error { message }
        if message.contains("hidden or off-screen")));
}

#[test]
fn get_tree_metadata_keeps_identifier_separate_and_masks_value() {
    let input = WidgetId::from_u128(10);
    let mut ir = CoreIR::new();
    ir.add_node(
        input,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            label: Some("Password".into()),
            identifier: Some("account.password".into()),
            value: Some("hunter2".into()),
            focusable: true,
            masked: true,
            text_selection: Some((1, 3)),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(input);

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(320.0, 240.0));
    snapshot.nodes.insert(
        input,
        LayoutNodeGeometry {
            rect: LayoutRect::new(20.0, 30.0, 160.0, 32.0),
            content_size: LayoutSize::new(160.0, 32.0),
        },
    );

    let records = collect_semantic_records(&ir, &snapshot, &ScrollStateMap::default());
    assert_eq!(records.len(), 1);
    let node = &records[0].node;
    assert_eq!(node.identifier.as_deref(), Some("account.password"));
    assert_eq!(node.label.as_deref(), Some("Password"));
    assert_eq!(node.value, None);
    assert!(node.value_present);
    assert!(node.masked);
    assert_eq!(node.text_selection, Some((1, 3)));
    assert_eq!(
        node.visibility,
        fission_test_driver::VisibilityState::FullyVisible
    );
}

#[test]
fn get_tree_keeps_button_selection_independent_of_scroll_clipping() {
    use crate::live_test_interaction::{build_get_tree_response, clipped_visible_rect_for_node};
    use crate::semantic_records::bounds_from_rect;
    use fission_core::ui::{Button, Column, Container, Scroll};
    use fission_core::{internal, Env};
    use fission_test_driver::VisibilityState::{FullyVisible, Hidden, PartiallyVisible};

    let scroll = WidgetId::explicit("choices");
    let first = WidgetId::explicit("first");
    let first_id = first.to_string();
    let logical = bounds_from_rect(LayoutRect::new(56.0, 182.46, 672.0, 38.0));
    let mut runtime = Runtime::default();
    let mut env = Env::default();
    env.viewport_size = LayoutSize::new(800.0, 600.0);
    let mut pipeline = crate::pipeline::Pipeline::new();

    // Rebuild with the other choice selected. Neither changing selection nor
    // clipping a row out of view should change its logical layout bounds.
    for selected in [true, false] {
        let button = |id, selected| Button {
            id: Some(id),
            width: Some(logical.width),
            height: Some(logical.height),
            semantics: Some(Semantics {
                role: Role::Button,
                selected: Some(selected),
                ..Default::default()
            }),
            ..Default::default()
        };
        let choices = Column {
            children: vec![
                button(first, selected).into(),
                button(WidgetId::explicit("second"), !selected).into(),
            ],
            ..Default::default()
        };
        let widget = Container::new(Scroll {
            id: Some(scroll),
            width: Some(680.0),
            height: Some(logical.height),
            child: Some(choices.into()),
            ..Default::default()
        })
        .padding([logical.x, 0.0, logical.y, 0.0]);
        let mut cx = internal::LoweringContext::new(&env, &runtime.runtime_state, None, None);
        let root = internal::lower_widget(&widget.into(), &mut cx);
        cx.set_root(root);
        let ir = cx.into_ir();
        let input = internal::build_layout_tree(&ir, &env);
        let mut engine = fission_layout::LayoutEngine::new();
        engine.rebuild(&input).unwrap();
        let layout = engine
            .compute_layout(&input, root, env.viewport_size, &|_| 0.0)
            .unwrap();
        pipeline.prev_ir = Some(ir);
        pipeline.last_snapshot = Some(layout);

        for (offset, visibility, height) in [
            (0.0, FullyVisible, 38.0),
            (12.0, PartiallyVisible, 26.0),
            (38.0, Hidden, 0.0),
            (0.0, FullyVisible, 38.0),
        ] {
            runtime.runtime_state.scroll.set_offset(scroll, offset);
            let clipped = clipped_visible_rect_for_node(
                pipeline.prev_ir.as_ref().unwrap(),
                pipeline.last_snapshot.as_ref().unwrap(),
                &runtime.runtime_state.scroll,
                first,
            );
            let TestResponse::Tree { nodes } = build_get_tree_response(&pipeline, &runtime) else {
                panic!("expected the semantic tree");
            };
            let row = nodes
                .iter()
                .find(|node| node.widget_id == first_id)
                .unwrap();
            assert_eq!(row.selected, Some(selected));
            assert_eq!(row.logical_bounds, logical);
            assert_eq!(row.visibility, visibility);
            assert_eq!(row.visible_bounds, clipped.map(bounds_from_rect));
            assert_eq!(
                row.visible_bounds,
                (height > 0.0).then_some(fission_test_driver::Bounds { height, ..logical })
            );
            let expected = if height > 0.0 {
                (logical.x, logical.y, logical.width, height)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
            assert_eq!((row.x, row.y, row.width, row.height), expected);
        }
    }
}

#[test]
fn get_tree_marks_only_the_runtime_focused_semantic_node() {
    let root = WidgetId::explicit("focus-tree-root");
    let background = WidgetId::explicit("focus-tree-background");
    let focused = WidgetId::explicit("focus-tree-focused");
    let mut ir = CoreIR::new();
    ir.add_node(
        background,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Background action".into()),
            identifier: Some("focus.background".into()),
            focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        focused,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Focused action".into()),
            identifier: Some("focus.current".into()),
            focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        root,
        Op::Semantics(Semantics {
            role: Role::Group,
            label: Some("Focus tree".into()),
            ..Semantics::default()
        }),
        vec![background, focused],
    );
    ir.set_root(root);

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(320.0, 100.0));
    for (id, x, width) in [
        (root, 0.0, 320.0),
        (background, 0.0, 160.0),
        (focused, 160.0, 160.0),
    ] {
        let rect = LayoutRect::new(x, 0.0, width, 40.0);
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }

    let mut runtime = fission_core::Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    runtime
        .set_focused_widget(
            &ir,
            Some(focused),
            fission_core::TextEditSource::Programmatic,
        )
        .unwrap();
    let records = collect_semantic_records_with_runtime(&ir, &snapshot, &runtime);

    let focused_record = records
        .iter()
        .find(|record| record.node.identifier.as_deref() == Some("focus.current"))
        .expect("the focused control is present in the semantic tree");
    let background_record = records
        .iter()
        .find(|record| record.node.identifier.as_deref() == Some("focus.background"))
        .expect("the other control is present in the semantic tree");
    assert!(focused_record.node.focused);
    assert!(!background_record.node.focused);
    assert_eq!(
        records.iter().filter(|record| record.node.focused).count(),
        1
    );
}

#[test]
fn get_tree_preserves_current_item_value_for_browser_projection() {
    let active = WidgetId::explicit("active-heading-button");
    let mut ir = CoreIR::new();
    ir.add_node(
        active,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Current section".into()),
            focusable: true,
            current_item: Some(fission_ir::CurrentItem::Location),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(active);

    let records = collect_semantic_records(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &ScrollStateMap::default(),
    );

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].node.current_item.as_deref(), Some("location"));
    assert_eq!(records[0].node.selected, None);
}

#[test]
fn web_accessibility_projection_keeps_grid_structure_and_active_cell() {
    let grid = WidgetId::explicit("workbook-grid");
    let heading_row = WidgetId::explicit("heading-row");
    let row = WidgetId::explicit("data-row");
    let row_header = WidgetId::explicit("row-header");
    let column_a = WidgetId::explicit("column-a");
    let column_b = WidgetId::explicit("column-b");
    let cell_a = WidgetId::explicit("cell-a");
    let cell_b = WidgetId::explicit("cell-b");
    let mut ir = CoreIR::new();
    ir.add_node(
        column_a,
        Op::Semantics(Semantics {
            role: Role::ColumnHeader,
            label: Some("A".into()),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        column_b,
        Op::Semantics(Semantics {
            role: Role::ColumnHeader,
            label: Some("B".into()),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        heading_row,
        Op::Semantics(Semantics {
            role: Role::TableRow,
            label: Some("Column headings".into()),
            ..Semantics::default()
        }),
        vec![column_b, column_a],
    );
    ir.add_node(
        cell_a,
        Op::Semantics(Semantics {
            role: Role::TableCell,
            label: Some("one; A1".into()),
            value: Some("one".into()),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        cell_b,
        Op::Semantics(Semantics {
            role: Role::TableCell,
            label: Some("two; B1; Active cell; Selected".into()),
            value: Some("two".into()),
            described_by: vec![row_header, column_b],
            actions: fission_ir::semantics::ActionSet {
                entries: vec![fission_ir::semantics::ActionEntry {
                    trigger: fission_ir::semantics::ActionTrigger::Default,
                    action_id: 7,
                    payload_data: None,
                }],
            },
            selected: Some(true),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        row_header,
        Op::Semantics(Semantics {
            role: Role::RowHeader,
            label: Some("1".into()),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        row,
        Op::Semantics(Semantics {
            role: Role::TableRow,
            label: Some("1".into()),
            ..Semantics::default()
        }),
        vec![cell_b, row_header, cell_a],
    );
    ir.add_node(
        grid,
        Op::Semantics(Semantics {
            role: Role::Table,
            label: Some("Worksheet".into()),
            active_descendant: Some(cell_b),
            focusable: true,
            ..Semantics::default()
        }),
        vec![row, heading_row],
    );
    ir.set_root(grid);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(240.0, 60.0));
    for (id, rect) in [
        (grid, LayoutRect::new(0.0, 0.0, 240.0, 60.0)),
        (heading_row, LayoutRect::new(0.0, 0.0, 240.0, 20.0)),
        (column_a, LayoutRect::new(0.0, 0.0, 120.0, 20.0)),
        (column_b, LayoutRect::new(120.0, 0.0, 120.0, 20.0)),
        (row, LayoutRect::new(0.0, 20.0, 240.0, 20.0)),
        (cell_a, LayoutRect::new(40.0, 20.0, 100.0, 20.0)),
        (cell_b, LayoutRect::new(140.0, 20.0, 100.0, 20.0)),
        (row_header, LayoutRect::new(0.0, 20.0, 40.0, 20.0)),
    ] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }

    let records = collect_semantic_records(&ir, &layout, &ScrollStateMap::default());
    let grids = crate::semantic_records::web_grid_semantics(&records);

    assert_eq!(grids.len(), 1);
    let grid = &grids[0];
    assert_eq!(grid.role, "grid");
    assert_eq!(grid.label.as_deref(), Some("Worksheet"));
    assert_eq!(grid.children.len(), 2);
    assert_eq!(grid.children[0].role, "row");
    assert_eq!(
        grid.children[0]
            .children
            .iter()
            .map(|node| node.role)
            .collect::<Vec<_>>(),
        vec!["columnheader", "columnheader"]
    );
    assert_eq!(grid.children[0].children[0].label.as_deref(), Some("A"));
    assert_eq!(grid.children[1].role, "row");
    assert_eq!(
        grid.children[1]
            .children
            .iter()
            .map(|node| node.role)
            .collect::<Vec<_>>(),
        vec!["rowheader", "gridcell", "gridcell"]
    );
    assert_eq!(grid.children[1].children[0].label.as_deref(), Some("1"));
    assert_eq!(
        grid.children[1].children[1].label.as_deref(),
        Some("one; A1")
    );
    assert_eq!(grid.children[1].children[2].value.as_deref(), Some("two"));
    assert_eq!(grid.children[1].children[2].selected, Some(true));
    assert_eq!(grid.children[1].children[2].widget_id, cell_b);
    assert_eq!(
        grid.children[1].children[2].described_by,
        vec![
            format!("fission-grid-{:032x}", row_header.as_u128()),
            format!("fission-grid-{:032x}", column_b.as_u128()),
        ]
    );
    assert!(grid.children[1].children[2].default_action);
    assert!(!grid.children[1].children[1].default_action);
    assert_eq!(
        grid.active_descendant.as_deref(),
        Some(grid.children[1].children[2].dom_id.as_str())
    );
}

#[test]
fn web_canvas_owns_rows_from_only_the_first_grid_with_a_valid_active_cell() {
    use crate::semantic_records::{
        web_grid_canvas_semantics, WebCanvasAccessibilityAttributes, WebGridSemanticNode,
    };

    let node = |dom_id: &str,
                role: &'static str,
                active_descendant: Option<&str>,
                children: Vec<WebGridSemanticNode>| WebGridSemanticNode {
        widget_id: WidgetId::explicit(dom_id),
        dom_id: dom_id.into(),
        role,
        label: Some(dom_id.into()),
        value: None,
        selected: None,
        disabled: false,
        described_by: Vec::new(),
        default_action: false,
        active_descendant: active_descendant.map(|value| value.to_owned()),
        children,
    };
    let invalid_grid = node(
        "invalid-grid",
        "grid",
        Some("missing-cell"),
        vec![node(
            "invalid-row",
            "row",
            None,
            vec![node("other-cell", "gridcell", None, Vec::new())],
        )],
    );
    let active_grid = node(
        "active-grid",
        "grid",
        Some("active-cell"),
        vec![node(
            "active-row",
            "row",
            None,
            vec![node("active-cell", "gridcell", None, Vec::new())],
        )],
    );
    let later_active_grid = node(
        "later-grid",
        "grid",
        Some("later-cell"),
        vec![node(
            "later-row",
            "row",
            None,
            vec![node("later-cell", "gridcell", None, Vec::new())],
        )],
    );

    let selected = web_grid_canvas_semantics(&[invalid_grid, active_grid, later_active_grid])
        .expect("one grid has an active descendant in an owned row");

    assert_eq!(selected.grid_dom_id, "active-grid");
    assert_eq!(selected.label.as_deref(), Some("active-grid"));
    assert_eq!(selected.owned_rows, vec![String::from("active-row")]);
    assert_eq!(selected.active_descendant, "active-cell");

    let host_attributes = WebCanvasAccessibilityAttributes {
        role: Some("application".into()),
        label: Some("Host label".into()),
        labelled_by: Some("host-label-id".into()),
        disabled: Some("true".into()),
        owns: Some("host-owned-node".into()),
        active_descendant: Some("host-active-node".into()),
    };
    let projected_attributes = host_attributes.for_grid(Some(&selected));
    assert_eq!(projected_attributes.role.as_deref(), Some("grid"));
    assert_eq!(projected_attributes.label.as_deref(), Some("active-grid"));
    assert_eq!(projected_attributes.labelled_by, None);
    assert_eq!(projected_attributes.disabled, None);
    assert_eq!(projected_attributes.owns.as_deref(), Some("active-row"));
    assert_eq!(
        projected_attributes.active_descendant.as_deref(),
        Some("active-cell")
    );
    assert_eq!(host_attributes.for_grid(None), host_attributes);
}

#[test]
fn get_tree_excludes_semantics_from_inactive_responsive_branches() {
    let root = WidgetId::explicit("responsive-root");
    let compact_branch = WidgetId::explicit("compact-branch");
    let compact_input = WidgetId::explicit("compact-input");
    let expanded_branch = WidgetId::explicit("expanded-branch");
    let expanded_input = WidgetId::explicit("expanded-input");
    let input_semantics = || {
        Op::Semantics(Semantics {
            role: Role::TextInput,
            identifier: Some("slide.text.input".into()),
            focusable: true,
            value: Some("Draft".into()),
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

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(1_100.0, 700.0));
    for (id, rect) in [
        (root, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_branch, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_input, LayoutRect::new(20.0, 20.0, 320.0, 36.0)),
    ] {
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }

    let records = collect_semantic_records(&ir, &snapshot, &ScrollStateMap::default());
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, expanded_input);
    assert_eq!(
        records[0].node.identifier.as_deref(),
        Some("slide.text.input")
    );
}

#[test]
fn web_semantic_records_project_rich_text_links_to_line_fragments() {
    let root = WidgetId::explicit("web-rich-link-root");
    let paint = WidgetId::explicit("web-rich-link-paint");
    let link = WidgetId::explicit("web-rich-link-semantics");
    let hyperlink = fission_ir::Hyperlink::new("https://example.com/guide");
    let mut ir = CoreIR::new();
    ir.add_node(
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
    ir.add_node(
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
    ir.add_node(
        root,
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
        }),
        vec![paint],
    );
    ir.set_root(root);
    ir.custom_render_objects.insert(
        paint,
        std::sync::Arc::new(vec![fission_ir::op::RichTextAnnotation {
            range: 5..9,
            semantics_label: Some("docs".into()),
            semantics_identifier: Some("docs-link".into()),
            spell_out: None,
            mouse_cursor: Some(fission_ir::op::MouseCursor::Pointer),
            actions: Vec::new(),
            hyperlink: Some(hyperlink),
        }]),
    );

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(160.0, 40.0));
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
        snapshot
            .nodes
            .insert(id, LayoutNodeGeometry { rect, content_size });
    }
    snapshot.paragraphs.insert(
        paint,
        fission_layout::ResolvedParagraphLayout {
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

    let records = collect_semantic_records(&ir, &snapshot, &ScrollStateMap::default());
    let record = records
        .iter()
        .find(|record| record.node.identifier.as_deref() == Some("docs-link"))
        .expect("inline link semantic record");
    assert_eq!(
        record.semantics.hyperlink.as_ref().unwrap().href,
        "https://example.com/guide"
    );
    assert_eq!(record.link_fragments.len(), 1);
    assert_eq!(record.link_fragments[0].x, 60.0);
    assert_eq!(record.link_fragments[0].y, 8.0);
    assert_eq!(record.link_fragments[0].width, 40.0);
    assert_eq!(record.link_fragments[0].height, 16.0);

    let viewport = WidgetId::explicit("web-rich-link-viewport");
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
        vec![root],
    );
    ir.set_root(viewport);
    snapshot.nodes.insert(
        viewport,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, 160.0, 40.0),
            content_size: LayoutSize::new(160.0, 40.0),
        },
    );
    let mut runtime = fission_core::Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    let mut cached = collect_semantic_records_with_runtime(&ir, &snapshot, &runtime);
    runtime.runtime_state.viewport.set_transform(
        viewport,
        fission_ir::ViewportTransform::new(-70.0, -10.0, 1.0),
    );
    let panned_records = collect_semantic_records_with_runtime(&ir, &snapshot, &runtime);
    assert_cached_geometry(&ir, &snapshot, &runtime, &mut cached, &panned_records);
    let panned_link = panned_records
        .iter()
        .find(|record| record.node.identifier.as_deref() == Some("docs-link"))
        .expect("panned rich-text link record");
    let visible = panned_link
        .node
        .visible_bounds
        .expect("partially visible panned link");
    assert!(visible.x >= 0.0 && visible.y >= 0.0);
    assert!(visible.x + visible.width <= 160.0);
    assert!(visible.y + visible.height <= 40.0);
    assert!(visible.width < record.node.logical_bounds.width);
    assert_eq!(
        panned_link.node.visibility,
        fission_test_driver::VisibilityState::PartiallyVisible
    );
    assert_eq!(panned_link.link_fragments.len(), 1);
    assert!(panned_link.link_fragments[0].x < record.link_fragments[0].x);
    assert!(panned_link.link_fragments[0].y < record.link_fragments[0].y);
    assert!(panned_link.link_fragments[0].width < record.link_fragments[0].width);

    let mut pipeline = crate::Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(snapshot);
    let selected = crate::semantic_records::resolve_selector_record_with_runtime(
        &pipeline,
        &runtime,
        &fission_test_driver::SelectorQuery::semantic_identifier("docs-link"),
    )
    .expect("selector resolves against the current viewport transform");
    assert_eq!(selected.link_fragments, panned_link.link_fragments);
    let selected_bounds = selected
        .node
        .visible_bounds
        .expect("selector target has visible transformed bounds");
    let center = crate::semantic_records::selector_center(&selected)
        .expect("selector action point uses visible bounds");
    assert!(center.x >= selected_bounds.x);
    assert!(center.x <= selected_bounds.x + selected_bounds.width);
    assert!(center.y >= selected_bounds.y);
    assert!(center.y <= selected_bounds.y + selected_bounds.height);
}

#[derive(Debug)]
struct StructuredWebTextProvider;

impl fission_core::authoring::CustomRenderObject for StructuredWebTextProvider {
    fn accessibility_text_geometry(
        &self,
        text: &str,
        _node_rect: LayoutRect,
    ) -> Option<Vec<fission_core::authoring::CustomTextCharacterGeometry>> {
        let mut line = 0;
        let mut column = 0;
        Some(
            text.chars()
                .map(|character| {
                    let bounds = if character == '\n' {
                        LayoutRect::new(column as f32 * 8.0, line as f32 * 18.0 + 2.0, 0.0, 16.0)
                    } else {
                        let bounds = LayoutRect::new(
                            column as f32 * 8.0,
                            line as f32 * 18.0 + 2.0,
                            8.0,
                            16.0,
                        );
                        column += 1;
                        bounds
                    };
                    if character == '\n' {
                        line += 1;
                        column = 0;
                    }
                    fission_core::authoring::CustomTextCharacterGeometry {
                        bounds,
                        direction: fission_core::authoring::CustomTextDirection::LeftToRight,
                    }
                })
                .collect(),
        )
    }

    fn accessibility_text_semantic_spans(
        &self,
        text: &str,
    ) -> Option<Vec<fission_core::authoring::CustomTextSemanticSpan>> {
        let heading_start = text.find("Title")?;
        let list_start = text
            .find("item li\nnk")
            .or_else(|| text.find("item link"))?;
        let link_start = text.find("li\nnk").or_else(|| text.find("link"))?;
        let paragraph_id = WidgetId::explicit("web-structured-paragraph");
        let list_id = WidgetId::explicit("web-structured-list");
        let item_id = WidgetId::explicit("web-structured-list-item");
        let mut spans = vec![
            fission_core::authoring::CustomTextSemanticSpan {
                id: paragraph_id,
                identifier: None,
                parent: None,
                range: 0..text.len(),
                role: fission_core::authoring::CustomTextSemanticRole::Paragraph,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: WidgetId::explicit("web-structured-heading"),
                identifier: None,
                parent: Some(paragraph_id),
                range: heading_start..heading_start + "Title".len(),
                role: fission_core::authoring::CustomTextSemanticRole::Heading { level: 2 },
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: list_id,
                identifier: None,
                parent: Some(paragraph_id),
                range: list_start..text.len(),
                role: fission_core::authoring::CustomTextSemanticRole::List,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: item_id,
                identifier: None,
                parent: Some(list_id),
                range: list_start..text.len(),
                role: fission_core::authoring::CustomTextSemanticRole::ListItem,
                accessible_name: None,
                hyperlink: None,
            },
            fission_core::authoring::CustomTextSemanticSpan {
                id: WidgetId::explicit("web-structured-link"),
                identifier: None,
                parent: Some(item_id),
                range: link_start..text.len(),
                role: fission_core::authoring::CustomTextSemanticRole::Link,
                accessible_name: None,
                hyperlink: Some(fission_ir::Hyperlink::new("https://example.com/section")),
            },
        ];
        if let Some(math_start) = text.find('\u{fffc}') {
            spans.insert(
                2,
                fission_core::authoring::CustomTextSemanticSpan {
                    id: WidgetId::explicit("web-structured-math"),
                    identifier: None,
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
struct StructuredWebTextLowerer {
    render_node: WidgetId,
    semantics_node: WidgetId,
    text: String,
}

impl fission_core::authoring::LowerWidget for StructuredWebTextLowerer {
    fn lower_dyn(&self, cx: &mut fission_core::authoring::LoweringContext) -> WidgetId {
        fission_core::authoring::IrBuilder::new(
            self.semantics_node,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                label: Some("Draft".into()),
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

fn collect_structured_web_records(text: &str) -> Vec<SemanticRecord> {
    let render_node = WidgetId::explicit("web-structured-text-render");
    let semantics_node = WidgetId::explicit("web-structured-text-input");
    let widget = fission_core::authoring::custom_widget_with_render_object(
        "StructuredText",
        StructuredWebTextLowerer {
            render_node,
            semantics_node,
            text: text.to_owned(),
        },
        StructuredWebTextProvider,
    );
    let env = fission_core::Env::default();
    let runtime_state = fission_core::RuntimeState::default();
    let mut lowering =
        fission_core::authoring::LoweringContext::new(&env, &runtime_state, None, None);
    let root = fission_core::authoring::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    let rect = LayoutRect::new(8.0, 6.0, 240.0, 24.0);
    let mut snapshot = fission_layout::LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    for id in [render_node, semantics_node] {
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    collect_semantic_records(&ir, &snapshot, &fission_core::ScrollStateMap::default())
}

#[test]
fn web_text_range_geometry_tracks_viewport_pan_and_partial_clipping() {
    let text = "Title 🙂 item link";
    let render_node = WidgetId::explicit("web-pan-text-render");
    let semantics_node = WidgetId::explicit("web-pan-text-input");
    let widget = fission_core::authoring::custom_widget_with_render_object(
        "StructuredText",
        StructuredWebTextLowerer {
            render_node,
            semantics_node,
            text: text.to_owned(),
        },
        StructuredWebTextProvider,
    );
    let env = fission_core::Env::default();
    let runtime_state = fission_core::RuntimeState::default();
    let mut lowering =
        fission_core::authoring::LoweringContext::new(&env, &runtime_state, None, None);
    let content = fission_core::authoring::lower_widget(&widget, &mut lowering);
    lowering.set_root(content);
    let mut ir = lowering.into_ir();
    let viewport = WidgetId::explicit("web-pan-text-viewport");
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
    let rect = LayoutRect::new(8.0, 6.0, 240.0, 24.0);
    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(20.0, 20.0));
    for (id, rect) in [
        (viewport, LayoutRect::new(0.0, 0.0, 20.0, 20.0)),
        (render_node, rect),
        (semantics_node, rect),
    ] {
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    let mut runtime = fission_core::Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    let mut cached = collect_semantic_records_with_runtime(&ir, &snapshot, &runtime);
    runtime.runtime_state.viewport.set_transform(
        viewport,
        fission_ir::ViewportTransform::new(-15.0, -5.0, 1.0),
    );

    let records = collect_semantic_records_with_runtime(&ir, &snapshot, &runtime);
    assert_cached_geometry(&ir, &snapshot, &runtime, &mut cached, &records);
    let heading = records
        .iter()
        .find(|record| record.node.role == "Heading")
        .expect("heading range record");
    assert!(heading.node.logical_bounds.x < 0.0);
    assert!(heading.node.logical_bounds.x + heading.node.logical_bounds.width > 0.0);
    let visible = heading
        .node
        .visible_bounds
        .expect("partially visible range");
    assert!(visible.x >= 0.0 && visible.y >= 0.0);
    assert!(visible.x + visible.width <= 20.0);
    assert!(visible.y + visible.height <= 20.0);
    assert!(visible.width < heading.node.logical_bounds.width);
    assert_eq!(
        heading.node.visibility,
        fission_test_driver::VisibilityState::PartiallyVisible
    );
}

fn flatten_web_text_children(children: &[WebTextSemanticChild], output: &mut String) {
    for child in children {
        match child {
            WebTextSemanticChild::Text(text) => output.push_str(text),
            WebTextSemanticChild::Span(span) => flatten_web_text_children(&span.children, output),
        }
    }
}

#[test]
fn web_math_semantics_keep_the_object_character_and_publish_name_and_role() {
    let text = "Title \u{fffc} item link";
    let records = collect_structured_web_records(text);
    let math_record = records
        .iter()
        .find(|record| record.node.role == "Math")
        .expect("math semantic record");
    assert_eq!(
        math_record.node.label.as_deref(),
        Some("x squared plus y squared")
    );

    let owner = records
        .iter()
        .find(|record| record.node.text_editable)
        .expect("editable owner record");
    let children = web_text_semantic_children(&records, owner.id, text);
    let mut flattened = String::new();
    flatten_web_text_children(&children, &mut flattened);
    assert_eq!(flattened, text);

    let WebTextSemanticChild::Span(paragraph) = &children[0] else {
        panic!("paragraph should be a structural range");
    };
    let math = paragraph
        .children
        .iter()
        .find_map(|child| match child {
            WebTextSemanticChild::Span(span) if span.role == "Math" => Some(span),
            _ => None,
        })
        .expect("math web semantic span");
    assert_eq!(
        math.accessible_name.as_deref(),
        Some("x squared plus y squared")
    );
    assert_eq!(web_text_semantic_role(&math.role), "math");
}

#[test]
fn web_text_projection_keeps_nested_ranges_in_order_without_repeated_labels() {
    let initial_text = "Title 🙂 item link";
    let initial_records = collect_structured_web_records(initial_text);
    let initial_owner = initial_records
        .iter()
        .find(|record| record.node.text_editable)
        .expect("editable owner record");
    let initial = web_text_semantic_children(&initial_records, initial_owner.id, initial_text);
    let mut flattened = String::new();
    flatten_web_text_children(&initial, &mut flattened);
    assert_eq!(flattened, initial_text);
    assert_eq!(initial.len(), 1);
    let WebTextSemanticChild::Span(paragraph) = &initial[0] else {
        panic!("paragraph should be a structural range");
    };
    assert_eq!(paragraph.role, "Paragraph");
    assert_eq!(paragraph.range, 0..initial_text.len());
    assert_eq!(paragraph.children.len(), 3);
    let WebTextSemanticChild::Span(heading) = &paragraph.children[0] else {
        panic!("heading should lead the paragraph content");
    };
    let WebTextSemanticChild::Span(list) = &paragraph.children[2] else {
        panic!("list should follow the heading and separating text");
    };
    let WebTextSemanticChild::Span(item) = &list.children[0] else {
        panic!("list should own its item");
    };
    let WebTextSemanticChild::Span(link) = &item.children[1] else {
        panic!("link should replace its range inside the item");
    };
    assert_eq!(heading.role, "Heading");
    assert_eq!(heading.heading_level, Some(2));
    assert_eq!(heading.range, 0..5);
    assert_eq!(list.role, "List");
    assert_eq!(item.role, "ListItem");
    assert_eq!(link.role, "Link");
    assert_eq!(
        link.range,
        initial_text.find("link").unwrap_or(0)..initial_text.len()
    );
    assert_eq!(
        link.hyperlink.as_ref().map(|link| link.href.as_str()),
        Some("https://example.com/section")
    );
    let (owner, action) =
        crate::semantic_records::web_text_link_action(&initial_records, link.target)
            .expect("a nested inline link routes through its mounted editor");
    assert_eq!(owner, initial_owner.id);
    assert_eq!(action.hyperlink, link.hyperlink);
    let mut removed = initial_records.clone();
    removed.retain(|r| r.id != initial_owner.id);
    assert!(crate::semantic_records::web_text_link_action(&removed, link.target).is_none());
    for span in [paragraph, heading, list, item, link] {
        assert!(span.bounds.width > 0.0);
        assert!(span.bounds.height > 0.0);
    }

    let inserted_text = "New Title 🙂 item link";
    let inserted_records = collect_structured_web_records(inserted_text);
    let inserted_owner = inserted_records
        .iter()
        .find(|record| record.node.text_editable)
        .expect("updated editable owner record");
    let inserted = web_text_semantic_children(&inserted_records, inserted_owner.id, inserted_text);
    let mut inserted_flattened = String::new();
    flatten_web_text_children(&inserted, &mut inserted_flattened);
    assert_eq!(inserted_flattened, inserted_text);
    let WebTextSemanticChild::Span(inserted_paragraph) = &inserted[0] else {
        panic!("updated paragraph range");
    };
    let WebTextSemanticChild::Span(inserted_heading) = &inserted_paragraph.children[1] else {
        panic!("updated heading range");
    };
    assert_eq!(paragraph.widget_id, inserted_paragraph.widget_id);
    assert_eq!(heading.widget_id, inserted_heading.widget_id);
    assert_eq!(inserted_heading.range, 4..9);
    assert!(inserted_heading.bounds.x > heading.bounds.x);
    let WebTextSemanticChild::Span(inserted_list) = &inserted_paragraph.children[3] else {
        panic!("updated list range");
    };
    let WebTextSemanticChild::Span(inserted_item) = &inserted_list.children[0] else {
        panic!("updated item range");
    };
    let WebTextSemanticChild::Span(inserted_link) = &inserted_item.children[1] else {
        panic!("updated link range");
    };
    assert_eq!(list.widget_id, inserted_list.widget_id);
    assert_eq!(item.widget_id, inserted_item.widget_id);
    assert_eq!(link.widget_id, inserted_link.widget_id);
    assert_eq!(
        inserted_link.range,
        inserted_text.find("link").unwrap_or(0)..inserted_text.len()
    );
}

#[test]
fn web_text_projection_keeps_wrapped_link_hit_fragments_separate() {
    let text = "Title 🙂 item li\nnk";
    let records = collect_structured_web_records(text);
    let owner = records
        .iter()
        .find(|record| record.node.text_editable)
        .expect("editable owner record");
    let children = web_text_semantic_children(&records, owner.id, text);
    let WebTextSemanticChild::Span(paragraph) = &children[0] else {
        panic!("paragraph range");
    };
    let WebTextSemanticChild::Span(list) = &paragraph.children[2] else {
        panic!("list range");
    };
    let WebTextSemanticChild::Span(item) = &list.children[0] else {
        panic!("list item range");
    };
    let WebTextSemanticChild::Span(link) = &item.children[1] else {
        panic!("wrapped link range");
    };
    assert_eq!(link.link_fragments.len(), 2);
    let first = link.link_fragments[0];
    let second = link.link_fragments[1];
    assert!(first.y < second.y);
    assert!(first.y + first.height <= second.y);
    assert!(first.x > second.x);
    assert!(first.x + first.width > second.x + second.width);

    let gap_x = (second.x + second.width + first.x) / 2.0;
    let gap_y = (first.y + first.height + second.y) / 2.0;
    assert!(link.bounds.x <= gap_x);
    assert!(link.bounds.x + link.bounds.width >= gap_x);
    assert!(link.bounds.y <= gap_y);
    assert!(link.bounds.y + link.bounds.height >= gap_y);
    assert!(!link.link_fragments.iter().any(|fragment| {
        gap_x >= fragment.x
            && gap_x <= fragment.x + fragment.width
            && gap_y >= fragment.y
            && gap_y <= fragment.y + fragment.height
    }));
}

#[test]
fn get_tree_reports_effective_sequential_focusability() {
    let input = WidgetId::from_u128(10);
    let mut ir = CoreIR::new();
    ir.add_node(
        input,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            focusable: false,
            sequential_focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(input);

    let records = collect_semantic_records(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &ScrollStateMap::default(),
    );

    assert_eq!(records.len(), 1);
    assert!(!records[0].node.focusable);
    assert!(!records[0].node.sequential_focusable);
}

#[test]
fn live_test_fill_text_preserves_bound_payload_and_reports_runtime_edit() {
    let (pipeline, target) = live_text_pipeline(Some(LiveTextAction("smtp_host".into()).encode()));
    let mut runtime = live_text_runtime();
    let query = fission_test_driver::SelectorQuery::semantic_identifier("live.text");

    let response = handle_fill_text_selector(&query, "greenmail", &mut runtime, &pipeline);

    assert!(matches!(response, fission_test_driver::TestResponse::Ok {}));
    let (field, change) = runtime
        .get_global_state::<LiveTextState>()
        .and_then(|state| state.edit.as_ref())
        .expect("live text edit");
    assert_eq!(field, "smtp_host");
    assert_eq!(change.node_id, target);
    assert_eq!(change.new_text, "greenmail");
    assert_eq!(change.new_caret, "greenmail".len());
    assert_eq!(change.new_anchor, "greenmail".len());
}

#[test]
fn live_test_fill_text_uses_text_capability_for_editable_combobox() {
    let (mut pipeline, target) =
        live_text_pipeline(Some(LiveTextAction("destination".into()).encode()));
    let ir = pipeline.prev_ir.as_mut().expect("live text IR");
    let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&target).unwrap().op else {
        unreachable!();
    };
    semantics.role = Role::ComboBox;
    semantics.text_editable = true;
    let mut runtime = live_text_runtime();
    let query = fission_test_driver::SelectorQuery::semantic_identifier("live.text");

    let response = handle_fill_text_selector(&query, "London", &mut runtime, &pipeline);

    assert!(matches!(response, fission_test_driver::TestResponse::Ok {}));
    assert_eq!(
        focused_text_input_id(&runtime, pipeline.prev_ir.as_ref()),
        Some(target)
    );
    let records = collect_semantic_records(
        pipeline.prev_ir.as_ref().unwrap(),
        pipeline.last_snapshot.as_ref().unwrap(),
        &ScrollStateMap::default(),
    );
    assert_eq!(records[0].node.role, "ComboBox");
    assert!(records[0].node.text_editable);
    let (field, change) = runtime
        .get_global_state::<LiveTextState>()
        .and_then(|state| state.edit.as_ref())
        .expect("live combobox edit");
    assert_eq!(field, "destination");
    assert_eq!(change.node_id, target);
    assert_eq!(change.new_text, "London");
}

#[test]
fn live_test_fill_text_rejects_noneditable_combobox() {
    let (mut pipeline, target) =
        live_text_pipeline(Some(LiveTextAction("destination".into()).encode()));
    let ir = pipeline.prev_ir.as_mut().expect("live text IR");
    let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&target).unwrap().op else {
        unreachable!();
    };
    semantics.role = Role::ComboBox;
    semantics.text_editable = false;
    let mut runtime = live_text_runtime();
    runtime.runtime_state.interaction.set_focused(Some(target));
    let query = fission_test_driver::SelectorQuery::semantic_identifier("live.text");

    let response = handle_fill_text_selector(&query, "must-not-dispatch", &mut runtime, &pipeline);

    assert!(matches!(
        response,
        fission_test_driver::TestResponse::SelectorError { .. }
    ));
    assert_eq!(
        focused_text_input_id(&runtime, pipeline.prev_ir.as_ref()),
        None
    );
    assert!(runtime
        .get_global_state::<LiveTextState>()
        .expect("live text state")
        .edit
        .is_none());
}

#[test]
fn live_test_fill_text_fails_when_text_input_has_no_input_action() {
    let (pipeline, target) = live_text_pipeline(None);
    let mut runtime = live_text_runtime();
    let query = fission_test_driver::SelectorQuery::semantic_identifier("live.text");

    let response = handle_fill_text_selector(&query, "not-retained", &mut runtime, &pipeline);

    match response {
        fission_test_driver::TestResponse::SelectorError { failure } => {
            assert_eq!(
                failure.kind,
                fission_test_driver::SelectorFailureKind::UnsupportedAction
            );
            assert_eq!(failure.message, "text input edit could not be dispatched");
        }
        other => panic!("expected selector error, got {other:?}"),
    }
    assert!(runtime
        .get_global_state::<LiveTextState>()
        .expect("live text state")
        .edit
        .is_none());
    assert!(runtime.runtime_state.text_edit.get(target).is_none());
}

#[test]
fn live_test_fill_text_fails_and_restores_editor_state_on_dispatch_error() {
    let (pipeline, target) = live_text_pipeline(Some(b"not-json".to_vec()));
    let mut runtime = live_text_runtime();
    runtime
        .runtime_state
        .text_edit
        .sync_from_runtime(target, "before", None, None, false);
    runtime
        .runtime_state
        .text_edit
        .set_caret(target, 2, Some(1));
    let query = fission_test_driver::SelectorQuery::semantic_identifier("live.text");

    let response = handle_fill_text_selector(&query, "private-value", &mut runtime, &pipeline);

    assert!(matches!(
        response,
        fission_test_driver::TestResponse::SelectorError { .. }
    ));
    assert!(runtime
        .get_global_state::<LiveTextState>()
        .expect("live text state")
        .edit
        .is_none());
    let editor = runtime
        .runtime_state
        .text_edit
        .get(target)
        .expect("restored editor state");
    assert_eq!(editor.buffer.to_string(), "before");
    assert_eq!((editor.caret, editor.anchor), (2, 1));
}

#[test]
fn selector_can_scope_duplicate_labels() {
    let shell = WidgetId::from_u128(20);
    let app = WidgetId::from_u128(21);
    let shell_open = WidgetId::from_u128(22);
    let app_open = WidgetId::from_u128(23);

    let mut ir = CoreIR::new();
    ir.add_node(
        shell_open,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Open".into()),
            identifier: Some("shell.open".into()),
            focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        app_open,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Open".into()),
            identifier: Some("app.open".into()),
            focusable: true,
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.add_node(
        app,
        Op::Semantics(Semantics {
            role: Role::Generic,
            identifier: Some("mounted.app".into()),
            ..Semantics::default()
        }),
        vec![app_open],
    );
    ir.add_node(
        shell,
        Op::Semantics(Semantics {
            role: Role::Generic,
            identifier: Some("shell".into()),
            ..Semantics::default()
        }),
        vec![shell_open, app],
    );
    ir.set_root(shell);

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(320.0, 240.0));
    for (id, y) in [
        (shell, 0.0),
        (app, 80.0),
        (shell_open, 8.0),
        (app_open, 88.0),
    ] {
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect: LayoutRect::new(0.0, y, 120.0, 40.0),
                content_size: LayoutSize::new(120.0, 40.0),
            },
        );
    }

    let mut pipeline = crate::Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(snapshot);

    let query = fission_test_driver::SelectorQuery::label("Open").scoped(
        fission_test_driver::SelectorQuery::semantic_identifier("mounted.app"),
    );
    let record = resolve_selector_record(&pipeline, &ScrollStateMap::default(), &query)
        .expect("scoped selector should resolve");
    assert_eq!(record.node.identifier.as_deref(), Some("app.open"));
    assert_eq!(record.node.children, Vec::<String>::new());

    let app_record = resolve_selector_record(
        &pipeline,
        &ScrollStateMap::default(),
        &fission_test_driver::SelectorQuery::semantic_identifier("mounted.app"),
    )
    .expect("semantic parent should resolve");
    assert_eq!(app_record.node.children, vec![app_open.to_string()]);

    let missing_query = fission_test_driver::SelectorQuery::semantic_identifier("missing.control");
    let detailed =
        match resolve_selector_record(&pipeline, &ScrollStateMap::default(), &missing_query) {
            Err(error) => error,
            Ok(_) => panic!("missing selector should fail"),
        };
    let fission_test_driver::TestResponse::SelectorError { failure } = detailed else {
        panic!("missing selector should return a selector error");
    };
    assert!(!failure.candidates.is_empty());

    let quiet = match resolve_selector_record(
        &pipeline,
        &ScrollStateMap::default(),
        &missing_query.without_candidates(),
    ) {
        Err(error) => error,
        Ok(_) => panic!("quiet missing selector should fail"),
    };
    let fission_test_driver::TestResponse::SelectorError { failure } = quiet else {
        panic!("quiet missing selector should return a selector error");
    };
    assert!(failure.candidates.is_empty());
}

#[test]
fn hidden_selector_prefers_the_responsive_branch_participating_in_layout() {
    let root = WidgetId::from_u128(30);
    let active = WidgetId::from_u128(31);
    let inactive = WidgetId::from_u128(32);
    let mut ir = CoreIR::new();
    for id in [active, inactive] {
        ir.add_node(
            id,
            Op::Semantics(Semantics {
                role: Role::Button,
                label: Some("Continue".into()),
                identifier: Some("tour.continue".into()),
                focusable: true,
                ..Semantics::default()
            }),
            Vec::new(),
        );
    }
    ir.add_node(
        root,
        Op::Semantics(Semantics {
            role: Role::Generic,
            identifier: Some("root".into()),
            ..Semantics::default()
        }),
        vec![active, inactive],
    );
    ir.set_root(root);

    let mut snapshot = LayoutSnapshot::new(LayoutSize::new(320.0, 240.0));
    snapshot.nodes.insert(
        root,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, 320.0, 240.0),
            content_size: LayoutSize::new(320.0, 240.0),
        },
    );
    snapshot.nodes.insert(
        active,
        LayoutNodeGeometry {
            rect: LayoutRect::new(20.0, 30.0, 120.0, 40.0),
            content_size: LayoutSize::new(120.0, 40.0),
        },
    );

    let mut pipeline = crate::Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(snapshot);
    let query =
        fission_test_driver::SelectorQuery::semantic_identifier("tour.continue").include_hidden();
    let record = resolve_selector_record(&pipeline, &ScrollStateMap::default(), &query)
        .expect("the active responsive branch should disambiguate the selector");

    assert_eq!(record.id, active);
}
