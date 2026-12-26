use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub TourRail<DocsState> {}
    view(_rail, _state, cx) {
        let stops = [
            "tour.try",
            "tour.build",
            "tour.test",
            "tour.package",
            "tour.distribute",
        ];
    } => SemanticsRegion(
        identifier: Some("site-tour-routebar".into()),
        child: Row(
            children: [
                SemanticsRegion(
                    identifier: Some("site-navigation".into()),
                    label: Some(cx.view.tr("tour.walkthrough")),
                    child: Row(
                        children: [
                            for (index, label) in stops.iter().enumerate() {
                                SemanticsRegion(
                                    key: *label,
                                    identifier: Some(format!("site-client-action:go:{index}")),
                                    child: Row(
                                        children: [
                                            SemanticsRegion(
                                                identifier: Some("site-tour-number".into()),
                                                child: Text(format!("{:02}", index + 1)),
                                            ),
                                            Text(cx.view.tr(label)),
                                        ],
                                    ),
                                )
                            },
                        ],
                    ),
                ),
                SemanticsRegion(
                    child: SemanticsRegion(
                        identifier: Some("site-anchor:scrollLabel".into()),
                        child: Text(cx.view.tr("tour.skip_short")),
                    ),
                )
                    .hyperlink(Hyperlink::new("#built")),
            ],
        ),
    )
}
