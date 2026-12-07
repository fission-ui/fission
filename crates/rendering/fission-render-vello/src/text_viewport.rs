use super::{Rect, VelloRenderer, TEXT_CULL_PADDING};
use crate::text::RenderTextRunSlicer;
use fission_ir::op::{TextParagraphStyle, TextParagraphStyleSpan};
use fission_layout::ResolvedParagraphDisplayBreak;
use fission_render::{LayoutPoint, LayoutRect, ResolvedParagraphLayout};
use std::ops::Range;

impl<'a> VelloRenderer<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_uniform_text_viewport(
        &mut self,
        runs: &[fission_render::TextRun],
        paragraph_styles: &[TextParagraphStyleSpan],
        position: LayoutPoint,
        bounds: LayoutRect,
        wrap: bool,
        caret_index: Option<usize>,
        caret_color: Option<fission_render::Color>,
        caret_width: Option<f32>,
        caret_height: Option<f32>,
        caret_radius: Option<f32>,
        paragraph_style: Option<TextParagraphStyle>,
        resolved_layout: Option<&ResolvedParagraphLayout>,
    ) -> bool {
        let [uniform_style] = paragraph_styles else {
            return false;
        };
        if uniform_style.text_offset != 0 || uniform_style.style.indent != 0.0 {
            return false;
        }
        let Some(layout) = resolved_layout else {
            return false;
        };
        let Some(mut run_slicer) = RenderTextRunSlicer::new(runs) else {
            return false;
        };
        if run_slicer.total_len() == 0 || layout.display_breaks.is_empty() {
            return false;
        }
        if layout
            .display_breaks
            .iter()
            .any(|display_break| !run_slicer.is_char_boundary(display_break.text_offset))
        {
            return false;
        }
        if !valid_layout_breaks(
            &layout.display_breaks,
            run_slicer.total_len(),
            layout.size.height,
        ) {
            return false;
        }

        let segment_count = layout.display_breaks.len() + 1;
        let visible_segments =
            self.visible_segment_range(&layout.display_breaks, segment_count, bounds.origin.y);
        let segment_wrap = wrap || layout.constraint_width.is_some();

        for segment_index in visible_segments {
            let byte_start = if segment_index == 0 {
                0
            } else {
                layout.display_breaks[segment_index - 1].text_offset
            };
            let byte_end = layout
                .display_breaks
                .get(segment_index)
                .map_or(run_slicer.total_len(), |display_break| {
                    display_break.text_offset
                });
            let segment_y = if segment_index == 0 {
                0.0
            } else {
                layout.display_breaks[segment_index - 1].gap_rect.bottom()
            };
            let segment_bottom = layout
                .display_breaks
                .get(segment_index)
                .map_or(layout.size.height, |display_break| {
                    display_break.gap_rect.y()
                });
            let segment_height = (segment_bottom - segment_y).max(0.0);
            let visibility_bounds = Rect::new(
                bounds.origin.x as f64,
                (bounds.origin.y + segment_y - TEXT_CULL_PADDING) as f64,
                (bounds.origin.x + bounds.size.width) as f64,
                (bounds.origin.y + segment_y + segment_height + TEXT_CULL_PADDING) as f64,
            );
            if !self.local_rect_visible(visibility_bounds) {
                continue;
            }

            let Some(rich) =
                run_slicer.slice_segment(byte_start..byte_end, segment_index + 1 < segment_count)
            else {
                return false;
            };
            if rich.text.is_empty() {
                continue;
            }

            let segment_position = LayoutPoint::new(position.x, position.y + segment_y);
            let segment_bounds = LayoutRect::new(
                bounds.origin.x,
                bounds.origin.y + segment_y,
                bounds.size.width,
                (bounds.origin.y + bounds.size.height - (bounds.origin.y + segment_y)).max(0.0),
            );
            let mut segment_paragraph_style = paragraph_style;
            let paragraph = segment_paragraph_style.get_or_insert_with(TextParagraphStyle::default);
            paragraph.text_align = uniform_style.style.text_align;
            paragraph.text_direction = uniform_style.style.text_direction;

            self.render_text(
                &rich.text,
                rich.base_size,
                rich.base_color,
                false,
                segment_wrap,
                segment_position,
                segment_bounds,
                None,
                None,
                caret_color,
                caret_width,
                caret_height,
                caret_radius,
                segment_paragraph_style,
                &rich.inline_boxes,
                &rich.styles,
            );
        }

        if let Some(caret) = caret_index {
            self.draw_resolved_caret(
                Some(layout),
                caret,
                position,
                caret_color.unwrap_or_else(|| run_slicer.base_color()),
                caret_width.unwrap_or(2.0),
                caret_height,
                caret_radius,
            );
        }
        true
    }

    fn visible_segment_range(
        &self,
        display_breaks: &[ResolvedParagraphDisplayBreak],
        segment_count: usize,
        text_origin_y: f32,
    ) -> Range<usize> {
        let Some(clip) = self.clip_stack.last().copied() else {
            return 0..segment_count;
        };

        let local_clip = Self::transform_rect_bounds(self.current_transform.inverse(), clip);
        if ![local_clip.y0, local_clip.y1]
            .into_iter()
            .all(f64::is_finite)
        {
            return 0..segment_count;
        }
        let top = local_clip.y0 as f32 - text_origin_y - TEXT_CULL_PADDING;
        let bottom = local_clip.y1 as f32 - text_origin_y + TEXT_CULL_PADDING;
        visible_range_for_y(display_breaks, segment_count, top, bottom)
    }
}

fn visible_range_for_y(
    display_breaks: &[ResolvedParagraphDisplayBreak],
    segment_count: usize,
    top: f32,
    bottom: f32,
) -> Range<usize> {
    let first = display_breaks.partition_point(|display_break| display_break.gap_rect.y() < top);
    let completed =
        display_breaks.partition_point(|display_break| display_break.gap_rect.bottom() <= bottom);
    let end = completed.saturating_add(1).min(segment_count);
    first.min(end)..end
}

fn valid_layout_breaks(
    display_breaks: &[ResolvedParagraphDisplayBreak],
    text_len: usize,
    paragraph_height: f32,
) -> bool {
    if !paragraph_height.is_finite() || paragraph_height < 0.0 {
        return false;
    }

    let mut previous_offset = 0;
    let mut previous_bottom = 0.0;
    for display_break in display_breaks {
        let top = display_break.gap_rect.y();
        let bottom = display_break.gap_rect.bottom();
        if display_break.text_offset <= previous_offset
            || display_break.text_offset > text_len
            || !top.is_finite()
            || !bottom.is_finite()
            || top < previous_bottom
            || bottom < top
        {
            return false;
        }
        previous_offset = display_break.text_offset;
        previous_bottom = bottom;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display_break(text_offset: usize, y: f32, gap: f32) -> ResolvedParagraphDisplayBreak {
        ResolvedParagraphDisplayBreak {
            text_offset,
            gap_rect: LayoutRect::new(0.0, y, 100.0, gap),
        }
    }

    #[test]
    fn visible_range_selects_only_segments_intersecting_the_viewport() {
        let breaks = [display_break(6, 20.0, 4.0), display_break(13, 44.0, 0.0)];
        assert_eq!(visible_range_for_y(&breaks, 3, 25.0, 43.0), 1..2);
        assert_eq!(visible_range_for_y(&breaks, 3, -10.0, 100.0), 0..3);
        assert_eq!(visible_range_for_y(&breaks, 3, 50.0, 70.0), 2..3);
    }

    #[test]
    fn resolved_boundaries_must_cover_valid_ordered_text_ranges() {
        let valid = [display_break(6, 20.0, 0.0), display_break(13, 40.0, 0.0)];
        assert!(valid_layout_breaks(&valid, 17, 60.0));
        assert!(!valid_layout_breaks(&valid, 12, 60.0));
        let unordered = [display_break(6, 20.0, 8.0), display_break(13, 24.0, 0.0)];
        assert!(!valid_layout_breaks(&unordered, 17, 60.0));
    }
}
