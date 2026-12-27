//! Native SSR + generated Wasm fixture. Never built into the ordinary example.
#[cfg(feature = "server")]
mod page;
#[cfg(feature = "server")]
pub use page::server;
mod player;
mod providers;
mod resources;

use fission::core::action::ShellRouteChanged;
use fission::prelude::*;
use fission::site::{
    run_browser_island, BrowserIslandApp, BrowserIslandBinding as On,
    BrowserIslandDomCommand as Dom, BrowserIslandEvent, BrowserIslandState, BROWSER_ISLAND_DOM,
};
use serde::{Deserialize, Serialize};

const ROOT: &str = "checks";
const BADGE: &str = "below-fold";
const PLAYER: &str = "media-player";
const PAGES: &str = "photo-pages";
const ACTIONS: [&str; 10] = [
    "pick", "print", "photo", "save", "load", "publish", "next", "clear", "level", "notify",
];
const COUNT: BrowserIslandState<u64> = BrowserIslandState::new("checks.count");

#[derive(Debug, Default)]
struct CheckState;
impl GlobalState for CheckState {}
type Context<'a, 'b, 'c> = ReducerContext<'a, 'b, 'c, CheckState>;

#[derive(Debug, Serialize, Deserialize)]
enum Response {
    Ready,
    Count(Option<u64>),
    Picked,
    Captured,
    Read,
    Printed,
    Volume,
    Notified,
    Loaded,
    Failed,
}

impl Action for Response {
    fn static_id() -> ActionId {
        ActionId::from_name("checks.response")
    }
}

fn output(ctx: &mut Context, target: &str, text: impl Into<String>) {
    ctx.effects
        .capability(
            BROWSER_ISLAND_DOM,
            Dom::SetText {
                target: target.into(),
                text: text.into(),
            },
        )
        .dispatch();
}

fn route(_: &mut CheckState, event: ShellRouteChanged, ctx: &mut Context) {
    output(ctx, "route", event.location.logical_route());
}

fn notification(_: &mut CheckState, event: NotificationResponseReceived, ctx: &mut Context) {
    let response = event.response;
    output(
        ctx,
        "status",
        format!(
            "{}:{}",
            response.notification_id.0,
            response.deep_link.unwrap_or_default()
        ),
    );
}

fn on_event(_: &mut CheckState, event: BrowserIslandEvent, ctx: &mut Context) {
    match event {
        BrowserIslandEvent::Activate { target } => match target.as_str() {
            "next" => {
                ctx.effects.navigate("/checks/next?tab=2#detail");
            }
            "publish" => ctx
                .effects
                .capability(BROWSER_ISLAND_DOM, COUNT.set(&u64::MAX).unwrap())
                .dispatch(),
            "clear" => ctx
                .effects
                .capability(BROWSER_ISLAND_DOM, COUNT.clear())
                .dispatch(),
            _ => providers::start(ctx, &target),
        },
        BrowserIslandEvent::FilesDropped { files, .. } => providers::read_files(ctx, files),
        BrowserIslandEvent::Resize { width, .. } => output(ctx, "width", width.to_string()),
        BrowserIslandEvent::Intersection { intersecting, .. } => {
            output(ctx, "visible", intersecting.to_string())
        }
        BrowserIslandEvent::Connectivity { online } => {
            output(ctx, "connection", online.to_string())
        }
        _ => {}
    }
}

pub fn video(input: &str) -> String {
    player::mount(input)
}

pub fn pages(input: &str) -> String {
    resources::mount(input)
}

pub fn controls(input: &str) -> String {
    run_browser_island(ROOT, input, || {
        let bindings = ACTIONS
            .into_iter()
            .map(|name| On::Activate {
                target: name.into(),
            })
            .chain([
                On::FilesDropped {
                    target: "drop".into(),
                },
                On::Resize {
                    target: "drop".into(),
                },
                On::Intersection {
                    target: "drop".into(),
                },
                On::Connectivity,
            ]);
        BrowserIslandApp::controller(ROOT, ROOT, CheckState)
            .with_route_scope("/checks")
            .with_route_handler(reduce_with!(route))
            .on_notification_response(reduce_with!(notification))
            .with_browser_events(bindings)
            .with_reducers(|registry| {
                registry.register::<BrowserIslandEvent, _>(reduce_with!(on_event));
                registry.register::<Response, _>(reduce_with!(providers::receive));
            })
            .with_startup_action(Response::Ready)
            .with_async(|registry| registry.register_job(providers::READ, providers::read))
            .with_volume_host(providers::ReadOnlyMixer)
    })
}

pub fn badge(input: &str) -> String {
    run_browser_island(BADGE, input, || {
        BrowserIslandApp::controller(BADGE, BADGE, CheckState)
            .with_shared_state(COUNT, Response::Count)
            .with_reducers(|registry| {
                registry.register::<Response, _>(reduce_with!(providers::receive));
            })
    })
}
