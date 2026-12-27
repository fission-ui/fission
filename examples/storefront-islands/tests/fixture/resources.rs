//! The second request only exists after the first completion has rebuilt
//! the widget. No user event, refresh, timer or frame hook may be needed.
use super::*;
use crate::model::{request_json, PHOTOS, PHOTO_COUNT};
use fission::core::{JobResource, ResourceKey};

#[derive(Default, Debug)]
struct PageState {
    loaded: usize,
    failed: bool,
}
impl GlobalState for PageState {}

#[derive(Debug, Serialize, Deserialize)]
struct PageFinished;

impl Action for PageFinished {
    fn static_id() -> ActionId {
        ActionId::from_name("checks.page-finished")
    }
}

fn receive(state: &mut PageState, _: PageFinished, ctx: &mut ReducerContext<PageState>) {
    match ctx.input.job_ok(PHOTOS) {
        Some(page) if page.start == state.loaded && !page.photos.is_empty() => {
            state.loaded += page.photos.len();
        }
        _ => state.failed = true,
    }
}

#[derive(Clone)]
struct Pages;

impl From<Pages> for Widget {
    fn from(_: Pages) -> Self {
        let (build, view) = fission::build::current::<PageState>();
        let state = view.state();
        if state.failed {
            return Text::new("error: unexpected page").into();
        }
        if state.loaded < PHOTO_COUNT {
            let finished = build.bind(PageFinished, reduce_with!(receive));
            build.with_resources(|resources| {
                resources.job(
                    JobResource::new(ResourceKey::new("checks.photos"), PHOTOS, state.loaded)
                        .deps(state.loaded)
                        .on_ok(finished.clone())
                        .on_err(finished),
                );
            });
        }
        Text::new(state.loaded.to_string()).into()
    }
}

pub(super) fn mount(input: &str) -> String {
    run_browser_island(PAGES, input, || {
        BrowserIslandApp::new(PAGES, PAGES, PageState::default(), Pages)
            .with_render_key(|state| (state.loaded, state.failed))
            .with_async(|registry| {
                registry.register_job(PHOTOS, |start, ctx| async move {
                    request_json(&format!("/checks/photos?start={start}"), None, ctx).await
                });
            })
    })
}
