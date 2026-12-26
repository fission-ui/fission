use fission::op::Op;
use fission::prelude::*;
use fission::widgets::{Calendar, NumberInput, RangeSlider};
use fission_test::TestHarness;
use std::collections::BTreeMap;
use std::sync::Arc;

fission_component! {
    ProductPage<()>
    view(_page, _state, _cx) => Column(children: [ProductNavigation()])
}

fission_component! {
    ProductNavigation<()>
    view(_nav, _state, _cx) => SemanticsRegion(
        identifier: Some("site-navigation".into()),
        child: Row(
            children: [
                Link::to("Overview", "/products/"),
                Link::to("Desktop", "/products/desktop/"),
                Link::to("Mobile", "/products/mobile/").id(WidgetId::explicit("mobile")),
            ],
        ),
    )
}

#[test]
fn navigation_links_do_not_claim_the_parent_component_identity() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(()).with_root_widget(ProductPage::new());
    let links = |harness: &TestHarness<()>| {
        harness
            .last_ir
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .filter_map(|node| {
                let Op::Semantics(semantics) = &node.op else {
                    return None;
                };
                Some((semantics.hyperlink.as_ref()?.href.clone(), node.id))
            })
            .collect::<BTreeMap<_, _>>()
    };
    harness.pump()?;
    let first = links(&harness);
    assert_eq!(first.len(), 3);
    assert_eq!(first["/products/mobile/"], WidgetId::explicit("mobile"));
    harness.env.viewport_size = fission::layout::LayoutSize::new(390.0, 800.0);
    harness.pump()?;
    assert_eq!(links(&harness), first);
    Ok(())
}

fission_component! {
    BookingControls<()>
    view(_controls, _state, _cx) => Column(
        children: [
            Calendar(
                year: 2026,
                month: 2_u32,
                on_select: Arc::new(|_| action("select-date")),
                on_navigate: Arc::new(|_, _| action("change-month")),
            ),
            NumberInput(
                value: 2.0,
                on_increment: action("increase"),
                on_decrement: action("decrease"),
            ),
        ],
    )
}

fn action(name: &'static str) -> ActionEnvelope {
    ActionEnvelope {
        id: ActionId::from_name(name),
        payload: Vec::new(),
    }
}

#[test]
fn nested_buttons_do_not_share_the_calendar_or_stepper_identity() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(()).with_root_widget(BookingControls::new());
    harness.pump()?;
    let nodes = &harness.last_ir.as_ref().unwrap().nodes;
    let count = |role| {
        nodes
            .values()
            .filter(|node| matches!(&node.op, Op::Semantics(sem) if sem.role == role))
            .count()
    };
    assert_eq!(count(Role::Alert), 0);
    // 28 days, two month selectors and the two stepper buttons.
    assert_eq!(count(Role::Button), 32);
    assert_eq!(count(Role::SpinButton), 1);
    Ok(())
}

fission_component! {
    FilterControls<()>
    view(_controls, _state, _cx) => Column(
        children: [
            RangeSlider(semantics_identifier: Some("price".into())),
            Pressable(
                child: Text("Apply"),
                semantics_identifier: Some("apply".into()),
                hover_style: Some(PressableStyle {
                    opacity: Some(0.8),
                    ..Default::default()
                }),
            ),
        ],
    )
}

#[test]
fn custom_and_motion_wrappers_do_not_shadow_the_interactive_node() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(()).with_root_widget(FilterControls::new());
    harness.pump()?;
    let nodes = &harness.last_ir.as_ref().unwrap().nodes;
    for identifier in ["price", "price.start", "price.end", "apply"] {
        assert!(nodes.values().any(|node| {
            matches!(&node.op, Op::Semantics(sem) if sem.identifier.as_deref() == Some(identifier))
        }), "missing {identifier}");
    }
    Ok(())
}
