use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use fission_core::{
    registry::{VideoRegistration, WebRegistration},
    ui::widgets::text_input::{downcast_text_input_runtime_config, text_input_placeholder},
    MotionDeclaration, MotionDeclarationKind, MotionEasing, MotionExpr, MotionPredicate,
    MotionPropertyId, MotionStartValue, MotionTrack, MotionTransition, MotionValue,
};
use fission_ir::op::{
    decode_inline_widget_marker, AlignItems, BorderSides, BoxShadow, Color, CompositeScalar,
    CornerRadii, EmbedKind, Fill, FlexDirection, FlexWrap, FontStyle, GradientExtend,
    GridPlacement, GridTrack, ImageAlignment, ImageFit, ImageSource, JustifyContent, LayoutOp,
    Length, LineCap, LineJoin, Op, Overflow, PaintOp, RichTextAnnotation, Stroke, TextAlign,
    TextOverflow, TextRun,
};
use fission_ir::{
    semantics::ActionTrigger, CoreIR, CoreNode, PopupKind, Role, SemanticOrientation, Semantics,
    WidgetId,
};
use fission_theme::{DesignMode, PackagedFont, PackagedFontStyle, Theme};
use std::collections::{BTreeMap, HashSet};

use crate::WebFontDelivery;

mod form;
mod layout;
mod motion;
mod paint;
mod path_css;
mod semantics;
mod style;

pub use semantics::is_html_form_control;

#[derive(Clone, Debug)]
/// Document, enhancement, and renderer inputs for semantic HTML lowering.
pub struct HtmlRenderOptions {
    /// BCP 47 language emitted on the root HTML element.
    pub lang: String,
    /// Browser document title.
    pub document_title: String,
    /// Optional meta description.
    pub description: Option<String>,
    /// Optional absolute canonical URL.
    pub canonical_url: Option<String>,
    /// Optional Open Graph site name.
    pub site_name: Option<String>,
    /// Optional favicon URL.
    pub favicon_href: Option<String>,
    /// URL of the generated/shared site stylesheet.
    pub stylesheet_href: String,
    /// CSS class placed on the rendered app root.
    pub root_class: String,
    /// Current public path used to resolve links and current-page state.
    pub current_route_path: String,
    /// CSS custom properties resolved from the active theme.
    pub css_variables: CssVariableMap,
    /// Initially selected light/dark mode when switching is enabled.
    pub default_theme_mode: Option<DesignMode>,
    /// Whether browser theme controls and persistence are enabled.
    pub theme_switching: bool,
    /// Conditional syntax-highlighting asset configuration.
    pub code_highlighting: CodeHighlightingOptions,
    /// Optional browser search-controller script URL.
    pub search_script_href: Option<String>,
    /// SSR endpoint receiving signed server-action form posts.
    pub server_action_post_path: Option<String>,
    /// Signed token indexed by semantic target and action ID.
    pub server_action_tokens: BTreeMap<(WidgetId, u128), String>,
    /// Whether browser-island action attributes are emitted.
    pub browser_action_bindings: bool,
    /// Trusted JSON-LD documents inserted into the page head.
    pub structured_data: Vec<String>,
    /// Trusted markup inserted immediately after opening `<head>`.
    pub head_start_html: Vec<String>,
    /// Trusted markup inserted immediately before closing `</head>`.
    pub head_end_html: Vec<String>,
    /// Trusted markup inserted immediately after opening `<body>`.
    pub body_start_html: Vec<String>,
    /// Trusted markup inserted immediately before closing `</body>`.
    pub body_end_html: Vec<String>,
    /// Build-time motion declarations lowered to CSS.
    pub motion_declarations: Vec<MotionDeclaration>,
    /// Video registrations keyed by lowered semantic node.
    pub video_registrations: BTreeMap<WidgetId, VideoRegistration>,
    /// WebView/iframe registrations keyed by lowered semantic node.
    pub web_registrations: BTreeMap<WidgetId, WebRegistration>,
    /// Font faces embedded by the selected design system.
    pub font_faces: &'static [PackagedFont],
    /// Whether generated node CSS is linked as a content-addressed stylesheet.
    ///
    /// SSR enables this so route-specific rules never accumulate in the shared
    /// stylesheet. Static-site builds reuse one registry and emit one complete
    /// stylesheet after rendering every route.
    pub separate_generated_stylesheet: bool,
}

impl Default for HtmlRenderOptions {
    fn default() -> Self {
        Self {
            lang: "en".to_string(),
            document_title: "Static site".to_string(),
            description: None,
            canonical_url: None,
            site_name: None,
            favicon_href: None,
            stylesheet_href: "/site.css".to_string(),
            root_class: "fission-site-root".to_string(),
            current_route_path: "/".to_string(),
            css_variables: CssVariableMap::default(),
            default_theme_mode: None,
            theme_switching: false,
            code_highlighting: CodeHighlightingOptions::default(),
            search_script_href: None,
            server_action_post_path: None,
            server_action_tokens: BTreeMap::new(),
            browser_action_bindings: false,
            structured_data: Vec::new(),
            head_start_html: Vec::new(),
            head_end_html: Vec::new(),
            body_start_html: Vec::new(),
            body_end_html: Vec::new(),
            motion_declarations: Vec::new(),
            video_registrations: BTreeMap::new(),
            web_registrations: BTreeMap::new(),
            font_faces: &[],
            separate_generated_stylesheet: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// External assets used to highlight code blocks in generated pages.
pub struct CodeHighlightingOptions {
    /// Whether highlighting assets and initialization are emitted.
    pub enabled: bool,
    /// Highlighting theme stylesheet URL.
    pub stylesheet_href: String,
    /// Highlighting JavaScript URL.
    pub script_src: String,
}

impl Default for CodeHighlightingOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            stylesheet_href:
                "https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.11.1/styles/github-dark.min.css"
                    .to_string(),
            script_src:
                "https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.11.1/highlight.min.js"
                    .to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// HTML and CSS products of lowering one Core IR document.
pub struct RenderedHtml {
    /// Complete standalone HTML document.
    pub html: String,
    /// Rendered app-root fragment without surrounding document chrome.
    pub body_html: String,
    /// Deduplicated CSS generated while rendering.
    pub css: String,
    /// Content-addressed stylesheet URL when generated CSS is emitted separately.
    pub generated_stylesheet_href: Option<String>,
}

/// Validates and lowers Core IR using a fresh style registry.
pub fn render_ir_to_html(ir: &CoreIR, options: &HtmlRenderOptions) -> Result<RenderedHtml> {
    let mut registry = StyleRegistry::default();
    render_ir_to_html_with_styles(ir, options, &mut registry)
}

/// Lowers Core IR while reusing `styles` to deduplicate CSS across routes.
pub fn render_ir_to_html_with_styles(
    ir: &CoreIR,
    options: &HtmlRenderOptions,
    styles: &mut StyleRegistry,
) -> Result<RenderedHtml> {
    let (body_html, has_code_blocks) = render_ir_fragment(ir, options, styles, None)?;
    let css = styles.to_css();
    let generated_stylesheet_href = (options.separate_generated_stylesheet && !css.is_empty())
        .then(|| generated_stylesheet_href(&css));
    let html = render_document(
        &body_html,
        options,
        has_code_blocks,
        generated_stylesheet_href.as_deref(),
    );
    Ok(RenderedHtml {
        html,
        body_html,
        css,
        generated_stylesheet_href,
    })
}

pub(crate) fn render_ir_fragment(
    ir: &CoreIR,
    options: &HtmlRenderOptions,
    styles: &mut StyleRegistry,
    text_targets: Option<&mut HashSet<WidgetId>>,
) -> Result<(String, bool)> {
    validate_static_ir(
        ir,
        options.server_action_post_path.is_some() || options.browser_action_bindings,
    )?;
    let root = ir
        .root
        .ok_or_else(|| anyhow!("site render failed: Core IR has no root node"))?;
    let mut renderer = HtmlRenderer {
        ir,
        options,
        styles,
        has_code_blocks: false,
        text_targets,
    };
    renderer.register_interaction_motion_styles();
    let body = renderer.render_node(root)?;
    let has_code_blocks = renderer.has_code_blocks;
    let direction_attr = match ir.layout_direction {
        fission_ir::LayoutDirection::LeftToRight => "",
        fission_ir::LayoutDirection::RightToLeft => " dir=\"rtl\"",
    };
    let body_html = format!(
        "<div class=\"{}\"{direction_attr}>{body}</div>",
        escape_attr(&options.root_class)
    );
    Ok((body_html, has_code_blocks))
}

/// Returns the relative, content-addressed URL used by generated font CSS.
pub fn packaged_font_asset_href(font: &PackagedFont) -> String {
    format!(
        "__fission/fonts/{:016x}.{}",
        stable_hash(font.data),
        font_extension(font.format)
    )
}

/// Returns an absolute request path for a packaged font asset.
pub fn packaged_font_asset_path(font: &PackagedFont) -> String {
    format!("/{}", packaged_font_asset_href(font))
}

/// Returns the MIME type served for a packaged font asset.
pub fn packaged_font_content_type(font: &PackagedFont) -> &'static str {
    match font_extension(font.format) {
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

/// Generates one `@font-face` rule when packaged-font delivery is enabled.
pub fn packaged_font_css(font: &PackagedFont, delivery: WebFontDelivery) -> Option<String> {
    let style = match font.style {
        PackagedFontStyle::Normal => "normal",
        PackagedFontStyle::Italic => "italic",
        PackagedFontStyle::Oblique => "oblique",
    };
    let axes = if font.axes.is_empty() {
        String::new()
    } else {
        let settings = font
            .axes
            .iter()
            .map(|axis| {
                let tag = String::from_utf8_lossy(&axis.tag);
                format!("'{}' {}", escape_attr(&tag), axis.value)
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("font-variation-settings:{settings};")
    };
    let source = match delivery {
        WebFontDelivery::None => return None,
        WebFontDelivery::External => packaged_font_asset_href(font),
        WebFontDelivery::Inline => format!(
            "data:{};base64,{}",
            packaged_font_content_type(font),
            BASE64_STANDARD.encode(font.data)
        ),
    };
    Some(format!(
        "@font-face{{font-family:'{}';font-style:{style};font-weight:{};font-display:swap;{axes}src:url('{}') format('{}')}}",
        escape_attr(font.family),
        font.weight,
        escape_attr(&source),
        escape_attr(font.format),
    ))
}

fn font_extension(format: &str) -> &'static str {
    match format.to_ascii_lowercase().as_str() {
        "woff2" => "woff2",
        "woff" => "woff",
        "opentype" | "otf" => "otf",
        "truetype" | "ttf" => "ttf",
        _ => "bin",
    }
}

/// Returns the content-addressed URL for generated route CSS.
pub fn generated_stylesheet_href(css: &str) -> String {
    format!("/__fission/styles/{:016x}.css", stable_hash(css.as_bytes()))
}

fn render_document(
    body_html: &str,
    options: &HtmlRenderOptions,
    has_code_blocks: bool,
    generated_stylesheet_href: Option<&str>,
) -> String {
    let head_start_html = raw_page_elements(&options.head_start_html, 4);
    let head_end_html = raw_page_elements(&options.head_end_html, 4);
    let body_start_html = raw_page_elements(&options.body_start_html, 4);
    let body_end_html = raw_page_elements(&options.body_end_html, 4);
    let mut metadata = String::new();
    if let Some(value) = options.description.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta name=\"description\" content=\"{}\">",
            escape_attr(value)
        ));
    }
    if let Some(canonical) = options.canonical_url.as_ref() {
        metadata.push_str(&format!(
            "\n    <link rel=\"canonical\" href=\"{}\">",
            escape_attr(canonical)
        ));
    }
    metadata.push_str(&format!(
        "\n    <meta property=\"og:title\" content=\"{}\">",
        escape_attr(&options.document_title)
    ));
    if let Some(value) = options.description.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta property=\"og:description\" content=\"{}\">",
            escape_attr(value)
        ));
    }
    metadata.push_str("\n    <meta property=\"og:type\" content=\"website\">");
    if let Some(canonical) = options.canonical_url.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta property=\"og:url\" content=\"{}\">",
            escape_attr(canonical)
        ));
    }
    if let Some(site_name) = options.site_name.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta property=\"og:site_name\" content=\"{}\">",
            escape_attr(site_name)
        ));
    }
    metadata.push_str(&format!(
        "\n    <meta property=\"og:locale\" content=\"{}\">",
        escape_attr(&options.lang.replace('-', "_"))
    ));
    metadata.push_str("\n    <meta name=\"robots\" content=\"index,follow\">");
    if let Some(site_name) = options.site_name.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta name=\"application-name\" content=\"{}\">",
            escape_attr(site_name)
        ));
    }
    metadata.push_str("\n    <meta name=\"twitter:card\" content=\"summary_large_image\">");
    metadata.push_str(&format!(
        "\n    <meta name=\"twitter:title\" content=\"{}\">",
        escape_attr(&options.document_title)
    ));
    if let Some(value) = options.description.as_ref() {
        metadata.push_str(&format!(
            "\n    <meta name=\"twitter:description\" content=\"{}\">",
            escape_attr(value)
        ));
    }
    for json in &options.structured_data {
        metadata.push_str("\n    <script type=\"application/ld+json\">");
        metadata.push_str(&escape_script_data(json));
        metadata.push_str("</script>");
    }
    if let Some(favicon) = options.favicon_href.as_ref() {
        metadata.push_str(&favicon_link_tags(favicon));
    }
    let theme_attr = options
        .default_theme_mode
        .map(|mode| {
            let mode = match mode {
                DesignMode::Light => "light",
                DesignMode::Dark => "dark",
            };
            format!(" data-theme=\"{mode}\"")
        })
        .unwrap_or_default();
    let code_highlighting_assets = code_highlighting_assets(options, has_code_blocks);
    let search_script = search_script(options);
    let enhancement_script = site_enhancement_script(options);
    let generated_stylesheet = generated_stylesheet_href
        .map(|href| {
            format!(
                "\n    <link rel=\"stylesheet\" href=\"{}\">",
                escape_attr(href)
            )
        })
        .unwrap_or_default();
    format!(
        "<!doctype html>\n<html lang=\"{}\"{theme_attr}>\n  <head>{head_start_html}\n    <meta charset=\"utf-8\">\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">{metadata}\n    <title>{}</title>\n    <link rel=\"stylesheet\" href=\"{}\">{generated_stylesheet}{code_highlighting_assets}{search_script}{enhancement_script}{head_end_html}\n  </head>\n  <body>{body_start_html}\n    {body_html}{body_end_html}\n  </body>\n</html>\n",
        escape_attr(&options.lang),
        escape_text(&options.document_title),
        escape_attr(&options.stylesheet_href)
    )
}

fn raw_page_elements(elements: &[String], indent_spaces: usize) -> String {
    if elements.is_empty() {
        return String::new();
    }
    let indent = " ".repeat(indent_spaces);
    let mut out = String::new();
    for element in elements {
        out.push('\n');
        for line in element.trim().lines() {
            out.push_str(&indent);
            out.push_str(line);
            out.push('\n');
        }
        if out.ends_with('\n') {
            out.pop();
        }
    }
    out
}

fn favicon_link_tags(href: &str) -> String {
    let mime = favicon_mime_type(href);
    format!(
        "\n    <link rel=\"icon\" href=\"{}\" type=\"{}\">\n    <link rel=\"shortcut icon\" href=\"{}\" type=\"{}\">",
        escape_attr(href),
        mime,
        escape_attr(href),
        mime,
    )
}

fn favicon_mime_type(href: &str) -> &'static str {
    let path = href.split(['#', '?']).next().unwrap_or(href);
    match path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
    {
        Some(extension) if extension == "svg" => "image/svg+xml",
        Some(extension) if extension == "png" => "image/png",
        Some(extension) if extension == "jpg" || extension == "jpeg" => "image/jpeg",
        Some(extension) if extension == "webp" => "image/webp",
        Some(extension) if extension == "ico" => "image/x-icon",
        _ => "image/x-icon",
    }
}

fn code_highlighting_assets(options: &HtmlRenderOptions, has_code_blocks: bool) -> String {
    if !has_code_blocks || !options.code_highlighting.enabled {
        return String::new();
    }
    format!(
        "\n    <link rel=\"stylesheet\" href=\"{}\">\n    <script defer src=\"{}\"></script>\n    <script>document.addEventListener('DOMContentLoaded',function(){{if(window.hljs){{window.hljs.highlightAll();}}}});</script>",
        escape_attr(&options.code_highlighting.stylesheet_href),
        escape_attr(&options.code_highlighting.script_src),
    )
}

fn escape_script_data(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len() + 1);
    let mut index = 0;
    while index < bytes.len() {
        let is_script_end = index + 8 <= bytes.len()
            && bytes[index] == b'<'
            && bytes[index + 1] == b'/'
            && is_case_insensitive_eq(&bytes[index + 2..index + 8], b"script");
        if is_script_end {
            out.push_str("<\\/script");
            index += 8;
            continue;
        }
        let ch = value[index..]
            .chars()
            .next()
            .expect("non-empty string slice has first char");
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn is_case_insensitive_eq(value: &[u8], target: &[u8]) -> bool {
    value.len() == target.len()
        && value
            .iter()
            .zip(target.iter())
            .all(|(left, right)| left.to_ascii_lowercase() == right.to_ascii_lowercase())
}

fn search_script(options: &HtmlRenderOptions) -> String {
    options
        .search_script_href
        .as_ref()
        .map(|href| {
            format!(
                "\n    <script defer src=\"{}\"></script>",
                escape_attr(href)
            )
        })
        .unwrap_or_default()
}

fn site_enhancement_script(options: &HtmlRenderOptions) -> String {
    let src = site_enhancement_script_href(&options.stylesheet_href);
    let script = format!(
        "\n    <script defer src=\"{}\"></script>",
        escape_attr(&src)
    );
    if !options.theme_switching {
        return script;
    }
    format!(
        "\n    <script>(function(){{var d=document.documentElement;d.classList.add('fission-site-js');var k='fission-site-theme';try{{var s=localStorage.getItem(k);if(s){{d.dataset.theme=s;}}}}catch(_){{}}document.addEventListener('click',function(e){{var b=e.target.closest('[data-fission-theme-toggle]');if(!b)return;var n=d.dataset.theme==='dark'?'light':'dark';d.dataset.theme=n;try{{localStorage.setItem(k,n);}}catch(_){{}}}});}}());</script>{script}"
    )
}

fn site_enhancement_script_href(stylesheet_href: &str) -> String {
    stylesheet_href
        .strip_suffix("site.css")
        .map(|prefix| format!("{prefix}site-enhancement.js"))
        .unwrap_or_else(|| "site-enhancement.js".to_string())
}

#[derive(Clone, Debug, Default, PartialEq)]
/// Deterministic CSS custom-property lookup resolved from a Fission theme.
pub struct CssVariableMap {
    color_vars: Vec<(Color, &'static str)>,
    font_vars: Vec<(String, &'static str)>,
}

impl CssVariableMap {
    /// Builds color and font variable mappings from `theme`.
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            color_vars: theme_color_vars(theme)
                .into_iter()
                .map(|(name, color)| (color, name))
                .collect(),
            font_vars: theme_font_vars(theme)
                .into_iter()
                .map(|(name, family)| (family.to_string(), name))
                .collect(),
        }
    }

    fn color_var(&self, color: Color) -> Option<&'static str> {
        self.color_vars
            .iter()
            .find_map(|(candidate, name)| (*candidate == color).then_some(*name))
    }

    fn font_var(&self, family: &str) -> Option<&'static str> {
        self.font_vars
            .iter()
            .find_map(|(candidate, name)| (candidate == family).then_some(*name))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// Deduplicates normalized declaration sets into stable generated classes.
pub struct StyleRegistry {
    style_to_class: BTreeMap<String, String>,
    class_to_style: BTreeMap<String, String>,
    raw_rules: BTreeMap<String, String>,
}

impl StyleRegistry {
    /// Returns a stable class for `style`, creating it if needed. Empty
    /// declaration sets return `None`.
    pub fn class_for(&mut self, style: Vec<String>) -> Option<String> {
        let style = normalize_style(style)?;
        if let Some(class_name) = self.style_to_class.get(&style) {
            return Some(class_name.clone());
        }
        let base = format!("fs_{:016x}", stable_hash(style.as_bytes()));
        let mut class_name = base.clone();
        let mut suffix = 2usize;
        while self
            .class_to_style
            .get(&class_name)
            .is_some_and(|existing| existing != &style)
        {
            class_name = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.style_to_class
            .insert(style.clone(), class_name.clone());
        self.class_to_style.insert(class_name.clone(), style);
        Some(class_name)
    }

    /// Serializes generated classes and raw rules in deterministic order.
    pub fn to_css(&self) -> String {
        let mut out = String::new();
        for (class_name, style) in &self.class_to_style {
            out.push('.');
            out.push_str(class_name);
            out.push('{');
            out.push_str(style);
            out.push_str("}\n");
        }
        for rule in self.raw_rules.values() {
            out.push_str(rule);
            if !rule.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    /// Registers a complete trusted CSS rule under a deterministic dedup key.
    pub fn raw_rule(&mut self, key: impl Into<String>, rule: impl Into<String>) {
        self.raw_rules.insert(key.into(), rule.into());
    }

    // Widget ids repeat between pages and between independent island mounts.
    // Scope generated selector rules by their contents, just like class_for.
    // Templates here are generated from typed values, never application markup.
    fn scoped_rules(&mut self, rules: String) -> String {
        let class = format!("fs_rules_{:016x}", stable_hash(rules.as_bytes()));
        self.raw_rules
            .entry(class.clone())
            .or_insert_with(|| rules.replace('&', &format!(".{class}")));
        class
    }
}

/// Serializes `theme` as CSS custom properties beneath `selector`.
pub fn theme_variables_css(selector: &str, theme: &Theme) -> String {
    let mut out = String::new();
    out.push_str(selector);
    out.push_str("{\n");
    for (name, color) in theme_color_vars(theme) {
        out.push_str("  --fs-color-");
        out.push_str(name);
        out.push(':');
        out.push_str(&raw_color_css(color));
        out.push_str(";\n");
    }
    for (name, family) in theme_font_vars(theme) {
        out.push_str("  --fs-font-");
        out.push_str(name);
        out.push(':');
        out.push_str(family);
        out.push_str(";\n");
    }
    out.push_str("}\n");
    out
}

fn theme_color_vars(theme: &Theme) -> Vec<(&'static str, Color)> {
    let colors = &theme.tokens.colors;
    vec![
        ("primary", colors.primary),
        ("on-primary", colors.on_primary),
        ("primary-hover", colors.primary_hover),
        ("primary-subtle", colors.primary_subtle),
        ("secondary", colors.secondary),
        ("on-secondary", colors.on_secondary),
        ("surface", colors.surface),
        ("on-surface", colors.on_surface),
        ("surface-raised", colors.surface_raised),
        ("surface-sunken", colors.surface_sunken),
        ("background", colors.background),
        ("on-background", colors.on_background),
        ("error", colors.error),
        ("on-error", colors.on_error),
        ("success", colors.success),
        ("warning", colors.warning),
        ("info", colors.info),
        ("border", colors.border),
        ("border-strong", colors.border_strong),
        ("divider", colors.divider),
        ("text-primary", colors.text_primary),
        ("text-secondary", colors.text_secondary),
        ("text-muted", colors.text_muted),
        ("text-link", colors.text_link),
        ("heading", colors.heading),
        ("focus-ring", colors.focus_ring),
    ]
}

fn theme_font_vars(theme: &Theme) -> Vec<(&'static str, &str)> {
    let typography = &theme.tokens.typography;
    vec![
        ("sans", &typography.font_family_sans),
        ("serif", &typography.font_family_serif),
        ("mono", &typography.font_family_mono),
    ]
}

fn normalize_style(style: Vec<String>) -> Option<String> {
    let mut by_property = BTreeMap::new();
    let mut unkeyed = Vec::new();
    for entry in style {
        let entry = entry.trim().trim_end_matches(';').to_string();
        if entry.is_empty() {
            continue;
        }
        if let Some((property, _)) = entry.split_once(':') {
            // Preserve renderer precedence by letting later declarations for the
            // same CSS property win before sorting the canonical rule.
            by_property.insert(property.trim().to_string(), entry);
        } else {
            unkeyed.push(entry);
        }
    }
    let mut style = by_property.into_values().collect::<Vec<_>>();
    unkeyed.sort();
    unkeyed.dedup();
    style.extend(unkeyed);
    if style.is_empty() {
        return None;
    }
    Some(style.join(";"))
}

fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn validate_static_ir(ir: &CoreIR, allow_server_actions: bool) -> Result<()> {
    for node in ir.nodes.values() {
        if fission_core::hit_test::is_interaction_inert(ir, node.id) {
            continue;
        }
        match &node.op {
            Op::Semantics(semantics) => {
                if semantics.hyperlink.is_none()
                    && !semantics.actions.entries.is_empty()
                    && !allow_server_actions
                {
                    bail!(
                        "static site renderer cannot lower interactive actions on node {}; use a web target or add explicit static enhancement support",
                        node.id
                    );
                }
            }
            _ => {}
        }
    }
    Ok(())
}

struct HtmlRenderer<'a> {
    ir: &'a CoreIR,
    options: &'a HtmlRenderOptions,
    styles: &'a mut StyleRegistry,
    has_code_blocks: bool,
    text_targets: Option<&'a mut HashSet<WidgetId>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum InteractionPseudo {
    Hover,
    Focused,
    Pressed,
}

impl InteractionPseudo {
    fn selector(self) -> &'static str {
        match self {
            Self::Hover => ":hover",
            Self::Focused => ":focus-visible",
            Self::Pressed => ":active",
        }
    }

    fn matches(self, predicate: &MotionPredicate) -> bool {
        matches!(
            (self, predicate),
            (Self::Hover, MotionPredicate::Hovered(_))
                | (Self::Focused, MotionPredicate::Focused(_))
                | (Self::Pressed, MotionPredicate::Pressed(_))
        )
    }
}

impl HtmlRenderer<'_> {
    fn render_node(&mut self, node_id: WidgetId) -> Result<String> {
        let node = self
            .ir
            .nodes
            .get(&node_id)
            .ok_or_else(|| anyhow!("site render failed: missing IR node {node_id}"))?;
        match &node.op {
            Op::Structural(fission_ir::StructuralOp::PointerTransparent { .. }) => self
                .render_element(
                    "div",
                    node,
                    "fission-site-node fission-site-pointer-transparent",
                    vec!["pointer-events:none".to_string()],
                ),
            Op::Structural(fission_ir::StructuralOp::InteractionInert { .. }) => self
                .render_element_with_attrs(
                    "div",
                    node,
                    node.id,
                    "fission-site-node fission-site-interaction-inert",
                    vec!["pointer-events:none".to_string()],
                    " aria-hidden=\"true\" inert",
                ),
            Op::Structural(_) => self.render_element("div", node, "fission-site-node", Vec::new()),
            Op::Layout(layout) => self.render_layout(node, layout),
            Op::Paint(paint) => self.render_paint(node, paint),
            Op::Semantics(_) => self.render_semantics(node),
        }
    }

    fn render_children(
        &mut self,
        children: &[WidgetId],
        skip: &HashSet<WidgetId>,
    ) -> Result<String> {
        let mut out = String::new();
        for child in children {
            if skip.contains(child) {
                continue;
            }
            out.push_str(&self.render_node(*child)?);
        }
        Ok(out)
    }

    fn render_element(
        &mut self,
        tag: &str,
        node: &CoreNode,
        class_name: &str,
        style: Vec<String>,
    ) -> Result<String> {
        self.render_element_with_attrs(tag, node, node.id, class_name, style, "")
    }

    fn render_element_with_attrs(
        &mut self,
        tag: &str,
        node: &CoreNode,
        rendered_node_id: WidgetId,
        class_name: &str,
        mut style: Vec<String>,
        attrs: &str,
    ) -> Result<String> {
        let mut skip = HashSet::new();
        style.extend(self.coalesced_paint_style(node, &mut skip)?);
        let (composite_style, animated) = self.composite_style(node);
        style.extend(composite_style);
        let (motion_style, node_motion_animated) = self.node_motion_style(node.id);
        style.extend(motion_style);
        let children = self.render_children(&node.children, &skip)?;
        let class_name = if animated || node_motion_animated {
            format!("{class_name} fission-site-animated")
        } else {
            class_name.to_string()
        };
        let mut class_name = self.class_name(&class_name, style);
        let extra = if rendered_node_id == node.id {
            self.site_class(node.id)
        } else {
            self.list_site_class(node.id, rendered_node_id)
        };
        class_name.push_str(&extra);
        Ok(format!(
            "<{tag} class=\"{}\"{attrs} data-fission-node=\"{rendered_node_id}\">{children}</{tag}>",
            escape_attr(&class_name),
        ))
    }

    fn stretches_auto_width_content_child(&self, node: &CoreNode) -> bool {
        if self.parent_uses_intrinsic_inline_sizing(node) {
            return false;
        }

        let mut content_children = node
            .children
            .iter()
            .filter_map(|child_id| self.ir.nodes.get(child_id))
            .filter(|child| !is_coalesced_paint_child(child));
        let Some(child) = content_children.next() else {
            return false;
        };

        content_children.next().is_none() && !site_node_has_explicit_width(child)
    }

    fn parent_uses_intrinsic_inline_sizing(&self, node: &CoreNode) -> bool {
        let Some(parent) = node
            .parent
            .and_then(|parent_id| self.ir.nodes.get(&parent_id))
        else {
            return false;
        };
        let Op::Semantics(semantics) = &parent.op else {
            return false;
        };

        matches!(semantics.role, Role::Button | Role::Link | Role::MenuItem)
            || semantics
                .actions
                .entries
                .iter()
                .any(|entry| entry.trigger == ActionTrigger::Default)
            || semantics.identifier.as_deref().is_some_and(|identifier| {
                identifier.starts_with("site-link:")
                    || identifier.starts_with("site-route:")
                    || identifier.starts_with("site-heading:")
                    || identifier.starts_with("site-client-action:")
                    || identifier.starts_with("markdown-link:")
                    || matches!(
                        identifier,
                        "site-theme-toggle" | "site-search-trigger" | "site-sidebar-toggle"
                    )
            })
    }

    fn class_name(&mut self, base: &str, style: Vec<String>) -> String {
        if let Some(generated) = self.styles.class_for(style) {
            format!("{base} {generated}")
        } else {
            base.to_string()
        }
    }

    fn resolve_asset_src(&self, source: &str) -> String {
        if source.starts_with('/') {
            relative_href_for_route(&self.options.current_route_path, source)
        } else {
            source.to_string()
        }
    }

    fn resolve_image_src(&self, source: &ImageSource) -> String {
        match source {
            ImageSource::Asset { path } | ImageSource::File { path } => {
                self.resolve_asset_src(path)
            }
            ImageSource::Network { url, .. } => url.clone(),
            ImageSource::Memory { bytes, mime_type } => format!(
                "data:{};base64,{}",
                mime_type.as_deref().unwrap_or("application/octet-stream"),
                BASE64_STANDARD.encode(bytes)
            ),
            ImageSource::SvgText { content } => {
                format!(
                    "data:image/svg+xml;base64,{}",
                    BASE64_STANDARD.encode(content)
                )
            }
        }
    }
}

fn html_autocomplete(semantics: &Semantics) -> String {
    let mut tokens = Vec::new();
    if let Some(group) = semantics.autofill_group.as_deref() {
        let normalized = group
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' {
                    ch
                } else {
                    '-'
                }
            })
            .collect::<String>();
        if !normalized.is_empty() {
            tokens.push(format!("section-{normalized}"));
        }
    }
    tokens.extend(semantics.autofill_hints.iter().cloned());
    tokens.join(" ")
}

fn markdown_heading_tag(identifier: &str) -> Option<&'static str> {
    let level = identifier
        .strip_prefix("markdown-heading-")?
        .split_once(':')
        .map(|(level, _)| level)
        .unwrap_or_else(|| identifier.strip_prefix("markdown-heading-").unwrap_or(""));
    match level {
        "1" => Some("h1"),
        "2" => Some("h2"),
        "3" => Some("h3"),
        "4" => Some("h4"),
        "5" => Some("h5"),
        "6" => Some("h6"),
        _ => None,
    }
}

fn markdown_heading_anchor(identifier: &str) -> Option<&str> {
    identifier
        .strip_prefix("markdown-heading-")?
        .split_once(':')
        .map(|(_, anchor)| anchor)
        .filter(|anchor| !anchor.is_empty())
}

fn code_language_class(language: &str) -> Option<String> {
    let mut class = String::new();
    for ch in language.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            class.push(ch.to_ascii_lowercase());
        }
    }
    (!class.is_empty()).then_some(class)
}

fn relative_href_for_route(current_route_path: &str, target: &str) -> String {
    let suffix_start = target
        .find('#')
        .or_else(|| target.find('?'))
        .unwrap_or(target.len());
    let (path, suffix) = target.split_at(suffix_start);
    let depth = current_route_path
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .count();
    let prefix = "../".repeat(depth);
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty() {
        if prefix.is_empty() {
            format!("./{suffix}")
        } else {
            format!("{prefix}{suffix}")
        }
    } else {
        format!("{prefix}{trimmed}{suffix}")
    }
}

fn site_semantic_class(identifier: &str) -> String {
    let base = identifier.split(':').next().unwrap_or(identifier);
    let suffix = base
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch
            } else {
                '-'
            }
        })
        .collect::<String>();
    format!("fission-{suffix}")
}

fn site_semantic_element(identifier: &str) -> (&'static str, Option<&str>) {
    match identifier {
        "site-header" => return ("header", None),
        "site-main" => return ("main", None),
        "site-navigation" => return ("nav", None),
        "site-footer" => return ("footer", None),
        "site-aside" => return ("aside", None),
        "site-address" => return ("address", None),
        _ => {}
    }
    if let Some(anchor) = identifier
        .strip_prefix("site-section:")
        .filter(|anchor| !anchor.is_empty())
    {
        return ("section", Some(anchor));
    }
    if let Some(anchor) = identifier
        .strip_prefix("site-anchor:")
        .filter(|anchor| !anchor.is_empty())
    {
        return ("div", Some(anchor));
    }
    for (prefix, tag) in [
        ("site-heading-1:", "h1"),
        ("site-heading-2:", "h2"),
        ("site-heading-3:", "h3"),
        ("site-heading-4:", "h4"),
        ("site-heading-5:", "h5"),
        ("site-heading-6:", "h6"),
    ] {
        if let Some(anchor) = identifier
            .strip_prefix(prefix)
            .filter(|anchor| !anchor.is_empty())
        {
            return (tag, Some(anchor));
        }
    }
    ("div", None)
}

fn is_site_heading_identifier(identifier: &str) -> bool {
    [
        "site-heading-1:",
        "site-heading-2:",
        "site-heading-3:",
        "site-heading-4:",
        "site-heading-5:",
        "site-heading-6:",
    ]
    .iter()
    .any(|prefix| identifier.starts_with(prefix))
}

fn site_link_is_current_page(target: &str, current_route_path: &str) -> bool {
    if target.starts_with('#')
        || target.starts_with("mailto:")
        || target.starts_with("tel:")
        || is_external_web_link(target)
    {
        return false;
    }
    let target = target.split(['?', '#']).next().unwrap_or(target);
    if !target.starts_with('/') {
        return false;
    }
    normalize_route_for_comparison(target) == normalize_route_for_comparison(current_route_path)
}

fn is_external_web_link(target: &str) -> bool {
    if target.starts_with("//") {
        return true;
    }
    target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

fn normalize_route_for_comparison(path: &str) -> &str {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }
}

fn site_node_has_explicit_width(node: &CoreNode) -> bool {
    match &node.op {
        Op::Layout(LayoutOp::Box {
            width, max_width, ..
        })
        | Op::Layout(LayoutOp::Scroll {
            width, max_width, ..
        }) => width.is_some() || max_width.is_some(),
        Op::Layout(LayoutOp::StyledBox { style, .. }) => {
            style.width.is_some() || style.max_width.is_some()
        }
        Op::Layout(LayoutOp::Embed { width, .. }) => width.is_some(),
        _ => false,
    }
}

fn is_coalesced_paint_child(node: &CoreNode) -> bool {
    matches!(node.op, Op::Paint(PaintOp::DrawRect { .. }))
}

fn site_semantic_data_attrs(identifier: &str) -> String {
    if let Some(rest) = identifier.strip_prefix("site-sidebar-item:") {
        let mut parts = rest.split(':');
        let level = parts.next().unwrap_or("0");
        let active = parts.next().unwrap_or("false");
        let group = parts.next().unwrap_or("false");
        let index = parts.next().unwrap_or("0");
        return format!(
            " data-fission-site-sidebar-level=\"{}\" data-fission-site-sidebar-active=\"{}\" data-fission-site-sidebar-group=\"{}\" data-fission-site-sidebar-index=\"{}\"",
            escape_attr(level),
            escape_attr(active),
            escape_attr(group),
            escape_attr(index)
        );
    }
    if let Some(rest) = identifier.strip_prefix("site-nav-item:") {
        let mut parts = rest.split(':');
        let depth = parts.next().unwrap_or("0");
        let has_children = parts.next().unwrap_or("false");
        let index = parts.next().unwrap_or("0");
        return format!(
            " data-fission-site-nav-depth=\"{}\" data-fission-site-nav-has-children=\"{}\" data-fission-site-nav-index=\"{}\"",
            escape_attr(depth),
            escape_attr(has_children),
            escape_attr(index)
        );
    }
    if let Some(rest) = identifier.strip_prefix("site-nav-menu:") {
        let mut parts = rest.split(':');
        let depth = parts.next().unwrap_or("0");
        let count = parts.next().unwrap_or("0");
        return format!(
            " data-fission-site-nav-menu-depth=\"{}\" data-fission-site-nav-menu-count=\"{}\"",
            escape_attr(depth),
            escape_attr(count)
        );
    }
    if let Some(rest) = identifier.strip_prefix("site-nav-label:") {
        let mut parts = rest.split(':');
        let depth = parts.next().unwrap_or("0");
        let has_children = parts.next().unwrap_or("false");
        let index = parts.next().unwrap_or("0");
        return format!(
            " data-fission-site-nav-label-depth=\"{}\" data-fission-site-nav-label-has-children=\"{}\" data-fission-site-nav-label-index=\"{}\"",
            escape_attr(depth),
            escape_attr(has_children),
            escape_attr(index)
        );
    }
    String::new()
}

fn push_box_constraints(
    style: &mut Vec<String>,
    width: Option<f32>,
    height: Option<f32>,
    min_width: Option<f32>,
    max_width: Option<f32>,
    min_height: Option<f32>,
    max_height: Option<f32>,
) {
    push_optional_px(style, "width", width);
    push_optional_px(style, "height", height);
    push_optional_px(style, "min-width", min_width);
    push_optional_px(style, "max-width", max_width);
    push_optional_px(style, "min-height", min_height);
    push_optional_px(style, "max-height", max_height);
}

fn push_length_property(style: &mut Vec<String>, property: &str, value: Option<&Length>) {
    if let Some(value) = value {
        style.push(format!("{property}:{}", length_css(value)));
    }
}

fn length_css(length: &Length) -> String {
    match length {
        Length::Points(value) => format!("{}px", px(*value)),
        Length::Percent(value) => format!("{}%", px(*value)),
        Length::ViewportWidth(value) => format!("{}vw", px(*value)),
        Length::ViewportHeight(value) => format!("{}vh", px(*value)),
        Length::DynamicViewportHeight(value) => format!("{}dvh", px(*value)),
        Length::RootEm(value) => format!("{}rem", px(*value)),
        Length::Add(left, right) => format!("calc({} + {})", length_css(left), length_css(right)),
        Length::Subtract(left, right) => {
            format!("calc({} - {})", length_css(left), length_css(right))
        }
        Length::Min(values) => format!(
            "min({})",
            values.iter().map(length_css).collect::<Vec<_>>().join(", ")
        ),
        Length::Max(values) => format!(
            "max({})",
            values.iter().map(length_css).collect::<Vec<_>>().join(", ")
        ),
        Length::Clamp {
            min,
            preferred,
            max,
        } => format!(
            "clamp({}, {}, {})",
            length_css(min),
            length_css(preferred),
            length_css(max)
        ),
        Length::FitContent(Some(limit)) => format!("fit-content({})", length_css(limit)),
        Length::FitContent(None) => "fit-content".into(),
        Length::MinContent => "min-content".into(),
        Length::MaxContent => "max-content".into(),
        Length::Auto => "auto".into(),
    }
}

fn push_padding(style: &mut Vec<String>, padding: [f32; 4]) {
    if padding.iter().any(|value| *value != 0.0) {
        style.push(format!(
            "padding:{}px {}px {}px {}px",
            px(padding[2]),
            px(padding[1]),
            px(padding[3]),
            px(padding[0])
        ));
    }
}

fn push_flex_item(style: &mut Vec<String>, flex_grow: f32, flex_shrink: f32) {
    if flex_grow != 0.0 {
        style.push(format!("flex-grow:{flex_grow}"));
    }
    if (flex_shrink - 1.0).abs() > f32::EPSILON {
        style.push(format!("flex-shrink:{flex_shrink}"));
    }
}

fn push_optional_px(style: &mut Vec<String>, name: &str, value: Option<f32>) {
    if let Some(value) = value {
        style.push(format!("{name}:{}px", px(value)));
    }
}

fn push_grid_placement(style: &mut Vec<String>, name: &str, value: GridPlacement) {
    match value {
        GridPlacement::Auto => {}
        GridPlacement::Line(line) => style.push(format!("{name}:{line}")),
        GridPlacement::Span(span) => style.push(format!("{name}:span {span}")),
    }
}

#[derive(Clone, Copy, Debug)]
enum CssAnimationProperty {
    Opacity,
    TranslateX { other_axis: f32 },
    TranslateY { other_axis: f32 },
    Scale,
    Rotation,
    Width,
    Height,
    CornerRadius,
}

impl CssAnimationProperty {
    fn property_name(self) -> &'static str {
        match self {
            Self::Opacity => "opacity",
            Self::TranslateX { .. } | Self::TranslateY { .. } => "translate",
            Self::Scale => "scale",
            Self::Rotation => "rotate",
            Self::Width => "width",
            Self::Height => "height",
            Self::CornerRadius => "border-radius",
        }
    }

    fn css_declaration(self, value: f32) -> String {
        match self {
            Self::Opacity => format!("opacity:{}", px(value)),
            Self::TranslateX { other_axis } => {
                format!("translate:{}px {}px", px(value), px(other_axis))
            }
            Self::TranslateY { other_axis } => {
                format!("translate:{}px {}px", px(other_axis), px(value))
            }
            Self::Scale => format!("scale:{}", px(value)),
            Self::Rotation => format!("rotate:{}deg", px(value)),
            Self::Width => format!("width:{}px", px(value)),
            Self::Height => format!("height:{}px", px(value)),
            Self::CornerRadius => format!("border-radius:{}px", px(value)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum CssColorAnimationProperty {
    BackgroundColor,
    BorderColor,
    TextColor,
}

impl CssColorAnimationProperty {
    fn property_name(self) -> &'static str {
        match self {
            Self::BackgroundColor => "background-color",
            Self::BorderColor => "border-color",
            Self::TextColor => "color",
        }
    }

    fn css_declaration(self, renderer: &HtmlRenderer<'_>, color: Color) -> String {
        match self {
            Self::BackgroundColor => format!("background-color:{}", renderer.color_css(color)),
            Self::BorderColor => format!("border-color:{}", renderer.color_css(color)),
            Self::TextColor => format!("color:{}", renderer.color_css(color)),
        }
    }
}

fn animation_start_value(request: &MotionTrack, base: f32) -> f32 {
    match &request.from {
        MotionStartValue::Explicit(value) => motion_expr_scalar(value, base),
        MotionStartValue::Current => base,
    }
}

fn animation_start_scalar(request: &MotionTrack, base: f32) -> Option<f32> {
    match &request.from {
        MotionStartValue::Explicit(value) => motion_expr_scalar_value(value),
        MotionStartValue::Current => Some(base),
    }
}

fn animation_start_color(request: &MotionTrack) -> Option<Color> {
    match &request.from {
        MotionStartValue::Explicit(value) => motion_expr_color_value(value),
        MotionStartValue::Current => None,
    }
}

fn motion_expr_scalar(expr: &MotionExpr, fallback: f32) -> f32 {
    motion_expr_scalar_value(expr).unwrap_or(fallback)
}

fn motion_expr_scalar_value(expr: &MotionExpr) -> Option<f32> {
    match expr {
        MotionExpr::Value(MotionValue::Scalar(value))
        | MotionExpr::Value(MotionValue::Px(value))
        | MotionExpr::Value(MotionValue::Deg(value)) => Some(*value),
        MotionExpr::Neg(value) => motion_expr_scalar_value(value).map(|value| -value),
        MotionExpr::Abs(value) => motion_expr_scalar_value(value).map(f32::abs),
        MotionExpr::Add(left, right) => {
            Some(motion_expr_scalar_value(left)? + motion_expr_scalar_value(right)?)
        }
        MotionExpr::Sub(left, right) => {
            Some(motion_expr_scalar_value(left)? - motion_expr_scalar_value(right)?)
        }
        MotionExpr::Mul(left, right) => {
            Some(motion_expr_scalar_value(left)? * motion_expr_scalar_value(right)?)
        }
        MotionExpr::Div(left, right) => {
            let right = motion_expr_scalar_value(right)?;
            if right.abs() <= f32::EPSILON {
                motion_expr_scalar_value(left)
            } else {
                Some(motion_expr_scalar_value(left)? / right)
            }
        }
        MotionExpr::Min(left, right) => {
            Some(motion_expr_scalar_value(left)?.min(motion_expr_scalar_value(right)?))
        }
        MotionExpr::Max(left, right) => {
            Some(motion_expr_scalar_value(left)?.max(motion_expr_scalar_value(right)?))
        }
        MotionExpr::Clamp { value, min, max } => Some(motion_expr_scalar_value(value)?.clamp(
            motion_expr_scalar_value(min)?,
            motion_expr_scalar_value(max)?,
        )),
        MotionExpr::Lerp { from, to, t } => {
            let from = motion_expr_scalar_value(from)?;
            let to = motion_expr_scalar_value(to)?;
            let t = motion_expr_scalar_value(t)?.clamp(0.0, 1.0);
            Some(from + (to - from) * t)
        }
        MotionExpr::MapRange {
            value,
            from_start,
            from_end,
            to_start,
            to_end,
            clamp,
        } => {
            let denominator = from_end - from_start;
            if denominator.abs() <= f32::EPSILON {
                return Some(*to_start);
            }
            let mut t = (motion_expr_scalar_value(value)? - from_start) / denominator;
            if *clamp {
                t = t.clamp(0.0, 1.0);
            }
            Some(*to_start + (*to_end - *to_start) * t)
        }
        _ => None,
    }
}

fn motion_expr_length_css(expr: &MotionExpr) -> Option<String> {
    match expr {
        MotionExpr::IntrinsicWidth | MotionExpr::IntrinsicHeight => Some("auto".to_string()),
        _ => motion_expr_scalar_value(expr).map(|value| format!("{}px", px(value))),
    }
}

fn motion_expr_color_value(expr: &MotionExpr) -> Option<Color> {
    match expr {
        MotionExpr::Value(MotionValue::Color(value)) => Some(*value),
        _ => None,
    }
}

fn interaction_predicate_id(expression: &MotionExpr) -> Option<WidgetId> {
    fn visit(expression: &MotionExpr, found: &mut Option<WidgetId>) -> bool {
        let MotionExpr::If {
            predicate,
            then_expr,
            else_expr,
        } = expression
        else {
            return true;
        };
        let id = match predicate {
            MotionPredicate::Hovered(id)
            | MotionPredicate::Pressed(id)
            | MotionPredicate::Focused(id)
            | MotionPredicate::Disabled(id) => *id,
        };
        if found.is_some_and(|found| found != id) {
            return false;
        }
        *found = Some(id);
        visit(then_expr, found) && visit(else_expr, found)
    }

    let mut found = None;
    visit(expression, &mut found).then_some(found).flatten()
}

fn select_interaction_expr(expression: &MotionExpr, pseudo: InteractionPseudo) -> &MotionExpr {
    match expression {
        MotionExpr::If {
            predicate,
            then_expr,
            else_expr,
        } => {
            if pseudo.matches(predicate) {
                select_interaction_expr(then_expr, pseudo)
            } else {
                select_interaction_expr(else_expr, pseudo)
            }
        }
        expression => expression,
    }
}

fn interaction_css_property(property: &MotionPropertyId) -> Option<&'static str> {
    match property {
        MotionPropertyId::Opacity => Some("opacity"),
        MotionPropertyId::Scale => Some("scale"),
        MotionPropertyId::BackgroundColor => Some("background-color"),
        MotionPropertyId::BackgroundFill => Some("background"),
        MotionPropertyId::BorderColor => Some("border-color"),
        MotionPropertyId::BorderWidth => Some("border-width"),
        MotionPropertyId::CornerRadius => Some("border-radius"),
        MotionPropertyId::PaddingLeft => Some("padding-left"),
        MotionPropertyId::PaddingRight => Some("padding-right"),
        MotionPropertyId::PaddingTop => Some("padding-top"),
        MotionPropertyId::PaddingBottom => Some("padding-bottom"),
        MotionPropertyId::BoxShadows => Some("box-shadow"),
        _ => None,
    }
}

fn interaction_transition_css(property: &str, transition: &MotionTransition) -> String {
    let (duration_ms, delay_ms, easing, _) = transition_css_parts(transition);
    format!(
        "{property} {duration_ms}ms {} {delay_ms}ms",
        easing_css(&easing)
    )
}

fn transition_css_parts(transition: &MotionTransition) -> (u64, u64, MotionEasing, bool) {
    match transition {
        MotionTransition::Instant => (0, 0, MotionEasing::Linear, false),
        MotionTransition::Tween {
            duration_ms,
            delay_ms,
            easing,
            repeat,
            ..
        } => (*duration_ms, *delay_ms, easing.clone(), *repeat),
        MotionTransition::Spring { delay_ms, .. } => (260, *delay_ms, MotionEasing::EaseOut, false),
    }
}

fn easing_css(easing: &MotionEasing) -> String {
    match easing {
        MotionEasing::Linear => "linear".to_string(),
        MotionEasing::EaseIn => "ease-in".to_string(),
        MotionEasing::EaseOut => "ease-out".to_string(),
        MotionEasing::EaseInOut => "ease-in-out".to_string(),
        MotionEasing::CubicBezier(x1, y1, x2, y2) => {
            format!(
                "cubic-bezier({},{},{},{})",
                px(*x1),
                px(*y1),
                px(*x2),
                px(*y2)
            )
        }
    }
}

fn raw_color_css(color: Color) -> String {
    if color.a == 255 {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        format!(
            "rgba({},{},{},{:.3})",
            color.r,
            color.g,
            color.b,
            color.a as f32 / 255.0
        )
    }
}

fn image_fit_css(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Contain => "contain",
        ImageFit::Cover => "cover",
        ImageFit::Fill => "fill",
        ImageFit::None => "none",
    }
}

fn image_alignment_css(alignment: ImageAlignment) -> &'static str {
    match alignment {
        ImageAlignment::TopStart => "left top",
        ImageAlignment::TopCenter => "center top",
        ImageAlignment::TopEnd => "right top",
        ImageAlignment::CenterStart => "left center",
        ImageAlignment::Center => "center center",
        ImageAlignment::CenterEnd => "right center",
        ImageAlignment::BottomStart => "left bottom",
        ImageAlignment::BottomCenter => "center bottom",
        ImageAlignment::BottomEnd => "right bottom",
    }
}

fn text_align_css(align: TextAlign) -> &'static str {
    match align {
        TextAlign::Left => "left",
        TextAlign::Right => "right",
        TextAlign::Center => "center",
        TextAlign::Justify => "justify",
        TextAlign::Start => "start",
        TextAlign::End => "end",
    }
}

fn line_cap_css(line_cap: LineCap) -> &'static str {
    match line_cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    }
}

fn line_join_css(line_join: LineJoin) -> &'static str {
    match line_join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    }
}

fn matrix3d(values: &[f32; 16]) -> String {
    values
        .iter()
        .map(|value| px(*value))
        .collect::<Vec<_>>()
        .join(",")
}

fn css_string(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The CSS line style for a border stroke.
///
/// CSS cannot take an arbitrary dash pattern for a border, so any dashed stroke
/// is written as `dashed` and the browser chooses the dash length.
fn border_line_style(stroke: &Stroke) -> &'static str {
    match &stroke.dash_array {
        Some(dashes) if !dashes.is_empty() => "dashed",
        _ => "solid",
    }
}

fn px(value: f32) -> String {
    if (value.fract()).abs() < 0.001 {
        format!("{}", value.round() as i32)
    } else {
        format!("{value:.3}")
    }
}

fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// A linear gradient's IR geometry expressed as CSS's angle and gradient line.
///
/// The IR places the gradient between two points normalized to the painted
/// bounds; CSS instead takes an angle and runs the gradient line through the
/// box centre, long enough that its ends touch the far corners. Each IR stop
/// offset is re-projected onto that line so a gradient that starts or ends
/// inside the box keeps its extent. The normalized points are treated as
/// square, so the result is exact for square boxes and for axis-aligned
/// gradients in any box; a diagonal gradient in a non-square box keeps its
/// normalized angle.
struct CssLinearGradientLine {
    angle_degrees: f32,
    /// CSS position of IR offset 0.
    origin: f32,
    /// CSS positions advanced per unit of IR offset.
    scale: f32,
}

impl CssLinearGradientLine {
    fn new(start: (f32, f32), end: (f32, f32)) -> Self {
        let (vx, vy) = (end.0 - start.0, end.1 - start.1);
        let length = (vx * vx + vy * vy).sqrt();
        if length <= f32::EPSILON {
            return Self {
                angle_degrees: 180.0,
                origin: 0.0,
                scale: 1.0,
            };
        }
        // CSS measures from "up", clockwise; the IR's y grows downward.
        let angle = vx.atan2(-vy);
        let (dx, dy) = (vx / length, vy / length);
        let line_length = dx.abs() + dy.abs();
        // Distance along the direction from the box centre to the start point.
        let start_from_centre = (start.0 - 0.5) * dx + (start.1 - 0.5) * dy;
        Self {
            angle_degrees: angle.to_degrees().rem_euclid(360.0),
            origin: 0.5 + start_from_centre / line_length,
            scale: length / line_length,
        }
    }

    fn css_position(&self, offset: f32) -> f32 {
        self.origin + offset * self.scale
    }
}

/// A sweep gradient's IR angles expressed as CSS conic-gradient terms.
struct CssSweep {
    from_degrees: f32,
    span_degrees: f32,
}

/// Converts IR sweep angles, clockwise from the positive x axis in radians, to
/// CSS's `from` angle, clockwise from "up", and the swept span that stop
/// offsets are laid along. Both are in screen space, so this is exact for any
/// box. A zero or negative span sweeps the full circle.
fn css_sweep(start_angle: f32, end_angle: f32) -> CssSweep {
    let span = (end_angle - start_angle).to_degrees();
    CssSweep {
        from_degrees: (start_angle.to_degrees() + 90.0).rem_euclid(360.0),
        span_degrees: if span > 0.0 { span } else { 360.0 },
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod gradient_geometry_tests {
    use super::{css_sweep, CssLinearGradientLine};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn a_full_width_horizontal_gradient_spans_the_css_line() {
        let line = CssLinearGradientLine::new((0.0, 0.5), (1.0, 0.5));
        assert!(close(line.angle_degrees, 90.0));
        assert!(close(line.css_position(0.0), 0.0));
        assert!(close(line.css_position(1.0), 1.0));
    }

    #[test]
    fn an_inset_gradient_keeps_its_extent() {
        let line = CssLinearGradientLine::new((0.25, 0.5), (0.75, 0.5));
        assert!(close(line.css_position(0.0), 0.25));
        assert!(close(line.css_position(1.0), 0.75));
    }

    #[test]
    fn a_reversed_vertical_gradient_points_up() {
        let line = CssLinearGradientLine::new((0.5, 1.0), (0.5, 0.0));
        assert!(close(line.angle_degrees, 0.0));
        assert!(close(line.css_position(0.0), 0.0));
        assert!(close(line.css_position(1.0), 1.0));
    }

    #[test]
    fn a_corner_to_corner_diagonal_reaches_both_corners() {
        let line = CssLinearGradientLine::new((0.0, 0.0), (1.0, 1.0));
        assert!(close(line.angle_degrees, 135.0));
        assert!(close(line.css_position(0.0), 0.0));
        assert!(close(line.css_position(1.0), 1.0));
    }

    #[test]
    fn a_sweep_starting_at_positive_x_starts_css_at_three_o_clock() {
        let sweep = css_sweep(0.0, std::f32::consts::PI);
        assert!(close(sweep.from_degrees, 90.0));
        assert!(close(sweep.span_degrees, 180.0));
    }

    #[test]
    fn a_degenerate_sweep_covers_the_full_circle() {
        assert!(close(css_sweep(1.0, 1.0).span_degrees, 360.0));
    }
}
