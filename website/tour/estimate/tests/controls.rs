use estimate::app::{Calculator, Quote};
use fission_test::{TestDriver, TestHarness};

fn calculator(language: &str) -> anyhow::Result<TestDriver<Quote>> {
    let mut harness = TestHarness::new(Quote::default()).with_root_widget(Calculator);
    harness.env = estimate::labels::environment(language);
    let mut app = TestDriver::new(harness);
    app.pump()?;
    Ok(app)
}

#[test]
fn a_page_costs_forty_five_pounds() -> anyhow::Result<()> {
    let mut app = calculator("en-GB")?;
    app.tap_text("Add page")?;
    app.assert_text_visible("£1,065");
    app.assert_text_visible("Screens at £80 each: 3");
    app.tap_text("Remove page")?;
    app.assert_text_visible("£1,020");
    Ok(())
}

#[test]
fn reset_restores_the_original_quote() -> anyhow::Result<()> {
    let mut app = calculator("en-GB")?;
    app.tap_text("Add screen")?;
    app.tap_text("Remove page")?;
    app.assert_text_visible("£1,055");
    app.tap_text("Reset")?;
    app.assert_text_visible("£1,020");
    Ok(())
}

#[test]
fn the_same_edit_works_in_spanish_on_a_phone_width() -> anyhow::Result<()> {
    let mut app = calculator("es-ES")?;
    app.set_viewport(360.0, 740.0);
    app.pump()?;
    app.tap_text("Añadir pantalla")?;
    app.assert_text_visible("£1,100");
    app.tap_text("Quitar pantalla")?;
    app.assert_text_visible("£1,020");
    Ok(())
}
