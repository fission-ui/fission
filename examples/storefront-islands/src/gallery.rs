use crate::{model::*, storefront_env};
use fission::op::FlexWrap;
use fission::prelude::*;
use fission::site::{
    run_browser_island, BrowserIslandApp, BrowserIslandBinding, BrowserIslandDomCommand as Dom,
    BrowserIslandEvent, BROWSER_ISLAND_DOM,
};
use serde::{Deserialize, Serialize};

const STAGE: &str = "gallery-stage";
const MAIN_IMAGE: &str = "gallery-main";
const MODAL: &str = "gallery-dialog";
const ZOOM_PANE: &str = "gallery-zoom-pane";
const ZOOM_IMAGE: &str = "gallery-zoom-image";
const OPEN: &str = "gallery-open";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GallerySeed {
    pub(crate) selected: usize,
    pub(crate) photos: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct GalleryState {
    selected: usize,
    photos: Vec<String>,
    hydrated: bool,
    pending: bool,
    failed: bool,
    copy_status: Option<bool>,
    open: bool,
    zoom: f64,
}

impl GalleryState {
    pub(crate) fn new(seed: GallerySeed, hydrated: bool) -> Self {
        Self {
            selected: seed.selected.min(seed.photos.len().saturating_sub(1)),
            photos: seed.photos,
            hydrated,
            pending: false,
            failed: false,
            copy_status: None,
            open: false,
            zoom: 1.0,
        }
    }
}

impl GlobalState for GalleryState {}

#[derive(Debug, Serialize, Deserialize)]
enum GalleryAction {
    Select(usize),
    Step(i32),
    Open,
    Close,
    Zoom,
    Load,
    Loaded,
    Failed,
    CopyPhotoLink,
    PhotoLinkCopied,
    PhotoLinkCopyFailed,
}

impl Action for GalleryAction {
    fn static_id() -> ActionId {
        ActionId::from_name("example.storefront.gallery")
    }
}

fn select(state: &mut GalleryState, index: usize, ctx: &mut ReducerContext<GalleryState>) {
    if index < state.photos.len() {
        state.selected = index;
        state.copy_status = None;
        state.zoom = 1.0;
        if !state.open {
            ctx.effects
                .capability(
                    BROWSER_ISLAND_DOM,
                    Dom::Reveal {
                        target: format!("gallery-thumb-{index}"),
                        nearest: true,
                    },
                )
                .dispatch();
        }
    }
}

fn step(state: &mut GalleryState, delta: i32, ctx: &mut ReducerContext<GalleryState>) {
    if !state.photos.is_empty() {
        let next = (state.selected as i32 + delta).rem_euclid(state.photos.len() as i32);
        select(state, next as usize, ctx);
    }
}

fn dom(ctx: &mut ReducerContext<GalleryState>, command: Dom) {
    ctx.effects
        .capability(BROWSER_ISLAND_DOM, command)
        .dispatch();
}

fn reduce_gallery(
    state: &mut GalleryState,
    action: GalleryAction,
    ctx: &mut ReducerContext<GalleryState>,
) {
    match action {
        GalleryAction::Select(index) => select(state, index, ctx),
        GalleryAction::Step(delta) => step(state, delta, ctx),
        GalleryAction::Open => {
            state.open = true;
            dom(
                ctx,
                Dom::ShowModal {
                    target: MODAL.into(),
                },
            );
        }
        GalleryAction::Close => {
            state.open = false;
            state.zoom = 1.0;
            dom(
                ctx,
                Dom::CloseModal {
                    target: MODAL.into(),
                },
            );
            dom(
                ctx,
                Dom::Focus {
                    target: OPEN.into(),
                },
            );
        }
        GalleryAction::Zoom => {
            state.zoom = if state.zoom > 1.0 { 1.0 } else { 2.2 };
            center(ctx, 0.5, 0.5);
        }
        GalleryAction::Load if !state.pending && state.photos.len() < PHOTO_COUNT => {
            state.pending = true;
            state.failed = false;
            ctx.effects
                .app(PHOTOS, state.photos.len())
                .on_ok(GalleryAction::Loaded.into())
                .on_err(GalleryAction::Failed.into())
                .dispatch();
        }
        GalleryAction::Load => {}
        GalleryAction::Loaded => {
            state.pending = false;
            if let Some(page) = ctx.input.job_ok(PHOTOS) {
                if page.start == state.photos.len() {
                    state.photos.extend(page.photos);
                }
            }
        }
        GalleryAction::Failed => {
            state.pending = false;
            state.failed = true;
        }
        GalleryAction::CopyPhotoLink => {
            state.copy_status = None;
            #[cfg(target_arch = "wasm32")]
            if let Some(origin) =
                web_sys::window().and_then(|window| window.location().origin().ok())
            {
                let text = format!(
                    "{origin}{PATH}?photo={}#product-gallery",
                    state.selected + 1
                );
                ctx.effects
                    .clipboard()
                    .write_text(ClipboardWriteTextRequest { text })
                    .on_ok(GalleryAction::PhotoLinkCopied.into())
                    .on_err(GalleryAction::PhotoLinkCopyFailed.into())
                    .dispatch();
                return;
            }
            state.copy_status = Some(false);
        }
        GalleryAction::PhotoLinkCopied => state.copy_status = Some(true),
        GalleryAction::PhotoLinkCopyFailed => state.copy_status = Some(false),
    }
}

fn center(ctx: &mut ReducerContext<GalleryState>, x: f64, y: f64) {
    dom(
        ctx,
        Dom::ScrollToPoint {
            target: ZOOM_PANE.into(),
            x,
            y,
        },
    );
}

fn reduce_browser_event(
    state: &mut GalleryState,
    event: BrowserIslandEvent,
    ctx: &mut ReducerContext<GalleryState>,
) {
    match event {
        BrowserIslandEvent::Key { key, .. } => match key.as_str() {
            "ArrowLeft" if state.zoom == 1.0 => step(state, -1, ctx),
            "ArrowRight" if state.zoom == 1.0 => step(state, 1, ctx),
            "Home" => select(state, 0, ctx),
            "End" => select(state, state.photos.len().saturating_sub(1), ctx),
            "+" | "=" | "-" | "0" if state.open => {
                state.zoom = if matches!(key.as_str(), "+" | "=") {
                    2.2
                } else {
                    1.0
                };
                center(ctx, 0.5, 0.5);
            }
            _ => {}
        },
        BrowserIslandEvent::Swipe { dx, .. } if state.zoom == 1.0 => {
            step(state, if dx < 0.0 { 1 } else { -1 }, ctx);
        }
        BrowserIslandEvent::Point { target, .. } if target == MAIN_IMAGE => {
            reduce_gallery(state, GalleryAction::Open, ctx);
        }
        BrowserIslandEvent::Point { target, x, y } if target == ZOOM_IMAGE && state.open => {
            state.zoom = if state.zoom > 1.0 { 1.0 } else { 2.2 };
            center(ctx, x, y);
        }
        BrowserIslandEvent::Pinch { scale, x, y, .. } if state.open && scale.is_finite() => {
            state.zoom = (state.zoom * scale).clamp(1.0, 5.0);
            center(ctx, x, y);
        }
        BrowserIslandEvent::DialogClosed { .. } => reduce_gallery(state, GalleryAction::Close, ctx),
        _ => {}
    }
}

#[derive(Clone)]
pub(crate) struct Gallery;

impl From<Gallery> for Widget {
    fn from(_: Gallery) -> Self {
        let (_, view) = fission::build::current::<GalleryState>();
        gallery_widget(view.state(), view.env())
    }
}

pub(crate) fn gallery_widget(state: &GalleryState, env: &Env) -> Widget {
    let tokens = &env.theme.tokens;
    let mut children = Vec::new();
    let Some(url) = state.photos.get(state.selected) else {
        return Text::new(env.tr("gallery.error")).into();
    };
    let image = SemanticsRegion::new(Image::network(url).semantic_label(env.tr("product.name")))
        .identifier(MAIN_IMAGE);
    let count = format!("{} / {}", state.selected + 1, state.photos.len());
    let mut stage = vec![
        image.into(),
        Text::new(count.clone())
            .semantics_identifier("gallery-count")
            .into(),
    ];
    if state.hydrated {
        stage.push(control(env, "gallery.open", OPEN, GalleryAction::Open));
    }
    children.push(
        SemanticsRegion::new(Column {
            children: stage,
            ..Default::default()
        })
        .identifier(STAGE)
        .role(Role::Group)
        .label(env.tr("gallery.title"))
        .into(),
    );
    let thumbs = state
        .photos
        .iter()
        .enumerate()
        .map(|(index, url)| {
            let name = format!("gallery-thumb-{index}");
            let text = format!("{} {}", env.tr("gallery.view"), index + 1);
            let content = Image::network(url).semantic_label(text.clone());
            if state.hydrated {
                Button {
                    id: Some(WidgetId::explicit(&name)),
                    child: Some(content.into()),
                    variant: ButtonVariant::Ghost,
                    padding: Some([tokens.spacing.xs; 4]),
                    on_press: Some(GalleryAction::Select(index).into()),
                    semantics: Some(Semantics {
                        role: Role::Button,
                        label: Some(text),
                        current_item: (state.selected == index)
                            .then_some(fission::core::CurrentItem::True),
                        ..Default::default()
                    }),
                    ..Default::default()
                }
                .semantics_identifier(name)
                .into()
            } else {
                let link = SemanticsRegion::new(content)
                    .identifier(name)
                    .href(format!("{PATH}?photo={}#product-gallery", index + 1))
                    .label(text);
                if state.selected == index {
                    link.current_item(fission::core::CurrentItem::True).into()
                } else {
                    link.into()
                }
            }
        })
        .collect();
    children.push(
        SemanticsRegion::new(Row {
            children: thumbs,
            gap: Some(tokens.spacing.s),
            ..Default::default()
        })
        .identifier("gallery-thumbnails")
        .into(),
    );
    if state.hydrated {
        children.push(
            Row {
                children: vec![
                    control(
                        env,
                        "gallery.previous",
                        "gallery-prev",
                        GalleryAction::Step(-1),
                    ),
                    control(env, "gallery.next", "gallery-next", GalleryAction::Step(1)),
                    control(
                        env,
                        "gallery.copy_link",
                        "gallery-copy-link",
                        GalleryAction::CopyPhotoLink,
                    ),
                ],
                wrap: FlexWrap::Wrap,
                gap: Some(tokens.spacing.s),
                ..Default::default()
            }
            .into(),
        );
        if let Some(copied) = state.copy_status {
            children.push(
                SemanticsRegion::new(Text::new(env.tr(if copied {
                    "gallery.link_copied"
                } else {
                    "gallery.link_copy_failed"
                })))
                .identifier("gallery-copy-status")
                .role(Role::Status)
                .into(),
            );
        }
        if state.photos.len() < PHOTO_COUNT {
            children.push(
                Button {
                    child: Some(
                        Text::new(env.tr(if state.pending {
                            "gallery.loading"
                        } else {
                            "gallery.more"
                        }))
                        .into(),
                    ),
                    disabled: state.pending,
                    variant: ButtonVariant::LinkColor,
                    on_press: Some(GalleryAction::Load.into()),
                    ..Default::default()
                }
                .semantics_identifier("gallery-more")
                .into(),
            );
        }
        if state.failed {
            children.push(Text::new(env.tr("gallery.error")).into());
        }
        let image = Image::network(url).semantic_label(env.tr("product.name"));
        let image = if state.zoom > 1.0 {
            image.width((480.0 * state.zoom) as f32)
        } else {
            image
        };
        let zoomed = SemanticsRegion::new(SemanticsRegion::new(image).identifier(ZOOM_IMAGE))
            .identifier(ZOOM_PANE);
        children.push(
            SemanticsRegion::new(Column {
                children: vec![
                    zoomed.into(),
                    Text::new(count).into(),
                    Row {
                        gap: Some(tokens.spacing.s),
                        wrap: FlexWrap::Wrap,
                        children: vec![
                            control(
                                env,
                                "gallery.previous",
                                "gallery-dialog-prev",
                                GalleryAction::Step(-1),
                            ),
                            control(
                                env,
                                "gallery.next",
                                "gallery-dialog-next",
                                GalleryAction::Step(1),
                            ),
                            control(
                                env,
                                if state.zoom > 1.0 {
                                    "gallery.fit"
                                } else {
                                    "gallery.zoom"
                                },
                                "gallery-zoom",
                                GalleryAction::Zoom,
                            ),
                            control(env, "gallery.close", "gallery-close", GalleryAction::Close),
                        ],
                        ..Default::default()
                    }
                    .into(),
                ],
                gap: Some(tokens.spacing.s),
                ..Default::default()
            })
            .identifier(MODAL)
            .role(Role::Dialog)
            .modal(true)
            .label(env.tr("gallery.title"))
            .into(),
        );
    } else if state.photos.len() < PHOTO_COUNT {
        children.push(
            SemanticsRegion::new(Text::new(env.tr("gallery.more")))
                .href(format!("{PATH}?photos=all#product-gallery"))
                .into(),
        );
    }
    SemanticsRegion::new(Column {
        children,
        gap: Some(tokens.spacing.s),
        ..Default::default()
    })
    .identifier("gallery-content")
    .into()
}

fn control(env: &Env, label: &str, id: &str, action: GalleryAction) -> Widget {
    Button {
        id: Some(WidgetId::explicit(id)),
        child: Some(Text::new(env.tr(label)).into()),
        variant: ButtonVariant::Outline,
        size: fission::theme::ComponentSize::Lg,
        on_press: Some(action.into()),
        ..Default::default()
    }
    .semantics_identifier(id)
    .into()
}

pub fn gallery_entry(input: &str) -> String {
    run_browser_island(GALLERY_ID, input, || {
        let seed = seed(input).unwrap_or_else(|| GallerySeed {
            selected: 0,
            photos: PhotoPage::at(0).photos,
        });
        let keys = ["ArrowLeft", "ArrowRight", "Home", "End", "+", "=", "-", "0"]
            .map(String::from)
            .to_vec();
        BrowserIslandApp::new(
            GALLERY_ID,
            GALLERY_ID,
            GalleryState::new(seed, true),
            Gallery,
        )
        .with_env(storefront_env())
        .with_browser_events([
            BrowserIslandBinding::Key {
                target: "gallery-content".into(),
                keys: keys.clone(),
            },
            BrowserIslandBinding::Key {
                target: MODAL.into(),
                keys,
            },
            BrowserIslandBinding::Point {
                target: MAIN_IMAGE.into(),
            },
            BrowserIslandBinding::Point {
                target: ZOOM_IMAGE.into(),
            },
            BrowserIslandBinding::Swipe {
                target: STAGE.into(),
            },
            BrowserIslandBinding::Swipe {
                target: ZOOM_PANE.into(),
            },
            BrowserIslandBinding::Pinch {
                target: ZOOM_PANE.into(),
            },
            BrowserIslandBinding::DialogClosed {
                target: MODAL.into(),
            },
        ])
        .with_reducers(|registry| {
            registry.register::<GalleryAction, _>(reduce_with!(reduce_gallery));
            registry.register::<BrowserIslandEvent, _>(reduce_with!(reduce_browser_event));
        })
        .with_async(|registry| {
            registry.register_job(PHOTOS, |start, ctx| async move {
                request_json(&format!("/demo/photos?start={start}"), None, ctx).await
            })
        })
    })
}
