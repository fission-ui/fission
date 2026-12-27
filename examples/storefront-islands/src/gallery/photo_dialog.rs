//! An actual modal dialog with a scrollable viewport, not a second page.
use super::*;

pub(super) struct PhotoDialog<'a> {
    pub env: &'a Env,
    pub photo: &'a str,
    pub count: String,
    pub zoom: f64,
}

impl From<PhotoDialog<'_>> for Widget {
    fn from(dialog: PhotoDialog<'_>) -> Self {
        let PhotoDialog {
            env,
            photo: url,
            count,
            zoom,
        } = dialog;
        let tokens = &env.theme.tokens;
        let image = Image::network(url).semantic_label(env.tr("product.name"));
        let image = if zoom > 1.0 {
            image.width((480.0 * zoom) as f32)
        } else {
            image
        };
        let zoomed = SemanticsRegion::new(SemanticsRegion::new(image).identifier(ZOOM_IMAGE))
            .identifier(ZOOM_PANE)
            .site_style(SiteStyle {
                scroll: Some(SiteScroll::Both),
                layout: BoxStyle::default()
                    .width(Length::min(vec![
                        Length::vw(80.0),
                        Length::rem(30.0),
                        Length::dvh(80.0),
                    ]))
                    .max_height(Length::dvh(62.0))
                    .margin_symmetric(Length::Auto, Length::points(0.0)),
                ..Default::default()
            });
        SemanticsRegion::new(Column {
            children: vec![
                zoomed.into(),
                Text::new(count).into(),
                Row {
                    gap: Some(tokens.spacing.s),
                    wrap: FlexWrap::Wrap,
                    children: vec![
                        control(
                            env,
                            "gallery.previous",
                            "gallery-dialog-prev",
                            GalleryAction::Step(-1),
                        ),
                        control(
                            env,
                            "gallery.next",
                            "gallery-dialog-next",
                            GalleryAction::Step(1),
                        ),
                        control(
                            env,
                            if zoom > 1.0 {
                                "gallery.fit"
                            } else {
                                "gallery.zoom"
                            },
                            "gallery-zoom",
                            GalleryAction::Zoom,
                        ),
                        control(env, "gallery.close", "gallery-close", GalleryAction::Close),
                    ],
                    ..Default::default()
                }
                .into(),
            ],
            gap: Some(tokens.spacing.s),
            ..Default::default()
        })
        .identifier(MODAL)
        .role(Role::Dialog)
        .modal(true)
        .label(env.tr("gallery.title"))
        .site_style(SiteStyle {
            layout: BoxStyle::default()
                .max_width(Length::min(vec![Length::vw(94.0), Length::rem(52.0)]))
                .max_height(Length::dvh(94.0)),
            background: Some(tokens.colors.surface),
            radius: Some(Length::rem(1.0)),
            border: Some((Length::points(0.0), Color::TRANSPARENT)),
            backdrop: Some(Color::BLACK.with_alpha(166)),
            ..Default::default()
        })
    }
}
