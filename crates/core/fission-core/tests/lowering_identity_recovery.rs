use fission_core::authoring::{IrBuilder, Lower, LoweringContext};
use fission_core::ui::{Button, ButtonContent, ButtonIconContent, Column, Icon, Text};
use fission_core::{internal, Env, RuntimeState, Widget, WidgetId, WidgetIdExt};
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
fn default_lowering_replaces_the_whole_invalid_tree_with_an_inert_alert() {
    let root = WidgetId::explicit("recovery.shell-root");
    let ir = internal::lower_widget_to_ir_with_root(&duplicate_tree(), root);
    assert_eq!(ir.root, Some(root));
    assert!(!ir
        .nodes
        .contains_key(&WidgetId::explicit("recovery.duplicate")));
    let alert = ir.nodes.values().find_map(|node| match &node.op {
        Op::Semantics(semantics) if semantics.role == Role::Alert => Some(semantics),
        _ => None,
    });
    assert_eq!(
        alert.unwrap().identifier.as_deref(),
        Some("fission.lowering-error")
    );
    assert!(ir.nodes.values().all(|node| match &node.op {
        Op::Semantics(semantics) => semantics.actions.entries.is_empty(),
        _ => true,
    }));
    for node in ir.nodes.values() {
        for child in &node.children {
            assert!(
                ir.nodes.contains_key(child),
                "fallback must be a complete tree"
            );
        }
    }
    assert!(ir.nodes.values().any(|node| node
        .op
        .text()
        .is_some_and(|text| { text.contains("conflicting widget identities") })));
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
            .expect("diagnostic screen must pass real layout");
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
fn diagnostic_screen_resolves_messages_from_the_active_locale() {
    let mut env = Env::default();
    env.locale = "es-ES".into();
    env.i18n.add_bundle(fission_i18n::TranslationBundle {
        locale: env.locale.clone(),
        messages: std::collections::HashMap::from([
            (
                "fission.error.widget_identity.message".into(),
                "No se puede mostrar esta pantalla.".into(),
            ),
            (
                "fission.error.widget_identity.title".into(),
                "Error de pantalla".into(),
            ),
        ]),
    });
    let ir = internal::lower_widget_to_ir_in(&env, &duplicate_tree(), WidgetId::app_root());
    assert!(ir.nodes.values().any(|node| node
        .op
        .text()
        .is_some_and(|text| { text == "No se puede mostrar esta pantalla." })));
    assert!(ir.nodes.values().any(|node| matches!(
        &node.op, Op::Semantics(semantics) if semantics.label.as_deref() == Some("Error de pantalla")
    )));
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
