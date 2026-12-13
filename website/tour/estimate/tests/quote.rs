use estimate::app::{Calculator, Quote};
use fission_test::{TestDriver, TestHarness};

#[test]
fn adding_a_screen_costs_eighty_pounds() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(Quote::default()).with_root_widget(Calculator);
    harness.env = estimate::labels::environment("en-GB");
    let mut app = TestDriver::new(harness);

    app.pump()?;
    app.assert_text_visible("£1,020");

    app.tap_text("Add screen")?;
    app.assert_text_visible("Pages at £45 each: 4");
    app.assert_text_visible("Screens at £80 each: 4");
    app.assert_text_visible("£1,100");
    Ok(())
}
