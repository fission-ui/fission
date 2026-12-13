use counter::CounterApp;
use fission_test::{TestDriver, TestHarness};

#[test]
fn the_only_action_increments_and_resizing_keeps_the_count() -> anyhow::Result<()> {
    let mut app = TestDriver::new(TestHarness::new(()).with_root_widget(CounterApp::new()));
    for (count, width) in [920.0, 390.0, 920.0].into_iter().enumerate() {
        app.set_viewport(width, 640.0);
        app.pump()?;
        assert!(app.find_text(&count.to_string()).is_some());
        let button = app
            .find_semantics_identifier("counter.increment")
            .expect("increment button");
        let center = button.bounds.x() + button.bounds.width() / 2.0;
        assert!(
            (center - width / 2.0).abs() <= 2.0,
            "button at {:?}",
            button.bounds
        );
        app.tap_text("Increment")?;
        assert!(app.find_text(&(count + 1).to_string()).is_some());
    }
    Ok(())
}

#[test]
fn the_readme_shows_the_counter_we_build() {
    // When the two files are shown together the launcher doesn't need its
    // crate prefixes. Everything else should match the compiled application.
    let component = include_str!("../src/lib.rs").trim();
    let launcher = include_str!("../src/main.rs")
        .replace("fission::prelude::", "")
        .replace("counter::", "");
    let snippet = format!("```rust\n{component}\n\n{}\n```", launcher.trim());
    assert!(include_str!("../../../README.md").contains(&snippet));
}
