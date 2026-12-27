//! A responsive grid changes tracks and placement, never its child list.

use super::{BoxAlignment, BoxGridPlacement, GridPlacement, GridTrack, Length, OrderedLayoutUnit};
use serde::{Deserialize, Serialize};

/// One complete arrangement of a grid's existing children.
///
/// The last matching breakpoint wins. Columns, rows, gaps and alignment
/// belong to the template, so resizing back never inherits a wider rule.
/// Padding and child identity belong to the grid itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Hash)]
pub struct GridTemplate {
    /// Explicit columns; empty uses implicit tracks.
    pub columns: Vec<GridTrack>,
    /// Explicit rows; empty uses implicit tracks.
    pub rows: Vec<GridTrack>,
    /// Space between columns.
    pub column_gap: Option<Length>,
    /// Space between rows.
    pub row_gap: Option<Length>,
    /// Block-axis alignment within each cell. Defaults to start.
    pub align_items: BoxAlignment,
    /// Optional placement overrides in child order. Unspecified children
    /// retain their own GridItem placement or use automatic placement.
    pub placements: Vec<BoxGridPlacement>,
}

impl BoxGridPlacement {
    /// Starts at the given one-based row and column.
    pub fn cell(row: i16, column: i16) -> Self {
        Self {
            row_start: GridPlacement::Line(row),
            col_start: GridPlacement::Line(column),
            ..Self::default()
        }
    }

    /// Occupies the given number of rows and columns.
    pub fn span(mut self, rows: u16, columns: u16) -> Self {
        self.row_end = GridPlacement::Span(rows.max(1));
        self.col_end = GridPlacement::Span(columns.max(1));
        self
    }
}

/// A viewport-width threshold and the template to use at or above it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Hash)]
pub struct GridBreakpoint {
    minimum: MinimumWidth,
    /// Replacement layout. It contains no copy of the grid's children.
    pub template: GridTemplate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Hash)]
enum MinimumWidth {
    Points(OrderedLayoutUnit),
    RootEm(OrderedLayoutUnit),
}

impl GridBreakpoint {
    /// Match a minimum viewport width in logical points.
    pub fn points(width: f32, template: GridTemplate) -> Self {
        Self {
            minimum: MinimumWidth::Points(OrderedLayoutUnit(width)),
            template,
        }
    }

    /// Match a minimum viewport width in root font units.
    pub fn rem(width: f32, template: GridTemplate) -> Self {
        Self {
            minimum: MinimumWidth::RootEm(OrderedLayoutUnit(width)),
            template,
        }
    }

    /// Returns the threshold for stylesheet generation or retained layout.
    pub fn min_width(&self) -> Length {
        match &self.minimum {
            MinimumWidth::Points(width) => Length::points(width.0),
            MinimumWidth::RootEm(width) => Length::rem(width.0),
        }
    }

    /// Tests the inclusive threshold against a retained viewport.
    pub fn matches(&self, width: f32) -> bool {
        self.min_width()
            .resolve(width, width, 0.0)
            .is_some_and(|min| width >= min)
    }
}
