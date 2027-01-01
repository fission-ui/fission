use crate::navigation;
use crate::state::DocsState;
use crate::widgets::tour::{
    Calculator, CaseStudies, TourHeader, TourIntroduction, TourRail, TourSteps, WrapTeaser,
};
use crate::widgets::SiteFooter;
use fission::prelude::*;

fission_component! {
    pub HomePage<DocsState> {}
    view(_home, _state, cx) {} => Column(
        children: [
            SemanticsRegion(
                identifier: Some("site-tour-skip".into()),
                child: Some(Link::to(cx.view.tr("tour.skip"), "#built").into()),
            ),
            SemanticsRegion(
                identifier: Some("site-main".into()),
                child: Column(
                    children: [
                        SemanticsRegion(
                            identifier: Some("site-section:start".into()),
                            label: Some(cx.view.tr("tour.title")),
                            child: SemanticsRegion(
                                identifier: Some("site-tour-pin".into()),
                                child: Column(
                                    children: [
                                        TourHeader(),
                                        SemanticsRegion(
                                            identifier: Some("site-tour-stage".into()),
                                            child: Row(
                                                children: [
                                                    TourIntroduction(),
                                                    TourSteps(),
                                                    Calculator(),
                                                ],
                                            ),
                                        ),
                                        TourRail(),
                                    ],
                                ),
                            ),
                        ),
                        CaseStudies(),
                        WrapTeaser(navigation::WRAP_2026.to_owned()),
                    ],
                ),
            ),
            SiteFooter(),
        ],
    )
}
