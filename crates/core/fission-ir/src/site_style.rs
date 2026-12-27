//! Typed presentation for native elements emitted by HTML renderers.
//!
//! A dialog backdrop, a browser focus ring and the scrollport of a native
//! element belong to that element, not to an additional layout node. Keep
//! these properties separate from accessibility semantics and from the
//! hot path through retained layout and paint.

use crate::op::{BoxStyle, Color, Length};
use serde::{Deserialize, Serialize};

/// Axes on which the browser may scroll an element's overflowing contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiteScroll {
    Horizontal,
    Vertical,
    Both,
}

/// Presentation on a widget's own HTML element, without a wrapper.
///
/// Prefer normal Fission widgets for cross-target layout and paint. Use
/// this for properties of the browser host itself, e.g. a native dialog,
/// link, button, or an element addressed by a fragment or focus command.
/// All lengths and colors are resolved by the same renderer as widget
/// properties. There are no selectors, raw declarations or inline scripts.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteStyle {
    /// Size, spacing, placement and flex behavior of the element.
    pub layout: BoxStyle,
    pub background: Option<Color>,
    pub foreground: Option<Color>,
    /// A solid border; a zero width removes the native border.
    pub border: Option<(Length, Color)>,
    pub radius: Option<Length>,
    pub scroll: Option<SiteScroll>,
    /// Space above and below a destination when scrolling into view.
    pub scroll_margin_block: Option<Length>,
    /// Offset of the browser's own focus indicator.
    pub focus_outline_offset: Option<Length>,
    /// Native modal backdrop color.
    pub backdrop: Option<Color>,
    /// Use the platform UI font for otherwise unstyled descendants.
    pub system_font: bool,
    /// Underline a link even when it is not hovered.
    pub underline: bool,
}
