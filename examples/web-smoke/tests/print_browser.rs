use anyhow::{Context, Result};
use fission_test_driver::{BrowserTestOptions, LiveTestClient, SelectorQuery};
use serde_json::Value;

fn browser_url() -> Option<String> {
    std::env::var("FISSION_WEB_SMOKE_URL").ok()
}

#[test]
fn print_pdf_waits_for_the_blob_frame_and_invokes_the_popup_print_surface() -> Result<()> {
    let Some(url) = browser_url() else {
        eprintln!("set FISSION_WEB_SMOKE_URL to run the browser print capability test");
        return Ok(());
    };
    let client = LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())?;
    client.assert_text_visible("Print sample PDF")?;

    // Keep popup creation real so Chromium applies its activation policy. Only
    // replace the final native dialog, which cannot be dismissed by CI.
    client.browser_evaluate_json(
        r#"(() => {
            globalThis.__fissionPrintEvents = [];
            const nativeOpen = globalThis.open;
            globalThis.open = function(...args) {
                const activated = navigator.userActivation?.isActive ?? false;
                const popup = nativeOpen.apply(this, args);
                globalThis.__fissionPrintEvents.push({
                    event: "popup-open",
                    activated,
                    created: Boolean(popup),
                });
                if (!popup) return popup;

                popup.print = () => {
                    globalThis.__fissionPrintEvents.push({ event: "popup-print" });
                };

                const document = popup.document;
                const nativeCreateElement = document.createElement.bind(document);
                document.createElement = function(tag, ...rest) {
                    const element = nativeCreateElement(tag, ...rest);
                    if (String(tag).toLowerCase() === "iframe") {
                        element.addEventListener("load", () => {
                            globalThis.__fissionPrintEvents.push({
                                event: "pdf-frame-load",
                                blobUrl: element.src.startsWith("blob:"),
                            });
                        }, { once: true });
                    }
                    return element;
                };
                return popup;
            };
            return true;
        })()"#,
    )?;

    client.touch_selector(SelectorQuery::semantic_identifier("web-smoke.print-pdf"))?;
    client.wait_for_text("Print presented", 20_000)?;

    let trace = client.browser_evaluate_json("globalThis.__fissionPrintEvents")?;
    let events = trace.as_array().context("print trace is not an array")?;
    let popup_open = events
        .iter()
        .find(|event| event["event"] == "popup-open")
        .context("print capability did not create its popup")?;
    assert_eq!(popup_open["activated"], Value::Bool(true));
    assert_eq!(popup_open["created"], Value::Bool(true));
    let frame_load = events
        .iter()
        .position(|event| {
            event["event"] == "pdf-frame-load" && event["blobUrl"] == Value::Bool(true)
        })
        .context("the PDF blob iframe did not finish loading")?;
    let popup_print = events
        .iter()
        .position(|event| event["event"] == "popup-print")
        .context("the browser print surface was not invoked")?;
    assert!(
        frame_load < popup_print,
        "the browser print surface was invoked before the PDF frame loaded: {trace}"
    );
    Ok(())
}
