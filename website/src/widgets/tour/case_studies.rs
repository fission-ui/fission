use crate::navigation;
use crate::state::DocsState;
use fission::prelude::*;

const PRODUCTS: [(&str, &str, &str); 7] = [
    (
        "JAM Data Solutions",
        "https://jam-data-solutions.com/",
        "tour.cases.jam",
    ),
    ("Worka", "https://worka.ai/", "tour.cases.worka"),
    ("Repeit", "https://repeit.com/", "tour.cases.repeit"),
    ("Keldra", "https://keldra.store/", "tour.cases.keldra"),
    ("cacydil.pl", "https://cacydil.pl/", "tour.cases.cacydil"),
    (
        "Developer Defence",
        "https://developerdefence.com/",
        "tour.cases.defence",
    ),
    (
        "zcourts.com",
        "https://zcourts.com/fission/",
        "tour.cases.zcourts",
    ),
];

fission_component! {
    pub CaseStudies<DocsState> {}
    view(_studies, _state, cx) {} => SemanticsRegion(
        identifier: Some("site-section:built".into()),
        child: SemanticsRegion(
            identifier: Some("site-tour-cases".into()),
            child: Row(
                children: [
                    SemanticsRegion(
                        identifier: Some("site-tour-intro".into()),
                        child: Column(
                            children: [
                                SemanticsRegion(
                                    identifier: Some("site-tour-over".into()),
                                    child: Text(cx.view.tr("tour.in_use")),
                                ),
                                SemanticsRegion(
                                    identifier: Some("site-heading-2:products".into()),
                                    child: Text(cx.view.tr("tour.built")),
                                ),
                                SemanticsRegion(
                                    identifier: Some("site-tour-copy".into()),
                                    child: Text(cx.view.tr("tour.customers")),
                                ),
                                Link::to(cx.view.tr("tour.examples"), navigation::TRY_IN_BROWSER),
                            ],
                        ),
                    ),
                    SemanticsRegion(
                        identifier: Some("site-tour-list".into()),
                        child: Column(
                            children: [
                                for (name, url, summary) in PRODUCTS {
                                    SemanticsRegion(
                                        key: url,
                                        child: SemanticsRegion(
                                            identifier: Some("site-tour-product".into()),
                                            child: Column(
                                                children: [
                                                    SemanticsRegion(
                                                        identifier: Some(
                                                            "site-tour-nameplate".into(),
                                                        ),
                                                        child: Text(name),
                                                    ),
                                                    SemanticsRegion(
                                                        identifier: Some("site-tour-summary".into()),
                                                        child: Text(cx.view.tr(summary)),
                                                    ),
                                                ],
                                            ),
                                        ),
                                    )
                                        .hyperlink(Hyperlink::new(url))
                                },
                            ],
                        ),
                    ),
                ],
            ),
        ),
    )
}
