use super::*;
use crate::paragraph_cache::{
    ResolvedParagraphCache, ResolvedParagraphCacheKey, RESOLVED_PARAGRAPH_CACHE_MAX_BYTES,
    RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES,
};

#[test]
fn resolved_paragraph_cache_reuses_only_matching_node_runs_and_width() {
    let root = WidgetId::from_u128(21);
    let node_with_text = |text: &str, font_size: f32| {
        let mut input = node(
            root,
            None,
            Vec::new(),
            LayoutOp::Box {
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
            },
        );
        let mut run = text_run(text);
        run.style.font_size = font_size;
        input.rich_text = Some(vec![run]);
        vec![input]
    };

    let measurer = Arc::new(CountingParagraphMeasurer::default());
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let initial_nodes = node_with_text("text", 16.0);
    let initial = engine
        .compute_layout(&initial_nodes, root, LayoutSize::new(100.0, 300.0), &|_| {
            0.0
        })
        .expect("initial paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        initial
            .get_resolved_paragraph(root)
            .unwrap()
            .constraint_width,
        Some(100.0)
    );

    let same_content_same_width = engine
        .compute_layout_incremental(
            &initial_nodes,
            root,
            LayoutSize::new(100.0, 300.0),
            &|_| 0.0,
            &initial,
            &std::collections::HashSet::from([root]),
        )
        .expect("same paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        same_content_same_width.get_resolved_paragraph(root),
        initial.get_resolved_paragraph(root)
    );

    let narrower = engine
        .compute_layout_incremental(
            &initial_nodes,
            root,
            LayoutSize::new(20.0, 300.0),
            &|_| 0.0,
            &same_content_same_width,
            &std::collections::HashSet::from([root]),
        )
        .expect("narrower paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 2);
    let narrow_paragraph = narrower.get_resolved_paragraph(root).unwrap();
    assert_eq!(narrow_paragraph.constraint_width, Some(20.0));
    assert!(narrow_paragraph.size.height > initial.paragraphs[&root].size.height);

    let changed_nodes = node_with_text("changed", 16.0);
    let changed_content = engine
        .compute_layout_incremental(
            &changed_nodes,
            root,
            LayoutSize::new(20.0, 300.0),
            &|_| 0.0,
            &narrower,
            &std::collections::HashSet::from([root]),
        )
        .expect("changed paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 3);
    assert!(
        changed_content
            .get_resolved_paragraph(root)
            .unwrap()
            .size
            .height
            > narrow_paragraph.size.height,
        "reusing a node identity with different text must not return stale geometry"
    );

    let changed_style_nodes = node_with_text("changed", 24.0);
    let changed_style = engine
        .compute_layout_incremental(
            &changed_style_nodes,
            root,
            LayoutSize::new(20.0, 300.0),
            &|_| 0.0,
            &changed_content,
            &std::collections::HashSet::from([root]),
        )
        .expect("changed rich run layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 4);
    assert!(
        changed_style
            .get_resolved_paragraph(root)
            .unwrap()
            .size
            .height
            > changed_content
                .get_resolved_paragraph(root)
                .unwrap()
                .size
                .height,
        "a rich-run style change must invalidate cached geometry"
    );
}

#[test]
fn segmented_layout_reuses_unchanged_paragraph_geometry_after_single_line_edit() {
    let node_id = WidgetId::from_u128(23);
    let measurer = Arc::new(CountingParagraphMeasurer::default());
    let engine = LayoutEngine::new();
    let paragraph_styles = [TextParagraphStyleSpan {
        text_offset: 0,
        style: TextParagraphLayoutStyle::default(),
    }];
    let initial_runs = [text_run("first\nmiddle\nlast")];

    let initial = engine.resolve_cached_rich_paragraph(
        node_id,
        &initial_runs,
        &[],
        &paragraph_styles,
        Some(400.0),
        measurer.as_ref(),
    );
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 3);

    let changed_runs = [text_run("first\na substantially longer middle line\nlast")];
    engine
        .resolved_paragraph_cache
        .lock()
        .unwrap()
        .remove_full_node(node_id);
    let changed = engine.resolve_cached_rich_paragraph(
        node_id,
        &changed_runs,
        &[],
        &paragraph_styles,
        Some(400.0),
        measurer.as_ref(),
    );

    assert_eq!(
        measurer.resolve_calls.load(Ordering::SeqCst),
        4,
        "only the edited paragraph should be shaped again"
    );
    assert!(changed.size.width > initial.size.width);

    let uncached = measurer.resolve_rich_text_with_paragraph_styles(
        &changed_runs,
        Some(400.0),
        &[],
        &paragraph_styles,
    );
    assert_eq!(changed.as_ref(), &uncached);
}

#[test]
fn reordered_graph_reuses_unchanged_paragraphs_and_invalidates_changed_runs() {
    let root = WidgetId::from_u128(24);
    let paragraph_id = WidgetId::from_u128(25);
    let sibling_id = WidgetId::from_u128(26);
    let mut root_node = box_node(root, None, vec![paragraph_id, sibling_id]);
    root_node.width = Some(100.0);
    root_node.height = Some(100.0);
    let mut paragraph = box_node(paragraph_id, Some(root), vec![]);
    paragraph.rich_text = Some(vec![text_run("A paragraph whose geometry can be cached.")]);
    let sibling = box_node(sibling_id, Some(root), vec![]);
    let initial_nodes = vec![root_node.clone(), paragraph.clone(), sibling.clone()];

    let measurer = Arc::new(CountingParagraphMeasurer::default());
    let mut engine = LayoutEngine::new().with_measurer(measurer.clone());
    let initial = engine
        .compute_layout(&initial_nodes, root, LayoutSize::new(100.0, 100.0), &|_| {
            0.0
        })
        .expect("initial paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 1);

    let reordered_nodes = vec![root_node.clone(), sibling.clone(), paragraph.clone()];
    engine.update(&reordered_nodes);
    let reordered = engine
        .compute_layout(
            &reordered_nodes,
            root,
            LayoutSize::new(100.0, 100.0),
            &|_| 0.0,
        )
        .expect("reordered paragraph layout");
    assert_eq!(
        measurer.resolve_calls.load(Ordering::SeqCst),
        1,
        "moving unchanged text around unrelated nodes should retain its cached geometry"
    );

    paragraph.rich_text = Some(vec![text_run(
        "An edited paragraph must resolve fresh geometry after the graph is reordered.",
    )]);
    let changed_nodes = vec![root_node, paragraph, sibling];
    engine.update(&changed_nodes);
    let changed = engine
        .compute_layout(&changed_nodes, root, LayoutSize::new(100.0, 100.0), &|_| {
            0.0
        })
        .expect("changed paragraph layout");
    assert_eq!(measurer.resolve_calls.load(Ordering::SeqCst), 2);
    assert!(
        changed
            .get_resolved_paragraph(paragraph_id)
            .unwrap()
            .size
            .height
            > reordered
                .get_resolved_paragraph(paragraph_id)
                .unwrap()
                .size
                .height,
        "changed runs must not return a cached paragraph from before the reorder"
    );
    assert_eq!(
        initial.get_resolved_paragraph(paragraph_id),
        reordered.get_resolved_paragraph(paragraph_id),
        "an unchanged paragraph retains its geometry while surrounding node order changes"
    );
}

#[test]
fn resolved_paragraph_cache_obeys_entry_and_byte_limits() {
    let mut cache = ResolvedParagraphCache::default();
    let paragraph = Arc::new(ResolvedParagraphLayout::empty(Some(100.0)));

    for index in 0..=RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES {
        cache.insert(
            ResolvedParagraphCacheKey {
                node_id: WidgetId::from_u128(10_000 + index as u128),
                width_bits: Some(100.0f32.to_bits()),
                segment_hash: None,
            },
            paragraph.clone(),
        );
    }
    assert_eq!(cache.entries.len(), RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES);
    assert!(cache.estimated_bytes <= RESOLVED_PARAGRAPH_CACHE_MAX_BYTES);

    let mut oversized = ResolvedParagraphLayout::empty(Some(100.0));
    oversized.glyphs = Vec::with_capacity(
        RESOLVED_PARAGRAPH_CACHE_MAX_BYTES / std::mem::size_of::<crate::ParagraphGlyph>() + 1,
    );
    let oversized_key = ResolvedParagraphCacheKey {
        node_id: WidgetId::from_u128(99_999),
        width_bits: Some(100.0f32.to_bits()),
        segment_hash: None,
    };
    cache.insert(oversized_key, Arc::new(oversized));
    assert!(!cache.entries.contains_key(&oversized_key));
    assert!(cache.entries.len() <= RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES);
    assert!(cache.estimated_bytes <= RESOLVED_PARAGRAPH_CACHE_MAX_BYTES);
}
