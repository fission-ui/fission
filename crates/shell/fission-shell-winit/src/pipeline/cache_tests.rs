use super::{build_layout_tree, local_paint_hash, update_layout_tree, Pipeline};
use fission_core::diff::diff_ir;
use fission_core::env::Env;
use fission_core::ScrollStateMap;
use fission_ir::op::{Color, Fill};
use fission_ir::{CoreIR, LayoutOp, Op, PaintOp, WidgetId};
use fission_layout::{LayoutEngine, LayoutRect, LayoutSize};
use std::hash::{Hash, Hasher};

fn painted_siblings_ir(
    first_color: Color,
    second_color: Option<Color>,
    first_width: f32,
) -> CoreIR {
    let root = WidgetId::derived(51, &[0]);
    let first_box = WidgetId::derived(51, &[1]);
    let first_paint = WidgetId::derived(51, &[2]);
    let second_box = WidgetId::derived(51, &[3]);
    let second_paint = WidgetId::derived(51, &[4]);
    let mut ir = CoreIR::new();

    ir.add_node(
        first_paint,
        Op::Paint(PaintOp::DrawRect {
            fill: Some(Fill::Solid(first_color)),
            stroke: None,
            corner_radius: 0.0,
            shadow: None,
            corner_radii: None,
            border_sides: None,
        }),
        vec![],
    );
    ir.add_node(
        first_box,
        Op::Layout(LayoutOp::Box {
            width: Some(first_width),
            height: Some(20.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
            aspect_ratio: None,
        }),
        vec![first_paint],
    );

    let mut children = vec![first_box];
    if let Some(color) = second_color {
        ir.add_node(
            second_paint,
            Op::Paint(PaintOp::DrawRect {
                fill: Some(Fill::Solid(color)),
                stroke: None,
                corner_radius: 0.0,
                shadow: None,
                corner_radii: None,
                border_sides: None,
            }),
            vec![],
        );
        ir.add_node(
            second_box,
            Op::Layout(LayoutOp::Box {
                width: Some(40.0),
                height: Some(20.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            }),
            vec![second_paint],
        );
        children.push(second_box);
    }

    ir.add_node(
        root,
        Op::Layout(LayoutOp::Flex {
            direction: fission_ir::FlexDirection::Column,
            wrap: fission_ir::op::FlexWrap::NoWrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            padding: [0.0; 4],
            gap: Some(0.0),
            line_gap: None,
            align_items: fission_ir::op::AlignItems::Start,
            justify_content: fission_ir::op::JustifyContent::Start,
        }),
        children,
    );
    ir.set_root(root);
    refresh_ir_hashes(&mut ir, root);
    ir
}

fn refresh_ir_hashes(ir: &mut CoreIR, node_id: WidgetId) -> u64 {
    let children = ir
        .nodes
        .get(&node_id)
        .expect("node to hash")
        .children
        .clone();
    for child in &children {
        refresh_ir_hashes(ir, *child);
    }

    let node = ir.nodes.get(&node_id).expect("node to hash");
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    node.op.hash(&mut hasher);
    node.composite.hash(&mut hasher);
    for child_id in &children {
        if let Some(child) = ir.nodes.get(child_id) {
            child.hash.hash(&mut hasher);
        }
        child_id.hash(&mut hasher);
    }
    let hash = hasher.finish();
    ir.nodes.get_mut(&node_id).expect("node to hash").hash = hash;
    hash
}

#[test]
fn flattened_layout_node_order_is_stable_across_ir_rebuilds() {
    let expected: Vec<_> = build_layout_tree(
        &painted_siblings_ir(Color::RED, Some(Color::BLUE), 40.0),
        &Env::default(),
    )
    .into_iter()
    .map(|node| node.id)
    .collect();

    for _ in 0..32 {
        let actual: Vec<_> = build_layout_tree(
            &painted_siblings_ir(Color::RED, Some(Color::BLUE), 40.0),
            &Env::default(),
        )
        .into_iter()
        .map(|node| node.id)
        .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn incremental_layout_input_updates_match_full_rebuilds() {
    let env = Env::default();
    let mut previous_ir = painted_siblings_ir(Color::RED, None, 40.0);
    let mut incremental = build_layout_tree(&previous_ir, &env);
    let inherited_paint = WidgetId::derived(51, &[2]);

    let updates = [
        painted_siblings_ir(Color::RED, None, 72.0),
        painted_siblings_ir(Color::RED, Some(Color::BLUE), 72.0),
        painted_siblings_ir(Color::RED, None, 72.0),
    ];

    for next_ir in updates {
        let diff = diff_ir(&previous_ir, &next_ir);
        let changed = update_layout_tree(
            &previous_ir,
            &next_ir,
            &mut incremental,
            &diff.dirty_layout,
            &env,
        );

        assert_eq!(
            incremental,
            build_layout_tree(&next_ir, &env),
            "incremental layout inputs must match a full rebuild"
        );

        if diff.dirty_layout.contains(&WidgetId::derived(51, &[1])) {
            assert!(
                changed.contains(&inherited_paint),
                "a changed single-child box must refresh its inherited-size child"
            );
        }

        previous_ir = next_ir;
    }
}

#[test]
fn inserting_a_second_child_removes_old_inherited_text_constraints() {
    let env = Env::default();
    let mut previous = painted_siblings_ir(Color::RED, None, 40.0);
    let box_id = WidgetId::derived(51, &[1]);
    let text_id = WidgetId::derived(51, &[2]);
    previous.nodes.get_mut(&text_id).unwrap().op = Op::Paint(PaintOp::DrawText {
        text: "Wide text".into(),
        size: 16.0,
        color: Color::BLACK,
        underline: false,
        locale: None,
        wrap: true,
        paragraph_style: None,
        caret_index: None,
        caret_color: None,
        caret_width: None,
        caret_height: None,
        caret_radius: None,
    });
    let mut next = previous.clone();
    let other = WidgetId::derived(51, &[5]);
    let op = painted_siblings_ir(Color::GREEN, None, 40.0).nodes[&text_id]
        .op
        .clone();
    next.add_node(other, op, vec![]);
    next.nodes.get_mut(&other).unwrap().parent = Some(box_id);
    next.nodes.get_mut(&box_id).unwrap().children.push(other);

    let mut incremental = build_layout_tree(&previous, &env);
    let diff = diff_ir(&previous, &next);
    let affected = update_layout_tree(&previous, &next, &mut incremental, &diff.dirty_layout, &env);
    assert!(affected.contains(&text_id));
    assert_eq!(incremental, build_layout_tree(&next, &env));
}

#[test]
fn prepared_scene_revision_tracks_pixels_not_rebuild_requests() {
    let mut pipeline = Pipeline::new();
    let mut engine = LayoutEngine::new();
    let env = Env::default();
    let viewport = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let scroll = ScrollStateMap::default();
    let mut prepare = |color, width| {
        pipeline.replace_ir(painted_siblings_ir(color, Some(Color::BLUE), width), &env);
        pipeline
            .ensure_layout(viewport, &mut engine, &scroll)
            .unwrap();
        pipeline
            .prepare_current(
                viewport.size,
                viewport.size,
                false,
                &scroll,
                &Default::default(),
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
        pipeline.scene_revision
    };

    let first = prepare(Color::RED, 40.0);
    assert_eq!(first, prepare(Color::RED, 40.0));
    let painted = prepare(Color::GREEN, 40.0);
    assert_ne!(first, painted);
    assert_eq!(painted, prepare(Color::GREEN, 40.0));
    let resized = prepare(Color::GREEN, 55.0);
    assert_ne!(painted, resized);
    assert_eq!(resized, prepare(Color::GREEN, 55.0));
}

#[test]
fn paint_only_update_patches_the_retained_layer_and_preserves_sibling_cache() {
    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let viewport = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let render_size = LayoutSize::new(320.0, 240.0);
    let scroll = ScrollStateMap::default();
    let second_box = WidgetId::derived(51, &[3]);
    let second_paint = WidgetId::derived(51, &[4]);

    pipeline.replace_ir(
        painted_siblings_ir(Color::RED, Some(Color::BLUE), 40.0),
        &Env::default(),
    );
    pipeline
        .ensure_layout(viewport, &mut layout_engine, &scroll)
        .expect("initial layout");
    pipeline
        .prepare_current(
            render_size,
            render_size,
            false,
            &scroll,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("initial scene");
    assert!(pipeline.paint_cache.contains_key(&second_paint));
    assert!(pipeline.boundary_cache.contains_key(&second_box));

    pipeline.replace_ir(
        painted_siblings_ir(Color::GREEN, Some(Color::BLUE), 40.0),
        &Env::default(),
    );
    assert!(
        pipeline.retained_scene().is_some(),
        "a paint-only change should keep the existing scene until its dirty layer is patched"
    );
    assert!(pipeline.paint_cache.contains_key(&second_paint));
    assert!(pipeline.boundary_cache.contains_key(&second_box));
    let stats = pipeline
        .prepare_current(
            render_size,
            render_size,
            false,
            &scroll,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("scene after paint update");
    assert!(
        stats.paint_hits > 0,
        "unchanged paint nodes should remain reused in the retained scene"
    );
    assert!(
        stats.paint_misses == 1,
        "only the changed paint node should be regenerated"
    );

    let colors: Vec<_> = pipeline
        .retained_scene()
        .expect("retained scene")
        .flatten()
        .ops
        .iter()
        .filter_map(|op| match op {
            fission_render::DisplayOp::DrawRect {
                fill: Some(fission_render::Fill::Solid(color)),
                ..
            } => Some(*color),
            _ => None,
        })
        .collect();
    let green = fission_render::Color {
        r: Color::GREEN.r,
        g: Color::GREEN.g,
        b: Color::GREEN.b,
        a: Color::GREEN.a,
    };
    let blue = fission_render::Color {
        r: Color::BLUE.r,
        g: Color::BLUE.g,
        b: Color::BLUE.b,
        a: Color::BLUE.a,
    };
    assert!(colors.contains(&green));
    assert!(colors.contains(&blue));

    assert!(pipeline.paint_cache.contains_key(&second_paint));
    assert!(pipeline.boundary_cache.contains_key(&second_box));

    pipeline.replace_ir(
        painted_siblings_ir(Color::GREEN, None, 40.0),
        &Env::default(),
    );
    assert!(!pipeline.paint_cache.contains_key(&second_paint));
    assert!(!pipeline.boundary_cache.contains_key(&second_box));
}

#[test]
fn retained_paint_patch_invalidates_gpu_keys_only_down_affected_paths() {
    use fission_render::{DisplayList, RenderLayer, RenderNode, RenderScene};
    use std::collections::HashMap;

    fn keyed_layer(id: WidgetId, key: u64, bounds: LayoutRect) -> RenderLayer {
        let mut layer = RenderLayer::new(bounds);
        layer.node_id = Some(id);
        layer.style.cache_key = Some(key);
        layer.style.content_cache_key = Some(key + 10);
        layer
    }

    let bounds = LayoutRect::new(0.0, 0.0, 40.0, 24.0);
    let dirty_id = WidgetId::explicit("updated-paint");
    let mut dirty = keyed_layer(dirty_id, 2, bounds);
    dirty
        .children
        .push(RenderNode::Paint(DisplayList::new(bounds)));
    let sibling = keyed_layer(WidgetId::explicit("unchanged-paint"), 3, bounds);
    let mut root = keyed_layer(WidgetId::explicit("paint-root"), 1, bounds);
    root.children = vec![RenderNode::Layer(dirty), RenderNode::Layer(sibling)];
    let mut scene = RenderScene::new(bounds);
    scene.roots.push(RenderNode::Layer(root));

    let mut updates = HashMap::from([(dirty_id, Some(DisplayList::new(bounds)))]);
    assert!(super::patch_render_scene_paints(&mut scene, &mut updates));
    let RenderNode::Layer(root) = &scene.roots[0] else {
        panic!("root changed shape")
    };
    assert_eq!(root.style.cache_key, None);
    assert_eq!(root.style.content_cache_key, None);
    let [RenderNode::Layer(dirty), RenderNode::Layer(sibling)] = root.children.as_slice() else {
        panic!("layer paths changed")
    };
    assert_eq!(dirty.style.cache_key, None);
    assert_eq!(dirty.style.content_cache_key, None);
    assert_eq!(sibling.style.cache_key, Some(3));
    assert_eq!(sibling.style.content_cache_key, Some(13));

    let mut removal = HashMap::from([(dirty_id, None)]);
    assert!(!super::patch_render_scene_paints(&mut scene, &mut removal));
}

#[test]
fn local_paint_cache_key_includes_display_list_bounds() {
    let ir = painted_siblings_ir(Color::RED, None, 40.0);
    let node = ir
        .nodes
        .get(&WidgetId::derived(51, &[2]))
        .expect("paint node");

    let original_bounds = LayoutRect::new(0.0, 0.0, 40.0, 20.0);
    let moved_bounds = LayoutRect::new(12.0, 8.0, 40.0, 20.0);
    assert_ne!(
        local_paint_hash(&ir, node, original_bounds),
        local_paint_hash(&ir, node, moved_bounds),
        "cached display lists contain absolute bounds and must not survive movement"
    );
}

#[test]
fn full_layout_invalidates_geometry_dependent_render_caches() {
    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let scroll = ScrollStateMap::default();
    let render_size = LayoutSize::new(320.0, 240.0);

    pipeline.replace_ir(
        painted_siblings_ir(Color::RED, Some(Color::BLUE), 40.0),
        &Env::default(),
    );
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 320.0, 240.0),
            &mut layout_engine,
            &scroll,
        )
        .expect("initial layout");
    pipeline
        .prepare_current(
            render_size,
            render_size,
            false,
            &scroll,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .expect("initial scene");
    assert!(!pipeline.paint_cache.is_empty());
    assert!(!pipeline.boundary_cache.is_empty());

    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 640.0, 480.0),
            &mut layout_engine,
            &scroll,
        )
        .expect("full viewport layout");
    assert!(pipeline.paint_cache.is_empty());
    assert!(pipeline.boundary_cache.is_empty());
}
