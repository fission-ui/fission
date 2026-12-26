use fission::site::{build_from_cli, FissionSite};

fission_component! {
    pub PriceList<Quote>
    view(_list, state, cx) {
        let with_sign_in = Quote {
            pages: state.pages,
            screens: state.screens + 1,
        };
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.m,
        children: [
            Text(cx.view.tr("quote.title")).size(tokens.typography.heading1_size),
            Text(cx.view.tr("quote.base")),
            Text(format!("{}: {}", cx.view.tr("quote.pages"), state.pages)),
            Text(format!("{}: {}", cx.view.tr("quote.screens"), state.screens)),
            Text(format!(
                "{}: {}",
                cx.view.tr("price.original"),
                pounds(state.total())
            )),
            Text(format!(
                "{}: {}",
                cx.view.tr("price.signin"),
                pounds(with_sign_in.total())
            )),
        ],
    )
}

pub fn site() -> FissionSite {
    FissionSite::new()
        .with_env(crate::labels::environment("en-GB"))
        .route_widget::<Quote, _>("/", "Website and app prices", None, PriceList)
}

pub fn run() -> anyhow::Result<()> {
    build_from_cli(site())
}

#[test]
fn both_quotes_are_visible_in_the_generated_page() -> anyhow::Result<()> {
    use fission::site::{build_site, SiteBuildOptions};
    let mut options = SiteBuildOptions::for_project(".", "Example prices");
    options.output_dir =
        std::env::current_dir()?.join(format!("target/price-page-test-{}", std::process::id()));
    options.content_routes.clear();
    options.clean = false;
    let report = build_site(&options, &site())?;
    let html = std::fs::read_to_string(report.output_dir.join("index.html"))?;
    assert!(html.contains("£1,020"));
    assert!(html.contains("£1,100"));
    Ok(())
}
