use crate::{LayoutPoint, LayoutRect, LayoutSize, LayoutUnit};
use fission_ir::op::{
    TextAlign, TextDirection, TextDisplayBreak, TextParagraphLayoutStyle, TextParagraphStyleSpan,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A contiguous logical-text segment after applying visual-only display breaks.
#[derive(Debug, Clone, PartialEq)]
pub struct TextDisplaySegment {
    /// Grapheme range in the unchanged logical text.
    pub grapheme_range: Range<usize>,
    /// UTF-8 byte range assigned to this segment in the unchanged logical text.
    /// It includes a trailing line separator when the break follows one.
    pub byte_range: Range<usize>,
    /// Range shaped and painted for this segment. A line separator immediately
    /// before a display break remains in `byte_range` but is omitted here so
    /// it cannot create a trailing blank line before the gap.
    pub shape_byte_range: Range<usize>,
    /// Break after this segment, if it is not the final segment.
    pub break_after: Option<TextDisplayBreak>,
    /// Style active for this segment, inherited from the latest span.
    pub paragraph_style: Option<TextParagraphLayoutStyle>,
    /// Whether a layout boundary follows this segment, including a zero-gap
    /// paragraph-style boundary.
    pub boundary_after: bool,
}

/// Split text at valid UTF-8 byte offsets that are also grapheme boundaries.
///
/// Breaks at the beginning or end of the value, negative/non-finite gaps, and
/// offsets inside a grapheme or outside the value are ignored. Duplicate offsets
/// are coalesced to their largest requested gap.
pub fn split_text_display_segments(
    text: &str,
    breaks: &[TextDisplayBreak],
) -> Vec<TextDisplaySegment> {
    split_text_layout_segments(text, breaks, &[])
}

/// Split a logical value at visual breaks and paragraph-style boundaries.
///
/// Style spans may start at byte offset zero or at the end of the value. When
/// any spans are supplied, explicit LF/CRLF separators are also boundaries so
/// each paragraph can wrap and align independently while retaining its
/// original byte range.
pub fn split_text_layout_segments(
    text: &str,
    breaks: &[TextDisplayBreak],
    paragraph_styles: &[TextParagraphStyleSpan],
) -> Vec<TextDisplaySegment> {
    // Editor text commonly has one paragraph style for the entire value. In
    // that case, the general boundary merger allocates a grapheme-offset table
    // (for non-ASCII), allocates one boundary per newline, sorts the boundary
    // list, and coalesces it again. Newlines already arrive in byte order, so
    // split this common shape directly while preserving the general path's
    // grapheme and CRLF ranges.
    if breaks.is_empty() && paragraph_styles.len() == 1 && paragraph_styles[0].text_offset == 0 {
        return split_uniform_paragraph_segments(text, paragraph_styles[0].style);
    }

    // ASCII bytes are grapheme boundaries except within a CRLF pair. Keep the
    // allocation-free path for ordinary ASCII source with LF endings.
    let needs_grapheme_boundaries =
        !text.is_ascii() || text.as_bytes().windows(2).any(|pair| pair == b"\r\n");
    let grapheme_bytes = needs_grapheme_boundaries.then(|| {
        let mut offsets = text
            .grapheme_indices(true)
            .map(|(byte_offset, _)| byte_offset)
            .collect::<Vec<_>>();
        offsets.push(text.len());
        offsets
    });
    let grapheme_count = grapheme_bytes
        .as_ref()
        .map_or(text.len(), |offsets| offsets.len().saturating_sub(1));
    let grapheme_index_at_byte = |byte_offset: usize| match grapheme_bytes.as_ref() {
        Some(offsets) => offsets.binary_search(&byte_offset).ok(),
        None => (byte_offset <= text.len()).then_some(byte_offset),
    };
    let byte_offset_at_grapheme_index = |grapheme_index: usize| {
        grapheme_bytes
            .as_ref()
            .map_or(grapheme_index, |offsets| offsets[grapheme_index])
    };

    #[derive(Clone, Copy)]
    struct Boundary {
        grapheme_index: usize,
        display_break: Option<TextDisplayBreak>,
        paragraph_style: Option<TextParagraphLayoutStyle>,
    }

    let mut boundaries = breaks
        .iter()
        .copied()
        .filter_map(|display_break| {
            let grapheme_index = grapheme_index_at_byte(display_break.text_offset)?;
            let valid_gap = display_break.gap_after.is_finite() && display_break.gap_after >= 0.0;
            (valid_gap && grapheme_index > 0 && grapheme_index < grapheme_count).then_some(
                Boundary {
                    grapheme_index,
                    display_break: Some(display_break),
                    paragraph_style: None,
                },
            )
        })
        .collect::<Vec<_>>();

    for span in paragraph_styles {
        let Some(grapheme_index) = grapheme_index_at_byte(span.text_offset) else {
            continue;
        };
        let mut style = span.style;
        style.indent = if style.indent.is_finite() {
            style.indent.max(0.0)
        } else {
            0.0
        };
        boundaries.push(Boundary {
            grapheme_index,
            display_break: None,
            paragraph_style: Some(style),
        });
    }

    if !paragraph_styles.is_empty() {
        for (newline_start, _) in text.match_indices('\n') {
            let byte_offset = newline_start + 1;
            if let Some(boundary_index) = grapheme_index_at_byte(byte_offset) {
                boundaries.push(Boundary {
                    grapheme_index: boundary_index,
                    display_break: None,
                    paragraph_style: None,
                });
            }
        }
    }

    boundaries.sort_by_key(|boundary| boundary.grapheme_index);
    let mut unique_boundaries: Vec<Boundary> = Vec::with_capacity(boundaries.len());
    for boundary in boundaries {
        if let Some(previous) = unique_boundaries.last_mut() {
            if previous.grapheme_index == boundary.grapheme_index {
                if let Some(display_break) = boundary.display_break {
                    if let Some(previous_break) = &mut previous.display_break {
                        previous_break.gap_after =
                            previous_break.gap_after.max(display_break.gap_after);
                    } else {
                        previous.display_break = Some(display_break);
                    }
                }
                if boundary.paragraph_style.is_some() {
                    previous.paragraph_style = boundary.paragraph_style;
                }
                continue;
            }
        }
        unique_boundaries.push(boundary);
    }

    let mut style = unique_boundaries
        .iter()
        .take_while(|boundary| boundary.grapheme_index == 0)
        .filter_map(|boundary| boundary.paragraph_style)
        .last();
    let mut segments = Vec::with_capacity(unique_boundaries.len() + 1);
    let mut start = 0usize;
    let mut terminal_style_boundary = false;
    for boundary in unique_boundaries {
        if boundary.grapheme_index == 0 {
            continue;
        }
        let end = boundary.grapheme_index;
        let byte_start = byte_offset_at_grapheme_index(start);
        let byte_end = byte_offset_at_grapheme_index(end);
        let shape_end = if byte_start < byte_end && text[..byte_end].ends_with("\r\n") {
            byte_end - 2
        } else if byte_start < byte_end && text[..byte_end].ends_with('\n') {
            byte_end - 1
        } else {
            byte_end
        };
        segments.push(TextDisplaySegment {
            grapheme_range: start..end,
            byte_range: byte_start..byte_end,
            shape_byte_range: byte_start..shape_end,
            break_after: boundary.display_break,
            paragraph_style: style,
            boundary_after: true,
        });
        start = end;
        if let Some(next_style) = boundary.paragraph_style {
            style = Some(next_style);
        }
        terminal_style_boundary |= end == grapheme_count && boundary.paragraph_style.is_some();
    }

    let trailing_empty_paragraph =
        !paragraph_styles.is_empty() && (text.ends_with('\n') || text.ends_with("\r\n"));
    if start < grapheme_count
        || segments.is_empty()
        || terminal_style_boundary
        || trailing_empty_paragraph
    {
        segments.push(TextDisplaySegment {
            grapheme_range: start..grapheme_count,
            byte_range: byte_offset_at_grapheme_index(start)
                ..byte_offset_at_grapheme_index(grapheme_count),
            shape_byte_range: byte_offset_at_grapheme_index(start)
                ..byte_offset_at_grapheme_index(grapheme_count),
            break_after: None,
            paragraph_style: style,
            boundary_after: false,
        });
    }

    segments
}

fn split_uniform_paragraph_segments(
    text: &str,
    mut paragraph_style: TextParagraphLayoutStyle,
) -> Vec<TextDisplaySegment> {
    paragraph_style.indent = if paragraph_style.indent.is_finite() {
        paragraph_style.indent.max(0.0)
    } else {
        0.0
    };

    let mut segments = Vec::new();
    let mut byte_start = 0usize;
    let mut grapheme_start = 0usize;

    for text_chunk in text.split_inclusive('\n') {
        let byte_end = byte_start + text_chunk.len();
        let has_newline = text_chunk.ends_with('\n');
        let crlf = has_newline && text_chunk.ends_with("\r\n");
        let shape_end = if crlf {
            byte_end - 2
        } else if has_newline {
            byte_end - 1
        } else {
            byte_end
        };
        let grapheme_count = if text_chunk.is_ascii() {
            text_chunk.len() - usize::from(crlf)
        } else {
            text_chunk.graphemes(true).count()
        };
        let grapheme_end = grapheme_start + grapheme_count;

        segments.push(TextDisplaySegment {
            grapheme_range: grapheme_start..grapheme_end,
            byte_range: byte_start..byte_end,
            shape_byte_range: byte_start..shape_end,
            break_after: None,
            paragraph_style: Some(paragraph_style),
            boundary_after: has_newline,
        });

        byte_start = byte_end;
        grapheme_start = grapheme_end;
    }

    // `split_inclusive` omits an empty final piece for empty input and for a
    // value ending in a line separator. The general splitter retains both as
    // an empty paragraph so cursor/line geometry remains stable.
    if segments.is_empty() || text.ends_with('\n') {
        segments.push(TextDisplaySegment {
            grapheme_range: grapheme_start..grapheme_start,
            byte_range: byte_start..byte_start,
            shape_byte_range: byte_start..byte_start,
            break_after: None,
            paragraph_style: Some(paragraph_style),
            boundary_after: false,
        });
    }

    segments
}

/// Per-line metrics from the same shaped paragraph used for paint and hit testing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineMetric {
    /// Byte index where this line starts in the source string.
    pub start_index: usize,
    /// Byte index where this line ends in the source string (exclusive).
    pub end_index: usize,
    /// Distance from the top of the paragraph to the alphabetic baseline.
    pub baseline: LayoutUnit,
    /// Total line height, including leading.
    pub height: LayoutUnit,
    /// Shaped width of the line.
    pub width: LayoutUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RichTextInlineBox {
    pub id: u64,
    pub x: LayoutUnit,
    pub y: LayoutUnit,
    pub width: LayoutUnit,
    pub height: LayoutUnit,
}

/// One visually positioned shaping cluster. Byte ranges always fall on UTF-8
/// boundaries and may contain more than one scalar value (for example a
/// ligature, combining sequence, or emoji ZWJ sequence).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParagraphCluster {
    pub start_index: usize,
    pub end_index: usize,
    pub line_index: usize,
    pub rect: LayoutRect,
    pub is_rtl: bool,
}

/// One shaped glyph and its association with a logical cluster.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParagraphGlyph {
    pub id: u32,
    pub style_index: usize,
    pub cluster_index: usize,
    pub position: LayoutPoint,
    pub advance: LayoutUnit,
}

/// An atomic selectable visual box associated with a logical source range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParagraphSelectionBox {
    pub start_index: usize,
    pub end_index: usize,
    pub line_index: usize,
    pub rect: LayoutRect,
}

/// A legal caret stop resolved by the shaping backend.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ParagraphCaretStop {
    pub index: usize,
    pub upstream: bool,
    pub position: LayoutPoint,
    pub height: LayoutUnit,
}

/// Resolved geometry for a display-only break, in paragraph-local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResolvedParagraphDisplayBreak {
    /// UTF-8 byte offset in the unchanged logical text.
    pub text_offset: usize,
    /// Paragraph-local rectangle reserved for the visual gap.
    pub gap_rect: LayoutRect,
}

/// Immutable, backend-neutral summary of one resolved paragraph.
///
/// The width is the exact wrapping constraint. Layout snapshots retain this
/// result so paint, hit testing, caret/selection geometry, accessibility, and
/// IME positioning can consume the same paragraph decision rather than derive
/// another width from an ancestor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedParagraphLayout {
    pub constraint_width: Option<LayoutUnit>,
    pub size: LayoutSize,
    pub lines: Vec<LineMetric>,
    pub inline_boxes: Vec<RichTextInlineBox>,
    /// Visual-order glyph/cluster mapping used by hit testing and selection.
    /// Clusters are grouped in line order, with each line retaining visual order.
    pub clusters: Vec<ParagraphCluster>,
    /// Shaped glyph positions mapped back to entries in `clusters`.
    pub glyphs: Vec<ParagraphGlyph>,
    /// Legal caret positions, including bidi-affinity alternatives.
    pub caret_stops: Vec<ParagraphCaretStop>,
    /// Atomic boxes from which arbitrary selection geometry is formed.
    pub selection_boxes: Vec<ParagraphSelectionBox>,
    /// Layout-only page/line gaps exposed for aligned page backgrounds.
    #[serde(default)]
    pub display_breaks: Vec<ResolvedParagraphDisplayBreak>,
}

impl ResolvedParagraphLayout {
    pub fn empty(constraint_width: Option<LayoutUnit>) -> Self {
        Self {
            constraint_width,
            size: LayoutSize::ZERO,
            lines: Vec::new(),
            inline_boxes: Vec::new(),
            clusters: Vec::new(),
            glyphs: Vec::new(),
            caret_stops: Vec::new(),
            selection_boxes: Vec::new(),
            display_breaks: Vec::new(),
        }
    }

    /// Resolve a point to the nearest shaped cluster boundary.
    pub fn hit_test(&self, point: LayoutPoint) -> usize {
        self.hit_test_using(point, None)
    }

    /// Prepares exact repeated queries against this immutable paragraph.
    ///
    /// Build this once when retaining a paragraph for many queries. Rebuilding
    /// it per query is more work than a direct hit test. The borrow prevents
    /// edits to the source geometry from making a prepared query stale.
    #[doc(hidden)]
    pub fn prepare_hit_test(&self) -> impl Fn(LayoutPoint) -> usize + '_ {
        let index = ParagraphHitIndex::build(&self.clusters);
        move |point| self.hit_test_using(point, index.as_ref())
    }

    fn hit_test_using(&self, point: LayoutPoint, index: Option<&ParagraphHitIndex>) -> usize {
        let trace_layout = std::env::var_os("FISSION_LAYOUT_TRACE").is_some();
        let started = trace_layout.then(std::time::Instant::now);
        let (cluster, inspected_clusters) = match index {
            Some(index) if point.x.is_finite() && point.y.is_finite() => {
                index.nearest(&self.clusters, point)
            }
            _ => (
                self.clusters.iter().min_by(|left, right| {
                    distance_to_rect(point, left.rect)
                        .total_cmp(&distance_to_rect(point, right.rect))
                }),
                self.clusters.len(),
            ),
        };
        let Some(cluster) = cluster else {
            if let Some(started) = started {
                eprintln!(
                    "[fission-layout] paragraph_hit_test clusters={} inspected={inspected_clusters} elapsed_us={}",
                    self.clusters.len(),
                    started.elapsed().as_micros(),
                );
            }
            return 0;
        };
        let after_midpoint = point.x >= cluster.rect.x() + cluster.rect.width() * 0.5;
        let caret = match (cluster.is_rtl, after_midpoint) {
            (false, false) | (true, true) => cluster.start_index,
            (false, true) | (true, false) => cluster.end_index,
        };
        if let Some(started) = started {
            eprintln!(
                "[fission-layout] paragraph_hit_test clusters={} inspected={inspected_clusters} elapsed_us={}",
                self.clusters.len(),
                started.elapsed().as_micros(),
            );
        }
        caret
    }

    /// Return the resolved caret geometry for a byte index and affinity.
    pub fn caret(&self, index: usize, upstream: bool) -> Option<ParagraphCaretStop> {
        self.caret_stops
            .iter()
            .find(|stop| stop.index == index && stop.upstream == upstream)
            .copied()
            .or_else(|| {
                self.caret_stops
                    .iter()
                    .filter(|stop| stop.upstream == upstream)
                    .min_by_key(|stop| stop.index.abs_diff(index))
                    .copied()
            })
    }

    /// Return visual rectangles for a logical byte range. Disjoint rectangles
    /// are preserved for bidi text; adjacent clusters on one line are merged.
    pub fn selection_rects(&self, start: usize, end: usize) -> Vec<LayoutRect> {
        let range = start.min(end)..start.max(end);
        let mut selected = self
            .selection_boxes
            .iter()
            .filter(|selection| {
                selection.start_index < range.end && selection.end_index > range.start
            })
            .copied()
            .collect::<Vec<_>>();
        selected.sort_by(|left, right| {
            left.line_index
                .cmp(&right.line_index)
                .then_with(|| left.rect.x().total_cmp(&right.rect.x()))
        });
        let mut rects: Vec<LayoutRect> = Vec::new();
        for selection in selected {
            if let Some(last) = rects.last_mut() {
                let same_line = (last.y() - selection.rect.y()).abs() < 0.5
                    && (last.height() - selection.rect.height()).abs() < 0.5;
                if same_line && selection.rect.x() <= last.right() + 0.5 {
                    let right = last.right().max(selection.rect.right());
                    last.size.width = right - last.x();
                    continue;
                }
            }
            rects.push(selection.rect);
        }
        rects
    }
}

/// Applies paragraph alignment to geometry produced by a measurer that only
/// resolves left-aligned runs. Backends with native paragraph alignment can
/// override `TextMeasurer::resolve_rich_text_with_paragraph_style` instead.
pub(super) fn align_resolved_paragraph(
    paragraph: &mut ResolvedParagraphLayout,
    text: &str,
    width: Option<LayoutUnit>,
    alignment: TextAlign,
    direction: TextDirection,
) {
    if paragraph.lines.is_empty()
        || alignment == TextAlign::Start && direction == TextDirection::Ltr
    {
        return;
    }

    let available = width.unwrap_or(paragraph.size.width).max(0.0);
    let mut line_offsets = Vec::with_capacity(paragraph.lines.len());

    for (line_index, line) in paragraph.lines.iter().enumerate() {
        let rtl = match direction {
            TextDirection::Ltr => false,
            TextDirection::Rtl => true,
            TextDirection::Auto => paragraph
                .clusters
                .iter()
                .find(|cluster| cluster.line_index == line_index)
                .is_some_and(|cluster| cluster.is_rtl),
        };
        let slack = (available - line.width).max(0.0);
        let justify = alignment == TextAlign::Justify && line_index + 1 < paragraph.lines.len();
        let content_end = text
            .get(line.start_index..line.end_index)
            .map(|content| line.start_index + content.trim_end_matches(char::is_whitespace).len())
            .unwrap_or(line.end_index);
        let mut spaces = paragraph
            .clusters
            .iter()
            .enumerate()
            .filter(|(_, cluster)| cluster.line_index == line_index)
            // Hanging trailing whitespace does not consume an inter-word gap.
            .filter(|(_, cluster)| cluster.end_index <= content_end)
            .filter_map(|(index, cluster)| {
                let content = text.get(cluster.start_index..cluster.end_index)?;
                (!content.is_empty() && content.chars().all(char::is_whitespace))
                    .then_some((index, cluster.rect))
            })
            .collect::<Vec<_>>();
        spaces.sort_by(|left, right| left.1.x().total_cmp(&right.1.x()));
        let extra_per_space = if justify && !spaces.is_empty() {
            slack / spaces.len() as f32
        } else {
            0.0
        };

        let alignment_offset = match alignment {
            TextAlign::Left => 0.0,
            TextAlign::Right => slack,
            TextAlign::Center => slack * 0.5,
            TextAlign::Start => {
                if rtl {
                    slack
                } else {
                    0.0
                }
            }
            TextAlign::End => {
                if rtl {
                    0.0
                } else {
                    slack
                }
            }
            // Like native paragraph alignment, an unjustified RTL line stays
            // start-aligned rather than moving to the left edge.
            TextAlign::Justify if rtl && (!justify || spaces.is_empty()) => slack,
            TextAlign::Justify => 0.0,
        };
        line_offsets.push((alignment_offset, extra_per_space, spaces.clone()));

        let mut expanded_before = 0.0;
        let mut clusters = paragraph
            .clusters
            .iter()
            .enumerate()
            .filter(|(_, cluster)| cluster.line_index == line_index)
            .map(|(index, cluster)| (index, cluster.rect.x()))
            .collect::<Vec<_>>();
        clusters.sort_by(|left, right| left.1.total_cmp(&right.1));
        let mut space_indices = spaces.iter().map(|(index, _)| *index).peekable();
        for (cluster_index, _) in clusters {
            let is_space = space_indices.peek().copied() == Some(cluster_index);
            paragraph.clusters[cluster_index].rect.origin.x += alignment_offset + expanded_before;
            if is_space {
                paragraph.clusters[cluster_index].rect.size.width += extra_per_space;
                expanded_before += extra_per_space;
                space_indices.next();
            }
        }
    }

    for selection in &mut paragraph.selection_boxes {
        let Some((offset, extra, spaces)) = line_offsets.get(selection.line_index) else {
            continue;
        };
        let mut expanded_before = 0.0;
        for (cluster_index, rect) in spaces {
            if rect.x() + rect.width() <= selection.rect.x() {
                expanded_before += *extra;
            } else if selection.start_index == paragraph.clusters[*cluster_index].start_index {
                selection.rect.size.width += *extra;
            }
        }
        selection.rect.origin.x += *offset + expanded_before;
    }

    for glyph in &mut paragraph.glyphs {
        let Some(cluster) = paragraph.clusters.get(glyph.cluster_index) else {
            continue;
        };
        let original_x = glyph.position.x;
        let Some((offset, extra, spaces)) = line_offsets.get(cluster.line_index) else {
            continue;
        };
        let mut expanded_before = 0.0;
        for (space_index, rect) in spaces {
            if rect.x() + rect.width() <= original_x {
                expanded_before += *extra;
            } else if *space_index == glyph.cluster_index {
                expanded_before += *extra;
            }
        }
        glyph.position.x += *offset + expanded_before;
    }

    for caret in &mut paragraph.caret_stops {
        // Caret positions are their top edge, not a baseline. Use the source
        // ranges and affinity so both stops at a soft wrap follow their own
        // line, even with mixed font sizes, leading, or baseline shifts.
        let line_index = if caret.upstream {
            paragraph
                .lines
                .iter()
                .position(|line| line.start_index < caret.index && caret.index <= line.end_index)
                .or_else(|| {
                    paragraph.lines.iter().position(|line| {
                        line.start_index <= caret.index && caret.index <= line.end_index
                    })
                })
        } else {
            paragraph
                .lines
                .iter()
                .rposition(|line| line.start_index <= caret.index && caret.index < line.end_index)
                .or_else(|| {
                    paragraph.lines.iter().rposition(|line| {
                        line.start_index <= caret.index && caret.index <= line.end_index
                    })
                })
        };
        let Some(line_index) = line_index else {
            continue;
        };
        let Some((offset, extra, spaces)) = line_offsets.get(line_index) else {
            continue;
        };
        let mut expanded_before = 0.0;
        for (_, rect) in spaces {
            if rect.x() + rect.width() <= caret.position.x {
                expanded_before += *extra;
            } else if caret.position.x > rect.x() {
                let progress =
                    ((caret.position.x - rect.x()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                expanded_before += *extra * progress;
            }
        }
        caret.position.x += *offset + expanded_before;
    }

    for inline_box in &mut paragraph.inline_boxes {
        // Inline boxes are baseline-aligned: Parley positions their top at
        // baseline - height. A tall box's top can be nearer the previous line.
        let baseline = inline_box.y + inline_box.height;
        let Some((line_index, _)) =
            paragraph
                .lines
                .iter()
                .enumerate()
                .min_by(|(_, left), (_, right)| {
                    (left.baseline - baseline)
                        .abs()
                        .total_cmp(&(right.baseline - baseline).abs())
                })
        else {
            continue;
        };
        if let Some((offset, extra, spaces)) = line_offsets.get(line_index) {
            let expanded_before = spaces
                .iter()
                .filter(|(_, rect)| rect.right() <= inline_box.x)
                .count() as f32
                * *extra;
            inline_box.x += *offset + expanded_before;
        }
    }
}

pub(super) fn inset_resolved_paragraph(
    paragraph: &mut ResolvedParagraphLayout,
    indent: LayoutUnit,
    direction: TextDirection,
) {
    let indent = if indent.is_finite() {
        indent.max(0.0)
    } else {
        0.0
    };
    if indent == 0.0 {
        return;
    }
    let offset = match direction {
        TextDirection::Rtl => 0.0,
        TextDirection::Ltr => indent,
        TextDirection::Auto => {
            let first_line_is_rtl = paragraph
                .clusters
                .iter()
                .find(|cluster| cluster.line_index == 0)
                .is_some_and(|cluster| cluster.is_rtl);
            if first_line_is_rtl {
                0.0
            } else {
                indent
            }
        }
    };
    for cluster in &mut paragraph.clusters {
        cluster.rect.origin.x += offset;
    }
    for selection in &mut paragraph.selection_boxes {
        selection.rect.origin.x += offset;
    }
    for glyph in &mut paragraph.glyphs {
        glyph.position.x += offset;
    }
    for caret in &mut paragraph.caret_stops {
        caret.position.x += offset;
    }
    for inline_box in &mut paragraph.inline_boxes {
        inline_box.x += offset;
    }
    paragraph.size.width += indent;
}

fn distance_to_rect(point: LayoutPoint, rect: LayoutRect) -> LayoutUnit {
    distance_to_bounds(point, rect.x(), rect.right(), rect.y(), rect.bottom())
}

fn distance_to_bounds(point: LayoutPoint, left: f32, right: f32, top: f32, bottom: f32) -> f32 {
    let dx = if point.x < left {
        left - point.x
    } else if point.x > right {
        point.x - right
    } else {
        0.0
    };
    let dy = if point.y < top {
        top - point.y
    } else if point.y > bottom {
        point.y - bottom
    } else {
        0.0
    };
    dx * dx + dy * dy
}

#[derive(Clone, Copy)]
struct HitBounds {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl HitBounds {
    fn for_cluster(cluster: &ParagraphCluster) -> Option<Self> {
        let rect = cluster.rect;
        let bounds = Self {
            left: rect.x(),
            right: rect.right(),
            top: rect.y(),
            bottom: rect.bottom(),
        };
        (bounds.left.is_finite()
            && bounds.right.is_finite()
            && bounds.top.is_finite()
            && bounds.bottom.is_finite()
            && bounds.left <= bounds.right
            && bounds.top <= bounds.bottom)
            .then_some(bounds)
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            right: self.right.max(other.right),
            top: self.top.min(other.top),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn distance(self, point: LayoutPoint) -> f32 {
        distance_to_bounds(point, self.left, self.right, self.top, self.bottom)
    }
}

struct ClusterHitNode {
    bounds: HitBounds,
    start: usize,
    end: usize,
    children: Option<[usize; 2]>,
}

/// Retains exact rectangle bounds over contiguous ranges of the original
/// cluster order. Neither visual line metrics nor backend ordering are
/// needed to prove that a subtree cannot contain an earlier or closer hit.
struct ParagraphHitIndex {
    nodes: Vec<ClusterHitNode>,
    root: usize,
}

impl ParagraphHitIndex {
    fn build(clusters: &[ParagraphCluster]) -> Option<Self> {
        if clusters.len() <= 256 {
            return None;
        }
        let mut nodes = Vec::new();
        let root = Self::build_range(clusters, 0, clusters.len(), &mut nodes)?;
        Some(Self { nodes, root })
    }

    fn build_range(
        clusters: &[ParagraphCluster],
        start: usize,
        end: usize,
        nodes: &mut Vec<ClusterHitNode>,
    ) -> Option<usize> {
        const LEAF_CLUSTERS: usize = 16;
        let (bounds, children) = if end - start <= LEAF_CLUSTERS {
            let mut bounds = HitBounds::for_cluster(&clusters[start])?;
            for cluster in &clusters[start + 1..end] {
                bounds = bounds.union(HitBounds::for_cluster(cluster)?);
            }
            (bounds, None)
        } else {
            let midpoint = start + (end - start) / 2;
            let left = Self::build_range(clusters, start, midpoint, nodes)?;
            let right = Self::build_range(clusters, midpoint, end, nodes)?;
            (
                nodes[left].bounds.union(nodes[right].bounds),
                Some([left, right]),
            )
        };
        let index = nodes.len();
        nodes.push(ClusterHitNode {
            bounds,
            start,
            end,
            children,
        });
        Some(index)
    }

    fn nearest<'a>(
        &self,
        clusters: &'a [ParagraphCluster],
        point: LayoutPoint,
    ) -> (Option<&'a ParagraphCluster>, usize) {
        let mut best = (f32::INFINITY, usize::MAX);
        let mut inspected = 0;
        self.visit(self.root, clusters, point, &mut best, &mut inspected);
        (clusters.get(best.1), inspected)
    }

    fn visit(
        &self,
        index: usize,
        clusters: &[ParagraphCluster],
        point: LayoutPoint,
        best: &mut (f32, usize),
        inspected: &mut usize,
    ) {
        let node = &self.nodes[index];
        let lower_bound = node.bounds.distance(point);
        if !hit_precedes((lower_bound, node.start), *best) {
            return;
        }
        if let Some([left, right]) = node.children {
            let left_bound = self.nodes[left].bounds.distance(point);
            let right_bound = self.nodes[right].bounds.distance(point);
            let [first, second] = if left_bound <= right_bound {
                [left, right]
            } else {
                [right, left]
            };
            self.visit(first, clusters, point, best, inspected);
            self.visit(second, clusters, point, best, inspected);
        } else {
            *inspected += node.end - node.start;
            for (relative_index, cluster) in clusters[node.start..node.end].iter().enumerate() {
                let hit = (
                    distance_to_rect(point, cluster.rect),
                    node.start + relative_index,
                );
                if hit_precedes(hit, *best) {
                    *best = hit;
                }
            }
        }
    }
}

fn hit_precedes(candidate: (f32, usize), current: (f32, usize)) -> bool {
    candidate
        .0
        .total_cmp(&current.0)
        .then(candidate.1.cmp(&current.1))
        .is_lt()
}

/// Compatibility view for callers interested only in size and inline boxes.
#[derive(Debug, Clone, PartialEq)]
pub struct RichTextLayoutInfo {
    pub width: LayoutUnit,
    pub height: LayoutUnit,
    pub inline_boxes: Vec<RichTextInlineBox>,
}

impl From<ResolvedParagraphLayout> for RichTextLayoutInfo {
    fn from(layout: ResolvedParagraphLayout) -> Self {
        Self {
            width: layout.size.width,
            height: layout.size.height,
            inline_boxes: layout.inline_boxes,
        }
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;

    #[test]
    fn crlf_is_one_grapheme_and_rejects_interior_style_and_display_break_offsets() {
        let value = "a\r\nb\r\n";
        let style = TextParagraphStyleSpan {
            text_offset: 0,
            style: TextParagraphLayoutStyle::default(),
        };
        let fast = split_text_layout_segments(value, &[], &[style]);
        let interior_style = TextParagraphStyleSpan {
            text_offset: 2,
            style: TextParagraphLayoutStyle {
                indent: 24.0,
                ..style.style
            },
        };
        let general = split_text_layout_segments(
            value,
            &[TextDisplayBreak {
                text_offset: 2,
                gap_after: 12.0,
            }],
            &[style, interior_style],
        );
        assert_eq!(fast, general);
        assert_eq!(fast[0].grapheme_range, 0..2);
        assert_eq!(fast[0].shape_byte_range, 0..1);
        assert_eq!(fast[1].grapheme_range, 2..4);
        assert_eq!(fast[1].shape_byte_range, 3..4);
        assert_eq!(fast[2].grapheme_range, 4..4);
    }

    fn brute_force_hit_test(paragraph: &ResolvedParagraphLayout, point: LayoutPoint) -> usize {
        let Some(cluster) = paragraph.clusters.iter().min_by(|left, right| {
            distance_to_rect(point, left.rect).total_cmp(&distance_to_rect(point, right.rect))
        }) else {
            return 0;
        };
        let after_midpoint = point.x >= cluster.rect.x() + cluster.rect.width() * 0.5;
        match (cluster.is_rtl, after_midpoint) {
            (false, false) | (true, true) => cluster.start_index,
            (false, true) | (true, false) => cluster.end_index,
        }
    }

    #[test]
    fn indexed_hit_test_matches_full_scan_for_large_multiline_text() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(640.0));
        let mut baseline = 0.0;
        for line_index in 0..1_024 {
            let height = [18.0, 20.0, 24.0][line_index % 3];
            baseline += height;
            paragraph.lines.push(LineMetric {
                start_index: line_index * 32,
                end_index: line_index * 32 + 32,
                baseline,
                height,
                width: 320.0,
            });
            for cluster_index in 0..32 {
                let baseline_shift = ((line_index + cluster_index) % 5) as f32 - 2.0;
                paragraph.clusters.push(ParagraphCluster {
                    start_index: line_index * 32 + cluster_index,
                    end_index: line_index * 32 + cluster_index + 1,
                    line_index,
                    rect: LayoutRect::new(
                        cluster_index as f32 * 10.0,
                        baseline - height * 0.75 + baseline_shift,
                        10.0,
                        height * 0.8,
                    ),
                    is_rtl: line_index % 7 == 0,
                });
            }
        }

        let query = paragraph.prepare_hit_test();
        for line_index in (0..1_024).step_by(17) {
            let line = &paragraph.lines[line_index];
            for point in [
                LayoutPoint::new(-20.0, line.baseline - 12.0),
                LayoutPoint::new(0.0, line.baseline - 4.0),
                LayoutPoint::new(75.0, line.baseline + 2.0),
                LayoutPoint::new(325.0, line.baseline + 8.0),
                LayoutPoint::new(1_200.0, line.baseline + 15.0),
            ] {
                assert_eq!(
                    query(point),
                    brute_force_hit_test(&paragraph, point),
                    "hit-test mismatch at line {line_index}, point {point:?}"
                );
            }
        }

        let index = ParagraphHitIndex::build(&paragraph.clusters).unwrap();
        let (_, inspected) = index.nearest(&paragraph.clusters, LayoutPoint::new(75.0, 4_000.0));
        assert!(
            inspected < paragraph.clusters.len() / 10,
            "indexed hit-testing inspected {inspected} of {} clusters",
            paragraph.clusters.len()
        );
    }

    #[test]
    fn prepared_hit_test_uses_rectangles_and_preserves_original_order_for_ties() {
        let mut paragraph = ResolvedParagraphLayout::empty(None);
        for ordinal in 0..400 {
            paragraph.clusters.push(ParagraphCluster {
                start_index: ordinal * 2,
                end_index: ordinal * 2 + 1,
                // Custom backends can have clusters elsewhere than their line
                // metrics suggest; order and geometry are intentionally unrelated.
                line_index: (ordinal * 37) % 17,
                rect: LayoutRect::new(100.0 + ordinal as f32 * 2.0, 100.0, 1.0, 10.0),
                is_rtl: ordinal % 2 == 0,
            });
        }
        paragraph.clusters[9].rect = LayoutRect::new(41.0, 7.0, 4.0, 20.0);
        paragraph.clusters[359].rect = paragraph.clusters[9].rect;
        // The later subtree has a strictly closer bound even though the
        // actual best rectangle still ties the one in the earlier subtree.
        paragraph.clusters[358].rect = LayoutRect::new(1.0, 7.0, 4.0, 20.0);
        let point = LayoutPoint::new(35.0, 15.0);
        let query = paragraph.prepare_hit_test();
        assert_eq!(query(point), 18);
        assert_eq!(query(point), brute_force_hit_test(&paragraph, point));
        assert_eq!(paragraph.hit_test(point), 18);
    }

    #[test]
    fn prepared_hit_test_falls_back_when_rectangle_bounds_are_inverted() {
        let cluster = ParagraphCluster {
            start_index: 0,
            end_index: 1,
            line_index: 0,
            rect: LayoutRect::new(80.0, 20.0, -40.0, 10.0),
            is_rtl: false,
        };
        let mut paragraph = ResolvedParagraphLayout::empty(None);
        paragraph.clusters = vec![cluster; 400];
        let point = LayoutPoint::new(50.0, 20.0);
        assert!(ParagraphHitIndex::build(&paragraph.clusters).is_none());
        assert_eq!(
            paragraph.prepare_hit_test()(point),
            brute_force_hit_test(&paragraph, point)
        );
    }

    #[test]
    fn wrapped_alignment_keeps_top_based_carets_on_their_source_line() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(80.0));
        paragraph.lines = vec![
            super::LineMetric {
                start_index: 0,
                end_index: 4,
                baseline: 16.0,
                height: 20.0,
                width: 40.0,
            },
            super::LineMetric {
                start_index: 4,
                end_index: 6,
                baseline: 48.0,
                height: 32.0,
                width: 20.0,
            },
        ];
        paragraph.caret_stops = vec![
            ParagraphCaretStop {
                index: 4,
                upstream: true,
                position: LayoutPoint::new(40.0, 0.0),
                height: 20.0,
            },
            ParagraphCaretStop {
                index: 4,
                upstream: false,
                position: LayoutPoint::new(0.0, 24.0),
                height: 24.0,
            },
            ParagraphCaretStop {
                index: 6,
                upstream: false,
                position: LayoutPoint::new(20.0, 24.0),
                height: 24.0,
            },
        ];

        super::align_resolved_paragraph(
            &mut paragraph,
            "abcdef",
            Some(80.0),
            TextAlign::Center,
            TextDirection::Ltr,
        );

        assert_eq!(
            paragraph.caret(4, true).unwrap().position,
            LayoutPoint::new(60.0, 0.0)
        );
        assert_eq!(
            paragraph.caret(4, false).unwrap().position,
            LayoutPoint::new(30.0, 24.0)
        );
        assert_eq!(
            paragraph.caret(6, false).unwrap().position,
            LayoutPoint::new(50.0, 24.0)
        );
    }

    #[test]
    fn inline_boxes_align_from_their_baseline_and_follow_justified_spacing() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(80.0));
        paragraph.lines = vec![
            super::LineMetric {
                start_index: 0,
                end_index: 4,
                baseline: 16.0,
                height: 20.0,
                width: 50.0,
            },
            super::LineMetric {
                start_index: 4,
                end_index: 6,
                baseline: 48.0,
                height: 32.0,
                width: 20.0,
            },
        ];
        paragraph.clusters.push(ParagraphCluster {
            start_index: 1,
            end_index: 2,
            line_index: 0,
            rect: LayoutRect::new(10.0, 0.0, 10.0, 20.0),
            is_rtl: false,
        });
        paragraph.inline_boxes = vec![
            super::RichTextInlineBox {
                id: 0,
                x: 20.0,
                y: 6.0,
                width: 10.0,
                height: 10.0,
            },
            super::RichTextInlineBox {
                id: 1,
                x: 5.0,
                y: 24.0,
                width: 10.0,
                height: 24.0,
            },
        ];
        let mut centered = paragraph.clone();
        super::align_resolved_paragraph(
            &mut centered,
            "a bcde",
            Some(80.0),
            TextAlign::Center,
            TextDirection::Ltr,
        );
        assert_eq!(centered.inline_boxes[0].x, 35.0);
        assert_eq!(centered.inline_boxes[1].x, 35.0);

        super::align_resolved_paragraph(
            &mut paragraph,
            "a bcde",
            Some(80.0),
            TextAlign::Justify,
            TextDirection::Ltr,
        );
        assert_eq!(
            paragraph.inline_boxes[0].x, 50.0,
            "the space before the box expands by 30px"
        );
        assert_eq!(
            paragraph.inline_boxes[1].x, 5.0,
            "the final line is not justified"
        );
    }

    #[test]
    fn justification_start_aligns_rtl_final_and_no_space_lines() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(80.0));
        paragraph.lines = vec![
            super::LineMetric {
                start_index: 0,
                end_index: 4,
                baseline: 16.0,
                height: 20.0,
                width: 20.0,
            },
            super::LineMetric {
                start_index: 4,
                end_index: 8,
                baseline: 36.0,
                height: 20.0,
                width: 20.0,
            },
        ];
        for (line_index, start) in [0, 4].into_iter().enumerate() {
            paragraph.clusters.push(ParagraphCluster {
                start_index: start,
                end_index: start + 2,
                line_index,
                rect: LayoutRect::new(10.0, line_index as f32 * 20.0, 10.0, 20.0),
                is_rtl: true,
            });
            paragraph.caret_stops.push(ParagraphCaretStop {
                index: start,
                upstream: false,
                position: LayoutPoint::new(20.0, line_index as f32 * 20.0),
                height: 20.0,
            });
        }
        super::align_resolved_paragraph(
            &mut paragraph,
            "אבגד",
            Some(80.0),
            TextAlign::Justify,
            TextDirection::Rtl,
        );
        assert_eq!(paragraph.clusters[0].rect.x(), 70.0);
        assert_eq!(paragraph.clusters[1].rect.x(), 70.0);
        assert_eq!(paragraph.caret(0, false).unwrap().position.x, 80.0);
        assert_eq!(paragraph.caret(4, false).unwrap().position.x, 80.0);
    }

    #[test]
    fn justification_does_not_expand_hanging_trailing_whitespace() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(80.0));
        paragraph.lines = vec![
            super::LineMetric {
                start_index: 0,
                end_index: 4,
                baseline: 16.0,
                height: 20.0,
                width: 30.0,
            },
            super::LineMetric {
                start_index: 4,
                end_index: 6,
                baseline: 36.0,
                height: 20.0,
                width: 20.0,
            },
        ];
        for index in 0..4 {
            paragraph.clusters.push(ParagraphCluster {
                start_index: index,
                end_index: index + 1,
                line_index: 0,
                rect: LayoutRect::new(index as f32 * 10.0, 0.0, 10.0, 20.0),
                is_rtl: false,
            });
        }
        super::align_resolved_paragraph(
            &mut paragraph,
            "a b cd",
            Some(80.0),
            TextAlign::Justify,
            TextDirection::Ltr,
        );
        assert_eq!(
            paragraph.clusters[1].rect.width(),
            60.0,
            "only the inter-word space expands"
        );
        assert_eq!(paragraph.clusters[2].rect.x(), 70.0);
        assert_eq!(
            paragraph.clusters[3].rect.width(),
            10.0,
            "the trailing space keeps its advance"
        );
        assert_eq!(paragraph.clusters[3].rect.x(), 80.0);
    }
}
