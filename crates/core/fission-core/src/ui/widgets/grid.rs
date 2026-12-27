use crate::authoring::Lower;
use crate::lowering::{IrBuilder, LoweringContext};
use crate::ui::Widget;
use fission_ir::{
    op::{
        BoxAlignment, GridBreakpoint, GridPlacement, GridTemplate, GridTrack, LayoutOp, Length, Op,
    },
    WidgetId,
};
use serde::{Deserialize, Serialize};

/// A CSS-grid-style layout container.
///
/// Define column and row tracks with [`GridTrack`] values (points, fractions,
/// percentages, intrinsic tracks, `minmax`, fixed repeat, `auto_fit`, or
/// `auto_fill`) and place children using [`GridItem`].
///
/// # Example
///
/// ```rust,ignore
/// const CARD_MIN_WIDTH: f32 = 220.0;
///
/// Grid {
///     columns: vec![GridTrack::auto_fit(GridTrack::minmax(
///         GridTrack::Points(CARD_MIN_WIDTH),
///         GridTrack::Fr(1.0),
///     ))],
///     rows: vec![GridTrack::Auto],
///     column_gap: Some(tokens.spacing.m),
///     row_gap: Some(tokens.spacing.m),
///     children: widgets![CardA, CardB, CardC],
///     ..Default::default()
/// }
/// ```
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Grid {
    /// Explicit node identity.
    pub id: Option<WidgetId>,
    /// Grid children (typically [`GridItem`] nodes).
    pub children: Vec<Widget>,
    /// Column track definitions.
    pub columns: Vec<GridTrack>,
    /// Row track definitions.
    pub rows: Vec<GridTrack>,
    /// Horizontal gap between columns in layout points.
    pub column_gap: Option<f32>,
    /// Vertical gap between rows in layout points.
    pub row_gap: Option<f32>,
    /// Padding `[left, right, top, bottom]`.
    pub padding: [f32; 4],
    /// Alternate layouts for the same children, in ascending minimum-width order.
    /// The last matching template wins. Unlike `Responsive`, this keeps a
    /// single copy of each stateful control and each browser island.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breakpoints: Vec<GridBreakpoint>,
}

impl Grid {
    fn layout(&self) -> LayoutOp {
        if self.breakpoints.is_empty() {
            return LayoutOp::Grid {
                columns: self.columns.clone(),
                rows: self.rows.clone(),
                column_gap: self.column_gap,
                row_gap: self.row_gap,
                padding: self.padding,
            };
        }
        LayoutOp::ResponsiveGrid {
            base: Box::new(GridTemplate {
                columns: self.columns.clone(),
                rows: self.rows.clone(),
                column_gap: self.column_gap.map(Length::points),
                row_gap: self.row_gap.map(Length::points),
                align_items: BoxAlignment::Stretch,
                placements: Vec::new(),
            }),
            breakpoints: self.breakpoints.clone(),
            padding: self.padding,
        }
    }
}

impl Lower for Grid {
    fn lower(&self, cx: &mut LoweringContext) -> WidgetId {
        let id = self.id.map(Into::into).unwrap_or_else(|| cx.next_node_id());
        let builder = cx.with_scope(id, |cx| {
            let mut builder = IrBuilder::new(id, Op::Layout(self.layout()));

            for child in &self.children {
                builder.add_child(child.lower(cx));
            }

            builder
        });
        builder.build(cx)
    }
}

/// A child placed within a [`Grid`] at a specific row/column position.
///
/// Use [`cell`](GridItem::cell) to set the row and column, and
/// [`span`](GridItem::span) to span multiple tracks.
///
/// # Example
///
/// ```rust,ignore
/// GridItem::new(content)
///     .cell(2, 1)       // row 2, column 1
///     .span(1, 2)        // span 1 row, 2 columns
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridItem {
    /// Explicit node identity.
    pub id: Option<WidgetId>,
    /// The child widget placed in the grid cell.
    pub child: Widget,
    /// Starting row (1-indexed line or Auto).
    pub row_start: GridPlacement,
    /// Ending row (Auto or Span).
    pub row_end: GridPlacement,
    /// Starting column (1-indexed line or Auto).
    pub col_start: GridPlacement,
    /// Ending column (Auto or Span).
    pub col_end: GridPlacement,
}

impl Default for GridItem {
    fn default() -> Self {
        Self {
            id: None,
            // Default child: empty Row
            child: crate::ui::Row::default().into(),
            row_start: GridPlacement::Auto,
            row_end: GridPlacement::Auto,
            col_start: GridPlacement::Auto,
            col_end: GridPlacement::Auto,
        }
    }
}

impl GridItem {
    pub fn new(child: impl Into<Widget>) -> Self {
        Self {
            child: child.into(),
            ..Default::default()
        }
    }

    pub fn cell(mut self, row: i16, col: i16) -> Self {
        self.row_start = GridPlacement::Line(row);
        self.col_start = GridPlacement::Line(col);
        self
    }

    pub fn span(mut self, row_span: u16, col_span: u16) -> Self {
        self.row_end = GridPlacement::Span(row_span);
        self.col_end = GridPlacement::Span(col_span);
        self
    }
}

impl Lower for GridItem {
    fn lower(&self, cx: &mut LoweringContext) -> WidgetId {
        let id = self.id.map(Into::into).unwrap_or_else(|| cx.next_node_id());
        let child_id = cx.with_scope(id, |cx| self.child.lower(cx));

        let mut builder = IrBuilder::new(
            id,
            Op::Layout(LayoutOp::GridItem {
                row_start: self.row_start,
                row_end: self.row_end,
                col_start: self.col_start,
                col_end: self.col_end,
            }),
        );
        builder.add_child(child_id);
        builder.build(cx)
    }
}
