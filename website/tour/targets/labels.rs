use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::Env;

pub fn environment(locale: &str) -> Env {
    let labels = [
        (
            "quote.title",
            ["Website & mobile app", "Web y aplicación móvil"],
        ),
        ("quote.base", ["£600 base price", "Precio inicial: £600"]),
        (
            "quote.pages",
            ["Pages at £45 each", "Páginas a £45 cada una"],
        ),
        (
            "quote.screens",
            ["Screens at £80 each", "Pantallas a £80 cada una"],
        ),
        ("page.remove", ["Remove page", "Quitar página"]),
        ("page.add", ["Add page", "Añadir página"]),
        ("screen.remove", ["Remove screen", "Quitar pantalla"]),
        ("screen.add", ["Add screen", "Añadir pantalla"]),
        (
            "keys.pages",
            ["Up/down: change pages", "Arriba/abajo: cambiar páginas"],
        ),
        (
            "keys.screens",
            [
                "Left/right: change screens",
                "Izquierda/derecha: cambiar pantallas",
            ],
        ),
        (
            "keys.reset",
            ["R: reset   Q: quit", "R: restablecer   Q: salir"],
        ),
        ("price.original", ["Original quote", "Presupuesto inicial"]),
        (
            "price.signin",
            ["With a sign-in screen", "Con una pantalla de acceso"],
        ),
        ("edit.reset", ["Reset", "Restablecer"]),
    ];
    let mut env = Env::default();
    for (column, language) in ["en-GB", "es-ES"].into_iter().enumerate() {
        env.i18n.add_bundle(TranslationBundle {
            locale: Locale::from(language),
            messages: labels
                .iter()
                .map(|(key, text)| (key.to_string(), text[column].to_string()))
                .collect(),
        });
    }
    env.locale = Locale::from(locale);
    env
}

// Keep the display format separate from the calculation.
pub fn pounds(amount: u32) -> String {
    if amount < 1_000 {
        format!("£{amount}")
    } else {
        format!("£{},{:03}", amount / 1_000, amount % 1_000)
    }
}
