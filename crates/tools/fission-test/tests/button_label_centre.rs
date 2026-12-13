//! A button's label sits in the vertical middle of the button.

use anyhow::Result;
use fission_core::ui::{Button, ButtonVariant, Column, Text, Widget};
use fission_core::GlobalState;
use fission_test::{TestDriver, TestHarness};

#[derive(Clone, Debug, Default)]
struct State;

impl GlobalState for State {}

#[derive(Clone)]
struct Root;

impl From<Root> for Widget {
    fn from(_: Root) -> Self {
        Column {
            children: vec![Button {
                variant: ButtonVariant::Outline,
                child: Some(Text::new("Chrome").into()),
                ..Default::default()
            }
            .semantics_identifier("button-centre.button")
            .into()],
            ..Default::default()
        }
        .into()
    }
}

#[test]
fn outline_button_label_is_vertically_centred() -> Result<()> {
    let mut driver = TestDriver::new(TestHarness::new(State).with_root_widget(Root));
    driver.harness.env.viewport_size = fission_layout::LayoutSize::new(400.0, 200.0);
    driver.pump()?;
    let button = driver
        .find_semantics_identifier("button-centre.button")
        .expect("button semantics")
        .bounds;
    let label = driver.find_text("Chrome").expect("label text").bounds;
    let button_centre = button.y() + button.height() / 2.0;
    let label_centre = label.y() + label.height() / 2.0;
    assert!(
        (button_centre - label_centre).abs() <= 1.5,
        "label centre {label_centre} should match button centre {button_centre}; button {button:?}, label {label:?}"
    );
    Ok(())
}

#[test]
fn percentage_width_respects_alignment_after_resize() -> Result<()> {
    use fission_core::{ui::ButtonContentAlign, Length};
    use ButtonContentAlign::{Center, End, Start};

    for content_align in [Start, Center, End] {
        let button = Button {
            width_length: Some(Length::percent(75.0)),
            height: Some(60.0),
            padding: Some([16.0, 16.0, 8.0, 8.0]),
            content_align,
            child: Some(Text::new("Details").into()),
            ..Default::default()
        }
        .semantics_identifier("align");
        let mut driver = TestDriver::new(TestHarness::new(State).with_root_widget(Column {
            children: vec![button.into()],
            ..Default::default()
        }));
        for width in [390.0, 720.0, 320.0] {
            driver.set_viewport(width, 200.0);
            driver.pump()?;
            let frame = driver.find_semantics_identifier("align").unwrap().bounds;
            let name = driver.find_text("Details").unwrap().bounds;
            let left = match content_align {
                Start => 16.0,
                Center => (frame.width() - name.width()) / 2.0,
                End => frame.width() - name.width() - 16.0,
            };
            assert!((frame.width() - width * 0.75).abs() <= 1.0, "{frame:?}");
            let top = (frame.height() - name.height()) / 2.0;
            assert!(
                (name.x() - frame.x() - left).abs() <= 1.5
                    && (name.y() - frame.y() - top).abs() <= 1.5,
                "{content_align:?} at {width}: {name:?} in {frame:?}"
            );
        }
    }
    Ok(())
}
