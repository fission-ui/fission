use super::*;
use fission::site::BrowserIslandVideoChanged;

#[derive(Debug, Default)]
struct PlayerState {
    received: bool,
}

impl GlobalState for PlayerState {}

fn report(
    state: &mut PlayerState,
    _: BrowserIslandVideoChanged,
    _: &mut ReducerContext<PlayerState>,
) {
    state.received = true;
}

#[derive(Clone)]
struct Player;

impl From<Player> for Widget {
    fn from(_: Player) -> Self {
        let (ctx, view) = fission::build::current::<PlayerState>();
        let target = WidgetId::explicit("clip");
        let controls = ctx.video_controls(target);
        let mut children = vec![Video::network("/clip.webm")
            .id(target)
            .size(160.0, 90.0)
            .into()];
        for (name, action) in [
            ("play", controls.play()),
            ("pause", controls.pause()),
            ("seek", controls.seek_to(2000)),
            ("stop", controls.stop()),
        ] {
            children.push(
                Button {
                    child: Some(Text::new(name).into()),
                    on_press: Some(action),
                    ..Default::default()
                }
                .semantics_identifier(name)
                .into(),
            );
        }
        let status = view
            .video_state(target)
            .map(|video| {
                format!(
                    "{:?}:{}:{}",
                    video.status,
                    video.position_ms,
                    view.state().received
                )
            })
            .unwrap_or_default();
        children.push(
            SemanticsRegion::new(Text::new(status))
                .identifier("playback")
                .into(),
        );
        Column {
            children,
            ..Default::default()
        }
        .into()
    }
}

pub(super) fn mount(input: &str) -> String {
    run_browser_island(PLAYER, input, || {
        BrowserIslandApp::new(PLAYER, PLAYER, PlayerState::default(), Player).with_reducers(
            |registry| {
                registry.register::<BrowserIslandVideoChanged, _>(reduce_with!(report));
            },
        )
    })
}
