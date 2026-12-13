use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

#[path = "../../../assets/fonts/DejaVuSerif/mod.rs"]
mod typeface;
pub use typeface::FONTS;

mod app;
mod composer;
mod project_row;
mod state;
mod transaction;

pub use app::Projects;
pub use state::{AppState, PrepareDatabase};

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

pub fn environment() -> Env {
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    let mut tokens = env.theme.tokens.clone();
    tokens.typography.font_family_serif = typeface::FAMILY.into();
    let colors = &mut tokens.colors;
    colors.primary = Color {
        r: 173,
        g: 64,
        b: 16,
        a: 255,
    };
    colors.primary_hover = Color {
        r: 144,
        g: 44,
        b: 10,
        a: 255,
    };
    colors.background = Color {
        r: 253,
        g: 250,
        b: 246,
        a: 255,
    };
    colors.text_primary = Color {
        r: 30,
        g: 25,
        b: 20,
        a: 255,
    };
    colors.border = Color {
        r: 215,
        g: 204,
        b: 195,
        a: 255,
    };
    env.theme = Theme::from_tokens(tokens, DesignMode::Light);
    env
}
