use fission::prelude::*;
use fission::three_d::{Point3D, Primitive3D, Scene3D};

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Scene3DEmbedState;

impl GlobalState for Scene3DEmbedState {}

fission_component! {
    pub Scene3DEmbedApp<Scene3DEmbedState>
    view(_app, _state, cx) {
        let colours = &cx.view.env().theme.tokens.colors;
        let scene = Scene3D::new()
            .width(480.0)
            .height(270.0)
            .add_primitive(Primitive3D::Cube {
                center: Point3D::new(0.0, 0.0, 0.0),
                size: 2.5,
                color: Color {
                    r: 20,
                    g: 184,
                    b: 166,
                    a: 255,
                },
            });
    } => Container(
        Column(
            gap: 16.0,
            children: [
                Text("3D embed").size(28.0),
                Text("A bounded 3D scene composed inside normal UI layout.")
                    .size(14.0)
                    .color(colours.text_secondary),
                Container(scene).width(480.0).height(270.0).border(colours.border, 1.0),
            ],
        ),
    )
        .padding_all(32.0)
}

use fission_test::prelude::DisplayOp;
use fission_test::TestHarness;

#[test]
fn scene_3d_example_renders_a_custom_surface_embed() {
    let mut harness = TestHarness::new(Scene3DEmbedState).with_root_widget(Scene3DEmbedApp);

    harness.pump().expect("pump 3d example");

    let display_list = harness.get_last_display_list().expect("display list");
    assert!(display_list
        .ops
        .iter()
        .any(|op| op.text().as_deref() == Some("3D embed")));
    assert!(display_list.ops.iter().any(|op| matches!(
        op,
        DisplayOp::DrawSurface { rect, .. }
            if rect.size.width == 480.0 && rect.size.height == 270.0
    )));
}

fission_component! {
    TwinScenes<Scene3DEmbedState>
    view(_scenes, _state, _cx) {
        let scene = Scene3D::new()
            .height(104.0)
            .add_primitive(Primitive3D::Sphere {
                center: Point3D::new(0.0, 0.0, 0.0),
                radius: 1.0,
                color: Color::WHITE,
            });
    } => Container(
        Column(
            children: [
                Container(scene.clone()).width_length(Length::percent(75.0)),
                Container(scene).width_length(Length::percent(50.0)),
            ],
        ),
    )
        .width_length(Length::percent(100.0))
}

#[test]
fn sibling_surfaces_keep_distinct_ids_and_follow_their_parent_on_resize() {
    let mut harness = TestHarness::new(Scene3DEmbedState).with_root_widget(TwinScenes);
    let mut previous = None;
    for width in [800.0, 360.0, 800.0] {
        harness.env.viewport_size = fission::layout::LayoutSize::new(width, 600.0);
        harness.pump().expect("layout two embedded scenes");
        let surfaces: Vec<_> = harness
            .get_last_display_list()
            .unwrap()
            .ops
            .iter()
            .filter_map(|op| match op {
                DisplayOp::DrawSurface {
                    surface_id, rect, ..
                } => Some((*surface_id, rect.width(), rect.height())),
                _ => None,
            })
            .collect();
        assert_eq!(surfaces.len(), 2);
        let ids = (surfaces[0].0, surfaces[1].0);
        assert_ne!(ids.0, ids.1, "sibling surfaces must not share a texture");
        assert_eq!(surfaces[0].1, width * 0.75);
        assert_eq!(surfaces[1].1, width * 0.50);
        assert_eq!(surfaces[0].2, 104.0);
        if let Some(old) = previous {
            assert_eq!(old, ids, "resize should not replace surface identities");
        }
        previous = Some(ids);
    }
}
