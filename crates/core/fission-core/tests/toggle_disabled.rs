use fission_core::authoring::{Lower, LoweringContext};
use fission_core::ui::{Checkbox, Radio, Switch};
use fission_core::{ActionEnvelope, ActionId, Env, RuntimeState};
use fission_ir::op::{Fill, Op, PaintOp};
use fission_ir::{CoreIR, Role, Semantics, WidgetId};

fn action(name: &str) -> ActionEnvelope {
    ActionEnvelope {
        id: ActionId::from_name(name),
        payload: vec![1, 2, 3],
    }
}

fn control_semantics(ir: &CoreIR, id: WidgetId) -> &Semantics {
    match &ir.nodes.get(&id).expect("lowered control root").op {
        Op::Semantics(semantics) => semantics,
        other => panic!("expected semantic control root, got {other:?}"),
    }
}

fn lowered(control: &impl Lower) -> (Env, CoreIR, WidgetId) {
    let env = Env::default();
    let runtime = RuntimeState::default();
    let (ir, id) = {
        let mut cx = LoweringContext::new(&env, &runtime, None, None);
        let id = control.lower(&mut cx);
        (cx.into_ir(), id)
    };
    (env, ir, id)
}

fn painted_colors(ir: &CoreIR) -> Vec<fission_ir::op::Color> {
    ir.nodes
        .values()
        .filter_map(|node| match &node.op {
            Op::Paint(PaintOp::DrawRect {
                fill: Some(Fill::Solid(color)),
                ..
            }) => Some(*color),
            Op::Paint(PaintOp::DrawRect {
                stroke: Some(stroke),
                ..
            }) => match &stroke.fill {
                Fill::Solid(color) => Some(*color),
                _ => None,
            },
            Op::Paint(PaintOp::DrawText { color, .. }) => Some(*color),
            _ => None,
        })
        .collect()
}

#[test]
fn controls_are_enabled_and_actionable_by_default() {
    let checkbox = Checkbox {
        on_toggle: Some(action("toggle-checkbox")),
        ..Default::default()
    };
    let (_, ir, id) = lowered(&checkbox);
    let semantics = control_semantics(&ir, id);
    assert_eq!(semantics.role, Role::Checkbox);
    assert!(!semantics.disabled);
    assert!(semantics.focusable);
    assert_eq!(semantics.actions.entries.len(), 1);

    let radio = Radio {
        on_select: Some(action("select-radio")),
        ..Default::default()
    };
    let (_, ir, id) = lowered(&radio);
    let semantics = control_semantics(&ir, id);
    assert_eq!(semantics.role, Role::Radio);
    assert!(!semantics.disabled);
    assert!(semantics.focusable);
    assert_eq!(semantics.actions.entries.len(), 1);

    let switch = Switch {
        on_toggle: Some(action("toggle-switch")),
        ..Default::default()
    };
    let (_, ir, id) = lowered(&switch);
    let semantics = control_semantics(&ir, id);
    assert_eq!(semantics.role, Role::Switch);
    assert!(!semantics.disabled);
    assert!(semantics.focusable);
    assert_eq!(semantics.actions.entries.len(), 1);
}

#[test]
fn disabled_controls_are_non_focusable_and_have_no_actions() {
    let checkbox = Checkbox {
        on_toggle: Some(action("toggle-checkbox")),
        ..Default::default()
    }
    .disabled(true);
    let (_, ir, id) = lowered(&checkbox);
    let semantics = control_semantics(&ir, id);
    assert!(semantics.disabled);
    assert!(!semantics.focusable);
    assert!(semantics.actions.entries.is_empty());
    assert!(!fission_core::hit_test::is_enabled_focus_node(&ir, id));

    let radio = Radio {
        on_select: Some(action("select-radio")),
        ..Default::default()
    }
    .disabled(true);
    let (_, ir, id) = lowered(&radio);
    let semantics = control_semantics(&ir, id);
    assert!(semantics.disabled);
    assert!(!semantics.focusable);
    assert!(semantics.actions.entries.is_empty());
    assert!(!fission_core::hit_test::is_enabled_focus_node(&ir, id));

    let switch = Switch {
        on_toggle: Some(action("toggle-switch")),
        ..Default::default()
    }
    .disabled(true);
    let (_, ir, id) = lowered(&switch);
    let semantics = control_semantics(&ir, id);
    assert!(semantics.disabled);
    assert!(!semantics.focusable);
    assert!(semantics.actions.entries.is_empty());
    assert!(!fission_core::hit_test::is_enabled_focus_node(&ir, id));
}

#[test]
fn disabled_controls_use_design_system_colors() {
    let checkbox = Checkbox {
        checked: true,
        label: Some("Checkbox".into()),
        ..Default::default()
    }
    .disabled(true);
    let (env, ir, _) = lowered(&checkbox);
    let colors = painted_colors(&ir);
    assert!(colors.contains(&env.theme.tokens.colors.text_muted));
    assert!(!colors.contains(&env.theme.tokens.colors.primary));

    let radio = Radio {
        checked: true,
        label: Some("Radio".into()),
        ..Default::default()
    }
    .disabled(true);
    let (env, ir, _) = lowered(&radio);
    let colors = painted_colors(&ir);
    assert!(colors.contains(&env.theme.tokens.colors.text_muted));
    assert!(!colors.contains(&env.theme.tokens.colors.primary));

    let switch = Switch {
        checked: true,
        ..Default::default()
    }
    .disabled(true);
    let (env, ir, _) = lowered(&switch);
    let colors = painted_colors(&ir);
    assert!(colors.contains(&env.theme.tokens.colors.surface_sunken));
    assert!(colors.contains(&env.theme.tokens.colors.text_muted));
    assert!(!colors.contains(&env.theme.tokens.colors.primary));
}

#[test]
fn disabled_switch_does_not_paint_a_stale_enabled_animation_color() {
    use fission_core::motion::{MotionPropertyId, MotionValue};
    use fission_ir::op::Color;

    let env = Env::default();
    let mut runtime = RuntimeState::default();
    let id = WidgetId::explicit("switch-with-stale-color");
    runtime.motion.values.insert(
        (id, MotionPropertyId::BackgroundColor),
        MotionValue::Color(Color::GREEN),
    );
    let switch = Switch {
        id: Some(id),
        checked: true,
        ..Default::default()
    }
    .track_colors(Color::RED, Color::GREEN)
    .disabled(true);

    let mut cx = LoweringContext::new(&env, &runtime, None, None);
    switch.lower(&mut cx);
    let colors = painted_colors(&cx.into_ir());
    assert!(colors.contains(&env.theme.tokens.colors.surface_sunken));
    assert!(!colors.contains(&Color::GREEN));
}

#[test]
fn switch_overrides_enabled_colors_without_overriding_disabled_colors() {
    use fission_ir::op::Color;

    let switch = Switch::default()
        .track_colors(Color::RED, Color::GREEN)
        .thumb_color(Color::BLUE);
    for (checked, track) in [(false, Color::RED), (true, Color::GREEN)] {
        let (_, ir, _) = lowered(&Switch {
            checked,
            ..switch.clone()
        });
        let colors = painted_colors(&ir);
        assert!(colors.contains(&track));
        assert!(colors.contains(&Color::BLUE));
    }
    let (env, ir, _) = lowered(&switch.disabled(true));
    let colors = painted_colors(&ir);
    assert!(colors.contains(&env.theme.tokens.colors.surface_sunken));
    assert!(colors.contains(&env.theme.tokens.colors.text_muted));
    assert!(!colors.contains(&Color::RED));
    assert!(!colors.contains(&Color::BLUE));
}
