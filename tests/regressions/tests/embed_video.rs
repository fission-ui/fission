use fission::prelude::*;

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct VideoEmbedState;

impl GlobalState for VideoEmbedState {}

fission_component! {
    pub VideoEmbedApp<VideoEmbedState>
    view(_app, _state, cx) {
        let colours = &cx.view.env().theme.tokens.colors;
        let video = video_file!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/demo.mp4"))
            .id(WidgetId::explicit("embed-video.demo"))
            .size(480.0, 270.0)
            .autoplay(true)
            .loop_playback(true)
            .audio(VideoAudioOptions::playback());
    } =>
    Container(
        Column(
            gap: 16.0,
            children: [
                Text("Video embed").size(28.0),
                Text("A bounded host-backed video surface.")
                    .size(14.0)
                    .color(colours.text_secondary),
                Container(video)
                    .width(480.0)
                    .height(270.0)
                    .border(colours.border, 1.0),
            ],
        ),
    )
    .padding_all(32.0)
}

use fission_test::prelude::DisplayOp;
use fission_test::TestHarness;

#[test]
fn video_example_renders_a_surface_embed_and_syncs_video_state() {
    let widget_id = WidgetId::explicit("embed-video.demo");
    let mut harness = TestHarness::new(VideoEmbedState).with_root_widget(VideoEmbedApp);

    harness.pump().expect("pump video example");

    let expected_source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/demo.mp4");
    assert!(
        std::path::Path::new(expected_source).exists(),
        "video fixture should exist"
    );

    let video_state = harness
        .runtime
        .runtime_state
        .video
        .states
        .get(&widget_id)
        .expect("video state should be registered");
    assert_eq!(video_state.asset_source, expected_source);
    assert!(video_state.looped);

    let display_list = harness.get_last_display_list().expect("display list");
    assert!(display_list
        .ops
        .iter()
        .any(|op| op.text().as_deref() == Some("Video embed")));
    assert!(display_list.ops.iter().any(|op| matches!(
        op,
        DisplayOp::DrawSurface { rect, .. }
            if rect.size.width == 480.0 && rect.size.height == 270.0
    )));
}

#[test]
fn paused_video_keeps_its_position_after_resize_and_releases_the_surface_on_removal(
) -> anyhow::Result<()> {
    use fission_core::action::{VideoPause, VideoSeek};
    use fission_core::env::VideoStatus;
    let target = WidgetId::explicit("embed-video.demo");
    let mut harness = TestHarness::new(VideoEmbedState).with_root_widget(VideoEmbedApp);
    harness.pump()?;
    assert_eq!(
        harness.runtime.runtime_state.video.states[&target].status,
        VideoStatus::Playing
    );
    harness.dispatch(VideoPause { target })?;
    harness.dispatch(VideoSeek {
        target,
        position_ms: 420,
    })?;
    harness.env.viewport_size = fission::layout::LayoutSize::new(768.0, 512.0);
    harness.pump()?;
    let video = &harness.runtime.runtime_state.video.states[&target];
    assert_eq!(video.status, VideoStatus::Paused);
    assert_eq!(video.position_ms, 420);
    assert!(video.looped);
    let mut harness = harness.with_root_widget(Text::new("Playback closed"));
    harness.pump()?;
    assert!(!harness
        .runtime
        .runtime_state
        .video
        .states
        .contains_key(&target));
    assert!(!harness
        .get_last_display_list()
        .unwrap()
        .ops
        .iter()
        .any(|op| matches!(op, DisplayOp::DrawSurface { .. })));
    Ok(())
}
