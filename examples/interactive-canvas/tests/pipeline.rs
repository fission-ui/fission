use fission::layout::LayoutPoint;
use fission::{InputEvent, PointerButton, PointerEvent};
use fission_test::{TestDriver, TestHarness};
use interactive_canvas_example::{environment, CanvasExampleState, InteractiveCanvasExample};

type Pipeline = TestDriver<CanvasExampleState>;

// Text bounds inside the scene are world positions; physical input is in window coordinates.
fn world_center(app: &Pipeline, title: &str) -> LayoutPoint {
    let b = app
        .find_text(title)
        .unwrap_or_else(|| panic!("missing {title}"))
        .bounds;
    LayoutPoint::new(b.x() + b.width() / 2.0, b.y() + b.height() / 2.0)
}

fn drag(app: &mut Pipeline, from: LayoutPoint, pump_each: bool) -> anyhow::Result<()> {
    let target = LayoutPoint::new(from.x + 54.0, from.y + 16.0);
    for event in [
        PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            button: PointerButton::Primary,
            point: from,
            modifiers: 0,
        },
        PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(from.x + 12.0, from.y),
            modifiers: 0,
        },
        PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: target,
            modifiers: 0,
        },
        PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            button: PointerButton::Primary,
            point: target,
            modifiers: 0,
        },
    ] {
        app.harness.send_event(InputEvent::Pointer(event))?;
        if pump_each {
            app.pump()?;
        }
    }
    app.pump()?;
    Ok(())
}

#[test]
fn edit_then_preview_the_same_pipeline_and_reset_after_rotation() -> anyhow::Result<()> {
    assert_eq!(check_pipeline(true)?, check_pipeline(false)?);
    Ok(())
}

fn check_pipeline(pump_each: bool) -> anyhow::Result<LayoutPoint> {
    let mut harness =
        TestHarness::new(CanvasExampleState::default()).with_root_widget(InteractiveCanvasExample);
    harness.env = environment();
    let mut app = TestDriver::new(harness);
    app.set_viewport(1080., 800.);
    app.pump()?;
    app.assert_text_visible("Transform selected");
    let start = world_center(&app, "Normalize data");
    let first = world_center(&app, "Capture events");
    assert!(start.x > first.x + 100.0);
    // The Transform node begins at world origin, in the centre of the viewport.
    drag(&mut app, LayoutPoint::new(540.0, 400.0), pump_each)?;
    let moved = world_center(&app, "Normalize data");
    assert!(
        moved.x > start.x + 42.0,
        "pump_each={pump_each}: {start:?} -> {moved:?}"
    );
    app.tap_text("Preview")?;
    app.assert_text_visible("Pan or zoom");
    app.tap_text("Edit")?;
    assert_eq!(world_center(&app, "Normalize data"), moved);
    app.set_viewport(390., 844.);
    app.pump()?;
    assert!(world_center(&app, "Publish results").y > world_center(&app, "Normalize data").y);
    app.tap_text("Reset")?;
    app.set_viewport(1080., 800.);
    app.pump()?;
    assert_eq!(world_center(&app, "Normalize data"), start);
    Ok(moved)
}

#[test]
fn the_grid_covers_the_first_wide_frame_without_an_extra_interaction() -> anyhow::Result<()> {
    use fission_test::prelude::{Op, PaintOp};
    let mut scene =
        TestHarness::new(CanvasExampleState::default()).with_root_widget(InteractiveCanvasExample);
    scene.env = environment();
    for width in [390.0, 1280.0, 320.0, 1440.0] {
        scene.env.viewport_size = fission::layout::LayoutSize::new(width, 780.0);
        scene.pump()?;
        let layout = scene.last_snapshot.as_ref().unwrap();
        let grid = scene
            .last_ir
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(id, node)| match &node.op {
                Op::Paint(PaintOp::DrawPath { path, .. }) => {
                    Some((path.len(), layout.get_node_rect(*id)?))
                }
                _ => None,
            })
            .max_by_key(|(length, _)| *length)
            .expect("dotted background path")
            .1;
        // The scene fits with a maximum zoom of 1.15; the grid's world
        // width must still span the new window even at maximum zoom.
        assert!(
            grid.width() * 1.15 >= width,
            "window {width}, grid {grid:?}"
        );
    }
    Ok(())
}
