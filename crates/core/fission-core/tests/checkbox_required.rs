use fission_core::internal;
use fission_core::ui::{Checkbox, Widget};
use fission_ir::{Op, Role, Semantics, WidgetId};

fn control_semantics(ir: &fission_ir::CoreIR, id: WidgetId) -> &Semantics {
    match &ir.nodes.get(&id).expect("checkbox semantics node").op {
        Op::Semantics(semantics) => semantics,
        other => panic!("expected checkbox semantics, got {other:?}"),
    }
}

#[test]
fn required_checkbox_exposes_required_accessibility_state() {
    let id = WidgetId::explicit("required-checkbox");
    let widget: Widget = Checkbox {
        id: Some(id),
        checked: true,
        label: Some("Accept the terms".into()),
        ..Default::default()
    }
    .required(true)
    .into();

    let ir = internal::lower_widget_to_ir(&widget);
    let semantics = control_semantics(&ir, id);

    assert_eq!(semantics.role, Role::Checkbox);
    assert_eq!(semantics.label.as_deref(), Some("Accept the terms"));
    assert_eq!(semantics.checked, Some(true));
    assert!(semantics.required);
}

#[test]
fn optional_checkbox_does_not_expose_required_accessibility_state() {
    let id = WidgetId::explicit("optional-checkbox");
    let widget: Widget = Checkbox {
        id: Some(id),
        checked: false,
        label: Some("Remember this choice".into()),
        ..Default::default()
    }
    .into();

    let ir = internal::lower_widget_to_ir(&widget);
    let semantics = control_semantics(&ir, id);

    assert_eq!(semantics.role, Role::Checkbox);
    assert_eq!(semantics.label.as_deref(), Some("Remember this choice"));
    assert_eq!(semantics.checked, Some(false));
    assert!(!semantics.required);
}

#[test]
fn required_form_field_context_marks_checkbox_required() {
    let id = WidgetId::explicit("context-required-checkbox");
    let checkbox: Widget = Checkbox {
        id: Some(id),
        label: Some("Confirm the selection".into()),
        ..Default::default()
    }
    .into();
    let widget = checkbox.with_form_field_relationships(Vec::new(), Vec::new(), true, None);

    let ir = internal::lower_widget_to_ir(&widget);
    let semantics = control_semantics(&ir, id);

    assert_eq!(semantics.role, Role::Checkbox);
    assert_eq!(semantics.label.as_deref(), Some("Confirm the selection"));
    assert!(semantics.required);
}
