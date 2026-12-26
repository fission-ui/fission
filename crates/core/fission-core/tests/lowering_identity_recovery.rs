use fission_core::authoring::{IrBuilder, Lower, LoweringContext};
use fission_core::ui::{
    Button, ButtonContent, ButtonIconContent, Column, Icon, Row, Text, TextInput, TextInputEditor,
};
use fission_core::{
    internal, ActionEnvelope, ActionId, Env, GlobalState, InputEvent, LayoutPoint, LayoutSize,
    LayoutSnapshot, PointerButton, PointerEvent, Runtime, RuntimeState, Widget, WidgetId,
    WidgetIdExt,
};
use fission_ir::{CoreIR, Op, PaintOp, Role, StructuralOp};

fn duplicate_tree() -> Widget {
    let duplicate = WidgetId::explicit("recovery.duplicate");
    Column {
        children: vec![
            Text::new("first value").id(duplicate),
            Text::new("second value").id(duplicate),
            Button {
                icon_content: Some(ButtonIconContent::new(Icon::path("M0 0L1 1"), "Later")),
                ..Default::default()
            }
            .into(),
        ],
        ..Default::default()
    }
    .into()
}

#[test]
fn duplicates_return_an_error_without_overwriting_the_first_node() {
    let env = Env::default();
    let runtime = RuntimeState::default();
    let mut context = LoweringContext::new(&env, &runtime, None, None);
    let duplicate = WidgetId::explicit("recovery.duplicate");
    let root = internal::lower_widget(&duplicate_tree(), &mut context);
    context.set_root(root);
    let paint = context.ir().nodes[&duplicate].children[0];
    let existing = context.ir().nodes[&paint].op.text().unwrap();
    assert_eq!(existing, "first value");
    let error = context
        .try_into_ir()
        .expect_err("invalid tree must not escape");
    assert_eq!(error.node_id, duplicate);
    assert_eq!(error.existing_kind, "layout");
    assert_eq!(error.incoming_kind, "layout");
    let diagnostic = error.to_string();
    assert!(!diagnostic.contains("first value"));
    assert!(!diagnostic.contains("second value"));
    assert!(
        !diagnostic.contains("Later"),
        "later siblings are not the failing branch"
    );
}

#[test]
fn a_private_icon_conflict_reports_the_owning_button_and_named_region() {
    let icon = Icon {
        id: Some(WidgetId::explicit("recovery.reused-icon")),
        ..Icon::path("M0 0L1 1")
    };
    let second_button = WidgetId::explicit("recovery.delete-item");
    let widget: Widget = fission_core::ui::SemanticsRegion::new(Column {
        children: vec![
            Button {
                id: Some(WidgetId::explicit("recovery.open-item")),
                icon_content: Some(ButtonIconContent::new(icon.clone(), "Open item")),
                ..Default::default()
            }
            .into(),
            Button {
                id: Some(second_button),
                icon_content: Some(ButtonIconContent::new(icon, "Delete item")),
                ..Default::default()
            }
            .into(),
        ],
        ..Default::default()
    })
    .identifier("toolbar.actions")
    .label("Item actions")
    .into();
    let env = Env::default();
    let runtime = RuntimeState::default();
    let mut context = LoweringContext::new(&env, &runtime, None, None);
    internal::lower_widget(&widget, &mut context);
    let error = context.try_into_ir().unwrap_err();
    let diagnostic = error.to_string();
    assert!(error.widget_path[0].to_lowercase().contains("button"));
    assert!(diagnostic.contains("Delete item"));
    assert!(diagnostic.contains(&second_button.to_string()));
    assert!(diagnostic.contains("toolbar.actions"));
    assert!(!diagnostic.contains("Open item"));
}

#[test]
fn default_lowering_replaces_only_the_conflicting_child() {
    let root = WidgetId::explicit("recovery.shell-root");
    let ir = internal::lower_widget_to_ir_with_root(&duplicate_tree(), root);
    assert_eq!(ir.root, Some(root));
    let [first, marker, later] = ir.nodes[&root].children[..] else {
        panic!("all three slots should still exist");
    };
    assert_eq!(first, WidgetId::explicit("recovery.duplicate"));
    let Op::Semantics(alert) = &ir.nodes[&marker].op else {
        panic!("missing marker")
    };
    assert_eq!(alert.role, Role::Alert);
    assert_eq!(alert.identifier.as_deref(), Some("fission.lowering-error"));
    assert!(alert.actions.entries.is_empty());
    assert!(
        matches!(&ir.nodes[&later].op, Op::Semantics(s) if s.label.as_deref() == Some("Later"))
    );
    assert!(ir
        .nodes
        .values()
        .any(|n| n.op.text().as_deref() == Some("first value")));
    assert!(!ir
        .nodes
        .values()
        .any(|n| n.op.text().as_deref() == Some("second value")));
    assert_tree(&ir);
    let env = Env::default();
    let input = internal::build_layout_tree(&ir, &env);
    for width in [320.0, 800.0] {
        fission_layout::LayoutEngine::new()
            .compute_layout(
                &input,
                root,
                fission_layout::LayoutSize::new(width, 600.0),
                &|_| 0.0,
            )
            .expect("recovered tree must pass real layout");
    }
}

#[test]
fn duplicate_identity_is_safe_in_a_non_unwinding_draw_callback() {
    extern "C" fn draw() -> usize {
        internal::lower_widget_to_ir(&duplicate_tree()).nodes.len()
    }
    assert!(draw() > 0);
}

#[test]
fn diagnostic_marker_resolves_its_label_from_the_active_locale() {
    let mut env = Env::default();
    env.locale = "es-ES".into();
    env.i18n.add_bundle(fission_i18n::TranslationBundle {
        locale: env.locale.clone(),
        messages: std::collections::HashMap::from([(
            "fission.error.widget_identity.title".into(),
            "Identidad de widget duplicada".into(),
        )]),
    });
    let ir = internal::lower_widget_to_ir_in(&env, &duplicate_tree(), WidgetId::app_root());
    assert!(ir.nodes.values().any(|node| matches!(
        &node.op, Op::Semantics(semantics) if semantics.label.as_deref() == Some("Identidad de widget duplicada")
    )));
}

fn assert_tree(ir: &CoreIR) {
    let mut pending = vec![(ir.root.unwrap(), None)];
    let mut visited = std::collections::HashSet::new();
    while let Some((id, parent)) = pending.pop() {
        assert!(visited.insert(id), "node {id} appears twice");
        let node = &ir.nodes[&id];
        assert_eq!(node.parent, parent, "wrong parent for {id}");
        pending.extend(node.children.iter().map(|child| (*child, Some(id))));
    }
    assert_eq!(visited.len(), ir.nodes.len(), "orphan nodes after rollback");
}

#[test]
fn repeated_conflicts_keep_distinct_markers_when_an_unrelated_error_is_fixed() {
    let root = WidgetId::explicit("toolbar");
    let markers = |other_conflict: bool| {
        let earlier = WidgetId::explicit("unrelated");
        let repeated = WidgetId::explicit("repeated");
        let row = Row::default()
            .children(vec![
                Text::new("one").id(earlier),
                Text::new("two").id(if other_conflict {
                    earlier
                } else {
                    WidgetId::explicit("corrected")
                }),
                Text::new("first").id(repeated),
                Text::new("second").id(repeated),
                Text::new("third").id(repeated),
            ])
            .id(root);
        let ir = internal::lower_widget_to_ir(&row);
        assert_tree(&ir);
        let slots = &ir.nodes[&root].children;
        assert_eq!(slots[2], repeated);
        for id in &slots[3..] {
            assert!(matches!(&ir.nodes[id].op, Op::Semantics(s) if s.role == Role::Alert));
        }
        [slots[3], slots[4]]
    };
    assert_eq!(markers(true), markers(false));
}

#[test]
fn a_child_cannot_steal_its_still_open_parents_id() {
    let parent = WidgetId::explicit("parent");
    let child = WidgetId::explicit("child");
    let widget: Widget = Column::default()
        .children(vec![
            Text::new("conflict").id(parent),
            Text::new("ok").id(child),
        ])
        .id(parent);
    let ir = internal::lower_widget_to_ir(&widget);
    assert_tree(&ir);
    assert_eq!(ir.root, Some(parent));
    let slots = &ir.nodes[&parent].children;
    assert_eq!(slots[1], child);
    assert!(matches!(&ir.nodes[&slots[0]].op, Op::Semantics(s) if s.role == Role::Alert));
}

#[test]
fn failed_subtrees_do_not_leave_orphan_actions_or_input_metadata() {
    let parent = WidgetId::explicit("panel");
    let original = WidgetId::explicit("original");
    let discarded = WidgetId::explicit("discarded");
    let widget: Widget = Row {
        children: vec![
            Column::default()
                .children(vec![TextInput::default().value("keep").id(original)])
                .id(parent),
            Column::default()
                .children(vec![
                    TextInput::default().value("discard").id(discarded),
                    Button {
                        on_press: Some(ActionEnvelope {
                            id: ActionId::from_u128(101),
                            payload: vec![],
                        }),
                        ..Default::default()
                    }
                    .into(),
                ])
                .id(parent),
            TextInputEditor::new(original, TextInput::default().value("not the owner")).into(),
        ],
        ..Default::default()
    }
    .into();
    let ir = internal::lower_widget_to_ir(&widget);
    assert_tree(&ir);
    assert!(ir.custom_render_objects.contains_key(&original));
    assert!(!ir.nodes.contains_key(&discarded));
    assert!(!ir.custom_render_objects.contains_key(&discarded));
    assert!(
        matches!(&ir.nodes[&original].op, Op::Semantics(s) if s.value.as_deref() == Some("keep"))
    );
    assert_eq!(
        ir.nodes
            .values()
            .filter(|n| matches!(&n.op, Op::Semantics(s) if s.role == Role::Alert))
            .count(),
        2
    );
}

fn frame(
    widget: &Widget,
    runtime: &Runtime,
    previous: Option<&LayoutSnapshot>,
) -> (CoreIR, LayoutSnapshot) {
    let env = Env::default();
    let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, previous);
    let root = internal::lower_widget(widget, &mut cx);
    cx.set_root(root);
    let ir = cx.into_ir();
    assert_tree(&ir);
    let input = internal::build_layout_tree(&ir, &env);
    let layout = fission_layout::LayoutEngine::new()
        .compute_layout(
            &input,
            ir.root.unwrap(),
            LayoutSize::new(320.0, 480.0),
            &|_| 0.0,
        )
        .unwrap();
    (ir, layout)
}

fn center(layout: &LayoutSnapshot, id: WidgetId) -> LayoutPoint {
    let rect = layout.nodes[&id].rect;
    LayoutPoint::new(rect.x() + rect.width() / 2., rect.y() + rect.height() / 2.)
}

fn tooltip(ir: &CoreIR) -> Option<&str> {
    ir.nodes.values().find_map(|node| match &node.op {
        Op::Semantics(s) if s.role == Role::Tooltip => s.label.as_deref(),
        _ => None,
    })
}

#[test]
fn marker_hover_and_keyboard_focus_preserve_layout_and_sibling_actions() -> anyhow::Result<()> {
    use fission_core::ui::{Overlay, SemanticsRegion};
    use fission_core::TextEditSource;
    #[derive(Debug, Default)]
    struct Presses(Vec<u8>);
    impl GlobalState for Presses {}
    const PRESS: ActionId = ActionId::from_u128(328);
    let mut runtime = Runtime::default();
    runtime.add_app_state(Box::new(Presses::default()))?;
    runtime.register_reducer::<Presses>(PRESS, |state, action, _| {
        state.0.extend_from_slice(&action.payload);
        Ok(())
    })?;
    let first = WidgetId::explicit("controls.open");
    let last = WidgetId::explicit("controls.next");
    let row = WidgetId::explicit("controls");
    let button = |id, label: &'static str, number| -> Widget {
        Button {
            id: Some(id),
            icon_content: Some(ButtonIconContent::new(Icon::path("M0 0L1 1"), label)),
            on_press: Some(ActionEnvelope {
                id: PRESS,
                payload: vec![number],
            }),
            ..Default::default()
        }
        .into()
    };
    let widget: Widget = Overlay {
        content: SemanticsRegion::new(
            Row::default()
                .gap(16.0)
                .children(vec![
                    button(first, "Open", 1),
                    button(first, "Delete", 2),
                    button(last, "Next", 3),
                ])
                .id(row),
        )
        .identifier("toolbar.actions")
        .into(),
        ..Default::default()
    }
    .into();
    let (ir, layout) = frame(&widget, &runtime, None);
    let marker = ir.nodes[&row].children[1];
    assert!(tooltip(&ir).is_none());
    let moved = |point| {
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            modifiers: 0,
        })
    };
    runtime.handle_input(moved(center(&layout, marker)), &ir, &layout)?;
    let (hovered, next) = frame(&widget, &runtime, Some(&layout));
    assert_eq!(hovered.root, ir.root);
    for id in [row, first, marker, last] {
        assert_eq!(next.nodes[&id].rect, layout.nodes[&id].rect);
    }
    let message = tooltip(&hovered).expect("hover reveals diagnostics");
    assert!(message.contains("Duplicate widget ID") && message.contains("Delete"));
    assert!(message.contains("toolbar.actions") && !message.contains("Open"));
    runtime.handle_input(moved(LayoutPoint::new(300., 425.)), &hovered, &next)?;
    let (normal, layout) = frame(&widget, &runtime, Some(&next));
    assert!(tooltip(&normal).is_none());
    runtime.set_focused_widget(&normal, Some(marker), TextEditSource::Keyboard)?;
    let (focused, _) = frame(&widget, &runtime, Some(&layout));
    assert_eq!(tooltip(&focused), Some(message));
    for id in [first, marker, last] {
        let point = center(&layout, id);
        for event in [
            PointerEvent::Down {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            },
            PointerEvent::Up {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            },
        ] {
            let (ir, current) = frame(&widget, &runtime, Some(&layout));
            runtime.handle_input(InputEvent::Pointer(event), &ir, &current)?;
        }
    }
    assert_eq!(runtime.get_app_state::<Presses>().unwrap().0, [1, 3]);
    Ok(())
}

#[test]
fn a_later_valid_frame_uses_the_original_identities_normally() {
    let _ = internal::lower_widget_to_ir(&duplicate_tree());
    let id = WidgetId::explicit("recovery.duplicate");
    let ir = internal::lower_widget_to_ir(&Text::new("corrected").id(id));
    assert_eq!(ir.root, Some(id));
    let paint = ir.nodes[&id].children[0];
    assert_eq!(ir.nodes[&paint].op.text().unwrap(), "corrected");
}

#[test]
fn scoped_environments_propagate_identity_errors() {
    let env = Env::default();
    let scoped_env = env.clone();
    let runtime = RuntimeState::default();
    let mut context = LoweringContext::new(&env, &runtime, None, None);
    let id = WidgetId::explicit("recovery.scoped");
    IrBuilder::new(id, Op::Structural(StructuralOp::Group { stable_hash: 1 })).build(&mut context);
    context.with_env(&scoped_env, |context| {
        IrBuilder::new(id, Op::Structural(StructuralOp::Group { stable_hash: 2 })).build(context);
    });
    assert_eq!(context.try_into_ir().unwrap_err().node_id, id);
}

#[test]
fn explicit_icons_own_their_private_paint_ids_when_a_parent_scope_is_reentered() {
    let env = Env::default();
    let runtime = RuntimeState::default();
    let mut context = LoweringContext::new(&env, &runtime, None, None);
    let owner = WidgetId::explicit("recovery.icon-owner");
    let first = Icon {
        id: Some(WidgetId::explicit("recovery.icon-first")),
        ..Icon::path("M0 0L1 1")
    };
    let second = Icon {
        id: Some(WidgetId::explicit("recovery.icon-second")),
        ..Icon::path("M0 0L1 1")
    };
    context.with_scope(owner, |context| first.lower(context));
    context.with_scope(owner, |context| second.lower(context));
    let ir = context.try_into_ir().expect("distinct icon identities");
    let paint = |id| ir.nodes[&id].children[0];
    assert_ne!(paint(first.id.unwrap()), paint(second.id.unwrap()));
}

#[test]
fn button_icon_slots_remain_unique_across_independent_buttons_and_states() {
    let env = Env::default();
    for focused in [false, true] {
        for loading in [false, true] {
            let first = WidgetId::explicit("recovery.button.first");
            let mut runtime = RuntimeState::default();
            if focused {
                runtime.interaction.set_focused(Some(first));
            }
            let icon = Icon::path("M0 0L1 1");
            let widget: Widget = Column {
                children: vec![
                    Button {
                        id: Some(first),
                        icon_content: Some(ButtonIconContent::new(icon.clone(), "First")),
                        loading,
                        ..Default::default()
                    }
                    .into(),
                    Button {
                        id: Some(WidgetId::explicit("recovery.button.second")),
                        content: Some(
                            ButtonContent::new("Second")
                                .leading_icon(icon.clone())
                                .trailing_icon(icon),
                        ),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into();
            let mut context = LoweringContext::new(&env, &runtime, None, None);
            let root = internal::lower_widget(&widget, &mut context);
            context.set_root(root);
            let ir: CoreIR = context.try_into_ir().expect("independent icon slots");
            assert!(
                ir.nodes
                    .values()
                    .filter(|node| matches!(node.op, Op::Paint(PaintOp::DrawPath { .. })))
                    .count()
                    >= 3
            );
        }
    }
}
