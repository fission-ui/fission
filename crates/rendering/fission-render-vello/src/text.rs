use fission_diagnostics::prelude as diag;
use fission_ir::op::{
    decode_inline_widget_marker, FontStyle as IrFontStyle, RichTextAnnotation, TextParagraphStyle,
    TextRun,
};
use fission_ir::ActionEntry;
use fission_layout::{
    LayoutPoint, LayoutRect, LineMetric, ParagraphCaretStop, ParagraphCluster, ParagraphGlyph,
    ParagraphSelectionBox, ResolvedParagraphLayout, RichTextInlineBox, RichTextLayoutInfo,
    TextMeasurer,
};
use fission_render::TextStyle as RenderTextStyle;
use parley::layout::{Affinity, Cluster, GlyphRun, Layout, PositionedLayoutItem};
use parley::style::{
    FontFamily, FontFeatures, FontStyle as ParleyFontStyle, FontVariations, FontWeight, Language,
    LineHeight, OverflowWrap, StyleProperty, WordBreak,
};
use parley::{FontContext, LayoutContext};
use parley::{InlineBox, InlineBoxKind};
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[path = "text_resolution.rs"]
mod resolution;
#[cfg(test)]
#[path = "text_resolution_tests.rs"]
mod resolution_tests;

#[derive(Clone, Debug, PartialEq)]
pub struct ParleyBrush(pub [u8; 4]);

impl Default for ParleyBrush {
    fn default() -> Self {
        Self([0, 0, 0, 255])
    }
}

/// Text belonging to this positioned style segment, rather than the whole
/// shaping run. Keep complete clusters so combining sequences remain intact.
pub(crate) fn glyph_run_text_range(
    glyph_run: &GlyphRun<'_, ParleyBrush>,
) -> Option<std::ops::Range<usize>> {
    let style_index = glyph_run.glyphs().next()?.style_index;
    let left = glyph_run.offset();
    let right = left + glyph_run.advance();
    let run = glyph_run.run();
    let first = run.visual_clusters().next()?;
    let mut offset = first.visual_offset()? + first.line().metrics().inline_min_coord;
    let epsilon = run.font_size() * 0.00001;
    let mut range: Option<std::ops::Range<usize>> = None;
    for cluster in run.visual_clusters() {
        let cluster_left = offset;
        offset += cluster.advance();
        if offset <= left + epsilon || cluster_left >= right - epsilon {
            continue;
        }
        if !cluster
            .glyphs()
            .any(|glyph| glyph.style_index == style_index)
        {
            continue;
        }
        let text = cluster.text_range();
        range = Some(match range {
            Some(current) => current.start.min(text.start)..current.end.max(text.end),
            None => text,
        });
    }
    range
}

const SIMPLE_CACHE_CAP: usize = 4096;
const RICH_CACHE_CAP: usize = 2048;
const RICH_SHAPE_CACHE_CAP: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RichShapeKey {
    text: String,
    base_size_bits: u32,
    base_color_rgba: [u8; 4],
    styles: Vec<RichStyleKey>,
    inline_boxes: Vec<InlineBoxKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RichCacheKey {
    shape: Arc<RichShapeKey>,
    width_bits: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RichStyleKey {
    range: std::ops::Range<usize>,
    font_size_bits: u32,
    color_rgba: [u8; 4],
    underline: bool,
    font_family: Option<String>,
    locale: Option<String>,
    font_weight: u16,
    font_style: IrFontStyle,
    line_height_bits: Option<u32>,
    letter_spacing_bits: u32,
    background_color: Option<[u8; 4]>,
    typography: TypographyKey,
}

/// Hash typography once per distinct style and share its debug identity across
/// runs. A large syntax-highlighted document repeats the same typography for
/// thousands of color-only spans; formatting and hashing that value per span
/// was an avoidable allocation and CPU cost on every layout pass.
#[derive(Clone, Debug)]
struct TypographyKey {
    hash: u64,
    debug: Arc<str>,
}

impl PartialEq for TypographyKey {
    fn eq(&self, other: &Self) -> bool {
        self.debug == other.debug
    }
}

impl Eq for TypographyKey {}

impl Hash for TypographyKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

fn intern_typography_key(
    typography: &fission_ir::op::TextTypography,
    cache: &mut HashMap<u64, Vec<(fission_ir::op::TextTypography, TypographyKey)>>,
) -> TypographyKey {
    let mut hasher = DefaultHasher::new();
    typography.hash(&mut hasher);
    let source_hash = hasher.finish();
    let bucket = cache.entry(source_hash).or_default();
    if let Some((_, key)) = bucket.iter().find(|(existing, _)| existing == typography) {
        return key.clone();
    }

    let debug = Arc::<str>::from(format!("{typography:?}"));
    let mut hasher = DefaultHasher::new();
    debug.hash(&mut hasher);
    let key = TypographyKey {
        hash: hasher.finish(),
        debug,
    };
    bucket.push((typography.clone(), key.clone()));
    key
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct InlineBoxKey {
    id: u64,
    index: usize,
    width_bits: u32,
    height_bits: u32,
}

fn emit_text_layout_performance(text_len: usize, is_rich: bool, start: Instant) {
    diag::emit(
        diag::DiagCategory::Paint,
        diag::DiagLevel::Debug,
        diag::DiagEventKind::TextLayoutPerformance {
            text_len: text_len as u32,
            is_rich,
            duration_ns: start.elapsed().as_nanos() as u64,
        },
    );
}

#[derive(Clone, Debug)]
pub(crate) struct RichInlineBox {
    pub(crate) id: u64,
    pub(crate) index: usize,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct RichLayoutInput {
    pub(crate) text: String,
    pub(crate) base_size: f32,
    pub(crate) base_color: fission_render::Color,
    pub(crate) styles: Vec<(std::ops::Range<usize>, RenderTextStyle)>,
    pub(crate) inline_boxes: Vec<RichInlineBox>,
}

/// Reuses a small text/style scratch buffer while producing only the logical
/// text slice needed by a visible paragraph segment.
pub(crate) struct RenderTextRunSlicer<'a> {
    runs: &'a [fission_render::TextRun],
    run_starts: Vec<usize>,
    total_len: usize,
    base_size: f32,
    base_color: fission_render::Color,
    input: RichLayoutInput,
}

impl<'a> RenderTextRunSlicer<'a> {
    pub(crate) fn new(runs: &'a [fission_render::TextRun]) -> Option<Self> {
        // Empty runs can encode inline-widget markers. The viewport path does
        // not lower those markers, so leave them to the complete conversion.
        if runs.iter().any(|run| run.text.is_empty()) {
            return None;
        }

        let mut run_starts = Vec::with_capacity(runs.len() + 1);
        let mut total_len = 0usize;
        for run in runs {
            run_starts.push(total_len);
            total_len = total_len.checked_add(run.text.len())?;
        }
        run_starts.push(total_len);

        let (base_size, base_color) = runs
            .first()
            .map(|run| (run.style.font_size, run.style.color))
            .unwrap_or_else(default_rich_text_style);

        Some(Self {
            runs,
            run_starts,
            total_len,
            base_size,
            base_color,
            input: RichLayoutInput {
                text: String::new(),
                base_size,
                base_color,
                styles: Vec::new(),
                inline_boxes: Vec::new(),
            },
        })
    }

    pub(crate) fn total_len(&self) -> usize {
        self.total_len
    }

    pub(crate) fn is_char_boundary(&self, offset: usize) -> bool {
        if offset > self.total_len {
            return false;
        }
        if offset == self.total_len {
            return true;
        }

        let run_index = self
            .run_starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1);
        self.runs.get(run_index).is_some_and(|run| {
            run.text
                .is_char_boundary(offset - self.run_starts[run_index])
        })
    }

    pub(crate) fn base_color(&self) -> fission_render::Color {
        self.base_color
    }

    pub(crate) fn slice_segment(
        &mut self,
        range: std::ops::Range<usize>,
        boundary_after: bool,
    ) -> Option<&RichLayoutInput> {
        if range.start > range.end || range.end > self.total_len {
            return None;
        }

        self.input.text.clear();
        self.input.styles.clear();
        self.input.inline_boxes.clear();
        self.input.text.reserve(range.len());

        let first_run = self
            .run_starts
            .partition_point(|start| *start <= range.start)
            .saturating_sub(1);
        for index in first_run..self.runs.len() {
            let run_start = self.run_starts[index];
            if run_start >= range.end {
                break;
            }
            let run_end = self.run_starts[index + 1];
            let overlap_start = run_start.max(range.start);
            let overlap_end = run_end.min(range.end);
            if overlap_start >= overlap_end {
                continue;
            }

            let local_start = overlap_start - range.start;
            let local_end = overlap_end - range.start;
            self.input.text.push_str(
                &self.runs[index].text[overlap_start - run_start..overlap_end - run_start],
            );
            self.input
                .styles
                .push((local_start..local_end, self.runs[index].style.clone()));
        }

        if boundary_after {
            let shaped_len = if self.input.text.ends_with("\r\n") {
                self.input.text.len() - 2
            } else if self.input.text.ends_with('\n') {
                self.input.text.len() - 1
            } else {
                self.input.text.len()
            };
            self.input.text.truncate(shaped_len);
            for (range, _) in &mut self.input.styles {
                range.start = range.start.min(shaped_len);
                range.end = range.end.min(shaped_len);
            }
            self.input
                .styles
                .retain(|(range, _)| range.start < range.end);
        }

        self.input.base_size = self.base_size;
        self.input.base_color = self.base_color;
        Some(&self.input)
    }
}

fn default_rich_text_style() -> (f32, fission_render::Color) {
    (
        14.0,
        fission_render::Color {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        },
    )
}

pub(crate) fn text_style_requires_rich_layout(style: &RenderTextStyle) -> bool {
    style.font_family.is_some()
        || style.font_weight != 400
        || style.font_style != IrFontStyle::Normal
        || style.line_height.is_some()
        || style.letter_spacing != 0.0
        || style.background_color.is_some()
        || style.typography != fission_ir::op::TextTypography::default()
}

fn parley_font_style(style: IrFontStyle) -> ParleyFontStyle {
    match style {
        IrFontStyle::Normal => ParleyFontStyle::Normal,
        IrFontStyle::Italic => ParleyFontStyle::Italic,
    }
}

pub(crate) fn typography_baseline_shift(
    typography: &fission_ir::op::TextTypography,
    ascent: f32,
    descent: f32,
    line_height: f32,
) -> f32 {
    let baseline = match typography.baseline {
        fission_ir::op::TextBaseline::Alphabetic => 0.0,
        fission_ir::op::TextBaseline::Ideographic => descent.max(0.0),
    };
    let leading = match typography.leading_distribution {
        fission_ir::op::TextLeadingDistribution::Even => 0.0,
        fission_ir::op::TextLeadingDistribution::Proportional => {
            let glyph_height = (ascent + descent).max(1.0);
            let extra = (line_height - glyph_height).max(0.0);
            extra * (descent / glyph_height - 0.5)
        }
    };
    baseline + leading
}

#[derive(Clone, Copy)]
struct CaretCluster {
    x: f32,
    advance: f32,
    block_min: f32,
    block_max: f32,
    is_rtl: bool,
    is_end_of_line: bool,
    is_soft_line_break: bool,
    is_hard_line_break: bool,
    previous_visual_start: Option<usize>,
    next_visual_start: Option<usize>,
}

fn cursor_rect_from_clusters(
    layout: &Layout<ParleyBrush>,
    index: usize,
    affinity: Affinity,
    clusters_by_start: &HashMap<usize, CaretCluster>,
    clusters_by_end: &HashMap<usize, CaretCluster>,
) -> (f32, f32, f32) {
    let downstream = clusters_by_start.get(&index).copied();
    let upstream = clusters_by_end.get(&index).copied();
    let affinity = if downstream.is_none() {
        // Parley's byte-index constructor uses upstream affinity at the end of
        // the text, regardless of the requested affinity.
        Affinity::Upstream
    } else if index == 0 {
        // There is no upstream caret at the start of the text.
        Affinity::Downstream
    } else {
        affinity
    };

    let (left, right) = match affinity {
        Affinity::Upstream => {
            if let Some(cluster) = upstream {
                if cluster.is_rtl {
                    (
                        cluster
                            .previous_visual_start
                            .and_then(|start| clusters_by_start.get(&start).copied()),
                        Some(cluster),
                    )
                } else {
                    (
                        Some(cluster),
                        cluster
                            .next_visual_start
                            .and_then(|start| clusters_by_start.get(&start).copied()),
                    )
                }
            } else if let Some(cluster) = downstream {
                if cluster.is_rtl {
                    (None, Some(cluster))
                } else {
                    (Some(cluster), None)
                }
            } else {
                (None, None)
            }
        }
        Affinity::Downstream => {
            if let Some(cluster) = downstream {
                if cluster.is_rtl {
                    (
                        Some(cluster),
                        cluster
                            .next_visual_start
                            .and_then(|start| clusters_by_start.get(&start).copied()),
                    )
                } else {
                    (
                        cluster
                            .previous_visual_start
                            .and_then(|start| clusters_by_start.get(&start).copied()),
                        Some(cluster),
                    )
                }
            } else if let Some(cluster) = upstream {
                if cluster.is_rtl {
                    (None, Some(cluster))
                } else {
                    (Some(cluster), None)
                }
            } else {
                (None, None)
            }
        }
    };

    match (left, right) {
        (Some(left), Some(right)) => {
            if left.is_end_of_line {
                if left.is_soft_line_break {
                    let (cluster, at_end) = if left.is_rtl && affinity == Affinity::Downstream
                        || !left.is_rtl && affinity == Affinity::Upstream
                    {
                        (left, true)
                    } else {
                        (right, false)
                    };
                    cluster_cursor_rect(cluster, at_end)
                } else {
                    cluster_cursor_rect(right, false)
                }
            } else {
                cluster_cursor_rect(left, true)
            }
        }
        (Some(left), None) if left.is_hard_line_break => last_line_cursor_rect(layout),
        (Some(left), _) => cluster_cursor_rect(left, true),
        (_, Some(right)) => cluster_cursor_rect(right, false),
        (None, None) => last_line_cursor_rect(layout),
    }
}

fn cluster_cursor_rect(cluster: CaretCluster, at_end: bool) -> (f32, f32, f32) {
    let x = cluster.x + if at_end { cluster.advance } else { 0.0 };
    (x, cluster.block_min, cluster.block_max)
}

fn cache_caret_cluster(cluster: &Cluster<'_, ParleyBrush>) -> CaretCluster {
    let line = cluster.line();
    let metrics = line.metrics();
    CaretCluster {
        x: cluster.visual_offset().unwrap_or_default(),
        advance: cluster.advance(),
        block_min: metrics.block_min_coord,
        block_max: metrics.block_max_coord,
        is_rtl: cluster.is_rtl(),
        is_end_of_line: cluster.is_end_of_line(),
        is_soft_line_break: cluster.is_soft_line_break(),
        is_hard_line_break: cluster.is_hard_line_break(),
        previous_visual_start: cluster
            .previous_visual()
            .map(|neighbor| neighbor.text_range().start),
        next_visual_start: cluster
            .next_visual()
            .map(|neighbor| neighbor.text_range().start),
    }
}

fn last_line_cursor_rect(layout: &Layout<ParleyBrush>) -> (f32, f32, f32) {
    layout
        .get(layout.len().saturating_sub(1))
        .map(|line| {
            let metrics = line.metrics();
            (
                metrics.offset,
                metrics.block_min_coord,
                metrics.block_max_coord,
            )
        })
        .unwrap_or_default()
}

pub struct VelloTextMeasurer {
    font_cx: Arc<Mutex<FontContext>>,
    layout_cx: Mutex<LayoutContext<ParleyBrush>>,
    // Simple cache for single-style text grouped by metrics key.
    simple_cache: Mutex<HashMap<(u32, Option<u32>), HashMap<String, Arc<Layout<ParleyBrush>>>>>,
    // Width-specific rich text layouts.
    rich_cache: Mutex<HashMap<RichCacheKey, Arc<Layout<ParleyBrush>>>>,
    // Shaped runs can be reused when intrinsic and constrained measurements ask
    // for the same text at different widths; only line breaking depends on width.
    rich_shape_cache: Mutex<HashMap<Arc<RichShapeKey>, Arc<Layout<ParleyBrush>>>>,
    default_family: String,
}

impl VelloTextMeasurer {
    pub fn new(font_cx: Arc<Mutex<FontContext>>) -> Self {
        Self {
            font_cx,
            layout_cx: Mutex::new(LayoutContext::new()),
            simple_cache: Mutex::new(HashMap::new()),
            rich_cache: Mutex::new(HashMap::new()),
            rich_shape_cache: Mutex::new(HashMap::new()),
            default_family: "system-ui".to_string(),
        }
    }

    pub fn new_with_default_family(
        font_cx: Arc<Mutex<FontContext>>,
        family: impl Into<String>,
    ) -> Self {
        Self {
            font_cx,
            layout_cx: Mutex::new(LayoutContext::new()),
            simple_cache: Mutex::new(HashMap::new()),
            rich_cache: Mutex::new(HashMap::new()),
            rich_shape_cache: Mutex::new(HashMap::new()),
            default_family: family.into(),
        }
    }

    pub fn font_cx(&self) -> Arc<Mutex<FontContext>> {
        self.font_cx.clone()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn default_font_family(&self) -> &str {
        &self.default_family
    }

    fn width_bits(width: Option<f32>) -> Option<u32> {
        width.map(|w| ((w * 4.0).round() / 4.0).to_bits())
    }

    /// Builds an authored font stack which always terminates in Fission's
    /// registered default face.
    ///
    /// Font selection must never turn missing application font data into
    /// missing text. The software renderer already falls back to its default
    /// face; keeping the same invariant here also makes a temporarily missing
    /// Web font a typography degradation instead of an invisible control.
    fn font_stack_with_default<'a>(
        &self,
        primary: Option<&'a str>,
        authored_fallbacks: impl IntoIterator<Item = &'a str>,
    ) -> String {
        let mut families = Vec::new();
        if let Some(primary) = primary.filter(|family| !family.trim().is_empty()) {
            families.push(primary.trim().to_string());
        }
        families.extend(
            authored_fallbacks
                .into_iter()
                .map(str::trim)
                .filter(|family| !family.is_empty())
                .map(ToOwned::to_owned),
        );
        if !families
            .iter()
            .any(|family| family.eq_ignore_ascii_case(&self.default_family))
        {
            families.push(self.default_family.clone());
        }
        families.join(", ")
    }

    fn inline_box_key(inline_box: &RichInlineBox) -> InlineBoxKey {
        InlineBoxKey {
            id: inline_box.id,
            index: inline_box.index,
            width_bits: inline_box.width.to_bits(),
            height_bits: inline_box.height.to_bits(),
        }
    }

    pub(crate) fn layout_measured_size(layout: &Layout<ParleyBrush>) -> (f32, f32) {
        let mut width = 0.0_f32;
        let height = layout.lines().fold(0.0_f32, |height, line| {
            let metrics = line.metrics();
            width = width.max((metrics.advance - metrics.trailing_whitespace).max(0.0));
            // The line box ends at its block end: the full line height when leading is
            // positive, or the glyph bottom when a small line height squeezes the glyphs.
            // Adding the line height to `baseline - ascent` counted the half-leading
            // above the text twice, so a label measured taller than its line and sat
            // high when centred, with the extra space below it.
            height.max(metrics.block_max_coord).max(1.0)
        });
        (width, height)
    }

    pub(crate) fn rich_layout_input_from_render_runs(
        runs: &[fission_render::TextRun],
    ) -> RichLayoutInput {
        let mut text = String::new();
        let mut styles = Vec::new();
        let mut inline_boxes = Vec::new();
        let mut start = 0usize;

        for run in runs {
            if run.text.is_empty() {
                if let Some(marker) = decode_inline_widget_marker(run.style.font_family.as_deref())
                {
                    inline_boxes.push(RichInlineBox {
                        id: marker.id,
                        index: start,
                        width: marker.width,
                        height: marker.height,
                    });
                }
                // Parley rejects empty style ranges. Empty inline markers are
                // represented by `inline_boxes` above; other empty runs have
                // no visible text to style, so omit them from the style table.
                continue;
            }

            text.push_str(&run.text);
            let end = start + run.text.len();
            styles.push((start..end, run.style.clone()));
            start = end;
        }

        let (base_size, base_color) =
            if let Some(first) = runs.iter().find(|run| !run.text.is_empty()) {
                (first.style.font_size, first.style.color)
            } else {
                (
                    14.0,
                    fission_render::Color {
                        r: 0,
                        g: 0,
                        b: 0,
                        a: 255,
                    },
                )
            };

        RichLayoutInput {
            text,
            base_size,
            base_color,
            styles,
            inline_boxes,
        }
    }

    fn rich_layout_input_from_ir_runs(runs: &[TextRun]) -> RichLayoutInput {
        let render_runs = runs
            .iter()
            .map(|run| fission_render::TextRun {
                text: run.text.clone(),
                style: RenderTextStyle {
                    font_size: run.style.font_size,
                    color: fission_render::Color {
                        r: run.style.color.r,
                        g: run.style.color.g,
                        b: run.style.color.b,
                        a: run.style.color.a,
                    },
                    underline: run.style.underline,
                    font_family: run.style.font_family.clone(),
                    locale: run.style.locale.clone(),
                    font_weight: run.style.font_weight,
                    font_style: run.style.font_style,
                    line_height: run.style.line_height,
                    letter_spacing: run.style.letter_spacing,
                    background_color: run.style.background_color.map(|c| fission_render::Color {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: c.a,
                    }),
                    typography: run.style.typography.clone(),
                },
            })
            .collect::<Vec<_>>();
        Self::rich_layout_input_from_render_runs(&render_runs)
    }

    pub fn get_layout(
        &self,
        text: &str,
        font_size: f32,
        width: Option<f32>,
    ) -> Arc<Layout<ParleyBrush>> {
        let start = Instant::now();
        let cache_key = (font_size.to_bits(), Self::width_bits(width));

        {
            let cache = self.simple_cache.lock().unwrap();
            if let Some(bucket) = cache.get(&cache_key) {
                if let Some(layout) = bucket.get(text) {
                    return layout.clone();
                }
            }
        }

        let mut font_cx = self.font_cx.lock().unwrap();
        let mut layout_cx = self.layout_cx.lock().unwrap();

        let mut builder = layout_cx.ranged_builder(&mut font_cx, text, 1.0, false);

        builder.push_default(StyleProperty::FontSize(font_size));
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(
            self.default_family.clone(),
        ))));

        let mut layout = builder.build(text);
        layout.break_all_lines(width);

        let layout_arc = Arc::new(layout);

        let mut cache = self.simple_cache.lock().unwrap();
        let total_entries: usize = cache.values().map(|bucket| bucket.len()).sum();
        if total_entries >= SIMPLE_CACHE_CAP {
            if let Some((_k, bucket)) = cache.iter_mut().find(|(_, bucket)| !bucket.is_empty()) {
                if let Some(first_key) = bucket.keys().next().cloned() {
                    bucket.remove(&first_key);
                }
            }
            cache.retain(|_, bucket| !bucket.is_empty());
        }
        cache
            .entry(cache_key)
            .or_default()
            .insert(text.to_string(), layout_arc.clone());

        let duration = start.elapsed().as_nanos() as u64;
        diag::emit(
            diag::DiagCategory::Paint,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::TextLayoutPerformance {
                text_len: text.len() as u32,
                is_rich: false,
                duration_ns: duration,
            },
        );

        layout_arc
    }

    pub(crate) fn hit_test_layout_impl(
        text: &str,
        layout: &Layout<ParleyBrush>,
        x: f32,
        y: f32,
    ) -> usize {
        let mut target_line: Option<(usize, usize)> = None;
        let mut best_distance = f32::INFINITY;

        for line in layout.lines() {
            let range = line.text_range();
            let metrics = line.metrics();
            let top = metrics.baseline - metrics.ascent;
            let bottom = metrics.baseline + metrics.descent;

            if y >= top && y <= bottom {
                target_line = Some((range.start, range.end));
                break;
            }

            let distance = if y < top { top - y } else { y - bottom };
            if distance < best_distance {
                best_distance = distance;
                target_line = Some((range.start, range.end));
            }
        }

        let Some((line_start, line_end)) = target_line else {
            return text.len();
        };

        if x <= 0.0 {
            return line_start;
        }

        let mut fallback_idx = line_start;

        for line in layout.lines() {
            let line_range = line.text_range();
            if line_range.start != line_start || line_range.end != line_end {
                continue;
            }

            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    let style_range = glyph_run.run().text_range();
                    let run_start = style_range.start.max(line_range.start);
                    let run_end = style_range.end.min(line_range.end);
                    if run_end <= run_start {
                        continue;
                    }

                    let mut cursor_x = glyph_run.offset();
                    if x <= cursor_x {
                        return run_start;
                    }

                    let mut idx = run_start;
                    for glyph in glyph_run.glyphs() {
                        if idx >= run_end {
                            break;
                        }
                        let mid = cursor_x + (glyph.advance * 0.5);
                        if x < mid {
                            return idx;
                        }
                        cursor_x += glyph.advance;
                        idx = Self::next_char_boundary(text, idx).min(run_end);
                    }

                    if x <= cursor_x {
                        return idx.min(run_end);
                    }

                    fallback_idx = run_end;
                }
            }
            break;
        }

        fallback_idx.min(text.len())
    }

    #[allow(dead_code)]
    pub(crate) fn hit_test_layout_index_at_point(
        text: &str,
        layout: &Layout<ParleyBrush>,
        x: f32,
        y: f32,
    ) -> Option<usize> {
        for line in layout.lines() {
            let metrics = line.metrics();
            let top = metrics.baseline - metrics.ascent;
            let bottom = metrics.baseline + metrics.descent;
            if y < top || y > bottom {
                continue;
            }

            let mut left = f32::INFINITY;
            let mut right = f32::NEG_INFINITY;
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(glyph_run) => {
                        left = left.min(glyph_run.offset());
                        right = right.max(glyph_run.offset() + glyph_run.advance());
                    }
                    PositionedLayoutItem::InlineBox(inline_box) => {
                        left = left.min(inline_box.x);
                        right = right.max(inline_box.x + inline_box.width);
                    }
                }
            }

            if !left.is_finite() || x < left || x > right {
                return None;
            }

            return Some(Self::hit_test_layout_impl(text, layout, x, y));
        }

        None
    }

    fn next_char_boundary(text: &str, idx: usize) -> usize {
        if idx >= text.len() {
            return text.len();
        }
        let mut iter = text[idx..].char_indices();
        let _ = iter.next();
        if let Some((next_off, _)) = iter.next() {
            idx + next_off
        } else {
            text.len()
        }
    }

    fn prev_char_boundary(text: &str, idx: usize) -> usize {
        if idx == 0 || idx > text.len() {
            return 0;
        }
        let mut prev = 0usize;
        for (offset, _) in text[..idx].char_indices() {
            prev = offset;
        }
        prev
    }

    pub(crate) fn layout_rich(
        &self,
        text: &str,
        base_size: f32,
        base_color: fission_render::Color,
        styles: &[(std::ops::Range<usize>, RenderTextStyle)],
        inline_boxes: &[RichInlineBox],
        width: Option<f32>,
    ) -> Arc<Layout<ParleyBrush>> {
        let start = Instant::now();
        // Parley requires every emitted style run to cover at least one byte.
        // Empty rich-text runs are useful for representing an empty caret
        // continuation, but their style has no text to affect and must not be
        // forwarded as a zero-length range.
        let non_empty_styles = styles.iter().filter(|(range, _)| range.start < range.end);
        let mut typography_key_cache =
            HashMap::<u64, Vec<(fission_ir::op::TextTypography, TypographyKey)>>::new();
        let style_keys: Vec<RichStyleKey> = non_empty_styles
            .clone()
            .map(|(r, s)| RichStyleKey {
                range: r.clone(),
                font_size_bits: s.font_size.to_bits(),
                color_rgba: [s.color.r, s.color.g, s.color.b, s.color.a],
                underline: s.underline,
                font_family: s.font_family.clone(),
                locale: s.locale.clone(),
                font_weight: s.font_weight,
                font_style: s.font_style,
                line_height_bits: s.line_height.map(f32::to_bits),
                letter_spacing_bits: s.letter_spacing.to_bits(),
                background_color: s.background_color.map(|c| [c.r, c.g, c.b, c.a]),
                typography: intern_typography_key(&s.typography, &mut typography_key_cache),
            })
            .collect();
        let inline_box_keys = inline_boxes
            .iter()
            .map(Self::inline_box_key)
            .collect::<Vec<_>>();

        let shape_key = Arc::new(RichShapeKey {
            text: text.to_string(),
            base_size_bits: base_size.to_bits(),
            base_color_rgba: [base_color.r, base_color.g, base_color.b, base_color.a],
            styles: style_keys,
            inline_boxes: inline_box_keys,
        });
        let cache_key = RichCacheKey {
            shape: shape_key.clone(),
            width_bits: Self::width_bits(width),
        };

        {
            let cache = self.rich_cache.lock().unwrap();
            if let Some(layout) = cache.get(&cache_key) {
                emit_text_layout_performance(text.len(), true, start);
                return layout.clone();
            }
        }

        let cached_shape = {
            self.rich_shape_cache
                .lock()
                .unwrap()
                .get(&shape_key)
                .cloned()
        };
        let shaped_layout = if let Some(layout) = cached_shape {
            layout
        } else {
            let mut font_cx = self.font_cx.lock().unwrap();
            let mut layout_cx = self.layout_cx.lock().unwrap();

            // Another caller may have shaped this text while this one waited
            // for the shared Parley contexts.
            let cached_shape = {
                self.rich_shape_cache
                    .lock()
                    .unwrap()
                    .get(&shape_key)
                    .cloned()
            };
            if let Some(layout) = cached_shape {
                layout
            } else {
                let mut builder = layout_cx.ranged_builder(&mut font_cx, text, 1.0, false);
                builder.push_default(StyleProperty::FontSize(base_size));
                builder.push_default(StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(
                    self.default_family.clone(),
                ))));
                let brush = ParleyBrush([base_color.r, base_color.g, base_color.b, base_color.a]);
                builder.push_default(StyleProperty::Brush(brush));
                for inline_box in inline_boxes {
                    builder.push_inline_box(InlineBox {
                        kind: InlineBoxKind::InFlow,
                        id: inline_box.id,
                        index: inline_box.index,
                        width: inline_box.width,
                        height: inline_box.height,
                    });
                }

                for (range, style) in non_empty_styles {
                    let brush =
                        ParleyBrush([style.color.r, style.color.g, style.color.b, style.color.a]);
                    builder.push(StyleProperty::Brush(brush), range.clone());
                    builder.push(StyleProperty::FontSize(style.font_size), range.clone());
                    if style.font_family.is_some() || !style.typography.font_fallback.is_empty() {
                        let stack = self.font_stack_with_default(
                            style.font_family.as_deref(),
                            style.typography.font_fallback.iter().map(String::as_str),
                        );
                        builder.push(
                            StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(stack))),
                            range.clone(),
                        );
                    }
                    if let Some(locale) = &style.locale {
                        builder.push(
                            StyleProperty::Locale(Language::parse(locale).ok()),
                            range.clone(),
                        );
                    }
                    builder.push(
                        StyleProperty::FontWeight(FontWeight::new(style.font_weight as f32)),
                        range.clone(),
                    );
                    builder.push(
                        StyleProperty::FontStyle(parley_font_style(style.font_style)),
                        range.clone(),
                    );
                    if let Some(line_height) = style.line_height {
                        builder.push(
                            StyleProperty::LineHeight(LineHeight::Absolute(line_height)),
                            range.clone(),
                        );
                    }
                    if style.letter_spacing != 0.0 {
                        builder.push(
                            StyleProperty::LetterSpacing(style.letter_spacing),
                            range.clone(),
                        );
                    }
                    if style.typography.word_spacing != 0.0 {
                        builder.push(
                            StyleProperty::WordSpacing(style.typography.word_spacing),
                            range.clone(),
                        );
                    }
                    let (word_break, overflow_wrap) = match style.typography.line_break {
                        fission_ir::op::TextLineBreakPolicy::Auto
                        | fission_ir::op::TextLineBreakPolicy::Normal => {
                            (WordBreak::Normal, OverflowWrap::Normal)
                        }
                        fission_ir::op::TextLineBreakPolicy::Strict => {
                            (WordBreak::KeepAll, OverflowWrap::Normal)
                        }
                        fission_ir::op::TextLineBreakPolicy::Loose => {
                            (WordBreak::Normal, OverflowWrap::Anywhere)
                        }
                        fission_ir::op::TextLineBreakPolicy::Anywhere => {
                            (WordBreak::BreakAll, OverflowWrap::Anywhere)
                        }
                    };
                    builder.push(StyleProperty::WordBreak(word_break), range.clone());
                    builder.push(
                        StyleProperty::OverflowWrap(
                            if matches!(
                                style.typography.hyphenation,
                                fission_ir::op::TextHyphenation::Auto
                            ) && overflow_wrap == OverflowWrap::Normal
                            {
                                OverflowWrap::BreakWord
                            } else {
                                overflow_wrap
                            },
                        ),
                        range.clone(),
                    );
                    if style.underline || style.typography.decoration.lines.underline {
                        builder.push(StyleProperty::Underline(true), range.clone());
                    }
                    if style.typography.decoration.lines.line_through {
                        builder.push(StyleProperty::Strikethrough(true), range.clone());
                    }
                    if let Some(thickness) = style.typography.decoration.thickness {
                        if style.underline || style.typography.decoration.lines.underline {
                            builder
                                .push(StyleProperty::UnderlineSize(Some(thickness)), range.clone());
                        }
                        if style.typography.decoration.lines.line_through {
                            builder.push(
                                StyleProperty::StrikethroughSize(Some(thickness)),
                                range.clone(),
                            );
                        }
                    }
                    if let Some(color) = style.typography.decoration.color {
                        let brush = ParleyBrush([color.r, color.g, color.b, color.a]);
                        if style.underline || style.typography.decoration.lines.underline {
                            builder.push(
                                StyleProperty::UnderlineBrush(Some(brush.clone())),
                                range.clone(),
                            );
                        }
                        if style.typography.decoration.lines.line_through {
                            builder.push(
                                StyleProperty::StrikethroughBrush(Some(brush)),
                                range.clone(),
                            );
                        }
                    }
                    if !style.typography.font_features.is_empty() {
                        let source = style
                            .typography
                            .font_features
                            .iter()
                            .map(|feature| format!("'{}' {}", feature.tag, feature.value))
                            .collect::<Vec<_>>()
                            .join(", ");
                        builder.push(
                            StyleProperty::FontFeatures(FontFeatures::Source(Cow::Owned(source))),
                            range.clone(),
                        );
                    }
                    if !style.typography.font_variations.is_empty() {
                        let source = style
                            .typography
                            .font_variations
                            .iter()
                            .map(|variation| format!("'{}' {}", variation.axis, variation.value))
                            .collect::<Vec<_>>()
                            .join(", ");
                        builder.push(
                            StyleProperty::FontVariations(FontVariations::Source(Cow::Owned(
                                source,
                            ))),
                            range.clone(),
                        );
                    }
                }

                let mut layout = builder.build(text);
                // Shape independent of the wrapping constraint. A later
                // intrinsic or bounded measurement can clone this shaped data
                // and only recompute its line breaks.
                layout.break_all_lines(None);
                let layout = Arc::new(layout);
                let mut cache = self.rich_shape_cache.lock().unwrap();
                if cache.len() >= RICH_SHAPE_CACHE_CAP {
                    if let Some(first_key) = cache.keys().next().cloned() {
                        cache.remove(&first_key);
                    }
                }
                cache.insert(shape_key.clone(), layout.clone());
                layout
            }
        };

        let layout_arc = if width.is_none() {
            shaped_layout
        } else {
            let mut layout = (*shaped_layout).clone();
            layout.break_all_lines(width);
            Arc::new(layout)
        };

        {
            let mut cache = self.rich_cache.lock().unwrap();
            if cache.len() >= RICH_CACHE_CAP {
                if let Some(first_key) = cache.keys().next().cloned() {
                    cache.remove(&first_key);
                }
            }
            cache.insert(cache_key, layout_arc.clone());
        }

        emit_text_layout_performance(text.len(), true, start);

        layout_arc
    }
}

fn upsert_resolved_action(actions: &mut Vec<ActionEntry>, action: ActionEntry) {
    actions.retain(|entry| entry.trigger != action.trigger);
    actions.push(action);
}

fn annotation_contains_index(text: &str, annotation: &RichTextAnnotation, idx: usize) -> bool {
    if annotation.range.start >= annotation.range.end {
        return false;
    }
    if annotation.range.contains(&idx) {
        return true;
    }
    if idx == annotation.range.end {
        let prev = VelloTextMeasurer::prev_char_boundary(text, idx);
        return prev >= annotation.range.start && prev < annotation.range.end;
    }
    false
}

pub(crate) fn resolve_rich_text_annotation_at_index(
    text: &str,
    annotations: &[RichTextAnnotation],
    idx: usize,
) -> Option<RichTextAnnotation> {
    let mut matches = annotations
        .iter()
        .filter(|annotation| annotation_contains_index(text, annotation, idx))
        .collect::<Vec<_>>();
    if matches.is_empty() {
        return None;
    }

    matches.sort_by(|left, right| {
        let left_len = left.range.end.saturating_sub(left.range.start);
        let right_len = right.range.end.saturating_sub(right.range.start);
        right_len
            .cmp(&left_len)
            .then_with(|| left.range.start.cmp(&right.range.start))
    });

    let mut resolved = RichTextAnnotation {
        range: matches.last().expect("matched annotation").range.clone(),
        semantics_label: None,
        semantics_identifier: None,
        spell_out: None,
        mouse_cursor: None,
        actions: Vec::new(),
        hyperlink: None,
    };

    for annotation in matches {
        if annotation.semantics_label.is_some() {
            resolved.semantics_label = annotation.semantics_label.clone();
        }
        if annotation.semantics_identifier.is_some() {
            resolved.semantics_identifier = annotation.semantics_identifier.clone();
        }
        if annotation.spell_out.is_some() {
            resolved.spell_out = annotation.spell_out;
        }
        if annotation.mouse_cursor.is_some() {
            resolved.mouse_cursor = annotation.mouse_cursor;
        }
        if annotation.hyperlink.is_some() {
            resolved.hyperlink = annotation.hyperlink.clone();
        }
        for action in &annotation.actions {
            upsert_resolved_action(&mut resolved.actions, action.clone());
        }
    }

    Some(resolved)
}

impl TextMeasurer for VelloTextMeasurer {
    fn measure(&self, text: &str, font_size: f32, available_width: Option<f32>) -> (f32, f32) {
        let layout = self.get_layout(text, font_size, available_width);
        Self::layout_measured_size(&layout)
    }

    fn measure_rich_text(&self, runs: &[TextRun], available_width: Option<f32>) -> (f32, f32) {
        if runs.is_empty() {
            return (0.0, 0.0);
        }

        let start = Instant::now();
        let rich = Self::rich_layout_input_from_ir_runs(runs);
        let layout = self.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            available_width,
        );

        let duration = start.elapsed().as_nanos() as u64;
        diag::emit(
            diag::DiagCategory::Paint,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::TextLayoutPerformance {
                text_len: rich.text.len() as u32,
                is_rich: true,
                duration_ns: duration,
            },
        );

        Self::layout_measured_size(&layout)
    }

    fn layout_rich_text(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
    ) -> RichTextLayoutInfo {
        if runs.is_empty() {
            return RichTextLayoutInfo {
                width: 0.0,
                height: 0.0,
                inline_boxes: Vec::new(),
            };
        }

        let rich = Self::rich_layout_input_from_ir_runs(runs);
        let layout = self.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            available_width,
        );
        let mut inline_boxes = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(inline_box) = item {
                    inline_boxes.push(RichTextInlineBox {
                        id: inline_box.id,
                        x: inline_box.x,
                        y: inline_box.y,
                        width: inline_box.width,
                        height: inline_box.height,
                    });
                }
            }
        }

        let (width, height) = Self::layout_measured_size(&layout);
        RichTextLayoutInfo {
            width,
            height,
            inline_boxes,
        }
    }

    fn resolve_rich_text(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
    ) -> ResolvedParagraphLayout {
        if runs.is_empty() {
            return ResolvedParagraphLayout::empty(available_width);
        }

        let rich = Self::rich_layout_input_from_ir_runs(runs);
        let layout = self.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            available_width,
        );
        resolution::resolve_layout(&rich, &layout, available_width)
    }

    fn resolve_rich_text_with_paragraph_style(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
        style: fission_ir::op::TextParagraphLayoutStyle,
    ) -> ResolvedParagraphLayout {
        resolution::resolve_styled_paragraph(self, runs, available_width, style)
    }

    fn hit_test_rich(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
        x: f32,
        y: f32,
    ) -> usize {
        if runs.is_empty() {
            return 0;
        }

        // When all runs share the same style, the renderer takes a fast-path
        // through `get_layout()` (the simple/plain cache).  We must do the same
        // here so we look up the SAME cached Parley Layout the renderer painted
        // with, rather than creating a separate entry in the rich cache.
        if let Some(first) = runs.first() {
            let has_inline_boxes = runs.iter().any(|run| {
                run.text.is_empty()
                    && decode_inline_widget_marker(run.style.font_family.as_deref()).is_some()
            });
            if runs.iter().all(|r| r.style == first.style)
                && !has_inline_boxes
                && !text_style_requires_rich_layout(&RenderTextStyle {
                    font_size: first.style.font_size,
                    color: fission_render::Color {
                        r: first.style.color.r,
                        g: first.style.color.g,
                        b: first.style.color.b,
                        a: first.style.color.a,
                    },
                    underline: first.style.underline,
                    font_family: first.style.font_family.clone(),
                    locale: first.style.locale.clone(),
                    font_weight: first.style.font_weight,
                    font_style: first.style.font_style,
                    line_height: first.style.line_height,
                    letter_spacing: first.style.letter_spacing,
                    background_color: first.style.background_color.map(|c| fission_render::Color {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: c.a,
                    }),
                    typography: first.style.typography.clone(),
                })
            {
                let mut full_text = String::new();
                for run in runs {
                    full_text.push_str(&run.text);
                }
                let layout = self.get_layout(&full_text, first.style.font_size, available_width);
                return Self::hit_test_layout_impl(&full_text, &layout, x, y);
            }
        }

        // Multi-style path: build the same rich layout the renderer uses.
        let rich = Self::rich_layout_input_from_ir_runs(runs);
        let layout = self.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            available_width,
        );

        // Reuse the same hit-test logic as plain text but on the rich layout
        Self::hit_test_layout_impl(&rich.text, &layout, x, y)
    }

    fn resolve_rich_text_annotation_at_point(
        &self,
        runs: &[TextRun],
        available_width: Option<f32>,
        x: f32,
        y: f32,
        _paragraph_style: TextParagraphStyle,
        annotations: &[RichTextAnnotation],
    ) -> Option<RichTextAnnotation> {
        if annotations.is_empty() || runs.is_empty() {
            return None;
        }

        let rich = Self::rich_layout_input_from_ir_runs(runs);
        let layout = self.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            available_width,
        );
        let idx = Self::hit_test_layout_impl(&rich.text, &layout, x, y);
        resolve_rich_text_annotation_at_index(&rich.text, annotations, idx)
    }

    fn hit_test(
        &self,
        text: &str,
        font_size: f32,
        available_width: Option<f32>,
        x: f32,
        y: f32,
    ) -> usize {
        if text.is_empty() {
            return 0;
        }
        let layout = self.get_layout(text, font_size, available_width);
        Self::hit_test_layout_impl(text, &layout, x, y)
    }

    /// Shared hit-test logic over any parley Layout (plain or rich).
    // hit_test_layout_impl is in impl VelloTextMeasurer (inherent block)

    fn get_line_metrics(
        &self,
        text: &str,
        font_size: f32,
        available_width: Option<f32>,
    ) -> Vec<LineMetric> {
        let layout = self.get_layout(text, font_size, available_width);
        layout
            .lines()
            .map(|line| {
                let metrics = line.metrics();
                LineMetric {
                    start_index: line.text_range().start,
                    end_index: line.text_range().end,
                    baseline: metrics.baseline,
                    height: metrics.line_height,
                    width: metrics.advance,
                }
            })
            .collect()
    }

    fn get_caret_position(
        &self,
        text: &str,
        font_size: f32,
        available_width: Option<f32>,
        caret_index: usize,
    ) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }

        let layout = self.get_layout(text, font_size, available_width);
        let idx = caret_index.min(text.len());
        let line_count = layout.lines().count();

        for (line_idx, line) in layout.lines().enumerate() {
            let line_range = line.text_range();
            let is_last_line = line_idx + 1 == line_count;
            if !((idx >= line_range.start && idx < line_range.end)
                || (is_last_line && idx == line_range.end))
            {
                continue;
            }

            let mut x_pos = 0.0;
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    let style_range = glyph_run.run().text_range();
                    let run_start = style_range.start.max(line_range.start);
                    let run_end = style_range.end.min(line_range.end);
                    if run_end <= run_start {
                        continue;
                    }

                    if idx < run_start {
                        break;
                    }

                    if idx >= run_start && idx <= run_end {
                        let mut local_x = glyph_run.offset();
                        let mut current = run_start;
                        for glyph in glyph_run.glyphs() {
                            if current >= idx || current >= run_end {
                                break;
                            }
                            local_x += glyph.advance;
                            current = Self::next_char_boundary(text, current).min(run_end);
                        }
                        x_pos = local_x;
                        break;
                    }

                    x_pos = glyph_run.offset() + glyph_run.advance();
                }
            }

            return (x_pos, line.metrics().baseline);
        }

        (0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_ir::op::{encode_inline_widget_marker, Color, FontStyle, TextStyle};
    use fission_layout::TextMeasurer;
    use parley::layout::Cursor;

    fn measurer() -> VelloTextMeasurer {
        VelloTextMeasurer::new(Arc::new(Mutex::new(FontContext::new())))
    }

    fn render_run(text: &str, color: fission_render::Color) -> fission_render::TextRun {
        fission_render::TextRun {
            text: text.to_owned(),
            style: RenderTextStyle {
                font_size: 14.0,
                color,
                underline: false,
                font_family: None,
                locale: None,
                font_weight: 400,
                font_style: IrFontStyle::Normal,
                line_height: None,
                letter_spacing: 0.0,
                background_color: None,
                typography: Default::default(),
            },
        }
    }

    #[test]
    fn render_run_slicer_keeps_utf8_boundaries_styles_and_newline_trimming() {
        let first = render_run(
            "alpha\né\n",
            fission_render::Color {
                r: 10,
                g: 20,
                b: 30,
                a: 255,
            },
        );
        let second = render_run(
            "tail",
            fission_render::Color {
                r: 40,
                g: 50,
                b: 60,
                a: 255,
            },
        );
        let runs = [first, second];
        let mut slicer = RenderTextRunSlicer::new(&runs).expect("ordinary text runs");

        assert_eq!(slicer.total_len(), "alpha\né\ntail".len());
        assert!(slicer.is_char_boundary("alpha\n".len()));
        assert!(!slicer.is_char_boundary("alpha\n".len() + 1));

        let first_line = slicer
            .slice_segment(0.."alpha\n".len(), true)
            .expect("first line slice");
        assert_eq!(first_line.text, "alpha");
        assert_eq!(first_line.styles.len(), 1);
        assert_eq!(first_line.styles[0].0, 0.."alpha".len());
        assert!(first_line.inline_boxes.is_empty());

        let second_line = slicer
            .slice_segment("alpha\n".len().."alpha\né\n".len(), true)
            .expect("UTF-8 line slice");
        assert_eq!(second_line.text, "é");
        assert_eq!(second_line.styles.len(), 1);
        assert_eq!(second_line.styles[0].0, 0.."é".len());

        let final_line = slicer
            .slice_segment("alpha\né\n".len()..slicer.total_len(), false)
            .expect("final line slice");
        assert_eq!(final_line.text, "tail");
        assert_eq!(final_line.styles.len(), 1);
        assert_eq!(final_line.styles[0].0, 0.."tail".len());
    }

    #[test]
    fn typography_key_cache_reuses_repeated_values_without_merging_distinct_styles() {
        let mut cache = HashMap::new();
        let typography = fission_ir::op::TextTypography::default();
        let first = intern_typography_key(&typography, &mut cache);
        let repeated = intern_typography_key(&typography, &mut cache);
        assert_eq!(first, repeated);
        assert!(Arc::ptr_eq(&first.debug, &repeated.debug));

        let distinct_typography = fission_ir::op::TextTypography {
            baseline: fission_ir::op::TextBaseline::Ideographic,
            ..typography
        };
        let distinct = intern_typography_key(&distinct_typography, &mut cache);
        assert_ne!(first, distinct);
    }

    fn text_run(text: &str, font_size: f32, line_height: f32) -> TextRun {
        TextRun {
            text: text.to_string(),
            style: TextStyle {
                font_size,
                color: Color::BLACK,
                underline: false,
                font_family: None,
                locale: None,
                font_weight: 800,
                font_style: FontStyle::Normal,
                line_height: Some(line_height),
                letter_spacing: 0.0,
                background_color: None,
                typography: Default::default(),
            },
        }
    }

    #[test]
    fn positioned_glyph_text_ranges_do_not_repeat_adjacent_style_segments() {
        let measurer = measurer();
        for (first, second) in [("Hello", " world"), ("مرحبا", " بكم")] {
            let mut second_run = text_run(second, 18.0, 24.0);
            second_run.style.color = Color {
                r: 200,
                g: 20,
                b: 10,
                a: 255,
            };
            second_run.style.underline = true;
            let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[
                text_run(first, 18.0, 24.0),
                second_run,
            ]);
            let layout = measurer.layout_rich(
                &rich.text,
                rich.base_size,
                rich.base_color,
                &rich.styles,
                &rich.inline_boxes,
                None,
            );
            let mut covered = Vec::new();
            for line in layout.lines() {
                for item in line.items() {
                    if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                        let range =
                            glyph_run_text_range(&glyph_run).expect("positioned text range");
                        let boundary = first.len();
                        assert!(
                            range.end <= boundary || range.start >= boundary,
                            "one style segment must not include its neighbour: {range:?}"
                        );
                        covered.push(range);
                    }
                }
            }
            covered.sort_by_key(|range| range.start);
            assert_eq!(
                covered
                    .iter()
                    .map(|range| &rich.text[range.clone()])
                    .collect::<String>(),
                rich.text
            );
        }
    }

    #[test]
    fn empty_rich_text_run_does_not_create_an_empty_parley_style_range() {
        let measurer = measurer();
        let mut continuation = text_run("", 18.0, 24.0);
        continuation.style.font_weight = 700;

        // Empty continuation runs are valid rich-text input. They carry the
        // active paragraph style even though there are no bytes to style.
        // Keep real text in the paragraph so Parley's style-run analysis runs.
        let (width, height) =
            measurer.measure_rich_text(&[text_run("First", 18.0, 24.0), continuation], None);

        assert!(width.is_finite());
        assert!(height.is_finite());
        assert_eq!(
            (width, height),
            measurer.measure_rich_text(&[text_run("First", 18.0, 24.0)], None),
            "an empty styled run must not affect paragraph geometry"
        );
    }

    #[test]
    fn rich_text_layout_skips_empty_non_inline_runs() {
        let measurer = measurer();
        let mut empty_run = text_run("", 14.0, 20.0);
        empty_run.style.underline = true;
        let runs = [
            text_run("before", 14.0, 20.0),
            empty_run,
            text_run(" after", 14.0, 20.0),
        ];

        let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&runs);
        assert_eq!(rich.text, "before after");
        assert_eq!(rich.styles.len(), 2);
        assert!(rich.styles.iter().all(|(range, _)| range.start < range.end));

        let resolved = measurer.resolve_rich_text(&runs, Some(180.0));
        assert!(!resolved.lines.is_empty());
    }

    #[test]
    fn a_single_line_measures_its_line_height_not_extra_leading() {
        let measurer = measurer();

        // A roomy line height: the box is exactly the line, so a centred label is centred.
        let (_, roomy) = measurer.measure_rich_text(&[text_run("Medium", 14.0, 20.0)], None);
        assert!(
            (roomy - 20.0).abs() < 0.01,
            "a 20px line measured {roomy}px; half the leading was counted twice"
        );

        // A squeezed line height still covers the glyphs so they are not clipped.
        let squeezed_run = text_run("Medium", 14.0, 10.0);
        let (_, squeezed) = measurer.measure_rich_text(&[squeezed_run], None);
        assert!(
            squeezed > 10.0,
            "glyphs overflowed a squeezed line: {squeezed}px"
        );
    }

    #[test]
    fn rich_text_measurement_height_tracks_wrapped_lines() {
        let measurer = measurer();
        let runs = vec![text_run("Capability-driven field service", 22.0, 28.0)];

        let (_, one_line_height) = measurer.measure_rich_text(&runs, None);
        let (wrapped_width, wrapped_height) = measurer.measure_rich_text(&runs, Some(170.0));

        assert!(wrapped_width <= 170.5);
        assert!(
            wrapped_height > one_line_height * 1.5,
            "wrapped text should report multi-line height; one_line={one_line_height}, wrapped={wrapped_height}"
        );
    }

    #[test]
    fn rich_layout_reuses_shaping_when_only_the_wrap_width_changes() {
        let measurer = measurer();
        let runs = vec![text_run(
            "A field service team keeps each technician's work in one clear timeline.",
            18.0,
            24.0,
        )];
        let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&runs);

        let natural = measurer.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            None,
        );
        let shape_key = measurer
            .rich_shape_cache
            .lock()
            .unwrap()
            .keys()
            .next()
            .cloned()
            .expect("unwrapped rich text should be cached");
        let wrapped = measurer.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            Some(200.0),
        );
        let width_first = VelloTextMeasurer::new(Arc::new(Mutex::new(FontContext::new())));
        let independently_wrapped = width_first.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            Some(200.0),
        );

        assert!(wrapped.len() > natural.len());
        assert!(wrapped.width() <= 200.5);
        assert_eq!(wrapped.len(), independently_wrapped.len());
        assert!((wrapped.width() - independently_wrapped.width()).abs() < 0.01);
        assert!((wrapped.height() - independently_wrapped.height()).abs() < 0.01);
        assert_eq!(measurer.rich_shape_cache.lock().unwrap().len(), 1);
        assert_eq!(measurer.rich_cache.lock().unwrap().len(), 2);
        assert!(Arc::ptr_eq(
            &shape_key,
            measurer
                .rich_shape_cache
                .lock()
                .unwrap()
                .keys()
                .next()
                .unwrap()
        ));
    }

    #[test]
    fn bounded_short_text_reports_content_width_instead_of_constraint_width() {
        let measurer = measurer();
        let intrinsic = measurer.measure("JD", 16.0, None).0;
        let bounded = measurer.measure("JD", 16.0, Some(80.0)).0;

        assert!((bounded - intrinsic).abs() < 0.5);
        assert!(bounded < 80.0);
    }

    #[test]
    fn authored_font_stack_always_ends_with_the_registered_default() {
        let measurer = VelloTextMeasurer::new_with_default_family(
            Arc::new(Mutex::new(FontContext::new())),
            "Fission Default",
        );

        assert_eq!(
            measurer.font_stack_with_default(Some("Inter"), ["Arial", "sans-serif"]),
            "Inter, Arial, sans-serif, Fission Default"
        );
        assert_eq!(
            measurer.font_stack_with_default(Some("Fission Default"), std::iter::empty()),
            "Fission Default"
        );
    }

    #[test]
    fn missing_authored_family_falls_back_instead_of_producing_blank_text() {
        let measurer = measurer();
        let mut run = text_run("123456", 42.0, 52.0);
        run.style.font_family = Some("Definitely Missing Verification Font".into());
        run.style.letter_spacing = 22.0;

        let resolved = measurer.resolve_rich_text(&[run], Some(360.0));

        assert!(!resolved.glyphs.is_empty());
        assert!(resolved.size.width > 0.0);
        assert!(resolved.size.height > 0.0);
    }

    #[test]
    fn resolved_paragraph_owns_wrapping_lines_for_unicode_and_bidi_text() {
        let measurer = measurer();
        let text = "English العربية cafe\u{301} 👩🏽‍💻 עברית";
        let runs = vec![text_run(text, 18.0, 24.0)];

        let resolved = measurer.resolve_rich_text(&runs, Some(120.0));

        assert_eq!(resolved.constraint_width, Some(120.0));
        assert!(resolved.lines.len() > 1);
        assert!(resolved.size.width <= 120.5);
        assert!(!resolved.clusters.is_empty());
        assert!(!resolved.glyphs.is_empty());
        assert!(resolved
            .glyphs
            .iter()
            .all(|glyph| glyph.cluster_index < resolved.clusters.len()));
        assert_eq!(resolved.selection_boxes.len(), resolved.clusters.len());
        assert!(resolved.clusters.iter().any(|cluster| cluster.is_rtl));
        assert!(resolved
            .clusters
            .iter()
            .all(|cluster| text.is_char_boundary(cluster.start_index)
                && text.is_char_boundary(cluster.end_index)));
        assert!(resolved.caret(0, false).is_some());
        assert!(resolved.caret(text.len(), true).is_some());
        let arabic = text.find("العربية").unwrap();
        let arabic_end = arabic + "العربية".len();
        assert!(!resolved.selection_rects(arabic, arabic_end).is_empty());
        let first_cluster = resolved.clusters[0];
        let hit = resolved.hit_test(LayoutPoint::new(
            first_cluster.rect.x() + first_cluster.rect.width() * 0.25,
            first_cluster.rect.y() + first_cluster.rect.height() * 0.5,
        ));
        assert!(text.is_char_boundary(hit));
        for line in &resolved.lines {
            assert!(text.is_char_boundary(line.start_index));
            assert!(text.is_char_boundary(line.end_index));
            assert!(line.start_index <= line.end_index);
            assert!(line.height > 0.0);
        }
    }

    #[test]
    fn fast_rich_text_caret_geometry_matches_parley_for_wrapped_unicode() {
        let measurer = measurer();
        let text = "A paragraph wraps here; cafe\u{301} 👩🏽‍💻\nمرحبا بالعالم; עברית";
        let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[text_run(text, 18.0, 24.0)]);
        let layout = measurer.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            Some(110.0),
        );
        let mut clusters_by_start = HashMap::new();
        let mut clusters_by_end = HashMap::new();
        let mut caret_indices = vec![0, text.len()];
        for line in layout.lines() {
            for run in line.runs() {
                for cluster in run.visual_clusters() {
                    let range = cluster.text_range();
                    caret_indices.extend([range.start, range.end]);
                    let caret_cluster = cache_caret_cluster(&cluster);
                    clusters_by_start.insert(range.start, caret_cluster);
                    clusters_by_end.insert(range.end, caret_cluster);
                }
            }
        }
        caret_indices.sort_unstable();
        caret_indices.dedup();

        for index in caret_indices {
            for affinity in [Affinity::Downstream, Affinity::Upstream] {
                let actual = cursor_rect_from_clusters(
                    &layout,
                    index,
                    affinity,
                    &clusters_by_start,
                    &clusters_by_end,
                );
                let expected =
                    Cursor::from_byte_index(&layout, index, affinity).geometry(&layout, 0.0);
                assert!(
                    (actual.0 - expected.x0 as f32).abs() < 0.01
                        && (actual.1 - expected.y0 as f32).abs() < 0.01
                        && (actual.2 - expected.y1 as f32).abs() < 0.01,
                    "caret geometry differs at byte {index} with {affinity:?}: fast={actual:?}, Parley=({}, {}, {})",
                    expected.x0,
                    expected.y0,
                    expected.y1,
                );
            }
        }
    }

    #[test]
    fn resolved_paragraph_contains_inline_placement_from_the_shaped_layout() {
        let mut marker = text_run("", 16.0, 20.0);
        marker.style.font_family = Some(encode_inline_widget_marker(42, 36.0, 18.0));
        let runs = vec![
            text_run("before ", 16.0, 20.0),
            marker,
            text_run(" after", 16.0, 20.0),
        ];

        let resolved = measurer().resolve_rich_text(&runs, Some(180.0));

        assert_eq!(resolved.inline_boxes.len(), 1);
        assert_eq!(resolved.inline_boxes[0].id, 42);
        assert_eq!(resolved.inline_boxes[0].width, 36.0);
        assert!(resolved.size.height >= 18.0);
    }

    #[test]
    fn word_spacing_participates_in_measurement_and_cache_identity() {
        let measurer = measurer();
        let base = vec![text_run("one two three", 18.0, 24.0)];
        let mut spaced = base.clone();
        spaced[0].style.typography.word_spacing = 8.0;

        let base_width = measurer.resolve_rich_text(&base, None).size.width;
        let spaced_width = measurer.resolve_rich_text(&spaced, None).size.width;

        assert!(spaced_width > base_width + 10.0);
    }

    #[test]
    fn declared_line_break_and_hyphenation_policies_change_native_wrapping() {
        let measurer = measurer();
        let normal = text_run("pneumonoultramicroscopicsilicovolcanoconiosis", 16.0, 20.0);
        let mut anywhere = normal.clone();
        anywhere.style.typography.line_break = fission_ir::op::TextLineBreakPolicy::Anywhere;
        anywhere.style.typography.hyphenation = fission_ir::op::TextHyphenation::Auto;

        let normal = measurer.resolve_rich_text(&[normal], Some(72.0));
        let anywhere = measurer.resolve_rich_text(&[anywhere], Some(72.0));

        assert_eq!(normal.lines.len(), 1);
        assert!(anywhere.lines.len() > 1);
        assert!(anywhere.lines.iter().all(|line| line.width <= 72.5));
    }

    #[test]
    fn ideographic_baseline_and_leading_distribution_affect_resolved_geometry() {
        let measurer = measurer();
        let alphabetic = text_run("漢字 baseline", 18.0, 34.0);
        let mut ideographic = alphabetic.clone();
        ideographic.style.typography.baseline = fission_ir::op::TextBaseline::Ideographic;
        ideographic.style.typography.leading_distribution =
            fission_ir::op::TextLeadingDistribution::Even;

        let alphabetic = measurer.resolve_rich_text(&[alphabetic], Some(180.0));
        let ideographic = measurer.resolve_rich_text(&[ideographic], Some(180.0));

        assert_ne!(
            alphabetic.glyphs[0].position.y,
            ideographic.glyphs[0].position.y
        );
        assert_ne!(
            alphabetic.caret(0, false).unwrap().position.y,
            ideographic.caret(0, false).unwrap().position.y
        );
    }
}
