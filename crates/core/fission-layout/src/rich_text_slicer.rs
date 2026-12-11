use fission_ir::op::{Color, TextParagraphLayoutStyle, TextRun, TextStyle};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

/// Slices monotonically increasing paragraph ranges without rescanning every
/// rich-text run for each paragraph.
pub(super) struct RichTextRunSlicer<'a> {
    runs: &'a [TextRun],
    run_index: usize,
    run_start: usize,
}

#[derive(Clone, Copy)]
pub(super) struct RichTextRunCursor {
    run_index: usize,
    run_start: usize,
}

#[derive(Clone, Copy)]
pub(super) struct RichTextRunView<'a> {
    pub(super) text: &'a str,
    pub(super) style: &'a TextStyle,
}

/// A borrowed view of the source runs intersecting one monotonic byte range.
/// Cache hits can hash and compare this view without allocating substring
/// `String`s; owned runs are materialized only when shaping is required.
#[derive(Clone)]
pub(super) struct RichTextRunSegment<'a> {
    runs: &'a [TextRun],
    cursor: RichTextRunCursor,
    boundary_cursor: Option<RichTextRunCursor>,
    range: Range<usize>,
    include_end: bool,
    finished: bool,
}

impl<'a> RichTextRunSlicer<'a> {
    pub(super) fn new(runs: &'a [TextRun]) -> Self {
        Self {
            runs,
            run_index: 0,
            run_start: 0,
        }
    }

    pub(super) fn slice(&mut self, range: Range<usize>, include_end: bool) -> Vec<TextRun> {
        let (sliced, cursor) = self
            .segment(range, include_end)
            .into_owned_runs_and_cursor();
        self.set_cursor(cursor);
        sliced
    }

    pub(super) fn segment(&self, range: Range<usize>, include_end: bool) -> RichTextRunSegment<'a> {
        RichTextRunSegment {
            runs: self.runs,
            cursor: RichTextRunCursor {
                run_index: self.run_index,
                run_start: self.run_start,
            },
            boundary_cursor: None,
            range,
            include_end,
            finished: false,
        }
    }

    pub(super) fn set_cursor(&mut self, cursor: RichTextRunCursor) {
        self.run_index = cursor.run_index;
        self.run_start = cursor.run_start;
    }
}

impl RichTextRunSegment<'_> {
    /// Hash the text and layout-affecting style represented by this segment,
    /// returning the cursor for the following segment. Paint-only style
    /// changes and adjacent paint spans do not invalidate paragraph geometry.
    pub(super) fn fingerprint(
        mut self,
        paragraph_style: Option<TextParagraphLayoutStyle>,
    ) -> (u64, RichTextRunCursor) {
        let mut hasher = DefaultHasher::new();
        let mut group_style = None;
        let mut group_text_hasher = DefaultHasher::new();
        let mut group_text_len = 0usize;
        let mut group_count = 0usize;
        while let Some(run) = self.next() {
            if run.text.is_empty() {
                if let Some(style) = group_style.take() {
                    hash_text_group(&mut hasher, style, group_text_hasher, group_text_len);
                    group_text_hasher = DefaultHasher::new();
                    group_text_len = 0;
                    group_count += 1;
                }

                // Empty runs can carry inline-widget markers, so retain their
                // layout identity even though they have no text bytes.
                1u8.hash(&mut hasher);
                layout_style_hash(run.style).hash(&mut hasher);
                group_count += 1;
                continue;
            }

            if let Some(style) = group_style {
                if !layout_style_matches(style, run.style) {
                    hash_text_group(&mut hasher, style, group_text_hasher, group_text_len);
                    group_text_hasher = DefaultHasher::new();
                    group_text_len = 0;
                    group_count += 1;
                    group_style = Some(run.style);
                }
            } else {
                group_style = Some(run.style);
            }
            group_text_hasher.write(run.text.as_bytes());
            group_text_len = group_text_len.saturating_add(run.text.len());
        }
        if let Some(style) = group_style {
            hash_text_group(&mut hasher, style, group_text_hasher, group_text_len);
            group_count += 1;
        }
        group_count.hash(&mut hasher);
        match paragraph_style {
            Some(style) => {
                1u8.hash(&mut hasher);
                style.indent.to_bits().hash(&mut hasher);
                style.text_align.hash(&mut hasher);
                style.text_direction.hash(&mut hasher);
            }
            None => 0u8.hash(&mut hasher),
        }
        (hasher.finish(), self.boundary_cursor.unwrap_or(self.cursor))
    }

    /// Verify a hash candidate against the normalized layout signature. This
    /// keeps cache correctness independent of hash collisions.
    pub(super) fn matches(mut self, expected: &[TextRun]) -> bool {
        let mut current = self.next();
        for cached in expected {
            if cached.text.is_empty() {
                match current {
                    Some(run)
                        if run.text.is_empty()
                            && layout_style_matches(run.style, &cached.style) =>
                    {
                        current = self.next();
                    }
                    _ => return false,
                }
                continue;
            }

            let mut matched_bytes = 0usize;
            while matched_bytes < cached.text.len() {
                let Some(run) = current else {
                    return false;
                };
                if run.text.is_empty() || !layout_style_matches(run.style, &cached.style) {
                    return false;
                }
                let end = matched_bytes.saturating_add(run.text.len());
                if end > cached.text.len() || cached.text[matched_bytes..end] != *run.text {
                    return false;
                }
                matched_bytes = end;
                current = self.next();
            }
        }
        current.is_none()
    }

    pub(super) fn into_owned_runs(self) -> Vec<TextRun> {
        self.into_owned_runs_and_cursor().0
    }

    fn into_owned_runs_and_cursor(mut self) -> (Vec<TextRun>, RichTextRunCursor) {
        let mut runs = Vec::new();
        while let Some(run) = self.next() {
            runs.push(TextRun {
                text: run.text.to_owned(),
                style: run.style.clone(),
            });
        }
        (runs, self.boundary_cursor.unwrap_or(self.cursor))
    }
}

fn hash_text_group(
    hasher: &mut DefaultHasher,
    style: &TextStyle,
    text_hasher: DefaultHasher,
    text_len: usize,
) {
    0u8.hash(hasher);
    layout_style_hash(style).hash(hasher);
    text_len.hash(hasher);
    text_hasher.finish().hash(hasher);
}

fn layout_style_hash(style: &TextStyle) -> u64 {
    let mut hasher = DefaultHasher::new();
    style.font_size.to_bits().hash(&mut hasher);
    style.font_family.hash(&mut hasher);
    style.locale.hash(&mut hasher);
    style.font_weight.hash(&mut hasher);
    style.font_style.hash(&mut hasher);
    style.line_height.map(f32::to_bits).hash(&mut hasher);
    style.letter_spacing.to_bits().hash(&mut hasher);

    let typography = &style.typography;
    typography.font_fallback.hash(&mut hasher);
    typography.word_spacing.to_bits().hash(&mut hasher);
    typography.font_features.hash(&mut hasher);
    typography.font_variations.hash(&mut hasher);
    typography.baseline.hash(&mut hasher);
    typography.leading_distribution.hash(&mut hasher);
    typography.line_break.hash(&mut hasher);
    typography.hyphenation.hash(&mut hasher);
    hasher.finish()
}

fn layout_style_matches(left: &TextStyle, right: &TextStyle) -> bool {
    left.font_size.to_bits() == right.font_size.to_bits()
        && left.font_family == right.font_family
        && left.locale == right.locale
        && left.font_weight == right.font_weight
        && left.font_style == right.font_style
        && left.line_height.map(f32::to_bits) == right.line_height.map(f32::to_bits)
        && left.letter_spacing.to_bits() == right.letter_spacing.to_bits()
        && left.typography.font_fallback == right.typography.font_fallback
        && left.typography.word_spacing.to_bits() == right.typography.word_spacing.to_bits()
        && left.typography.font_features == right.typography.font_features
        && font_variations_match(
            &left.typography.font_variations,
            &right.typography.font_variations,
        )
        && left.typography.baseline == right.typography.baseline
        && left.typography.leading_distribution == right.typography.leading_distribution
        && left.typography.line_break == right.typography.line_break
        && left.typography.hyphenation == right.typography.hyphenation
}

fn font_variations_match(
    left: &[fission_ir::op::FontVariation],
    right: &[fission_ir::op::FontVariation],
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.axis == right.axis && left.value.to_bits() == right.value.to_bits()
        })
}

/// Store only layout-affecting style data and join neighboring paint spans
/// that resolve with the same metrics. Empty runs remain separate because an
/// empty inline-widget marker still reserves geometry.
pub(super) fn layout_signature_runs(runs: &[TextRun]) -> Vec<TextRun> {
    let mut signature: Vec<TextRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if !run.text.is_empty() {
            if let Some(previous) = signature.last_mut().filter(|previous| {
                !previous.text.is_empty() && layout_style_matches(&previous.style, &run.style)
            }) {
                previous.text.push_str(&run.text);
                continue;
            }
        }

        let mut style = run.style.clone();
        style.color = Color::BLACK;
        style.underline = false;
        style.background_color = None;
        style.typography.decoration = Default::default();
        style.typography.shadows.clear();
        style.typography.foreground = None;
        style.typography.background = None;
        signature.push(TextRun {
            text: run.text.clone(),
            style,
        });
    }
    signature
}

impl<'a> Iterator for RichTextRunSegment<'a> {
    type Item = RichTextRunView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }

        while let Some(run) = self.runs.get(self.cursor.run_index) {
            let run_start = self.cursor.run_start;
            let run_end = run_start + run.text.len();

            if run.text.is_empty() {
                if run_start < self.range.start {
                    self.advance();
                    continue;
                }
                if run_start > self.range.end {
                    self.finished = true;
                    return None;
                }
                if run_start < self.range.end || (self.include_end && run_start == self.range.end) {
                    if run_start == self.range.end {
                        // Emit every marker at this boundary, but let the
                        // following slice revisit them at its leading edge.
                        self.boundary_cursor.get_or_insert(self.cursor);
                    }
                    self.advance();
                    return Some(RichTextRunView {
                        text: &run.text,
                        style: &run.style,
                    });
                }

                // Empty runs at a shared boundary belong to both adjacent
                // ranges under the existing slicing contract.
                self.finished = true;
                return None;
            }

            if run_end <= self.range.start {
                self.advance();
                continue;
            }
            if run_start >= self.range.end {
                self.finished = true;
                return None;
            }

            let start = run_start.max(self.range.start);
            let end = run_end.min(self.range.end);
            if start < end {
                if run_end <= self.range.end {
                    self.advance();
                } else {
                    self.finished = true;
                }
                return Some(RichTextRunView {
                    text: &run.text[start - run_start..end - run_start],
                    style: &run.style,
                });
            }

            if run_end <= self.range.end {
                self.advance();
            } else {
                self.finished = true;
                return None;
            }
        }

        self.finished = true;
        None
    }
}

impl RichTextRunSegment<'_> {
    fn advance(&mut self) {
        if let Some(run) = self.runs.get(self.cursor.run_index) {
            self.cursor.run_start += run.text.len();
            self.cursor.run_index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{layout_signature_runs, RichTextRunSlicer};
    use fission_ir::op::{Color, FontStyle, TextRun, TextStyle};

    fn text_run(text: &str, font_size: f32) -> TextRun {
        TextRun {
            text: text.to_owned(),
            style: TextStyle {
                font_size,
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

    #[test]
    fn borrowed_segments_match_owned_slices_at_empty_run_boundaries() {
        let runs = vec![
            text_run("ab\n", 16.0),
            text_run("", 17.0),
            text_run("", 18.0),
            text_run("cd", 19.0),
            text_run("", 20.0),
            text_run("", 21.0),
        ];
        let ranges = [(0..3, true), (3..5, true)];
        let expected_segments = [runs[..3].to_vec(), runs[1..].to_vec()];
        let mut owned_slicer = RichTextRunSlicer::new(&runs);
        let mut borrowed_slicer = RichTextRunSlicer::new(&runs);

        for (index, (range, include_end)) in ranges.into_iter().enumerate() {
            let expected = owned_slicer.slice(range.clone(), include_end);
            let segment = borrowed_slicer.segment(range, include_end);
            let (fingerprint, cursor) = segment.clone().fingerprint(None);

            assert_eq!(expected, expected_segments[index]);
            assert!(segment.clone().matches(&expected));
            assert_eq!(fingerprint, segment.clone().fingerprint(None).0);
            assert_eq!(segment.into_owned_runs(), expected);
            borrowed_slicer.set_cursor(cursor);
        }
    }

    #[test]
    fn borrowed_segment_signature_rejects_different_text_or_layout_style() {
        let source = vec![text_run("source", 16.0)];
        let slicer = RichTextRunSlicer::new(&source);
        let segment = slicer.segment(0..6, true);

        assert!(segment.clone().matches(&layout_signature_runs(&source)));
        assert!(!segment.clone().matches(&[text_run("source", 17.0)]));
        assert!(!segment.matches(&[text_run("source!", 16.0)]));
    }

    #[test]
    fn paint_only_changes_and_run_splits_reuse_the_same_layout_signature() {
        let plain = vec![text_run("let value = 42;", 16.0)];
        let mut keyword = text_run("let ", 16.0);
        keyword.style.color = Color::RED;
        keyword.style.underline = true;
        keyword.style.background_color = Some(Color::WHITE);
        keyword.style.typography.decoration.lines.underline = true;
        let mut identifier = text_run("value = 42;", 16.0);
        identifier.style.color = Color::WHITE;
        identifier
            .style
            .typography
            .shadows
            .push(fission_ir::op::TextShadow {
                color: Color::RED,
                offset: (1.0, 1.0),
                blur_radius: 2.0,
            });
        let highlighted = vec![keyword, identifier];
        let plain_slicer = RichTextRunSlicer::new(&plain);
        let highlighted_slicer = RichTextRunSlicer::new(&highlighted);
        let plain_segment = plain_slicer.segment(0..plain[0].text.len(), true);
        let highlighted_segment = highlighted_slicer.segment(0..plain[0].text.len(), true);
        let expected_signature = layout_signature_runs(&plain);

        assert_eq!(
            plain_segment.clone().fingerprint(None).0,
            highlighted_segment.clone().fingerprint(None).0
        );
        assert!(highlighted_segment.matches(&expected_signature));
    }

    #[test]
    fn layout_signature_still_distinguishes_geometry_affecting_styles() {
        let source = vec![text_run("source", 16.0)];
        let source_segment = RichTextRunSlicer::new(&source).segment(0..6, true);

        let mut changed_styles = Vec::new();
        let mut font_size = source[0].clone();
        font_size.style.font_size = 17.0;
        changed_styles.push(font_size);
        let mut font_weight = source[0].clone();
        font_weight.style.font_weight = 700;
        changed_styles.push(font_weight);
        let mut font_family = source[0].clone();
        font_family.style.font_family = Some("serif".into());
        changed_styles.push(font_family);
        let mut spacing = source[0].clone();
        spacing.style.letter_spacing = 0.5;
        changed_styles.push(spacing);
        let mut line_height = source[0].clone();
        line_height.style.line_height = Some(24.0);
        changed_styles.push(line_height);
        let mut word_spacing = source[0].clone();
        word_spacing.style.typography.word_spacing = 2.0;
        changed_styles.push(word_spacing);
        let mut baseline = source[0].clone();
        baseline.style.typography.baseline = fission_ir::op::TextBaseline::Ideographic;
        changed_styles.push(baseline);

        for changed in changed_styles {
            let changed_segment =
                RichTextRunSlicer::new(std::slice::from_ref(&changed)).segment(0..6, true);
            let changed_signature = layout_signature_runs(std::slice::from_ref(&changed));
            assert_ne!(
                source_segment.clone().fingerprint(None).0,
                changed_segment.clone().fingerprint(None).0
            );
            assert!(!source_segment.clone().matches(&changed_signature));
        }
    }
}
