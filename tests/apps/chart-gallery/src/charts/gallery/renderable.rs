use super::configure_chart;
use crate::layout::{GalleryLayout, CHART_HEIGHT};
use crate::state::GalleryState;
use fission::charts::Chart;
use fission::prelude::*;
use fission::three_d::Scene3D;

fission_component! {
    pub(crate) GalleryChartRenderer<GalleryState> {
        props {
            chart: Chart,
        }
    }

    view(renderable, _state, cx) =>
        configure_chart(renderable.chart.clone(), cx.view)
            .width(GalleryLayout::from_view(cx.view).plot_width)
            .height(CHART_HEIGHT)
}

fission_component! {
    pub(crate) GallerySceneRenderer<GalleryState> {
        props {
            scene: Scene3D,
        }
    }

    view(renderable, _state, cx) =>
        renderable.scene.clone()
            .width(GalleryLayout::from_view(cx.view).plot_width)
            .height(CHART_HEIGHT)
}

pub(crate) trait GalleryBuildExt {
    fn in_gallery(self) -> Widget;
}

impl GalleryBuildExt for Chart {
    fn in_gallery(self) -> Widget {
        GalleryChartRenderer::new(self).into()
    }
}

impl GalleryBuildExt for Scene3D {
    fn in_gallery(self) -> Widget {
        GallerySceneRenderer::new(self).into()
    }
}
