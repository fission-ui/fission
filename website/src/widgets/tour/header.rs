use crate::navigation;
use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub TourHeader<DocsState> {}
    view(_header, _state, cx) {} => SemanticsRegion(
        identifier: Some("site-tour-nav".into()),
        child: SemanticsRegion(
            identifier: Some("site-navigation".into()),
            label: Some(cx.view.tr("site.primary_nav")),
            child: Row(
                children: [
                    SemanticsRegion(
                        label: Some(cx.view.tr("tour.home")),
                        child: Text(cx.view.tr("site.brand")),
                    )
                        .hyperlink(Hyperlink::new("#start")),
                    Link::to(cx.view.tr("tour.docs"), navigation::DOCS),
                    Link::to(cx.view.tr("site.examples"), navigation::TRY_IN_BROWSER),
                    Link::to(cx.view.tr("tour.built"), "#built"),
                    Link::to(cx.view.tr("tour.wrap.link"), "#wrap"),
                    Link::to(cx.view.tr("site.github"), navigation::GITHUB),
                    SemanticsRegion(
                        identifier: Some("site-client-action:guide:start".into()),
                        child: Text(cx.view.tr("tour.start")),
                    ),
                ],
            ),
        ),
    )
}
