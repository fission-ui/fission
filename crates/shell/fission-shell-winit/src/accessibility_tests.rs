use super::*;
use fission_core::{
    Action as FissionAction, ActionId as FissionActionId, ActionRegistry, GlobalState,
    ReducerContext, UpdateTextInput,
};
use fission_ir::{ActionEntry, ActionSet, CoreIR, CoreNode, Op};
use fission_layout::{LayoutNodeGeometry, LayoutPoint, LayoutSize};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

mod text_projection {
    use super::*;
    include!("accessibility/text_projection_tests.rs");
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateField(String);

impl FissionAction for UpdateField {
    fn static_id() -> FissionActionId {
        FissionActionId::from_name("accessibility_tests::UpdateField")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordedContextualEdit {
    change: UpdateTextInput,
    scoped_target: Option<WidgetId>,
}

#[derive(Debug, Default)]
struct TextDispatchState {
    contextual: BTreeMap<(u128, String), RecordedContextualEdit>,
}

impl GlobalState for TextDispatchState {}

fn record_contextual_edit(
    state: &mut TextDispatchState,
    action: UpdateField,
    ctx: &mut ReducerContext<TextDispatchState>,
) {
    let change = if let Some(change) = ctx.input.text_change() {
        change.clone()
    } else {
        let selection = ctx
            .input
            .text_selection_change()
            .expect("contextual text or selection input");
        UpdateTextInput::from_values(
            selection.node_id,
            selection.value.clone(),
            selection.value.clone(),
            selection.source,
            fission_core::TextEditPhase::Selection,
        )
    };
    state.contextual.insert(
        (ctx.input.action_scope_id().unwrap_or_default(), action.0),
        RecordedContextualEdit {
            change,
            scoped_target: ctx.input.scoped_target(),
        },
    );
}

fn text_dispatch_runtime() -> Runtime {
    let mut runtime = Runtime::default();
    runtime
        .add_app_state(Box::new(TextDispatchState::default()))
        .expect("register text dispatch test state");
    let mut registry = ActionRegistry::<TextDispatchState>::new();
    registry.register(
        record_contextual_edit
            as fn(&mut TextDispatchState, UpdateField, &mut ReducerContext<TextDispatchState>),
    );
    runtime.absorb_registry(registry);
    runtime
}

fn contextual_text_semantics(field: &str) -> Semantics {
    Semantics {
        role: Role::TextInput,
        focusable: true,
        value: Some(String::new()),
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::TextChanged,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(UpdateField(field.to_string()).encode()),
            }],
        },
        ..Semantics::default()
    }
}

fn dispatch_set_value_request(
    runtime: &mut Runtime,
    ir: &CoreIR,
    target: WidgetId,
    value: impl Into<Box<str>>,
) -> bool {
    dispatch_set_value_data(
        runtime,
        ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 80.0)),
        target,
        ActionData::Value(value.into()),
    )
}

fn dispatch_set_value_data(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    target: WidgetId,
    data: ActionData,
) -> bool {
    let access_node = NodeId((target.as_u128() as u64).max(2));
    let node_map = HashMap::from([(access_node, target)]);
    let request = ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: access_node,
        data: Some(data),
    };
    dispatch_mapped_accessibility_action(request, runtime, ir, layout, &node_map, &HashMap::new())
}

fn add_scoped_text_input(
    ir: &mut CoreIR,
    target: WidgetId,
    scope_node: WidgetId,
    scope_id: u128,
    semantics: Semantics,
) {
    add_node(ir, target, Op::Semantics(semantics), vec![]);
    add_node(
        ir,
        scope_node,
        Op::Semantics(Semantics {
            action_scope_id: Some(scope_id),
            ..Semantics::default()
        }),
        vec![target],
    );
}

fn add_node(ir: &mut CoreIR, id: WidgetId, op: Op, children: Vec<WidgetId>) {
    ir.nodes.insert(
        id,
        CoreNode {
            id,
            op,
            composite: Default::default(),
            children: children.clone(),
            parent: None,
            hash: 0,
        },
    );
    for child in children {
        ir.nodes.get_mut(&child).unwrap().parent = Some(id);
    }
}

fn mapped_access_id(built: &BuiltTreeUpdate, widget_id: WidgetId) -> NodeId {
    built
        .node_map
        .iter()
        .find_map(|(access_id, mapped)| (*mapped == widget_id).then_some(*access_id))
        .expect("mapped accessibility node")
}

fn mapped_access_node(built: &BuiltTreeUpdate, widget_id: WidgetId) -> &Node {
    let expected = mapped_access_id(built, widget_id);
    built
        .update
        .nodes
        .iter()
        .find_map(|(id, node)| (*id == expected).then_some(node))
        .expect("accessibility node in update")
}

fn build_keyed_viewport(
    runtime: &Runtime,
    viewport: WidgetId,
    previous: Option<&LayoutSnapshot>,
) -> (CoreIR, LayoutSnapshot, BuiltTreeUpdate) {
    use fission_core::ui::{Container, LazyColumn, Text};
    use fission_core::{build, internal, Env, View};

    let mut env = Env::default();
    env.viewport_size = LayoutSize::new(300.0, 100.0);
    let state = &runtime.runtime_state;
    let view = View::new(&(), state, &env, previous);
    let widget = build::enter(&mut internal::BuildCtx::new(), &view, || {
        LazyColumn::with_keyed_item_builder(
            26_000,
            20.0,
            |index| WidgetId::derived(42, &[index as u32]),
            |index| {
                Container::new(Text::new(format!("Target {index}")))
                    .height(20.0)
                    .into()
            },
        )
        .id(viewport)
        .semantic_label("Runnable targets")
        .semantics_identifier("run.targets")
        .into()
    });
    let mut cx = internal::LoweringContext::new(&env, state, None, previous);
    let root = internal::lower_widget(&widget, &mut cx);
    cx.set_root(root);
    let ir = cx.into_ir();
    let input = internal::build_layout_tree(&ir, &env);
    let mut engine = fission_layout::LayoutEngine::new();
    engine.rebuild(&input).unwrap();
    let layout = engine
        .compute_layout(&input, root, env.viewport_size, &|id| {
            state.scroll.get_offset(id)
        })
        .unwrap();
    let built = build_tree_update(&ir, &layout, runtime, 1.0);
    (ir, layout, built)
}

#[test]
fn accesskit_scroll_moves_the_original_keyed_lazy_viewport() {
    let viewport = WidgetId::explicit("targets");
    let mut runtime = Runtime::default();
    let (ir, layout, built) = build_keyed_viewport(&runtime, viewport, None);
    let region = ir.root.unwrap();
    let access_id = mapped_access_id(&built, region);
    let node = mapped_access_node(&built, region);
    assert_eq!(node.label(), Some("Runnable targets"));
    assert_eq!(node.author_id(), Some("run.targets"));
    assert!(node.supports_action(Action::ScrollDown));
    assert!(node.supports_action(Action::ScrollUp));
    assert!(!node.supports_action(Action::ScrollRight));
    assert!(!node.supports_action(Action::ScrollLeft));
    assert_eq!(node.scroll_y(), Some(0.0));
    assert_eq!(node.scroll_y_max(), Some(26_000.0 * 20.0 - 100.0));

    let row_id = |tree: &BuiltTreeUpdate, text: &str| {
        tree.update
            .nodes
            .iter()
            .find_map(|(id, node)| (node.value() == Some(text)).then_some(*id))
    };
    let retained = row_id(&built, "Target 4").expect("visible row");
    assert!(row_id(&built, "Target 0").is_some());
    assert!(row_id(&built, "Target 6").is_none());
    let request = |action| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: access_id,
        data: None,
    };
    assert!(dispatch_mapped_accessibility_action(
        request(Action::ScrollDown),
        &mut runtime,
        &ir,
        &layout,
        &built.node_map,
        &built.text_run_map,
    ));
    // A page is 80% of the 100-point viewport: four rows, plus one row of overscan.
    assert_eq!(runtime.runtime_state.scroll.get_offset(viewport), 80.0);
    assert_eq!(runtime.runtime_state.scroll.get_offset(region), 0.0);
    let (ir, layout, built) = build_keyed_viewport(&runtime, viewport, Some(&layout));
    assert_eq!(mapped_access_id(&built, region), access_id);
    assert_eq!(mapped_access_node(&built, region).scroll_y(), Some(80.0));
    assert_eq!(row_id(&built, "Target 4"), Some(retained));
    assert!(row_id(&built, "Target 0").is_none());
    assert!(row_id(&built, "Target 8").is_some());
    assert!(row_id(&built, "Target 10").is_none());
    assert!(dispatch_mapped_accessibility_action(
        request(Action::ScrollUp),
        &mut runtime,
        &ir,
        &layout,
        &built.node_map,
        &built.text_run_map,
    ));
    assert_eq!(runtime.runtime_state.scroll.get_offset(viewport), 0.0);
}

#[test]
fn current_item_semantics_map_to_aria_current_without_marking_selection() {
    let root = WidgetId::explicit("current-item-root");
    let active = WidgetId::explicit("current-item-active");
    let inactive = WidgetId::explicit("current-item-inactive");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        active,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Current section".into()),
            focusable: true,
            current_item: Some(fission_ir::semantics::CurrentItem::Location),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        inactive,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Previous section".into()),
            focusable: true,
            current_item: Some(fission_ir::semantics::CurrentItem::False),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 1 }),
        vec![active, inactive],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &text_dispatch_runtime(),
        1.0,
    );

    let active_node = mapped_access_node(&built, active);
    assert_eq!(
        active_node.aria_current(),
        Some(accesskit::AriaCurrent::Location)
    );
    assert_eq!(active_node.is_selected(), None);
    assert_eq!(
        mapped_access_node(&built, inactive).aria_current(),
        Some(accesskit::AriaCurrent::False)
    );
}

#[test]
fn interaction_inert_subtrees_are_absent_from_the_accessibility_tree() {
    let root = WidgetId::explicit("root");
    let inert = WidgetId::explicit("exiting-content");
    let button = WidgetId::explicit("exiting-button");
    let mut ir = CoreIR::default();
    add_node(
        &mut ir,
        button,
        Op::Semantics(Semantics {
            role: Role::Button,
            label: Some("Exiting action".into()),
            focusable: true,
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        inert,
        Op::Structural(fission_ir::StructuralOp::InteractionInert { stable_hash: 1 }),
        vec![button],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 2 }),
        vec![inert],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &Runtime::default(),
        1.0,
    );
    assert_eq!(built.update.nodes.len(), 1, "only the host window remains");
    assert!(built.node_map.is_empty());
}

#[test]
fn native_accessibility_tree_contains_only_the_active_responsive_branch() {
    let root = WidgetId::explicit("responsive-root");
    let compact_branch = WidgetId::explicit("compact-branch");
    let compact_input = WidgetId::explicit("compact-input");
    let expanded_branch = WidgetId::explicit("expanded-branch");
    let expanded_input = WidgetId::explicit("expanded-input");
    let input_semantics = || {
        Op::Semantics(Semantics {
            role: Role::TextInput,
            identifier: Some("slide.text.input".into()),
            label: Some("Slide text".into()),
            focusable: true,
            ..Semantics::default()
        })
    };
    let box_op = || {
        Op::Layout(LayoutOp::Box {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
            aspect_ratio: None,
        })
    };

    let mut ir = CoreIR::new();
    ir.add_node(compact_input, input_semantics(), Vec::new());
    ir.add_node(compact_branch, box_op(), vec![compact_input]);
    ir.add_node(expanded_input, input_semantics(), Vec::new());
    ir.add_node(expanded_branch, box_op(), vec![expanded_input]);
    ir.add_node(
        root,
        Op::Layout(LayoutOp::Responsive {
            query: fission_ir::op::ResponsiveQuery::Viewport,
            cases: vec![fission_ir::op::ResponsiveCondition {
                min_width: None,
                max_width: Some(600.0),
            }],
        }),
        vec![compact_branch, expanded_branch],
    );
    ir.set_root(root);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(1_100.0, 700.0));
    for (id, rect) in [
        (root, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_branch, LayoutRect::new(0.0, 0.0, 1_100.0, 700.0)),
        (expanded_input, LayoutRect::new(20.0, 20.0, 320.0, 36.0)),
    ] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }

    let built = build_tree_update(&ir, &layout, &Runtime::default(), 1.0);
    let expanded_access = mapped_access_id(&built, expanded_input);
    assert!(built
        .update
        .nodes
        .iter()
        .any(|(id, _)| *id == expanded_access));
    assert!(!built
        .node_map
        .values()
        .any(|widget_id| *widget_id == compact_input));
}

#[test]
fn derives_button_label_from_descendant_text() {
    let root = WidgetId::from_u128(10);
    let button = WidgetId::from_u128(11);
    let text = WidgetId::from_u128(12);
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        text,
        Op::Paint(PaintOp::DrawText {
            text: "Save".into(),
            size: 14.0,
            color: fission_ir::op::Color::BLACK,
            underline: false,
            locale: None,
            wrap: true,
            caret_index: None,
            caret_color: None,
            caret_width: None,
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        }),
        vec![],
    );
    add_node(
        &mut ir,
        button,
        Op::Semantics(Semantics {
            role: Role::Button,
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: 42,
                    payload_data: Some(Vec::new()),
                }],
            },
            focusable: true,
            ..Semantics::default()
        }),
        vec![text],
    );
    add_node(
        &mut ir,
        root,
        Op::Layout(fission_ir::LayoutOp::Box {
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
            aspect_ratio: None,
        }),
        vec![button],
    );
    ir.root = Some(root);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 50.0));
    layout.nodes.insert(
        button,
        LayoutNodeGeometry {
            rect: LayoutRect::new(10.0, 5.0, 80.0, 30.0),
            content_size: LayoutSize::new(80.0, 30.0),
        },
    );
    layout.nodes.insert(
        text,
        LayoutNodeGeometry {
            rect: LayoutRect {
                origin: LayoutPoint::new(12.0, 8.0),
                size: LayoutSize::new(40.0, 20.0),
            },
            content_size: LayoutSize::new(40.0, 20.0),
        },
    );

    let runtime = Runtime::default();
    let update = build_tree_update(&ir, &layout, &runtime, 2.0).update;
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessRole::Button)
        .expect("button node");
    assert_eq!(node.label(), Some("Save"));
    assert!(node.supports_action(Action::Click));
    assert_eq!(node.bounds(), Some(Rect::new(20.0, 10.0, 180.0, 70.0)));
}

#[test]
fn maps_radio_semantics_to_accesskit_radio_button() {
    let semantics = Semantics {
        role: Role::Radio,
        checked: Some(true),
        ..Semantics::default()
    };

    assert_eq!(access_role_for(&semantics), AccessRole::RadioButton);
}

#[test]
fn maps_row_header_semantics_to_accesskit_row_header() {
    let semantics = Semantics {
        role: Role::RowHeader,
        ..Semantics::default()
    };

    assert_eq!(access_role_for(&semantics), AccessRole::RowHeader);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateRange(String);

impl FissionAction for UpdateRange {
    fn static_id() -> FissionActionId {
        FissionActionId::from_name("accessibility_tests::UpdateRange")
    }
}

#[derive(Debug, Default)]
struct RangeDispatchState {
    field: Option<String>,
    changes: Vec<fission_core::RangeSliderChanged>,
}

impl GlobalState for RangeDispatchState {}

fn record_range_change(
    state: &mut RangeDispatchState,
    action: UpdateRange,
    ctx: &mut ReducerContext<RangeDispatchState>,
) {
    state.field = Some(action.0);
    state.changes.push(
        ctx.input
            .range_slider_change()
            .expect("range input")
            .clone(),
    );
}

fn accessible_range_slider() -> (CoreIR, LayoutSnapshot, WidgetId, WidgetId) {
    let range_id = WidgetId::explicit("accessible-range");
    let widget: fission_core::Widget = fission_widgets::RangeSlider {
        id: Some(range_id),
        semantics_identifier: Some("filters.price".into()),
        start: 20.0,
        end: 80.0,
        min: 0.0,
        max: 100.0,
        step: Some(5.0),
        on_change: Some(ActionEnvelope {
            id: UpdateRange::static_id(),
            payload: UpdateRange("price".into()).encode(),
        }),
    }
    .into();
    let env = fission_core::Env::default();
    let runtime = fission_core::RuntimeState::default();
    let mut lowering = fission_core::internal::LoweringContext::new(&env, &runtime, None, None);
    let root = fission_core::internal::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let input = fission_core::internal::build_layout_tree(lowering.ir(), &env);
    let mut engine = fission_layout::LayoutEngine::new();
    engine.rebuild(&input).unwrap();
    let layout = engine
        .compute_layout(&input, root, LayoutSize::new(400.0, 80.0), &|_| 0.0)
        .unwrap();
    let find = |identifier: &str| {
        lowering
            .ir()
            .nodes
            .iter()
            .find_map(|(id, node)| match &node.op {
                Op::Semantics(semantics) if semantics.identifier.as_deref() == Some(identifier) => {
                    Some(*id)
                }
                _ => None,
            })
            .unwrap()
    };
    let start = find("filters.price.start");
    let end = find("filters.price.end");
    (lowering.into_ir(), layout, start, end)
}

fn range_dispatch_runtime() -> Runtime {
    let mut runtime = Runtime::default();
    runtime
        .add_app_state(Box::new(RangeDispatchState::default()))
        .unwrap();
    let mut registry = ActionRegistry::<RangeDispatchState>::new();
    registry.register(
        record_range_change
            as fn(&mut RangeDispatchState, UpdateRange, &mut ReducerContext<RangeDispatchState>),
    );
    runtime.absorb_registry(registry);
    runtime
}

#[test]
fn accesskit_range_thumbs_set_and_increment_with_contextual_input() {
    let (ir, layout, start, end) = accessible_range_slider();
    let runtime = Runtime::default();
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let slider_nodes = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessRole::Slider)
        .map(|(_, node)| node)
        .collect::<Vec<_>>();
    assert_eq!(slider_nodes.len(), 2);
    assert!(slider_nodes.iter().all(|node| {
        node.supports_action(Action::SetValue)
            && node.supports_action(Action::Increment)
            && node.supports_action(Action::Decrement)
    }));

    let mut runtime = range_dispatch_runtime();
    assert!(dispatch_set_value_data(
        &mut runtime,
        &ir,
        &layout,
        start,
        ActionData::NumericValue(35.0),
    ));

    let access_node = NodeId((end.as_u128() as u64).max(2));
    let node_map = HashMap::from([(access_node, end)]);
    assert!(dispatch_mapped_accessibility_action(
        ActionRequest {
            action: Action::Increment,
            target_tree: TreeId::ROOT,
            target_node: access_node,
            data: None,
        },
        &mut runtime,
        &ir,
        &layout,
        &node_map,
        &HashMap::new(),
    ));

    let state = runtime.get_app_state::<RangeDispatchState>().unwrap();
    assert_eq!(state.field.as_deref(), Some("price"));
    assert_eq!(state.changes.len(), 2);
    assert_eq!((state.changes[0].start, state.changes[0].end), (35.0, 80.0));
    assert_eq!(
        state.changes[0].active_thumb,
        fission_core::RangeSliderThumb::Start
    );
    assert_eq!(
        state.changes[0].source,
        fission_core::RangeSliderChangeSource::Accessibility
    );
    assert_eq!((state.changes[1].start, state.changes[1].end), (20.0, 85.0));
    assert_eq!(
        state.changes[1].active_thumb,
        fission_core::RangeSliderThumb::End
    );
}

#[test]
fn text_input_value_prefers_lowered_semantics_over_retained_runtime_buffer() {
    let input = WidgetId::from_u128(20);
    let mut runtime = Runtime::default();
    runtime.runtime_state.text_edit.sync_from_runtime(
        input,
        "Stale retained buffer",
        None,
        None,
        false,
    );

    let semantics = Semantics {
        role: Role::TextInput,
        value: Some("Lowered model value".into()),
        ..Semantics::default()
    };
    assert_eq!(
        semantic_value(&runtime, input, &semantics).as_deref(),
        Some("Lowered model value")
    );

    let fallback_semantics = Semantics {
        role: Role::TextInput,
        ..Semantics::default()
    };
    assert_eq!(
        semantic_value(&runtime, input, &fallback_semantics).as_deref(),
        Some("Stale retained buffer")
    );
}

#[test]
fn editable_combobox_uses_editable_platform_role_and_text_editing_actions() {
    let target = WidgetId::explicit("editable-combobox");
    let mut semantics = contextual_text_semantics("destination");
    semantics.role = Role::ComboBox;
    semantics.text_editable = true;
    semantics.label = Some("Destination".into());
    semantics.value = Some("Lon".into());
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    ir.root = Some(target);
    let mut runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::EditableComboBox)
        .expect("editable combobox accessibility node");
    assert_eq!(node.value().as_deref(), Some("Lon"));
    assert!(node.supports_action(Action::SetValue));
    assert!(node.supports_action(Action::ReplaceSelectedText));

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "London",
    ));
    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let edit = state
        .contextual
        .get(&(0, "destination".into()))
        .expect("combobox text change");
    assert_eq!(edit.change.new_text, "London");
}

#[test]
fn noneditable_combobox_never_exposes_text_editing_actions() {
    let target = WidgetId::explicit("noneditable-combobox");
    let mut semantics = contextual_text_semantics("destination");
    semantics.role = Role::ComboBox;
    semantics.required = true;
    semantics.validation_state = fission_ir::TextFieldValidationState::Invalid;
    semantics.validation_message = Some("Choose a destination".into());
    semantics.expanded = Some(false);
    semantics.has_popup = Some(PopupKind::ListBox);
    semantics.orientation = Some(SemanticOrientation::Vertical);
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    ir.root = Some(target);
    let mut runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::ComboBox)
        .expect("noneditable combobox accessibility node");
    assert!(!node.supports_action(Action::SetValue));
    assert!(!node.supports_action(Action::ReplaceSelectedText));
    assert!(node.is_required());
    assert_eq!(node.invalid(), Some(AccessInvalid::True));
    assert_eq!(node.description(), Some("Choose a destination"));
    assert_eq!(node.is_expanded(), Some(false));
    assert_eq!(node.has_popup(), Some(AccessHasPopup::Listbox));
    assert_eq!(node.orientation(), Some(AccessOrientation::Vertical));
    assert!(
        !node.supports_action(Action::Expand),
        "expanded state must not manufacture an action the widget cannot dispatch"
    );
    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "must-not-dispatch",
    ));
    assert!(runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state")
        .contextual
        .is_empty());
}

#[test]
fn composite_states_and_relationships_map_to_accesskit_nodes() {
    let root = WidgetId::explicit("composite-root");
    let label = WidgetId::explicit("composite-label");
    let description = WidgetId::explicit("composite-description");
    let combo = WidgetId::explicit("composite-combobox");
    let listbox = WidgetId::explicit("composite-listbox");
    let option = WidgetId::explicit("composite-option");
    let dialog = WidgetId::explicit("composite-dialog");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        label,
        Op::Semantics(Semantics {
            role: Role::Text,
            label: Some("Destination".into()),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        description,
        Op::Semantics(Semantics {
            role: Role::Text,
            label: Some("Choose one destination".into()),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        option,
        Op::Semantics(Semantics {
            role: Role::Option,
            label: Some("London".into()),
            selected: Some(true),
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        listbox,
        Op::Semantics(Semantics {
            role: Role::ListBox,
            orientation: Some(SemanticOrientation::Vertical),
            ..Semantics::default()
        }),
        vec![option],
    );
    add_node(
        &mut ir,
        combo,
        Op::Semantics(Semantics {
            role: Role::ComboBox,
            label: Some("Destination".into()),
            focusable: true,
            expanded: Some(false),
            has_popup: Some(PopupKind::ListBox),
            controls: vec![listbox],
            labelled_by: vec![label],
            described_by: vec![description],
            active_descendant: Some(option),
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: 1,
                    payload_data: None,
                }],
            },
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        dialog,
        Op::Semantics(Semantics {
            role: Role::Dialog,
            modal: true,
            ..Semantics::default()
        }),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 1 }),
        vec![label, description, combo, listbox, dialog],
    );
    ir.root = Some(root);

    let built = build_tree_update(
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 240.0)),
        &text_dispatch_runtime(),
        1.0,
    );
    let combo_node = mapped_access_node(&built, combo);
    assert_eq!(combo_node.role(), AccessRole::ComboBox);
    assert_eq!(combo_node.is_expanded(), Some(false));
    assert_eq!(combo_node.has_popup(), Some(AccessHasPopup::Listbox));
    assert!(combo_node.supports_action(Action::Expand));
    assert_eq!(combo_node.controls(), &[mapped_access_id(&built, listbox)]);
    assert_eq!(combo_node.labelled_by(), &[mapped_access_id(&built, label)]);
    assert_eq!(
        combo_node.described_by(),
        &[mapped_access_id(&built, description)]
    );
    assert_eq!(
        combo_node.active_descendant(),
        Some(mapped_access_id(&built, option))
    );
    assert_eq!(
        mapped_access_node(&built, listbox).orientation(),
        Some(AccessOrientation::Vertical)
    );
    assert_eq!(mapped_access_node(&built, option).is_selected(), Some(true));
    assert!(mapped_access_node(&built, dialog).is_modal());
}

#[test]
fn accesskit_set_value_preserves_context_and_edit_geometry_across_fields() {
    let first = WidgetId::explicit("first-field");
    let second = WidgetId::explicit("second-field");
    let first_scope_node = WidgetId::explicit("first-scope");
    let second_scope_node = WidgetId::explicit("second-scope");
    let first_scope = 0xabc;
    let second_scope = 0xdef;
    let first_semantics = contextual_text_semantics("smtp_host");
    let second_semantics = contextual_text_semantics("smtp_port");
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        first,
        first_scope_node,
        first_scope,
        first_semantics.clone(),
    );
    add_scoped_text_input(
        &mut ir,
        second,
        second_scope_node,
        second_scope,
        second_semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        first,
        "greenmail",
    ));
    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        second,
        "3025",
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let first_edit = state
        .contextual
        .get(&(first_scope, "smtp_host".into()))
        .expect("first contextual edit");
    assert_eq!(first_edit.change.node_id, first);
    assert_eq!(first_edit.change.new_text, "greenmail");
    assert_eq!(first_edit.change.new_caret, "greenmail".len());
    assert_eq!(first_edit.change.new_anchor, "greenmail".len());
    assert_eq!(first_edit.scoped_target, Some(first));
    let second_edit = state
        .contextual
        .get(&(second_scope, "smtp_port".into()))
        .expect("second contextual edit");
    assert_eq!(second_edit.change.node_id, second);
    assert_eq!(second_edit.change.new_text, "3025");
    assert_eq!(second_edit.change.new_caret, 4);
    assert_eq!(second_edit.change.new_anchor, 4);
    assert_eq!(second_edit.scoped_target, Some(second));
}

#[test]
fn native_ime_and_accesskit_set_value_share_the_text_edit_contract() {
    let target = WidgetId::explicit("ime-accessibility-parity");
    let scope_node = WidgetId::explicit("ime-accessibility-scope");
    let scope_id = 0x717;
    let semantics = contextual_text_semantics("display_name");
    let mut ir = CoreIR::new();
    add_scoped_text_input(&mut ir, target, scope_node, scope_id, semantics.clone());
    ir.root = Some(scope_node);
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let mut native_runtime = text_dispatch_runtime();
    native_runtime
        .runtime_state
        .interaction
        .set_focused(Some(target));
    native_runtime
        .handle_input(
            InputEvent::Ime(ImeEvent::Commit {
                text: "café".into(),
            }),
            &ir,
            &layout,
        )
        .expect("native IME dispatch");
    let native_edit = native_runtime
        .get_app_state::<TextDispatchState>()
        .and_then(|state| state.contextual.get(&(scope_id, "display_name".into())))
        .cloned()
        .expect("native contextual edit");

    let mut accessibility_runtime = text_dispatch_runtime();
    assert!(dispatch_set_value_request(
        &mut accessibility_runtime,
        &ir,
        target,
        "café",
    ));
    let accessibility_edit = accessibility_runtime
        .get_app_state::<TextDispatchState>()
        .and_then(|state| state.contextual.get(&(scope_id, "display_name".into())))
        .cloned()
        .expect("accessibility contextual edit");

    assert_eq!(
        native_edit.change.node_id,
        accessibility_edit.change.node_id
    );
    assert_eq!(
        native_edit.change.new_text,
        accessibility_edit.change.new_text
    );
    assert_eq!(
        native_edit.change.new_value,
        accessibility_edit.change.new_value
    );
    assert_eq!(native_edit.scoped_target, accessibility_edit.scoped_target);
    assert_eq!(native_edit.change.source, fission_core::TextEditSource::Ime);
    assert_eq!(
        accessibility_edit.change.source,
        fission_core::TextEditSource::Accessibility
    );
    assert_eq!(native_edit.change.new_caret, "café".len());
    assert_eq!(native_edit.change.new_anchor, "café".len());
}

#[test]
fn identically_named_contextual_fields_remain_isolated_by_scope() {
    let first = WidgetId::explicit("account-one-host");
    let second = WidgetId::explicit("account-two-host");
    let first_scope = 0x111;
    let second_scope = 0x222;
    let semantics = contextual_text_semantics("host");
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        first,
        WidgetId::explicit("account-one"),
        first_scope,
        semantics.clone(),
    );
    add_scoped_text_input(
        &mut ir,
        second,
        WidgetId::explicit("account-two"),
        second_scope,
        semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        first,
        "mail-one",
    ));
    assert!(dispatch_set_value_request(
        &mut runtime,
        &ir,
        second,
        "mail-two",
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    assert_eq!(
        state
            .contextual
            .get(&(first_scope, "host".into()))
            .map(|edit| edit.change.new_text.as_str()),
        Some("mail-one")
    );
    assert_eq!(
        state
            .contextual
            .get(&(second_scope, "host".into()))
            .map(|edit| edit.change.new_text.as_str()),
        Some("mail-two")
    );
}

#[test]
fn accesskit_numeric_text_input_preserves_context_and_transitional_text() {
    let number = WidgetId::explicit("numeric-text-input");
    let scope_node = WidgetId::explicit("numeric-text-scope");
    let scope_id = 0x515;
    let mut number_semantics = contextual_text_semantics("retry_count");
    number_semantics.text_input_type = TextInputType::Number;
    let mut ir = CoreIR::new();
    add_scoped_text_input(
        &mut ir,
        number,
        scope_node,
        scope_id,
        number_semantics.clone(),
    );
    let mut runtime = text_dispatch_runtime();

    assert!(dispatch_set_value_request(&mut runtime, &ir, number, "-",));
    assert_eq!(
        runtime
            .get_app_state::<TextDispatchState>()
            .and_then(|state| { state.contextual.get(&(scope_id, "retry_count".into())) })
            .map(|edit| edit.change.new_text.as_str()),
        Some("-")
    );
    assert!(dispatch_set_value_data(
        &mut runtime,
        &ir,
        &LayoutSnapshot::new(LayoutSize::new(320.0, 80.0)),
        number,
        ActionData::NumericValue(12.5),
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let edit = state
        .contextual
        .get(&(scope_id, "retry_count".into()))
        .expect("numeric contextual edit");
    assert_eq!(edit.change.new_text, "12.5");
    assert_eq!(edit.change.node_id, number);
    assert_eq!(edit.scoped_target, Some(number));
}

#[test]
fn accesskit_rejects_and_does_not_advertise_edits_for_disabled_or_read_only_inputs() {
    let disabled = WidgetId::explicit("disabled-text-input");
    let read_only = WidgetId::explicit("read-only-text-input");
    let root = WidgetId::explicit("text-input-root");
    let mut disabled_semantics = contextual_text_semantics("disabled");
    disabled_semantics.disabled = true;
    let mut read_only_semantics = contextual_text_semantics("read_only");
    read_only_semantics.read_only = true;
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        disabled,
        Op::Semantics(disabled_semantics.clone()),
        vec![],
    );
    add_node(
        &mut ir,
        read_only,
        Op::Semantics(read_only_semantics.clone()),
        vec![],
    );
    add_node(
        &mut ir,
        root,
        Op::Semantics(Semantics::default()),
        vec![disabled, read_only],
    );
    ir.root = Some(root);
    let mut runtime = text_dispatch_runtime();

    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        disabled,
        "must-not-dispatch",
    ));
    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        read_only,
        "must-not-dispatch",
    ));
    assert!(runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state")
        .contextual
        .is_empty());
    assert!(runtime.runtime_state.text_edit.get(disabled).is_none());
    assert!(runtime.runtime_state.text_edit.get(read_only).is_none());

    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let text_inputs = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessRole::TextInput)
        .map(|(_, node)| node)
        .collect::<Vec<_>>();
    assert_eq!(text_inputs.len(), 2);
    assert!(text_inputs.iter().all(|node| {
        !node.supports_action(Action::SetValue)
            && !node.supports_action(Action::ReplaceSelectedText)
    }));
}

#[test]
fn accessibility_selection_dispatches_unicode_byte_offsets_in_scope() {
    let target = WidgetId::explicit("unicode-selection");
    let scope_node = WidgetId::explicit("unicode-scope");
    let scope_id = 0x404;
    let semantics = Semantics {
        role: Role::TextInput,
        focusable: true,
        value: Some("aé🦀z".into()),
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::CursorChange,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(UpdateField("selection".into()).encode()),
            }],
        },
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_scoped_text_input(&mut ir, target, scope_node, scope_id, semantics.clone());
    let mut runtime = text_dispatch_runtime();
    let access_node = NodeId(77);
    let selection = TextSelection {
        anchor: TextPosition {
            node: access_node,
            character_index: 1,
        },
        focus: TextPosition {
            node: access_node,
            character_index: 3,
        },
    };

    assert!(set_text_selection(
        &mut runtime,
        &ir,
        &LayoutSnapshot::default(),
        target,
        &semantics,
        &selection,
        &HashMap::new(),
    ));

    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    let recorded = state
        .contextual
        .get(&(scope_id, "selection".into()))
        .expect("contextual selection action");
    assert_eq!(recorded.change.new_caret, 7);
    assert_eq!(recorded.change.new_anchor, 1);
    assert_eq!(
        recorded.change.source,
        fission_core::TextEditSource::Accessibility
    );
    assert_eq!(
        recorded.change.phase,
        fission_core::TextEditPhase::Selection
    );
    assert_eq!(recorded.scoped_target, Some(target));
}

#[test]
fn accessibility_selection_updates_a_coordinated_read_only_region() {
    let region = WidgetId::explicit("accessible-selection-region");
    let first = WidgetId::explicit("accessible-selection-first");
    let second = WidgetId::explicit("accessible-selection-second");
    let semantics = Semantics {
        role: Role::Text,
        value: Some("aé\n🦀z".into()),
        focusable: true,
        read_only: true,
        selection_region: Some(fission_ir::SelectionRegionSemantics {
            excluded: false,
            separator: "\n".into(),
        }),
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    for (id, value) in [(first, "aé"), (second, "🦀z")] {
        add_node(
            &mut ir,
            id,
            Op::Semantics(Semantics {
                role: Role::Text,
                value: Some(value.into()),
                selectable_text: true,
                read_only: true,
                ..Semantics::default()
            }),
            vec![],
        );
    }
    add_node(
        &mut ir,
        region,
        Op::Semantics(semantics.clone()),
        vec![first, second],
    );
    ir.root = Some(region);
    let mut runtime = Runtime::default();
    let selection = TextSelection {
        anchor: TextPosition {
            node: NodeId(77),
            character_index: 1,
        },
        focus: TextPosition {
            node: NodeId(77),
            character_index: 4,
        },
    };

    assert!(set_text_selection(
        &mut runtime,
        &ir,
        &LayoutSnapshot::default(),
        region,
        &semantics,
        &selection,
        &HashMap::new(),
    ));
    let selected = SelectionRegionController::new(region)
        .selection(&runtime.runtime_state)
        .expect("region selection");
    assert_eq!(selected.base.node_id, first);
    assert_eq!(selected.base.offset.utf8_offset(), 1);
    assert_eq!(selected.extent.node_id, second);
    assert_eq!(selected.extent.offset.utf8_offset(), "🦀".len());

    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));
    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let region_node = update
        .nodes
        .iter()
        .find_map(|(_, node)| (node.value().as_deref() == Some("aé\n🦀z")).then_some(node))
        .expect("selection region accessibility node");
    assert!(region_node.supports_action(Action::SetTextSelection));
    assert!(region_node.children().is_empty());
}

#[test]
fn text_input_accessibility_exposes_validation_without_masked_value() {
    let target = WidgetId::explicit("validated-password");
    let semantics = Semantics {
        role: Role::TextInput,
        label: Some("Password".into()),
        value: Some("do-not-expose".into()),
        masked: true,
        required: true,
        validation_state: fission_ir::semantics::TextFieldValidationState::Invalid,
        validation_message: Some("Password is required".into()),
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics), vec![]);
    ir.root = Some(target);
    let runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::PasswordInput)
        .expect("password input node");

    assert!(node.is_required());
    assert_eq!(node.invalid(), Some(AccessInvalid::True));
    assert_eq!(node.description(), Some("Password is required"));
    assert_eq!(node.live(), Some(Live::Polite));
    assert!(node.is_live_atomic());
    assert_eq!(node.value(), None);
}

#[test]
fn alert_accessibility_is_atomic_and_assertive() {
    let target = WidgetId::explicit("status-alert");
    let mut ir = CoreIR::new();
    add_node(
        &mut ir,
        target,
        Op::Semantics(Semantics {
            role: Role::Alert,
            ..Semantics::default()
        }),
        vec![],
    );
    ir.root = Some(target);
    let runtime = text_dispatch_runtime();
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 80.0));

    let update = build_tree_update(&ir, &layout, &runtime, 1.0).update;
    let node = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == AccessRole::Alert)
        .expect("alert accessibility node");

    assert_eq!(node.live(), Some(Live::Assertive));
    assert!(node.is_live_atomic());
}

#[test]
fn accesskit_set_value_reports_dispatch_failure_and_restores_editor_state() {
    let target = WidgetId::explicit("bad-contextual-payload");
    let semantics = Semantics {
        role: Role::TextInput,
        actions: ActionSet {
            entries: vec![ActionEntry {
                trigger: ActionTrigger::TextChanged,
                action_id: UpdateField::static_id().as_u128(),
                payload_data: Some(b"not-json".to_vec()),
            }],
        },
        ..Semantics::default()
    };
    let mut ir = CoreIR::new();
    add_node(&mut ir, target, Op::Semantics(semantics.clone()), vec![]);
    let mut runtime = text_dispatch_runtime();

    assert!(!dispatch_set_value_request(
        &mut runtime,
        &ir,
        target,
        "value",
    ));
    let state = runtime
        .get_app_state::<TextDispatchState>()
        .expect("text dispatch state");
    assert!(state.contextual.is_empty());
    assert!(runtime.runtime_state.text_edit.get(target).is_none());
}
