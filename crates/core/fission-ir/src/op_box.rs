//! Typed length expressions and constraints for common boxes.

use super::{GridPlacement, LayoutUnit};
use serde::{Deserialize, Serialize};

/// A declarative layout length resolved by the constraint engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Length {
    /// Fixed logical points.
    Points(LayoutUnit),
    /// Percentage of the containing axis. `50.0` means 50%, not `0.5`.
    Percent(f32),
    /// Percentage of the active viewport width. `100.0` means full viewport width.
    ViewportWidth(f32),
    /// Percentage of the active viewport height. `100.0` means full viewport height.
    ViewportHeight(f32),
    /// Sum of two length expressions.
    Add(Box<Length>, Box<Length>),
    /// Difference between two length expressions.
    Subtract(Box<Length>, Box<Length>),
    /// Smallest value from a list of fully resolvable length expressions.
    Min(Vec<Length>),
    /// Largest value from a list of fully resolvable length expressions.
    Max(Vec<Length>),
    /// Preferred value clamped between lower and upper bounds.
    Clamp {
        /// Lower bound.
        min: Box<Length>,
        /// Preferred value before clamping.
        preferred: Box<Length>,
        /// Upper bound.
        max: Box<Length>,
    },
    /// Size to intrinsic content, optionally capped by a limit.
    FitContent(Option<Box<Length>>),
    /// Minimum intrinsic size required by the content.
    MinContent,
    /// Preferred intrinsic size of the content without wrapping.
    MaxContent,
    /// Let the active layout algorithm choose the size.
    Auto,
    /// Multiple of the root font size, independent of nested text size.
    RootEm(f32),
    /// Percentage of the currently visible viewport height.
    DynamicViewportHeight(f32),
}

impl Length {
    /// Reference root in logical points for targets without an HTML document.
    /// Site renderers defer to the browser's actual root font size instead.
    pub const REFERENCE_ROOT_SIZE: LayoutUnit = 16.0;

    /// Creates a fixed logical-point length.
    pub fn points(value: LayoutUnit) -> Self {
        Self::Points(value)
    }

    /// Creates a percentage of the containing axis.
    pub fn percent(value: f32) -> Self {
        Self::Percent(value)
    }

    /// Creates a percentage of the viewport width.
    pub fn vw(value: f32) -> Self {
        Self::ViewportWidth(value)
    }

    /// Creates a percentage of the viewport height.
    pub fn vh(value: f32) -> Self {
        Self::ViewportHeight(value)
    }

    /// Sizes relative to the document root, or 16 logical points per unit
    /// on retained targets without a document.
    pub fn rem(value: f32) -> Self {
        Self::RootEm(value)
    }

    /// Tracks the available height as browser chrome appears or disappears.
    /// On retained targets this is the height of the active viewport.
    pub fn dvh(value: f32) -> Self {
        Self::DynamicViewportHeight(value)
    }

    /// Clamps a preferred length between lower and upper bounds.
    pub fn clamp(min: Length, preferred: Length, max: Length) -> Self {
        Self::Clamp {
            min: Box::new(min),
            preferred: Box::new(preferred),
            max: Box::new(max),
        }
    }

    /// Selects the smallest fully resolved length.
    pub fn min(values: impl Into<Vec<Length>>) -> Self {
        Self::Min(values.into())
    }

    /// Selects the largest fully resolved length.
    pub fn max(values: impl Into<Vec<Length>>) -> Self {
        Self::Max(values.into())
    }

    /// Sizes to content, optionally capped by a resolved limit.
    pub fn fit_content(limit: impl Into<Option<Length>>) -> Self {
        Self::FitContent(limit.into().map(Box::new))
    }

    /// Creates `[left, right, top, bottom]` edges with one shared value.
    pub fn all(value: Length) -> [Length; 4] {
        std::array::from_fn(|_| value.clone())
    }

    /// Creates `[left, right, top, bottom]` edges from axis values.
    pub fn symmetric(horizontal: Length, vertical: Length) -> [Length; 4] {
        [horizontal.clone(), horizontal, vertical.clone(), vertical]
    }

    /// Resolves a numeric length against one axis and the active viewport.
    ///
    /// Intrinsic and automatic lengths return `None` because they require a
    /// layout measurement rather than arithmetic resolution.
    pub fn resolve(
        &self,
        reference: LayoutUnit,
        viewport_width: LayoutUnit,
        viewport_height: LayoutUnit,
    ) -> Option<LayoutUnit> {
        let resolved = match self {
            Self::Points(value) => *value,
            Self::Percent(value) => reference.is_finite().then_some(reference * value / 100.0)?,
            Self::ViewportWidth(value) => viewport_width * value / 100.0,
            Self::ViewportHeight(value) | Self::DynamicViewportHeight(value) => {
                viewport_height * value / 100.0
            }
            Self::RootEm(value) => value * Self::REFERENCE_ROOT_SIZE,
            Self::Add(left, right) => {
                left.resolve(reference, viewport_width, viewport_height)?
                    + right.resolve(reference, viewport_width, viewport_height)?
            }
            Self::Subtract(left, right) => {
                left.resolve(reference, viewport_width, viewport_height)?
                    - right.resolve(reference, viewport_width, viewport_height)?
            }
            Self::Min(values) => resolve_length_list(
                values,
                reference,
                viewport_width,
                viewport_height,
                LayoutUnit::min,
            )?,
            Self::Max(values) => resolve_length_list(
                values,
                reference,
                viewport_width,
                viewport_height,
                LayoutUnit::max,
            )?,
            Self::Clamp {
                min,
                preferred,
                max,
            } => {
                let minimum = min.resolve(reference, viewport_width, viewport_height)?;
                let maximum = max.resolve(reference, viewport_width, viewport_height)?;
                preferred
                    .resolve(reference, viewport_width, viewport_height)?
                    .clamp(minimum.min(maximum), minimum.max(maximum))
            }
            Self::FitContent(_) | Self::MinContent | Self::MaxContent | Self::Auto => return None,
        };
        resolved.is_finite().then_some(resolved)
    }
}

fn resolve_length_list(
    values: &[Length],
    reference: LayoutUnit,
    viewport_width: LayoutUnit,
    viewport_height: LayoutUnit,
    combine: impl Fn(LayoutUnit, LayoutUnit) -> LayoutUnit,
) -> Option<LayoutUnit> {
    let mut values = values.iter();
    let mut resolved = values
        .next()?
        .resolve(reference, viewport_width, viewport_height)?;
    for value in values {
        resolved = combine(
            resolved,
            value.resolve(reference, viewport_width, viewport_height)?,
        );
    }
    Some(resolved)
}

impl From<LayoutUnit> for Length {
    fn from(value: LayoutUnit) -> Self {
        Self::Points(value)
    }
}

impl std::ops::Add for Length {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::Add(Box::new(self), Box::new(rhs))
    }
}

impl std::ops::Sub for Length {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::Subtract(Box::new(self), Box::new(rhs))
    }
}

impl std::hash::Hash for Length {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Points(value)
            | Self::Percent(value)
            | Self::ViewportWidth(value)
            | Self::RootEm(value)
            | Self::DynamicViewportHeight(value)
            | Self::ViewportHeight(value) => value.to_bits().hash(state),
            Self::Add(left, right) | Self::Subtract(left, right) => {
                left.hash(state);
                right.hash(state);
            }
            Self::Min(values) | Self::Max(values) => values.hash(state),
            Self::Clamp {
                min,
                preferred,
                max,
            } => {
                min.hash(state);
                preferred.hash(state);
                max.hash(state);
            }
            Self::FitContent(limit) => limit.hash(state),
            Self::MinContent | Self::MaxContent | Self::Auto => {}
        }
    }
}

/// Overflow behavior for a common box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Overflow {
    /// Let content paint outside the box's assigned rectangle.
    #[default]
    Visible,
    /// Clip content to the box's assigned rectangle.
    Clip,
}

/// Alignment of a box's child within its content rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum BoxAlignment {
    /// Place the child at the start of both axes.
    #[default]
    Start,
    /// Center the child on both axes.
    Center,
    /// Place the child at the end of both axes.
    End,
    /// Stretch the child to the content rectangle where the child has no explicit size.
    Stretch,
}

/// Absolute positioning values for a common box.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Hash)]
pub struct BoxPosition {
    /// Distance from the parent's left edge.
    pub left: Option<Length>,
    /// Distance from the parent's top edge.
    pub top: Option<Length>,
    /// Distance from the parent's right edge.
    pub right: Option<Length>,
    /// Distance from the parent's bottom edge.
    pub bottom: Option<Length>,
}

/// Grid placement values for a common box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct BoxGridPlacement {
    /// Starting row line or automatic placement.
    pub row_start: GridPlacement,
    /// Ending row line, span, or automatic placement.
    pub row_end: GridPlacement,
    /// Starting column line or automatic placement.
    pub col_start: GridPlacement,
    /// Ending column line, span, or automatic placement.
    pub col_end: GridPlacement,
}

/// Typed sizing and overflow shared by common box-like widgets.
///
/// `BoxStyle` lets widgets expose CSS-like layout capabilities without
/// embedding CSS or shell-specific behavior in application code.
///
/// # Example
///
/// ```rust
/// use fission_ir::op::{BoxAlignment, BoxStyle, Length, Overflow};
///
/// let style = BoxStyle::default()
///     .width(Length::clamp(
///         Length::points(280.0),
///         Length::percent(50.0),
///         Length::points(720.0),
///     ))
///     .padding_symmetric(Length::points(24.0), Length::points(16.0))
///     .align(BoxAlignment::Center)
///     .overflow(Overflow::Clip);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Hash)]
pub struct BoxStyle {
    /// Preferred width.
    pub width: Option<Length>,
    /// Preferred height.
    pub height: Option<Length>,
    /// Minimum width constraint.
    pub min_width: Option<Length>,
    /// Maximum width constraint.
    pub max_width: Option<Length>,
    /// Minimum height constraint.
    pub min_height: Option<Length>,
    /// Maximum height constraint.
    pub max_height: Option<Length>,
    /// Inner spacing in `[left, right, top, bottom]` order.
    ///
    /// Physical edges. Prefer [`padding_directional`](Self::padding_directional)
    /// for anything that should follow reading order.
    pub padding: Option<[Length; 4]>,
    /// Outer spacing in `[left, right, top, bottom]` order.
    ///
    /// Physical edges. Prefer [`margin_directional`](Self::margin_directional)
    /// for anything that should follow reading order.
    pub margin: Option<[Length; 4]>,
    /// Inner spacing in `[start, end, top, bottom]` order.
    ///
    /// The inline edges follow the layout direction: `start` is the left edge
    /// in a left-to-right layout and the right edge in a right-to-left one.
    /// This is the directional counterpart of [`padding`](Self::padding).
    ///
    /// When present this replaces `padding` rather than merging with it, so a
    /// box has exactly one source of inner spacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_directional: Option<[Length; 4]>,
    /// Outer spacing in `[start, end, top, bottom]` order.
    ///
    /// The directional counterpart of [`margin`](Self::margin), with the same
    /// replacement rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_directional: Option<[Length; 4]>,
    /// Width-to-height ratio.
    pub aspect_ratio: Option<OrderedLayoutUnit>,
    /// Whether content can paint outside this box.
    pub overflow: Overflow,
    /// Child alignment inside the content rectangle.
    pub alignment: BoxAlignment,
    /// Optional absolute positioning offsets.
    pub position: Option<BoxPosition>,
    /// Optional parent-grid placement.
    pub grid: Option<BoxGridPlacement>,
    /// Flex grow participation for box-like widgets.
    pub flex_grow: Option<OrderedLayoutUnit>,
    /// Flex shrink participation for box-like widgets.
    pub flex_shrink: Option<OrderedLayoutUnit>,
}

impl BoxStyle {
    /// Sets the preferred width.
    pub fn width(mut self, value: Length) -> Self {
        self.width = Some(value);
        self
    }

    /// Sets the preferred height.
    pub fn height(mut self, value: Length) -> Self {
        self.height = Some(value);
        self
    }

    /// Sets the minimum width.
    pub fn min_width(mut self, value: Length) -> Self {
        self.min_width = Some(value);
        self
    }

    /// Sets the maximum width.
    pub fn max_width(mut self, value: Length) -> Self {
        self.max_width = Some(value);
        self
    }

    /// Sets the minimum height.
    pub fn min_height(mut self, value: Length) -> Self {
        self.min_height = Some(value);
        self
    }

    /// Sets the maximum height.
    pub fn max_height(mut self, value: Length) -> Self {
        self.max_height = Some(value);
        self
    }

    /// Sets `[left, right, top, bottom]` inner spacing.
    pub fn padding(mut self, edges: [Length; 4]) -> Self {
        self.padding = Some(edges);
        self
    }

    /// Sets equal inner spacing on every edge.
    pub fn padding_all(self, value: Length) -> Self {
        self.padding(Length::all(value))
    }

    /// Sets horizontal and vertical inner spacing.
    pub fn padding_symmetric(self, horizontal: Length, vertical: Length) -> Self {
        self.padding(Length::symmetric(horizontal, vertical))
    }

    /// Sets `[left, right, top, bottom]` outer spacing.
    pub fn margin(mut self, edges: [Length; 4]) -> Self {
        self.margin = Some(edges);
        self
    }

    /// Sets equal outer spacing on every edge.
    pub fn margin_all(self, value: Length) -> Self {
        self.margin(Length::all(value))
    }

    /// Sets horizontal and vertical outer spacing.
    pub fn margin_symmetric(self, horizontal: Length, vertical: Length) -> Self {
        self.margin(Length::symmetric(horizontal, vertical))
    }

    /// Sets overflow visibility or clipping.
    pub fn overflow(mut self, overflow: Overflow) -> Self {
        self.overflow = overflow;
        self
    }

    /// Aligns the child within the box's content rectangle.
    pub fn align(mut self, alignment: BoxAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets a non-negative width-to-height ratio.
    pub fn aspect_ratio(mut self, ratio: LayoutUnit) -> Self {
        self.aspect_ratio = Some(OrderedLayoutUnit(ratio.max(0.0)));
        self
    }

    /// Absolutely positions the box within its positioned parent.
    pub fn positioned(mut self, position: BoxPosition) -> Self {
        self.position = Some(position);
        self
    }

    /// Places the box in a parent grid.
    pub fn grid(mut self, placement: BoxGridPlacement) -> Self {
        self.grid = Some(placement);
        self
    }

    /// Sets flex grow and shrink participation.
    pub fn flex(mut self, grow: LayoutUnit, shrink: LayoutUnit) -> Self {
        self.flex_grow = Some(OrderedLayoutUnit(grow));
        self.flex_shrink = Some(OrderedLayoutUnit(shrink));
        self
    }
}

/// Hashable/serializable wrapper for floating-point layout values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OrderedLayoutUnit(
    /// Wrapped finite layout value.
    pub LayoutUnit,
);

impl std::hash::Hash for OrderedLayoutUnit {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}
