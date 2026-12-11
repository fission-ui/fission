use super::super::Pipeline;
use fission_core::env::Env;
use fission_core::ui::widgets::Button;
use fission_core::{MotionPropertyId, MotionStateMap, MotionValue, ScrollStateMap};
use fission_ir::op::{Color, Fill, PaintOp};
use fission_ir::{CoreIR, LayoutOp, Op, Role, Semantics, WidgetId};
use fission_layout::{LayoutEngine, LayoutRect, LayoutSize};

fn button_ir(built_in_background: bool) -> (CoreIR, WidgetId, WidgetId) {
    let button = WidgetId::explicit("animated-button");
    let layout = WidgetId::derived(button.as_u128(), &[1]);
    let background = if built_in_background {
        Button::background_paint_node_id(button)
    } else {
        WidgetId::derived(button.as_u128(), &[2])
    };
    let mut ir = CoreIR::new();
    ir.add_node(
        background,
        Op::Paint(PaintOp::DrawRect {
            fill: Some(Fill::Solid(Color::RED)),
            stroke: None,
            corner_radius: 0.0,
            shadow: None,
            corner_radii: None,
            border_sides: None,
        }),
        Vec::new(),
    );
    ir.add_node(
        layout,
        Op::Layout(LayoutOp::Box {
            width: Some(100.0),
            height: Some(40.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
            aspect_ratio: None,
        }),
        vec![background],
    );
    ir.add_node(
        button,
        Op::Semantics(Semantics {
            role: Role::Button,
            ..Semantics::default()
        }),
        vec![layout],
    );
    ir.set_root(button);
    (ir, button, background)
}

fn cached_background_color(
    pipeline: &Pipeline,
    background: WidgetId,
) -> Option<fission_render::Color> {
    pipeline
        .paint_cache
        .get(&background)?
        .1
        .ops
        .iter()
        .find_map(|op| match op {
            fission_render::DisplayOp::DrawRect {
                fill: Some(fission_render::Fill::Solid(color)),
                ..
            } => Some(*color),
            _ => None,
        })
}

#[test]
fn button_background_color_animation_repaints_without_rebuilding_layout() {
    let (ir, button, background) = button_ir(true);
    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let scroll = ScrollStateMap::default();
    let env = Env::default();
    let viewport = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let viewport_size = LayoutSize::new(320.0, 240.0);

    pipeline.replace_ir(ir, &env);
    pipeline
        .ensure_layout(viewport, &mut layout_engine, &scroll)
        .expect("initial layout");
    pipeline
        .prepare_current(
            viewport_size,
            viewport_size,
            false,
            &scroll,
            &MotionStateMap::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("initial scene");
    assert_eq!(
        cached_background_color(&pipeline, background),
        Some(render_color(Color::RED))
    );
    let full_layouts_before = pipeline.layout_full_rebuild_count;

    let mut motion = MotionStateMap::default();
    motion.values.insert(
        (button, MotionPropertyId::BackgroundColor),
        MotionValue::Color(Color::BLUE),
    );
    let invalidation = pipeline
        .classify_animation_updates(&[(button, MotionPropertyId::BackgroundColor)], &motion);
    assert!(!invalidation.build);
    assert!(!invalidation.layout);
    assert!(invalidation.paint);
    assert!(invalidation.composite);
    assert!(pipeline.retained_scene.is_none());

    assert_eq!(
        pipeline
            .ensure_layout(viewport, &mut layout_engine, &scroll)
            .expect("layout remains valid"),
        0
    );
    pipeline
        .prepare_current(
            viewport_size,
            viewport_size,
            false,
            &scroll,
            &motion,
            &Default::default(),
            &Default::default(),
        )
        .expect("paint updated scene");

    assert_eq!(
        cached_background_color(&pipeline, background),
        Some(render_color(Color::BLUE))
    );
    assert_eq!(pipeline.layout_full_rebuild_count, full_layouts_before);
}

fn render_color(color: Color) -> fission_render::Color {
    fission_render::Color {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

#[test]
fn a_custom_button_role_does_not_make_its_background_patchable() {
    let (ir, button, background) = button_ir(false);
    let mut pipeline = Pipeline::new();
    pipeline.prev_ir = Some(ir);

    let mut motion = MotionStateMap::default();
    motion.values.insert(
        (button, MotionPropertyId::BackgroundColor),
        MotionValue::Color(Color::BLUE),
    );
    let invalidation = pipeline
        .classify_animation_updates(&[(button, MotionPropertyId::BackgroundColor)], &motion);

    assert!(invalidation.build);
    assert!(invalidation.layout);
    assert!(invalidation.paint);
    let Op::Paint(PaintOp::DrawRect {
        fill: Some(Fill::Solid(color)),
        ..
    }) = &pipeline
        .prev_ir
        .as_ref()
        .expect("IR remains available")
        .nodes[&background]
        .op
    else {
        panic!("expected a solid background paint node");
    };
    assert_eq!(*color, Color::RED);
}

#[test]
fn background_animation_without_a_color_value_keeps_the_full_rebuild_fallback() {
    let (ir, button, background) = button_ir(true);
    let mut pipeline = Pipeline::new();
    pipeline.prev_ir = Some(ir);

    let invalidation = pipeline.classify_animation_updates(
        &[(button, MotionPropertyId::BackgroundColor)],
        &MotionStateMap::default(),
    );

    assert!(invalidation.build);
    assert!(invalidation.layout);
    assert!(invalidation.paint);
    let Op::Paint(PaintOp::DrawRect {
        fill: Some(Fill::Solid(color)),
        ..
    }) = &pipeline
        .prev_ir
        .as_ref()
        .expect("IR remains available")
        .nodes[&background]
        .op
    else {
        panic!("expected a solid background paint node");
    };
    assert_eq!(*color, Color::RED);
}
