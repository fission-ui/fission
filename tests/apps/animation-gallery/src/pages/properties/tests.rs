use super::{property_case, property_preview::PropertyPreview};
use crate::{
    routes,
    state::{AnimationGalleryState, MotionPolicy},
};
use fission::motion::{MotionPhase, MotionPropertyId, MotionValue};
use fission::prelude::*;
use fission::render::Fill;
use fission_test::prelude::{DisplayList, DisplayOp};
use fission_test::TestHarness;

fn solid(c: &fission::op::Color) -> Fill {
    Fill::Solid(fission::render::Color {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    })
}

fn sample_drawn(list: &DisplayList, property: &MotionPropertyId, value: &MotionValue) -> bool {
    list.ops.iter().any(|op| match op {
        DisplayOp::CachedScene { list, .. } => sample_drawn(list, property, value),
        DisplayOp::DrawRect {
            rect,
            fill,
            stroke,
            corner_radius,
            ..
        } => {
            let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
            match (property, value) {
                (MotionPropertyId::Width, MotionValue::Px(v)) => near(rect.width(), *v),
                (MotionPropertyId::Height, MotionValue::Px(v)) => near(rect.height(), *v),
                (MotionPropertyId::CornerRadius, MotionValue::Px(v)) => near(*corner_radius, *v),
                (MotionPropertyId::BackgroundColor, MotionValue::Color(c)) => {
                    fill.as_ref() == Some(&solid(c))
                }
                (MotionPropertyId::BorderColor, MotionValue::Color(c)) => stroke
                    .as_ref()
                    .is_some_and(|s| s.fill == solid(c) && s.width > 0.0),
                _ => false,
            }
        }
        _ => false,
    })
}

fn running(path: &str, policy: MotionPolicy) -> TestHarness<AnimationGalleryState> {
    let property = property_case(path, &Env::default());
    let mut scene = TestHarness::new_with_mock_measurer(AnimationGalleryState {
        current_path: path.into(),
        playing: true,
        policy,
        ..Default::default()
    })
    .with_root_widget(PropertyPreview::new(property));
    scene.pump().expect("mount the property preview");
    scene
}

#[test]
fn every_property_changes_then_stops_and_does_not_restart_when_resized() {
    for page in routes::PROPERTY_ROUTES {
        let case = property_case(page.path, &Env::default());
        let key = (WidgetId::explicit(case.id), case.track.property.clone());
        let mut scene = running(page.path, MotionPolicy::Full);
        let motion = &scene.runtime.runtime_state.motion;
        assert!(
            motion.active.contains_key(&key),
            "not running: {}",
            page.label
        );
        let start = motion.values[&key].clone();
        scene.tick(60).unwrap();
        scene.pump().unwrap();
        let mid = scene.runtime.runtime_state.motion.values[&key].clone();
        assert_ne!(mid, start, "no interpolation: {}", page.label);
        for track in case.tracks() {
            if track.phase != MotionPhase::Composite {
                let property = track.property;
                let value = &scene.runtime.runtime_state.motion.values[&(key.0, property.clone())];
                assert!(
                    sample_drawn(&scene.get_last_display_list().unwrap(), &property, value),
                    "{}: {property:?} reached {value:?}, but the display list did not",
                    page.label
                );
            }
        }
        scene.tick(2_000).unwrap();
        scene.pump().unwrap();
        let motion = &scene.runtime.runtime_state.motion;
        let end = motion.values[&key].clone();
        assert_ne!(end, mid, "snapped to final value: {}", page.label);
        assert!(motion.active.is_empty(), "never settled: {}", page.label);
        scene.env.viewport_size = fission::layout::LayoutSize::new(390.0, 844.0);
        scene.pump().unwrap();
        let motion = &scene.runtime.runtime_state.motion;
        assert_eq!(motion.values[&key], end, "replayed: {}", page.label);
        assert!(motion.active.is_empty());
    }
}

#[test]
fn a_disabled_preview_still_paints_the_sample_without_scheduling_frames() {
    for page in routes::PROPERTY_ROUTES {
        let scene = running(page.path, MotionPolicy::Disabled);
        assert!(scene.runtime.runtime_state.motion.active.is_empty());
        let list = scene.get_last_display_list().unwrap();
        assert!(
            fission_test::display_has_text(
                &list,
                property_case(page.path, &Env::default()).demo_label
            ),
            "missing static sample: {}",
            page.label
        );
    }
}
