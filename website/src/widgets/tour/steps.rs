use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub TourSteps<DocsState> {}
    view(_steps, _state, cx) {
        let sections = ["tour.create", "tour.price", "tour.button", "tour.finish"];
        let error = RichText::new(vec![
            RichTextRun::new(cx.view.tr("tour.test.alike")),
            RichTextRun::new(cx.view.tr("tour.test.page")).weight(700),
            RichTextRun::new(cx.view.tr("tour.test.cost")),
        ]);
        let test = RichText::new(vec![
            RichTextRun::new(cx.view.tr("tour.test.formula")),
            RichTextRun::new(cx.view.tr("tour.test.screen")).weight(700),
            RichTextRun::new(cx.view.tr("tour.test.read")),
        ]);
    } => Column(
        children: [
            SemanticsRegion(
                identifier: Some("site-tour-lead:build".into()),
                child: Column(
                    children: [
                        SemanticsRegion(
                            identifier: Some("site-tour-build-nav".into()),
                            label: Some(cx.view.tr("tour.build.label")),
                            child: Row(
                                children: [
                                    for (index, label) in sections.iter().enumerate() {
                                        SemanticsRegion(
                                            key: *label,
                                            identifier: Some(
                                                format!("site-client-action:build:{index}"),
                                            ),
                                            child: Text(cx.view.tr(label)),
                                        )
                                    },
                                ],
                            ),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-heading-2:buildHeading".into()),
                            child: Text(cx.view.tr("tour.build.heading")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-anchor:buildWhy".into()),
                            child: Text(cx.view.tr("tour.build.why")),
                        ),
                        SemanticsRegion(identifier: Some("site-anchor:buildTask".into())),
                        SemanticsRegion(
                            identifier: Some("site-tour-cta".into()),
                            child: Row(
                                children: [
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:lessonCode".into()),
                                        child: Text(cx.view.tr("tour.build.open")),
                                    ),
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:nextBuild".into()),
                                        child: Text(cx.view.tr("tour.build.next")),
                                    ),
                                ],
                            ),
                        ),
                    ],
                ),
            ),
            SemanticsRegion(
                identifier: Some("site-tour-lead:test".into()),
                child: Column(
                    children: [
                        SemanticsRegion(
                            identifier: Some("site-tour-kicker".into()),
                            child: Text(cx.view.tr("tour.test.title")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-heading-2:check-the-buttons".into()),
                            child: Text(cx.view.tr("tour.test.heading")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-tour-copy".into()),
                            child: Some(error.into()),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-tour-copy".into()),
                            child: Some(test.into()),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-tour-cta".into()),
                            child: Row(
                                children: [
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:guide:test".into()),
                                        child: Text(cx.view.tr("tour.test.write")),
                                    ),
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:go:3".into()),
                                        child: Text(cx.view.tr("tour.test.next")),
                                    ),
                                ],
                            ),
                        ),
                    ],
                ),
            ),
            SemanticsRegion(
                identifier: Some("site-tour-lead:package".into()),
                child: Column(
                    children: [
                        SemanticsRegion(
                            identifier: Some("site-tour-kicker".into()),
                            child: Text(cx.view.tr("tour.package.title")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-heading-2:packageTitle".into()),
                            child: Text(cx.view.tr("tour.package.heading")),
                        ),
                        SemanticsRegion(identifier: Some("site-anchor:targetCopy".into())),
                        SemanticsRegion(identifier: Some("site-anchor:packCopy".into())),
                        SemanticsRegion(
                            identifier: Some("site-tour-cta".into()),
                            child: Row(
                                children: [
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:go:4".into()),
                                        child: Text(cx.view.tr("tour.distribute")),
                                    ),
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:guide:package".into()),
                                        child: Text(cx.view.tr("tour.package.setup")),
                                    ),
                                ],
                            ),
                        ),
                    ],
                ),
            ),
            SemanticsRegion(
                identifier: Some("site-tour-lead:distribute".into()),
                child: Column(
                    children: [
                        SemanticsRegion(
                            identifier: Some("site-tour-kicker".into()),
                            child: Text(cx.view.tr("tour.distribute.title")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-heading-2:shipTitle".into()),
                            child: Text(cx.view.tr("tour.distribute.heading")),
                        ),
                        SemanticsRegion(identifier: Some("site-anchor:shipText".into())),
                        SemanticsRegion(
                            identifier: Some("site-anchor:checkCommand".into()),
                            child: Text(cx.view.tr("tour.distribute.check")),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-tour-cta".into()),
                            child: Row(
                                children: [
                                    SemanticsRegion(
                                        identifier: Some("site-client-action:guide:release".into()),
                                        child: Text(cx.view.tr("tour.distribute.release")),
                                    ),
                                    Link::to(cx.view.tr("tour.distribute.built"), "#built"),
                                ],
                            ),
                        ),
                        SemanticsRegion(
                            identifier: Some("site-tour-under".into()),
                            child: SemanticsRegion(
                                identifier: Some("site-client-action:go:0".into()),
                                child: Text(cx.view.tr("tour.distribute.reset")),
                            ),
                        ),
                    ],
                ),
            ),
        ],
    )
}
