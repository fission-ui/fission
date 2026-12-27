mod gallery;
mod model;
mod purchase;
#[cfg(feature = "browser-qa")]
#[path = "../tests/fixture/mod.rs"]
pub mod qualification;
#[cfg(feature = "server")]
mod server;

use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

pub use gallery::gallery_entry;
pub use purchase::purchase_entry;
#[cfg(feature = "server")]
pub use server::storefront_server;

fn storefront_env() -> Env {
    // Both island entries must start in the language selected by the SSR app.
    let mut env = Env {
        locale: Locale::from("en"),
        ..Env::default()
    };
    for (locale, messages) in [
        ("en", include_str!("../i18n/en.json")),
        ("es", include_str!("../i18n/es.json")),
    ] {
        env.i18n.add_bundle(TranslationBundle {
            locale: Locale::from(locale),
            messages: serde_json::from_str(messages).expect("checked-in storefront translations"),
        });
    }
    env
}
