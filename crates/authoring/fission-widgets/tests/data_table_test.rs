use fission_core::authoring::{lower_widget_to_ir_in, BuildCtx};
use fission_core::ui::{Button, Text, TextInput};
use fission_core::{build, ActionEnvelope, ActionId, Env, GlobalState, View, Widget, WidgetId};
use fission_ir::op::{LayoutOp, Length};
use fission_ir::{CoreIR, Op, Role, Semantics};
use fission_layout::{LayoutEngine, LayoutSize};
use fission_widgets::{
    DataTable, DataTableSelectionMode, RichTableRow, TableCell, TableColumn, TableRow,
};

#[derive(Default, Debug)]
struct TestState;
impl GlobalState for TestState {}

fn lower(env: &Env, build_widget: impl FnOnce() -> Widget) -> CoreIR {
    let state = TestState;
    let runtime = fission_core::RuntimeState::default();
    let view = View::new(&state, &runtime, env, None);
    let mut ctx = BuildCtx::<TestState>::new();
    let widget = build::enter(&mut ctx, &view, build_widget);
    lower_widget_to_ir_in(env, &widget)
}

fn roles(ir: &CoreIR, role: Role) -> Vec<&Semantics> {
    ir.nodes
        .values()
        .filter_map(|node| match &node.op {
            Op::Semantics(semantics) if semantics.role == role => Some(semantics),
            _ => None,
        })
        .collect()
}

fn table() -> DataTable {
    DataTable {
        columns: vec![
            TableColumn {
                id: "name".into(),
                title: "Name".into(),
                width: 120.0,
                sortable: true,
                ..Default::default()
            },
            TableColumn {
                id: "email".into(),
                title: "Email".into(),
                width: 200.0,
                ..Default::default()
            },
        ],
        rows: vec![
            TableRow {
                id: "1".into(),
                cells: vec!["Ada".into(), "ada@example.com".into()],
            },
            TableRow {
                id: "2".into(),
                cells: vec!["Grace".into(), "grace@example.com".into()],
            },
        ],
        label: Some("People".into()),
        ..Default::default()
    }
}

#[test]
fn data_table_exposes_table_row_and_cell_semantics() {
    let ir = lower(&Env::default(), || table().into());

    let tables = roles(&ir, Role::Table);
    assert_eq!(tables.len(), 1, "a data table should expose one table node");
    assert_eq!(tables[0].label.as_deref(), Some("People"));

    let headers = roles(&ir, Role::ColumnHeader);
    assert_eq!(headers.len(), 2, "each column needs a header node");
    assert!(headers.iter().any(|h| h.label.as_deref() == Some("Name")));

    // One header row plus one row per record.
    assert_eq!(roles(&ir, Role::TableRow).len(), 3);
    assert_eq!(
        roles(&ir, Role::TableCell).len(),
        4,
        "two records of two cells each"
    );
}

#[test]
fn selected_rows_report_selection() {
    let mut component = table();
    component.selected_ids = vec!["2".into()];
    let ir = lower(&Env::default(), || component.into());

    let selected = roles(&ir, Role::TableRow)
        .into_iter()
        .filter(|row| row.selected == Some(true))
        .count();
    assert_eq!(
        selected, 1,
        "only the selected record should report selection"
    );
}

#[test]
fn rows_do_not_paint_a_fixed_white_background() {
    // A row painted pure white is unreadable in a dark theme, so the surface
    // colour has to come from the active token set.
    use fission_ir::op::{Color, Fill, PaintOp};

    let env = Env {
        theme: fission_theme::Theme::dark(),
        ..Env::default()
    };
    let ir = lower(&env, || table().into());
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    assert!(
        !ir.nodes.values().any(|node| matches!(
            &node.op,
            Op::Paint(PaintOp::DrawRect { fill: Some(Fill::Solid(colour)), .. }) if *colour == white
        )),
        "a dark theme must not paint row surfaces white"
    );
}

#[test]
fn header_surface_fills_the_available_table_width() {
    let ir = lower(&Env::default(), || table().into());
    assert!(
        ir.nodes.values().any(|node| matches!(
            &node.op,
            Op::Layout(LayoutOp::StyledBox { style, .. })
                if style.width == Some(Length::percent(100.0))
        )),
        "the header background must fill space beyond its fixed-width columns"
    );
}

#[test]
fn read_only_table_omits_selection_controls_and_selected_state() {
    let mut component = table();
    component.selection_mode = DataTableSelectionMode::None;
    component.selected_ids = vec!["2".into()];

    let ir = lower(&Env::default(), || component.into());

    assert!(roles(&ir, Role::Checkbox).is_empty());
    assert!(roles(&ir, Role::TableRow)
        .iter()
        .all(|row| row.selected.is_none()));
}

#[test]
fn rich_cell_buttons_are_independent_of_row_selection() {
    let open = ActionId::from_u128(1);
    let select = ActionId::from_u128(2);
    let ir = lower(&Env::default(), || {
        let mut table = table();
        table.on_selection_change = Some(std::sync::Arc::new(move |_| ActionEnvelope {
            id: select,
            payload: vec![],
        }));
        table.selected_ids = vec!["2026-report".into()];
        table
            .with_rich_rows(vec![RichTableRow {
                id: "2026-report".into(),
                cells: vec![
                    TableCell::widget(Button {
                        child: Some(Text::new("Open report").into()),
                        on_press: Some(ActionEnvelope {
                            id: open,
                            payload: vec![],
                        }),
                        ..Default::default()
                    }),
                    TableCell::text("Just now"),
                ],
            }])
            .into()
    });

    assert_eq!(roles(&ir, Role::TableCell).len(), 2);
    assert_eq!(roles(&ir, Role::ColumnHeader).len(), 2);
    assert_eq!(roles(&ir, Role::Button).len(), 1, "no outer row button");
    let has_action = |semantics: &Semantics, id: ActionId| {
        semantics
            .actions
            .entries
            .iter()
            .any(|entry| entry.action_id == id.as_u128())
    };
    assert!(has_action(roles(&ir, Role::Button)[0], open));
    assert!(!has_action(roles(&ir, Role::Button)[0], select));
    assert!(roles(&ir, Role::Checkbox)
        .iter()
        .any(|s| has_action(s, select)));
    assert!(roles(&ir, Role::TableRow)
        .iter()
        .any(|s| s.selected == Some(true)));
}

#[test]
fn rich_cells_align_with_their_headers() {
    let env = Env::default();
    let table_id = WidgetId::explicit("reports");
    let ir = lower(&env, || {
        let mut table = table();
        table.id = table_id;
        table
            .with_rich_rows(vec![RichTableRow {
                id: "report".into(),
                cells: vec![
                    TableCell::widget(Button {
                        child: Some(Text::new("Open report").into()),
                        ..Default::default()
                    }),
                    TableCell::text("Just now"),
                ],
            }])
            .into()
    });
    let layout = LayoutEngine::new()
        .compute_layout(
            &fission_core::internal::build_layout_tree(&ir, &env),
            ir.root.expect("table root"),
            LayoutSize::new(420.0, 320.0),
            &|_| 20.0,
        )
        .expect("table layout");
    let row_id = WidgetId::scoped(table_id.as_u128(), "report");
    for (column, label) in [("name", "Name"), ("email", "Email")] {
        let header = ir
            .nodes
            .values()
            .find(|node| {
                matches!(&node.op, Op::Semantics(s)
                if s.role == Role::ColumnHeader && s.label.as_deref() == Some(label))
            })
            .expect("header");
        let header_box = layout
            .get_node_rect(header.children[0])
            .expect("header layout");
        let cell = &ir.nodes[&WidgetId::scoped(row_id.as_u128(), column)];
        let cell_box = layout.get_node_rect(cell.children[0]).expect("cell layout");
        assert_eq!(header_box.x(), cell_box.x(), "{column} column start");
        assert_eq!(
            header_box.width(),
            cell_box.width(),
            "{column} column width"
        );
    }
}

#[test]
fn rich_cell_and_nested_input_ids_follow_record_and_column_on_reorder() {
    let table_id = WidgetId::explicit("documents");
    let render = |reversed| {
        lower(&Env::default(), || {
            let mut table = table();
            table.id = table_id;
            table.selection_mode = DataTableSelectionMode::None;
            let mut rows: Vec<_> = ["file-1", "file-2"]
                .into_iter()
                .map(|id| RichTableRow {
                    id: id.into(),
                    cells: vec![
                        TableCell::widget(TextInput {
                            value: id.into(),
                            ..Default::default()
                        }),
                        TableCell::text("Just now"),
                    ],
                })
                .collect();
            if reversed {
                rows.reverse();
                table.columns.reverse();
                for row in &mut rows {
                    row.cells.reverse();
                }
            }
            table.with_rich_rows(rows).into()
        })
    };
    let input_id = |ir: &CoreIR, key: &str| {
        let row_id = WidgetId::scoped(table_id.as_u128(), key);
        let cell_id = WidgetId::scoped(row_id.as_u128(), "name");
        let mut children = vec![cell_id];
        while let Some(id) = children.pop() {
            let node = &ir.nodes[&id];
            if matches!(&node.op, Op::Semantics(s) if s.role == Role::TextInput) {
                return id;
            }
            children.extend(node.children.iter().copied());
        }
        panic!("no nested text input in {key}");
    };
    let original = render(false);
    let reversed = render(true);
    for key in ["file-1", "file-2"] {
        assert_eq!(input_id(&original, key), input_id(&reversed, key));
    }
    assert_ne!(input_id(&original, "file-1"), input_id(&original, "file-2"));
}
