use crate::state::GalleryState;
use fission::core::ViewHandle;

pub(crate) const EXPANDED_BREAKPOINT: f32 = 900.0;
const SIDEBAR_MIN_WIDTH: f32 = 180.0;
const SIDEBAR_MAX_WIDTH: f32 = 260.0;
const SIDEBAR_WIDTH_PERCENT: f32 = 22.0;
pub(crate) const COMPACT_CATEGORY_SELECT_WIDTH: f32 = 320.0;
pub(crate) const SHOWCASE_METRIC_MIN_WIDTH: f32 = 220.0;
pub(crate) const SHOWCASE_CHART_HEIGHT: f32 = 292.0;
pub(crate) const SHOWCASE_ACCENT_WIDTH: f32 = 8.0;
pub(crate) const SHOWCASE_ACCENT_HEIGHT: f32 = 32.0;
pub(crate) const CHART_HEIGHT: f32 = 520.0;

// The plot has to choose data coordinates before layout. Resolve the rail and
// content insets from the same viewport for both containers and renderers,
// including the first frame after crossing the compact breakpoint. The
// scrollbar overlays the outer padding rather than reserving a second gutter.
pub(crate) struct GalleryLayout {
    pub sidebar: f32,
    pub inset: f32,
    pub plot_width: f32,
}

impl GalleryLayout {
    pub fn from_view(view: ViewHandle<GalleryState>) -> Self {
        let width = view.viewport_size().width;
        let spacing = &view.env().theme.tokens.spacing;
        let expanded = width >= EXPANDED_BREAKPOINT;
        let sidebar = if expanded {
            (width * SIDEBAR_WIDTH_PERCENT / 100.0).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
        } else {
            0.0
        };
        let inset = if expanded { spacing.xl } else { spacing.m };
        Self {
            sidebar,
            inset,
            plot_width: (width - sidebar - 2.0 * inset).max(1.0),
        }
    }
}
