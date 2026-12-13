//! Check the painted asset, not the label alongside a missing glyph.
use fission::layout::LayoutSize;
use fission::prelude::*;
use fission::shell::offscreen::OffscreenRenderer;
use icons_gallery::{filter_icons, State};
use std::collections::BTreeSet;

#[test]
fn each_category_and_variant_paints_an_icon_in_its_own_bounds() -> anyhow::Result<()> {
    let mut cases = BTreeSet::new();
    let mut renderer = OffscreenRenderer::new();
    let env = Env::default();
    let mut missing = vec![];
    for (category, name, variant, source) in filter_icons(&State::default()).visible {
        if !cases.insert((category, variant)) {
            continue;
        }
        let picture = renderer.render(
            Icon::svg(source()).size(24.0),
            &(),
            &env,
            LayoutSize::new(24.0, 40.0),
            1.0,
        )?;
        let painted = picture.rgba.chunks_exact(4).filter(|p| p[3] > 64).count();
        if picture.height != 24 || !(8..24 * 24).contains(&painted) {
            missing.push((category, name, variant, picture.height, painted));
        }
    }
    assert!(cases.len() > 25, "missing reflected categories or variants");
    assert!(
        missing.is_empty(),
        "blank, filled viewport or wrong size: {missing:?}"
    );
    Ok(())
}

#[test]
fn the_same_close_glyph_scales_at_one_and_two_device_pixels_per_point() -> anyhow::Result<()> {
    let mut renderer = OffscreenRenderer::new();
    let source = fission::icons::material::navigation::close::regular();
    for size in [16, 24, 48] {
        for scale in [1, 2] {
            let frame = renderer.render(
                Icon::svg(source).size(size as f32),
                &(),
                &Env::default(),
                LayoutSize::new(size as f32, 60.0),
                f64::from(scale),
            )?;
            let edge = size * scale;
            assert_eq!((frame.width, frame.height), (edge, edge));
            let ink = |x: u32, y: u32| frame.rgba[((y * edge + x) * 4 + 3) as usize];
            assert!(
                ink(edge / 2, edge / 2) > 160,
                "missing cross at {size}pt, {scale}x"
            );
            assert!(ink(1, 1) < 10, "a transparent margin turned into a square");
            assert!(ink(edge / 2, edge / 4) < 10);
        }
    }
    Ok(())
}
