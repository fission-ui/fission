//! A tooltip on the expanded parent overlaps the newly inserted row.
use fission::prelude::*;
use fission::widgets::Tooltip;
use fission_core::authoring::{BuildCtx, LoweringContext};
use fission_core::event::{InputEvent, PointerButton, PointerEvent, PointerId, PointerKind};
use fission_core::ui::{Overlay, ZStack};
use fission_core::{build, internal, Runtime, View, WidgetMotion};
use fission_ir::{ActionTrigger, CoreIR, Op};
use fission_layout::{LayoutEngine, LayoutSnapshot, TextMeasurer};
use std::sync::Arc;

#[derive(Default, Debug)]
struct Tree {
    opened: Vec<String>,
    menus: Vec<String>,
}

impl GlobalState for Tree {}

fission_component! {
    Folder<Tree> {
        props {
            name: String,
            depth: usize,
        }
    }

    view(row, state, cx) => GestureDetector(
        on_secondary_click: reduce { state.menus.push(row.name.clone()); },
        child: Tooltip(
            id: WidgetId::explicit(&format!("tip:{}", row.name)),
            text: format!("Toggle folder {}", row.name),
            child: Button(
                variant: ButtonVariant::Ghost,
                semantics: Semantics {
                    role: Role::TreeItem,
                    label: Some(row.name.clone()),
                    expanded: Some(state.opened.contains(&row.name)),
                    focusable: true,
                    ..Default::default()
                },
                child: Text(row.name.clone()),
                width: 98.0,
                height: 24.0,
                padding: [
                    2.0 + row.depth as f32 * 16.0,
                    2.0,
                    2.0,
                    2.0,
                ],
                motion: Some(ButtonMotion::None),
                on_press: reduce { state.opened.push(row.name.clone()); },
            )
                .semantics_identifier(row.name.clone()),
        ),
    )
}

struct Metrics;

impl TextMeasurer for Metrics {
    fn measure(&self, text: &str, _: f32, _: Option<f32>) -> (f32, f32) {
        (text.len() as f32 * 7.0, 16.0)
    }
}

fn frame(
    runtime: &mut Runtime,
    env: &Env,
    previous: Option<&LayoutSnapshot>,
) -> (CoreIR, LayoutSnapshot) {
    let mut ctx = BuildCtx::<Tree>::new();
    let state = runtime.get_global_state::<Tree>().unwrap();
    let view = View::new(state, &runtime.runtime_state, env, previous);
    let mut folders = vec![("section".to_owned(), 0)];
    if state.opened.iter().any(|name| name == "section") {
        folders.push(("sub".to_owned(), 1));
        if state.opened.iter().any(|name| name == "sub") {
            folders.push(("end".to_owned(), 2));
        }
    }
    folders.extend((0..96).map(|i| (format!("sibling-{i}"), 0)));
    let keys: Vec<_> = folders
        .iter()
        .map(|(name, _)| WidgetId::explicit(name))
        .collect();
    let rows = build::enter(&mut ctx, &view, || {
        LazyColumn::with_keyed_item_builder(
            folders.len(),
            24.0,
            move |i| keys[i],
            move |i| {
                let (name, depth) = &folders[i];
                Folder::new(name.clone(), *depth).into()
            },
        )
        .id(WidgetId::explicit("tree-scroll"))
        .into()
    });
    // Mirror the shell: portals are above the scroller in viewport coordinates.
    let content = internal::resolve_widget_identities_owned(rows, WidgetId::app_root());
    let portals = ctx
        .take_portals()
        .into_iter()
        .map(|(_, node)| {
            Container::new(node)
                .width(env.viewport_size.width)
                .height(env.viewport_size.height)
                .into()
        })
        .collect();
    let root = Overlay {
        id: None,
        content,
        overlay: ZStack {
            children: portals,
            ..Default::default()
        }
        .into(),
    };
    runtime.sync_motion_declarations(&ctx.take_motion_declarations(), previous);
    runtime.clear_reducers();
    runtime.absorb_registry(ctx.registry);
    let mut lower = LoweringContext::new(env, &runtime.runtime_state, None, previous);
    let id = internal::lower_widget_with_root_owned(
        root.into(),
        &mut lower,
        internal::shell_root_id(WidgetId::app_root()),
    );
    lower.set_root(id);
    let ir = lower.into_ir();
    runtime.reconcile_ir(&ir);
    let layout = LayoutEngine::new()
        .with_measurer(Arc::new(Metrics))
        .compute_layout(
            &internal::build_layout_tree(&ir, env),
            id,
            env.viewport_size,
            &|_| 0.0,
        )
        .unwrap();
    runtime.post_layout_hook(&ir, &layout);
    (ir, layout)
}

fn row_center(ir: &CoreIR, layout: &LayoutSnapshot, name: &str, expanded: bool) -> LayoutPoint {
    let (&id, _) = ir
        .nodes
        .iter()
        .find(|(_, node)| {
            matches!(
                &node.op, Op::Semantics(s) if s.role == Role::TreeItem
                    && s.identifier.as_deref() == Some(name)
                    && s.expanded == Some(expanded)
                    && s.actions.entries.iter().any(|entry| entry.trigger == ActionTrigger::Default)
            )
        })
        .unwrap_or_else(|| panic!("missing actionable row {name} with expanded={expanded}"));
    let rect = layout.get_node_rect(id).unwrap();
    LayoutPoint::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    )
}

fn tap(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    point: LayoutPoint,
    button: PointerButton,
) -> bool {
    // Just like LiveTest, send both events against the same presented frame.
    let mut dispatched = false;
    for event in [
        PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: button.clone(),
            modifiers: 0,
        },
        PointerEvent::Up {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button,
            modifiers: 0,
        },
    ] {
        dispatched |= runtime
            .handle_input_with_outcome(InputEvent::Pointer(event), ir, layout)
            .unwrap()
            .dispatched_actions;
    }
    dispatched
}

fn exercise_new_row(button: PointerButton, widget_motion: WidgetMotion) {
    let env = Env {
        viewport_size: LayoutSize::new(220.0, 180.0),
        widget_motion,
        ..Default::default()
    };
    let mut runtime = Runtime::default().with_global_state(Tree::default());
    let (ir, layout) = frame(&mut runtime, &env, None);
    let parent = row_center(&ir, &layout, "section", false);
    assert!(tap(
        &mut runtime,
        &ir,
        &layout,
        parent,
        PointerButton::Primary
    ));
    assert_eq!(
        runtime.get_global_state::<Tree>().unwrap().opened,
        ["section"]
    );

    let (ir, layout) = frame(&mut runtime, &env, Some(&layout));
    let child = row_center(&ir, &layout, "sub", false);
    let (tooltip_id, tooltip) = ir
        .nodes
        .iter()
        .find_map(|(&id, node)| match &node.op {
            Op::Semantics(s)
                if s.role == Role::Tooltip
                    && s.label.as_deref() == Some("Toggle folder section") =>
            {
                Some((id, layout.get_node_rect(id)?))
            }
            _ => None,
        })
        .expect("the preceding pointer tap must open a real tooltip");
    assert!(
        ir.nodes.values().any(|node| matches!(
            &node.op, Op::Semantics(s) if s.described_by.contains(&tooltip_id)
        )),
        "the trigger must still reference the description"
    );
    assert!(
        tooltip.contains(child),
        "tip {tooltip:?} must overlap child {child:?}"
    );
    let dispatched = tap(&mut runtime, &ir, &layout, child, button.clone());
    assert!(
        !runtime
            .runtime_state
            .interaction
            .hover_path
            .contains(&tooltip_id),
        "the parent tooltip intercepted the {button:?} tap with motion {widget_motion:?}"
    );
    assert!(dispatched, "no action dispatched for the {button:?} tap");
    let state = runtime.get_global_state::<Tree>().unwrap();
    if button == PointerButton::Primary {
        assert_eq!(state.opened, ["section", "sub"]);
        assert!(state.menus.is_empty());
        let (ir, layout) = frame(&mut runtime, &env, Some(&layout));
        row_center(&ir, &layout, "sub", true);
        row_center(&ir, &layout, "end", false);
    } else {
        assert_eq!(state.menus, ["sub"]);
        assert_eq!(state.opened, ["section"]);
    }
}

#[test]
fn newly_inserted_row_expands_under_the_parent_tooltip() {
    exercise_new_row(PointerButton::Primary, WidgetMotion::Standard);
    exercise_new_row(PointerButton::Primary, WidgetMotion::Off);
}

#[test]
fn newly_inserted_row_receives_secondary_click_under_the_parent_tooltip() {
    exercise_new_row(PointerButton::Secondary, WidgetMotion::Standard);
    exercise_new_row(PointerButton::Secondary, WidgetMotion::Off);
}
