//! The stage keeps its aspect ratio before the first image has loaded.
use super::*;

pub(super) struct GalleryStage<'a> {
    pub env: &'a Env,
    pub photo: &'a str,
    pub count: &'a str,
    pub interactive: bool,
}

impl From<GalleryStage<'_>> for Widget {
    fn from(stage: GalleryStage<'_>) -> Self {
        let env = stage.env;
        let surface = env.theme.tokens.colors.surface;
        let image = Image::network(stage.photo)
            .semantic_label(env.tr("product.name"))
            .site_style(SiteStyle {
                layout: BoxStyle::default()
                    .aspect_ratio(4.0 / 3.0)
                    .overflow(Overflow::Clip),
                radius: Some(Length::rem(1.0)),
                ..Default::default()
            });
        let count = Text::new(stage.count.to_owned())
            .semantics_identifier("gallery-count")
            .site_style(SiteStyle {
                layout: BoxStyle::default()
                    .positioned(BoxPosition {
                        bottom: Some(Length::rem(1.0)),
                        left: Some(Length::rem(1.0)),
                        ..Default::default()
                    })
                    .padding_symmetric(Length::rem(0.75), Length::rem(0.5)),
                background: Some(surface),
                radius: Some(Length::rem(2.0)),
                ..Default::default()
            });
        let mut children = vec![
            SemanticsRegion::new(image).identifier(MAIN_IMAGE).into(),
            count,
        ];
        if stage.interactive {
            children.push(
                control(env, "gallery.open", OPEN, GalleryAction::Open).site_style(SiteStyle {
                    layout: BoxStyle::default().positioned(BoxPosition {
                        bottom: Some(Length::rem(1.0)),
                        right: Some(Length::rem(1.0)),
                        ..Default::default()
                    }),
                    background: Some(surface),
                    radius: Some(Length::rem(0.75)),
                    ..Default::default()
                }),
            );
        }
        SemanticsRegion::new(ZStack {
            children,
            ..Default::default()
        })
        .identifier(STAGE)
        .role(Role::Group)
        .label(env.tr("gallery.title"))
        .into()
    }
}
