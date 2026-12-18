use super::*;
use fission_core::authoring::CustomPointerEvent;
use fission_core::internal::CustomHitResult;

fn test_render_node(mouse_grabbed: bool) -> TerminalRenderNode {
    let session = TerminalSession::spawn(TerminalLaunchConfig {
        program: Some("sh".into()),
        args: vec!["-c".into(), "sleep 30".into()],
        ..Default::default()
    })
    .expect("spawn test terminal");
    let snapshot = TerminalSnapshot {
        lines: Vec::new(),
        cols: 80,
        rows: 24,
        cursor_x: 0,
        cursor_y: 0,
        cursor_shape: CursorShape::SteadyBar,
        cursor_visible: false,
        palette: ColorPalette::default(),
        title: String::new(),
        scrollback_offset: 0,
        selection: None,
        mouse_grabbed,
        alt_screen_active: false,
    };
    TerminalRenderNode::new(
        session,
        snapshot,
        800.0,
        480.0,
        13.0,
        18.0,
        estimated_cell_width(13.0),
        10.0,
        8.0,
        false,
    )
}

fn terminal_pointer_handled(node: &TerminalRenderNode, event: PointerEvent) -> bool {
    let point = match &event {
        PointerEvent::Down { point, .. }
        | PointerEvent::Move { point, .. }
        | PointerEvent::Up { point, .. }
        | PointerEvent::Cancel { point, .. } => *point,
        PointerEvent::Scroll { point, .. } | PointerEvent::Magnify { point, .. } => *point,
    };
    node.handle_pointer_event(
        WidgetId::explicit("terminal-pointer-test"),
        &CustomPointerEvent {
            event,
            local_point: point,
            hit_result: CustomHitResult::inside(None),
            captured: false,
        },
        LayoutRect::new(0.0, 0.0, 800.0, 480.0),
    )
    .result
    .handled
}

#[test]
fn secondary_pointer_bubbles_without_mouse_reporting_and_is_consumed_when_grabbed() {
    let point = LayoutPoint::new(20.0, 20.0);
    let secondary_down = || PointerEvent::Down {
        pointer_id: fission_core::event::PointerId::MOUSE,
        kind: fission_core::event::PointerKind::Mouse,
        point,
        button: fission_core::event::PointerButton::Secondary,
        modifiers: 0,
    };
    let secondary_up = || PointerEvent::Up {
        pointer_id: fission_core::event::PointerId::MOUSE,
        kind: fission_core::event::PointerKind::Mouse,
        point,
        button: fission_core::event::PointerButton::Secondary,
        modifiers: 0,
    };
    let move_event = || PointerEvent::Move {
        pointer_id: fission_core::event::PointerId::MOUSE,
        kind: fission_core::event::PointerKind::Mouse,
        point,
        modifiers: 0,
    };

    let ordinary_terminal = test_render_node(false);
    assert!(!terminal_pointer_handled(
        &ordinary_terminal,
        secondary_down()
    ));
    assert!(!terminal_pointer_handled(&ordinary_terminal, move_event()));
    assert!(!terminal_pointer_handled(
        &ordinary_terminal,
        secondary_up()
    ));

    let mouse_reporting_terminal = test_render_node(true);
    assert!(terminal_pointer_handled(
        &mouse_reporting_terminal,
        secondary_down()
    ));
    assert!(terminal_pointer_handled(
        &mouse_reporting_terminal,
        move_event()
    ));
    assert!(terminal_pointer_handled(
        &mouse_reporting_terminal,
        secondary_up()
    ));
}
