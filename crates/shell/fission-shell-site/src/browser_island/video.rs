use super::{ActionId, Runtime, VideoRegistration, WidgetId};
use anyhow::Result;
use fission_core::{
    env::{VideoState, VideoStatus},
    Action,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A native media event from a Video in this island. The same snapshot is
/// available through the normal view's video_state accessor during build.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BrowserIslandVideoChanged {
    pub target: WidgetId,
    pub state: VideoState,
    /// Browser playback rejection or media error, if any.
    pub error: Option<String>,
}

impl Action for BrowserIslandVideoChanged {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.browser_island.video_changed")
    }
}

#[derive(Deserialize)]
struct Report {
    revision: u32,
    target: String,
    status: VideoStatus,
    position_ms: u64,
    duration_ms: Option<u64>,
    rate: f32,
    volume: f32,
    muted: bool,
    error: Option<String>,
}

// Only compare writable properties. A timeupdate must never become a seek,
// nor should a browser pause cause a second pause to be sent back.
#[derive(PartialEq)]
struct Controls {
    status: VideoStatus,
    rate: f32,
    volume: f32,
    muted: bool,
}

impl From<&VideoState> for Controls {
    fn from(state: &VideoState) -> Self {
        Self {
            status: state.status,
            rate: state.rate,
            volume: state.volume,
            muted: state.muted,
        }
    }
}

#[derive(Default)]
pub(super) struct IslandVideos {
    players: BTreeMap<WidgetId, (u32, Controls)>,
    revision: u32,
}

impl IslandVideos {
    pub(super) fn sync(&mut self, runtime: &mut Runtime, registrations: &[VideoRegistration]) {
        if registrations.is_empty() && runtime.runtime_state.video.states.is_empty() {
            return;
        }
        let mut nodes = registrations.to_vec();
        for node in &mut nodes {
            let states = &mut runtime.runtime_state.video.states;
            if states
                .get(&node.node_id)
                .is_some_and(|s| s.asset_source == node.source)
            {
                // Autoplay is an initial instruction, not a way to undo VideoStop.
                node.autoplay = false;
            } else {
                self.players.remove(&node.node_id);
                states.insert(
                    node.node_id,
                    VideoState {
                        muted: node.autoplay, // Matches the SSR autoplay attribute.
                        ..VideoState::default()
                    },
                );
            }
        }
        runtime.sync_video_nodes(&nodes);
    }

    pub(super) fn flush(&mut self, runtime: &mut Runtime, messages: &mut Vec<Value>) {
        let states = &mut runtime.runtime_state.video.states;
        self.players.retain(|id, _| {
            if states.contains_key(id) {
                return true;
            }
            messages.push(json!({"type":"island_video","target":id.to_string(),"remove":true}));
            false
        });
        for (target, state) in states.iter_mut() {
            let controls = Controls::from(&*state);
            let previous = self.players.get(target).map(|(_, c)| c);
            let seek = state.pending_seek.take();
            if previous == Some(&controls) && seek.is_none() {
                continue;
            }
            self.revision = self.revision.wrapping_add(1);
            messages.push(json!({
                "type":"island_video", "target":target.to_string(), "revision":self.revision,
                "reset":previous.is_none(), "status":state.status,
                "playback_changed":previous.is_none_or(|old| old.status != controls.status),
                "rate":state.rate, "volume":state.volume, "muted":state.muted,
                "seek_ms":seek, "position_ms":state.position_ms,
            }));
            self.players.insert(*target, (self.revision, controls));
        }
    }

    pub(super) fn receive(&mut self, runtime: &mut Runtime, message: &Value) -> Result<bool> {
        let report: Report = serde_json::from_value(message.clone())?;
        let Ok(raw) = u128::from_str_radix(&report.target, 16) else {
            return Ok(false);
        };
        let target = WidgetId::from_u128(raw);
        let Some((revision, controls)) = self.players.get_mut(&target) else {
            return Ok(false);
        };
        if *revision != report.revision
            || !report.rate.is_finite()
            || !(0.0..=1.0).contains(&report.volume)
        {
            return Ok(false);
        }
        let Some(state) = runtime.runtime_state.video.states.get_mut(&target) else {
            return Ok(false);
        };
        let updated = VideoState {
            status: report.status,
            position_ms: report.position_ms,
            duration_ms: report.duration_ms,
            rate: report.rate,
            volume: report.volume,
            muted: report.muted,
            ..state.clone()
        };
        if *state == updated && report.error.is_none() {
            return Ok(false);
        }
        *state = updated.clone();
        *controls = Controls::from(&updated);
        runtime.dispatch(
            BrowserIslandVideoChanged {
                target,
                state: updated,
                error: report.error,
            }
            .into(),
            target,
        )?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BrowserIslandApp;
    use fission_core::{authoring::BuildCtx, ui::Video};

    #[test]
    fn commands_are_consumed_once_and_native_events_do_not_echo() {
        let target = WidgetId::explicit("trailer");
        let controls = BuildCtx::<()>::new().video_controls(target);
        let mut app = BrowserIslandApp::new(
            "player",
            "mount",
            (),
            Video::network("/clip.webm").id(target).autoplay(true),
        )
        .with_startup_action(controls.pause());
        let boot: Value = serde_json::from_str(&app.handle(r#"{"type":"boot"}"#).unwrap()).unwrap();
        let command = boot["messages"].as_array().unwrap().last().unwrap();
        assert!(boot["messages"][0]["ops"]
            .to_string()
            .contains("data-fission-video"));
        assert_eq!(command["target"], target.to_string());
        assert_eq!(command["status"], "Paused");
        for action in [
            controls.play(),
            controls.set_volume(0.25),
            controls.set_muted(false),
            controls.set_rate(1.5),
            controls.seek_to(2000),
        ] {
            app.runtime.dispatch(action, target).unwrap();
        }
        let output: Value = serde_json::from_str(&app.render_bridge_output(2).unwrap()).unwrap();
        let play = &output["messages"][0];
        assert_eq!(play["status"], "Playing");
        assert_eq!(play["seek_ms"], 2000);
        assert_eq!(play["rate"], 1.5);
        assert_eq!(play["volume"], 0.25);
        assert_eq!(play["muted"], false);
        let report =
            json!({"type":"video_state","target":target.to_string(),"revision":play["revision"],
            "status":"Playing","rate":1.5,"volume":0.25,"muted":false,"position_ms":2200,
            "duration_ms":9000})
            .to_string();
        let ack: Value = serde_json::from_str(&app.handle(&report).unwrap()).unwrap();
        assert_eq!(ack["messages"], json!([]));
        assert_eq!(
            app.runtime.runtime_state.video.states[&target].position_ms,
            2200
        );
        app.runtime.dispatch(controls.stop(), target).unwrap();
        let stop: Value = serde_json::from_str(&app.render_bridge_output(4).unwrap()).unwrap();
        assert_eq!(stop["messages"][0]["status"], "Stopped");
        assert_eq!(stop["messages"][0]["seek_ms"], 0);
        app.handle(&report).unwrap();
        assert_eq!(
            app.runtime.runtime_state.video.states[&target].status,
            VideoStatus::Stopped
        );
        assert_eq!(
            app.runtime.runtime_state.video.states[&target].position_ms,
            0
        );
    }
}
