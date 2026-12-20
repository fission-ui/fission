use anyhow::{Context, Result};
use arboard::Clipboard;
use fission_core::authoring::{IrBuilder, LowerWidget, LoweringContext};
use fission_core::event::{
    ImeEvent, InputEvent, KeyCode, KeyEvent, PointerEvent, MOD_ALT, MOD_CTRL, MOD_SUPER,
};
use fission_core::internal::{
    CustomEventResult, CustomHitResult, CustomRenderObject, InternalRenderNode,
};
use fission_core::op::Color;
use fission_core::ui::Widget;
use fission_core::FlexDirection;
use fission_ir::op::{AlignItems, Fill, LayoutOp, PaintOp, TextRun, TextStyle};
use fission_ir::{Op, Semantics, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::fmt::{Debug, Formatter};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use wezterm_surface::{CursorShape, CursorVisibility};
use wezterm_term::color::{ColorAttribute, ColorPalette};
use wezterm_term::config::TerminalConfiguration;
use wezterm_term::input::{
    KeyCode as TermKeyCode, KeyModifiers, MouseButton as TermMouseButton, MouseEvent,
    MouseEventKind,
};
use wezterm_term::{screen::Screen, Line, Terminal as WezTerminal, TerminalSize};

const DEFAULT_FONT_SIZE: f32 = 13.0;
const DEFAULT_LINE_HEIGHT: f32 = 18.0;
const DEFAULT_PADDING_X: f32 = 10.0;
const DEFAULT_PADDING_Y: f32 = 8.0;
const READ_BUF_SIZE: usize = 4096;

#[path = "terminal/metrics.rs"]
mod metrics;
use metrics::{estimated_cell_width, terminal_cell_width, terminal_grid_size, terminal_text_style};

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default)]
pub struct TerminalLaunchConfig {
    pub cwd: Option<PathBuf>,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct TerminalSession {
    inner: Arc<TerminalSessionInner>,
}

impl Debug for TerminalSession {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalSession")
            .field("id", &self.inner.id)
            .field("focused", &self.inner.focused.load(Ordering::Relaxed))
            .field(
                "scrollback_offset",
                &self.inner.scrollback_offset.load(Ordering::Relaxed),
            )
            .finish()
    }
}

struct TerminalSessionInner {
    id: u64,
    terminal: Mutex<WezTerminal>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    dirty: AtomicBool,
    focused: AtomicBool,
    scrollback_offset: AtomicUsize,
    cols: AtomicUsize,
    rows: AtomicUsize,
    exited: AtomicBool,
    selection: Mutex<Option<TerminalSelection>>,
    selection_drag_active: AtomicBool,
}

impl Drop for TerminalSessionInner {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

#[derive(Debug)]
struct FissionTerminalConfig {
    palette: ColorPalette,
    scrollback: usize,
}

impl Default for FissionTerminalConfig {
    fn default() -> Self {
        Self {
            palette: ColorPalette::default(),
            scrollback: 10_000,
        }
    }
}

impl TerminalConfiguration for FissionTerminalConfig {
    fn scrollback_size(&self) -> usize {
        self.scrollback
    }

    fn color_palette(&self) -> ColorPalette {
        self.palette.clone()
    }
}

#[derive(Clone)]
struct SharedWriter {
    inner: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner
            .lock()
            .map_err(|_| std::io::Error::other("terminal writer poisoned"))?
            .write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner
            .lock()
            .map_err(|_| std::io::Error::other("terminal writer poisoned"))?
            .flush()
    }
}

#[derive(Debug, Clone)]
pub struct TerminalView {
    pub session: Arc<TerminalSession>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub font_size: f32,
    pub line_height: f32,
    pub padding_x: f32,
    pub padding_y: f32,
    pub autofocus: bool,
}

impl TerminalView {
    pub fn new(session: Arc<TerminalSession>, viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            session,
            viewport_width,
            viewport_height,
            font_size: DEFAULT_FONT_SIZE,
            line_height: DEFAULT_LINE_HEIGHT,
            padding_x: DEFAULT_PADDING_X,
            padding_y: DEFAULT_PADDING_Y,
            autofocus: false,
        }
    }

    pub fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    pub fn line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    pub fn padding(mut self, x: f32, y: f32) -> Self {
        self.padding_x = x;
        self.padding_y = y;
        self
    }

    /// Requests focus when the terminal is added to the widget tree.
    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    /// Returns the terminal grid for this view's dimensions and text style.
    ///
    /// Use this when an application needs cell coordinates that must match the
    /// terminal's rendered and PTY grid (for example, selecting all visible
    /// cells). The active text measurer resolves the same monospace family used
    /// to paint terminal rows. If the environment has no text measurer, Fission
    /// falls back to a conventional monospace-width estimate.
    pub fn grid_size(&self, env: &fission_core::Env) -> (usize, usize) {
        let cell_width = terminal_cell_width(env, self.font_size);
        self.grid_size_with_cell_width(cell_width)
    }

    fn grid_size_with_cell_width(&self, cell_width: f32) -> (usize, usize) {
        terminal_grid_size(
            self.viewport_width,
            self.viewport_height,
            self.line_height,
            self.padding_x,
            self.padding_y,
            cell_width,
        )
    }
}

impl From<TerminalView> for Widget {
    fn from(component: TerminalView) -> Self {
        let this = &component;
        let (_, view) = fission_core::build::current::<()>();
        let cell_width = terminal_cell_width(view.env(), this.font_size);
        let (cols, rows) = this.grid_size_with_cell_width(cell_width);
        this.session
            .resize_to_grid(cols, rows, this.viewport_width, this.viewport_height);
        let mut snapshot = this.session.snapshot();
        themed_palette(&mut snapshot.palette, &view.env().theme);
        let render_node = Arc::new(TerminalRenderNode::new(
            this.session.clone(),
            snapshot,
            this.viewport_width,
            this.viewport_height,
            this.font_size,
            this.line_height,
            cell_width,
            this.padding_x,
            this.padding_y,
            this.autofocus,
        ));
        let lowerer: Arc<dyn LowerWidget> = render_node.clone();
        let render_object: Arc<dyn CustomRenderObject> = render_node;
        // The terminal owns raw keys and IME, so it has to be reachable by
        // keyboard and announced as an editable surface rather than an opaque
        // painted region. Its semantic node is lowered inside the custom
        // render node so focus routes back up to the terminal's input handler.
        fission_core::internal::custom_render_widget(InternalRenderNode {
            debug_tag: format!("TerminalView({})", this.session.id()),
            lowerer: Some(lowerer),
            render_object: Some(render_object),
        })
    }
}

#[derive(Debug, Clone)]
struct TerminalSnapshot {
    lines: Vec<Line>,
    cols: usize,
    rows: usize,
    cursor_x: usize,
    cursor_y: usize,
    cursor_shape: CursorShape,
    cursor_visible: bool,
    palette: ColorPalette,
    title: String,
    scrollback_offset: usize,
    selection: Option<TerminalSelection>,
    mouse_grabbed: bool,
    alt_screen_active: bool,
}

#[derive(Debug)]
struct TerminalScrollAnchor {
    logical_line: String,
    previous_line: Option<String>,
    next_line: Option<String>,
    cell_offset: usize,
    physical_row: usize,
}

fn for_each_logical_line(screen: &Screen, mut visit: impl FnMut(usize, &str, &[usize]) -> bool) {
    let mut group_start = 0;
    let mut group_text = String::new();
    let mut row_widths = Vec::new();
    let mut done = false;

    screen.for_each_phys_line(|physical_row, line| {
        if done {
            return;
        }
        if row_widths.is_empty() {
            group_start = physical_row;
        }
        row_widths.push(line.len());
        for cell in line.visible_cells() {
            group_text.push_str(cell.str());
        }
        if !line.last_cell_was_wrapped() {
            done = visit(group_start, group_text.trim_end_matches(' '), &row_widths);
            group_text.clear();
            row_widths.clear();
        }
    });

    if !row_widths.is_empty() {
        let normalized = group_text.trim_end_matches(' ');
        visit(group_start, normalized, &row_widths);
    }
}

fn capture_scrollback_anchor(
    screen: &Screen,
    scrollback_offset: usize,
) -> Option<TerminalScrollAnchor> {
    if scrollback_offset == 0 {
        return None;
    }

    let total_rows = screen.scrollback_rows();
    let rows = screen.physical_rows.max(1);
    let max_offset = total_rows.saturating_sub(rows);
    let physical_row = total_rows
        .saturating_sub(max_offset.min(scrollback_offset))
        .saturating_sub(rows);
    let mut anchor: Option<(usize, String, usize)> = None;
    let mut previous_line = String::new();
    let mut has_previous_line = false;
    let mut captured = None;

    for_each_logical_line(screen, |group_start, logical_line, row_widths| {
        if let Some((anchor_row, anchor_line, cell_offset)) = anchor.take() {
            captured = Some(TerminalScrollAnchor {
                logical_line: anchor_line,
                previous_line: has_previous_line.then(|| previous_line.clone()),
                next_line: Some(logical_line.to_owned()),
                cell_offset,
                physical_row: anchor_row,
            });
            return true;
        }

        let group_end = group_start.saturating_add(row_widths.len());
        if physical_row < group_start || physical_row >= group_end {
            previous_line.clear();
            previous_line.push_str(logical_line);
            has_previous_line = true;
            return false;
        }

        let cell_offset: usize = row_widths[..physical_row - group_start].iter().sum();
        anchor = Some((physical_row, logical_line.to_owned(), cell_offset));
        false
    });

    captured.or_else(|| {
        anchor.map(
            |(physical_row, logical_line, cell_offset)| TerminalScrollAnchor {
                logical_line,
                previous_line: has_previous_line.then(|| previous_line.clone()),
                next_line: None,
                cell_offset,
                physical_row,
            },
        )
    })
}

fn restore_scrollback_anchor(screen: &Screen, anchor: &TerminalScrollAnchor) -> usize {
    let mut previous_line = String::new();
    let mut has_previous_line = false;
    let mut pending_candidates = Vec::new();
    let mut best_candidate: Option<(u8, usize, usize)> = None;
    let mut consider_candidate = |row: usize, previous_matches: bool, next_matches: bool| {
        let score = u8::from(previous_matches) + u8::from(next_matches);
        let distance = row.abs_diff(anchor.physical_row);
        if best_candidate.is_none_or(|(best_score, best_distance, _)| {
            score > best_score || (score == best_score && distance < best_distance)
        }) {
            best_candidate = Some((score, distance, row));
        }
    };

    for_each_logical_line(screen, |group_start, logical_line, row_widths| {
        if !pending_candidates.is_empty() {
            let next_matches = anchor.next_line.as_deref() == Some(logical_line);
            for (row, previous_matches) in pending_candidates.drain(..) {
                consider_candidate(row, previous_matches, next_matches);
            }
        }

        if logical_line == anchor.logical_line {
            let row = logical_row_for_cell_offset(group_start, row_widths, anchor.cell_offset);
            let previous_matches = anchor.previous_line.as_deref()
                == has_previous_line.then_some(previous_line.as_str());
            pending_candidates.push((row, previous_matches));
        }

        previous_line.clear();
        previous_line.push_str(logical_line);
        has_previous_line = true;
        false
    });

    for (row, previous_matches) in pending_candidates {
        consider_candidate(row, previous_matches, anchor.next_line.is_none());
    }

    let total_rows = screen.scrollback_rows();
    let max_start = total_rows.saturating_sub(screen.physical_rows.max(1));
    let start = best_candidate
        .map(|(_, _, row)| row)
        .unwrap_or(anchor.physical_row)
        .min(max_start);
    max_start.saturating_sub(start)
}

fn logical_row_for_cell_offset(
    group_start: usize,
    row_widths: &[usize],
    cell_offset: usize,
) -> usize {
    let mut cells_before_row = 0usize;
    for (index, width) in row_widths.iter().copied().enumerate() {
        if cell_offset < cells_before_row.saturating_add(width) || index + 1 == row_widths.len() {
            return group_start + index;
        }
        cells_before_row += width;
    }
    group_start
}

fn resize_terminal_preserving_scrollback(
    terminal: &mut WezTerminal,
    scrollback_offset: &AtomicUsize,
    size: TerminalSize,
) {
    let offset = scrollback_offset.load(Ordering::Relaxed);
    if offset == 0 || terminal.is_alt_screen_active() {
        // The live viewport stays pinned to the bottom. The alternate screen
        // has no primary scrollback; do not overwrite the saved primary offset.
        terminal.resize(size);
        return;
    }
    let screen = terminal.screen();
    if screen.physical_cols == size.cols.max(1) {
        // A height-only resize does not reflow lines. Preserve the stable row
        // directly, without scanning or allocating copies of the scrollback.
        let last_top = screen
            .scrollback_rows()
            .saturating_sub(screen.physical_rows);
        let top = screen.phys_to_stable_row_index(last_top.saturating_sub(offset));
        terminal.resize(size);
        let screen = terminal.screen();
        let last_top = screen
            .scrollback_rows()
            .saturating_sub(screen.physical_rows);
        let top = screen.stable_row_to_phys(top).unwrap_or(0);
        scrollback_offset.store(last_top.saturating_sub(top), Ordering::Relaxed);
        return;
    }
    let anchor = capture_scrollback_anchor(screen, offset);
    terminal.resize(size);
    if let Some(anchor) = anchor {
        let restored_offset = restore_scrollback_anchor(terminal.screen(), &anchor);
        scrollback_offset.store(restored_offset, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TerminalSelection {
    anchor_row: usize,
    anchor_col: usize,
    focus_row: usize,
    focus_col: usize,
}

#[derive(Debug)]
struct TerminalRenderNode {
    session: Arc<TerminalSession>,
    snapshot: TerminalSnapshot,
    viewport_width: f32,
    viewport_height: f32,
    font_size: f32,
    line_height: f32,
    char_width: f32,
    padding_x: f32,
    padding_y: f32,
    autofocus: bool,
}

#[derive(Debug, Clone, PartialEq, Hash)]
struct TerminalRunStyle {
    fg: Color,
    bg: Option<Color>,
    underline: bool,
}

impl TerminalSelection {
    fn normalized(self) -> Self {
        if (self.anchor_row, self.anchor_col) <= (self.focus_row, self.focus_col) {
            self
        } else {
            Self {
                anchor_row: self.focus_row,
                anchor_col: self.focus_col,
                focus_row: self.anchor_row,
                focus_col: self.anchor_col,
            }
        }
    }

    fn is_empty(self) -> bool {
        self.anchor_row == self.focus_row && self.anchor_col == self.focus_col
    }

    fn range_for_row(self, row: usize, cols: usize) -> Option<(usize, usize)> {
        let normalized = self.normalized();
        if row < normalized.anchor_row || row > normalized.focus_row {
            return None;
        }
        let start = if row == normalized.anchor_row {
            normalized.anchor_col.min(cols)
        } else {
            0
        };
        let end = if row == normalized.focus_row {
            normalized.focus_col.min(cols)
        } else {
            cols
        };
        (start < end).then_some((start, end))
    }
}

impl TerminalRenderNode {
    fn new(
        session: Arc<TerminalSession>,
        snapshot: TerminalSnapshot,
        viewport_width: f32,
        viewport_height: f32,
        font_size: f32,
        line_height: f32,
        cell_width: f32,
        padding_x: f32,
        padding_y: f32,
        autofocus: bool,
    ) -> Self {
        Self {
            session,
            snapshot,
            viewport_width,
            viewport_height,
            font_size,
            line_height,
            char_width: cell_width,
            padding_x,
            padding_y,
            autofocus,
        }
    }

    // Paint and IME both take owner-local geometry. The runtime maps the IME
    // rectangle through the panel's position, transforms and scroll offsets.
    fn local_cursor_rect(&self) -> Option<LayoutRect> {
        if !self.snapshot.cursor_visible || self.snapshot.scrollback_offset > 0 {
            return None;
        }
        if self.snapshot.cursor_y >= self.snapshot.rows {
            return None;
        }
        let x = self.padding_x + self.snapshot.cursor_x as f32 * self.char_width;
        let y = self.padding_y + self.snapshot.cursor_y as f32 * self.line_height;
        let (width, height, y_offset) = match self.snapshot.cursor_shape {
            CursorShape::BlinkingUnderline | CursorShape::SteadyUnderline => {
                (self.char_width.max(4.0), 2.0, self.line_height - 2.0)
            }
            CursorShape::BlinkingBlock | CursorShape::SteadyBlock => {
                (self.char_width.max(6.0), self.line_height, 0.0)
            }
            CursorShape::Default | CursorShape::BlinkingBar | CursorShape::SteadyBar => {
                (2.0, self.line_height, 0.0)
            }
        };
        Some(LayoutRect::new(x, y + y_offset, width, height))
    }

    fn point_to_cell(
        &self,
        point: LayoutPoint,
        node_rect: LayoutRect,
    ) -> (usize, usize, isize, isize) {
        let local_x = (point.x - node_rect.origin.x - self.padding_x).max(0.0);
        let local_y = (point.y - node_rect.origin.y - self.padding_y).max(0.0);
        let col = (local_x / self.char_width).floor().max(0.0) as usize;
        let row = (local_y / self.line_height).floor().max(0.0) as usize;
        let col = col.min(self.snapshot.cols.saturating_sub(1));
        let row = row.min(self.snapshot.rows.saturating_sub(1));
        let x_pixel_offset = (local_x - col as f32 * self.char_width).round() as isize;
        let y_pixel_offset = (local_y - row as f32 * self.line_height).round() as isize;
        (row, col, x_pixel_offset, y_pixel_offset)
    }

    fn selection_range_for_row(&self, row: usize) -> Option<(usize, usize)> {
        self.snapshot
            .selection
            .and_then(|selection| selection.range_for_row(row, self.snapshot.cols))
    }

    fn style_for_cell(&self, attrs: &wezterm_term::CellAttributes) -> TerminalRunStyle {
        let mut fg = self.snapshot.palette.resolve_fg(attrs.foreground());
        let mut bg = self.snapshot.palette.resolve_bg(attrs.background());
        let underline = attrs.underline() != wezterm_term::Underline::None;

        if attrs.reverse() {
            std::mem::swap(&mut fg, &mut bg);
        }

        let mut fg_color = to_ir_color(fg);
        if attrs.intensity() == wezterm_term::Intensity::Half {
            fg_color = dim_color(fg_color, 0.72);
        }
        let bg_color = if attrs.background() == ColorAttribute::Default && !attrs.reverse() {
            None
        } else {
            Some(to_ir_color(bg))
        };

        TerminalRunStyle {
            fg: fg_color,
            bg: bg_color,
            underline,
        }
    }

    fn row_runs(&self, line: &Line, base: &TextStyle) -> Vec<TextRun> {
        let mut runs = Vec::new();
        let mut current_style: Option<TerminalRunStyle> = None;
        let mut current_text = String::new();
        let mut cursor_col = 0usize;

        for cell in line.visible_cells() {
            let cell_index = cell.cell_index();
            if cell_index > cursor_col {
                let gap = " ".repeat(cell_index - cursor_col);
                append_run(
                    &mut runs,
                    &mut current_style,
                    &mut current_text,
                    TerminalRunStyle {
                        fg: to_ir_color(self.snapshot.palette.foreground),
                        bg: None,
                        underline: false,
                    },
                    gap,
                    base,
                );
            }

            let mut text = if cell.attrs().invisible() {
                " ".repeat(cell.width().max(1))
            } else {
                cell.str().to_string()
            };
            if text.is_empty() {
                text.push(' ');
            }
            let style = self.style_for_cell(cell.attrs());
            append_run(
                &mut runs,
                &mut current_style,
                &mut current_text,
                style,
                text,
                base,
            );
            cursor_col = cell_index + cell.width().max(1);
        }

        if cursor_col < self.snapshot.cols {
            append_run(
                &mut runs,
                &mut current_style,
                &mut current_text,
                TerminalRunStyle {
                    fg: to_ir_color(self.snapshot.palette.foreground),
                    bg: None,
                    underline: false,
                },
                " ".repeat(self.snapshot.cols - cursor_col),
                base,
            );
        }

        flush_run(&mut runs, &mut current_style, &mut current_text, base);
        if runs.is_empty() {
            runs.push(TextRun {
                text: " ".into(),
                style: base.clone(),
            });
        }
        runs
    }
}

impl LowerWidget for TerminalRenderNode {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        // Keep the focus/accessibility node stable even while the number of
        // terminal rows changes as output arrives.
        let semantics_id = cx.next_node_id();
        let outer_height = self
            .viewport_height
            .max(self.line_height * self.snapshot.rows as f32 + self.padding_y * 2.0);
        let outer_width = self
            .viewport_width
            .max(self.char_width * self.snapshot.cols as f32 + self.padding_x * 2.0);

        let bg_paint = IrBuilder::new(
            cx.next_node_id(),
            Op::Paint(PaintOp::DrawRect {
                fill: Some(Fill::Solid(to_ir_color(self.snapshot.palette.background))),
                stroke: None,
                corner_radius: 0.0,
                shadow: None,
                corner_radii: None,
                border_sides: None,
            }),
        )
        .build(cx);

        let mut row_ids = Vec::with_capacity(self.snapshot.lines.len());
        let text_width = outer_width - self.padding_x * 2.0;
        // The caret and selection advance in cells, including across ANSI
        // colour changes. Use the same monospace family on every run.
        let base = terminal_text_style(
            self.font_size,
            cx.env().theme.tokens.typography.font_family_mono.clone(),
            to_ir_color(self.snapshot.palette.foreground),
        );
        for (row_idx, line) in self.snapshot.lines.iter().enumerate() {
            let row_paint = IrBuilder::new(
                cx.next_node_id(),
                Op::Paint(PaintOp::DrawRichText {
                    runs: self.row_runs(line, &base),
                    paragraph_styles: Vec::new(),
                    display_breaks: Vec::new(),
                    wrap: false,
                    caret_index: None,
                    caret_color: None,
                    caret_width: None,
                    caret_height: None,
                    caret_radius: None,
                    paragraph_style: None,
                }),
            )
            .build(cx);

            let row_layer = if let Some((sel_start, sel_end)) =
                self.selection_range_for_row(row_idx)
            {
                let mut builder = IrBuilder::new(cx.next_node_id(), Op::Layout(LayoutOp::ZStack));
                let rect = IrBuilder::new(
                    cx.next_node_id(),
                    Op::Paint(PaintOp::DrawRect {
                        fill: Some(Fill::Solid(to_ir_color(self.snapshot.palette.selection_bg))),
                        stroke: None,
                        corner_radius: 0.0,
                        shadow: None,
                        corner_radii: None,
                        border_sides: None,
                    }),
                )
                .build(cx);
                let mut positioned = IrBuilder::new(
                    cx.next_node_id(),
                    Op::Layout(LayoutOp::Positioned {
                        left: Some(sel_start as f32 * self.char_width),
                        top: Some(0.0),
                        right: None,
                        bottom: None,
                        width: Some((sel_end.saturating_sub(sel_start)) as f32 * self.char_width),
                        height: Some(self.line_height),
                    }),
                );
                positioned.add_child(rect);
                builder.add_child(positioned.build(cx));
                builder.add_child(row_paint);
                builder.build(cx)
            } else {
                row_paint
            };

            let row_box = {
                let id = cx.next_node_id();
                let mut builder = IrBuilder::new(
                    id,
                    Op::Layout(LayoutOp::Box {
                        width: Some(text_width),
                        height: Some(self.line_height),
                        min_width: None,
                        max_width: None,
                        min_height: None,
                        max_height: None,
                        padding: [0.0; 4],
                        flex_grow: 0.0,
                        flex_shrink: 0.0,
                        aspect_ratio: None,
                    }),
                );
                builder.add_child(row_layer);
                builder.build(cx)
            };
            row_ids.push(row_box);
        }

        let content_column = {
            let id = cx.next_node_id();
            let mut builder = IrBuilder::new(
                id,
                Op::Layout(LayoutOp::Flex {
                    direction: FlexDirection::Column,
                    wrap: fission_ir::op::FlexWrap::NoWrap,
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    padding: [
                        self.padding_y,
                        self.padding_x,
                        self.padding_y,
                        self.padding_x,
                    ],
                    gap: None,
                    line_gap: None,
                    align_items: AlignItems::Stretch,
                    justify_content: fission_ir::op::JustifyContent::Start,
                }),
            );
            builder.add_children(row_ids);
            builder.build(cx)
        };

        let cursor_box = self.local_cursor_rect().map(|rect| {
            let cursor_paint = IrBuilder::new(
                cx.next_node_id(),
                Op::Paint(PaintOp::DrawRect {
                    fill: Some(Fill::Solid(to_ir_color(self.snapshot.palette.cursor_bg))),
                    stroke: None,
                    corner_radius: 0.0,
                    shadow: None,
                    corner_radii: None,
                    border_sides: None,
                }),
            )
            .build(cx);
            let id = cx.next_node_id();
            let mut builder = IrBuilder::new(
                id,
                Op::Layout(LayoutOp::Positioned {
                    left: Some(rect.origin.x),
                    top: Some(rect.origin.y),
                    right: None,
                    bottom: None,
                    width: Some(rect.size.width),
                    height: Some(rect.size.height),
                }),
            );
            builder.add_child(cursor_paint);
            builder.build(cx)
        });

        let layered = {
            let id = cx.next_node_id();
            let mut builder = IrBuilder::new(id, Op::Layout(LayoutOp::ZStack));
            builder.add_child(bg_paint);
            builder.add_child(content_column);
            if let Some(cursor_box) = cursor_box {
                builder.add_child(cursor_box);
            }
            builder.build(cx)
        };

        let outer = {
            let id = cx.next_node_id();
            let mut builder = IrBuilder::new(
                id,
                Op::Layout(LayoutOp::Box {
                    width: Some(outer_width),
                    height: Some(outer_height),
                    min_width: Some(outer_width),
                    max_width: None,
                    min_height: Some(outer_height),
                    max_height: None,
                    padding: [0.0; 4],
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    aspect_ratio: None,
                }),
            );
            builder.add_child(layered);
            builder.build(cx)
        };

        let semantics = Semantics {
            role: fission_ir::Role::TextInput,
            label: Some("Terminal".into()),
            focusable: true,
            autofocus: self.autofocus,
            ..Default::default()
        };
        let mut builder = IrBuilder::new(semantics_id, Op::Semantics(semantics));
        builder.add_child(outer);
        builder.build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        let session_id = self.session.id();
        Some(WidgetId::derived(
            WidgetId::explicit("fission.terminal.session").as_u128(),
            &[session_id as u32, (session_id >> 32) as u32],
        ))
    }

    fn stable_key(&self) -> u64 {
        self.session.id()
    }
}

impl CustomRenderObject for TerminalRenderNode {
    fn is_runtime_dynamic(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn hit_test(&self, _local_point: LayoutPoint, _node_rect: LayoutRect) -> CustomHitResult {
        CustomHitResult::inside(None)
    }

    fn handle_event(
        &self,
        _node_id: WidgetId,
        event: &InputEvent,
        node_rect: LayoutRect,
    ) -> CustomEventResult {
        match event {
            InputEvent::Pointer(PointerEvent::Down { point, button, .. }) => {
                if *button == fission_core::event::PointerButton::Secondary
                    && !self.snapshot.mouse_grabbed
                {
                    return CustomEventResult::ignored();
                }
                self.session.set_focused(true);
                let (row, col, x_pixel_offset, y_pixel_offset) =
                    self.point_to_cell(*point, node_rect);
                if self.snapshot.mouse_grabbed {
                    let _ = self.session.send_mouse_event(
                        row,
                        col,
                        MouseEventKind::Press,
                        map_pointer_button(button),
                        0,
                        x_pixel_offset,
                        y_pixel_offset,
                    );
                } else {
                    self.session.begin_selection(row, col);
                }
                CustomEventResult::consumed()
            }
            InputEvent::Pointer(PointerEvent::Move { point, .. }) => {
                let (row, col, x_pixel_offset, y_pixel_offset) =
                    self.point_to_cell(*point, node_rect);
                if self.snapshot.mouse_grabbed {
                    let _ = self.session.send_mouse_event(
                        row,
                        col,
                        MouseEventKind::Move,
                        TermMouseButton::None,
                        0,
                        x_pixel_offset,
                        y_pixel_offset,
                    );
                } else if self.session.is_selecting() {
                    self.session.update_selection(row, col);
                } else {
                    return CustomEventResult::ignored();
                }
                CustomEventResult::consumed()
            }
            InputEvent::Pointer(PointerEvent::Up { point, button, .. }) => {
                if *button == fission_core::event::PointerButton::Secondary
                    && !self.snapshot.mouse_grabbed
                {
                    return CustomEventResult::ignored();
                }
                let (row, col, x_pixel_offset, y_pixel_offset) =
                    self.point_to_cell(*point, node_rect);
                if self.snapshot.mouse_grabbed {
                    let _ = self.session.send_mouse_event(
                        row,
                        col,
                        MouseEventKind::Release,
                        map_pointer_button(button),
                        0,
                        x_pixel_offset,
                        y_pixel_offset,
                    );
                } else {
                    self.session.finish_selection(row, col);
                }
                CustomEventResult::consumed()
            }
            InputEvent::Pointer(PointerEvent::Scroll { point, delta, .. }) => {
                let lines = if delta.y.abs() < 1.0 {
                    1
                } else {
                    delta.y.abs().round() as usize
                };
                if self.snapshot.mouse_grabbed || self.snapshot.alt_screen_active {
                    let (row, col, x_pixel_offset, y_pixel_offset) =
                        self.point_to_cell(*point, node_rect);
                    let button = if delta.y >= 0.0 {
                        TermMouseButton::WheelDown(lines)
                    } else {
                        TermMouseButton::WheelUp(lines)
                    };
                    let _ = self.session.send_mouse_event(
                        row,
                        col,
                        MouseEventKind::Press,
                        button,
                        0,
                        x_pixel_offset,
                        y_pixel_offset,
                    );
                } else {
                    let signed_lines = if delta.y.abs() < 1.0 {
                        delta.y.signum() as i32
                    } else {
                        (delta.y / self.line_height).round() as i32
                    };
                    self.session.scroll_scrollback(signed_lines);
                }
                CustomEventResult::consumed()
            }
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code,
                text,
                modifiers,
            }) if *modifiers & (MOD_ALT | MOD_CTRL | MOD_SUPER) == 0
                && !text.is_empty()
                && !matches!(key_code, KeyCode::Char(key) if text.chars().eq([*key])) =>
            {
                // A remap or multiple scalars replace the logical key. A
                // matching character keeps its negotiated key encoding below.
                if self.session.send_committed_text(text).is_ok() {
                    CustomEventResult::consumed()
                } else {
                    CustomEventResult::ignored()
                }
            }
            InputEvent::Keyboard(
                KeyEvent::Down {
                    key_code,
                    modifiers,
                }
                | KeyEvent::DownWithText {
                    key_code,
                    modifiers,
                    ..
                },
            ) => {
                if is_primary_shortcut(*modifiers) {
                    match key_code {
                        KeyCode::Char('c') | KeyCode::Char('C') => {
                            if self
                                .session
                                .copy_selection_to_clipboard()
                                .ok()
                                .flatten()
                                .is_some()
                            {
                                return CustomEventResult::consumed();
                            }
                        }
                        KeyCode::Char('v') | KeyCode::Char('V') => {
                            if self.session.paste_clipboard().is_ok() {
                                return CustomEventResult::consumed();
                            }
                        }
                        _ => {}
                    }
                }
                let Some(key) = map_key_code(key_code) else {
                    return CustomEventResult::consumed();
                };
                if self.session.send_key(key, *modifiers).is_ok() {
                    return CustomEventResult::consumed();
                }
                CustomEventResult::ignored()
            }
            InputEvent::Ime(ImeEvent::Commit { text }) => {
                if self.session.send_committed_text(text).is_ok() {
                    return CustomEventResult::consumed();
                }
                CustomEventResult::ignored()
            }
            InputEvent::Ime(ImeEvent::Preedit { .. }) => CustomEventResult::consumed(),
            _ => CustomEventResult::ignored(),
        }
    }

    fn ime_cursor_area(&self, _node_rect: LayoutRect) -> Option<LayoutRect> {
        self.local_cursor_rect()
    }

    fn blur_actions(&self, _node_id: WidgetId) -> Vec<(WidgetId, fission_core::ActionEnvelope)> {
        self.session.set_focused(false);
        Vec::new()
    }
}

impl TerminalSession {
    pub fn spawn(config: TerminalLaunchConfig) -> Result<Arc<Self>> {
        let pty_system = native_pty_system();
        let initial_size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty_system
            .openpty(initial_size)
            .context("failed to create PTY")?;

        let mut command = if let Some(program) = &config.program {
            let mut command = CommandBuilder::new(program);
            command.args(config.args.iter());
            command
        } else {
            CommandBuilder::new_default_prog()
        };
        if let Some(cwd) = &config.cwd {
            command.cwd(cwd.as_os_str());
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        for (key, value) in &config.env {
            command.env(key, value);
        }

        let child = pair
            .slave
            .spawn_command(command)
            .context("failed to spawn terminal child")?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .context("failed to clone PTY reader")?;
        let writer = Arc::new(Mutex::new(
            pair.master
                .take_writer()
                .context("failed to acquire PTY writer")?,
        ));
        let terminal_config = Arc::new(FissionTerminalConfig::default());
        let terminal = WezTerminal::new(
            TerminalSize {
                rows: initial_size.rows as usize,
                cols: initial_size.cols as usize,
                pixel_width: 0,
                pixel_height: 0,
                dpi: 96,
            },
            terminal_config,
            "fission",
            env!("CARGO_PKG_VERSION"),
            Box::new(SharedWriter {
                inner: writer.clone(),
            }),
        );

        let session = Arc::new(Self {
            inner: Arc::new(TerminalSessionInner {
                id: NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed),
                terminal: Mutex::new(terminal),
                master: Mutex::new(pair.master),
                child: Mutex::new(child),
                writer: writer.clone(),
                dirty: AtomicBool::new(true),
                focused: AtomicBool::new(false),
                scrollback_offset: AtomicUsize::new(0),
                cols: AtomicUsize::new(initial_size.cols as usize),
                rows: AtomicUsize::new(initial_size.rows as usize),
                exited: AtomicBool::new(false),
                selection: Mutex::new(None),
                selection_drag_active: AtomicBool::new(false),
            }),
        });

        let session_for_thread = session.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; READ_BUF_SIZE];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        session_for_thread
                            .inner
                            .exited
                            .store(true, Ordering::Relaxed);
                        session_for_thread.mark_dirty();
                        break;
                    }
                    Ok(n) => {
                        if let Ok(mut terminal) = session_for_thread.inner.terminal.lock() {
                            terminal.advance_bytes(&buf[..n]);
                        }
                        session_for_thread.mark_dirty();
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        session_for_thread
                            .inner
                            .exited
                            .store(true, Ordering::Relaxed);
                        session_for_thread.mark_dirty();
                        break;
                    }
                }
            }
        });

        Ok(session)
    }

    pub fn id(&self) -> u64 {
        self.inner.id
    }

    pub fn mark_dirty(&self) {
        self.inner.dirty.store(true, Ordering::Relaxed);
    }

    pub fn take_dirty(&self) -> bool {
        self.inner.dirty.swap(false, Ordering::Relaxed)
    }

    pub fn set_focused(&self, focused: bool) {
        self.inner.focused.store(focused, Ordering::Relaxed);
        if let Ok(mut terminal) = self.inner.terminal.lock() {
            terminal.focus_changed(focused);
        }
        self.mark_dirty();
    }

    pub fn is_selecting(&self) -> bool {
        self.inner.selection_drag_active.load(Ordering::Relaxed)
    }

    pub fn begin_selection(&self, row: usize, col: usize) {
        if let Ok(mut selection) = self.inner.selection.lock() {
            *selection = Some(TerminalSelection {
                anchor_row: row,
                anchor_col: col,
                focus_row: row,
                focus_col: col,
            });
        }
        self.inner
            .selection_drag_active
            .store(true, Ordering::Relaxed);
        self.mark_dirty();
    }

    pub fn update_selection(&self, row: usize, col: usize) {
        if let Ok(mut selection) = self.inner.selection.lock() {
            if let Some(selection) = selection.as_mut() {
                selection.focus_row = row;
                selection.focus_col = col;
                self.mark_dirty();
            }
        }
    }

    pub fn finish_selection(&self, row: usize, col: usize) {
        self.inner
            .selection_drag_active
            .store(false, Ordering::Relaxed);
        self.update_selection(row, col);
    }

    pub fn clear_selection(&self) {
        if let Ok(mut selection) = self.inner.selection.lock() {
            *selection = None;
        }
        self.inner
            .selection_drag_active
            .store(false, Ordering::Relaxed);
        self.mark_dirty();
    }

    pub fn send_text(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.clear_selection();
        self.inner.scrollback_offset.store(0, Ordering::Relaxed);
        let mut writer = self.writer_lock().context("terminal writer unavailable")?;
        writer.write_all(text.as_bytes())?;
        writer.flush()?;
        Ok(())
    }

    pub fn send_key(&self, key: TermKeyCode, modifiers: u8) -> Result<()> {
        self.send_keys([key], map_modifiers(modifiers))
    }

    fn send_committed_text(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.clear_selection();
        // The emulator queues keys on a worker. Writing directly to the PTY
        // here can overtake earlier keys. The input source already applied
        // the layout and modifiers, and this isn't a bracketed paste.
        self.send_keys(text.chars().map(TermKeyCode::Char), KeyModifiers::NONE)
    }

    fn send_keys(
        &self,
        keys: impl IntoIterator<Item = TermKeyCode>,
        modifiers: KeyModifiers,
    ) -> Result<()> {
        self.inner.scrollback_offset.store(0, Ordering::Relaxed);
        let mut terminal = self
            .inner
            .terminal
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal state poisoned"))?;
        for key in keys {
            terminal.key_down(key, modifiers)?;
        }
        Ok(())
    }

    pub fn paste_clipboard(&self) -> Result<()> {
        let mut clipboard = Clipboard::new().context("terminal clipboard unavailable")?;
        let text = clipboard.get_text().unwrap_or_default();
        if text.is_empty() {
            return Ok(());
        }
        self.clear_selection();
        self.inner.scrollback_offset.store(0, Ordering::Relaxed);
        let mut terminal = self
            .inner
            .terminal
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal state poisoned"))?;
        terminal.send_paste(&text)?;
        self.mark_dirty();
        Ok(())
    }

    pub fn copy_selection_to_clipboard(&self) -> Result<Option<String>> {
        let snapshot = self.snapshot();
        let Some(selection) = snapshot.selection else {
            return Ok(None);
        };
        if selection.is_empty() {
            return Ok(None);
        }
        let text = extract_selection_text(&snapshot, selection);
        if text.is_empty() {
            return Ok(None);
        }
        let mut clipboard = Clipboard::new().context("terminal clipboard unavailable")?;
        clipboard.set_text(text.clone())?;
        Ok(Some(text))
    }

    pub fn send_mouse_event(
        &self,
        row: usize,
        col: usize,
        kind: MouseEventKind,
        button: TermMouseButton,
        modifiers: u8,
        x_pixel_offset: isize,
        y_pixel_offset: isize,
    ) -> Result<()> {
        self.inner.scrollback_offset.store(0, Ordering::Relaxed);
        let mut terminal = self
            .inner
            .terminal
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal state poisoned"))?;
        terminal.mouse_event(MouseEvent {
            kind,
            x: col,
            y: row as i64,
            x_pixel_offset,
            y_pixel_offset,
            button,
            modifiers: map_modifiers(modifiers),
        })?;
        self.mark_dirty();
        Ok(())
    }

    pub fn scroll_scrollback(&self, delta_lines: i32) {
        let (max_scrollback, current) = {
            let terminal = match self.inner.terminal.lock() {
                Ok(terminal) => terminal,
                Err(_) => return,
            };
            let screen = terminal.screen();
            let max = screen
                .scrollback_rows()
                .saturating_sub(screen.physical_rows);
            (max, self.inner.scrollback_offset.load(Ordering::Relaxed))
        };

        let next = if delta_lines < 0 {
            current.saturating_add(delta_lines.unsigned_abs() as usize)
        } else {
            current.saturating_sub(delta_lines as usize)
        }
        .min(max_scrollback);

        if next != current {
            self.inner.scrollback_offset.store(next, Ordering::Relaxed);
            self.mark_dirty();
        }
    }

    /// Resizes the PTY and terminal model using a conventional monospace cell
    /// width estimate. Composed [`TerminalView`]s use their environment's actual
    /// text measurer instead; applications that need matching cell coordinates
    /// should use [`TerminalView::grid_size`].
    pub fn resize_for_viewport(
        &self,
        viewport_width: f32,
        viewport_height: f32,
        font_size: f32,
        line_height: f32,
    ) {
        let (cols, rows) = terminal_grid_size(
            viewport_width,
            viewport_height,
            line_height,
            DEFAULT_PADDING_X,
            DEFAULT_PADDING_Y,
            estimated_cell_width(font_size),
        );
        self.resize_to_grid(cols, rows, viewport_width, viewport_height);
    }

    fn resize_to_grid(&self, cols: usize, rows: usize, viewport_width: f32, viewport_height: f32) {
        let prev_cols = self.inner.cols.load(Ordering::Relaxed);
        let prev_rows = self.inner.rows.load(Ordering::Relaxed);
        if prev_cols == cols && prev_rows == rows {
            return;
        }

        self.inner.cols.store(cols, Ordering::Relaxed);
        self.inner.rows.store(rows, Ordering::Relaxed);

        if let Ok(master) = self.inner.master.lock() {
            let _ = master.resize(PtySize {
                rows: rows.min(u16::MAX as usize) as u16,
                cols: cols.min(u16::MAX as usize) as u16,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        if let Ok(mut terminal) = self.inner.terminal.lock() {
            resize_terminal_preserving_scrollback(
                &mut terminal,
                &self.inner.scrollback_offset,
                TerminalSize {
                    rows,
                    cols,
                    pixel_width: viewport_width.max(0.0) as usize,
                    pixel_height: viewport_height.max(0.0) as usize,
                    dpi: 96,
                },
            );
        }
        self.mark_dirty();
    }

    fn snapshot(&self) -> TerminalSnapshot {
        let terminal = self.inner.terminal.lock().expect("terminal state poisoned");
        let screen = terminal.screen();
        let total_rows = screen.scrollback_rows();
        let rows = screen.physical_rows.max(1);
        let cols = screen.physical_cols.max(1);
        let scrollback_offset = self
            .inner
            .scrollback_offset
            .load(Ordering::Relaxed)
            .min(total_rows.saturating_sub(rows));
        let end = total_rows.saturating_sub(scrollback_offset);
        let start = end.saturating_sub(rows);
        let lines = screen.lines_in_phys_range(start..end.min(total_rows));
        let cursor = terminal.cursor_pos();
        TerminalSnapshot {
            lines,
            cols,
            rows,
            cursor_x: cursor.x.min(cols.saturating_sub(1)),
            cursor_y: (cursor.y.max(0) as usize).min(rows.saturating_sub(1)),
            cursor_shape: cursor.shape,
            cursor_visible: self.inner.focused.load(Ordering::Relaxed)
                && matches!(cursor.visibility, CursorVisibility::Visible),
            palette: terminal.get_config().color_palette(),
            title: terminal.get_title().to_string(),
            scrollback_offset,
            selection: self
                .inner
                .selection
                .lock()
                .ok()
                .and_then(|selection| *selection),
            mouse_grabbed: terminal.is_mouse_grabbed(),
            alt_screen_active: terminal.is_alt_screen_active(),
        }
    }

    pub fn title(&self) -> String {
        self.snapshot().title
    }

    fn writer_lock(&self) -> Result<std::sync::MutexGuard<'_, Box<dyn Write + Send>>> {
        self.inner
            .writer
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal writer poisoned"))
    }
}

fn map_modifiers(modifiers: u8) -> KeyModifiers {
    let mut mapped = KeyModifiers::NONE;
    if (modifiers & 1) != 0 {
        mapped |= KeyModifiers::SHIFT;
    }
    if (modifiers & 2) != 0 {
        mapped |= KeyModifiers::ALT;
    }
    if (modifiers & 4) != 0 {
        mapped |= KeyModifiers::CTRL;
    }
    if (modifiers & 8) != 0 {
        mapped |= KeyModifiers::SUPER;
    }
    mapped
}

fn is_primary_shortcut(modifiers: u8) -> bool {
    (modifiers & 4) != 0 || (modifiers & 8) != 0
}

fn map_pointer_button(button: &fission_core::event::PointerButton) -> TermMouseButton {
    match button {
        fission_core::event::PointerButton::Primary => TermMouseButton::Left,
        fission_core::event::PointerButton::Secondary => TermMouseButton::Right,
        fission_core::event::PointerButton::Middle => TermMouseButton::Middle,
        fission_core::event::PointerButton::Other(_) => TermMouseButton::None,
    }
}

fn map_key_code(key: &KeyCode) -> Option<TermKeyCode> {
    Some(match key {
        KeyCode::Space => TermKeyCode::Char(' '),
        KeyCode::Shift => return None,
        KeyCode::Enter => TermKeyCode::Enter,
        KeyCode::Escape => TermKeyCode::Escape,
        KeyCode::Backspace => TermKeyCode::Backspace,
        KeyCode::Delete => TermKeyCode::Delete,
        KeyCode::Tab => TermKeyCode::Tab,
        KeyCode::Left => TermKeyCode::LeftArrow,
        KeyCode::Right => TermKeyCode::RightArrow,
        KeyCode::Up => TermKeyCode::UpArrow,
        KeyCode::Down => TermKeyCode::DownArrow,
        KeyCode::Home => TermKeyCode::Home,
        KeyCode::End => TermKeyCode::End,
        KeyCode::PageUp => TermKeyCode::PageUp,
        KeyCode::PageDown => TermKeyCode::PageDown,
        KeyCode::Insert => TermKeyCode::Insert,
        KeyCode::Char(ch) => TermKeyCode::Char(*ch),
        key => TermKeyCode::Function(key.function_number()?),
    })
}

fn extract_selection_text(snapshot: &TerminalSnapshot, selection: TerminalSelection) -> String {
    let selection = selection.normalized();
    let mut parts = Vec::new();
    for row in selection.anchor_row..=selection.focus_row {
        let Some(line) = snapshot.lines.get(row) else {
            continue;
        };
        let Some((start_col, end_col)) = selection.range_for_row(row, snapshot.cols) else {
            continue;
        };
        let plain = plain_line_text(line, snapshot.cols);
        let chars: Vec<char> = plain.chars().collect();
        if start_col >= chars.len() {
            parts.push(String::new());
        } else {
            parts.push(chars[start_col..end_col.min(chars.len())].iter().collect());
        }
    }
    parts.join("\n")
}

fn plain_line_text(line: &Line, cols: usize) -> String {
    let mut text = String::with_capacity(cols);
    let mut cursor_col = 0usize;
    for cell in line.visible_cells() {
        let cell_index = cell.cell_index();
        while cursor_col < cell_index {
            text.push(' ');
            cursor_col += 1;
        }
        if cell.attrs().invisible() {
            for _ in 0..cell.width().max(1) {
                text.push(' ');
                cursor_col += 1;
            }
            continue;
        }
        let cell_text = cell.str();
        if cell_text.is_empty() {
            text.push(' ');
            cursor_col += 1;
        } else {
            text.push_str(cell_text);
            cursor_col += cell.width().max(1);
            for _ in 1..cell.width().max(1) {
                text.push(' ');
            }
        }
    }
    while text.chars().count() < cols {
        text.push(' ');
    }
    text
}

/// Takes the terminal's ground, default text, cursor and selection from the
/// theme so the surface follows light and dark; the ANSI colours programs ask
/// for by number stay as the palette defines them.
fn themed_palette(palette: &mut ColorPalette, theme: &fission_theme::Theme) {
    let colors = &theme.tokens.colors;
    let defaults = ColorPalette::default();
    let srgba =
        |color: Color| wezterm_term::color::SrgbaTuple::from((color.r, color.g, color.b, color.a));
    // The theme supplies terminal defaults, but an application running in the
    // terminal may change these palette entries (for example with OSC 10/11/12).
    // Do not overwrite a value the session has made explicit.
    if palette.background == defaults.background {
        palette.background = srgba(colors.surface_sunken);
    }
    if palette.foreground == defaults.foreground {
        palette.foreground = srgba(colors.text_primary);
    }
    if palette.cursor_bg == defaults.cursor_bg {
        palette.cursor_bg = srgba(colors.text_primary);
    }
    if palette.cursor_border == defaults.cursor_border {
        palette.cursor_border = srgba(colors.text_primary);
    }
    if palette.cursor_fg == defaults.cursor_fg {
        palette.cursor_fg = srgba(colors.surface_sunken);
    }
    if palette.selection_bg == defaults.selection_bg {
        palette.selection_bg = srgba(colors.primary_subtle);
    }
    if palette.selection_fg == defaults.selection_fg {
        palette.selection_fg = srgba(colors.text_primary);
    }
}

fn to_ir_color(color: wezterm_term::color::SrgbaTuple) -> Color {
    let (r, g, b, a) = color.to_srgb_u8();
    Color { r, g, b, a }
}

fn dim_color(color: Color, factor: f32) -> Color {
    Color {
        r: ((color.r as f32) * factor).round().clamp(0.0, 255.0) as u8,
        g: ((color.g as f32) * factor).round().clamp(0.0, 255.0) as u8,
        b: ((color.b as f32) * factor).round().clamp(0.0, 255.0) as u8,
        a: color.a,
    }
}

fn append_run(
    runs: &mut Vec<TextRun>,
    current_style: &mut Option<TerminalRunStyle>,
    current_text: &mut String,
    style: TerminalRunStyle,
    text: String,
    base: &TextStyle,
) {
    if current_style.as_ref() == Some(&style) {
        current_text.push_str(&text);
        return;
    }
    flush_run(runs, current_style, current_text, base);
    *current_style = Some(style);
    current_text.push_str(&text);
}

fn flush_run(
    runs: &mut Vec<TextRun>,
    current_style: &mut Option<TerminalRunStyle>,
    current_text: &mut String,
    base: &TextStyle,
) {
    let Some(style) = current_style.take() else {
        current_text.clear();
        return;
    };
    if current_text.is_empty() {
        return;
    }
    runs.push(TextRun {
        text: std::mem::take(current_text),
        style: TextStyle {
            color: style.fg,
            underline: style.underline,
            background_color: style.bg,
            ..base.clone()
        },
    });
}

#[cfg(test)]
#[path = "terminal/keyboard_tests.rs"]
mod keyboard_tests;

#[cfg(all(test, unix))]
#[path = "terminal/pointer_tests.rs"]
mod pointer_tests;

#[cfg(all(test, unix))]
#[path = "terminal/metrics_tests.rs"]
mod metrics_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use wezterm_term::{Cell, Line};

    fn test_terminal(cols: usize, rows: usize) -> WezTerminal {
        WezTerminal::new(
            TerminalSize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
                dpi: 96,
            },
            Arc::new(FissionTerminalConfig::default()),
            "test",
            "0",
            Box::new(Vec::<u8>::new()),
        )
    }

    fn viewport_lines(terminal: &WezTerminal, scrollback_offset: usize) -> Vec<String> {
        let screen = terminal.screen();
        let rows = screen.physical_rows.max(1);
        let total_rows = screen.scrollback_rows();
        let max_offset = total_rows.saturating_sub(rows);
        let end = total_rows.saturating_sub(scrollback_offset.min(max_offset));
        let start = end.saturating_sub(rows);
        screen
            .lines_in_phys_range(start..end.min(total_rows))
            .iter()
            .map(|line| {
                line.visible_cells().fold(String::new(), |mut text, cell| {
                    text.push_str(cell.str());
                    text
                })
            })
            .collect()
    }

    #[test]
    fn terminal_key_mapping_preserves_insert() {
        assert_eq!(map_key_code(&KeyCode::Insert), Some(TermKeyCode::Insert));
    }

    #[test]
    fn terminal_key_mapping_preserves_function_numbers() {
        for number in 1..=24 {
            let key = KeyCode::from_function_number(number).unwrap();
            assert_eq!(map_key_code(&key), Some(TermKeyCode::Function(number)));
        }
    }

    #[test]
    fn terminal_surface_follows_the_theme_in_light_and_dark() {
        use fission_theme::{DesignMode, DesignSystem, FissionDefaultDesignSystem};
        let themed = |mode| {
            let theme = FissionDefaultDesignSystem::theme(mode);
            let mut palette = ColorPalette::default();
            themed_palette(&mut palette, &theme);
            (palette, theme.tokens.colors.clone())
        };
        let (light, light_colors) = themed(DesignMode::Light);
        let (dark, dark_colors) = themed(DesignMode::Dark);

        assert_eq!(to_ir_color(light.background), light_colors.surface_sunken);
        assert_eq!(to_ir_color(dark.background), dark_colors.surface_sunken);
        assert_eq!(to_ir_color(light.foreground), light_colors.text_primary);
        assert_eq!(to_ir_color(dark.foreground), dark_colors.text_primary);
        assert_ne!(light.background, dark.background);
        // ANSI colours requested by number keep the terminal palette.
        assert_eq!(light.colors, ColorPalette::default().colors);
    }

    #[test]
    fn terminal_theme_does_not_replace_session_palette_changes() {
        use fission_theme::{DesignMode, DesignSystem, FissionDefaultDesignSystem};
        let explicit = wezterm_term::color::SrgbaTuple::from((12, 34, 56, 255));
        let mut palette = ColorPalette {
            background: explicit,
            cursor_bg: explicit,
            ..ColorPalette::default()
        };

        themed_palette(
            &mut palette,
            &FissionDefaultDesignSystem::theme(DesignMode::Light),
        );

        assert_eq!(palette.background, explicit);
        assert_eq!(palette.cursor_bg, explicit);
    }

    #[test]
    fn selection_range_is_normalized_per_row() {
        let selection = TerminalSelection {
            anchor_row: 2,
            anchor_col: 8,
            focus_row: 0,
            focus_col: 3,
        };
        assert_eq!(selection.range_for_row(0, 20), Some((3, 20)));
        assert_eq!(selection.range_for_row(1, 20), Some((0, 20)));
        assert_eq!(selection.range_for_row(2, 20), Some((0, 8)));
    }

    #[test]
    fn extract_selection_text_spans_multiple_rows() {
        let mut line0 = Line::with_width(24, 0);
        line0.set_cell(
            0,
            Cell::new_grapheme("alpha".into(), Default::default(), None),
            0,
        );
        let mut line1 = Line::with_width(24, 0);
        line1.set_cell(
            0,
            Cell::new_grapheme("beta".into(), Default::default(), None),
            0,
        );
        let snapshot = TerminalSnapshot {
            lines: vec![line0, line1],
            cols: 24,
            rows: 2,
            cursor_x: 0,
            cursor_y: 0,
            cursor_shape: CursorShape::SteadyBar,
            cursor_visible: false,
            palette: ColorPalette::default(),
            title: String::new(),
            scrollback_offset: 0,
            selection: None,
            mouse_grabbed: false,
            alt_screen_active: false,
        };
        let text = extract_selection_text(
            &snapshot,
            TerminalSelection {
                anchor_row: 0,
                anchor_col: 1,
                focus_row: 1,
                focus_col: 2,
            },
        );
        assert!(text.starts_with("lpha"));
        assert!(text.ends_with("be"));
    }

    #[test]
    fn resize_preserves_scrollback_anchor_across_reflow() {
        let mut terminal = test_terminal(16, 5);
        let output = (0..40)
            .map(|index| format!("row-{index:02} {}", "wrapped-content-".repeat(3)))
            .collect::<Vec<_>>()
            .join("\r\n");
        terminal.advance_bytes(output.as_bytes());

        // Use an anchor well inside history so it remains reachable when the
        // wider and taller viewport reduces the maximum scrollback offset.
        let scrollback_offset = AtomicUsize::new(24);
        let before = capture_scrollback_anchor(terminal.screen(), 24).expect("initial top row");
        assert!(before.logical_line.starts_with("row-"));

        // Re-selecting the same session without changing its viewport is the
        // baseline: it must expose the same top logical row as before.
        let reselected_without_resize =
            capture_scrollback_anchor(terminal.screen(), scrollback_offset.load(Ordering::Relaxed))
                .expect("reselected top row");
        assert_eq!(reselected_without_resize.logical_line, before.logical_line);

        resize_terminal_preserving_scrollback(
            &mut terminal,
            &scrollback_offset,
            TerminalSize {
                rows: 8,
                cols: 28,
                pixel_width: 0,
                pixel_height: 0,
                dpi: 96,
            },
        );

        let after =
            capture_scrollback_anchor(terminal.screen(), scrollback_offset.load(Ordering::Relaxed))
                .expect("resized top row");
        assert_eq!(after.logical_line, reselected_without_resize.logical_line);
    }

    #[test]
    fn height_only_resize_keeps_the_same_top_row_in_history() {
        let mut terminal = test_terminal(20, 5);
        let output = (0..40)
            .map(|row| format!("unique row {row:02}\r\n"))
            .collect::<String>();
        terminal.advance_bytes(output.as_bytes());
        let offset = AtomicUsize::new(12);
        let before = viewport_lines(&terminal, 12)[0].clone();
        resize_terminal_preserving_scrollback(
            &mut terminal,
            &offset,
            TerminalSize {
                rows: 8,
                cols: 20,
                pixel_width: 0,
                pixel_height: 0,
                dpi: 96,
            },
        );
        assert_eq!(
            viewport_lines(&terminal, offset.load(Ordering::Relaxed))[0],
            before
        );
    }

    #[test]
    fn alternate_screen_resize_does_not_clear_saved_primary_offset() {
        let mut terminal = test_terminal(20, 5);
        let output = (0..40)
            .map(|row| format!("history {row:02}\r\n"))
            .collect::<String>();
        terminal.advance_bytes(output.as_bytes());
        let offset = AtomicUsize::new(12);
        terminal.advance_bytes(b"\x1b[?1049hfull screen application");
        assert!(terminal.is_alt_screen_active());
        resize_terminal_preserving_scrollback(
            &mut terminal,
            &offset,
            TerminalSize {
                rows: 8,
                cols: 28,
                pixel_width: 0,
                pixel_height: 0,
                dpi: 96,
            },
        );
        terminal.advance_bytes(b"\x1b[?1049l");
        assert!(!terminal.is_alt_screen_active());
        assert_eq!(offset.load(Ordering::Relaxed), 12);
    }
}
