use fission::prelude::*;
use fission::widgets::Tooltip;
use fission_core::authoring::{BuildCtx, LoweringContext};
use fission_core::ui::{Overlay, ZStack};
use fission_core::{build, internal, Runtime, View};
use fission_ir::{CoreIR, Op};

#[derive(Debug, Default)]
struct State;
impl GlobalState for State {}

fission_component! {
    Queue<State> {}
    view(_queue, _state, _cx) => Row(
        children: [
            for (key, title) in [("a", "Play"), ("a", "Rejected"), ("b", "Next")] {
                Tooltip(key: key, text: title, is_visible: true, child: Text(title))
            },
        ],
    )
}

#[test]
fn repeated_keys_reject_only_the_duplicate_before_registering_its_portal() {
    let runtime = Runtime::default();
    let env = Env::default();
    let mut ctx = BuildCtx::<State>::new();
    let view = View::new(&State, &runtime.runtime_state, &env, None);
    let widget: Widget = build::enter(&mut ctx, &view, || Queue::new().into());
    assert_eq!(ctx.take_portals().len(), 2);
    let ir = internal::lower_widget_to_ir(&widget);
    let contains = |title| {
        ir.nodes
            .values()
            .any(|node| node.op.text().as_deref() == Some(title))
    };
    assert!(contains("Play") && contains("Next") && !contains("Rejected"));
    let alerts = ir.nodes.values().filter(|node| {
        matches!(
            &node.op, Op::Semantics(s) if s.role == Role::Alert
        )
    });
    assert_eq!(alerts.count(), 1);
    let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, None);
    internal::lower_widget(&widget, &mut cx);
    let error = cx.try_into_ir().unwrap_err().to_string();
    assert!(
        error.contains("Tooltip") && error.contains("key"),
        "{error}"
    );
}

/// A control needs its own final ID during conversion, for example when it
/// registers a motion or an overlay, not only after the parent has been built.
#[derive(Default)]
struct ConversionProbe;

impl From<ConversionProbe> for Widget {
    fn from(_: ConversionProbe) -> Self {
        let id = build::current_widget_id().expect("the component's own node ID");
        fission_core::ui::SemanticsRegion::new(Text::new("control"))
            .identifier(id.to_string())
            .into()
    }
}

fission_component! {
    Controls<State> {}
    view(_controls, _state, _cx) => Row(
        children: [
            ConversionProbe(),
            ConversionProbe(),
            Text("Custom").id(WidgetId::explicit("custom")),
            Tooltip(
                id: WidgetId::explicit("explicit"),
                text: "Hint",
                is_visible: true,
                child: Text("Help"),
            ),
        ],
    )
}

#[test]
fn repeated_component_owners_do_not_run_the_rejected_component() {
    let runtime = Runtime::default();
    let env = Env::default();
    let mut ctx = BuildCtx::<State>::new();
    let view = View::new(&State, &runtime.runtime_state, &env, None);
    let widget: Widget = build::enter(&mut ctx, &view, || {
        fission::compose::BuildSession::run(|| {
            Row::default()
                .children(vec![Controls::new().into(), Controls::new().into()])
                .into()
        })
    });
    assert_eq!(ctx.take_portals().len(), 1);
    let ir = internal::lower_widget_to_ir(&widget);
    let children = &ir.nodes[&ir.root.unwrap()].children;
    assert_eq!(children.len(), 2);
    assert!(ir.nodes.contains_key(&WidgetId::explicit("custom")));
    assert!(matches!(&ir.nodes[&children[1]].op, Op::Semantics(s) if s.role == Role::Alert));
}

#[test]
fn conversion_observes_each_node_id_without_replacing_authored_ids() {
    let runtime = Runtime::default();
    let env = Env::default();
    let mut ctx = BuildCtx::<State>::new();
    let view = View::new(&State, &runtime.runtime_state, &env, None);
    let widget = build::enter(&mut ctx, &view, || {
        Controls::new().id(WidgetId::explicit("panel"))
    });
    let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, None);
    internal::lower_widget(&widget, &mut cx);
    let ir = cx.try_into_ir().unwrap();
    let probes = ir
        .nodes
        .values()
        .filter_map(|node| match &node.op {
            Op::Semantics(s) => s.identifier.as_deref().map(|value| (node.id, value)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(probes.len(), 2);
    for (id, observed) in probes {
        assert_eq!(id.to_string(), observed);
    }
    assert!(ir.nodes.contains_key(&WidgetId::explicit("custom")));
    let portals = ctx.take_portals();
    assert_eq!(portals.len(), 1);
    assert_eq!(portals[0].0, Some(WidgetId::explicit("explicit")));
}

fission_component! {
    Toolbar<State> {}
    view(_toolbar, _state, _cx) => Row(
        children: [
            Tooltip(
                text: "Play",
                child: Button(
                    icon_content: Some(ButtonIconContent::new(Icon::path("M0 0L1 1"), "Play")),
                ),
            ),
            Tooltip(
                text: "Next",
                child: Button(
                    icon_content: Some(ButtonIconContent::new(Icon::path("M0 0L1 1"), "Next")),
                ),
            ),
        ],
    )
}

fn frame(runtime: &Runtime, named_parent: bool) -> (CoreIR, Vec<WidgetId>) {
    let env = Env::default();
    let mut ctx = BuildCtx::<State>::new();
    let view = View::new(&State, &runtime.runtime_state, &env, None);
    let content: Widget = build::enter(&mut ctx, &view, || {
        if named_parent {
            Toolbar::new().id(WidgetId::explicit("toolbar"))
        } else {
            Toolbar::new().into()
        }
    });
    let mut owners = vec![];
    let children = ctx
        .take_portals()
        .into_iter()
        .map(|(id, portal)| {
            owners.push(id.unwrap());
            portal
        })
        .collect();
    let widget = Overlay {
        content,
        overlay: ZStack {
            children,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, None);
    let root = internal::lower_widget(&widget.into(), &mut cx);
    cx.set_root(root);
    (
        cx.try_into_ir()
            .expect("unique trigger and content identities"),
        owners,
    )
}

#[test]
fn composed_siblings_have_independent_tooltip_anchors() {
    for named_parent in [true, false] {
        let mut runtime = Runtime::default();
        let (ir, portals) = frame(&runtime, named_parent);
        assert!(portals.is_empty());
        let triggers = ir
            .nodes
            .values()
            .filter_map(|node| match &node.op {
                Op::Semantics(s) if !s.described_by.is_empty() => {
                    Some((node.id, node.children[0], s.described_by[0]))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(triggers.len(), 2);
        assert_ne!(triggers[0].2, triggers[1].2);
        for (owner, anchor, description) in triggers {
            runtime.runtime_state.interaction.set_hovered(anchor, true);
            let (ir, portals) = frame(&runtime, named_parent);
            assert_eq!(portals.len(), 1);
            assert_eq!(WidgetId::derived(portals[0].as_u128(), &[]), anchor);
            assert_eq!(ir.nodes[&owner].children[0], anchor);
            assert!(
                matches!(&ir.nodes[&description].op, Op::Semantics(s) if s.role == Role::Tooltip)
            );
            runtime.runtime_state.interaction.set_hovered(anchor, false);
        }
    }
}
