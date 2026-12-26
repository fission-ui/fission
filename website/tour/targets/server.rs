use fission::server::{run_from_cli, FissionServerApp, ServerPrivatePolicy, WebRouteMode};

fn link(pages: u32, screens: u32) -> String {
    format!("/?pages={pages}&screens={screens}")
}

fission_component! {
    pub QuotePage<Quote>
    view(_page, state, cx) {
        let p = state.pages;
        let s = state.screens;
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.m,
        children: [
            Text(cx.view.tr("quote.title")).size(tokens.typography.heading1_size),
            Text(cx.view.tr("quote.base")),
            Text(format!("{}: {}", cx.view.tr("quote.pages"), p)),
            Row(
                gap: tokens.spacing.m,
                children: [
                    if p > 1 {
                        Link::to(cx.view.tr("page.remove"), link(p - 1, s))
                    },
                    if p < 99 {
                        Link::to(cx.view.tr("page.add"), link(p + 1, s))
                    },
                ],
            ),
            Text(format!("{}: {}", cx.view.tr("quote.screens"), s)),
            Row(
                gap: tokens.spacing.m,
                children: [
                    if s > 1 {
                        Link::to(cx.view.tr("screen.remove"), link(p, s - 1))
                    },
                    if s < 99 {
                        Link::to(cx.view.tr("screen.add"), link(p, s + 1))
                    },
                ],
            ),
            Text(pounds(state.total())).size(tokens.typography.heading1_size),
            Link::to(cx.view.tr("edit.reset"), "/"),
        ],
    )
}

pub fn server() -> FissionServerApp {
    FissionServerApp::new("Estimate")
        .with_env(crate::labels::environment("en-GB"))
        .route_widget_with_state::<Quote, _, _>(
            "/",
            "Website and app estimate",
            None,
            WebRouteMode::ServerPrivate(ServerPrivatePolicy::default()),
            QuotePage,
            |ctx| {
                let quantity = |key: &str, fallback| {
                    ctx.request
                        .query
                        .get(key)
                        .and_then(|value| value.parse::<u32>().ok())
                        .filter(|value| (1..=99).contains(value))
                        .unwrap_or(fallback)
                };
                let original = Quote::default();
                Ok(Quote {
                    pages: quantity("pages", original.pages),
                    screens: quantity("screens", original.screens),
                })
            },
        )
}

pub fn run() -> anyhow::Result<()> {
    run_from_cli(server())
}

#[test]
fn the_server_returns_the_new_price() -> anyhow::Result<()> {
    use fission::server::{ServerRenderer, ServerRequest};

    let renderer = ServerRenderer::new(server());
    let mut request = ServerRequest::get("/");
    let first = renderer.handle(request.clone())?;
    assert_eq!(first.status, 200);
    let html = String::from_utf8(first.body)?;
    assert!(html.contains("£1,020"));
    assert!(html.contains("screens=4"));
    request.query.insert("pages".into(), "4".into());
    request.query.insert("screens".into(), "4".into());
    let changed = renderer.handle(request.clone())?;
    assert_eq!(changed.status, 200);
    assert!(String::from_utf8(changed.body)?.contains("£1,100"));
    request.query.insert("screens".into(), "0".into());
    let invalid = renderer.handle(request)?;
    assert!(String::from_utf8(invalid.body)?.contains("£1,020"));
    Ok(())
}
