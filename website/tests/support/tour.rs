//! Drive the rendered site with real pointer events. Directly invoking the JS
//! handlers would miss a clipped panel, misplaced sticky layer or covered button.
use anyhow::{ensure, Context, Result};
use fission_test_driver::{BrowserTestOptions, LiveTestClient};
use std::time::{Duration, Instant};

fn launch(path: &str, width: u32, height: u32) -> Result<LiveTestClient> {
    let base = std::env::var("FISSION_WEBSITE_QA_URL").context("set FISSION_WEBSITE_QA_URL")?;
    let mut options =
        BrowserTestOptions::new(format!("{}{path}", base.trim_end_matches('/'))).website();
    options.viewport_width = width;
    options.viewport_height = height;
    LiveTestClient::launch_browser(options)
}

fn expect(browser: &LiveTestClient, expression: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while browser.browser_evaluate_json(expression)? != true {
        ensure!(Instant::now() < deadline, "expected {expression}");
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn tap(browser: &LiveTestClient, selector: &str) -> Result<()> {
    // Let the sticky scene settle before taking coordinates. The controller
    // delivers physical input, not a synchronous DOM click.
    expect(
        browser,
        &format!(
            r#"(() => {{
            const node = document.querySelector({selector:?});
            if (!node || node.disabled || !node.getClientRects().length) return false;
            if (document.getAnimations().some(a => a.animationName === 'appear' && a.playState === 'running')) return false;
            const r = node.getBoundingClientRect();
            if (r.top < 0 || r.bottom > innerHeight) {{
                node.scrollIntoView({{block: 'center', behavior: 'instant'}});
                return false;
            }}
            return true;
        }})()"#
        ),
    )?;
    let point = browser.browser_evaluate_json(&format!(
        r#"(() => {{
            const node = document.querySelector({selector:?});
            if (!node || node.disabled) return null;
            const r = node.getBoundingClientRect();
            const x = r.x + r.width / 2, y = r.y + r.height / 2;
            if (!r.width || !r.height || !node.contains(document.elementFromPoint(x, y))) return null;
            return [x,y];
        }})()"#
    ))?;
    let [x, y]: [f32; 2] =
        serde_json::from_value(point).with_context(|| format!("missing or covered: {selector}"))?;
    browser.tap(x, y)
}

fn screenshot(browser: &LiveTestClient, name: &str, width: u32) -> Result<()> {
    if let Some(dir) = std::env::var_os("FISSION_WEBSITE_QA_OUTPUT") {
        std::fs::create_dir_all(&dir)?;
        let path = std::path::PathBuf::from(dir).join(format!("{name}-{width}.png"));
        browser.screenshot(path.to_str().context("non UTF-8 screenshot path")?)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEBSITE_QA_URL and Chromium"]
fn localized_homepage_keeps_the_tour_navigation_in_view() -> Result<()> {
    for path in ["/", "/es/"] {
        let browser = launch(path, 1366, 768)?;
        expect(&browser, "document.fonts.status === 'loaded' && document.querySelector('#reset')?.disabled === true")?;
        for (width, height) in [(1366, 768), (1050, 740), (390, 844), (320, 720)] {
            browser.simulate_resize(width, height)?;
            expect(
                &browser,
                r#"(() => {
                    const nav = document.querySelector('.fission-site-tour-routebar').getBoundingClientRect();
                    const links = document.querySelector('.fission-site-tour-under').getBoundingClientRect();
                    const title = document.querySelector('h1').getBoundingClientRect();
                    return document.documentElement.scrollWidth <= innerWidth &&
                        nav.height > 0 && nav.top >= 0 && nav.bottom <= innerHeight + 1 &&
                        (innerWidth > 920 ? links.bottom <= nav.top : nav.bottom <= title.top);
                })()"#,
            )
            .with_context(|| format!("homepage tour at {path} {width}x{height}"))?;
            expect(
                &browser,
                r#"(() => {
                    const footer = document.querySelector('footer[data-fission-semantics="site-footer"]');
                    return document.querySelectorAll('footer').length === 1 && footer &&
                        ['product', 'start', 'tutorials', 'reference', 'community'].every(group => {
                            const link = footer.querySelector('[data-fission-semantics="site-footer-' + group + '"] a');
                            if (!link) return false;
                            const rect = link.getBoundingClientRect();
                            return rect.height > 0 && rect.left >= 0 && rect.right <= innerWidth + 1;
                        });
                })()"#,
            )
            .with_context(|| format!("homepage footer at {path} {width}x{height}"))?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEBSITE_QA_URL and Chromium"]
fn calculator_tour_is_usable_on_desktop_and_mobile() -> Result<()> {
    for (width, height) in [(1440, 900), (390, 844)] {
        let browser = launch("/", width, height)?;
        let b = &browser;
        expect(b, "document.fonts.status === 'loaded' && document.querySelector('#reset')?.disabled === true")?;
        expect(b, "document.documentElement.scrollWidth <= innerWidth && document.querySelectorAll('h1').length === 1")?;
        expect(
            b,
            "document.querySelector('#total').textContent === '£1,020'",
        )?;
        screenshot(b, "calculator", width)?;
        tap(b, "[data-count=screens][data-delta='1']")?;
        expect(b, "document.querySelector('#total').textContent === '£1,100' && document.querySelector('#screens').textContent === '4'")?;
        tap(b, "[data-count=pages][data-delta='-1']")?;
        expect(
            b,
            "document.querySelector('#total').textContent === '£1,055'",
        )?;
        tap(b, ".fission-site-tour-routebar [data-go='1']")?;
        expect(
            b,
            "document.querySelector('#buildHeading').textContent === 'Start with a working window'",
        )?;
        tap(b, "#increment")?;
        expect(
            b,
            "document.querySelector('#countLabel').value === 'Count: 1'",
        )?;
        tap(b, "#lessonCode")?;
        expect(b, "document.querySelector('#guide').open && document.querySelector('#lesson').textContent.includes('fission init estimate')")?;
        tap(b, ".dismiss")?;
        tap(b, "[data-build='3']")?;
        tap(b, "[data-edit=pages][data-delta='1']")?;
        expect(
            b,
            "document.querySelector('.buildTotal').value === '£1,065'",
        )?;
        tap(b, ".fission-site-tour-routebar [data-go='2']")?;
        tap(b, "[data-rule=page]")?;
        tap(b, "#tryTest")?;
        expect(
            b,
            "document.querySelector('#observed').classList.contains('fail')",
        )?;
        tap(b, "[data-rule=screen]")?;
        tap(b, "#tryTest")?;
        expect(
            b,
            "document.querySelector('#observed').classList.contains('pass')",
        )?;
        tap(b, ".fission-site-tour-routebar [data-go='3']")?;
        expect(
            b,
            "document.querySelectorAll('#targetGrid button').length === 9",
        )?;
        tap(b, "[data-id=ios]")?;
        tap(b, "[data-cmd=package]")?;
        expect(
            b,
            "document.querySelector('#cmd').textContent.includes('--target ios --format ipa')",
        )?;
        tap(b, ".fission-site-tour-routebar [data-go='4']")?;
        expect(b, "document.querySelector('#targetPick').value === 'ios' && document.querySelector('#destination').textContent === 'TestFlight'")?;
        expect(b, "document.documentElement.scrollWidth <= innerWidth")?;
        screenshot(b, "distribution", width)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEBSITE_QA_URL and Chromium"]
fn wrap_article_is_readable_at_desktop_and_mobile_widths() -> Result<()> {
    let browser = launch("/blog/rust-gui-wrap-2026/", 1440, 900)?;
    for (width, height) in [(1440, 900), (390, 844), (320, 720)] {
        browser.simulate_resize(width, height)?;
        expect(&browser, "document.fonts.status === 'loaded' && document.documentElement.scrollWidth <= innerWidth")?;
        expect(&browser, "document.querySelectorAll('h1').length === 1 && document.querySelectorAll('#story h2').length === 6")?;
        expect(
            &browser,
            r#"document.body.innerText.includes('田中') && document.querySelectorAll('figure [data-fission-semantics="wrap-meter"]').length === 4"#,
        )?;
        expect(&browser, "document.querySelector('footer a').pathname === '/' && !document.querySelector('#guide')")?;
        screenshot(&browser, "wrap", width)?;
    }
    Ok(())
}
