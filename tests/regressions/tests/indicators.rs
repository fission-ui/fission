//! A motion binding need not have a sampled value. Offscreen snapshots have no
//! clock, and apps may choose to turn widget motion off altogether.
use fission::layout::LayoutSize;
use fission::prelude::*;
use fission::shell::offscreen::OffscreenRenderer;

#[test]
fn the_unchecked_box_has_a_transparent_centre_and_the_checked_box_has_ink() -> anyhow::Result<()> {
    let mut renderer = OffscreenRenderer::new();
    for checked in [false, true, false] {
        let control = Checkbox {
            checked,
            ..Default::default()
        };
        let frame = renderer.render(
            control,
            &(),
            &Env::default(),
            LayoutSize::new(20., 40.),
            2.0,
        )?;
        let mut middle = 0;
        let mut total = 0;
        for (index, px) in frame.rgba.chunks_exact(4).enumerate() {
            if px[3] < 16 {
                continue;
            }
            total += 1;
            let x = index as u32 % frame.width;
            let y = index as u32 / frame.width;
            if (frame.width / 3..frame.width * 2 / 3).contains(&x)
                && (frame.height / 3..frame.height * 2 / 3).contains(&y)
            {
                middle += 1;
            }
        }
        assert!(total > 30, "the indicator disappeared");
        if checked {
            assert!(middle >= 36, "missing fill: {middle}");
        } else {
            assert_eq!(middle, 0, "hidden tick is still painted");
        }
    }
    Ok(())
}
