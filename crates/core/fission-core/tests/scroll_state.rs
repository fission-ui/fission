use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fission_core::authoring::LoweringContext;
use fission_core::env::{Env, RuntimeState};
use fission_core::internal::build_layout_tree;
use fission_core::ui::{Container, Scroll, TextInput, Widget};
use fission_core::{Runtime, ScrollStateMap, WidgetIdExt};
use fission_ir::{CoreIR, FlexDirection, LayoutOp, Op, WidgetId};
use fission_layout::{
    LayoutEngine, LayoutPoint, LayoutSize, LineMetric, ParagraphCaretStop, ResolvedParagraphLayout,
    TextMeasurer,
};

#[derive(Default)]
struct RecordingImeHandler {
    cursor_areas: Mutex<Vec<fission_layout::LayoutRect>>,
    editing_values: Mutex<Vec<fission_core::TextEditingValue>>,
}

impl fission_core::env::ImeHandler for RecordingImeHandler {
    fn set_ime_allowed(&self, _allowed: bool) {}

    fn set_ime_cursor_area(&self, rect: fission_layout::LayoutRect) {
        self.cursor_areas.lock().unwrap().push(rect);
    }

    fn set_editing_value(&self, value: &fission_core::TextEditingValue) {
        self.editing_values.lock().unwrap().push(value.clone());
    }
}

struct FixedTextMeasurer;

impl TextMeasurer for FixedTextMeasurer {
    fn measure(&self, text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (text.chars().count() as f32 * 10.0, 20.0)
    }

    fn get_line_metrics(
        &self,
        text: &str,
        _font_size: f32,
        _available_width: Option<f32>,
    ) -> Vec<LineMetric> {
        vec![LineMetric {
            start_index: 0,
            end_index: text.len(),
            baseline: 16.0,
            height: 20.0,
            width: text.chars().count() as f32 * 10.0,
        }]
    }

    fn get_caret_position(
        &self,
        text: &str,
        _font_size: f32,
        _available_width: Option<f32>,
        caret_index: usize,
    ) -> (f32, f32) {
        (
            text[..caret_index.min(text.len())].chars().count() as f32 * 10.0,
            16.0,
        )
    }
}

struct CountingResolvedTextMeasurer {
    metric_calls: Arc<AtomicUsize>,
}

impl CountingResolvedTextMeasurer {
    fn record_metric_call(&self) {
        self.metric_calls.fetch_add(1, Ordering::Relaxed);
    }
}

impl TextMeasurer for CountingResolvedTextMeasurer {
    fn measure(&self, text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        self.record_metric_call();
        (text.chars().count() as f32 * 10.0, 20.0)
    }

    fn get_line_metrics(
        &self,
        text: &str,
        _font_size: f32,
        _available_width: Option<f32>,
    ) -> Vec<LineMetric> {
        self.record_metric_call();
        vec![LineMetric {
            start_index: 0,
            end_index: text.len(),
            baseline: 16.0,
            height: 20.0,
            width: text.chars().count() as f32 * 10.0,
        }]
    }

    fn get_caret_position(
        &self,
        text: &str,
        _font_size: f32,
        _available_width: Option<f32>,
        caret_index: usize,
    ) -> (f32, f32) {
        self.record_metric_call();
        (
            text[..caret_index.min(text.len())].chars().count() as f32 * 10.0,
            16.0,
        )
    }

    fn resolve_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        let text = runs.iter().map(|run| run.text.as_str()).collect::<String>();
        let mut paragraph = ResolvedParagraphLayout::empty(available_width);
        paragraph.size = LayoutSize::new(text.chars().count() as f32 * 10.0, 20.0);
        paragraph.lines.push(LineMetric {
            start_index: 0,
            end_index: text.len(),
            baseline: 16.0,
            height: 20.0,
            width: paragraph.size.width,
        });
        paragraph.caret_stops = (0..=text.len())
            .map(|index| ParagraphCaretStop {
                index,
                upstream: false,
                position: LayoutPoint::new(index as f32 * 10.0, 16.0),
                height: 20.0,
            })
            .collect();
        paragraph
    }
}

fn focused_text_input_frame(
    state: &RuntimeState,
    engine: &mut LayoutEngine,
    input_id: WidgetId,
    value: &str,
    width: f32,
) -> (CoreIR, fission_layout::LayoutSnapshot, WidgetId) {
    focused_text_input_frame_with_scroll_padding(state, engine, input_id, value, width, None)
}

fn focused_text_input_frame_with_scroll_padding(
    state: &RuntimeState,
    engine: &mut LayoutEngine,
    input_id: WidgetId,
    value: &str,
    width: f32,
    scroll_padding: Option<[f32; 4]>,
) -> (CoreIR, fission_layout::LayoutSnapshot, WidgetId) {
    text_input_frame(state, engine, input_id, value, width, scroll_padding, false)
}

fn focused_text_input_frame_with_scroll_dependency(
    state: &RuntimeState,
    engine: &mut LayoutEngine,
    input_id: WidgetId,
    value: &str,
    width: f32,
) -> (CoreIR, fission_layout::LayoutSnapshot, WidgetId) {
    text_input_frame(state, engine, input_id, value, width, None, true)
}

fn text_input_frame(
    state: &RuntimeState,
    engine: &mut LayoutEngine,
    input_id: WidgetId,
    value: &str,
    width: f32,
    scroll_padding: Option<[f32; 4]>,
    observe_scroll: bool,
) -> (CoreIR, fission_layout::LayoutSnapshot, WidgetId) {
    let env = Env {
        viewport_size: LayoutSize::new(width, 80.0),
        ..Env::default()
    };
    let widget: Widget = TextInput {
        id: Some(input_id),
        semantics_identifier: Some("responsive-title-input".into()),
        value: value.to_string(),
        width: Some(width),
        height: Some(48.0),
        font_size: Some(16.0),
        scroll_padding,
        ..Default::default()
    }
    .into();
    let app_state = ();
    let view = fission_core::View::new(&app_state, state, &env, None);
    let mut build_ctx = fission_core::authoring::BuildCtx::new();
    fission_core::build::enter(&mut build_ctx, &view, || {
        if observe_scroll {
            let (ctx, _) = fission_core::build::current::<()>();
            ctx.mark_text_input_scroll_dependency(input_id);
        }
    });
    let mut lowering = LoweringContext::new(&env, state, None, None);
    for dependency in build_ctx.take_text_input_scroll_dependencies() {
        lowering.mark_text_input_scroll_dependency(dependency);
    }
    let root = fission_core::internal::lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    let scroll_id = ir
        .nodes
        .iter()
        .find_map(|(id, node)| {
            matches!(node.op, Op::Layout(LayoutOp::Scroll { .. })).then_some(*id)
        })
        .expect("text input scroll node");
    let input = build_layout_tree(&ir, &env);
    let layout = engine
        .compute_layout(&input, root, LayoutSize::new(width, 80.0), &|_| 0.0)
        .expect("text input layout");
    (ir, layout, scroll_id)
}

#[test]
fn focused_text_input_keeps_caret_visible_when_viewport_narrows() {
    let input_id = WidgetId::explicit("responsive-title-input");
    let value = "A long document title replaced through LiveTest";
    let measurer = Arc::new(FixedTextMeasurer);
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let mut runtime = Runtime::default().with_measurer(measurer);
    runtime
        .runtime_state
        .interaction
        .set_focused(Some(input_id));
    runtime
        .runtime_state
        .text_edit
        .sync_from_runtime(input_id, value, None, None, false);
    runtime
        .runtime_state
        .text_edit
        .set_caret(input_id, value.len(), None);

    let (desktop_ir, desktop_layout, desktop_scroll_id) =
        focused_text_input_frame(&runtime.runtime_state, &mut engine, input_id, value, 640.0);
    runtime.reconcile_ir(&desktop_ir);
    runtime.post_layout_hook(&desktop_ir, &desktop_layout);
    assert_eq!(
        runtime.runtime_state.scroll.get_offset(desktop_scroll_id),
        0.0
    );

    let (phone_ir, phone_layout, phone_scroll_id) =
        focused_text_input_frame(&runtime.runtime_state, &mut engine, input_id, value, 180.0);
    runtime.reconcile_ir(&phone_ir);
    runtime.post_layout_hook(&phone_ir, &phone_layout);

    let phone_offset = runtime.runtime_state.scroll.get_offset(phone_scroll_id);
    assert!(
        phone_offset > 0.0,
        "shrinking the viewport must reveal the retained caret at the end of the value"
    );
    let phone_viewport_width = phone_layout
        .get_node_geometry(phone_scroll_id)
        .expect("phone text input scroll geometry")
        .rect
        .width();
    let caret_right = value.chars().count() as f32 * 10.0 + 2.0;
    assert!(
        caret_right - phone_offset <= phone_viewport_width - 3.0 + 0.001,
        "the retained caret should remain inside the phone viewport's trailing scroll margin"
    );
}

#[test]
fn text_input_scroll_snapshot_tracks_pointer_scroll_only_when_opted_in() {
    let value = "x".repeat(80);
    let measurer = Arc::new(FixedTextMeasurer);
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());

    let input_id = WidgetId::explicit("observed-scroll-input");
    let mut runtime = Runtime::default().with_measurer(measurer.clone());
    let (ir, layout, scroll_id) = focused_text_input_frame_with_scroll_dependency(
        &runtime.runtime_state,
        &mut engine,
        input_id,
        &value,
        100.0,
    );
    assert!(ir.scroll_build_dependencies.contains(&scroll_id));
    runtime.reconcile_ir(&ir);
    runtime.post_layout_hook(&ir, &layout);
    let initial = runtime
        .runtime_state
        .text_input_scroll
        .get(input_id)
        .expect("opted-in input exposes its initial scroll snapshot");
    assert_eq!(initial.offset, 0.0);
    assert!(initial.content_extent > initial.viewport_extent);

    let geometry = layout
        .get_node_geometry(scroll_id)
        .expect("internal TextInput scroll node has geometry");
    let point = LayoutPoint::new(
        geometry.rect.origin.x + geometry.rect.size.width / 2.0,
        geometry.rect.origin.y + geometry.rect.size.height / 2.0,
    );
    let outcome = runtime
        .handle_input_with_outcome(
            fission_core::InputEvent::Pointer(fission_core::PointerEvent::Scroll {
                point,
                delta: LayoutPoint::new(35.0, 0.0),
                delta_mode: Default::default(),
                phase: Default::default(),
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .expect("pointer scroll is handled");
    let observed = runtime
        .runtime_state
        .text_input_scroll
        .get(input_id)
        .expect("opted-in input keeps its snapshot current after pointer scroll");
    assert!(observed.offset > 0.0);
    assert!(
        outcome.requires_build,
        "the opted-in tree reads this offset"
    );

    let previous_viewport_extent = observed.viewport_extent;
    let (resized_ir, resized_layout, resized_scroll_id) =
        focused_text_input_frame_with_scroll_dependency(
            &runtime.runtime_state,
            &mut engine,
            input_id,
            &value,
            80.0,
        );
    assert_eq!(resized_scroll_id, scroll_id);
    runtime.reconcile_ir(&resized_ir);
    assert!(runtime.post_layout_hook_after_frame(&resized_ir, &resized_layout, false));
    let resized_snapshot = runtime
        .runtime_state
        .text_input_scroll
        .get(input_id)
        .expect("opted-in input refreshes its snapshot after layout changes");
    assert_ne!(resized_snapshot.viewport_extent, previous_viewport_extent);

    let ordinary_id = WidgetId::explicit("ordinary-scroll-input");
    let mut ordinary_runtime = Runtime::default().with_measurer(measurer.clone());
    let (ordinary_ir, ordinary_layout, ordinary_scroll_id) = focused_text_input_frame(
        &ordinary_runtime.runtime_state,
        &mut engine,
        ordinary_id,
        &value,
        100.0,
    );
    assert!(!ordinary_ir
        .scroll_build_dependencies
        .contains(&ordinary_scroll_id));
    let ordinary_geometry = ordinary_layout
        .get_node_geometry(ordinary_scroll_id)
        .expect("ordinary internal scroll node has geometry");
    let ordinary_point = LayoutPoint::new(
        ordinary_geometry.rect.origin.x + ordinary_geometry.rect.size.width / 2.0,
        ordinary_geometry.rect.origin.y + ordinary_geometry.rect.size.height / 2.0,
    );
    ordinary_runtime
        .handle_input(
            fission_core::InputEvent::Pointer(fission_core::PointerEvent::Move {
                pointer_id: fission_core::PointerId::MOUSE,
                kind: fission_core::PointerKind::Mouse,
                point: ordinary_point,
                modifiers: 0,
            }),
            &ordinary_ir,
            &ordinary_layout,
        )
        .expect("pointer hover is established before ordinary scrolling");
    let ordinary_outcome = ordinary_runtime
        .handle_input_with_outcome(
            fission_core::InputEvent::Pointer(fission_core::PointerEvent::Scroll {
                point: ordinary_point,
                delta: LayoutPoint::new(35.0, 0.0),
                delta_mode: Default::default(),
                phase: Default::default(),
                modifiers: 0,
            }),
            &ordinary_ir,
            &ordinary_layout,
        )
        .expect("ordinary TextInput scroll is handled");
    assert!(
        ordinary_runtime
            .runtime_state
            .scroll
            .get_offset(ordinary_scroll_id)
            > 0.0
    );
    assert!(ordinary_runtime
        .runtime_state
        .text_input_scroll
        .get(ordinary_id)
        .is_none());
    assert!(
        !ordinary_outcome.requires_build,
        "ordinary TextInput scrolling remains compositor-only"
    );
}

#[test]
fn text_input_scroll_snapshot_tracks_caret_auto_scroll_and_preserves_padding() {
    let input_id = WidgetId::explicit("pending-scroll-input");
    let value = "x".repeat(80);
    let metric_calls = Arc::new(AtomicUsize::default());
    let measurer = Arc::new(CountingResolvedTextMeasurer {
        metric_calls: metric_calls.clone(),
    });
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let mut runtime = Runtime::default().with_measurer(measurer);
    runtime
        .runtime_state
        .interaction
        .set_focused(Some(input_id));
    let previous_value = "x".repeat(value.len() - 1);
    runtime
        .runtime_state
        .text_edit
        .sync_from_runtime(input_id, &previous_value, None, None, false);
    let state = runtime.runtime_state.text_edit.get_mut_or_default(input_id);
    state.apply_edit(
        previous_value.len()..previous_value.len(),
        "x",
        value.len(),
        value.len(),
    );
    assert!(state.pending_model_sync);

    let (ir, layout, scroll_id) = text_input_frame(
        &runtime.runtime_state,
        &mut engine,
        input_id,
        &value,
        100.0,
        Some([18.0, 24.0, 2.0, 3.0]),
        true,
    );
    let text_id = ir
        .nodes
        .iter()
        .find_map(|(id, node)| {
            matches!(node.op, Op::Paint(fission_ir::PaintOp::DrawRichText { .. })).then_some(*id)
        })
        .expect("text paint node");
    let paragraph = layout
        .get_resolved_paragraph(text_id)
        .expect("layout resolves the current text value");
    assert_eq!(
        paragraph.caret_stops.iter().map(|stop| stop.index).max(),
        Some(value.len())
    );

    metric_calls.store(0, Ordering::Relaxed);
    runtime.post_layout_hook(&ir, &layout);

    assert_eq!(metric_calls.load(Ordering::Relaxed), 0);
    let scroll_offset = runtime.runtime_state.scroll.get_offset(scroll_id);
    assert!(
        scroll_offset > 0.0,
        "the long value should scroll to its caret"
    );
    let snapshot = runtime
        .runtime_state
        .text_input_scroll
        .get(input_id)
        .expect("opted-in TextInput exposes its caret auto-scroll snapshot");
    assert_eq!(snapshot.offset, scroll_offset);
    assert_eq!(
        snapshot.viewport_extent,
        layout.get_node_geometry(scroll_id).unwrap().rect.width()
    );
    assert_eq!(
        snapshot.content_extent,
        layout
            .get_node_geometry(scroll_id)
            .unwrap()
            .content_size
            .width
    );
    let viewport_width = layout
        .get_node_geometry(scroll_id)
        .expect("text input scroll geometry")
        .rect
        .width();
    let caret_right = value.len() as f32 * 10.0 + 2.0;
    assert!(
        caret_right - scroll_offset <= viewport_width - 24.0 + 0.001,
        "right scroll padding should remain visible after deferred auto-scroll"
    );
    assert!(
        !runtime
            .runtime_state
            .text_edit
            .get(input_id)
            .expect("text input state")
            .pending_model_sync
    );
}

#[test]
fn pending_text_edit_ime_geometry_waits_for_current_layout() {
    let input_id = WidgetId::explicit("pending-ime-input");
    let previous_value = "x".repeat(79);
    let current_value = "x".repeat(80);
    let metric_calls = Arc::new(AtomicUsize::default());
    let measurer = Arc::new(CountingResolvedTextMeasurer {
        metric_calls: metric_calls.clone(),
    });
    let ime_handler = Arc::new(RecordingImeHandler::default());
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let mut runtime = Runtime::default()
        .with_measurer(measurer)
        .with_ime_handler(ime_handler.clone());
    runtime
        .runtime_state
        .interaction
        .set_focused(Some(input_id));
    runtime
        .runtime_state
        .text_edit
        .sync_from_runtime(input_id, &previous_value, None, None, false);

    let (previous_ir, previous_layout, _) = focused_text_input_frame(
        &runtime.runtime_state,
        &mut engine,
        input_id,
        &previous_value,
        100.0,
    );
    runtime.reconcile_ir(&previous_ir);
    runtime.post_layout_hook(&previous_ir, &previous_layout);

    metric_calls.store(0, Ordering::Relaxed);
    runtime
        .handle_input(
            fission_core::InputEvent::TextEdit(fission_core::TextEditCommand::SetValue {
                value: fission_core::TextEditingValue::from_text(current_value.clone()),
                source: fission_core::TextEditSource::Keyboard,
                phase: fission_core::TextValuePhase::Committed,
            }),
            &previous_ir,
            &previous_layout,
        )
        .expect("the text edit should be handled");

    assert_eq!(metric_calls.load(Ordering::Relaxed), 0);
    assert!(ime_handler.cursor_areas.lock().unwrap().is_empty());
    assert_eq!(
        ime_handler
            .editing_values
            .lock()
            .unwrap()
            .last()
            .map(|value| value.text.as_str()),
        Some(current_value.as_str()),
        "the platform editing value should still update immediately"
    );
    assert!(runtime
        .runtime_state
        .text_edit
        .get(input_id)
        .is_some_and(|state| state.pending_model_sync));

    let (current_ir, current_layout, _) = focused_text_input_frame(
        &runtime.runtime_state,
        &mut engine,
        input_id,
        &current_value,
        100.0,
    );
    metric_calls.store(0, Ordering::Relaxed);
    runtime.post_layout_hook(&current_ir, &current_layout);

    assert_eq!(metric_calls.load(Ordering::Relaxed), 0);
    assert_eq!(ime_handler.cursor_areas.lock().unwrap().len(), 1);
    assert!(
        !runtime
            .runtime_state
            .text_edit
            .get(input_id)
            .expect("retained text edit state")
            .pending_model_sync
    );

    // Length-only validation would accept the previous paragraph after a
    // same-length replacement, even though its glyph geometry is stale.
    let same_length_value = "y".repeat(current_value.len());
    metric_calls.store(0, Ordering::Relaxed);
    runtime
        .handle_input(
            fission_core::InputEvent::TextEdit(fission_core::TextEditCommand::SetValue {
                value: fission_core::TextEditingValue::from_text(same_length_value.clone()),
                source: fission_core::TextEditSource::Keyboard,
                phase: fission_core::TextValuePhase::Committed,
            }),
            &current_ir,
            &current_layout,
        )
        .expect("the same-length text replacement should be handled");

    assert_eq!(metric_calls.load(Ordering::Relaxed), 0);
    assert_eq!(ime_handler.cursor_areas.lock().unwrap().len(), 1);
    assert!(runtime
        .runtime_state
        .text_edit
        .get(input_id)
        .is_some_and(|state| state.pending_model_sync));

    let (same_length_ir, same_length_layout, _) = focused_text_input_frame(
        &runtime.runtime_state,
        &mut engine,
        input_id,
        &same_length_value,
        100.0,
    );
    metric_calls.store(0, Ordering::Relaxed);
    runtime.post_layout_hook(&same_length_ir, &same_length_layout);

    assert_eq!(metric_calls.load(Ordering::Relaxed), 0);
    assert_eq!(ime_handler.cursor_areas.lock().unwrap().len(), 2);
    assert!(
        !runtime
            .runtime_state
            .text_edit
            .get(input_id)
            .expect("retained text edit state")
            .pending_model_sync
    );
}

#[test]
fn responsive_text_input_scroll_uses_semantic_caret_without_retained_session() {
    let desktop_id = WidgetId::explicit("responsive-title-input.desktop");
    let phone_id = WidgetId::explicit("responsive-title-input.phone");
    let value = "A long document title replaced through LiveTest";
    let measurer = Arc::new(FixedTextMeasurer);
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let mut runtime = Runtime::default().with_measurer(measurer);

    let (desktop_ir, desktop_layout, desktop_scroll_id) = focused_text_input_frame(
        &runtime.runtime_state,
        &mut engine,
        desktop_id,
        value,
        640.0,
    );
    runtime
        .set_focused_widget(
            &desktop_ir,
            Some(desktop_id),
            fission_core::TextEditSource::Programmatic,
        )
        .expect("focus the desktop input");
    runtime
        .reconcile_focus_with_layout(&desktop_ir, &desktop_layout)
        .unwrap();
    runtime.post_layout_hook(&desktop_ir, &desktop_layout);
    assert_eq!(
        runtime.runtime_state.scroll.get_offset(desktop_scroll_id),
        0.0
    );

    let (phone_ir, phone_layout, phone_scroll_id) =
        focused_text_input_frame(&runtime.runtime_state, &mut engine, phone_id, value, 180.0);
    runtime
        .reconcile_focus_with_layout(&phone_ir, &phone_layout)
        .unwrap();
    assert_eq!(runtime.runtime_state.interaction.focused, Some(phone_id));
    assert!(runtime.runtime_state.text_edit.get(phone_id).is_none());
    runtime.post_layout_hook(&phone_ir, &phone_layout);

    assert_eq!(
        runtime.runtime_state.text_edit.get(phone_id).unwrap().caret,
        value.len(),
        "responsive focus replacement should inherit the lowered end selection"
    );
    let phone_offset = runtime.runtime_state.scroll.get_offset(phone_scroll_id);
    let phone_viewport_width = phone_layout
        .get_node_geometry(phone_scroll_id)
        .expect("phone text input scroll geometry")
        .rect
        .width();
    let caret_right = value.chars().count() as f32 * 10.0 + 2.0;
    assert!(
        phone_offset > 0.0,
        "responsive focus replacement without an edit session must scroll to the semantic caret"
    );
    assert!(
        caret_right - phone_offset <= phone_viewport_width - 3.0 + 0.001,
        "the inherited caret should remain inside the phone viewport's trailing scroll margin"
    );
}

#[test]
fn scroll_state_discards_unmounted_scroll_nodes() {
    let active = WidgetId::explicit("active-scroll");
    let inactive = WidgetId::explicit("inactive-scroll");
    let mut scroll = ScrollStateMap::default();
    scroll.set_offset(active, 40.0);
    scroll.set_offset(inactive, 120.0);

    scroll.retain_active(&HashSet::from([active]));

    assert_eq!(scroll.get_offset(active), 40.0);
    assert_eq!(scroll.get_offset(inactive), 0.0);
}

#[test]
fn runtime_reconciles_replacement_scroll_state_before_layout() {
    let review = WidgetId::explicit("flow.review.scroll");
    let installing = WidgetId::explicit("flow.installing.scroll");
    let mut runtime = Runtime::default();

    runtime.runtime_state.scroll.set_offset(review, 640.0);
    runtime.reconcile_ir(&scroll_ir(review));
    assert_eq!(runtime.runtime_state.scroll.get_offset(review), 640.0);

    runtime.reconcile_ir(&scroll_ir(installing));

    assert_eq!(runtime.runtime_state.scroll.get_offset(review), 0.0);
    assert_eq!(runtime.runtime_state.scroll.get_offset(installing), 0.0);
}

#[test]
fn runtime_preserves_scroll_state_for_the_same_mounted_identity() {
    let scroll = WidgetId::explicit("flow.review.scroll");
    let mut runtime = Runtime::default();
    runtime.runtime_state.scroll.set_offset(scroll, 320.0);

    runtime.reconcile_ir(&scroll_ir(scroll));
    runtime.reconcile_ir(&scroll_ir(scroll));

    assert_eq!(runtime.runtime_state.scroll.get_offset(scroll), 320.0);
}

#[test]
fn explicit_screen_scope_changes_implicit_descendant_scroll_identity() {
    let review = scoped_scroll_id("flow.review");
    let installing = scoped_scroll_id("flow.installing");

    assert_ne!(review, installing);
}

fn scoped_scroll_id(scope: &str) -> WidgetId {
    let widget = Container::new(Scroll::default()).id(WidgetId::explicit(scope));
    let ir = fission_core::internal::lower_widget_to_ir(&widget);
    ir.nodes
        .iter()
        .find_map(|(id, node)| {
            matches!(node.op, Op::Layout(LayoutOp::Scroll { .. })).then_some(*id)
        })
        .expect("scoped screen should contain a scroll node")
}

fn scroll_ir(scroll: WidgetId) -> CoreIR {
    let mut ir = CoreIR::new();
    ir.add_node(
        scroll,
        Op::Layout(LayoutOp::Scroll {
            direction: FlexDirection::Column,
            show_scrollbar: false,
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 1.0,
            flex_shrink: 0.0,
        }),
        Vec::new(),
    );
    ir.set_root(scroll);
    ir
}
