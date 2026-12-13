use crate::{scenario::ReproScenario, MotionMemoryReproApp};
use fission::motion::MotionPropertyId;
use fission::prelude::*;
use fission_test::TestHarness;

#[test]
fn replacing_a_tall_motion_route_releases_its_tracks_every_time() -> anyhow::Result<()> {
    let mut scene = TestHarness::new_with_mock_measurer(());
    let id = WidgetId::explicit("repro_route_motion");
    for _ in 0..8 {
        scene = scene.with_root_widget(MotionMemoryReproApp::new(
            ReproScenario::Motion,
            48,
            48.,
            Vec::new(),
            false,
        ));
        scene.pump()?;
        let motion = &scene.runtime.runtime_state.motion;
        assert!(motion.active.contains_key(&(id, MotionPropertyId::Opacity)));
        assert!(motion
            .active
            .contains_key(&(id, MotionPropertyId::TranslateY)));

        scene.tick(2_000)?;
        scene.pump()?;
        let motion = &scene.runtime.runtime_state.motion;
        assert!(motion.active.is_empty());
        assert_eq!(motion.scalar_value(id, MotionPropertyId::Opacity), 1.);
        assert_eq!(motion.scalar_value(id, MotionPropertyId::TranslateY), 0.);

        scene = scene.with_root_widget(Text::new("Away"));
        scene.pump()?;
        let motion = &scene.runtime.runtime_state.motion;
        assert!(motion.active.is_empty());
        assert!(
            !motion.values.keys().any(|(target, _)| *target == id),
            "a disposed route should not keep its samples or suppress the next entrance"
        );
    }
    Ok(())
}
