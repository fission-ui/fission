//! Conditions for skipping a paragraph before preparing its paint.

pub(super) fn paragraph_paint_fits_layout_clip(
    rich: &crate::text::RichLayoutInput,
    range: &std::ops::Range<usize>,
) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RenderColor, RenderTextStyle, VelloTextMeasurer};
    use fission_render::TextRun;

    #[test]
    fn only_a_paragraph_with_overhanging_run_paint_bypasses_early_culling() {
        let plain = RenderTextStyle {
            font_size: 14.0,
            color: RenderColor {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
            underline: false,
            font_family: None,
            locale: None,
            font_weight: 400,
            font_style: Default::default(),
            line_height: None,
            letter_spacing: 0.0,
            background_color: None,
            typography: Default::default(),
        };
        let rich = VelloTextMeasurer::rich_layout_input_from_render_runs(&[
            TextRun {
                text: "plain\n".into(),
                style: plain.clone(),
            },
            TextRun {
                text: "marked".into(),
                style: RenderTextStyle {
                    underline: true,
                    ..plain
                },
            },
        ]);
        assert!(paragraph_paint_fits_layout_clip(&rich, &(0..6)));
        assert!(!paragraph_paint_fits_layout_clip(&rich, &(6..12)));
    }
}
