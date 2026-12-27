//! Static site shell for Fission.
//!
//! The site shell renders real Fission widget output. Applications and generated
//! content are built into `Widget` trees, lowered to Core IR, and then visited by
//! the HTML renderer. This crate does not provide an HTML-first page model or a
//! replacement router.

mod blog_routes;
mod browser_island;
pub use fission_shell::providers;
/// A host-owned AbortSignal for custom browser operations in module islands.
#[cfg(target_arch = "wasm32")]
pub use fission_shell::web_host::BrowserAbortScope;
mod build;
mod build_support;
mod document;
mod document_config;
mod form;
mod front_matter;
mod html;
mod search;
mod site;
mod tabs;

pub use fission_ir::site_style::{SiteScroll, SiteStyle};

/// Attach typed presentation to a widget's existing HTML element. This
/// keeps native links, buttons, dialogs, scroll targets and form controls
/// in the same place in the accessible tree and in the layout.
pub trait SiteStyleExt: Into<fission_core::ui::Widget> {
    /// Style this element, without creating an extra container.
    fn site_style(self, style: SiteStyle) -> fission_core::ui::Widget {
        self.into().with_site_style(style)
    }
}

impl<T: Into<fission_core::ui::Widget>> SiteStyleExt for T {}

pub use browser_island::{
    run_browser_island, BrowserIslandApp, BrowserIslandAsyncRegistry, BrowserIslandBinding,
    BrowserIslandDom, BrowserIslandDomCommand, BrowserIslandDomError, BrowserIslandEvent,
    BrowserIslandState, BrowserIslandVideoChanged, BROWSER_ISLAND_DOM,
};
pub use build::{
    build_content_site, build_site, check_content_site, check_site, list_content_routes,
    list_site_routes, site_base_css, site_enhancement_js, SiteBuildOptions, SiteBuildReport,
    SiteContentRouteConfig, SiteRouteReport,
};
pub use document::SiteNavLink;
pub use document_config::{DocumentMetadata, DocumentShellConfig, WebFontDelivery};
pub use form::{SiteForm, SiteFormField, SiteFormFieldKind};
#[doc(hidden)]
pub use html::is_html_form_control;
pub use html::{
    generated_stylesheet_href, packaged_font_asset_href, packaged_font_asset_path,
    packaged_font_content_type, packaged_font_css, render_ir_to_html,
    render_ir_to_html_with_styles, theme_variables_css, CodeHighlightingOptions, CssVariableMap,
    HtmlRenderOptions, RenderedHtml, StyleRegistry,
};
pub use site::{
    build_from_cli, ContentTransform, CustomRoute, FissionSite, SiteLocaleContext, SitePageElement,
    SitePageElementFilter, SitePageElementPlacement, SiteRenderContext,
};
pub use tabs::expand_mdx_tabs;
