use super::{catalog_primary, catalog_secondary};
use lazy_static::lazy_static;

#[derive(Debug, Clone, Copy)]
pub(crate) struct DeepCategory {
    pub name: &'static str,
    pub charts: &'static [DeepChart],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DeepChart {
    pub slug: &'static str,
    pub title: &'static str,
    pub kind: DeepKind,
    pub seed: usize,
}

impl DeepChart {
    #[cfg(test)]
    pub fn scene(&self) -> bool {
        matches!(self.kind, DeepKind::Scene(_))
    }

    pub fn live(&self) -> bool {
        matches!(
            self.slug,
            "dynamic-live-line"
                | "dynamic-live-bars"
                | "dynamic-status-gauge"
                | "dynamic-alert-scatter"
                | "dynamic-funnel-activation"
                | "dynamic-funnel-sales"
                | "dynamic-radar-score"
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum DeepKind {
    BackgroundBar,
    Bar,
    Boxplot,
    BrushChart,
    HorizontalBrush,
    Bubble,
    Calendar,
    Candlestick,
    DataZoomLine,
    ShortZoom,
    LongZoom,
    TwoLevelDonut,
    Donut,
    DualLine,
    EffectScatter,
    Funnel(&'static [(&'static str, u16)]),
    Gauge,
    Graph,
    GraphicLine,
    GroupedBar,
    Heatmap,
    HeatmapLarge,
    HorizontalBar,
    HorizontalNegativeBar,
    Line,
    LineArea,
    LineLarge,
    Lines,
    Map,
    MarkedLine,
    MarkersLine,
    NegativeBar,
    Parallel,
    Pictorial,
    Pie,
    PolarBar,
    PolarLine,
    Radar,
    RadialTree,
    RoseArea,
    RoseRadius,
    RoundedBar,
    RouteMap,
    Sankey,
    Scatter,
    Scene(fn(f32) -> fission::three_d::Scene3D),
    SingleAxis,
    StackArea,
    StackedBar,
    StepEnd,
    StepStart,
    Sunburst,
    ThemeRiver,
    TimelineChart,
    ToolboxChart,
    TooltipChart,
    ItemTooltip,
    Tree,
    Treemap,
    WaterfallBar,
}

lazy_static! {
    pub(crate) static ref DEEP_CATEGORIES: Vec<DeepCategory> = catalog_primary::CATEGORIES
        .iter()
        .chain(catalog_secondary::CATEGORIES.iter())
        .copied()
        .collect();
}
