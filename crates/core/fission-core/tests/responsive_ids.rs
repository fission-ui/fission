use fission_core::authoring::LoweringContext;
use fission_core::hit_test::is_in_active_responsive_branch;
use fission_core::internal::{build_layout_tree, lower_widget};
use fission_core::ui::{Container, Responsive, Widget};
use fission_core::{Env, RuntimeState, WidgetId};
use fission_layout::{LayoutEngine, LayoutSize};

#[test]
fn scoped_ids_stay_stable_while_container_layout_switches_branches() {
    let responsive = WidgetId::explicit("settings.layout");
    let wide = WidgetId::scoped(responsive.as_u128(), "wide");
    let compact = WidgetId::scoped(responsive.as_u128(), "compact");
    let wide_id = WidgetId::scoped(wide.as_u128(), "editor");
    let compact_id = WidgetId::scoped(compact.as_u128(), "editor");
    let editor = |id| Container {
        id: Some(id),
        ..Container::default().width(80.0).height(20.0)
    };
    let env = Env::default();
    let runtime = RuntimeState::default();
    let mut engine = LayoutEngine::new();

    for (width, active, inactive) in [
        (900.0, wide_id, compact_id),
        (600.0, compact_id, wide_id),
        (900.0, wide_id, compact_id),
    ] {
        let widget: Widget = Container::new(
            Responsive::new_with_id(responsive, || editor(wide_id))
                .case_max_width_with(720.0, || editor(compact_id))
                .container_query(),
        )
        .width(width)
        .into();
        let mut lowering = LoweringContext::new(&env, &runtime, None, None);
        let root = lower_widget(&widget, &mut lowering);
        lowering.set_root(root);
        let ir = lowering.ir();
        let input = build_layout_tree(ir, &env);
        let layout = engine
            .compute_layout(&input, root, LayoutSize::new(1_200.0, 100.0), &|_| 0.0)
            .expect("responsive layout");

        assert!(ir.nodes.contains_key(&wide_id));
        assert!(ir.nodes.contains_key(&compact_id));
        assert!(layout.get_node_rect(active).is_some());
        assert!(layout.get_node_rect(inactive).is_none());
        assert!(is_in_active_responsive_branch(ir, &layout, active));
        assert!(!is_in_active_responsive_branch(ir, &layout, inactive));
    }
}
