use fission_core::authoring::BuildCtx;
use fission_core::ui::{Container, Row, SemanticsRegion, Text, Widget};
use fission_core::{build, GlobalState, View, WidgetId, WidgetIdExt};
use fission_ir::{AlignItems, LayoutOp, Op, Role};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutRect, LayoutSize};
use fission_widgets::{Drawer, DrawerSide};

#[derive(Default, Clone, Debug)]
struct State;
impl GlobalState for State {}

#[test]
fn test_drawer_registers_portal_when_open() {
    let mut runtime = fission_core::Runtime::default();
    runtime.add_app_state(Box::new(State)).unwrap();

    let mut ctx = BuildCtx::<State>::new();
    let env = fission_core::Env::default();
    let state = runtime.get_app_state::<State>().unwrap();
    let view = View::new(state, &runtime.runtime_state, &env, None);

    let drawer = Drawer {
        id: WidgetId::explicit("drawer"),
        side: DrawerSide::Left,
        is_open: true,
        on_dismiss: None,
        dismiss_semantics_identifier: None,
        content: Text::new("Drawer Content").into(),
        width: Some(250.0),
        motion: None,
    };

    let _: Widget = build::enter(&mut ctx, &view, || drawer.into());

    let portals_with_ids = ctx.take_portals();
    let portals: Vec<Widget> = portals_with_ids
        .into_iter()
        .map(|(id, node)| {
            if let Some(id) = id {
                fission_core::ui::Container::new(node).id(id).into()
            } else {
                node
            }
        })
        .collect();
    assert_eq!(
        portals.len(),
        1,
        "Drawer should register a portal when open"
    );
}

#[test]
fn inline_drawer_participates_in_the_row_and_never_owns_portal_focus() {
    let runtime = fission_core::RuntimeState::default();
    let env = fission_core::Env::default();
    let view = View::new(&(), &runtime, &env, None);
    let drawer_id = WidgetId::explicit("inline-drawer");
    let filter_id = WidgetId::explicit("inline-drawer.filter");
    let body_id = WidgetId::explicit("inline-drawer.body");
    let control = |id, width| {
        SemanticsRegion::new(Container::default().width(width).height(60.0))
            .id(id)
            .role(Role::Button)
            .focusable(true)
    };

    for open in [true, false] {
        let mut ctx = BuildCtx::<()>::new();
        let widget = build::enter(&mut ctx, &view, || {
            Row::default()
                .gap(12.0)
                .align_items(AlignItems::Start)
                .children(vec![
                    Drawer {
                        id: drawer_id,
                        is_open: open,
                        side: DrawerSide::Left,
                        width: Some(240.0),
                        dismiss_semantics_identifier: Some("should-not-exist".into()),
                        content: control(filter_id, 100.0).into(),
                        ..Default::default()
                    }
                    .inline(),
                    control(body_id, 100.0).into(),
                ])
                .into()
        });

        assert!(ctx.take_portals().is_empty());
        let ir = fission_core::internal::lower_widget_to_ir(&widget);
        assert!(ir.nodes.values().all(|node| match &node.op {
            Op::Semantics(semantics) =>
                semantics.role != Role::Dialog
                    && !semantics.is_focus_barrier
                    && semantics.identifier.as_deref() != Some("should-not-exist"),
            _ => true,
        }));
        let focusable = fission_core::hit_test::get_all_focusable_nodes(&ir);
        assert_eq!(
            focusable,
            if open {
                vec![filter_id, body_id]
            } else {
                vec![body_id]
            }
        );

        let input = fission_core::internal::build_layout_tree(&ir, &env);
        let snapshot = LayoutEngine::new()
            .compute_layout(
                &input,
                ir.root.expect("row root"),
                LayoutSize::new(800.0, 100.0),
                &|_| 0.0,
            )
            .expect("side-by-side layout");
        assert_eq!(
            snapshot.get_node_rect(body_id),
            Some(LayoutRect::new(
                if open { 252.0 } else { 0.0 },
                0.0,
                100.0,
                60.0
            ))
        );
        if open {
            assert_eq!(
                snapshot.get_node_rect(drawer_id),
                Some(LayoutRect::new(0.0, 0.0, 240.0, 60.0))
            );
        } else {
            // A Positioned node records its containing block, not the size
            // of its payload. The stable closed marker has no payload to
            // paint or hit-test; the sibling should remain interactive.
            let marker = &ir.nodes[&drawer_id];
            assert!(marker.children.is_empty());
            assert!(matches!(
                &marker.op,
                Op::Layout(LayoutOp::Positioned {
                    width: Some(width),
                    height: Some(height),
                    ..
                }) if *width == 0.0 && *height == 0.0
            ));
            assert!(!ir.nodes.contains_key(&filter_id));
            assert_eq!(
                fission_core::hit_test::hit_test(
                    &ir,
                    &snapshot,
                    &runtime.scroll,
                    LayoutPoint::new(50.0, 30.0)
                ),
                Some(body_id),
                "the closed drawer cannot intercept its sibling's pointer input"
            );
        }
    }
}
