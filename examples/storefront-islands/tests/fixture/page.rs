use super::*;
use crate::model::PhotoPage;
use fission::server::ServerResponse;
use fission::server::{FissionServerApp, ServerRenderPolicy, WasmIsland, WebRouteMode};

pub fn server() -> FissionServerApp {
    const MODULE: &str = "/assets/islands/qualification.mjs";
    let mut server = FissionServerApp::new("Island browser checks")
        .with_browser_sqlite("fission-island-browser-check")
        .http_handler("GET", "/checks/photos", |ctx| {
            let Some(start) = ctx.request.query.get("start").and_then(|s| s.parse().ok()) else {
                return Ok(ServerResponse::text(
                    400,
                    "text/plain",
                    "Expected an offset",
                ));
            };
            Ok(ServerResponse::text(
                200,
                "application/json",
                serde_json::to_vec(&PhotoPage::at(start))?,
            ))
        });
    for route in ["/checks", "/checks/next"] {
        server = server
            .route_widget::<CheckState, _>(
                route,
                "Island browser checks",
                None,
                WebRouteMode::Server(ServerRenderPolicy::default()),
                CheckPage,
            )
            .island(
                route,
                WasmIsland::new(ROOT, MODULE, ROOT)
                    .entry("storefront_islands::qualification::controls"),
            )
            .island(
                route,
                WasmIsland::new(PAGES, MODULE, PAGES)
                    .entry("storefront_islands::qualification::pages"),
            )
            .island(
                route,
                WasmIsland::new(BADGE, MODULE, BADGE)
                    .entry("storefront_islands::qualification::badge")
                    .hydrate_when_visible(),
            )
            .island(
                route,
                WasmIsland::new(PLAYER, MODULE, PLAYER)
                    .entry("storefront_islands::qualification::video")
                    .hydrate_when_visible(),
            );
    }
    server
}

#[derive(Clone)]
struct CheckPage;

impl From<CheckPage> for Widget {
    fn from(_: CheckPage) -> Widget {
        let mut controls: Vec<Widget> = ACTIONS
            .into_iter()
            .map(|name| {
                Button {
                    child: Some(Text::new(name).into()),
                    ..Default::default()
                }
                .semantics_identifier(name)
                .into()
            })
            .collect();
        for id in [
            "ready",
            "status",
            "route",
            "drop",
            "width",
            "visible",
            "connection",
        ] {
            controls.push(SemanticsRegion::new(Text::new(id)).identifier(id).into());
        }
        Column {
            children: vec![
                SemanticsRegion::new(Column {
                    children: controls,
                    ..Default::default()
                })
                .identifier(ROOT)
                .into(),
                SemanticsRegion::new(Text::new("pending"))
                    .identifier(PAGES)
                    .into(),
                SemanticsRegion::new(Text::new("waiting"))
                    .identifier(BADGE)
                    .site_style(SiteStyle {
                        layout: BoxStyle::default().margin([
                            Length::points(0.0),
                            Length::points(0.0),
                            Length::vh(200.0),
                            Length::points(0.0),
                        ]),
                        ..Default::default()
                    }),
                SemanticsRegion::new(Text::new("player"))
                    .identifier(PLAYER)
                    .into(),
            ],
            ..Default::default()
        }
        .into()
    }
}
