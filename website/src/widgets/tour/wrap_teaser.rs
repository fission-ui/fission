use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub WrapTeaser<DocsState> {
        props {
            destination: String,
        }
    }

    view(teaser, _state, cx) {} => SemanticsRegion(
        identifier: Some("site-section:wrap".into()),
        label: Some(cx.view.tr("tour.wrap.title")),
        child: SemanticsRegion(
            identifier: Some("site-tour-teaser".into()),
            child: Row(
                children: [
                    SemanticsRegion(
                        identifier: Some("site-tour-intro".into()),
                        child: Column(
                            children: [
                                SemanticsRegion(
                                    identifier: Some("site-tour-over".into()),
                                    child: Text(cx.view.tr("tour.wrap.year")),
                                ),
                                SemanticsRegion(
                                    identifier: Some("site-heading-2:year-in-review".into()),
                                    child: Text(cx.view.tr("tour.wrap.title")),
                                ),
                                SemanticsRegion(
                                    identifier: Some("site-tour-copy".into()),
                                    child: Text(cx.view.tr("tour.wrap.description")),
                                ),
                                Link::to(cx.view.tr("tour.wrap.read"), teaser.destination.clone()),
                            ],
                        ),
                    ),
                    SemanticsRegion(
                        identifier: Some("site-tour-stat".into()),
                        child: Column(
                            children: [
                                SemanticsRegion(
                                    identifier: Some("site-tour-value".into()),
                                    child: Text("54"),
                                ),
                                SemanticsRegion(
                                    identifier: Some("site-tour-units".into()),
                                    child: Text(cx.view.tr("tour.wrap.count")),
                                ),
                            ],
                        ),
                    ),
                ],
            ),
        ),
    )
}
