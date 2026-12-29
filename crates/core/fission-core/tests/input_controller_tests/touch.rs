use super::*;
use fission_core::event::{PointerId, PointerKind};

struct Field {
    runtime: Runtime,
    ir: CoreIR,
    layout: LayoutSnapshot,
    id: WidgetId,
}

impl Field {
    fn new(value: &str) -> Self {
        let id = WidgetId::derived(31, &[0]);
        let scroll = WidgetId::derived(31, &[1]);
        let text = WidgetId::derived(31, &[2]);
        let ir = create_rich_text_input_tree(id, scroll, text, value, false);
        let mut layout = LayoutSnapshot::new(LayoutSize::new(800.0, 600.0));
        for (node, rect) in [
            (id, LayoutRect::new(180.0, 30.0, 200.0, 44.0)),
            (scroll, LayoutRect::new(200.0, 40.0, 160.0, 24.0)),
        ] {
            layout.nodes.insert(
                node,
                LayoutNodeGeometry {
                    rect,
                    content_size: rect.size,
                },
            );
        }
        let mut runtime = Runtime::default()
            .with_measurer(Arc::new(MockTextMeasurer))
            .with_clipboard(Arc::new(MockClipboard::new()));
        runtime.runtime_state.interaction.set_focused(Some(id));
        runtime
            .runtime_state
            .text_edit
            .sync_from_runtime(id, value, None, None, false);
        Self {
            runtime,
            ir,
            layout,
            id,
        }
    }

    fn state(&self) -> &fission_core::env::TextEditState {
        self.runtime.runtime_state.text_edit.get(self.id).unwrap()
    }

    fn send(&mut self, event: PointerEvent) {
        self.runtime
            .handle_input(InputEvent::Pointer(event), &self.ir, &self.layout)
            .unwrap();
    }

    fn down(&mut self, contact: u64) {
        self.send(PointerEvent::Down {
            pointer_id: PointerId::contact(contact),
            kind: PointerKind::Touch,
            point: LayoutPoint::new(270.0, 50.0),
            button: PointerButton::Primary,
            modifiers: 0,
        });
    }

    fn up(&mut self, contact: u64) {
        self.send(PointerEvent::Up {
            pointer_id: PointerId::contact(contact),
            kind: PointerKind::Touch,
            point: LayoutPoint::new(270.0, 50.0),
            button: PointerButton::Primary,
            modifiers: 0,
        });
    }

    fn move_to(&mut self, x: f32) {
        self.send(PointerEvent::Move {
            pointer_id: PointerId::contact(1),
            kind: PointerKind::Touch,
            point: LayoutPoint::new(x, 50.0),
            modifiers: 0,
        });
    }
}

#[test]
fn test_secondary_click_shows_text_toolbar_affordance() {
    let mut field = Field::new("abcdefghij");
    field.send(PointerEvent::Down {
        pointer_id: Default::default(),
        kind: PointerKind::Touch,
        point: LayoutPoint::new(248.0, 50.0),
        button: PointerButton::Secondary,
        modifiers: 0,
    });
    let affordances = &field.state().affordances;
    assert!(affordances.toolbar_visible);
    assert_eq!(
        affordances.toolbar_anchor,
        Some(LayoutPoint::new(48.0, 10.0))
    );
    assert!(!affordances.magnifier_visible);
}

#[test]
fn double_tap_selects_a_unicode_word_even_with_a_tap_action() {
    let mut field = Field::new("alpha café");
    if let Op::Semantics(sem) = &mut field.ir.nodes.get_mut(&field.id).unwrap().op {
        sem.actions.entries.push(ActionEntry {
            trigger: ActionTrigger::Default,
            action_id: 2,
            payload_data: Some(b"null".to_vec()),
        });
    }
    field.down(1);
    field.runtime.tick(70).unwrap();
    field.up(1);
    assert!(!field.state().affordances.toolbar_visible);
    field.runtime.tick(120).unwrap();
    field.down(2);
    assert_eq!(
        (field.state().anchor, field.state().caret),
        (6, "alpha café".len())
    );
    field.up(2);
    assert!(field.state().affordances.toolbar_visible);
}

#[test]
fn holding_opens_toolbar_before_release_and_cancellation_dismisses_it() {
    let mut field = Field::new("alpha beta");
    field.down(1);
    field.move_to(272.0);
    field.runtime.tick(500).unwrap();
    assert!(field
        .runtime
        .dispatch_due_long_press(&field.ir, &field.layout)
        .unwrap());
    assert_eq!(field.runtime.next_long_press_deadline(), None);
    assert_eq!((field.state().anchor, field.state().caret), (6, 10));
    assert!(field.state().affordances.toolbar_visible);
    field.send(PointerEvent::Cancel {
        pointer_id: PointerId::contact(1),
        kind: PointerKind::Touch,
        point: LayoutPoint::new(270.0, 50.0),
        modifiers: 0,
    });
    assert!(!field.state().affordances.toolbar_visible);
    field.down(2);
    assert_eq!(field.state().anchor, field.state().caret);
}

#[test]
fn idle_time_before_a_tap_is_not_part_of_the_hold() {
    let mut field = Field::new("alpha beta");
    let down = PointerEvent::Down {
        pointer_id: PointerId::contact(1),
        kind: PointerKind::Touch,
        point: LayoutPoint::new(270.0, 50.0),
        button: PointerButton::Primary,
        modifiers: 0,
    };
    field.runtime.with_pointer_time_offset(10_000, |runtime| {
        runtime
            .handle_input(InputEvent::Pointer(down), &field.ir, &field.layout)
            .unwrap();
    });
    assert_eq!(field.runtime.clock().current_time(), 0);
    assert_eq!(field.runtime.next_long_press_deadline(), Some(10_500));
    field.runtime.tick(10_020).unwrap();
    assert!(!field
        .runtime
        .dispatch_due_long_press(&field.ir, &field.layout)
        .unwrap());
    field.up(1);
    assert_eq!(field.state().anchor, field.state().caret);
    assert!(!field.state().affordances.toolbar_visible);
    field.runtime.tick(600).unwrap();
    field.down(2);
    assert_eq!(field.runtime.next_long_press_deadline(), Some(11_120));
    assert_eq!(field.state().anchor, field.state().caret);
}

#[test]
fn a_drag_back_to_the_start_is_not_a_hold() {
    let mut field = Field::new("alpha beta");
    field.down(1);
    field.move_to(221.0);
    assert_ne!(field.state().anchor, field.state().caret);
    field.move_to(270.0);
    field.runtime.tick(600).unwrap();
    field.up(1);
    assert_eq!(field.state().anchor, field.state().caret);
    assert!(!field.state().affordances.toolbar_visible);
}

#[test]
fn tapping_an_existing_selection_does_not_open_the_toolbar() {
    let mut field = Field::new("alpha beta");
    field.down(1);
    field
        .runtime
        .runtime_state
        .text_edit
        .set_caret(field.id, 10, Some(0));
    field.up(1);
    assert!(!field.state().affordances.toolbar_visible);
}

#[test]
fn holding_a_masked_field_does_not_reveal_word_boundaries() {
    let mut field = Field::new("alpha beta");
    set_masked(&mut field.ir, field.id, true);
    field.down(1);
    field.runtime.tick(600).unwrap();
    field.up(1);
    assert_eq!(field.state().anchor, field.state().caret);
    assert!(field.state().affordances.toolbar_visible);
}

#[test]
fn held_empty_field_offers_paste_and_dismisses_the_toolbar_after_insertion() {
    let mut field = Field::new("");
    field.down(1);
    field.runtime.tick(600).unwrap();
    field.up(1);
    assert!(field.state().affordances.toolbar_visible);
    field
        .runtime
        .clipboard_backend
        .as_ref()
        .unwrap()
        .set_text("café");
    let paste = test_text_input_toolbar_button_id(field.id, TextContextMenuAction::Paste);
    attach_focusable_overlay_node(
        &mut field.ir,
        &mut field.layout,
        field.id,
        paste,
        LayoutRect::new(205.0, 4.0, 56.0, 28.0),
    );
    if let Op::Semantics(sem) = &mut field.ir.nodes.get_mut(&paste).unwrap().op {
        sem.focus_policy = fission_ir::FocusPolicy::PreserveCurrentOnPointer;
    }
    field.send(PointerEvent::Down {
        pointer_id: PointerId::contact(2),
        kind: PointerKind::Touch,
        point: LayoutPoint::new(220.0, 16.0),
        button: PointerButton::Primary,
        modifiers: 0,
    });
    assert_eq!(field.state().committed_text(), "café");
    assert!(!field.state().affordances.toolbar_visible);
    assert_eq!(
        field.runtime.runtime_state.interaction.focused,
        Some(field.id)
    );
}
