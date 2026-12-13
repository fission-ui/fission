use crate::content::GoalMeta;
use crate::navigation;
use crate::state::DocsState;
use crate::widgets::{copy, TutorialCard};
use fission::prelude::*;

fission_component! {
    pub TutorialGallery<DocsState> {
        props { tutorials: Vec<GoalMeta> }
    }
    view(gallery, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let featured_tutorials = [
            ("rust-admin-panel", "/img/tutorials/rust-admin-panel.png", "home.learn.admin_body"),
            ("rust-android-ios-app", "/img/tutorials/rust-android-ios-app.png", "home.learn.mobile_body"),
            ("rust-product-inventory", "/img/tutorials/rust-product-inventory.png", "home.learn.site_body"),
        ]
        .into_iter()
        .filter_map(|(app, image, description)| {
            let tutorial = gallery.tutorials.iter().find(|tutorial| tutorial.app == app)?;
            Some((tutorial, image, cx.view.env().tr(description)))
        })
        .collect::<Vec<_>>();
    } =>
    SemanticsRegion(
        identifier: Some("home-tutorials".to_string()),
        label: Some(cx.view.env().tr("home.learn.title")),
        child: Column(
            gap: tokens.spacing.l,
            children: [
                Row(children: [
                    Column(gap: tokens.spacing.s, children: [
                        SemanticsRegion(
                            copy("home.learn.title")
                                .weight(tokens.typography.font_weight_bold),
                            identifier: Some("site-heading-2:tutorial-highlights".to_string()),
                        ),
                        copy("home.learn.summary").color(tokens.colors.text_secondary),
                    ]),
                    Spacer(flex_grow: 1.0),
                    Link::to(cx.view.env().tr("home.learn.all"), navigation::TUTORIALS),
                ]),
                Row(
                    gap: tokens.spacing.l,
                    align_items: ir_op::AlignItems::Stretch,
                    wrap: ir_op::FlexWrap::Wrap,
                    children: [
                        for (tutorial, image, description) in featured_tutorials.iter().cloned() {
                            TutorialCard(
                                tutorial.title.clone(),
                                description,
                                tutorial.path.clone(),
                                tutorial.difficulty.clone(),
                                tutorial.duration.clone(),
                                image,
                                true,
                                key: tutorial.path.clone(),
                            )
                        }
                    ],
                ),
            ],
        ),
    )
}
