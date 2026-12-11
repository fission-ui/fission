//! Conditions for skipping a paragraph before preparing its paint.

pub(super) fn paragraph_paint_fits_layout_clip(
    rich: &crate::text::RichLayoutInput,
    range: &std::ops::Range<usize>,
    base_underline: bool,
) -> bool {
    if base_underline {
        return false;
    }
    // Backgrounds and decorations may extend beyond the measured block
    // (for example with large leading). Keep the existing per-line paint
    // path for those segments; only plain glyph ranges take the early skip.
    let style_start = rich
        .styles
        .partition_point(|(span, _)| span.end <= range.start);
    !rich.styles[style_start..]
        .iter()
        .take_while(|(span, _)| span.start < range.end)
        .any(|(_, style)| {
            style.underline
                || style.background_color.is_some()
                || style.typography.background.is_some()
                || !style.typography.shadows.is_empty()
                || style.typography.decoration != Default::default()
        })
}
