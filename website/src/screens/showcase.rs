use crate::navigation::TRY_IN_BROWSER;
use crate::state::DocsState;
use crate::widgets::SiteHeader;
use example_showcase::catalog::Example;
use fission::prelude::*;

fn icon(app: Example) -> &'static str {
    match app {
        Example::Counter => material::content::add_box::outlined(),
        Example::Tasks => material::toggle::check_box::outlined(),
        Example::Market => material::places::storefront::outlined(),
        Example::Pipeline => material::communication::hub::outlined(),
        Example::Projects => material::maps::layers::outlined(),
        Example::Scratchpad => material::image::edit::outlined(),
        Example::FieldInspector => material::communication::location_on::outlined(),
    }
}

fission_component! {
    #[derive(Clone)]
    pub ShowcasePage<DocsState> {
        selected: Option<Example>,
    }

    view(page, _state, cx) {
        let app = page.selected.unwrap_or(Example::Tasks);
        let mode = if page.selected.is_some() {
            "example"
        } else {
            "index"
        };
        let title = cx.view.tr(&format!("showcase.{}", app.slug()));
        let mut url = "/showcase-app/?fission_renderer=canvas2d-software".to_string();
        if page.selected.is_some() {
            url.push_str(&format!("&example={}", app.slug()));
        }
    } => SemanticsRegion(
        identifier: Some("site-showcase-page".to_string()),
        child: Column(
            gap: 0.0,
            children: [
                SiteHeader(),
                SemanticsRegion(
                    identifier: Some(format!("showcase-{mode}")),
                    child: Row(
                        children: [
                            ExampleList(app),
                            SemanticsRegion(
                                identifier: Some("showcase-stage".to_string()),
                                child: Column(
                                    children: [
                                        ExampleToolbar(app, title.clone()),
                                        SemanticsRegion(
                                            identifier: Some("site-showcase-frame".to_string()),
                                            label: Some(cx.view.tr("showcase.frame_label")),
                                            child: WebView(
                                                id: WidgetId::explicit("website.showcase.web-app"),
                                                url: url,
                                                label: Some(title),
                                            ),
                                        ),
                                    ],
                                ),
                            ),
                        ],
                    ),
                ),
            ],
        ),
    )
}

fission_component! {
    ExampleList<DocsState> {
        active: Example,
    }

    view(list, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => SemanticsRegion(
        identifier: Some("showcase-list".to_string()),
        label: Some(cx.view.tr("showcase.examples")),
        child: Column(
            children: [
                Text(cx.view.tr("showcase.examples"))
                    .size(tokens.typography.heading2_size)
                    .weight(tokens.typography.font_weight_bold),
                for entry in Example::ALL {
                    ExampleLink(entry, entry == list.active, key: entry.slug())
                },
            ],
        ),
    )
}

fission_component! {
    ExampleLink<DocsState> {
        example: Example,
        current: bool,
    }

    view(item, _state, cx) {
        let class = if item.current {
            "showcase-selected"
        } else {
            "showcase-entry"
        };
        let label = cx.view.tr(&format!("showcase.{}", item.example.slug()));
    } => SemanticsRegion(
        identifier: Some(class.to_owned()),
        child: SemanticsRegion(
            label: Some(label.clone()),
            child: Row(
                align_items: ir_op::AlignItems::Center,
                children: [
                    Icon::svg(icon(item.example)).size(22.0),
                    Text(label),
                ],
            ),
        )
            .hyperlink(Hyperlink::new(item.example.path())),
    )
}

fission_component! {
    ExampleToolbar<DocsState> {
        app: Example,
        title: String,
    }

    view(bar, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => SemanticsRegion(
        identifier: Some("showcase-toolbar".to_string()),
        child: Row(
            align_items: ir_op::AlignItems::Center,
            children: [
                SemanticsRegion(
                    identifier: Some("showcase-back".to_string()),
                    child: SemanticsRegion(
                        label: Some(cx.view.tr("showcase.examples")),
                        child: Row(
                            align_items: ir_op::AlignItems::Center,
                            children: [
                                Icon::svg(material::navigation::arrow_back::round()).size(18.0),
                                Text(cx.view.tr("showcase.examples")),
                            ],
                        ),
                    )
                        .hyperlink(Hyperlink::new(TRY_IN_BROWSER)),
                ),
                SemanticsRegion(
                    identifier: Some("site-heading-1:showcase-app".to_string()),
                    child: Text(bar.title.clone())
                        .size(tokens.typography.heading1_size)
                        .weight(tokens.typography.font_weight_bold),
                ),
                SemanticsRegion(
                    identifier: Some("site-disclosure:example-details".to_string()),
                    child: Column(
                        children: [
                            SemanticsRegion(
                                identifier: Some(
                                    "site-disclosure-summary:example-details".to_string(),
                                ),
                                child: Row(
                                    align_items: ir_op::AlignItems::Center,
                                    children: [
                                        Icon::svg(material::action::info::outlined()).size(22.0),
                                        Text(cx.view.tr("showcase.details")),
                                    ],
                                ),
                            ),
                            SemanticsRegion(
                                identifier: Some("showcase-notes".to_string()),
                                child: Column(
                                    gap: tokens.spacing.s,
                                    children: [
                                        Text(
                                            cx.view.tr(&format!("showcase.{}.about", bar.app.slug())),
                                        ),
                                        Text(cx.view.tr("showcase.run"))
                                            .weight(tokens.typography.font_weight_semibold),
                                        Text(bar.app.command()),
                                        Link::to(cx.view.tr("showcase.source"), bar.app.source()),
                                    ],
                                ),
                            ),
                        ],
                    ),
                ),
            ],
        ),
    )
}
