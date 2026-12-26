use fission::prelude::*;

pub const WEBVIEW_DEMO_URL: &str = concat!(
    "data:text/html;charset=utf-8,",
    "%3C%21doctype%20html%3E%3Chtml%3E%3Chead%3E",
    "%3Cmeta%20name%3D%22viewport%22%20content%3D%22width%3Ddevice-width%2C%20initial-scale%3D1%22%3E",
    "%3Cstyle%3Ehtml%2Cbody%7Bmargin%3A0%3Bheight%3A100%25%3Bfont-family%3A-apple-system%2CBlinkMacSystemFont%2CSegoe%20UI%2Csans-serif%3Bbackground%3Alinear-gradient%28135deg%2C%23082f49%2C%2314b8a6%29%3Bcolor%3Awhite%7D.card%7Bheight%3A100%25%3Bdisplay%3Agrid%3Bplace-items%3Acenter%3Btext-align%3Acenter%7D.card%20div%7Bpadding%3A24px%3Bborder%3A1px%20solid%20rgba%28255%2C255%2C255%2C.45%29%3Bborder-radius%3A22px%3Bbackground%3Argba%28255%2C255%2C255%2C.12%29%3Bbox-shadow%3A0%2024px%2070px%20rgba%280%2C0%2C0%2C.25%29%7Dh1%7Bmargin%3A0%3Bfont-size%3A42px%3Bline-height%3A1%7Dp%7Bmargin%3A12px%200%200%3Bfont-size%3A18px%7D%3C%2Fstyle%3E",
    "%3C%2Fhead%3E%3Cbody%3E%3Cmain%20class%3D%22card%22%3E%3Cdiv%3E%3Ch1%3EWKWebView%20content%3C%2Fh1%3E",
    "%3Cp%3EDeterministic%20data%20URL%20rendered%20by%20the%20host.%3C%2Fp%3E%3C%2Fdiv%3E%3C%2Fmain%3E%3C%2Fbody%3E%3C%2Fhtml%3E",
);

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct WebViewEmbedState;

impl GlobalState for WebViewEmbedState {}

fission_component! {
    pub WebViewEmbedApp<WebViewEmbedState>
    view(_app, _state, cx) {
        let colours = &cx.view.env().theme.tokens.colors;
    } => Container(
        Column(
            gap: 16.0,
            children: [
                Text("WebView embed").size(28.0),
                Text("A bounded host-backed web surface.").size(14.0).color(colours.text_secondary),
                Container(
                    WebView(
                        WidgetId::explicit("embed-webview.demo"),
                        WEBVIEW_DEMO_URL,
                        label: None,
                        user_agent: None,
                        width: Some(480.0),
                        height: Some(270.0),
                    ),
                )
                    .width(480.0)
                    .height(270.0)
                    .border(colours.border, 1.0),
            ],
        ),
    )
        .padding_all(32.0)
}

use fission_test::prelude::DisplayOp;
use fission_test::TestHarness;

#[derive(Clone)]
struct SiblingBrowsers;

impl From<SiblingBrowsers> for Widget {
    fn from(_: SiblingBrowsers) -> Self {
        let public_id = WidgetId::explicit("browser.explicit");
        let anonymous = |url| WebView {
            width: Some(140.0),
            height: Some(80.0),
            ..WebView::new(WidgetId::from_u128(0), url)
        };
        let named = WebView {
            id: public_id,
            ..anonymous("data:text/html,named")
        };
        fission_core::build::with_widget_id(WidgetId::explicit("browser.parent"), || {
            Column {
                children: vec![
                    named.id(public_id),
                    anonymous("data:text/html,left").into(),
                    anonymous("data:text/html,right").into(),
                ],
                ..Default::default()
            }
            .into()
        })
    }
}

#[test]
fn shared_scope_keeps_three_distinct_browser_surfaces_across_rebuilds() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(WebViewEmbedState).with_root_widget(SiblingBrowsers);
    harness.pump()?;
    let states = &harness.runtime.runtime_state.web.states;
    assert_eq!(states.len(), 3);
    assert_eq!(
        states[&WidgetId::explicit("browser.explicit")].url,
        "data:text/html,named"
    );
    let registered: Vec<_> = states
        .iter()
        .map(|(id, state)| (*id, state.url.clone()))
        .collect();
    harness.env.viewport_size = fission::layout::LayoutSize::new(900.0, 720.0);
    harness.pump()?;
    for (id, url) in registered {
        assert_ne!(id.as_u128(), 0);
        assert_eq!(harness.runtime.runtime_state.web.states[&id].url, url);
    }
    let list = harness.get_last_display_list().expect("display list");
    assert_eq!(
        list.ops
            .iter()
            .filter(|op| matches!(op, DisplayOp::DrawSurface { .. }))
            .count(),
        3
    );
    Ok(())
}

#[test]
fn webview_example_renders_a_surface_embed_and_syncs_web_state() {
    let widget_id = WidgetId::explicit("embed-webview.demo");
    let mut harness = TestHarness::new(WebViewEmbedState).with_root_widget(WebViewEmbedApp);

    harness.pump().expect("pump webview example");

    let web_state = harness
        .runtime
        .runtime_state
        .web
        .states
        .get(&widget_id)
        .expect("web state should be registered");
    assert_eq!(web_state.url, WEBVIEW_DEMO_URL);

    let display_list = harness.get_last_display_list().expect("display list");
    assert!(display_list
        .ops
        .iter()
        .any(|op| op.text().as_deref() == Some("WebView embed")));
    assert!(display_list.ops.iter().any(|op| matches!(
        op,
        DisplayOp::DrawSurface { rect, .. }
            if rect.size.width == 480.0 && rect.size.height == 270.0
    )));
}

#[test]
fn resize_preserves_navigation_and_unmount_releases_the_webview() -> anyhow::Result<()> {
    let target = WidgetId::explicit("embed-webview.demo");
    let mut harness = TestHarness::new(WebViewEmbedState).with_root_widget(WebViewEmbedApp);
    harness.pump()?;
    let state = harness
        .runtime
        .runtime_state
        .web
        .states
        .get_mut(&target)
        .unwrap();
    // Simulate the host finishing the initial navigation.
    assert!(state.loading);
    state.loading = false;
    state.title = Some("First document".into());
    harness.env.viewport_size = fission::layout::LayoutSize::new(900.0, 720.0);
    harness.pump()?;
    let state = &harness.runtime.runtime_state.web.states[&target];
    assert!(!state.loading, "resizing must not reload the same URL");
    assert_eq!(state.title.as_deref(), Some("First document"));
    let url = "data:text/html,second";
    let mut harness = harness.with_root_widget(WebView::new(target, url));
    harness.pump()?;
    let state = &harness.runtime.runtime_state.web.states[&target];
    assert!(state.loading);
    assert_eq!(state.url, url);
    let mut harness = harness.with_root_widget(Text::new("Closed"));
    harness.pump()?;
    assert!(!harness
        .runtime
        .runtime_state
        .web
        .states
        .contains_key(&target));
    assert!(!harness
        .get_last_display_list()
        .unwrap()
        .ops
        .iter()
        .any(|op| matches!(op, DisplayOp::DrawSurface { .. })));
    Ok(())
}
