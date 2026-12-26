use fission_core::authoring::BuildCtx;
use fission_core::ui::{Row, Text, Widget};
use fission_core::{build, GlobalState, View, WidgetId, WidgetIdExt};
use fission_widgets::Tooltip;

#[derive(Default, Clone, Debug)]
struct State;
impl GlobalState for State {}

fn tooltip_owners(ids: [WidgetId; 2], parent: Option<WidgetId>) -> Vec<WidgetId> {
    let runtime = fission_core::RuntimeState::default();
    let mut ctx = BuildCtx::<State>::new();
    let env = fission_core::Env::default();
    let view = View::new(&State, &runtime, &env, None);
    let row: Widget = build::enter(&mut ctx, &view, || {
        let render = || {
            let children = ids
                .into_iter()
                .map(|id| {
                    Tooltip {
                        id,
                        child: Text::new("item").into(),
                        text: "hint".into(),
                        is_visible: true,
                        ..Default::default()
                    }
                    .into()
                })
                .collect();
            Row::default().children(children).into()
        };
        match parent {
            Some(id) => build::with_widget_id(id, render),
            None => render(),
        }
    });
    let owners = ctx
        .take_portals()
        .into_iter()
        .map(|(id, _)| id.unwrap())
        .collect::<Vec<_>>();
    let mut cx = fission_core::authoring::LoweringContext::new(&env, &runtime, None, None);
    fission_core::authoring::lower_widget(&row, &mut cx);
    cx.try_into_ir().expect("tooltip anchors must not collide");
    owners
}

#[test]
fn supplied_ids_win_over_an_enclosing_component_id() {
    let ids = [
        WidgetId::explicit("play-tip"),
        WidgetId::explicit("stop-tip"),
    ];
    assert_eq!(tooltip_owners(ids, Some(WidgetId::explicit("player"))), ids);
}

#[test]
fn sibling_default_tooltips_get_distinct_repeatable_ids() {
    let defaults = [Tooltip::default().id; 2];
    for parent in [None, Some(WidgetId::explicit("player"))] {
        let first = tooltip_owners(defaults, parent);
        assert_ne!(first[0], first[1]);
        assert_eq!(first, tooltip_owners(defaults, parent));
    }
}

#[test]
fn test_tooltip_registers_portal_when_hovered() {
    let mut runtime = fission_core::Runtime::default();
    runtime.add_app_state(Box::new(State)).unwrap();

    let tooltip_id = WidgetId::explicit("test_tooltip");
    let node_id = WidgetId::derived(tooltip_id.as_u128(), &[]);

    // Simulate hover
    runtime.runtime_state.interaction.set_hovered(node_id, true);

    let mut ctx = BuildCtx::<State>::new();
    let env = fission_core::Env::default();
    let view = View::new(
        runtime.get_app_state::<State>().unwrap(),
        &runtime.runtime_state,
        &env,
        None,
    );

    let tooltip = Tooltip {
        id: tooltip_id,
        child: fission_core::ui::widgets::spacer::Spacer::default().into(),
        text: "hello".into(),
        is_visible: false,
        motion: None,
    };

    let _: Widget = build::enter(&mut ctx, &view, || {
        build::with_widget_id(WidgetId::explicit("parent"), || tooltip.into())
    });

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
        "Tooltip should register a portal when hovered"
    );
}
