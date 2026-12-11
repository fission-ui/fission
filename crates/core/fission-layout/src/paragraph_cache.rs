use super::rich_text_slicer::layout_signature_runs;
use super::{
    LineMetric, ParagraphCaretStop, ParagraphCluster, ParagraphGlyph, ParagraphSelectionBox,
    ResolvedParagraphLayout, RichTextInlineBox,
};
use fission_ir::op::{TextParagraphLayoutStyle, TextRun};
use fission_ir::WidgetId;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) const RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES: usize = 4096;
// Keep both plain and syntax-styled paragraph layouts for an active editor
// document. At 16 MiB, switching between these content-identical presentations
// evicted hundreds of unchanged lines on each edit.
pub(super) const RESOLVED_PARAGRAPH_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ResolvedParagraphCacheKey {
    pub(super) node_id: WidgetId,
    pub(super) width_bits: Option<u32>,
    /// `None` identifies the complete rich-text node. `Some` identifies a
    /// reusable paragraph within a segmented rich-text node.
    pub(super) segment_hash: Option<u64>,
}

#[derive(Debug)]
pub(super) struct ResolvedParagraphCacheEntry {
    paragraph: Arc<ResolvedParagraphLayout>,
    segment_signature: Option<SegmentSignature>,
    estimated_bytes: usize,
}

#[derive(Debug)]
struct SegmentSignature {
    runs: Vec<TextRun>,
    paragraph_style: Option<TextParagraphLayoutStyle>,
}

#[derive(Debug, Default)]
pub(super) struct ResolvedParagraphCache {
    pub(super) entries: HashMap<ResolvedParagraphCacheKey, ResolvedParagraphCacheEntry>,
    pub(super) estimated_bytes: usize,
}

impl ResolvedParagraphCache {
    pub(super) fn get(
        &self,
        key: ResolvedParagraphCacheKey,
    ) -> Option<Arc<ResolvedParagraphLayout>> {
        self.entries
            .get(&key)
            .filter(|cached| cached.segment_signature.is_none())
            .map(|cached| cached.paragraph.clone())
    }

    pub(super) fn get_segment(
        &self,
        key: ResolvedParagraphCacheKey,
        paragraph_style: Option<TextParagraphLayoutStyle>,
        matches_runs: impl FnOnce(&[TextRun]) -> bool,
    ) -> Option<Arc<ResolvedParagraphLayout>> {
        let cached = self.entries.get(&key)?;
        let signature = cached.segment_signature.as_ref()?;
        (paragraph_style_matches(signature.paragraph_style, paragraph_style)
            && matches_runs(&signature.runs))
        .then(|| cached.paragraph.clone())
    }

    pub(super) fn insert(
        &mut self,
        key: ResolvedParagraphCacheKey,
        paragraph: Arc<ResolvedParagraphLayout>,
    ) {
        self.insert_entry(key, paragraph, None);
    }

    pub(super) fn insert_segment(
        &mut self,
        key: ResolvedParagraphCacheKey,
        paragraph: Arc<ResolvedParagraphLayout>,
        runs: &[TextRun],
        paragraph_style: Option<TextParagraphLayoutStyle>,
    ) {
        let signature = SegmentSignature {
            runs: layout_signature_runs(runs),
            paragraph_style,
        };
        self.insert_entry(key, paragraph, Some(signature));
    }

    fn insert_entry(
        &mut self,
        key: ResolvedParagraphCacheKey,
        paragraph: Arc<ResolvedParagraphLayout>,
        segment_signature: Option<SegmentSignature>,
    ) {
        let estimated_bytes = Self::estimate_bytes(&paragraph, segment_signature.as_ref());
        if estimated_bytes > RESOLVED_PARAGRAPH_CACHE_MAX_BYTES {
            self.remove(key);
            return;
        }

        self.remove(key);
        while self.entries.len() >= RESOLVED_PARAGRAPH_CACHE_MAX_ENTRIES
            || self.estimated_bytes.saturating_add(estimated_bytes)
                > RESOLVED_PARAGRAPH_CACHE_MAX_BYTES
        {
            let Some(oldest_key) = self.entries.keys().next().copied() else {
                break;
            };
            self.remove(oldest_key);
        }

        self.estimated_bytes = self.estimated_bytes.saturating_add(estimated_bytes);
        self.entries.insert(
            key,
            ResolvedParagraphCacheEntry {
                paragraph,
                segment_signature,
                estimated_bytes,
            },
        );
    }

    /// Remove only the whole-node entry after a text edit. Segmented entries
    /// are content-addressed and remain valid for every unchanged paragraph.
    pub(super) fn remove_full_node(&mut self, node_id: WidgetId) {
        let keys = self
            .entries
            .keys()
            .filter(|key| key.node_id == node_id && key.segment_hash.is_none())
            .copied()
            .collect::<Vec<_>>();
        for key in keys {
            self.remove(key);
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.estimated_bytes = 0;
    }

    fn remove(&mut self, key: ResolvedParagraphCacheKey) {
        if let Some(entry) = self.entries.remove(&key) {
            self.estimated_bytes = self.estimated_bytes.saturating_sub(entry.estimated_bytes);
        }
    }

    fn estimate_bytes(
        paragraph: &ResolvedParagraphLayout,
        segment_signature: Option<&SegmentSignature>,
    ) -> usize {
        std::mem::size_of::<ResolvedParagraphLayout>()
            .saturating_add(std::mem::size_of::<ResolvedParagraphCacheKey>())
            .saturating_add(std::mem::size_of::<ResolvedParagraphCacheEntry>())
            .saturating_add(segment_signature.map_or(0, SegmentSignature::estimate_bytes))
            .saturating_add(
                paragraph
                    .lines
                    .capacity()
                    .saturating_mul(std::mem::size_of::<LineMetric>()),
            )
            .saturating_add(
                paragraph
                    .inline_boxes
                    .capacity()
                    .saturating_mul(std::mem::size_of::<RichTextInlineBox>()),
            )
            .saturating_add(
                paragraph
                    .clusters
                    .capacity()
                    .saturating_mul(std::mem::size_of::<ParagraphCluster>()),
            )
            .saturating_add(
                paragraph
                    .glyphs
                    .capacity()
                    .saturating_mul(std::mem::size_of::<ParagraphGlyph>()),
            )
            .saturating_add(
                paragraph
                    .caret_stops
                    .capacity()
                    .saturating_mul(std::mem::size_of::<ParagraphCaretStop>()),
            )
            .saturating_add(
                paragraph
                    .selection_boxes
                    .capacity()
                    .saturating_mul(std::mem::size_of::<ParagraphSelectionBox>()),
            )
    }
}

impl SegmentSignature {
    fn estimate_bytes(&self) -> usize {
        self.runs.iter().fold(
            std::mem::size_of::<Self>().saturating_add(
                self.runs
                    .capacity()
                    .saturating_mul(std::mem::size_of::<TextRun>()),
            ),
            |bytes, run| {
                bytes
                    .saturating_add(run.text.capacity())
                    .saturating_add(run.style.font_family.as_ref().map_or(0, String::capacity))
                    .saturating_add(run.style.locale.as_ref().map_or(0, String::capacity))
                    .saturating_add(
                        run.style
                            .typography
                            .font_fallback
                            .capacity()
                            .saturating_mul(std::mem::size_of::<String>()),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .font_fallback
                            .iter()
                            .map(String::capacity)
                            .sum::<usize>(),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .font_features
                            .capacity()
                            .saturating_mul(std::mem::size_of::<fission_ir::op::FontFeature>()),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .font_features
                            .iter()
                            .map(|feature| feature.tag.capacity())
                            .sum::<usize>(),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .font_variations
                            .capacity()
                            .saturating_mul(std::mem::size_of::<fission_ir::op::FontVariation>()),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .font_variations
                            .iter()
                            .map(|variation| variation.axis.capacity())
                            .sum::<usize>(),
                    )
                    .saturating_add(
                        run.style
                            .typography
                            .shadows
                            .capacity()
                            .saturating_mul(std::mem::size_of::<fission_ir::op::TextShadow>()),
                    )
            },
        )
    }
}

fn paragraph_style_matches(
    left: Option<TextParagraphLayoutStyle>,
    right: Option<TextParagraphLayoutStyle>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.indent.to_bits() == right.indent.to_bits()
                && left.text_align == right.text_align
                && left.text_direction == right.text_direction
        }
        _ => false,
    }
}
