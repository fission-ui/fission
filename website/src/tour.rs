//! Assets for the interactive homepage and the year in review. These are
//! intentionally route-specific: reference pages don't ship a calculator.
use crate::navigation;
use anyhow::{ensure, Context, Result};
use fission::site::{FissionSite, SitePageElement};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const GUIDE: &str = include_str!("../tour/guide.html");
const PREVIEWS: &str = include_str!("../tour/previews.html");

pub(crate) fn attach(mut site: FissionSite) -> Result<FissionSite> {
    for (path, spanish) in [(navigation::HOME, false), ("/es/", true)] {
        let base = relative_root(path);
        let head = format!(
            r#"<link rel="stylesheet" href="{base}tour/fonts.css">
<link rel="stylesheet" href="{base}tour/home.css">
<script type="module" src="{base}tour/home.js"></script>"#
        );
        let controls = tour_controls(spanish)?;
        site = site
            .page_element(SitePageElement::head(head).only_route(path))
            .page_element(SitePageElement::body_end(controls).only_route(path));
    }
    let base = relative_root(navigation::WRAP_2026);
    let links = format!(
        r#"<link rel="stylesheet" href="{base}tour/fonts.css">
<link rel="stylesheet" href="{base}tour/wrap.css">"#
    );
    Ok(site.page_element(SitePageElement::head(links).only_route(navigation::WRAP_2026)))
}

fn relative_root(route: &str) -> String {
    "../".repeat(route.split('/').filter(|part| !part.is_empty()).count())
}

// Commands, identities, formats and source files are the same in both locales.
fn targets(spanish: bool) -> Result<Vec<Value>> {
    let mut targets: Vec<Value> =
        serde_json::from_str(include_str!("../i18n/tour-targets.en-GB.json"))?;
    if spanish {
        let mut translations: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(include_str!("../i18n/tour-targets.es-ES.json"))?;
        for target in &mut targets {
            let id = target["id"]
                .as_str()
                .context("missing target id")?
                .to_owned();
            let translated = translations
                .remove(&id)
                .with_context(|| format!("no Spanish labels for {id}"))?;
            for (field, text) in translated {
                ensure!(
                    !matches!(
                        field.as_str(),
                        "id" | "format" | "run" | "track" | "provider" | "url" | "detail" | "guide"
                    ),
                    "the {field} for {id} is not translatable"
                );
                ensure!(target[&field].is_string(), "unknown target field {field}");
                target[field] = Value::String(text);
            }
        }
        ensure!(translations.is_empty(), "unmatched target translation");
    }
    Ok(targets)
}

// Only localised plain text is interpolated into the two browser-control
// templates. Guide prose and Rust files travel as JSON, never as script.
fn controls_html(template: &str, ui: &Value) -> Result<String> {
    let mut html = String::new();
    let mut remaining = template;
    while let Some((before, tail)) = remaining.split_once("{{") {
        let (key, after) = tail.split_once("}}").context("unclosed tour label")?;
        let label = ui[key]
            .as_str()
            .with_context(|| format!("missing tour label: {key}"))?;
        html.push_str(before);
        html.push_str(
            &label
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;"),
        );
        remaining = after;
    }
    html.push_str(remaining);
    Ok(html)
}

fn tour_controls(spanish: bool) -> Result<String> {
    let data = tour_data(spanish)?;
    let previews = controls_html(PREVIEWS, &data["ui"])?;
    let guide = controls_html(GUIDE, &data["ui"])?;
    // A Rust string or example could contain a closing script tag.
    let json = data.to_string().replace('<', "\\u003c");
    Ok(format!(
        r#"{previews}
{guide}
<script type="application/json" id="tour-data">{json}</script>"#
    ))
}

// The guide's file viewer, Copy buttons and downloads use the same sources.
fn tour_data(spanish: bool) -> Result<Value> {
    let app = include_str!("../tour/estimate/src/app.rs");
    let (model, _) = app
        .split_once("fission_component!")
        .context("the estimate model must precede its calculator component")?;
    let localized = |english: &str, translated: &str| {
        serde_json::from_str::<Value>(if spanish { translated } else { english })
    };
    Ok(json!({
        "ui": localized(include_str!("../i18n/tour-ui.en-GB.json"), include_str!("../i18n/tour-ui.es-ES.json"))?,
        "lessons": localized(include_str!("../i18n/tour-lessons.en-GB.json"), include_str!("../i18n/tour-lessons.es-ES.json"))?,
        "chapters": localized(include_str!("../i18n/tour-chapters.en-GB.json"), include_str!("../i18n/tour-chapters.es-ES.json"))?,
        "instructions": localized(include_str!("../i18n/tour-platform-guides.en-GB.json"), include_str!("../i18n/tour-platform-guides.es-ES.json"))?,
        "platforms": targets(spanish)?,
        "project": {
            "Cargo.toml": include_str!("../tour/estimate/Cargo.toml.in"),
            "fission.toml": include_str!("../tour/estimate/fission.toml.in"),
            "src/main.rs": include_str!("../tour/estimate/src/main.rs"),
            "src/app.rs": app,
            "src/labels.rs": include_str!("../tour/estimate/src/labels.rs"),
            "src/lib.rs": include_str!("../tour/estimate/src/lib.rs"),
            "tests/quote.rs": include_str!("../tour/estimate/tests/quote.rs"),
            "tests/controls.rs": include_str!("../tour/estimate/tests/controls.rs"),
            "tests/window.rs": include_str!("../tour/estimate/tests/window.rs"),
            "README.md": include_str!("../tour/estimate/README.md")
        },
        "stages": {
            "counter": include_str!("../tour/lessons/counter.rs"),
            "price": include_str!("../tour/lessons/price.rs"),
            "button": include_str!("../tour/lessons/button.rs")
        },
        "variants": {
            "model": model,
            "labels": include_str!("../tour/targets/labels.rs"),
            "server": include_str!("../tour/targets/server.rs"),
            "site": include_str!("../tour/targets/site.rs"),
            "terminal": include_str!("../tour/targets/terminal.rs")
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn both_locales_ship_the_same_runnable_calculator_and_all_nine_targets() -> Result<()> {
        let english = tour_data(false)?;
        let spanish = tour_data(true)?;
        for field in ["project", "stages", "variants"] {
            assert_eq!(english[field], spanish[field]);
        }
        let expected = [
            ("android", "aab"),
            ("ios", "ipa"),
            ("macos", "pkg"),
            ("windows", "msix"),
            ("linux", "run"),
            ("web", "static"),
            ("terminal", "run"),
            ("static-site", "static"),
            ("ssr", "docker-image"),
        ];
        for messages in [&english, &spanish] {
            let platforms = messages["platforms"].as_array().unwrap();
            assert_eq!(platforms.len(), expected.len());
            for (id, format) in expected {
                let target = platforms.iter().find(|p| p["id"] == id).unwrap();
                assert_eq!(target["format"], format);
                assert!(!target["run"].as_str().unwrap().trim().is_empty());
                assert!(!target["prepare"].as_str().unwrap().trim().is_empty());
            }
            let files = messages["project"].as_object().unwrap();
            let model = messages["variants"]["model"].as_str().unwrap();
            assert!(model.contains("struct Quote"));
            assert!(files["src/app.rs"].as_str().unwrap().starts_with(model));
            let notes = messages["ui"]["notes"].as_object().unwrap();
            assert_eq!(
                files.keys().collect::<BTreeSet<_>>(),
                notes.keys().collect()
            );
            assert!(files.contains_key("tests/window.rs"));
            assert!(files.contains_key("tests/quote.rs"));
            assert_eq!(messages["lessons"].as_array().unwrap().len(), 4);
        }
        Ok(())
    }

    #[test]
    fn both_guides_keep_the_same_code_slots_and_localise_their_controls() -> Result<()> {
        fn placeholders(value: &Value) -> Vec<String> {
            let source = value.to_string();
            let mut keys = source
                .split("{{")
                .skip(1)
                .map(|part| part.split_once("}}").unwrap().0.to_string())
                .collect::<Vec<_>>();
            keys.sort();
            keys
        }
        let english = tour_data(false)?;
        let spanish = tour_data(true)?;
        for section in ["chapters", "instructions", "ui"] {
            let en = english[section].as_object().unwrap();
            let es = spanish[section].as_object().unwrap();
            assert_eq!(en.len(), es.len());
            for (key, value) in en {
                assert_eq!(
                    placeholders(value),
                    placeholders(&es[key]),
                    "{section}.{key}"
                );
            }
        }
        for spanish in [false, true] {
            let html = tour_controls(spanish)?;
            let (templates, script) = html.split_once("<script").unwrap();
            assert!(!templates.contains("{{"));
            assert!(templates.contains(if spanish {
                "Cerrar guía"
            } else {
                "Close guide"
            }));
            assert_eq!(script.matches("</script>").count(), 1);
        }
        Ok(())
    }

    #[test]
    fn template_labels_cannot_insert_markup_and_unknown_keys_fail_the_build() {
        let ui = json!({"quote": "A & B < \"C\""});
        assert_eq!(
            controls_html("{{quote}}", &ui).unwrap(),
            "A &amp; B &lt; &quot;C&quot;"
        );
        assert!(controls_html("{{missing}}", &ui).is_err());
        assert!(controls_html("{{quote", &ui).is_err());
    }
}
