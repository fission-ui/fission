//! Shared note editor. Only the standalone desktop shell owns a window.
use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

mod app;
mod close_confirmation;
mod state;
mod title_bar;
mod window_button;
mod window_buttons;

pub use app::App;
pub use state::{on_close_requested, AppState};

pub fn translation_bundles() -> Vec<TranslationBundle> {
    [
        ("en-US", include_str!("../i18n/en-US.json")),
        ("es-ES", include_str!("../i18n/es-ES.json")),
    ]
    .into_iter()
    .map(|(locale, json)| TranslationBundle {
        locale: Locale::from(locale),
        messages: serde_json::from_str(json).expect("checked-in translations"),
    })
    .collect()
}

#[path = "../../../assets/fonts/DejaVuSerif/mod.rs"]
mod typeface;
pub use typeface::FONTS;

pub fn environment() -> Env {
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    let mut tokens = env.theme.tokens.clone();
    tokens.typography.font_family_serif = typeface::FAMILY.into();
    let colors = &mut tokens.colors;
    colors.background = Color {
        r: 253,
        g: 249,
        b: 241,
        a: 255,
    };
    colors.text_primary = Color {
        r: 9,
        g: 24,
        b: 43,
        a: 255,
    };
    colors.primary = Color {
        r: 5,
        g: 34,
        b: 65,
        a: 255,
    };
    colors.accent = Color {
        r: 247,
        g: 174,
        b: 44,
        a: 255,
    };
    colors.on_primary = Color::WHITE;
    env.theme = Theme::from_tokens(tokens, DesignMode::Light);
    env
}

pub fn initial_note(env: &Env) -> AppState {
    let heading = env.tr("window.heading");
    let note = env.tr("window.body");
    AppState {
        original_heading: heading.clone(),
        original_note: note.clone(),
        heading,
        note,
        ..AppState::default()
    }
}
