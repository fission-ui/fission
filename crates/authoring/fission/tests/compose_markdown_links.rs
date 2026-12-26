//! A Rustdoc hover has several destinations but only one scoped Compose reducer.
use fission::prelude::*;
use fission_core::authoring::{BuildCtx, LoweringContext};
use fission_core::event::{InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent};
use fission_core::internal::{build_layout_tree, lower_widget};
use fission_core::ui::widgets::text::rich_text_link_rects;
use fission_core::{build, Handler, NavigationCommand, ReducerContext, Runtime, View};
use fission_ir::op::{RichTextAnnotation, TextParagraphStyle, TextRun};
use fission_ir::{CoreIR, Op};
use fission_layout::{
    LayoutEngine, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot, ParagraphSelectionBox,
    ResolvedParagraphLayout, TextMeasurer,
};
use std::sync::Arc;

const MARKDOWN: &str = "See [struct `Widget`](fission://symbol/Widget) or [View](/docs/View).";

#[derive(Debug, Default)]
struct Docs {
    opened: Vec<(u32, String)>,
}

impl GlobalState for Docs {}

fission_component! {
    Hover<Docs> {
        props {
            editor: u32,
            markdown: String,
        }
    }

    view(hover, state, cx) => MarkdownContent(
        hover.markdown.clone(),
        on_link: reduce {
            let (_, event) = MarkdownLinkActivated::from_action_input(cx.input)
                .expect("destination of the activated link");
            state.opened.push((hover.editor, event.hyperlink.href));
        },
    )
}

// Keep font metrics deterministic while exercising real annotation ranges,
// hit testing, focus, action registration and dispatch.
struct Monospace;

impl TextMeasurer for Monospace {
    fn measure(&self, text: &str, _: f32, _: Option<f32>) -> (f32, f32) {
        (text.len() as f32 * 10.0, 20.0)
    }

    fn resolve_rich_text(&self, runs: &[TextRun], width: Option<f32>) -> ResolvedParagraphLayout {
        let len = runs.iter().map(|run| run.text.len()).sum::<usize>();
        let mut layout = ResolvedParagraphLayout::empty(width);
        layout.size = LayoutSize::new(len as f32 * 10.0, 20.0);
        layout.selection_boxes = (0..len)
            .map(|i| ParagraphSelectionBox {
                start_index: i,
                end_index: i + 1,
                line_index: 0,
                rect: LayoutRect::new(i as f32 * 10.0, 0.0, 10.0, 20.0),
            })
            .collect();
        layout
    }

    fn resolve_rich_text_annotation_at_point(
        &self,
        _: &[TextRun],
        _: Option<f32>,
        x: f32,
        y: f32,
        _: TextParagraphStyle,
        annotations: &[RichTextAnnotation],
    ) -> Option<RichTextAnnotation> {
        if x < 0.0 || !(0.0..20.0).contains(&y) {
            return None;
        }
        annotations
            .iter()
            .find(|a| a.range.contains(&((x / 10.0) as usize)))
            .cloned()
    }
}

fn render(make: impl FnOnce() -> Widget) -> (Runtime, CoreIR, LayoutSnapshot) {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(Monospace);
    let mut runtime = Runtime::default()
        .with_global_state(Docs::default())
        .with_measurer(measurer.clone());
    let env = Env::default();
    let mut context = BuildCtx::<Docs>::new();
    let view = View::new(
        runtime.get_global_state::<Docs>().unwrap(),
        &runtime.runtime_state,
        &env,
        None,
    );
    let widget = build::enter(&mut context, &view, make);
    runtime.absorb_registry(context.registry);
    let mut lowering = LoweringContext::new(&env, &runtime.runtime_state, Some(&measurer), None);
    let root = lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    runtime.reconcile_ir(&ir);
    let layout = LayoutEngine::new()
        .with_measurer(measurer)
        .compute_layout(
            &build_layout_tree(&ir, &env),
            root,
            LayoutSize::new(420.0, 200.0),
            &|_| 0.0,
        )
        .unwrap();
    runtime.post_layout_hook(&ir, &layout);
    (runtime, ir, layout)
}

fn link(ir: &CoreIR, href: &str) -> WidgetId {
    ir.nodes
        .iter()
        .find_map(|(&id, node)| match &node.op {
            Op::Semantics(s)
                if s.role == Role::Link
                    && s.focusable
                    && s.hyperlink.as_ref().is_some_and(|link| link.href == href) =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("focusable link with its original href")
}

fn click(runtime: &mut Runtime, ir: &CoreIR, layout: &LayoutSnapshot, href: &str) {
    let (_, rects) = rich_text_link_rects(ir, layout, link(ir, href)).unwrap();
    let rect = rects[0];
    let point = LayoutPoint::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    );
    for event in [
        PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        },
        PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        },
    ] {
        runtime
            .handle_input(InputEvent::Pointer(event), ir, layout)
            .unwrap();
    }
}

#[test]
fn styled_symbol_is_one_focusable_link_with_its_entire_label() {
    let (_, ir, _) = render(|| Hover::new(17, MARKDOWN.to_owned()).into());
    let symbols = ir
        .nodes
        .values()
        .filter_map(|node| match &node.op {
            Op::Semantics(s)
                if s.role == Role::Link
                    && s.focusable
                    && s.hyperlink
                        .as_ref()
                        .is_some_and(|link| link.href == "fission://symbol/Widget") =>
            {
                s.label.as_deref()
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(symbols, ["struct Widget"]);
}

#[test]
fn repeated_references_have_distinct_focus_targets_and_hit_rectangles() {
    let (_, ir, layout) =
        render(|| MarkdownContent::new("[Widget](/widget) or [the same type](/widget)").into());
    let mut links = ir
        .nodes
        .iter()
        .filter_map(|(&id, node)| match &node.op {
            Op::Semantics(s) if s.role == Role::Link && s.focusable => {
                assert_eq!(s.hyperlink.as_ref().unwrap().href, "/widget");
                let (_, rects) = rich_text_link_rects(&ir, &layout, id).unwrap();
                Some((s.identifier.as_ref().unwrap(), rects[0].x()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    links.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(links.len(), 2);
    assert_ne!(links[0].0, links[1].0);
    assert!(links[0].1 < links[1].1);
}

#[test]
fn typed_viewer_handlers_receive_the_chosen_link_not_the_template() {
    fn open(state: &mut Docs, event: MarkdownLinkActivated, _: &mut ReducerContext<Docs>) {
        state.opened.push((1, event.hyperlink.href));
    }

    for scoped in [false, true] {
        let (mut runtime, ir, layout) = render(|| {
            let (build, _) = build::current::<Docs>();
            let handler = open as Handler<Docs, MarkdownLinkActivated>;
            let template = MarkdownLinkActivated::new(Hyperlink::new("/template"));
            let action = if scoped {
                build.bind_scoped(WidgetId::explicit("viewer"), "open", template, handler)
            } else {
                build.bind(template, handler)
            };
            MarkdownViewer::new(MARKDOWN).on_link(action).into()
        });
        click(&mut runtime, &ir, &layout, "/docs/View");
        assert_eq!(
            runtime.get_global_state::<Docs>().unwrap().opened,
            [(1, "/docs/View".to_owned())],
            "scoped: {scoped}"
        );
        assert!(runtime.take_pending_navigation().is_empty());
    }
}

#[test]
fn click_dispatches_the_chosen_symbol_to_the_owning_component_once() {
    let (mut runtime, ir, layout) = render(|| Hover::new(17, MARKDOWN.to_owned()).into());
    click(&mut runtime, &ir, &layout, "/docs/View");
    click(&mut runtime, &ir, &layout, "fission://symbol/Widget");
    assert_eq!(
        runtime.get_global_state::<Docs>().unwrap().opened,
        [
            (17, "/docs/View".to_owned()),
            (17, "fission://symbol/Widget".to_owned())
        ]
    );
    assert!(runtime.take_pending_navigation().is_empty());
}

#[test]
fn a_symbol_click_inside_a_selection_region_does_not_select_nearby_text() {
    let region = WidgetId::explicit("details");
    let (mut runtime, ir, layout) = render(|| {
        SelectionRegion::new(Column {
            children: vec![
                Text::new("Copy this text").selectable(true).into(),
                Hover::new(73, MARKDOWN.to_owned()).into(),
            ],
            ..Default::default()
        })
        .controller(SelectionRegionController::new(region))
        .into()
    });
    click(&mut runtime, &ir, &layout, "fission://symbol/Widget");
    assert_eq!(
        runtime.get_global_state::<Docs>().unwrap().opened,
        [(73, "fission://symbol/Widget".to_owned())]
    );
    assert!(runtime.take_pending_navigation().is_empty());
    assert!(runtime
        .runtime_state
        .selectable_text
        .region_selection(region)
        .is_none());
}

fn activate_next_link(runtime: &mut Runtime, ir: &CoreIR, layout: &LayoutSnapshot, href: &str) {
    for key_code in [KeyCode::Tab, KeyCode::Enter] {
        runtime
            .handle_input(
                InputEvent::Keyboard(KeyEvent::Down {
                    key_code,
                    modifiers: 0,
                }),
                ir,
                layout,
            )
            .unwrap();
    }
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(link(ir, href))
    );
}

#[test]
fn keyboard_visits_and_activates_each_symbol_without_also_navigating() {
    let (mut runtime, ir, layout) = render(|| Hover::new(42, MARKDOWN.to_owned()).into());
    activate_next_link(&mut runtime, &ir, &layout, "fission://symbol/Widget");
    activate_next_link(&mut runtime, &ir, &layout, "/docs/View");
    assert_eq!(
        runtime.get_global_state::<Docs>().unwrap().opened,
        [
            (42, "fission://symbol/Widget".to_owned()),
            (42, "/docs/View".to_owned())
        ]
    );
    assert!(runtime.take_pending_navigation().is_empty());
}

#[test]
fn linked_image_uses_the_same_compose_handler_and_preserves_its_label() {
    let (mut runtime, ir, layout) =
        render(|| Hover::new(7, "[![Type hierarchy](hierarchy.png)](/types)".to_owned()).into());
    let Op::Semantics(semantics) = &ir.nodes[&link(&ir, "/types")].op else {
        unreachable!()
    };
    assert_eq!(semantics.label.as_deref(), Some("Type hierarchy"));
    activate_next_link(&mut runtime, &ir, &layout, "/types");
    assert_eq!(
        runtime.get_global_state::<Docs>().unwrap().opened,
        [(7, "/types".to_owned())]
    );
    assert!(runtime.take_pending_navigation().is_empty());
}

#[test]
fn markdown_without_a_callback_keeps_shell_navigation_and_filters_private_routes() {
    let (mut runtime, ir, layout) = render(|| MarkdownContent::new(MARKDOWN).into());
    let links = ir
        .nodes
        .values()
        .filter(|node| {
            matches!(
                &node.op, Op::Semantics(s) if s.role == Role::Link
            )
        })
        .count();
    assert_eq!(links, 1, "the private route is plain text");
    click(&mut runtime, &ir, &layout, "/docs/View");
    assert_eq!(
        runtime.take_pending_navigation(),
        [NavigationCommand::Open(Hyperlink::new("/docs/View"))]
    );
}
