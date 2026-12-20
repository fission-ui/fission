use crate::frame::{TerminalColor, TerminalFrame, TerminalStyle};
use anyhow::{anyhow, Result};
use fission_core::scrollbar::{scrollbar_geometry_for_node, ScrollbarAxis};
use fission_core::ScrollStateMap;
use fission_ir::op::{Color, Fill, LayoutOp, PaintOp, TextRun};
use fission_ir::{CoreIR, Op, RichTextCaretSet, Semantics, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect, LayoutSnapshot};
use fission_theme::Theme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug)]
/// Converts verified Fission Core IR and layout geometry into terminal cells.
pub struct TerminalRenderer {
    /// Default canvas background used for otherwise unpainted cells.
    pub background: TerminalColor,
    /// Default text color.
    pub foreground: TerminalColor,
    /// Default color for borders and separators.
    pub border: TerminalColor,
    /// Theme accent used by interactive controls and focus indicators.
    pub accent: TerminalColor,
}

impl TerminalRenderer {
    /// Resolves terminal colors from the active Fission theme.
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: TerminalColor::from(theme.tokens.colors.background),
            foreground: TerminalColor::from(theme.tokens.colors.text_primary),
            border: TerminalColor::from(theme.tokens.colors.border),
            accent: TerminalColor::from(theme.tokens.colors.primary),
        }
    }

    /// Renders `ir` using `snapshot` geometry and current scroll offsets into
    /// a frame of `width` columns by `height` rows.
    ///
    /// Call [`crate::verify_terminal_ir`] first when rendering IR that did not
    /// come through [`crate::TerminalApp`].
    pub fn render(
        &self,
        ir: &CoreIR,
        snapshot: &LayoutSnapshot,
        scroll: &ScrollStateMap,
        width: u16,
        height: u16,
    ) -> Result<TerminalFrame> {
        let base = TerminalStyle::new(self.foreground, self.background);
        let mut frame = TerminalFrame::new(width, height, base);
        let root = ir
            .root
            .ok_or_else(|| anyhow!("terminal render failed: Core IR has no root"))?;
        let ctx = RenderCtx::root(&frame);
        self.render_node(root, ir, snapshot, scroll, &mut frame, ctx)?;
        Ok(frame)
    }

    fn render_node(
        &self,
        node_id: WidgetId,
        ir: &CoreIR,
        snapshot: &LayoutSnapshot,
        scroll: &ScrollStateMap,
        frame: &mut TerminalFrame,
        ctx: RenderCtx,
    ) -> Result<()> {
        let Some(node) = ir.nodes.get(&node_id) else {
            return Ok(());
        };

        match &node.op {
            Op::Paint(op) => self.render_paint(
                node_id,
                op,
                ir.rich_text_caret_sets.get(&node_id),
                snapshot,
                frame,
                ctx,
            )?,
            Op::Semantics(semantics) if node.children.is_empty() => {
                self.render_semantic_fallback(node_id, semantics, snapshot, frame, ctx);
            }
            _ => {}
        }

        let child_ctx = self.child_render_ctx(node_id, &node.op, snapshot, scroll, ctx);
        for child in &node.children {
            self.render_node(*child, ir, snapshot, scroll, frame, child_ctx)?;
        }
        if matches!(node.op, Op::Layout(LayoutOp::Scroll { .. })) {
            self.render_scrollbar(node_id, ir, snapshot, scroll, frame, ctx);
        }
        Ok(())
    }

    fn child_render_ctx(
        &self,
        node_id: WidgetId,
        op: &Op,
        snapshot: &LayoutSnapshot,
        scroll: &ScrollStateMap,
        ctx: RenderCtx,
    ) -> RenderCtx {
        match op {
            Op::Layout(LayoutOp::Scroll { direction, .. }) => {
                let Some(rect) = snapshot.get_node_rect(node_id) else {
                    return ctx;
                };
                let visual_rect = translate_rect(rect, ctx.offset);
                let mut child_ctx = ctx;
                child_ctx.clip = ctx.clip.intersect_layout_rect(visual_rect);
                let offset = scroll.get_offset(node_id);
                match direction {
                    fission_ir::FlexDirection::Row => child_ctx.offset.x -= offset,
                    fission_ir::FlexDirection::Column => child_ctx.offset.y -= offset,
                }
                child_ctx
            }
            Op::Layout(LayoutOp::Clip { path: None }) => {
                let Some(rect) = snapshot.get_node_rect(node_id) else {
                    return ctx;
                };
                RenderCtx {
                    clip: ctx
                        .clip
                        .intersect_layout_rect(translate_rect(rect, ctx.offset)),
                    ..ctx
                }
            }
            _ => ctx,
        }
    }

    fn render_paint(
        &self,
        node_id: WidgetId,
        op: &PaintOp,
        secondary: Option<&RichTextCaretSet>,
        snapshot: &LayoutSnapshot,
        frame: &mut TerminalFrame,
        ctx: RenderCtx,
    ) -> Result<()> {
        let Some(rect) = snapshot.get_node_rect(node_id) else {
            return Ok(());
        };
        let rect = translate_rect(rect, ctx.offset);
        match op {
            PaintOp::DrawRect { fill, stroke, .. } => {
                let bg = fill.as_ref().and_then(fill_color).map(TerminalColor::from);
                if let Some(bg) = bg {
                    fill_frame_rect(frame, rect, bg, ctx.clip);
                }
                if let Some(stroke) = stroke {
                    if let Some(color) = fill_color(&stroke.fill) {
                        draw_border(frame, rect, TerminalColor::from(color), ctx.clip);
                    }
                }
            }
            PaintOp::DrawText {
                text,
                color,
                underline,
                wrap,
                caret_index,
                caret_color,
                ..
            } => {
                let style = TerminalStyle {
                    fg: TerminalColor::from(*color),
                    bg: self.background,
                    bold: false,
                    underline: *underline,
                };
                draw_text(
                    frame,
                    rect,
                    text,
                    style,
                    *wrap,
                    *caret_index,
                    caret_color.map(TerminalColor::from),
                    ctx.clip,
                );
            }
            PaintOp::DrawRichText {
                runs,
                wrap,
                caret_index,
                caret_color,
                ..
            } => {
                draw_rich_text(
                    frame,
                    rect,
                    runs,
                    self.background,
                    *wrap,
                    *caret_index,
                    caret_color.map(TerminalColor::from),
                    secondary,
                    ctx.clip,
                );
            }
            PaintOp::BackdropFilter { .. }
            | PaintOp::DrawImage { .. }
            | PaintOp::DrawImageBatch { .. }
            | PaintOp::DrawPath { .. }
            | PaintOp::DrawSvg { .. } => {
                // Unsupported paint operations are rejected by verify_terminal_ir before render.
            }
        }
        Ok(())
    }

    fn render_semantic_fallback(
        &self,
        node_id: WidgetId,
        semantics: &Semantics,
        snapshot: &LayoutSnapshot,
        frame: &mut TerminalFrame,
        ctx: RenderCtx,
    ) {
        let Some(rect) = snapshot.get_node_rect(node_id) else {
            return;
        };
        let rect = translate_rect(rect, ctx.offset);
        let text = semantics
            .label
            .as_ref()
            .or(semantics.value.as_ref())
            .map(String::as_str);
        if let Some(text) = text {
            draw_text(
                frame,
                rect,
                text,
                TerminalStyle::new(self.foreground, self.background),
                true,
                None,
                None,
                ctx.clip,
            );
        }
    }

    fn render_scrollbar(
        &self,
        node_id: WidgetId,
        ir: &CoreIR,
        snapshot: &LayoutSnapshot,
        scroll: &ScrollStateMap,
        frame: &mut TerminalFrame,
        ctx: RenderCtx,
    ) {
        let Some(geometry) = scrollbar_geometry_for_node(ir, snapshot, scroll, node_id) else {
            return;
        };
        let rail = translate_rect(geometry.rail_rect, ctx.offset);
        let thumb = translate_rect(geometry.thumb_rect, ctx.offset);
        let rail_style = TerminalStyle::new(self.border, self.background);
        let thumb_style = TerminalStyle::new(self.accent, self.background);
        match geometry.axis {
            ScrollbarAxis::Vertical => {
                let (x, y, width, height) = rect_to_cells(rail);
                for row in y..y + height {
                    for col in x..x + width {
                        set_cell(frame, col, row, '.', rail_style, ctx.clip);
                    }
                }
                let (thumb_x, thumb_y, thumb_w, thumb_h) = rect_to_cells(thumb);
                for row in thumb_y..thumb_y + thumb_h.max(1) {
                    for col in thumb_x..thumb_x + thumb_w.max(1) {
                        set_cell(frame, col, row, '#', thumb_style, ctx.clip);
                    }
                }
            }
            ScrollbarAxis::Horizontal => {
                let (x, y, width, height) = rect_to_cells(rail);
                for col in x..x + width {
                    for row in y..y + height {
                        set_cell(frame, col, row, '.', rail_style, ctx.clip);
                    }
                }
                let (thumb_x, thumb_y, thumb_w, thumb_h) = rect_to_cells(thumb);
                for col in thumb_x..thumb_x + thumb_w.max(1) {
                    for row in thumb_y..thumb_y + thumb_h.max(1) {
                        set_cell(frame, col, row, '#', thumb_style, ctx.clip);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct RenderCtx {
    offset: LayoutPoint,
    clip: CellClip,
}

impl RenderCtx {
    fn root(frame: &TerminalFrame) -> Self {
        Self {
            offset: LayoutPoint::ZERO,
            clip: CellClip {
                left: 0,
                top: 0,
                right: i32::from(frame.width),
                bottom: i32::from(frame.height),
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CellClip {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl CellClip {
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn intersect_layout_rect(self, rect: LayoutRect) -> Self {
        let (x, y, width, height) = rect_to_cells(rect);
        Self {
            left: self.left.max(x),
            top: self.top.max(y),
            right: self.right.min(x + width),
            bottom: self.bottom.min(y + height),
        }
    }
}

fn translate_rect(rect: LayoutRect, offset: LayoutPoint) -> LayoutRect {
    LayoutRect::new(
        rect.origin.x + offset.x,
        rect.origin.y + offset.y,
        rect.size.width,
        rect.size.height,
    )
}

fn fill_color(fill: &Fill) -> Option<Color> {
    match fill {
        Fill::Solid(color) => Some(*color),
        Fill::LinearGradient { .. } | Fill::RadialGradient { .. } | Fill::SweepGradient { .. } => {
            None
        }
    }
}

fn rect_to_cells(rect: LayoutRect) -> (i32, i32, i32, i32) {
    let x = rect.x().floor() as i32;
    let y = rect.y().floor() as i32;
    let width = rect.width().ceil().max(0.0) as i32;
    let height = rect.height().ceil().max(0.0) as i32;
    (x, y, width, height)
}

fn fill_frame_rect(
    frame: &mut TerminalFrame,
    rect: LayoutRect,
    color: TerminalColor,
    clip: CellClip,
) {
    let (x, y, width, height) = rect_to_cells(rect);
    if width <= 0 || height <= 0 {
        return;
    }
    let fg = frame
        .get(x.max(0) as u16, y.max(0) as u16)
        .map(|cell| cell.style.fg)
        .unwrap_or(TerminalColor::WHITE);
    let style = TerminalStyle::new(fg, color);
    for row in y.max(clip.top)..(y + height).min(clip.bottom) {
        for col in x.max(clip.left)..(x + width).min(clip.right) {
            frame.set(col, row, ' ', style);
        }
    }
}

fn draw_border(frame: &mut TerminalFrame, rect: LayoutRect, color: TerminalColor, clip: CellClip) {
    let (x, y, width, height) = rect_to_cells(rect);
    if width <= 0 || height <= 0 {
        return;
    }
    let bg = frame
        .get(x.max(0) as u16, y.max(0) as u16)
        .map(|cell| cell.style.bg)
        .unwrap_or(TerminalColor::BLACK);
    let style = TerminalStyle::new(color, bg);
    if width == 1 && height == 1 {
        set_cell(frame, x, y, '+', style, clip);
        return;
    }
    if height == 1 {
        draw_hline(frame, x, y, width, '-', style, clip);
        return;
    }
    if width == 1 {
        draw_vline(frame, x, y, height, '|', style, clip);
        return;
    }
    set_cell(frame, x, y, '+', style, clip);
    set_cell(frame, x + width - 1, y, '+', style, clip);
    set_cell(frame, x, y + height - 1, '+', style, clip);
    set_cell(frame, x + width - 1, y + height - 1, '+', style, clip);
    draw_hline(frame, x + 1, y, width - 2, '-', style, clip);
    draw_hline(frame, x + 1, y + height - 1, width - 2, '-', style, clip);
    draw_vline(frame, x, y + 1, height - 2, '|', style, clip);
    draw_vline(frame, x + width - 1, y + 1, height - 2, '|', style, clip);
}

fn draw_text(
    frame: &mut TerminalFrame,
    rect: LayoutRect,
    text: &str,
    style: TerminalStyle,
    wrap: bool,
    caret_index: Option<usize>,
    caret_color: Option<TerminalColor>,
    clip: CellClip,
) {
    draw_text_cells(
        frame,
        rect,
        text,
        wrap,
        clip,
        |_| (style, true),
        caret_index.map(|index| (index, caret_color.unwrap_or(style.fg))),
        None,
    );
}

fn draw_rich_text(
    frame: &mut TerminalFrame,
    rect: LayoutRect,
    runs: &[TextRun],
    default_bg: TerminalColor,
    wrap: bool,
    caret_index: Option<usize>,
    caret_color: Option<TerminalColor>,
    secondary: Option<&RichTextCaretSet>,
    clip: CellClip,
) {
    // Style boundaries do not split lines or grapheme clusters. Match the
    // measurer's concatenated text, keeping byte offsets in that same space.
    let joined: String;
    let text = match runs {
        [] => "",
        [only] => only.text.as_str(),
        _ => {
            joined = runs.iter().map(|run| run.text.as_str()).collect();
            &joined
        }
    };
    let mut runs = runs.iter();
    let mut end = 0;
    let mut style = TerminalStyle::new(TerminalColor::WHITE, default_bg);
    let mut preserve = true;
    draw_text_cells(
        frame,
        rect,
        text,
        wrap,
        clip,
        |index| {
            while end <= index {
                let Some(run) = runs.next() else {
                    break;
                };
                end += run.text.len();
                preserve = run.style.background_color.is_none();
                style = TerminalStyle {
                    fg: TerminalColor::from(run.style.color),
                    bg: run
                        .style
                        .background_color
                        .map(TerminalColor::from)
                        .unwrap_or(default_bg),
                    bold: run.style.font_weight >= 600,
                    underline: run.style.underline,
                };
            }
            (style, preserve)
        },
        caret_index.map(|index| (index, caret_color.unwrap_or(TerminalColor::WHITE))),
        secondary,
    );
}

/// Lay out cells and byte-indexed carets in one pass so a caret at a soft
/// wrap lands on the same row as its glyph, even across style boundaries.
fn draw_text_cells(
    frame: &mut TerminalFrame,
    rect: LayoutRect,
    text: &str,
    wrap: bool,
    clip: CellClip,
    mut style_at: impl FnMut(usize) -> (TerminalStyle, bool),
    mut primary: Option<(usize, TerminalColor)>,
    secondary: Option<&RichTextCaretSet>,
) {
    let (x, y, width, height) = rect_to_cells(rect);
    if width <= 0 || height <= 0 {
        return;
    }
    let clip = clip.intersect_layout_rect(rect);
    // Editor lowering already orders the offsets. Only copy hand-built IR
    // when it supplies carets out of order.
    let indices = secondary.map_or(&[][..], |set| set.indices.as_slice());
    let mut ordered = std::borrow::Cow::Borrowed(indices);
    if !ordered.is_sorted() {
        ordered.to_mut().sort_unstable();
    }
    let mut other = ordered.iter().copied().peekable();
    let mut row = 0;
    let mut col = 0;
    for (index, glyph) in text
        .grapheme_indices(true)
        .chain(std::iter::once((text.len(), "")))
    {
        let newline = matches!(glyph, "\n" | "\r\n");
        let cells = if glyph.is_empty() || newline {
            0
        } else {
            glyph.width().max(1) as i32
        };
        if wrap && col > 0 && col + cells > width {
            row += 1;
            col = 0;
        }
        if row >= height {
            break;
        }
        if cells > 0 && col + cells <= width {
            let (style, preserve) = style_at(index);
            let style = style_for_cell(frame, x + col, y + row, style, preserve);
            set_cell(
                frame,
                x + col,
                y + row,
                glyph.chars().next().unwrap_or(' '),
                style,
                clip,
            );
            for extra in 1..cells {
                set_cell(frame, x + col + extra, y + row, ' ', style, clip);
            }
        }
        let mut caret = None;
        while other.next_if(|&offset| offset <= index).is_some() {
            caret = secondary.map(|set| TerminalColor::from(set.color));
        }
        if primary.is_some_and(|(offset, _)| offset <= index) {
            caret = primary.take().map(|(_, color)| color);
        }
        if let Some(color) = caret {
            let cx = x + col.min(width - 1);
            let cy = y + row;
            let style = style_for_cell(
                frame,
                cx,
                cy,
                TerminalStyle::new(color, TerminalColor::BLACK),
                true,
            );
            set_cell(frame, cx, cy, '|', style, clip);
        }
        if newline {
            row += 1;
            col = 0;
        } else {
            col += cells;
        }
    }
}

fn style_for_cell(
    frame: &TerminalFrame,
    x: i32,
    y: i32,
    mut style: TerminalStyle,
    preserve_background: bool,
) -> TerminalStyle {
    if preserve_background && x >= 0 && y >= 0 {
        if let Some(cell) = frame.get(x as u16, y as u16) {
            style.bg = cell.style.bg;
        }
    }
    style
}

fn set_cell(
    frame: &mut TerminalFrame,
    x: i32,
    y: i32,
    ch: char,
    style: TerminalStyle,
    clip: CellClip,
) {
    if clip.contains(x, y) {
        frame.set(x, y, ch, style);
    }
}

fn draw_hline(
    frame: &mut TerminalFrame,
    x: i32,
    y: i32,
    width: i32,
    ch: char,
    style: TerminalStyle,
    clip: CellClip,
) {
    for col in x..x + width {
        set_cell(frame, col, y, ch, style, clip);
    }
}

fn draw_vline(
    frame: &mut TerminalFrame,
    x: i32,
    y: i32,
    height: i32,
    ch: char,
    style: TerminalStyle,
    clip: CellClip,
) {
    for row in y..y + height {
        set_cell(frame, x, row, ch, style, clip);
    }
}
