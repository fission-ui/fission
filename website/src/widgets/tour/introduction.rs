use crate::navigation;
use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub TourIntroduction<DocsState> {}
    view(_intro, _state, cx) {
        let heading = RichText::new(vec![
            RichTextRun::new(cx.view.tr("tour.intro")),
            RichTextRun::new(cx.view.tr("tour.framework")),
        ]);
        let invitation = RichText::new(vec![
            RichTextRun::new(cx.view.tr("tour.request")),
            RichTextRun::new("+").weight(700),
            RichTextRun::new(cx.view.tr("tour.next_to")),
            RichTextRun::new(cx.view.tr("tour.screens")).weight(700),
            RichTextRun::new(cx.view.tr("tour.to_update")),
        ]);
    } => SemanticsRegion(
        identifier: Some("site-tour-lead:try".into()),
        child: Column(
            children: [
                SemanticsRegion(
                    identifier: Some("site-heading-1:calculator".into()),
                    child: Some(heading.into()),
                ),
                SemanticsRegion(
                    identifier: Some("site-tour-copy".into()),
                    child: Text(cx.view.tr("tour.description")),
                ),
                SemanticsRegion(
                    identifier: Some("site-anchor:invitation".into()),
                    child: Some(invitation.into()),
                ),
                SemanticsRegion(
                    identifier: Some("site-tour-cta".into()),
                    child: Row(
                        children: [
                            SemanticsRegion(
                                identifier: Some("site-client-action:go:1".into()),
                                child: Text(cx.view.tr("tour.scratch")),
                            ),
                            SemanticsRegion(
                                identifier: Some("site-client-action:guide:download".into()),
                                child: Text(cx.view.tr("tour.download")),
                            ),
                        ],
                    ),
                ),
                SemanticsRegion(
                    identifier: Some("site-tour-under".into()),
                    child: Row(
                        children: [
                            Link::to(cx.view.tr("tour.android"), navigation::ANDROID_TUTORIALS),
                            Link::to(cx.view.tr("tour.ios"), navigation::IOS_TUTORIALS),
                            SemanticsRegion(
                                identifier: Some("site-client-action:go:3".into()),
                                child: Text(cx.view.tr("tour.all_targets")),
                            ),
                        ],
                    ),
                ),
            ],
        ),
    )
}
