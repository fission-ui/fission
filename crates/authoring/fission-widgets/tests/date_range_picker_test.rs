use fission_core::authoring::BuildCtx;
use fission_core::{build, GlobalState, View, WidgetId, WidgetIdExt};
use fission_widgets::{DatePicker, DateRangePicker};

#[derive(Clone, Debug, Default)]
struct State;

impl GlobalState for State {}

#[test]
fn each_endpoint_owns_its_popup_even_when_the_range_is_keyed() {
    let range = WidgetId::explicit("booking");
    let start = WidgetId::explicit("arrival");
    let end = WidgetId::explicit("departure");
    let unset = WidgetId::from_u128(0);
    for (id_start, id_end) in [(start, end), (start, unset), (unset, end), (unset, unset)] {
        let env = fission_core::Env::default();
        let runtime = fission_core::RuntimeState::default();
        let view = View::new(&State, &runtime, &env, None);
        let mut ctx = BuildCtx::<State>::new();
        let widget = build::enter(&mut ctx, &view, || {
            DateRangePicker {
                id_start,
                id_end,
                is_start_open: true,
                is_end_open: true,
                ..Default::default()
            }
            .id(range)
        });
        let mut lowering =
            fission_core::authoring::LoweringContext::new(&env, &runtime, None, None);
        fission_core::authoring::lower_widget(&widget, &mut lowering);
        let ir = lowering
            .try_into_ir()
            .expect("each endpoint must be unique");
        let owners = ctx.take_portals();
        assert_eq!(owners.len(), 2);
        for (index, supplied) in [id_start, id_end].into_iter().enumerate() {
            let owner = if supplied == unset {
                WidgetId::derived(range.as_u128(), &[index as u32])
            } else {
                supplied
            };
            assert_eq!(owners[index].0, Some(owner));
            let anchor = WidgetId::derived(owner.as_u128(), &[0]);
            assert!(ir.nodes.contains_key(&anchor), "missing endpoint {index}");
        }
    }
}

#[test]
fn assigning_a_date_picker_id_preserves_its_portal_anchor() {
    let env = fission_core::Env::default();
    let runtime = fission_core::RuntimeState::default();
    let view = View::new(&State, &runtime, &env, None);
    let field = WidgetId::explicit("appointment");
    let popup = WidgetId::explicit("calendar");
    for (id, owner) in [(WidgetId::from_u128(0), field), (popup, popup)] {
        let mut ctx = BuildCtx::<State>::new();
        let widget = build::enter(&mut ctx, &view, || {
            DatePicker {
                id,
                is_open: true,
                ..Default::default()
            }
            .id(field)
        });
        let ir = fission_core::internal::lower_widget_to_ir(&widget);
        assert_eq!(ctx.take_portals()[0].0, Some(owner));
        let anchor = WidgetId::derived(owner.as_u128(), &[0]);
        assert_eq!(ir.nodes[&field].children.as_slice(), &[anchor]);
    }
}

#[test]
fn default_ranges_in_one_component_have_four_distinct_anchors() {
    let env = fission_core::Env::default();
    let runtime = fission_core::RuntimeState::default();
    let view = View::new(&State, &runtime, &env, None);
    let mut ctx = BuildCtx::<State>::new();
    let widget = build::enter(&mut ctx, &view, || {
        build::with_widget_id(WidgetId::explicit("filters"), || {
            fission_core::ui::Row::default()
                .children(vec![
                    DateRangePicker::default().into(),
                    DateRangePicker::default().into(),
                ])
                .into()
        })
    });
    let mut lowering = fission_core::authoring::LoweringContext::new(&env, &runtime, None, None);
    fission_core::authoring::lower_widget(&widget, &mut lowering);
    let ir = lowering
        .try_into_ir()
        .expect("sibling date ranges must not collide");
    let fields = ir.nodes.values().filter(|node| {
        matches!(&node.op, fission_ir::Op::Semantics(sem) if sem.role == fission_ir::Role::ComboBox)
    }).count();
    assert_eq!(fields, 4);
}

#[test]
fn date_range_spacing_comes_from_the_active_design_system() {
    let mut env = fission_core::Env::default();
    env.theme.tokens.spacing.s = 13.0;
    let runtime = fission_core::RuntimeState::default();
    let state = State;
    let view = View::new(&state, &runtime, &env, None);
    let mut ctx = BuildCtx::<State>::new();
    let widget: fission_core::Widget = build::enter(&mut ctx, &view, || {
        DateRangePicker {
            id_start: WidgetId::explicit("start"),
            id_end: WidgetId::explicit("end"),
            start: None,
            end: None,
            is_start_open: false,
            is_end_open: false,
            on_change: None,
            on_toggle_start: None,
            on_toggle_end: None,
            on_close_start: None,
            on_close_end: None,
        }
        .into()
    });
    let fission_core::ui::WidgetKind::SemanticsRegion(region) = widget.kind() else {
        panic!("date range should expose a semantic group");
    };
    let row =
        fission_core::internal::widget_as_row(region.child.as_ref().expect("date range content"))
            .expect("date range uses a wrapping row");
    assert_eq!(row.gap, Some(13.0));
    assert_eq!(row.line_gap, Some(13.0));
}
