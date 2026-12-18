use super::*;

const MIN_COLS: usize = 20;
const MIN_ROWS: usize = 4;
const CELL_WIDTH_FALLBACK_FACTOR: f32 = 0.6;
pub(super) const CELL_WIDTH_PROBE: &str = "M";

pub(super) fn terminal_text_style(font_size: f32, font_family: String, color: Color) -> TextStyle {
    TextStyle {
        font_size,
        color,
        underline: false,
        font_family: Some(font_family),
        locale: None,
        font_weight: 400,
        font_style: fission_ir::op::FontStyle::Normal,
        line_height: None,
        letter_spacing: 0.0,
        background_color: None,
        typography: Default::default(),
    }
}

pub(super) fn estimated_cell_width(font_size: f32) -> f32 {
    (font_size * CELL_WIDTH_FALLBACK_FACTOR).max(1.0)
}

pub(super) fn terminal_cell_width(env: &fission_core::Env, font_size: f32) -> f32 {
    let style = terminal_text_style(
        font_size,
        env.theme.tokens.typography.font_family_mono.clone(),
        Color::BLACK,
    );
    let measured = env.measurer.as_deref().map(|measurer| {
        measurer
            .layout_rich_text(
                &[TextRun {
                    text: CELL_WIDTH_PROBE.to_owned(),
                    style,
                }],
                None,
            )
            .width
    });
    measured
        .filter(|width| width.is_finite() && *width > 0.0)
        .map_or_else(|| estimated_cell_width(font_size), |width| width.max(1.0))
}

pub(super) fn terminal_grid_size(
    viewport_width: f32,
    viewport_height: f32,
    line_height: f32,
    padding_x: f32,
    padding_y: f32,
    cell_width: f32,
) -> (usize, usize) {
    let cols = ((viewport_width - padding_x * 2.0) / cell_width)
        .floor()
        .max(MIN_COLS as f32) as usize;
    let rows = ((viewport_height - padding_y * 2.0) / line_height)
        .floor()
        .max(MIN_ROWS as f32) as usize;
    (cols, rows)
}
