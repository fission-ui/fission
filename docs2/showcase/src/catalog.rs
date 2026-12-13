//! Shared by the static page and Web entry point. Listing an example obliges the
//! Web host to handle it in its exhaustive match.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Example {
    Counter,
    Tasks,
    Market,
    Pipeline,
    Projects,
    Scratchpad,
    FieldInspector,
}

impl Example {
    pub const ALL: [Self; 7] = [
        Self::Counter,
        Self::Tasks,
        Self::Market,
        Self::Pipeline,
        Self::Projects,
        Self::Scratchpad,
        Self::FieldInspector,
    ];

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|app| app.slug() == slug)
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Tasks => "todo-design-system",
            Self::Market => "product-browser",
            Self::Pipeline => "interactive-canvas",
            Self::Projects => "store-sqlite",
            Self::Scratchpad => "custom-title-bar",
            Self::FieldInspector => "field-inspector",
        }
    }

    pub fn source(self) -> String {
        format!(
            "https://github.com/fission-ui/fission/tree/main/examples/{}",
            self.slug()
        )
    }

    pub fn command(self) -> String {
        format!(
            "cargo run --manifest-path examples/{}/Cargo.toml",
            self.slug()
        )
    }

    pub fn path(self) -> String {
        format!("/showcase/{}/", self.slug())
    }
}
