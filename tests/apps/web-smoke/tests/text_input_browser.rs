use anyhow::{Context, Result};
use fission::core::event::MOD_SHIFT;
use fission_test_driver::{BrowserTestOptions, LiveTestClient, SelectorQuery};
use serde_json::Value;

fn changed_pixels_in_bounds(
    before: &[u8],
    after: &[u8],
    bounds: fission_test_driver::Bounds,
) -> usize {
    let before = image::load_from_memory(before)
        .expect("decode baseline PNG")
        .to_rgba8();
    let after = image::load_from_memory(after)
        .expect("decode edited PNG")
        .to_rgba8();
    assert_eq!(before.dimensions(), after.dimensions());
    let left = bounds.x.max(0.0).floor() as u32;
    let top = bounds.y.max(0.0).floor() as u32;
    let right = (bounds.x + bounds.width)
        .ceil()
        .max(0.0)
        .min(before.width() as f32) as u32;
    let bottom = (bounds.y + bounds.height)
        .ceil()
        .max(0.0)
        .min(before.height() as f32) as u32;

    (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| before.get_pixel(x, y) != after.get_pixel(x, y))
        .count()
}

fn non_background_pixels_in_bounds(
    png: &[u8],
    bounds: fission_test_driver::Bounds,
) -> Result<usize> {
    let image = image::load_from_memory(png)?.to_rgba8();
    let left = bounds.x.max(0.0).floor() as u32;
    let top = bounds.y.max(0.0).floor() as u32;
    let right = (bounds.x + bounds.width)
        .ceil()
        .max(0.0)
        .min(image.width() as f32) as u32;
    let bottom = (bounds.y + bounds.height)
        .ceil()
        .max(0.0)
        .min(image.height() as f32) as u32;
    if left >= right || top >= bottom {
        return Ok(0);
    }

    let background = *image.get_pixel(left, top);
    Ok((top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| image.get_pixel(x, y) != &background)
        .count())
}

fn browser_url() -> Option<String> {
    std::env::var("FISSION_WEB_SMOKE_URL").ok()
}

fn active_control(client: &LiveTestClient) -> Result<Value> {
    client.browser_evaluate_json(
        r#"(() => {
            const element = document.activeElement;
            return {
                tag: element?.tagName ?? null,
                type: element?.getAttribute("type"),
                value: element?.value ?? null,
                selectionStart: element?.selectionStart ?? null,
                selectionEnd: element?.selectionEnd ?? null,
                selectionDirection: element?.selectionDirection ?? null,
                name: element?.getAttribute("name"),
                autocomplete: element?.getAttribute("autocomplete"),
                inputmode: element?.getAttribute("inputmode"),
                ariaLabel: element?.getAttribute("aria-label"),
                ariaRequired: element?.getAttribute("aria-required"),
            };
        })()"#,
    )
}

fn apply_browser_edit(
    client: &LiveTestClient,
    value: &str,
    selection_start: u32,
    selection_end: u32,
    input_type: &str,
    data: Option<&str>,
    cancelable: bool,
    composing: bool,
) -> Result<()> {
    let arguments = serde_json::json!({
        "value": value,
        "selectionStart": selection_start,
        "selectionEnd": selection_end,
        "inputType": input_type,
        "data": data,
        "cancelable": cancelable,
        "composing": composing,
    });
    let expression = format!(
        r#"(() => {{
            const args = {arguments};
            const element = document.activeElement;
            if (!(element instanceof HTMLTextAreaElement || element instanceof HTMLInputElement)) {{
                throw new Error("Fission browser text adapter is not focused");
            }}
            element.dispatchEvent(new InputEvent("beforeinput", {{
                bubbles: true,
                cancelable: args.cancelable,
                inputType: args.inputType,
                data: args.data,
                isComposing: args.composing,
            }}));
            element.value = args.value;
            element.setSelectionRange(args.selectionStart, args.selectionEnd, "none");
            element.dispatchEvent(new InputEvent("input", {{
                bubbles: true,
                cancelable: false,
                inputType: args.inputType,
                data: args.data,
                isComposing: args.composing,
            }}));
            return true;
        }})()"#
    );
    client.browser_evaluate_json(&expression)?;
    client.pump()?;
    Ok(())
}

#[test]
fn canvas_buttons_accept_real_browser_touch_input() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser touch conformance test");
        return Ok(());
    };
    let mut options = BrowserTestOptions::new(url).fission_canvas().mobile(3.0);
    options.viewport_width = 390;
    options.viewport_height = 844;
    let client = LiveTestClient::launch_browser(options)?;

    let increment = SelectorQuery::semantic_identifier("web-smoke.increment");
    for (index, (x, y)) in [
        (0.5, 0.5),
        (0.15, 0.15),
        (0.85, 0.15),
        (0.15, 0.85),
        (0.85, 0.85),
    ]
    .into_iter()
    .enumerate()
    {
        client.touch_selector_at(increment.clone(), x, y)?;
        client.wait_for_text(&format!("Count: {}", index + 1), 5_000)?;
    }

    // The same coordinate path must remain aligned after ScrollIntoView moves
    // a control through the compositor-only scrolling path.
    let scrolled_increment = SelectorQuery::semantic_identifier("web-smoke.increment.scrolled");
    client.touch_selector_at(scrolled_increment.clone(), 0.5, 0.5)?;
    client.wait_for_text("Count: 6", 10_000)?;

    // A full control height above the painted button must not activate it.
    client.touch_selector_at(increment, 0.5, -1.0)?;
    client.pump()?;
    client.scroll_into_view(scrolled_increment.clone())?;
    client.pump()?;
    client.assert_text_visible("Count: 6")?;

    // Resize must preserve the mobile device metrics instead of resetting DPR
    // to 1. Check both real input and captured physical pixels in this session.
    client.simulate_resize(360, 844)?;
    let metrics = client.browser_evaluate_json(
        "({width:innerWidth,height:innerHeight,scale:devicePixelRatio,screenWidth:screen.width})",
    )?;
    assert_eq!(
        metrics,
        serde_json::json!({"width":360,"height":844,"scale":3,"screenWidth":360})
    );
    client.touch_selector_at(
        SelectorQuery::semantic_identifier("web-smoke.increment"),
        0.5,
        0.5,
    )?;
    // The first button's ScrollIntoView can clip the count above it. Observe
    // the state through the second button's visible label, as before resizing.
    client.scroll_into_view(scrolled_increment)?;
    client.wait_for_text("Count: 7", 5_000)?;
    let png = client.capture_screenshot_png()?;
    let image = image::load_from_memory(&png)?.to_rgba8();
    assert_eq!(image.dimensions(), (1080, 2532));
    Ok(())
}

#[test]
fn long_press_on_empty_text_input_opens_mobile_paste_toolbar() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser long-press conformance test");
        return Ok(());
    };
    let mut options = BrowserTestOptions::new(url).fission_canvas().mobile(3.0);
    options.viewport_width = 390;
    options.viewport_height = 844;
    let client = LiveTestClient::launch_browser(options)?;

    client.long_press_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    client.wait_for_text("Paste", 5_000)?;
    Ok(())
}

#[test]
fn physical_key_on_the_ime_bridge_is_applied_once() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser keyboard conformance test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;

    client.focus_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    client.press_key("q", 0)?;
    client.wait_for_text("Primary value: q (edits: 1)", 5_000)?;
    Ok(())
}

#[test]
fn focused_text_input_routes_function_key_shortcuts() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser function-key conformance test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;

    client.focus_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    client.press_key("q", 0)?;
    client.wait_for_text("Primary value: q (edits: 1)", 5_000)?;

    for (key, modifiers, expected) in [
        ("F3", 0, "Insert name (shortcuts: 1)"),
        ("F4", 0, "Cycle reference (shortcuts: 2)"),
        ("F3", MOD_SHIFT, "Function arguments (shortcuts: 3)"),
    ] {
        client.press_key(key, modifiers)?;
        client.wait_for_text(expected, 5_000)?;
    }
    client.assert_text_visible("Primary value: q (edits: 1)")?;
    Ok(())
}

#[test]
fn current_item_dom_control_exposes_state_and_activates_from_the_keyboard() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser current-item test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    let query = SelectorQuery::semantic_identifier("web-smoke.current-section");
    client.wait_for_visible(query.clone(), 10_000)?;

    let semantic = client.resolve_selector(query)?;
    assert!(semantic.focusable);
    assert!(semantic.sequential_focusable);
    assert_eq!(semantic.current_item.as_deref(), Some("location"));
    let initial_dom = client.browser_evaluate_json(
        r#"(() => {
            const element = document.querySelector('[data-fission-semantics="web-smoke.current-section"]');
            return {
                tag: element?.tagName ?? null,
                current: element?.getAttribute('aria-current') ?? null,
                tabIndex: element?.tabIndex ?? null,
                accessibleName: element?.getAttribute('aria-label') ?? null,
            };
        })()"#,
    )?;
    assert_eq!(
        initial_dom,
        serde_json::json!({
            "tag": "BUTTON",
            "current": "location",
            "tabIndex": 0,
            "accessibleName": "Current section (Activations: 0)",
        })
    );

    // Focus the projected browser control, not the canvas runtime's semantic node.
    assert_eq!(
        client.browser_evaluate_json(
            r#"(() => {
                const button = document.querySelector('[data-fission-semantics="web-smoke.current-section"]');
                button?.focus({ preventScroll: true });
                return document.activeElement?.getAttribute('data-fission-semantics') ?? null;
            })()"#,
        )?,
        serde_json::json!("web-smoke.current-section")
    );
    client.press_key("Enter", 0)?;
    client.wait_for_text("Activations: 1", 10_000)?;
    assert_eq!(
        client.browser_evaluate_json(
            r#"document.querySelector('[data-fission-semantics="web-smoke.current-section"]')?.getAttribute('aria-current') ?? null"#,
        )?,
        serde_json::json!("location")
    );
    Ok(())
}

#[test]
fn browser_renderer_paints_cjk_and_emoji_glyph_fallbacks() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser font-fallback test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    let query = SelectorQuery::semantic_identifier("web-smoke.unicode-fallback");
    client.wait_for_visible(query.clone(), 10_000)?;
    client.wait_for_text("文档 🙂", 10_000)?;

    let semantic = client.resolve_selector(query)?;
    let screenshot = client.capture_screenshot_png()?;
    let non_background = non_background_pixels_in_bounds(&screenshot, semantic.logical_bounds)?;

    if let Ok(artifact_dir) = std::env::var("FISSION_WEB_SMOKE_ARTIFACT_DIR") {
        std::fs::create_dir_all(&artifact_dir)?;
        std::fs::write(
            std::path::Path::new(&artifact_dir).join("browser-cjk-emoji-fallback.png"),
            screenshot,
        )?;
    }

    assert!(
        non_background > 20,
        "CJK and emoji text was present in the live text query, but did not paint visible pixels inside its semantic bounds"
    );
    Ok(())
}

#[test]
fn same_size_resize_after_navigation_ignores_stale_frame_baseline() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser viewport navigation test");
        return Ok(());
    };
    let mut options = BrowserTestOptions::new(url).fission_canvas();
    options.timeout_ms = 15_000;
    let client = LiveTestClient::launch_browser(options)?;
    let increment = SelectorQuery::semantic_identifier("web-smoke.increment");
    for _ in 0..24 {
        client.tap_selector(increment.clone())?;
    }
    client.wait_for_text("Count: 24", 5_000)?;

    client
        .simulate_resize(800, 900)
        .context("perform initial resize before reload")?;
    client.browser_evaluate_json("window.location.reload(); true")?;
    client.wait_for_text("Count: 0", 10_000)?;

    // A reload restarts the Web frame counter. Repeating the current size must
    // accept the submitted post-navigation frame instead of requiring it to be
    // newer than a frame number from the previous page.
    client
        .simulate_resize(800, 900)
        .context("perform same-size resize after page reload")?;
    let viewport = client.browser_evaluate_json("({width:innerWidth,height:innerHeight})")?;
    assert_eq!(viewport, serde_json::json!({"width":800,"height":900}));
    let screenshot = client.capture_screenshot_png()?;
    let image = image::load_from_memory(&screenshot)?.to_rgba8();
    assert_eq!(image.dimensions(), (800, 900));
    if let Ok(artifact_dir) = std::env::var("FISSION_WEB_SMOKE_ARTIFACT_DIR") {
        std::fs::create_dir_all(&artifact_dir)?;
        std::fs::write(
            std::path::Path::new(&artifact_dir).join("browser-resize-after-navigation.png"),
            screenshot,
        )?;
    }
    Ok(())
}

#[test]
fn ordinary_browser_scroll_uses_a_compositor_only_frame() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser scroll conformance test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;

    // A scroll must move the same accessible link and both of its wrapped
    // pointer targets. Replacing an anchor drops a press between down and up.
    let anchors = client.browser_evaluate_json(
        r#"(() => {
            const links = [...document.querySelectorAll('a[data-fission-text-range]')];
            window.scrollLinks = links.map(link => [link, link.getBoundingClientRect().top]);
            return links.length;
        })()"#,
    )?;
    assert_eq!(anchors, 3);
    client.wheel_selector(
        SelectorQuery::semantic_identifier("web-smoke.increment"),
        0.0,
        8.0,
    )?;
    let retained = client.browser_evaluate_json(
        r#"window.scrollLinks.every(([link, y]) =>
            link.isConnected && link.getBoundingClientRect().top < y)"#,
    )?;
    assert_eq!(retained, true, "scroll detached or failed to move a link");
    client.wheel_selector(
        SelectorQuery::semantic_identifier("web-smoke.increment"),
        0.0,
        360.0,
    )?;
    let perf =
        client.browser_evaluate_json("globalThis.__FISSION_LAST_FRAME_STAGE_PERF ?? null")?;
    eprintln!("browser scroll frame stages: {perf}");
    assert_eq!(perf["rebuilt"].as_bool(), Some(false), "{perf}");
    assert_eq!(perf["layoutUpdates"].as_u64(), Some(0), "{perf}");
    Ok(())
}

#[test]
fn canvas_text_adapter_reconciles_complete_browser_edits() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser text-input conformance test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;

    client.focus_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    let initial = active_control(&client)?;
    assert_eq!(initial["tag"], "TEXTAREA");
    assert_eq!(initial["name"], "primary");
    assert_eq!(initial["ariaLabel"], "Primary field");
    assert_eq!(initial["ariaRequired"], "true");

    apply_browser_edit(&client, "A🙂B", 3, 3, "insertText", Some("🙂"), true, false)?;
    client.wait_for_text("Primary value: A🙂B (edits: 1)", 5_000)?;
    apply_browser_edit(&client, "A🙂B", 3, 3, "insertText", Some("🙂"), true, false)?;
    client.wait_for_text("Primary value: A🙂B (edits: 1)", 5_000)?;
    let unicode = active_control(&client)?;
    assert_eq!(unicode["value"], "A🙂B");
    assert_eq!(unicode["selectionStart"], 3);
    assert_eq!(unicode["selectionEnd"], 3);

    apply_browser_edit(
        &client,
        "AZB",
        2,
        2,
        "insertReplacementText",
        Some("Z"),
        false,
        false,
    )?;
    client.wait_for_text("Primary value: AZB (edits: 2)", 5_000)?;
    apply_browser_edit(
        &client,
        "AB",
        1,
        1,
        "deleteContentBackward",
        None,
        true,
        false,
    )?;
    client.wait_for_text("Primary value: AB (edits: 3)", 5_000)?;
    apply_browser_edit(
        &client,
        "Autofilled",
        10,
        10,
        "insertReplacementText",
        None,
        false,
        false,
    )?;
    client.wait_for_text("Primary value: Autofilled (edits: 4)", 5_000)?;

    client.focus_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.secondary",
    ))?;
    apply_browser_edit(
        &client,
        "second",
        6,
        6,
        "insertText",
        Some("second"),
        true,
        false,
    )?;
    client.wait_for_text("Secondary value: second (edits: 1)", 5_000)?;
    client.wait_for_text("Primary value: Autofilled (edits: 4)", 5_000)?;

    client.focus_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    let restored = active_control(&client)?;
    assert_eq!(restored["value"], "Autofilled");
    assert_eq!(restored["selectionStart"], 10);
    assert_eq!(restored["selectionEnd"], 10);

    client.browser_evaluate_json(
        r#"(() => {
            const element = document.activeElement;
            element.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true, data: "" }));
            element.dispatchEvent(new CompositionEvent("compositionupdate", { bubbles: true, data: "世" }));
            return true;
        })()"#,
    )?;
    apply_browser_edit(
        &client,
        "Autofilled世界",
        12,
        12,
        "insertCompositionText",
        Some("世界"),
        false,
        true,
    )?;
    client.browser_evaluate_json(
        r#"(() => {
            document.activeElement.dispatchEvent(
                new CompositionEvent("compositionend", { bubbles: true, data: "世界" })
            );
            return true;
        })()"#,
    )?;
    apply_browser_edit(
        &client,
        "Autofilled世界",
        12,
        12,
        "insertFromComposition",
        Some("世界"),
        false,
        false,
    )?;
    client.wait_for_text("Primary value: Autofilled世界 (edits: 5)", 5_000)?;

    // CDP keyboard events are delivered through the browser's native event
    // path, so this covers Fission's selectively enabled clipboard defaults
    // rather than the deterministic test bridge's synthetic clipboard path.
    client.press_key("a", 4)?;
    let copied_selection = active_control(&client)?;
    assert_eq!(copied_selection["selectionStart"], 0);
    assert_eq!(copied_selection["selectionEnd"], 12);
    client.press_key("c", 4)?;
    client.focus_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.secondary",
    ))?;
    client.press_key("a", 4)?;
    client.press_key("v", 4)?;
    let pasted = active_control(&client)?;
    assert_eq!(pasted["value"], "Autofilled世界");
    assert_eq!(pasted["selectionStart"], 12);
    assert_eq!(pasted["selectionEnd"], 12);
    client.wait_for_text("Secondary value: Autofilled世界 (edits: 2)", 5_000)?;
    client.right_click_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.secondary",
    ))?;
    client.wait_for_text("Copy", 5_000)?;
    client.press_key("Escape", 0)?;

    client.focus_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.password",
    ))?;
    let password = active_control(&client)?;
    assert_eq!(password["tag"], "INPUT");
    assert_eq!(password["type"], "password");
    assert_eq!(password["autocomplete"], "current-password");
    assert_eq!(password["ariaLabel"], "Password field");
    apply_browser_edit(
        &client,
        "s3cret",
        6,
        6,
        "insertText",
        Some("s3cret"),
        true,
        false,
    )
    .context("password adapter edit")?;
    let inactive_value =
        client.browser_evaluate_json(r#"document.querySelector('textarea')?.value ?? null"#)?;
    assert_eq!(
        inactive_value, "",
        "secure text leaked into the inactive textarea adapter"
    );

    let semantic = client.resolve_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.password",
    ))?;
    assert!(semantic.masked);
    assert!(semantic.value_present);
    assert_eq!(semantic.value, None, "semantic tree leaked obscured text");

    let verification = SelectorQuery::semantic_identifier("web-smoke.text.verification");
    client.focus_selector(verification.clone())?;
    let baseline = client.capture_screenshot_png()?;
    apply_browser_edit(
        &client,
        "123456",
        6,
        6,
        "insertText",
        Some("123456"),
        true,
        false,
    )?;
    client.wait_for_text("Verification value: 123456", 5_000)?;
    let edited = client.capture_screenshot_png()?;
    let bounds = client.resolve_selector(verification)?.logical_bounds;
    assert!(
        changed_pixels_in_bounds(&baseline, &edited, bounds) > 100,
        "the styled TextInput accepted its value but did not paint visible glyphs"
    );
    Ok(())
}

#[test]
fn browser_text_structure_uses_one_ordered_browse_tree() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser text-structure test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    let initial = client.browser_evaluate_json(
        r#"(() => {
            const root = document.querySelector('div[data-fission-text-owner]');
            if (!root) return { found: false };
            const paragraph = root.querySelector('[role="paragraph"]');
            const heading = root.querySelector('[role="heading"]');
            const list = root.querySelector('[role="list"]');
            const item = root.querySelector('[role="listitem"]');
            const link = root.querySelector('a[href]:not([aria-hidden="true"])');
            const hitAnchors = [...root.querySelectorAll('a[data-fission-text-hit-fragment]')];
            const hitRects = hitAnchors
                .map((element) => element.getBoundingClientRect())
                .sort((left, right) => left.top - right.top);
            const wrappedGapClear = hitRects.length === 2
                && hitRects[0].bottom < hitRects[1].top
                && hitRects[0].right > hitRects[1].right
                && !document.elementFromPoint(
                    (hitRects[0].right + hitRects[1].left) / 2,
                    (hitRects[0].bottom + hitRects[1].top) / 2,
                )?.closest('[data-fission-text-hit-fragment]');
            const localOrigin = hitRects.length === 2
                && Math.abs(hitRects[1].left - root.getBoundingClientRect().left) < 3;
            const range = (element) => {
                const value = element?.getAttribute('data-fission-text-range');
                if (!value) return null;
                const [start, end] = value.split(':').map(Number);
                return Number.isInteger(start) && Number.isInteger(end) ? { start, end } : null;
            };
            const contained = (parent, child) => {
                const outer = range(parent);
                const inner = range(child);
                return !!outer && !!inner && outer.start <= inner.start && inner.end <= outer.end;
            };
            const bounds = [root, paragraph, heading, list, item, link]
                .filter(Boolean)
                .map((element) => element.getBoundingClientRect());
            return {
                found: true,
                owner: root.getAttribute('data-fission-text-owner'),
                text: root.textContent,
                ariaLabels: root.querySelectorAll('[aria-label]').length,
                exposedLinks: root.querySelectorAll('a[href]:not([aria-hidden="true"])').length,
                hitFragments: hitAnchors.length,
                hitAnchorsHidden: hitAnchors.every((anchor) =>
                    anchor.getAttribute('aria-hidden') === 'true' && anchor.tabIndex === -1),
                linkText: link?.textContent ?? null,
                localOrigin,
                wrappedGapClear,
                roles: {
                    paragraph: paragraph?.getAttribute('role') ?? null,
                    heading: heading?.getAttribute('role') ?? null,
                    headingLevel: heading?.getAttribute('aria-level') ?? null,
                    list: list?.getAttribute('role') ?? null,
                    item: item?.getAttribute('role') ?? null,
                    link: link?.tagName ?? null,
                },
                nested: heading?.parentElement === paragraph
                    && list?.parentElement === paragraph
                    && item?.parentElement === list
                    && link?.parentElement === item
                    && contained(paragraph, heading)
                    && contained(paragraph, list)
                    && contained(list, item)
                    && contained(item, link),
                href: link?.getAttribute('href') ?? null,
                boundsValid: bounds.length === 6 && bounds.every((rect) => rect.width > 0 && rect.height > 0)
                    && hitRects.every((rect) => rect.width > 0 && rect.height > 0),
                visibleWhileInactive: root.getAttribute('aria-hidden') !== 'true',
            };
        })()"#,
    )?;
    assert_eq!(initial["found"], true);
    assert_eq!(initial["text"], "Title 🙂 item li\nnk");
    assert_eq!(initial["ariaLabels"], 0);
    assert_eq!(initial["exposedLinks"], 1);
    assert_eq!(initial["hitFragments"], 2);
    assert_eq!(initial["hitAnchorsHidden"], true);
    assert_eq!(initial["linkText"], "li\nnk");
    assert_eq!(initial["localOrigin"], true);
    assert_eq!(initial["wrappedGapClear"], true);
    assert_eq!(initial["roles"]["paragraph"], "paragraph");
    assert_eq!(initial["roles"]["heading"], "heading");
    assert_eq!(initial["roles"]["headingLevel"], "2");
    assert_eq!(initial["roles"]["list"], "list");
    assert_eq!(initial["roles"]["item"], "listitem");
    assert_eq!(initial["roles"]["link"], "A");
    assert_eq!(initial["href"], "https://example.com/section");
    assert_eq!(initial["nested"], true);
    assert_eq!(initial["boundsValid"], true);
    assert_eq!(initial["visibleWhileInactive"], true);

    client.focus_selector(SelectorQuery::semantic_identifier(
        "web-smoke.text.structured",
    ))?;
    let editing = client.browser_evaluate_json(
        r#"(() => {
            const root = document.querySelector('div[data-fission-text-owner]');
            const editor = document.activeElement;
            return {
                tag: editor?.tagName ?? null,
                ariaLabel: editor?.getAttribute('aria-label') ?? null,
                value: editor?.value ?? null,
                editorOwner: editor?.getAttribute('data-fission-text-owner') ?? null,
                treeOwner: root?.getAttribute('data-fission-text-owner') ?? null,
                treeHidden: root?.getAttribute('aria-hidden') === 'true',
                treeInert: root?.hasAttribute('inert') ?? false,
            };
        })()"#,
    )?;
    assert_eq!(editing["tag"], "TEXTAREA");
    assert_eq!(editing["ariaLabel"], "Structured draft");
    assert_eq!(editing["value"], "Title 🙂 item li\nnk");
    assert_eq!(editing["editorOwner"], initial["owner"]);
    assert_eq!(editing["treeOwner"], initial["owner"]);
    assert_eq!(editing["treeHidden"], true);
    assert_eq!(editing["treeInert"], true);

    client.focus_selector(SelectorQuery::semantic_identifier("web-smoke.text.primary"))?;
    let browsing = client.browser_evaluate_json(
        r#"(() => {
            const root = document.querySelector('div[data-fission-text-owner]');
            const editor = document.activeElement;
            return {
                editorOwner: editor?.getAttribute('data-fission-text-owner') ?? null,
                treeHidden: root?.getAttribute('aria-hidden') === 'true',
                treeInert: root?.hasAttribute('inert') ?? false,
            };
        })()"#,
    )?;
    assert_eq!(browsing["editorOwner"], Value::Null);
    assert_eq!(browsing["treeHidden"], false);
    assert_eq!(browsing["treeInert"], false);
    Ok(())
}
