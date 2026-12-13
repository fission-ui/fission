//! Rendered website qualification, not a test of the legacy documentation template.
//! Serve website/dist/site with scripts/serve_website_qa.py, then set
//! FISSION_SHOWCASE_PAGE_URL=http://127.0.0.1:6467/showcase/ and run with --ignored.
use anyhow::{Context, Result};
use fission_test_driver::{BrowserTestOptions, LiveTestClient};
use serde_json::Value;
use std::time::{Duration, Instant};

const OBSERVE_LAYOUT: &str = r#"(() => {
    const page = document.querySelector('[data-fission-semantics="site-showcase-page"]');
    const iframe = page?.querySelector('[data-fission-semantics="site-showcase-frame"] iframe');
    const header = page?.querySelector('[data-fission-semantics="site-header"]');
    const toolbar = page?.querySelector('[data-fission-semantics="showcase-toolbar"]');
    const list = page?.querySelector('[data-fission-semantics="showcase-list"]');
    const back = page?.querySelector('[data-fission-semantics="showcase-back"]');
    if (!iframe || !header || !toolbar || !list || !back) return null;
    const frame = iframe.getBoundingClientRect();
    const navigation = header.getBoundingClientRect();
    const wide = header.querySelector('[data-fission-semantics="site-primary-nav"]');
    const toggle = header.querySelector('[data-fission-sidebar-toggle]');
    const controls = [...header.querySelectorAll('a,button')]
        .filter(el => el.clientWidth && !el.closest('[data-fission-semantics="site-mobile-menu"]'));
    const headerProblems = controls.filter((el, i) => {
        const bounds = el.getBoundingClientRect();
        const label = el.querySelector('.fission-site-text-run');
        const text = document.createRange();
        text.selectNodeContents(label ?? el);
        const lines = [...text.getClientRects()].filter(r => r.width > 0);
        return bounds.left < 0 || bounds.right > innerWidth ||
            (i && bounds.left < controls[i - 1].getBoundingClientRect().right - 1) ||
            lines.some(line => line.top >= lines[0].bottom);
    }).map(el => el.textContent.trim());
    const title = toolbar.querySelector('h1').getBoundingClientRect();
    const backLabel = back.querySelector('.fission-site-text-run').getBoundingClientRect();
    const details = toolbar.querySelector('summary').getBoundingClientRect();
    const child = iframe.contentWindow;
    const canvas = child?.document.querySelector('canvas');
    const canvasBounds = canvas?.getBoundingClientRect();
    return {
        viewportWidth: innerWidth,
        viewportHeight: innerHeight,
        scrollWidth: document.documentElement.scrollWidth,
        headerTop: navigation.top,
        headerBottom: navigation.bottom,
        primaryNav: !!wide?.clientWidth,
        hasMenu: !!toggle?.clientWidth,
        headerProblems,
        toolbarTop: toolbar.getBoundingClientRect().top,
        toolbarBottom: toolbar.getBoundingClientRect().bottom,
        listWidth: list.getBoundingClientRect().width,
        backWidth: back.getBoundingClientRect().width,
        titleGap: Math.min(title.left - backLabel.right, details.left - title.right),
        count: list.querySelectorAll('a').length,
        open: !!toolbar.querySelector('details[open]'),
        frameTop: frame.top,
        frameBottom: frame.bottom,
        frameLeft: frame.left,
        frameRight: frame.right,
        frameWidth: frame.width,
        frameHeight: frame.height,
        frameTitle: iframe.title,
        loading: !!child?.document.querySelector('.showcase-loader'),
        pageTimeOrigin: performance.timeOrigin,
        appTimeOrigin: child?.performance.timeOrigin,
        appLocation: child?.location.href,
        appViewportWidth: child?.innerWidth,
        appViewportHeight: child?.innerHeight,
        canvasWidth: canvasBounds?.width ?? 0,
        canvasHeight: canvasBounds?.height ?? 0
    };
})()"#;

fn observe_rendered_layout(browser: &LiveTestClient) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let layout = browser.browser_evaluate_json(OBSERVE_LAYOUT)?;
        if layout["canvasWidth"].as_f64().unwrap_or_default() > 0.0
            && layout["canvasHeight"].as_f64().unwrap_or_default() > 0.0
            && (number(&layout, "canvasWidth") - number(&layout, "frameWidth")).abs() <= 1.0
            && (number(&layout, "canvasHeight") - number(&layout, "frameHeight")).abs() <= 1.0
        {
            return Ok(layout);
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "website showcase did not load its real canvas app: {layout}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn number(layout: &Value, key: &str) -> f64 {
    layout[key]
        .as_f64()
        .unwrap_or_else(|| panic!("missing numeric {key} in showcase layout: {layout}"))
}

fn verify_layout(layout: &Value, width: u32, height: u32) {
    println!("website showcase viewport layout: {layout}");
    let viewport_width = number(layout, "viewportWidth");
    let viewport_height = number(layout, "viewportHeight");
    let header_bottom = number(layout, "headerBottom");
    assert_eq!(viewport_width, f64::from(width), "{layout}");
    assert_eq!(viewport_height, f64::from(height), "{layout}");
    assert_eq!(
        layout["loading"], false,
        "loading status must clear after mount: {layout}"
    );
    assert!(number(layout, "headerTop").abs() <= 1.0, "{layout}");
    assert_ne!(
        layout["primaryNav"], layout["hasMenu"],
        "show either desktop navigation or Menu: {layout}"
    );
    assert_eq!(
        layout["headerProblems"],
        serde_json::json!([]),
        "header controls must not overlap or break labels across lines: {layout}"
    );
    assert!(
        header_bottom > 0.0 && header_bottom < viewport_height / 3.0,
        "header must leave the app most of the viewport: {layout}"
    );
    assert_eq!(
        number(layout, "count"),
        example_showcase::catalog::Example::ALL.len() as f64
    );
    let compact = width <= 760;
    let list_width = number(layout, "listWidth");
    assert_eq!(list_width == 0.0, compact, "{layout}");
    assert_eq!(number(layout, "backWidth") > 0.0, compact, "{layout}");
    if compact {
        assert!(
            number(layout, "titleGap") >= 7.5,
            "the example title must not touch the navigation labels: {layout}"
        );
    }
    assert!(
        (number(layout, "toolbarTop") - header_bottom).abs() <= 2.0,
        "{layout}"
    );
    assert!(
        (number(layout, "frameTop") - number(layout, "toolbarBottom")).abs() <= 2.0,
        "{layout}"
    );
    let margin = viewport_height - number(layout, "frameBottom");
    assert!((0.0..=22.0).contains(&margin), "{layout}");
    assert!(
        number(layout, "frameHeight") >= viewport_height * 0.65,
        "an example must still get most of the viewport: {layout}"
    );
    let left = number(layout, "frameLeft") - list_width;
    let right = viewport_width - number(layout, "frameRight");
    assert!(
        (0.0..=38.0).contains(&left) && (left - right).abs() <= 2.0,
        "{layout}"
    );
    assert!(
        number(layout, "scrollWidth") <= viewport_width + 1.0,
        "{layout}"
    );
    assert!(
        (number(layout, "canvasWidth") - number(layout, "frameWidth")).abs() <= 1.0
            && (number(layout, "canvasHeight") - number(layout, "frameHeight")).abs() <= 1.0,
        "the real app's canvas must fill its iframe after layout settles: {layout}"
    );
    assert!(
        layout["frameTitle"]
            .as_str()
            .is_some_and(|title| !title.is_empty()),
        "showcase frame needs its accessible label: {layout}"
    );
    assert!(
        layout["appLocation"].as_str().is_some_and(|url| {
            url.contains("/showcase-app/") && url.contains("fission_renderer=canvas2d-software")
        }),
        "showcase must run the actual built example app: {layout}"
    );
}

fn screenshot_if_requested(browser: &LiveTestClient, name: &str) -> Result<()> {
    if let Some(directory) = std::env::var_os("FISSION_WEBSITE_QA_OUTPUT") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory)?;
        let path = directory.join(format!("{name}.png"));
        browser.screenshot(path.to_str().context("QA screenshot path is not UTF-8")?)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_SHOWCASE_PAGE_URL, built website/showcase assets and Chromium"]
fn showcase_fills_viewport_across_same_session_desktop_and_narrow_resizes() -> Result<()> {
    let url = std::env::var("FISSION_SHOWCASE_PAGE_URL").context("set the website showcase URL")?;
    let mut options = BrowserTestOptions::new(url).website();
    options.viewport_width = 1280;
    options.viewport_height = 900;
    let browser = LiveTestClient::launch_browser(options)?;
    let landing = observe_rendered_layout(&browser)?;
    verify_layout(&landing, 1280, 900);
    assert_eq!(landing["open"], false);
    assert_eq!(
        browser.browser_evaluate_json(
            r#"document.querySelector('[data-fission-semantics="showcase-selected"] a').pathname"#,
        )?,
        "/showcase/todo-design-system/"
    );
    screenshot_if_requested(&browser, "showcase-landing")?;
    tap_visible(
        &browser,
        r#"[data-fission-semantics="showcase-list"] a[href$="counter/"]"#,
    )?;
    browser.wait_for_idle(15_000, true)?;
    let first = observe_rendered_layout(&browser)?;
    assert!(!first["open"].as_bool().unwrap());
    assert!(first["appLocation"]
        .as_str()
        .unwrap()
        .contains("example=counter"));
    for width in [1280, 390, 760, 761, 980, 1181, 1248, 1249, 1280] {
        browser.simulate_resize(width, 900)?;
        let layout = observe_rendered_layout(&browser)?;
        verify_layout(&layout, width, 900);
        assert_eq!(layout["pageTimeOrigin"], first["pageTimeOrigin"]);
        assert_eq!(
            layout["appTimeOrigin"], first["appTimeOrigin"],
            "resizing must not reload the embedded application"
        );
        screenshot_if_requested(&browser, &format!("showcase-desktop-{width}"))?;
        if width == 980 {
            verify_navigation_menu(&browser, &layout)?;
        }
    }
    Ok(())
}

fn verify_navigation_menu(browser: &LiveTestClient, before: &Value) -> Result<()> {
    let toggle = "[data-fission-sidebar-toggle]";
    tap_visible(browser, toggle)?;
    let menu_fits = browser.browser_evaluate_json(
        r#"(() => {
        const menu = document.querySelector('[data-fission-semantics="site-mobile-menu"]');
        const button = document.querySelector('[data-fission-sidebar-toggle]');
        const bounds = menu.getBoundingClientRect();
        return button.getAttribute('aria-expanded') === 'true' &&
            bounds.top >= button.getBoundingClientRect().bottom && bounds.height > 0 &&
            bounds.left >= 0 && bounds.right <= innerWidth && bounds.bottom <= innerHeight &&
            menu.scrollWidth <= menu.clientWidth && !!menu.querySelector('a[href$="showcase/"]');
    })()"#,
    )?;
    assert_eq!(menu_fits, true, "navigation must fit below its toggle");
    let open = observe_rendered_layout(browser)?;
    assert_eq!(open["frameTop"], before["frameTop"]);
    assert_eq!(open["frameHeight"], before["frameHeight"]);
    screenshot_if_requested(
        browser,
        &format!("showcase-menu-{}", before["viewportWidth"]),
    )?;
    tap_visible(browser, toggle)?;
    let closed = observe_rendered_layout(browser)?;
    assert_eq!(closed["appTimeOrigin"], before["appTimeOrigin"]);
    assert_eq!(
        browser.browser_evaluate_json(
            r#"document.querySelector('[data-fission-sidebar-toggle]').getAttribute('aria-expanded')"#
        )?,
        "false"
    );
    Ok(())
}

fn tap_visible(browser: &LiveTestClient, selector: &str) -> Result<()> {
    let point = browser.browser_evaluate_json(&format!(
        r#"(() => {{
            const target = document.querySelector({selector:?});
            if (!target) return null;
            const r = target.getBoundingClientRect();
            const x = r.x + r.width / 2, y = r.y + r.height / 2;
            if (r.height < 40 || !target.contains(document.elementFromPoint(x, y))) return null;
            return {{x,y}};
        }})()"#
    ))?;
    anyhow::ensure!(
        !point.is_null(),
        "missing/covered navigation target: {selector}"
    );
    browser.tap(number(&point, "x") as f32, number(&point, "y") as f32)
}

fn verify_mobile_list(browser: &LiveTestClient) -> Result<()> {
    browser.wait_for_idle(10_000, true)?;
    let choices = browser.browser_evaluate_json(r#"(() => {
        const list = document.querySelector('[data-fission-semantics="showcase-index"] [data-fission-semantics="showcase-list"]');
        const stage = document.querySelector('[data-fission-semantics="showcase-stage"]');
        if (!list?.clientWidth || stage.clientWidth || document.documentElement.scrollWidth > innerWidth) return null;
        // A hidden stage must not start a second app behind the list.
        const preview = stage.querySelector('iframe')?.contentWindow;
        if (preview?.document.querySelector('canvas') ||
            preview?.performance.getEntriesByType('resource').some(r => r.name.endsWith('.wasm'))) return null;
        const links = Array.from(list.querySelectorAll('a'));
        if (links.some(a => a.clientHeight < 44 || a.clientWidth < list.clientWidth * .85)) return null;
        return links.map(a => a.pathname);
    })()"#)?;
    let expected: Vec<_> = example_showcase::catalog::Example::ALL
        .iter()
        .map(|app| app.path())
        .collect();
    assert_eq!(choices, serde_json::json!(expected));
    Ok(())
}

#[test]
#[ignore = "requires FISSION_SHOWCASE_PAGE_URL, built website/showcase assets and Chromium"]
fn mobile_list_opens_a_working_app_and_discloses_details_without_resetting_it() -> Result<()> {
    let url = std::env::var("FISSION_SHOWCASE_PAGE_URL").context("set the website showcase URL")?;
    let mut options = BrowserTestOptions::new(url).website().mobile(1.0);
    options.viewport_width = 390;
    options.viewport_height = 844;
    let browser = LiveTestClient::launch_browser(options)?;
    verify_mobile_list(&browser)?;
    screenshot_if_requested(&browser, "showcase-mobile-choices")?;
    tap_visible(
        &browser,
        r#"[data-fission-semantics="showcase-list"] a[href$="field-inspector/"]"#,
    )?;
    browser.wait_for_idle(15_000, true)?;
    let layout = observe_rendered_layout(&browser)?;
    verify_layout(&layout, 390, 844);
    assert!(layout["appLocation"]
        .as_str()
        .unwrap()
        .contains("example=field-inspector"));
    assert_eq!(layout["open"], false);
    screenshot_if_requested(&browser, "showcase-mobile-390")?;
    for open in [true, false] {
        tap_visible(
            &browser,
            r#"[data-fission-semantics="showcase-toolbar"] summary"#,
        )?;
        let after = observe_rendered_layout(&browser)?;
        assert_eq!(after["open"], open);
        assert_eq!(after["appTimeOrigin"], layout["appTimeOrigin"]);
        if open {
            screenshot_if_requested(&browser, "showcase-mobile-details")?;
        }
    }
    browser.simulate_resize(320, 568)?;
    let narrow = observe_rendered_layout(&browser)?;
    verify_layout(&narrow, 320, 568);
    assert_eq!(narrow["appTimeOrigin"], layout["appTimeOrigin"]);
    verify_navigation_menu(&browser, &narrow)?;
    screenshot_if_requested(&browser, "showcase-mobile-320")?;
    tap_visible(&browser, r#"[data-fission-semantics="showcase-back"] a"#)?;
    verify_mobile_list(&browser)?;
    Ok(())
}
