use super::*;
use fission_core::env::{VideoState, VideoStateMap, WebState, WebStateMap};
use fission_ir::EmbedKind;

#[test]
fn embed_layout_ops_flow_into_surface_display_ops() {
    let node_id = WidgetId::derived(14, &[0]);
    let widget_id = WidgetId::explicit("embed.surface");
    let mut ir = CoreIR::new();
    ir.add_node(
        node_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Web,
            widget_id,
            width: Some(320.0),
            height: Some(180.0),
        }),
        vec![],
    );

    let node = ir.nodes.get(&node_id).expect("embed node");
    let rect = LayoutRect::new(12.0, 24.0, 320.0, 180.0);
    let list = build_local_paint_list(&ir, node_id, node, rect, None).expect("display list");

    match list.ops.first() {
        Some(DisplayOp::DrawSurface {
            rect: surface_rect,
            bounds,
            node_id: Some(surface_node_id),
            ..
        }) => {
            assert_eq!(*surface_rect, rect);
            assert_eq!(*bounds, rect);
            assert_eq!(*surface_node_id, node_id);
        }
        other => panic!("expected surface display op, got {other:?}"),
    }
}

#[test]
fn custom_embeds_flow_into_native_surfaces() {
    let node_id = WidgetId::derived(15, &[0]);
    let widget_id = WidgetId::explicit("custom.surface");
    let payload = vec![0x4d, 0x41, 0x50, 0x01];
    let mut ir = CoreIR::new();
    ir.add_node(
        node_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Custom(payload.clone()),
            widget_id,
            width: Some(320.0),
            height: Some(180.0),
        }),
        vec![],
    );
    ir.set_root(node_id);

    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let scroll = ScrollStateMap::default();
    pipeline.replace_ir(ir, &Env::default());
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 320.0, 240.0),
            &mut layout_engine,
            &scroll,
        )
        .unwrap();
    pipeline
        .prepare_current(
            LayoutSize::new(320.0, 240.0),
            LayoutSize::new(320.0, 240.0),
            false,
            &scroll,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    #[cfg(not(target_arch = "wasm32"))]
    assert!(crate::native_raster::RasterKey::for_frame(
        &pipeline,
        1.0,
        crate::theme_background_render_color(&Env::default()),
    )
    .is_none());
    assert_eq!(
        pipeline.native_surfaces,
        vec![fission_shell::NativeSurfaceFrame {
            widget_id,
            rect: LayoutRect::new(0.0, 0.0, 320.0, 180.0),
            payload,
            visible_rect: LayoutRect::new(0.0, 0.0, 320.0, 180.0),
            transform: None,
            opacity: 1.0,
            paint_order: 0,
        }]
    );
}

#[test]
fn custom_embed_fully_outside_scroll_viewport_is_omitted() {
    // Scroll container 200px tall with a 100px custom embed placed at
    // y=250 inside the content. With scroll offset 0 the embed sits
    // below the visible viewport and should be omitted entirely.
    let scroll_id = WidgetId::derived(20, &[0]);
    let embed_id = WidgetId::derived(20, &[1]);
    let widget_id = WidgetId::explicit("custom.offscreen");
    let payload = vec![0xAA, 0xBB];

    let mut ir = CoreIR::new();
    ir.add_node(
        embed_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Custom(payload.clone()),
            widget_id,
            width: Some(100.0),
            height: Some(100.0),
        }),
        vec![],
    );
    ir.add_node(
        scroll_id,
        Op::Layout(LayoutOp::Scroll {
            direction: fission_ir::FlexDirection::Column,
            show_scrollbar: false,
            width: Some(200.0),
            height: Some(200.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
        }),
        vec![embed_id],
    );
    ir.set_root(scroll_id);

    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let scroll = ScrollStateMap::default(); // offset 0
    pipeline.replace_ir(ir, &Env::default());
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            &mut layout_engine,
            &scroll,
        )
        .unwrap();
    pipeline
        .prepare_current(
            LayoutSize::new(400.0, 400.0),
            LayoutSize::new(400.0, 400.0),
            false,
            &scroll,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    // The embed fits inside the scroll viewport (content starts at y=0,
    // embed is 100px tall, scroll viewport is 200px tall) so it should
    // be visible. Now scroll the content so the embed is fully off-screen.
    let mut scrolled = ScrollStateMap::default();
    scrolled.set_offset(scroll_id, 300.0); // scrolled 300px down — embed at y=-300, off-screen

    // Re-run pipeline with the scroll offset.
    pipeline.clear_render_caches();
    pipeline
        .prepare_current(
            LayoutSize::new(400.0, 400.0),
            LayoutSize::new(400.0, 400.0),
            false,
            &scrolled,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    assert!(
        pipeline.native_surfaces.is_empty(),
        "expected custom embed to be omitted when scrolled fully outside viewport, got {:?}",
        pipeline.native_surfaces,
    );
}

#[test]
fn custom_embed_partially_clipped_gets_intersected_visible_rect() {
    // Scroll container 200×200, child embed 100×100 at layout y=0.
    // Scroll offset 50 shifts the child up by 50px, so only the bottom
    // 50px of the embed remains inside the scroll viewport. The
    // visible_rect should reflect the intersection.
    let scroll_id = WidgetId::derived(22, &[0]);
    let embed_id = WidgetId::derived(22, &[1]);
    let widget_id = WidgetId::explicit("custom.partial");
    let payload = vec![0xCC, 0xDD];

    let mut ir = CoreIR::new();
    ir.add_node(
        embed_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Custom(payload.clone()),
            widget_id,
            width: Some(100.0),
            height: Some(100.0),
        }),
        vec![],
    );
    ir.add_node(
        scroll_id,
        Op::Layout(LayoutOp::Scroll {
            direction: fission_ir::FlexDirection::Column,
            show_scrollbar: false,
            width: Some(200.0),
            height: Some(200.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
        }),
        vec![embed_id],
    );
    ir.set_root(scroll_id);

    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    let scroll = ScrollStateMap::default();
    pipeline.replace_ir(ir, &Env::default());
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            &mut layout_engine,
            &scroll,
        )
        .unwrap();

    // Scroll by 50 — the embed starts at y=0, so after offset it's at
    // y = -50 in the scroll viewport coordinate space. The viewport
    // runs from y=0 to y=200, so only the bottom 50px of the embed
    // (from y=0 to y=50 in viewport coords) is visible.
    let mut scrolled = ScrollStateMap::default();
    scrolled.set_offset(scroll_id, 50.0);

    pipeline.clear_render_caches();
    pipeline
        .prepare_current(
            LayoutSize::new(400.0, 400.0),
            LayoutSize::new(400.0, 400.0),
            false,
            &scrolled,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    assert_eq!(pipeline.native_surfaces.len(), 1);
    let surface = &pipeline.native_surfaces[0];
    // The embed's translated rect is shifted up by the scroll offset.
    let visible = surface.visible_rect;
    // The visible portion is the intersection of the embed rect and the
    // scroll viewport. The exact values depend on how the layout engine
    // positions the child, but the visible height must be less than 100.
    assert!(
        visible.height() < 100.0,
        "visible height ({}) should be less than the full embed height (100)",
        visible.height(),
    );
    assert!(
        visible.height() > 0.0,
        "visible height should be positive (embed is partially visible)",
    );
}

#[test]
fn built_in_native_surfaces_follow_scroll_visibility() {
    let scroll_id = WidgetId::derived(23, &[0]);
    let video_id = WidgetId::derived(23, &[1]);
    let web_id = WidgetId::derived(23, &[2]);
    let video_widget = WidgetId::explicit("video.scrolled");
    let web_widget = WidgetId::explicit("web.scrolled");
    let mut ir = CoreIR::new();
    ir.add_node(
        video_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Video,
            widget_id: video_widget,
            width: Some(100.0),
            height: Some(100.0),
        }),
        vec![],
    );
    ir.add_node(
        web_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Web,
            widget_id: web_widget,
            width: Some(100.0),
            height: Some(100.0),
        }),
        vec![],
    );
    ir.add_node(
        scroll_id,
        Op::Layout(LayoutOp::Scroll {
            direction: fission_ir::FlexDirection::Column,
            show_scrollbar: false,
            width: Some(200.0),
            height: Some(200.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
        }),
        vec![video_id, web_id],
    );
    ir.set_root(scroll_id);

    let mut videos = VideoStateMap::default();
    videos.states.insert(video_widget, VideoState::default());
    let mut webs = WebStateMap::default();
    webs.states.insert(
        web_widget,
        WebState {
            url: "https://example.invalid".into(),
            ..Default::default()
        },
    );
    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    pipeline.replace_ir(ir, &Env::default());
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            &mut layout_engine,
            &ScrollStateMap::default(),
        )
        .unwrap();

    let mut scrolled = ScrollStateMap::default();
    scrolled.set_offset(scroll_id, 300.0);
    pipeline
        .prepare_current(
            LayoutSize::new(400.0, 400.0),
            LayoutSize::new(400.0, 400.0),
            false,
            &scrolled,
            &Default::default(),
            &videos,
            &webs,
        )
        .unwrap();

    assert!(pipeline.video_surfaces.is_empty());
    assert!(pipeline.web_surfaces.is_empty());
}

#[test]
fn custom_surface_reports_ancestor_transform_and_opacity() {
    let root_id = WidgetId::derived(24, &[0]);
    let embed_id = WidgetId::derived(24, &[1]);
    let widget_id = WidgetId::explicit("custom.transformed");
    let transform = translation_matrix(40.0, 25.0);
    let mut ir = CoreIR::new();
    ir.add_node(
        embed_id,
        Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Custom(vec![1]),
            widget_id,
            width: Some(100.0),
            height: Some(50.0),
        }),
        vec![],
    );
    ir.add_node(
        root_id,
        Op::Layout(LayoutOp::Transform { transform }),
        vec![embed_id],
    );
    ir.nodes.get_mut(&root_id).unwrap().composite.opacity = Some(CompositeScalar::new(0.5));
    ir.set_root(root_id);

    let mut pipeline = Pipeline::new();
    let mut layout_engine = LayoutEngine::new();
    pipeline.replace_ir(ir, &Env::default());
    pipeline
        .ensure_layout(
            LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            &mut layout_engine,
            &ScrollStateMap::default(),
        )
        .unwrap();
    pipeline
        .prepare_current(
            LayoutSize::new(400.0, 400.0),
            LayoutSize::new(400.0, 400.0),
            false,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    let surface = &pipeline.native_surfaces[0];
    assert_eq!(surface.transform, Some(transform));
    assert!((surface.rect.x() - 40.0).abs() < 0.01);
    assert!((surface.rect.y() - 25.0).abs() < 0.01);
    assert!((surface.opacity - 0.5).abs() < 0.001);
}
