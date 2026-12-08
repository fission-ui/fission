#[path = "support/text_controller.rs"]
mod support;

use fission_core::action::ActionId;
use fission_core::event::{
    InputEvent, PointerButton, PointerEvent, PointerId, PointerKind, MOD_CTRL,
};
use fission_core::input::gesture::GestureController;
use fission_core::{input::InputController, WidgetId};
use fission_ir::semantics::{ActionTrigger, Role};
use fission_ir::{ActionEntry, ActionSet, CoreIR, Op, Semantics};
use fission_layout::{LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};
use std::sync::Arc;
use support::{setup_ctx, MockClipboard};

#[test]
fn modified_pointer_activation_reaches_action_input() {
    let node_id = WidgetId::explicit("modifier-click-target");
    let action_id = ActionId::from_name("tests::modifier_click");
    let mut ir = CoreIR::default();
    ir.add_node(
        node_id,
        Op::Semantics(Semantics {
            role: Role::Button,
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: action_id.as_u128(),
                    payload_data: Some(Vec::new()),
                }],
            },
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(node_id);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 100.0));
    layout.nodes.insert(
        node_id,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, 100.0, 100.0),
            content_size: LayoutSize::new(100.0, 100.0),
        },
    );
    let mut text_edit = support::TextEditStateMap::default();
    let mut interaction = support::InteractionStateMap::default();
    let mut scroll = support::ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard: Arc<dyn support::Clipboard> = Arc::new(MockClipboard::new());
    let mut context = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        None,
    );

    let point = LayoutPoint::new(20.0, 30.0);
    let mut controller = GestureController;
    controller.handle_event(
        &mut context,
        &InputEvent::Pointer(PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: MOD_CTRL,
        }),
    );
    assert!(controller.handle_event(
        &mut context,
        &InputEvent::Pointer(PointerEvent::Up {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: MOD_CTRL,
        }),
    ));

    let (_, action, input) = context
        .dispatched_actions
        .first()
        .expect("pointer activation dispatches the action");
    assert_eq!(action.id, action_id);
    assert_eq!(input.pointer_modifiers(), Some(MOD_CTRL));
    assert_eq!(input.as_pointer(), Some((20.0, 30.0, 0.0, 0.0)));
}
