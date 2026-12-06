use super::paragraph_cache::{
    ResolvedParagraphCache, ResolvedParagraphCacheKey, RESOLVED_PARAGRAPH_CACHE_MAX_BYTES,
    RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES,
};
use super::{
    flyout_root_position, resolve_length, resolve_position_length, split_text_display_segments,
    split_text_layout_segments, LayoutEngine, LayoutGraphState, LayoutInputNode, LayoutPoint,
    LayoutRect, LayoutSize, ParagraphCaretStop, ParagraphCluster, ParagraphSelectionBox,
    ResolvedParagraphLayout, RichTextRunSlicer, TextMeasurer, DEFAULT_RICH_TEXT_HIT_TEST_FONT_SIZE,
};
use fission_ir::op::{
    BoxStyle, Color, FontStyle, GridTrack, Length, ResponsiveCondition, ResponsiveQuery, TextAlign,
    TextDirection, TextDisplayBreak, TextParagraphLayoutStyle, TextParagraphStyleSpan, TextRun,
    TextStyle,
};
use fission_ir::{GridPlacement, LayoutOp, WidgetId};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

fn box_node(
    id: WidgetId,
    parent_id: Option<WidgetId>,
    children_ids: Vec<WidgetId>,
) -> LayoutInputNode {
    LayoutInputNode {
        id,
        parent_id,
        op: LayoutOp::Box {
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
        },
        children_ids,
        debug_name: format!("node-{}", id.as_u128()),
        width: Some(40.0),
        height: Some(20.0),
        flex_grow: 0.0,
        flex_shrink: 0.0,
        rich_text: None,
        display_breaks: Vec::new(),
        paragraph_styles: Vec::new(),
    }
}

#[test]
fn layout_input_display_breaks_are_optional_in_serialized_legacy_nodes() {
    let mut node = box_node(
        WidgetId::explicit("layout-input-display-breaks"),
        None,
        vec![],
    );
    // Widget IDs are u128. serde_json::Value cannot represent their full range;
    // exercise the JSON text serializer/deserializer used for the wire format.
    let legacy_json = serde_json::to_string(&node).expect("serialize layout input node");
    assert!(!legacy_json.contains("\"display_breaks\""));

    let restored: LayoutInputNode =
        serde_json::from_str(&legacy_json).expect("deserialize node without display breaks");
    assert_eq!(restored.id, node.id);
    assert!(restored.display_breaks.is_empty());
    assert!(restored.paragraph_styles.is_empty());

    node.display_breaks = vec![TextDisplayBreak {
        text_offset: 4,
        gap_after: 12.0,
    }];
    let encoded = serde_json::to_vec(&node).expect("serialize layout display breaks");
    let restored: LayoutInputNode =
        serde_json::from_slice(&encoded).expect("deserialize layout display breaks");
    assert_eq!(restored.display_breaks, node.display_breaks);
    assert!(restored.paragraph_styles.is_empty());
}

struct RecordingMeasurer {
    last_font_size_bits: AtomicU32,
}

#[derive(Default)]
struct CountingParagraphMeasurer {
    resolve_calls: AtomicUsize,
}

struct WrappingMeasurer;
struct NewlineMeasurer;
struct GeometryMeasurer;

impl TextMeasurer for WrappingMeasurer {
    fn measure(&self, text: &str, _font_size: f32, available_width: Option<f32>) -> (f32, f32) {
        let natural_width = text.chars().count() as f32 * 10.0;
        match available_width.filter(|width| *width > 0.0 && natural_width > *width) {
            Some(width) => (width, (natural_width / width).ceil() * 20.0),
            None => (natural_width, 20.0),
        }
    }
}

impl TextMeasurer for CountingParagraphMeasurer {
    fn measure(&self, _text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn resolve_rich_text(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        self.resolve_calls.fetch_add(1, Ordering::SeqCst);
        let natural_width = runs
            .iter()
            .map(|run| run.text.chars().count() as f32 * run.style.font_size * 0.5)
            .sum::<f32>();
        let wrapping_width = available_width.filter(|width| *width > 0.0 && natural_width > *width);
        let width = wrapping_width.unwrap_or(natural_width);
        let line_count = wrapping_width
            .map(|width| (natural_width / width).ceil())
            .unwrap_or(1.0);
        let font_size = runs.first().map(|run| run.style.font_size).unwrap_or(16.0);
        let mut paragraph = ResolvedParagraphLayout::empty(available_width);
        paragraph.size = LayoutSize::new(width, line_count * font_size * 1.25);
        paragraph
    }
}

impl TextMeasurer for NewlineMeasurer {
    fn measure(&self, text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (text.len() as f32, text.split('\n').count() as f32)
    }

    fn resolve_rich_text(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        let text = runs.iter().map(|run| run.text.as_str()).collect::<String>();
        let line_count = text.split('\n').count();
        let mut paragraph = ResolvedParagraphLayout::empty(available_width);
        paragraph.size = LayoutSize::new(text.len() as f32, line_count as f32);
        paragraph.caret_stops = vec![
            ParagraphCaretStop {
                index: 0,
                upstream: false,
                position: LayoutPoint::new(0.0, 0.0),
                height: 1.0,
            },
            ParagraphCaretStop {
                index: text.len(),
                upstream: true,
                position: LayoutPoint::new(text.len() as f32, (line_count - 1) as f32),
                height: 1.0,
            },
        ];
        paragraph
    }
}

impl TextMeasurer for GeometryMeasurer {
    fn measure(&self, text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (text.chars().count() as f32 * 10.0, 20.0)
    }

    fn resolve_rich_text(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        let text = runs.iter().map(|run| run.text.as_str()).collect::<String>();
        let Some(width) = available_width.filter(|width| *width > 0.0) else {
            return single_line_geometry(&text, available_width);
        };
        let max_chars = ((width / 10.0).floor() as usize).max(1);
        let mut result = ResolvedParagraphLayout::empty(available_width);
        let mut line_start = 0usize;
        let mut line_index = 0usize;
        let mut column = 0usize;
        for (byte_offset, _) in text.char_indices() {
            if column == max_chars {
                push_geometry_line(&mut result, &text, line_start, byte_offset, line_index);
                line_start = byte_offset;
                line_index += 1;
                column = 0;
            }
            column += 1;
        }
        if line_start < text.len() || text.is_empty() {
            push_geometry_line(&mut result, &text, line_start, text.len(), line_index);
        }
        result.size = LayoutSize::new(
            result
                .lines
                .iter()
                .map(|line| line.width)
                .fold(0.0, f32::max),
            result.lines.len() as f32 * 20.0,
        );
        result
    }
}

fn single_line_geometry(text: &str, available_width: Option<f32>) -> ResolvedParagraphLayout {
    let mut result = ResolvedParagraphLayout::empty(available_width);
    push_geometry_line(&mut result, text, 0, text.len(), 0);
    result.size = LayoutSize::new(text.chars().count() as f32 * 10.0, 20.0);
    result
}

fn push_geometry_line(
    result: &mut ResolvedParagraphLayout,
    text: &str,
    start: usize,
    end: usize,
    line_index: usize,
) {
    let baseline = line_index as f32 * 20.0 + 16.0;
    let top = line_index as f32 * 20.0;
    if line_index > 0 {
        // At a soft wrap the upstream stop stays on the preceding line, while
        // the downstream stop belongs to this line, as in real shaped text.
        result
            .caret_stops
            .retain(|stop| stop.index != start || stop.upstream);
    }
    let mut x = 0.0;
    result.lines.push(super::LineMetric {
        start_index: start,
        end_index: end,
        baseline,
        height: 20.0,
        width: text[start..end].chars().count() as f32 * 10.0,
    });
    result.caret_stops.push(ParagraphCaretStop {
        index: start,
        upstream: false,
        position: LayoutPoint::new(x, top),
        height: 20.0,
    });
    for (offset, character) in text[start..end].char_indices() {
        let cluster_start = start + offset;
        let cluster_end = cluster_start + character.len_utf8();
        let rect = LayoutRect::new(x, line_index as f32 * 20.0, 10.0, 20.0);
        result.clusters.push(ParagraphCluster {
            start_index: cluster_start,
            end_index: cluster_end,
            line_index,
            rect,
            is_rtl: false,
        });
        result.selection_boxes.push(ParagraphSelectionBox {
            start_index: cluster_start,
            end_index: cluster_end,
            line_index,
            rect,
        });
        x += 10.0;
        result.caret_stops.push(ParagraphCaretStop {
            index: cluster_end,
            upstream: true,
            position: LayoutPoint::new(x, top),
            height: 20.0,
        });
        result.caret_stops.push(ParagraphCaretStop {
            index: cluster_end,
            upstream: false,
            position: LayoutPoint::new(x, top),
            height: 20.0,
        });
    }
}

fn node(
    id: WidgetId,
    parent_id: Option<WidgetId>,
    children_ids: Vec<WidgetId>,
    op: LayoutOp,
) -> LayoutInputNode {
    let (width, height, flex_grow, flex_shrink) = match &op {
        LayoutOp::Box {
            width,
            height,
            flex_grow,
            flex_shrink,
            ..
        } => (*width, *height, *flex_grow, *flex_shrink),
        LayoutOp::StyledBox {
            flex_grow,
            flex_shrink,
            ..
        } => (None, None, *flex_grow, *flex_shrink),
        _ => (None, None, 0.0, 1.0),
    };
    LayoutInputNode {
        id,
        parent_id,
        op,
        children_ids,
        debug_name: format!("node-{}", id.as_u128()),
        width,
        height,
        flex_grow,
        flex_shrink,
        rich_text: None,
        display_breaks: Vec::new(),
        paragraph_styles: Vec::new(),
    }
}

fn text_run(text: &str) -> TextRun {
    TextRun {
        text: text.to_owned(),
        style: TextStyle {
            font_size: 16.0,
            color: Color::BLACK,
            underline: false,
            font_family: None,
            locale: None,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: None,
            letter_spacing: 0.0,
            background_color: None,
            typography: Default::default(),
        },
    }
}

fn reference_slice_text_runs(
    runs: &[TextRun],
    range: std::ops::Range<usize>,
    include_end: bool,
) -> Vec<TextRun> {
    let mut offset = 0usize;
    let mut sliced = Vec::new();
    for run in runs {
        if run.text.is_empty()
            && offset >= range.start
            && (offset < range.end || (include_end && offset == range.end))
        {
            sliced.push(run.clone());
        }
        let run_end = offset + run.text.len();
        let start = offset.max(range.start);
        let end = run_end.min(range.end);
        if start < end {
            sliced.push(TextRun {
                text: run.text[start - offset..end - offset].to_owned(),
                style: run.style.clone(),
            });
        }
        offset = run_end;
    }
    sliced
}

#[test]
fn rich_text_run_slicer_matches_full_scan_at_paragraph_boundaries() {
    let mut empty_at_start = text_run("");
    empty_at_start.style.color = Color::RED;
    let mut empty_at_two = text_run("");
    empty_at_two.style.color = Color::GREEN;
    let mut empty_at_four = text_run("");
    empty_at_four.style.color = Color::BLUE;
    let mut empty_at_end = text_run("");
    empty_at_end.style.color = Color::BLACK;
    let runs = vec![
        empty_at_start,
        text_run("ab"),
        empty_at_two,
        text_run("c\n"),
        empty_at_four,
        text_run("def"),
        empty_at_end,
    ];
    let segments = [
        (0..0, true),
        (0..2, true),
        (2..4, false),
        (4..7, true),
        (7..7, true),
    ];
    let mut slicer = RichTextRunSlicer::new(&runs);

    for (range, include_end) in segments {
        assert_eq!(
            slicer.slice(range.clone(), include_end),
            reference_slice_text_runs(&runs, range.clone(), include_end),
            "slicing differs for paragraph range {range:?}"
        );
    }
}

#[test]
fn display_breaks_keep_logical_utf8_offsets_and_expose_gap_geometry() {
    let text = "aé👩‍👩‍👧‍👦z";
    let display_breaks = [TextDisplayBreak {
        text_offset: "aé".len(),
        gap_after: 18.0,
    }];
    let segments = split_text_display_segments(text, &display_breaks);

    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].grapheme_range, 0..2);
    assert_eq!(segments[0].byte_range, 0.."aé".len());
    assert_eq!(segments[1].grapheme_range, 2..4);
    assert_eq!(segments[1].byte_range, "aé".len()..text.len());

    let paragraph = CountingParagraphMeasurer::default().resolve_rich_text_with_display_breaks(
        &[text_run(text)],
        None,
        &display_breaks,
    );
    assert_eq!(paragraph.size.height, 58.0);
    assert_eq!(paragraph.display_breaks.len(), 1);
    assert_eq!(paragraph.display_breaks[0].text_offset, "aé".len());
    assert_eq!(
        paragraph.display_breaks[0].gap_rect,
        LayoutRect::new(0.0, 20.0, paragraph.size.width, 18.0)
    );

    let inside_emoji_grapheme = [TextDisplayBreak {
        text_offset: "aé👩".len(),
        gap_after: 18.0,
    }];
    assert_eq!(
        split_text_display_segments(text, &inside_emoji_grapheme).len(),
        1
    );
}

#[test]
fn uniform_paragraph_fast_path_matches_general_segmentation() {
    let style = TextParagraphLayoutStyle {
        indent: f32::NAN,
        text_align: TextAlign::Center,
        text_direction: TextDirection::Rtl,
    };
    let span = TextParagraphStyleSpan {
        text_offset: 0,
        style,
    };

    for text in [
        "",
        "plain source",
        "first\nsecond",
        "first\n",
        "\n\n",
        "first\r\nsecond\r\n",
        "aé👩‍👩‍👧‍👦\ne\u{301}\n",
        "\r\n",
    ] {
        let fast = split_text_layout_segments(text, &[], &[span]);
        let general = split_text_layout_segments(text, &[], &[span, span]);
        assert_eq!(fast, general, "segmentation differs for {text:?}");
    }
}

#[test]
fn display_break_after_block_newline_does_not_add_a_trailing_blank_line() {
    let text = "one\ntwo";
    let page_break = "one\n".len();
    let paragraph = NewlineMeasurer.resolve_rich_text_with_display_breaks(
        &[text_run("one\n"), text_run("two")],
        None,
        &[TextDisplayBreak {
            text_offset: page_break,
            gap_after: 18.0,
        }],
    );

    assert_eq!(paragraph.size.height, 20.0);
    assert_eq!(paragraph.display_breaks[0].gap_rect.y(), 1.0);
    assert_eq!(paragraph.display_breaks[0].gap_rect.bottom(), 19.0);
    assert_eq!(
        paragraph.caret(page_break, true).unwrap().position.y,
        0.0,
        "the upstream affinity stays at the end of the previous block"
    );
    assert_eq!(
        paragraph.caret(page_break, false).unwrap().position.y,
        19.0,
        "the downstream affinity starts after the page gap"
    );

    let segment = split_text_display_segments(
        text,
        &[TextDisplayBreak {
            text_offset: page_break,
            gap_after: 18.0,
        }],
    )
    .remove(0);
    assert_eq!(segment.byte_range, 0..page_break);
    assert_eq!(segment.shape_byte_range, 0..page_break - 1);

    let crlf_text = "one\r\ntwo";
    let crlf_break = "one\r\n".len();
    let crlf_segment = split_text_display_segments(
        crlf_text,
        &[TextDisplayBreak {
            text_offset: crlf_break,
            gap_after: 18.0,
        }],
    )
    .remove(0);
    assert_eq!(crlf_segment.byte_range, 0..crlf_break);
    assert_eq!(crlf_segment.shape_byte_range, 0.."one".len());
}

#[test]
fn indented_mixed_paragraphs_share_wrapping_caret_selection_and_hit_geometry() {
    let text = "abcde\nfghij";
    let second_paragraph = "abcde\n".len();
    let paragraph_styles = [
        TextParagraphStyleSpan {
            text_offset: 0,
            style: TextParagraphLayoutStyle {
                indent: 0.0,
                text_align: TextAlign::Start,
                text_direction: TextDirection::Ltr,
            },
        },
        TextParagraphStyleSpan {
            text_offset: second_paragraph,
            style: TextParagraphLayoutStyle {
                indent: 20.0,
                text_align: TextAlign::Center,
                text_direction: TextDirection::Ltr,
            },
        },
    ];

    let paragraph = GeometryMeasurer.resolve_rich_text_with_paragraph_styles(
        &[text_run(text)],
        Some(50.0),
        &[],
        &paragraph_styles,
    );

    assert_eq!(
        paragraph.lines.len(),
        3,
        "the indented paragraph wraps at its reduced width"
    );
    assert_eq!(paragraph.lines[1].start_index, second_paragraph);
    assert_eq!(paragraph.lines[1].width, 30.0);
    assert_eq!(paragraph.lines[2].start_index, second_paragraph + 3);
    assert_eq!(paragraph.lines[2].width, 20.0);
    assert_eq!(
        paragraph.caret(second_paragraph, false).unwrap().position.x,
        20.0
    );
    assert_eq!(
        paragraph
            .caret(second_paragraph + 3, false)
            .unwrap()
            .position
            .x,
        25.0,
        "the shorter wrapped line is centred inside its indented measure"
    );
    assert_eq!(
        paragraph
            .caret(second_paragraph + 3, false)
            .unwrap()
            .position
            .y,
        40.0,
        "caret geometry uses its top edge, as the real text measurer does"
    );
    assert_eq!(
        paragraph.selection_rects(second_paragraph, second_paragraph + 1)[0].x(),
        20.0
    );
    assert_eq!(
        paragraph.hit_test(LayoutPoint::new(22.0, 30.0)),
        second_paragraph,
        "hit testing follows the visible indented glyph"
    );
}

impl RecordingMeasurer {
    fn new() -> Self {
        Self {
            last_font_size_bits: AtomicU32::new(f32::NAN.to_bits()),
        }
    }

    fn last_font_size(&self) -> f32 {
        f32::from_bits(self.last_font_size_bits.load(Ordering::SeqCst))
    }
}

impl TextMeasurer for RecordingMeasurer {
    fn measure(&self, _text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn hit_test(
        &self,
        _text: &str,
        font_size: f32,
        _available_width: Option<f32>,
        _x: f32,
        _y: f32,
    ) -> usize {
        self.last_font_size_bits
            .store(font_size.to_bits(), Ordering::SeqCst);
        0
    }
}

#[test]
fn matches_input_nodes_rejects_reordered_flattened_inputs() {
    let root = WidgetId::from_u128(1);
    let first = WidgetId::from_u128(2);
    let second = WidgetId::from_u128(3);
    let canonical = vec![
        box_node(root, None, vec![first, second]),
        box_node(first, Some(root), vec![]),
        box_node(second, Some(root), vec![]),
    ];
    let reordered = vec![
        box_node(root, None, vec![first, second]),
        box_node(second, Some(root), vec![]),
        box_node(first, Some(root), vec![]),
    ];

    let state = LayoutGraphState::from_input_nodes(&canonical, 1);
    assert!(!state.matches_input_nodes(&reordered));
}

#[test]
fn matches_input_nodes_detects_changed_rich_text_without_formatting_nodes() {
    let root = WidgetId::from_u128(20);
    let mut original = box_node(root, None, vec![]);
    original.rich_text = Some(vec![text_run(
        "A long paragraph that is retained by layout.",
    )]);
    let state = LayoutGraphState::from_input_nodes(&[original.clone()], 1);

    assert!(state.matches_input_nodes(&[original.clone()]));

    let mut changed = original;
    changed.rich_text = Some(vec![text_run("A long paragraph with edited content.")]);
    assert!(!state.matches_input_nodes(&[changed]));
}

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
        RESOLVED_PARAGRAPH_CACHE_MAX_BYTES / std::mem::size_of::<super::ParagraphGlyph>() + 1,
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

#[test]
fn updating_a_valid_graph_rejects_duplicate_node_ids() {
    let root = WidgetId::from_u128(20);
    let child = WidgetId::from_u128(21);
    let valid = vec![
        box_node(root, None, vec![child]),
        box_node(child, Some(root), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    engine
        .compute_layout(&valid, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
        .expect("initial valid graph");
    let mut duplicate = valid;
    duplicate.push(box_node(child, Some(root), vec![]));
    engine.update(&duplicate);
    let error = engine
        .compute_layout(&duplicate, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
        .expect_err("duplicate IDs must remain invalid after updating the graph");
    assert!(error.to_string().contains("duplicate"), "{error}");
}

#[test]
fn update_refreshes_node_order_for_reordered_flattened_inputs() {
    let root = WidgetId::from_u128(10);
    let first = WidgetId::from_u128(11);
    let second = WidgetId::from_u128(12);
    let canonical = vec![
        box_node(root, None, vec![first, second]),
        box_node(first, Some(root), vec![]),
        box_node(second, Some(root), vec![]),
    ];
    let reordered = vec![
        box_node(root, None, vec![first, second]),
        box_node(second, Some(root), vec![]),
        box_node(first, Some(root), vec![]),
    ];

    let mut engine = LayoutEngine::new();
    engine.update(&canonical);
    engine.update(&reordered);

    let ordered = engine
        .graph_state
        .ordered_nodes()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    assert_eq!(ordered, vec![root, second, first]);
}

#[test]
fn rich_text_hit_test_uses_body_font_size_when_runs_are_empty() {
    let measurer = RecordingMeasurer::new();

    measurer.hit_test_rich(&[], None, 4.0, 2.0);

    assert_eq!(
        measurer.last_font_size(),
        DEFAULT_RICH_TEXT_HIT_TEST_FONT_SIZE
    );
}

#[test]
fn rich_text_hit_test_uses_first_run_font_size_when_present() {
    let measurer = RecordingMeasurer::new();
    let runs = vec![TextRun {
        text: "Hello".to_string(),
        style: TextStyle {
            font_size: 18.0,
            color: Color::BLACK,
            underline: false,
            font_family: None,
            locale: None,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: None,
            letter_spacing: 0.0,
            background_color: None,
            typography: Default::default(),
        },
    }];

    measurer.hit_test_rich(&runs, None, 4.0, 2.0);

    assert_eq!(measurer.last_font_size(), 18.0);
}

#[test]
fn typed_lengths_resolve_calc_clamp_and_viewport_units() {
    let viewport = LayoutSize::new(1200.0, 800.0);
    let calculated = Length::percent(50.0) - Length::points(24.0);
    let clamped = Length::clamp(Length::points(100.0), calculated, Length::vw(40.0));

    assert_eq!(resolve_length(&clamped, 600.0, viewport), Some(276.0));
    assert_eq!(
        resolve_length(&Length::vh(25.0), 0.0, viewport),
        Some(200.0)
    );
    assert_eq!(
        Length::points(10.0).resolve(0.0, viewport.width, viewport.height),
        Some(10.0)
    );
    assert_eq!(
        (Length::points(10.0) - Length::points(24.0)).resolve(0.0, viewport.width, viewport.height),
        Some(-14.0),
        "signed expressions remain available to typed positioning"
    );
    assert_eq!(
        resolve_position_length(&Length::points(-128.0), 600.0, viewport),
        Some(-128.0),
        "position offsets preserve signed values"
    );
    assert_eq!(
        Length::min(vec![Length::points(10.0), Length::MaxContent]).resolve(
            100.0,
            viewport.width,
            viewport.height
        ),
        None,
        "intrinsic expressions must be measured rather than partially resolved"
    );
}

#[test]
fn responsive_container_query_selects_from_parent_constraints() {
    let root = WidgetId::from_u128(100);
    let responsive = WidgetId::from_u128(101);
    let compact = WidgetId::from_u128(102);
    let wide = WidgetId::from_u128(103);
    let nodes = vec![
        node(
            root,
            None,
            vec![responsive],
            LayoutOp::Box {
                width: Some(240.0),
                height: Some(100.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            },
        ),
        node(
            responsive,
            Some(root),
            vec![compact, wide],
            LayoutOp::Responsive {
                query: ResponsiveQuery::Container,
                cases: vec![ResponsiveCondition {
                    min_width: None,
                    max_width: Some(300.0),
                }],
            },
        ),
        box_node(compact, Some(responsive), vec![]),
        box_node(wide, Some(responsive), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(800.0, 600.0), &|_| 0.0)
        .expect("responsive layout");

    assert!(snapshot.nodes.contains_key(&compact));
    assert!(!snapshot.nodes.contains_key(&wide));
}

#[test]
fn responsive_cases_use_first_match_precedence() {
    let root = WidgetId::from_u128(110);
    let responsive = WidgetId::from_u128(111);
    let first_match = WidgetId::from_u128(112);
    let later_match = WidgetId::from_u128(113);
    let fallback = WidgetId::from_u128(114);
    let nodes = vec![
        node(
            root,
            None,
            vec![responsive],
            LayoutOp::Box {
                width: Some(500.0),
                height: Some(100.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            },
        ),
        node(
            responsive,
            Some(root),
            vec![first_match, later_match, fallback],
            LayoutOp::Responsive {
                query: ResponsiveQuery::Viewport,
                cases: vec![
                    ResponsiveCondition {
                        min_width: None,
                        max_width: Some(900.0),
                    },
                    ResponsiveCondition {
                        min_width: None,
                        max_width: Some(600.0),
                    },
                ],
            },
        ),
        box_node(first_match, Some(responsive), vec![]),
        box_node(later_match, Some(responsive), vec![]),
        box_node(fallback, Some(responsive), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(500.0, 600.0), &|_| 0.0)
        .expect("responsive layout");

    assert!(snapshot.nodes.contains_key(&first_match));
    assert!(!snapshot.nodes.contains_key(&later_match));
    assert!(!snapshot.nodes.contains_key(&fallback));
}

#[test]
fn grid_repeat_and_spans_are_applied_by_the_layout_engine() {
    let root = WidgetId::from_u128(200);
    let first = WidgetId::from_u128(201);
    let second = WidgetId::from_u128(202);
    let nodes = vec![
        node(
            root,
            None,
            vec![first, second],
            LayoutOp::Grid {
                columns: vec![GridTrack::repeat(2, vec![GridTrack::Points(50.0)])],
                rows: vec![GridTrack::Points(20.0)],
                column_gap: Some(10.0),
                row_gap: None,
                padding: [0.0; 4],
            },
        ),
        box_node(first, Some(root), vec![]),
        box_node(second, Some(root), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(110.0, 20.0), &|_| 0.0)
        .expect("grid layout");

    assert_eq!(snapshot.nodes[&first].rect.x(), 0.0);
    assert_eq!(snapshot.nodes[&second].rect.x(), 60.0);
}

#[test]
fn auto_grid_items_advance_past_occupied_spans() {
    let root = WidgetId::from_u128(250);
    let first = WidgetId::from_u128(251);
    let first_child = WidgetId::from_u128(252);
    let second = WidgetId::from_u128(253);
    let second_child = WidgetId::from_u128(254);
    let nodes = vec![
        node(
            root,
            None,
            vec![first, second],
            LayoutOp::Grid {
                columns: vec![GridTrack::Points(50.0), GridTrack::Points(50.0)],
                rows: vec![],
                column_gap: None,
                row_gap: None,
                padding: [0.0; 4],
            },
        ),
        node(
            first,
            Some(root),
            vec![first_child],
            LayoutOp::GridItem {
                row_start: GridPlacement::Auto,
                row_end: GridPlacement::Auto,
                col_start: GridPlacement::Auto,
                col_end: GridPlacement::Span(2),
            },
        ),
        box_node(first_child, Some(first), vec![]),
        node(
            second,
            Some(root),
            vec![second_child],
            LayoutOp::GridItem {
                row_start: GridPlacement::Auto,
                row_end: GridPlacement::Auto,
                col_start: GridPlacement::Auto,
                col_end: GridPlacement::Auto,
            },
        ),
        box_node(second_child, Some(second), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
        .expect("auto grid layout");

    assert_eq!(snapshot.nodes[&first].rect.x(), 0.0);
    assert_eq!(snapshot.nodes[&first].rect.width(), 100.0);
    assert_eq!(snapshot.nodes[&second].rect.x(), 0.0);
    assert_eq!(snapshot.nodes[&second].rect.y(), 20.0);
}

#[test]
fn fixed_text_box_retains_natural_size_for_overflow_inspection() {
    let root = WidgetId::from_u128(300);
    let mut text = node(
        root,
        None,
        vec![],
        LayoutOp::StyledBox {
            style: BoxStyle {
                width: Some(Length::Points(40.0)),
                height: Some(Length::Points(10.0)),
                ..Default::default()
            },
            flex_grow: 0.0,
            flex_shrink: 1.0,
        },
    );
    text.rich_text = Some(vec![text_run("overflowing text")]);
    let nodes = vec![text];
    let mut engine = LayoutEngine::new().with_measurer(Arc::new(WrappingMeasurer));
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
        .expect("text layout");
    let inspection = engine
        .inspect_node(&snapshot, root)
        .expect("layout inspection");

    assert_eq!(inspection.laid_out.width(), 40.0);
    assert_eq!(inspection.laid_out.height(), 10.0);
    assert!(inspection.measured.height() > inspection.laid_out.height());
    assert!(inspection.overflow_y);
    assert_eq!(
        inspection.constrained, inspection.laid_out,
        "fixed constraints should match final bounds"
    );
}

#[test]
fn max_content_box_propagates_unwrapped_text_width() {
    let root = WidgetId::from_u128(400);
    let text_id = WidgetId::from_u128(401);
    let mut text = node(
        text_id,
        Some(root),
        vec![],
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
    text.rich_text = Some(vec![text_run("hello world")]);
    let nodes = vec![
        node(
            root,
            None,
            vec![text_id],
            LayoutOp::StyledBox {
                style: BoxStyle {
                    width: Some(Length::MaxContent),
                    ..Default::default()
                },
                flex_grow: 0.0,
                flex_shrink: 1.0,
            },
        ),
        text,
    ];
    let mut engine = LayoutEngine::new().with_measurer(Arc::new(WrappingMeasurer));
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(300.0, 100.0), &|_| 0.0)
        .expect("max-content layout");

    assert_eq!(snapshot.nodes[&root].rect.width(), 110.0);
    assert_eq!(snapshot.nodes[&text_id].rect.width(), 110.0);
}

#[test]
fn intrinsic_lengths_participate_in_clamp_expressions() {
    let root = WidgetId::from_u128(450);
    let mut text = node(
        root,
        None,
        vec![],
        LayoutOp::StyledBox {
            style: BoxStyle {
                width: Some(Length::clamp(
                    Length::points(50.0),
                    Length::MaxContent,
                    Length::points(80.0),
                )),
                ..Default::default()
            },
            flex_grow: 0.0,
            flex_shrink: 1.0,
        },
    );
    text.rich_text = Some(vec![text_run("hello world")]);
    let mut engine = LayoutEngine::new().with_measurer(Arc::new(WrappingMeasurer));
    let snapshot = engine
        .compute_layout(&[text], root, LayoutSize::new(300.0, 100.0), &|_| 0.0)
        .expect("intrinsic clamp layout");

    assert_eq!(snapshot.nodes[&root].rect.width(), 80.0);
    assert_eq!(snapshot.nodes[&root].rect.height(), 40.0);
}

#[test]
fn margin_wrapper_keeps_percentage_width_relative_to_the_containing_box() {
    let outer = WidgetId::from_u128(455);
    let inner = WidgetId::from_u128(456);
    let nodes = vec![
        node(
            outer,
            None,
            vec![inner],
            LayoutOp::StyledBox {
                style: BoxStyle {
                    width: Some(
                        Length::percent(50.0) + Length::points(12.0) + Length::points(12.0),
                    ),
                    padding: Some(Length::all(Length::points(12.0))),
                    alignment: fission_ir::op::BoxAlignment::Stretch,
                    ..Default::default()
                },
                flex_grow: 0.0,
                flex_shrink: 1.0,
            },
        ),
        node(
            inner,
            Some(outer),
            vec![],
            LayoutOp::StyledBox {
                style: BoxStyle {
                    width: Some(Length::percent(100.0)),
                    height: Some(Length::points(20.0)),
                    ..Default::default()
                },
                flex_grow: 0.0,
                flex_shrink: 1.0,
            },
        ),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, outer, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("margin layout");

    assert_eq!(snapshot.nodes[&outer].rect.width(), 124.0);
    assert_eq!(snapshot.nodes[&inner].rect.width(), 100.0);
    assert_eq!(snapshot.nodes[&inner].rect.x(), 12.0);
}

#[test]
fn fit_content_height_preserves_wrapped_text_height() {
    let root = WidgetId::from_u128(460);
    let mut text = node(
        root,
        None,
        vec![],
        LayoutOp::StyledBox {
            style: BoxStyle {
                width: Some(Length::points(40.0)),
                height: Some(Length::fit_content(None)),
                ..Default::default()
            },
            flex_grow: 0.0,
            flex_shrink: 1.0,
        },
    );
    text.rich_text = Some(vec![text_run("abcdefgh")]);
    let mut engine = LayoutEngine::new().with_measurer(Arc::new(WrappingMeasurer));
    let snapshot = engine
        .compute_layout(&[text], root, LayoutSize::new(300.0, 100.0), &|_| 0.0)
        .expect("fit-content height layout");

    assert_eq!(snapshot.nodes[&root].rect.width(), 40.0);
    assert_eq!(snapshot.nodes[&root].rect.height(), 40.0);
}

#[test]
fn typed_position_offsets_resolve_against_the_parent_box() {
    let root = WidgetId::from_u128(500);
    let positioned = WidgetId::from_u128(501);
    let child = WidgetId::from_u128(502);
    let nodes = vec![
        node(root, None, vec![positioned], LayoutOp::ZStack),
        node(
            positioned,
            Some(root),
            vec![child],
            LayoutOp::PositionedLengths {
                left: Some(Length::Percent(25.0)),
                top: Some(Length::Percent(10.0)),
                right: None,
                bottom: None,
                width: Some(Length::Points(50.0)),
                height: Some(Length::Points(20.0)),
            },
        ),
        node(
            child,
            Some(positioned),
            vec![],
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
        ),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("typed positioned layout");

    assert_eq!(snapshot.nodes[&child].rect.x(), 50.0);
    assert_eq!(snapshot.nodes[&child].rect.y(), 10.0);
    assert_eq!(snapshot.nodes[&child].rect.width(), 50.0);
    assert_eq!(snapshot.nodes[&child].rect.height(), 20.0);
}

#[test]
fn anchored_position_uses_the_childs_intrinsic_size() {
    let root = WidgetId::from_u128(510);
    let positioned = WidgetId::from_u128(511);
    let child = WidgetId::from_u128(512);
    let nodes = vec![
        node(root, None, vec![positioned], LayoutOp::ZStack),
        node(
            positioned,
            Some(root),
            vec![child],
            LayoutOp::AnchoredPositioned {
                x: 100.0,
                y: 50.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
            },
        ),
        node(
            child,
            Some(positioned),
            vec![],
            LayoutOp::Box {
                width: Some(40.0),
                height: Some(20.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            },
        ),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("anchored positioned layout");

    assert_eq!(
        snapshot.nodes[&child].rect,
        LayoutRect::new(80.0, 40.0, 40.0, 20.0)
    );
}

#[test]
fn a_centred_styled_box_places_a_smaller_child_in_the_middle() {
    // A fixed 36px cell centring a 20px line of text, like a pagination ellipsis. The
    // child keeps its own height and sits 8px down; given the cell's height it would
    // fill the cell and its text would sit at the top.
    let root = WidgetId::from_u128(910);
    let cell = WidgetId::from_u128(911);
    let child = WidgetId::from_u128(912);
    let nodes = vec![
        node(
            root,
            None,
            vec![cell],
            LayoutOp::Flex {
                direction: fission_ir::FlexDirection::Row,
                wrap: fission_ir::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Start,
                justify_content: fission_ir::op::JustifyContent::Start,
            },
        ),
        node(
            cell,
            Some(root),
            vec![child],
            LayoutOp::StyledBox {
                style: BoxStyle {
                    width: Some(Length::Points(36.0)),
                    height: Some(Length::Points(36.0)),
                    alignment: fission_ir::op::BoxAlignment::Center,
                    ..BoxStyle::default()
                },
                flex_grow: 0.0,
                flex_shrink: 0.0,
            },
        ),
        node(
            child,
            Some(cell),
            vec![],
            LayoutOp::Box {
                width: Some(12.0),
                height: Some(20.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            },
        ),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(400.0, 200.0), &|_| 0.0)
        .expect("centred cell layout");

    assert_eq!(
        snapshot.nodes[&child].rect,
        LayoutRect::new(12.0, 8.0, 12.0, 20.0),
        "the child keeps its height and is centred in the cell"
    );
}

#[test]
fn a_box_in_a_flex_line_centres_content_within_its_own_minimum_height() {
    // A button-shaped box: 48px minimum height, horizontal padding, and a column that
    // centres a 20px label. In a row that does not stretch it, the box keeps its own
    // height and the label sits in the middle rather than at the top.
    let row = WidgetId::from_u128(900);
    let control = WidgetId::from_u128(901);
    let column = WidgetId::from_u128(902);
    let label = WidgetId::from_u128(903);
    let nodes = vec![
        node(
            row,
            None,
            vec![control],
            LayoutOp::Flex {
                direction: fission_ir::FlexDirection::Row,
                wrap: fission_ir::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Start,
                justify_content: fission_ir::op::JustifyContent::Start,
            },
        ),
        node(
            control,
            Some(row),
            vec![column],
            LayoutOp::Box {
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: Some(48.0),
                max_height: None,
                padding: [16.0, 16.0, 0.0, 0.0],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            },
        ),
        node(
            column,
            Some(control),
            vec![label],
            LayoutOp::Flex {
                direction: fission_ir::FlexDirection::Column,
                wrap: fission_ir::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Center,
                justify_content: fission_ir::op::JustifyContent::Center,
            },
        ),
        node(
            label,
            Some(column),
            vec![],
            LayoutOp::Box {
                width: Some(60.0),
                height: Some(20.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            },
        ),
    ];
    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, row, LayoutSize::new(400.0, 200.0), &|_| 0.0)
        .expect("button-shaped layout");

    assert_eq!(
        snapshot.nodes[&control].rect.size.height, 48.0,
        "the control keeps its own height instead of filling the row"
    );
    assert_eq!(
        snapshot.nodes[&label].rect,
        LayoutRect::new(16.0, 14.0, 60.0, 20.0),
        "the label is centred inside the control's minimum height"
    );
}

#[test]
fn spotlight_lays_out_inverse_overlay_around_anchor() {
    let root = WidgetId::from_u128(20);
    let positioned = WidgetId::from_u128(21);
    let anchor = WidgetId::from_u128(22);
    let spotlight = WidgetId::from_u128(23);
    let panels = (24..=28).map(WidgetId::from_u128).collect::<Vec<_>>();

    let mut nodes = vec![
        LayoutInputNode {
            id: root,
            parent_id: None,
            op: LayoutOp::ZStack,
            children_ids: vec![positioned, spotlight],
            debug_name: "root".into(),
            width: None,
            height: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            rich_text: None,
            display_breaks: Vec::new(),
            paragraph_styles: Vec::new(),
        },
        LayoutInputNode {
            id: positioned,
            parent_id: Some(root),
            op: LayoutOp::Positioned {
                left: Some(100.0),
                top: Some(100.0),
                right: None,
                bottom: None,
                width: Some(200.0),
                height: Some(80.0),
            },
            children_ids: vec![anchor],
            debug_name: "positioned-anchor".into(),
            width: Some(200.0),
            height: Some(80.0),
            flex_grow: 0.0,
            flex_shrink: 0.0,
            rich_text: None,
            display_breaks: Vec::new(),
            paragraph_styles: Vec::new(),
        },
        box_node(anchor, Some(positioned), vec![]),
        LayoutInputNode {
            id: spotlight,
            parent_id: Some(root),
            op: LayoutOp::Spotlight {
                anchor,
                padding: 12.0,
            },
            children_ids: panels.clone(),
            debug_name: "spotlight".into(),
            width: None,
            height: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            rich_text: None,
            display_breaks: Vec::new(),
            paragraph_styles: Vec::new(),
        },
    ];
    nodes[2].op = LayoutOp::Box {
        width: Some(200.0),
        height: Some(80.0),
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        padding: [0.0; 4],
        flex_grow: 0.0,
        flex_shrink: 0.0,
        aspect_ratio: None,
    };
    nodes[2].width = Some(200.0);
    nodes[2].height = Some(80.0);
    nodes.extend(
        panels
            .iter()
            .map(|id| box_node(*id, Some(spotlight), vec![])),
    );

    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(800.0, 600.0), &|_| 0.0)
        .expect("spotlight layout");

    let expected = [
        LayoutRect::new(0.0, 0.0, 800.0, 88.0),
        LayoutRect::new(0.0, 192.0, 800.0, 408.0),
        LayoutRect::new(0.0, 88.0, 88.0, 104.0),
        LayoutRect::new(312.0, 88.0, 488.0, 104.0),
        LayoutRect::new(88.0, 88.0, 224.0, 104.0),
    ];
    for (panel, expected_rect) in panels.iter().zip(expected) {
        assert_eq!(snapshot.get_node_rect(*panel), Some(expected_rect));
    }
}

#[test]
fn flyout_placement_clamps_rendered_descendants_inside_viewport() {
    let position = flyout_root_position(
        LayoutSize::new(800.0, 600.0),
        LayoutRect::new(700.0, 550.0, 80.0, 32.0),
        LayoutRect::new(0.0, 8.0, 440.0, 220.0),
        Default::default(),
    );

    assert_eq!(position, LayoutPoint::new(360.0, 322.0));
}

#[test]
fn flyout_placement_prefers_below_when_full_content_fits() {
    let position = flyout_root_position(
        LayoutSize::new(800.0, 600.0),
        LayoutRect::new(100.0, 100.0, 200.0, 80.0),
        LayoutRect::new(0.0, 8.0, 320.0, 180.0),
        Default::default(),
    );

    assert_eq!(position, LayoutPoint::new(100.0, 172.0));
}

fn fixed_height_child(id: WidgetId, parent: WidgetId, height: f32) -> LayoutInputNode {
    node(
        id,
        Some(parent),
        vec![],
        LayoutOp::Box {
            width: Some(80.0),
            height: Some(height),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
            aspect_ratio: None,
        },
    )
}

/// A column taller than its container spills past the bottom edge, as it does on
/// the web, instead of squeezing every child until the text inside overlaps.
#[test]
fn an_overflowing_column_keeps_each_child_at_its_content_height() {
    let root = WidgetId::from_u128(900);
    let first = WidgetId::from_u128(901);
    let second = WidgetId::from_u128(902);
    let nodes = vec![
        node(
            root,
            None,
            vec![first, second],
            LayoutOp::Flex {
                direction: fission_ir::op::FlexDirection::Column,
                wrap: fission_ir::op::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Start,
                justify_content: fission_ir::op::JustifyContent::Start,
            },
        ),
        fixed_height_child(first, root, 60.0),
        fixed_height_child(second, root, 60.0),
    ];

    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("column layout");

    let first_rect = snapshot.nodes[&first].rect;
    let second_rect = snapshot.nodes[&second].rect;
    assert_eq!(
        first_rect.height(),
        60.0,
        "the first child keeps its height"
    );
    assert_eq!(
        second_rect.height(),
        60.0,
        "the second child keeps its height"
    );
    assert!(
        second_rect.y() >= first_rect.y() + first_rect.height(),
        "the second child starts below the first, at {} against {}",
        second_rect.y(),
        first_rect.y() + first_rect.height()
    );
}

#[test]
fn an_explicit_zero_minimum_lets_a_scroll_wrapper_shrink() {
    let root = WidgetId::from_u128(910);
    let wrapper = WidgetId::from_u128(911);
    let scroll = WidgetId::from_u128(912);
    let content = WidgetId::from_u128(913);
    let footer = WidgetId::from_u128(914);
    let nodes = vec![
        node(
            root,
            None,
            vec![wrapper, footer],
            LayoutOp::Flex {
                direction: fission_ir::op::FlexDirection::Column,
                wrap: fission_ir::op::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Start,
                justify_content: fission_ir::op::JustifyContent::Start,
            },
        ),
        node(
            wrapper,
            Some(root),
            vec![scroll],
            LayoutOp::Box {
                width: Some(100.0),
                height: None,
                min_width: None,
                max_width: None,
                min_height: Some(0.0),
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            },
        ),
        node(
            scroll,
            Some(wrapper),
            vec![content],
            LayoutOp::Scroll {
                direction: fission_ir::op::FlexDirection::Column,
                show_scrollbar: true,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 1.0,
                flex_shrink: 1.0,
            },
        ),
        fixed_height_child(content, scroll, 100.0),
        fixed_height_child(footer, root, 60.0),
    ];

    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("column with wrapped scroll layout");

    let wrapper_rect = snapshot.nodes[&wrapper].rect;
    let footer_rect = snapshot.nodes[&footer].rect;
    assert_eq!(
        wrapper_rect.height(),
        40.0,
        "the scroll wrapper must absorb shrink left over when the footer reaches its floor"
    );
    assert_eq!(footer_rect.height(), 60.0);
    assert_eq!(footer_rect.y(), wrapper_rect.y() + wrapper_rect.height());
    assert_eq!(footer_rect.y() + footer_rect.height(), 100.0);
}

#[test]
fn a_scroll_child_keeps_its_explicit_minimum_while_shrinking() {
    let root = WidgetId::from_u128(920);
    let scroll = WidgetId::from_u128(921);
    let content = WidgetId::from_u128(922);
    let footer = WidgetId::from_u128(923);
    let nodes = vec![
        node(
            root,
            None,
            vec![scroll, footer],
            LayoutOp::Flex {
                direction: fission_ir::op::FlexDirection::Column,
                wrap: fission_ir::op::FlexWrap::NoWrap,
                flex_grow: 0.0,
                flex_shrink: 1.0,
                padding: [0.0; 4],
                gap: None,
                line_gap: None,
                align_items: fission_ir::op::AlignItems::Start,
                justify_content: fission_ir::op::JustifyContent::Start,
            },
        ),
        node(
            scroll,
            Some(root),
            vec![content],
            LayoutOp::Scroll {
                direction: fission_ir::op::FlexDirection::Column,
                show_scrollbar: true,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: Some(70.0),
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
            },
        ),
        fixed_height_child(content, scroll, 100.0),
        fixed_height_child(footer, root, 60.0),
    ];

    let mut engine = LayoutEngine::new();
    let snapshot = engine
        .compute_layout(&nodes, root, LayoutSize::new(200.0, 100.0), &|_| 0.0)
        .expect("column with a minimum-sized scroll child");

    assert_eq!(snapshot.nodes[&scroll].rect.height(), 70.0);
    assert_eq!(snapshot.nodes[&footer].rect.height(), 60.0);
    assert_eq!(snapshot.nodes[&footer].rect.y(), 70.0);
}
