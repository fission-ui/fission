//! Applies authored variable-font defaults to the face that actually supplied a run.

use fission_ir::op::FontVariation as IrFontVariation;
use fission_render::TextStyle;
use parley::{
    layout::Layout,
    setting::{FontVariation, Tag},
    style::Brush,
};
use std::collections::HashMap;
use std::ops::Range;

pub(super) type FontAxisDefaults = HashMap<(u64, u32), Vec<FontVariation>>;
pub(super) type VariationCorrection = (Range<usize>, Vec<FontVariation>);

pub(super) fn merge_variations(
    defaults: &[FontVariation],
    explicit: &[IrFontVariation],
) -> Vec<FontVariation> {
    let mut settings = defaults.to_vec();
    for axis in explicit {
        if let Some(tag) = Tag::parse(&axis.axis) {
            settings.retain(|setting| setting.tag != tag);
            settings.push(FontVariation {
                tag,
                value: axis.value,
            });
        }
    }
    settings.sort_by_key(|axis| axis.tag);
    settings
}

fn correct_range(
    changes: &mut Vec<VariationCorrection>,
    range: Range<usize>,
    predicted: &[FontVariation],
    actual: &[FontVariation],
    explicit: &[IrFontVariation],
) {
    if range.is_empty() || predicted == actual {
        return;
    }
    let corrected = merge_variations(actual, explicit);
    if !explicit.is_empty() && corrected == merge_variations(predicted, explicit) {
        return;
    }
    changes.push((range, corrected));
}

/// A span's natural stack selection is usually the face Parley chooses. When
/// fallback glyphs require a different face, the provisional layout already
/// knows that face and its actual logical byte range. Correct just those ranges
/// whose settings differ. The layout caller skips this for fonts without
/// declared defaults, and only shapes a second time if this returns work.
pub(super) fn face_variation_corrections<B: Brush>(
    layout: &Layout<B>,
    defaults: &FontAxisDefaults,
    base_axes: &[FontVariation],
    styles: &[(Range<usize>, TextStyle)],
    ranged_axes: &[&[FontVariation]],
) -> Vec<VariationCorrection> {
    let styles = styles
        .iter()
        .filter(|(range, _)| !range.is_empty())
        .zip(ranged_axes.iter().copied())
        .collect::<Vec<_>>();
    let mut changes = Vec::new();
    for run in layout.lines().flat_map(|line| line.runs()) {
        let font = run.font();
        let actual_axes = defaults
            .get(&(font.data.id(), font.index))
            .map_or(&[] as &[FontVariation], Vec::as_slice);
        let run_range = run.text_range();
        let start = styles.partition_point(|((range, _), _)| range.end <= run_range.start);
        let mut cursor = run_range.start;
        for ((range, style), predicted) in &styles[start..] {
            if range.start >= run_range.end {
                break;
            }
            correct_range(
                &mut changes,
                cursor..range.start.min(run_range.end),
                base_axes,
                actual_axes,
                &[],
            );
            let end = range.end.min(run_range.end);
            correct_range(
                &mut changes,
                cursor.max(range.start)..end,
                predicted,
                actual_axes,
                &style.typography.font_variations,
            );
            cursor = cursor.max(end);
        }
        correct_range(
            &mut changes,
            cursor..run_range.end,
            base_axes,
            actual_axes,
            &[],
        );
    }
    changes
}
