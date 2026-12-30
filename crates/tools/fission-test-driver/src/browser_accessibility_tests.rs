//! Compare the actual Chromium AX tree with the retained tree. Testing the
//! latter alone cannot detect an inaccessible canvas or duplicate IME controls.
use super::*;
use crate::{LiveTestClient, LiveTestTransport};

fn cdp(app: &LiveTestClient, method: &str, params: Value) -> Result<Value> {
    let LiveTestTransport::Browser(controller) = &app.transport else {
        anyhow::bail!("expected a browser session")
    };
    controller.lock().unwrap().client.send(method, params)
}

fn controls(app: &LiveTestClient) -> Result<Vec<(String, String)>> {
    let tree = cdp(app, "Accessibility.getFullAXTree", json!({}))?;
    Ok(tree["nodes"]
        .as_array()
        .context("missing AX nodes")?
        .iter()
        .filter(|node| node["ignored"] == false)
        .filter_map(|node| {
            let role = node["role"]["value"].as_str()?;
            matches!(
                role,
                "button" | "textbox" | "slider" | "link" | "checkbox" | "StaticText" | "dialog"
            )
            .then(|| {
                (
                    role.into(),
                    node["name"]["value"].as_str().unwrap_or("").into(),
                )
            })
        })
        .collect())
}

fn expect_one(tree: &[(String, String)], role: &str, label: &str) {
    assert_eq!(
        tree.iter().filter(|(r, n)| r == role && n == label).count(),
        1,
        "{tree:?}"
    );
}

fn wait_for_focus(app: &LiveTestClient, expected: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        app.pump()?;
        let active = app.browser_evaluate_json(
            "document.activeElement.dataset.fissionSemantics || document.activeElement.name || document.activeElement.id || document.activeElement.tagName",
        )?;
        if active == expected {
            return Ok(());
        }
        if Instant::now() >= deadline {
            anyhow::bail!("expected focus on {expected}, found {active}");
        }
    }
}

fn focus_proxy(app: &LiveTestClient, field: &str) -> Result<()> {
    app.browser_evaluate_json(&format!(
        r#"document.querySelector('[data-fission-semantics="web-smoke.text.{field}"]').focus();true"#
    ))?;
    wait_for_focus(app, field)
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn web_controls_are_accessible_before_interaction() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    for (width, height) in [(1280, 940), (390, 844)] {
        let mut options = BrowserTestOptions::new(&url).fission_canvas();
        options.viewport_width = width;
        options.viewport_height = height;
        if width == 390 {
            options = options.mobile(2.0);
        }
        let app = LiveTestClient::launch_browser(options)?;
        let tree = controls(&app)?;
        expect_one(&tree, "button", "Increment");
        expect_one(&tree, "textbox", "Primary field");
        expect_one(&tree, "textbox", "Secondary field");
        expect_one(&tree, "textbox", "Password field");
        assert!(
            !tree.iter().any(|(r, n)| r == "textbox" && n.is_empty()),
            "{tree:?}"
        );

        app.browser_evaluate_json(r#"(() => {
            window.firstButton=document.querySelector('[data-fission-semantics="web-smoke.increment"]');
            firstButton.click();
            return true;
        })()"#)?;
        app.wait_for_text("Count: 1", 5_000)?;
        assert_eq!(app.browser_evaluate_json(
            r#"firstButton.isConnected && firstButton === document.querySelector('[data-fission-semantics="web-smoke.increment"]')"#
        )?,true);
        focus_proxy(&app, "primary")?;
        expect_one(&controls(&app)?, "textbox", "Primary field");
        cdp(&app, "Input.insertText", json!({"text":"first"}))?;
        app.wait_for_text("Primary value: first (edits: 1)", 5000)?;
        focus_proxy(&app, "password")?;
        assert_eq!(
            app.browser_evaluate_json("document.activeElement.type")?,
            "password"
        );
        expect_one(&controls(&app)?, "textbox", "Password field");
        cdp(
            &app,
            "Input.insertText",
            json!({"text":"test-masked-sample"}),
        )?;
        app.pump()?;
        focus_proxy(&app, "secondary")?;
        assert_eq!(
            app.browser_evaluate_json("document.activeElement.value")?,
            ""
        );
        assert_eq!(
            app.browser_evaluate_json(r#"document.querySelector('[data-fission-controls]').outerHTML.includes("test-masked-sample")"#)?,
            false
        );
        expect_one(&controls(&app)?, "textbox", "Secondary field");
        app.press_key("Tab", 1 /* Shift */)?;
        wait_for_focus(&app, "primary")?;
        app.press_key("Tab", 1)?;
        wait_for_focus(&app, "web-smoke.increment")?;
        app.press_key("Tab", 1)?;
        wait_for_focus(&app, "web-smoke.current-section")?;
        app.press_key("Tab", 0)?;
        wait_for_focus(&app, "web-smoke.increment")?;
        app.press_key("Enter", 0)?;
        app.wait_for_text("Count: 2", 5_000)?;
        app.press_key("Tab", 0)?;
        wait_for_focus(&app, "primary")?;
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn leaving_an_editor_does_not_steal_focus_from_the_embedding_page() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    focus_proxy(&app, "primary")?;
    cdp(&app, "Input.insertText", json!({"text":"canvas draft"}))?;
    app.wait_for_text("Primary value: canvas draft (edits: 1)", 5000)?;
    app.browser_evaluate_json(
        r#"(() => {
            const host = document.createElement('input');
            host.id = 'host-contact';
            host.setAttribute('aria-label', 'Contact');
            document.body.appendChild(host);
            host.focus();
            return true;
        })()"#,
    )?;
    wait_for_focus(&app, "host-contact")?;
    cdp(&app, "Input.insertText", json!({"text":"page draft"}))?;
    app.pump()?;
    assert_eq!(
        app.browser_evaluate_json(
            r#"[document.activeElement.value, document.querySelector('canvas').inert]"#
        )?,
        json!(["page draft", false])
    );
    focus_proxy(&app, "primary")?;
    assert_eq!(
        app.browser_evaluate_json("document.activeElement.value")?,
        "canvas draft"
    );
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn composition_uses_one_native_editor_and_commits_once() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    focus_proxy(&app, "primary")?;
    cdp(&app, "Input.insertText", json!({"text":"Fixline"}))?;
    app.wait_for_text("Primary value: Fixline (edits: 1)", 5000)?;
    let compose = |text: &str| -> Result<()> {
        let end = text.encode_utf16().count();
        cdp(
            &app,
            "Input.imeSetComposition",
            json!({"text":text,"selectionStart":end,"selectionEnd":end}),
        )?;
        app.pump()?;
        Ok(())
    };
    for (edits, committed, expected) in [(2, "販売", "Fixline販売"), (3, "社", "Fixline販売社")]
    {
        compose(committed)?;
        cdp(&app, "Input.insertText", json!({"text":committed}))?;
        app.wait_for_text(&format!("Primary value: {expected} (edits: {edits})"), 5000)?;
        let end = expected.encode_utf16().count();
        let state=app.browser_evaluate_json("(() => {const e=document.activeElement;return [e.value,e.selectionStart,e.selectionEnd]})()")?;
        assert_eq!(state, json!([expected, end, end]));
    }
    compose("取消")?;
    compose("")?;
    app.wait_for_text("Primary value: Fixline販売社 (edits: 3)", 5000)?;
    app.press_key("a", 4)?; // Ctrl+A
    cdp(&app, "Input.insertText", json!({"text":"replacement"}))?;
    app.wait_for_text("Primary value: replacement (edits: 4)", 5000)?;
    Ok(())
}

fn press_at(app: &LiveTestClient, x: f64, y: f64) -> Result<()> {
    // Separate frames for hover, down and up, just as a held pointer would.
    for (event, button, buttons) in [
        ("mouseMoved", "none", 0),
        ("mousePressed", "left", 1),
        ("mouseReleased", "left", 0),
    ] {
        cdp(
            app,
            "Input.dispatchMouseEvent",
            json!({
                "type":event, "x":x, "y":y,"button":button,"buttons":buttons,"clickCount":1
            }),
        )?;
        app.pump()?;
    }
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn first_canvas_press_after_an_editor_scrolls_offscreen() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    let field = crate::SelectorQuery::semantic_identifier("web-smoke.text.primary");
    app.focus_selector(field.clone())?;
    app.fill_text_selector(field, "first")?;
    let button = crate::SelectorQuery::semantic_identifier("web-smoke.increment.scrolled");
    app.scroll_into_view(button.clone())?;
    app.wait_for_visible(button.clone(), 10_000)?;
    let bounds = app
        .resolve_selector(button)?
        .visible_bounds
        .context("button offscreen")?;
    assert_eq!(
        app.browser_evaluate_json("document.activeElement.name ?? null")?,
        "primary"
    );
    press_at(
        &app,
        (bounds.x + bounds.width / 2.0) as f64,
        (bounds.y + bounds.height / 2.0) as f64,
    )?;
    app.wait_for_text("Increment after scrolling (Count: 1)", 5000)?;
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn segmented_control_exposes_one_checked_radio_after_selection() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    app.scroll_into_view(crate::SelectorQuery::label("Read the guide"))?;
    app.pump()?;
    let checked = || -> Result<Vec<(String, Value)>> {
        let tree = cdp(&app, "Accessibility.getFullAXTree", json!({}))?;
        let nodes = tree["nodes"].as_array().context("missing AX nodes")?;
        let mut choices = Vec::new();
        for node in nodes.iter().filter(|n| n["role"]["value"] == "radio") {
            let props = node["properties"]
                .as_array()
                .context("missing radio states")?;
            let state = props
                .iter()
                .find(|p| p["name"] == "checked")
                .context("missing checked")?;
            choices.push((
                node["name"]["value"].as_str().unwrap_or("").to_owned(),
                state["value"]["value"].clone(),
            ));
        }
        Ok(choices)
    };
    assert_eq!(
        checked()?,
        [
            ("Daily".to_string(), json!("true")),
            ("Weekly".to_string(), json!("false"))
        ]
    );
    app.browser_evaluate_json(
        r#"document.querySelector('[role=radio][aria-label=Weekly]').click(); true"#,
    )?;
    app.pump()?;
    app.wait_for_idle(5000, true)?;
    assert_eq!(
        checked()?,
        [
            ("Daily".to_string(), json!("false")),
            ("Weekly".to_string(), json!("true"))
        ]
    );
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn download_keeps_the_same_browser_anchor_and_filename_through_focus() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    app.scroll_into_view(crate::SelectorQuery::label("Download report"))?;
    app.pump()?;
    // Observe the event after Fission's delegated handler. Cancel the actual
    // file transfer only here so the probe can run without a download path.
    let point = app.browser_evaluate_json(
        r#"(() => {
        document.querySelector('canvas').focus();
        const link = document.querySelector('a[data-fission-proxy][download]');
        const bounds = link.getBoundingClientRect();
        window.downloadEvents = [];
        document.addEventListener('click', event => {
            window.downloadEvents.push([event.target === link, link.isConnected,
                event.defaultPrevented, link.download, link.getAttribute('href')]);
            event.preventDefault();
        });
        return {x:bounds.left+bounds.width/2, y:bounds.top+bounds.height/2};
    })()"#,
    )?;
    press_at(
        &app,
        point["x"].as_f64().unwrap(),
        point["y"].as_f64().unwrap(),
    )?;
    assert_eq!(
        app.browser_evaluate_json("window.downloadEvents")?,
        json!([[true, true, false, "Report.txt", "data:text/plain,report"]])
    );
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn scrolling_exposes_ranges_and_preserves_a_pressed_link() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    let query = crate::SelectorQuery::semantic_identifier("web-smoke.slider");
    assert!(!controls(&app)?.iter().any(|(role, _)| role == "slider"));
    // Bring the entire control set, including the caption below the
    // slider, inside the viewport. GetText is intentionally visibility-scoped.
    app.scroll_into_view(crate::SelectorQuery::label("Read the guide"))?;
    app.wait_for_visible(query.clone(), 10_000)?;
    app.pump()?;
    expect_one(&controls(&app)?, "slider", "Smoke test slider");
    app.browser_evaluate_json(
        r#"(() => {
        const slider = document.querySelector('[data-fission-semantics="web-smoke.slider"]');
        slider.value = '73';
        return slider.dispatchEvent(new Event('input',{bubbles:true}));
    })()"#,
    )?;
    app.wait_for_text("Slider value: 73", 10_000)?;
    assert_eq!(app.resolve_selector(query)?.value.as_deref(), Some("73.00"));
    app.pump()?;
    let tree = controls(&app)?;
    expect_one(&tree, "link", "Read the guide");
    expect_one(&tree, "checkbox", "Read only choice");
    assert_eq!(
        app.browser_evaluate_json(
            r#"(() => {
        const box=document.querySelector('[role=checkbox]');
        return [box.getAttribute('aria-disabled'),box.getAttribute('aria-checked'),box.tabIndex];
    })()"#
        )?,
        json!(["true", "true", -1])
    );
    let point=app.browser_evaluate_json(r#"(() => {
        window.savedLink = document.querySelector('a[data-fission-proxy]:not([download])');
        const bounds = savedLink.getBoundingClientRect();
        const x=bounds.left+bounds.width/2, y=bounds.top+bounds.height/2;
        window.linkClickCount = 0;
        savedLink.addEventListener('click', e => { window.linkClickCount++;e.preventDefault(); });
        return {x,y,hit:document.elementFromPoint(x,y)===savedLink,href:savedLink.getAttribute('href')};
    })()"#)?;
    assert_eq!(point["hit"], true, "{point}");
    assert_eq!(point["href"], "/guide");
    press_at(
        &app,
        point["x"].as_f64().unwrap(),
        point["y"].as_f64().unwrap(),
    )?;
    assert_eq!(
        app.browser_evaluate_json("[window.savedLink.isConnected,window.linkClickCount]")?,
        json!([true, 1])
    );
    // The smoke app opts into BrowserDefaults::KEYBOARD, so Tab after the
    // last Fission control must escape the canvas, not wrap to its first.
    app.browser_evaluate_json(
        "(() => {const button = document.createElement('button'); button.id = 'host-action'; document.body.append(button); window.savedLink.focus(); return true;})()",
    )?;
    app.press_key("Tab", 0)?;
    wait_for_focus(&app, "host-action")?;
    Ok(())
}

#[test]
#[ignore = "requires FISSION_WEB_SMOKE_URL and Chromium; exercised by Web CI"]
fn modal_excludes_background_controls_and_keeps_keyboard_traversal_inside() -> Result<()> {
    let url = std::env::var("FISSION_WEB_SMOKE_URL")?;
    let app = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    app.scroll_into_view(crate::SelectorQuery::label("Read the guide"))?;
    app.wait_for_visible(
        crate::SelectorQuery::semantic_identifier("web-smoke.review"),
        10_000,
    )?;
    app.browser_evaluate_json(
        r#"(() => {
        const open = document.querySelector('[data-fission-semantics="web-smoke.review"]');
        open.focus();
        open.click();
        return true;
    })()"#,
    )?;
    app.wait_for_text("Check your selection.", 5_000)?;
    app.pump()?;
    let tree = controls(&app)?;
    expect_one(&tree, "dialog", "Review settings");
    expect_one(&tree, "StaticText", "Check your selection.");
    expect_one(&tree, "button", "Done");
    assert!(
        !tree.iter().any(|(_, name)| name == "Read the guide"),
        "{tree:?}"
    );
    app.browser_evaluate_json(
        r#"(() => {
        document.querySelector('[data-fission-semantics="web-smoke.dialog.done"]').focus();
        return true;
    })()"#,
    )?;
    wait_for_focus(&app, "web-smoke.dialog.done")?;
    app.press_key("Tab", 0)?;
    wait_for_focus(&app, "web-smoke.dialog.close")?;
    app.press_key("Tab", 1)?;
    wait_for_focus(&app, "web-smoke.dialog.done")?;
    app.press_key("Enter", 0)?;
    app.wait_for_visible(
        crate::SelectorQuery::semantic_identifier("web-smoke.review"),
        10_000,
    )?;
    app.pump()?;
    expect_one(&controls(&app)?, "link", "Read the guide");
    Ok(())
}
