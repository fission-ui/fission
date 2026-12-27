//! The same filmstrip has native links on the server and buttons after boot.
use super::*;

pub(super) struct Thumbnails<'a> {
    pub env: &'a Env,
    pub state: &'a GalleryState,
}

impl From<Thumbnails<'_>> for Widget {
    fn from(strip: Thumbnails<'_>) -> Self {
        let items = strip
            .state
            .photos
            .iter()
            .enumerate()
            .map(|(index, photo)| strip.thumbnail(index, photo))
            .collect();
        SemanticsRegion::new(Row {
            children: items,
            gap: Some(strip.env.theme.tokens.spacing.s),
            ..Default::default()
        })
        .identifier("gallery-thumbnails")
        .site_style(SiteStyle {
            scroll: Some(SiteScroll::Horizontal),
            layout: BoxStyle::default().padding_symmetric(Length::points(0.0), Length::rem(0.25)),
            ..Default::default()
        })
    }
}

impl Thumbnails<'_> {
    fn thumbnail(&self, index: usize, url: &str) -> Widget {
        let name = format!("gallery-thumb-{index}");
        let text = format!("{} {}", self.env.tr("gallery.view"), index + 1);
        let tokens = &self.env.theme.tokens;
        let selected = self.state.selected == index;
        let content = Image::network(url)
            .semantic_label(text.clone())
            .site_style(SiteStyle {
                layout: BoxStyle::default()
                    .width(Length::clamp(
                        Length::rem(4.0),
                        Length::vw(12.0),
                        Length::rem(5.0),
                    ))
                    .overflow(Overflow::Clip),
                radius: Some(Length::rem(0.45)),
                ..Default::default()
            });
        let item: Widget = if self.state.hydrated {
            Button {
                id: Some(WidgetId::explicit(&name)),
                child: Some(content),
                variant: ButtonVariant::Ghost,
                padding: Some([tokens.spacing.xs; 4]),
                on_press: Some(GalleryAction::Select(index).into()),
                semantics: Some(Semantics {
                    role: Role::Button,
                    label: Some(text),
                    current_item: selected.then_some(fission::core::CurrentItem::True),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .semantics_identifier(name)
            .into()
        } else {
            let link = SemanticsRegion::new(content)
                .identifier(name)
                .href(format!("{PATH}?photo={}#product-gallery", index + 1))
                .label(text);
            if selected {
                link.current_item(fission::core::CurrentItem::True).into()
            } else {
                link.into()
            }
        };
        item.site_style(SiteStyle {
            layout: BoxStyle::default()
                .flex(0.0, 0.0)
                .padding_all(Length::rem(0.25)),
            radius: Some(Length::rem(0.75)),
            border: Some((
                Length::points(2.0),
                // Only buttons switch the image in place. The fallback
                // links still announce the current destination.
                if self.state.hydrated && selected {
                    tokens.colors.primary
                } else {
                    Color::TRANSPARENT
                },
            )),
            ..Default::default()
        })
    }
}
