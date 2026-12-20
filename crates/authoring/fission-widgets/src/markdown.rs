use crate::stack::VStack;
use fission_core::op::Color;
use fission_core::ui::widgets::text::{
    RichTextSpan, TextDecoration, TextDecorationLines, TextTypography,
};
use fission_core::ui::{
    Column, Container, Image, RichText, Row, Scroll, SemanticsRegion, Text, TextFontStyle, Widget,
};
use fission_core::{
    build::ViewHandle, Action, ActionEnvelope, ActionId, ActionInput, FlexDirection, Hyperlink,
    WidgetId,
};
use fission_ir::op::{AlignItems, FlexWrap, ImageFit};
use fission_ir::{Role, Semantics};
use rushdown::ast::{
    Arena, CodeBlock, CodeSpan, Heading, HtmlBlock, Image as MarkdownImage, KindData, Link,
    NodeRef, TableCellAlignment, Text as MarkdownText, TextQualifier,
};
use rushdown::parser::{self, Parser};
use rushdown::text::BasicReader;
use serde::{Deserialize, Serialize};

/// Parses Markdown and renders it with native Fission nodes.
///
/// This widget intentionally does not render Markdown to HTML or host a WebView.
/// The rushdown AST is converted directly into Text, RichText, layout, and
/// Container nodes so it stays in the Fission rendering pipeline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MarkdownViewer {
    /// Source Markdown parsed into native Fission nodes.
    pub markdown: String,
    /// Whether the widget-owned vertical viewport displays a scrollbar.
    pub show_scrollbar: bool,
    /// Optional activation handler. See [`MarkdownLinkActivated`] for Compose usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_link: Option<ActionEnvelope>,
}

/// Parses Markdown into ordinary Fission content without creating a scroll
/// viewport.
///
/// Use this when the surrounding page already owns scrolling. It renders the
/// same safe native Markdown nodes as [`MarkdownViewer`] while allowing the
/// document to participate in the parent's intrinsic layout.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MarkdownContent {
    /// Source Markdown parsed into native Fission nodes without a viewport.
    pub markdown: String,
    /// Optional activation handler. See [`MarkdownLinkActivated`] for Compose usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_link: Option<ActionEnvelope>,
}

/// Payload dispatched by [`MarkdownContent`] and [`MarkdownViewer`] link
/// activation callbacks.
///
/// In Compose, a single reducer handles all the links in the document. Read
/// the chosen link from the event input, not from a captured render local:
///
/// ```rust,ignore
/// MarkdownContent(hover.markdown.clone(), on_link: reduce {
///     if let Some((_, event)) = MarkdownLinkActivated::from_action_input(cx.input) {
///         state.open_documentation(hover.editor, event.hyperlink.href);
///     }
/// })
/// ```
///
/// The link stays focusable and retains its destination. The handler is
/// responsible for navigation; the shell does not also open the link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkdownLinkActivated {
    /// The destination and browsing-context metadata from the Markdown link.
    pub hyperlink: Hyperlink,
}

impl MarkdownLinkActivated {
    /// Schema name for the event accompanying a component-bound action.
    pub const EVENT_TYPE: &'static str = "fission.markdown.link.v1";

    /// Returns the activating node and destination for an `on_link` reducer.
    pub fn from_action_input(input: &ActionInput) -> Option<(WidgetId, Self)> {
        input.decode_component_interaction(Self::EVENT_TYPE)
    }

    pub fn new(hyperlink: impl Into<Hyperlink>) -> Self {
        Self {
            hyperlink: hyperlink.into(),
        }
    }
}

impl Action for MarkdownLinkActivated {
    const COMPONENT_EVENT_TYPE: Option<&'static str> = Some(Self::EVENT_TYPE);

    fn static_id() -> ActionId {
        lazy_static::lazy_static! {
            static ref ID: ActionId = ActionId::from_name("fission_widgets::MarkdownLinkActivated");
        }
        *ID
    }
}

impl MarkdownContent {
    /// Creates non-scrolling native Markdown content from `markdown`.
    pub fn new(markdown: impl Into<String>) -> Self {
        Self {
            markdown: markdown.into(),
            on_link: None,
        }
    }

    /// Handles link activation instead of default shell navigation. Bind a
    /// [`MarkdownLinkActivated`] action or read the destination from
    /// [`MarkdownLinkActivated::from_action_input`] with an application action.
    pub fn on_link(mut self, action: impl Into<ActionEnvelope>) -> Self {
        self.on_link = Some(action.into());
        self
    }

    fn with_link_action(mut self, action: Option<ActionEnvelope>) -> Self {
        self.on_link = action;
        self
    }
}

impl From<MarkdownContent> for Widget {
    fn from(component: MarkdownContent) -> Self {
        let (_, view) = fission_core::build::current::<()>();
        let parser = Parser::with_extensions(
            parser::Options::default(),
            parser::gfm(parser::GfmOptions::default()),
        );
        let mut reader = BasicReader::new(&component.markdown);
        let (arena, document_ref) = parser.parse(&mut reader);
        MarkdownRenderer::new(&component.markdown, &arena, view, component.on_link)
            .document(document_ref)
    }
}

impl Default for MarkdownViewer {
    fn default() -> Self {
        Self {
            markdown: String::new(),
            show_scrollbar: true,
            on_link: None,
        }
    }
}

impl MarkdownViewer {
    /// Creates a scrollable native Markdown document with its scrollbar visible.
    pub fn new(markdown: impl Into<String>) -> Self {
        Self {
            markdown: markdown.into(),
            ..Default::default()
        }
    }

    /// Same link handling as [`MarkdownContent::on_link`] inside a viewport.
    pub fn on_link(mut self, action: impl Into<ActionEnvelope>) -> Self {
        self.on_link = Some(action.into());
        self
    }
}

impl From<MarkdownViewer> for Widget {
    fn from(component: MarkdownViewer) -> Self {
        let this = &component;

        Scroll {
            child: Some(
                MarkdownContent::new(this.markdown.clone())
                    .with_link_action(this.on_link.clone())
                    .into(),
            ),
            direction: FlexDirection::Column,
            show_scrollbar: this.show_scrollbar,
            flex_grow: 1.0,
            ..Default::default()
        }
        .into()
    }
}

#[derive(Clone, Copy)]
struct MarkdownPalette {
    text_primary: Color,
    text_secondary: Color,
    text_link: Color,
    border: Color,
    surface: Color,
    surface_raised: Color,
    primary_subtle: Color,
}

#[derive(Clone)]
struct InlineStyle {
    font_size: f32,
    color: Color,
    underline: bool,
    line_through: bool,
    font_family: Option<String>,
    font_weight: Option<u16>,
    font_style: TextFontStyle,
    background_color: Option<Color>,
}

struct MarkdownRenderer<'a> {
    source: &'a str,
    arena: &'a Arena,
    palette: MarkdownPalette,
    body_size: f32,
    line_height: f32,
    heading_family: String,
    heading_sizes: [f32; 6],
    heading_line_height: f32,
    image_width: f32,
    image_height: f32,
    code_family: String,
    on_link: Option<ActionEnvelope>,
}

struct MarkdownImageBlock<'a> {
    node_ref: NodeRef,
    image: &'a MarkdownImage,
    link_destination: Option<String>,
}

impl<'a> MarkdownRenderer<'a> {
    fn new(
        source: &'a str,
        arena: &'a Arena,
        view: ViewHandle<()>,
        on_link: Option<ActionEnvelope>,
    ) -> Self {
        let tokens = &view.env().theme.tokens;
        Self {
            source,
            arena,
            palette: MarkdownPalette {
                text_primary: tokens.colors.text_primary,
                text_secondary: tokens.colors.text_secondary,
                text_link: tokens.colors.text_link,
                border: tokens.colors.border,
                surface: tokens.colors.surface,
                surface_raised: tokens.colors.surface_raised,
                primary_subtle: tokens.colors.primary_subtle,
            },
            body_size: tokens.typography.body_medium_size,
            line_height: tokens.typography.body_medium_size * tokens.typography.line_height_normal,
            heading_family: tokens.typography.font_family_serif.clone(),
            heading_sizes: [
                tokens.typography.heading1_size,
                tokens.typography.heading2_size,
                tokens.typography.heading_size,
                tokens.typography.font_size_xl,
                tokens.typography.font_size_lg,
                tokens.typography.font_size_base,
            ],
            heading_line_height: tokens.typography.line_height_heading,
            image_width: tokens.spacing.xxxxl * 8.0,
            image_height: tokens.spacing.xxxxl * 6.0,
            code_family: tokens.typography.font_family_mono.clone(),
            on_link,
        }
    }

    fn document(&self, document_ref: NodeRef) -> Widget {
        VStack {
            spacing: Some(12.0),
            children: self.children_as_blocks(document_ref),
        }
        .into()
    }

    fn children_as_blocks(&self, node_ref: NodeRef) -> Vec<Widget> {
        self.arena[node_ref]
            .children(self.arena)
            .filter_map(|child_ref| self.block(child_ref))
            .collect()
    }

    fn block(&self, node_ref: NodeRef) -> Option<Widget> {
        match self.arena[node_ref].kind_data() {
            KindData::Document(_) => Some(self.document(node_ref)),
            KindData::Paragraph(_) => Some(self.paragraph(node_ref, self.body_size)),
            KindData::Heading(heading) => Some(self.heading(node_ref, heading)),
            KindData::ThematicBreak(_) => Some(self.divider()),
            KindData::CodeBlock(code) => Some(self.code_block(code)),
            KindData::Blockquote(_) => Some(self.blockquote(node_ref)),
            KindData::List(list) => Some(self.list(node_ref, list.is_ordered(), list.start())),
            KindData::Table(_) => Some(self.table(node_ref)),
            KindData::TableHeader(_) | KindData::TableBody(_) | KindData::TableRow(_) => {
                Some(self.readable_plain_block(node_ref))
            }
            KindData::TableCell(_) => Some(self.paragraph(node_ref, self.body_size)),
            KindData::HtmlBlock(html) => Some(self.html_block(html)),
            KindData::LinkReferenceDefinition(_) => None,
            _ => {
                let text = self.plain_text(node_ref);
                if text.trim().is_empty() {
                    None
                } else {
                    Some(self.text_node(text, self.body_size, self.palette.text_primary))
                }
            }
        }
    }

    fn heading(&self, node_ref: NodeRef, heading: &Heading) -> Widget {
        let level = heading.level().clamp(1, 6);
        let size = self.heading_sizes[(level - 1) as usize];

        let mut style = self.inline_style(size);
        style.font_weight = Some(700);
        style.font_family = Some(self.heading_family.clone());

        RichText::from_spans(self.inline_spans(node_ref, style))
            .strut_line_height(size * self.heading_line_height)
            .semantics_identifier(format!(
                "markdown-heading-{level}:{}",
                markdown_anchor(&self.plain_text(node_ref))
            ))
            .into()
    }

    fn paragraph(&self, node_ref: NodeRef, font_size: f32) -> Widget {
        if let Some(images) = self.image_blocks(node_ref) {
            return self.image_group(images);
        }
        let spans = self.inline_spans(node_ref, self.inline_style(font_size));
        if spans.is_empty() {
            self.text_node(
                self.plain_text(node_ref),
                font_size,
                self.palette.text_primary,
            )
        } else {
            RichText::from_spans(spans).into()
        }
    }

    fn image_blocks(&self, node_ref: NodeRef) -> Option<Vec<MarkdownImageBlock<'a>>> {
        let mut images = Vec::new();
        for child_ref in self.arena[node_ref].children(self.arena) {
            if self.is_blank_text(child_ref) {
                continue;
            }
            let image = self.image_block_child(child_ref)?;
            images.push(image);
        }
        if images.is_empty() {
            None
        } else {
            Some(images)
        }
    }

    fn image_block_child(&self, child_ref: NodeRef) -> Option<MarkdownImageBlock<'a>> {
        match self.arena[child_ref].kind_data() {
            KindData::Image(image) => Some(MarkdownImageBlock {
                node_ref: child_ref,
                image,
                link_destination: None,
            }),
            KindData::Link(link) => {
                let mut image_block = None;
                for nested_ref in self.arena[child_ref].children(self.arena) {
                    if self.is_blank_text(nested_ref) {
                        continue;
                    }
                    let KindData::Image(image) = self.arena[nested_ref].kind_data() else {
                        return None;
                    };
                    if image_block.is_some() {
                        return None;
                    }
                    image_block = Some(MarkdownImageBlock {
                        node_ref: nested_ref,
                        image,
                        link_destination: safe_link_destination(
                            link.destination_str(self.source).as_ref(),
                            self.on_link.is_some(),
                        ),
                    });
                }
                image_block
            }
            _ => None,
        }
    }

    fn is_blank_text(&self, node_ref: NodeRef) -> bool {
        match self.arena[node_ref].kind_data() {
            KindData::Text(text) => text.str(self.source).trim().is_empty(),
            KindData::RawHtml(raw_html) => raw_html.str(self.source).trim().is_empty(),
            _ => false,
        }
    }

    fn image_group(&self, images: Vec<MarkdownImageBlock<'a>>) -> Widget {
        if images.len() == 1 {
            return self.image_block(&images[0], self.image_width, self.image_height);
        }

        let children = images
            .iter()
            .map(|image| {
                Container::new(self.image_block(
                    image,
                    (self.image_width * 0.36).max(180.0),
                    (self.image_height * 0.36).max(128.0),
                ))
                .into()
            })
            .collect();

        Row {
            children,
            gap: Some(10.0),
            wrap: FlexWrap::Wrap,
            align_items: AlignItems::Start,
            ..Default::default()
        }
        .into()
    }

    fn image_block(&self, block: &MarkdownImageBlock<'a>, width: f32, height: f32) -> Widget {
        let source = block.image.destination_str(self.source).to_string();
        let image = if source.starts_with("https://") || source.starts_with("http://") {
            Image::network(source)
        } else {
            Image::asset(source)
        };
        let alt = self.plain_text(block.node_ref);
        let mut widget: Widget = image
            .size(width, height)
            .fit(ImageFit::Contain)
            .semantic_label(alt.clone())
            .into();
        if let Some(destination) = &block.link_destination {
            let hyperlink = Hyperlink::new(destination.clone());
            let mut link = SemanticsRegion::new(widget)
                .identifier(format!("markdown-link:{destination}"))
                .label(if alt.trim().is_empty() {
                    "Open image".to_string()
                } else {
                    alt
                })
                .hyperlink(hyperlink.clone());
            if let Some(action) = self.link_action(&hyperlink) {
                link = link.default_action(action);
            }
            widget = link.into();
        }
        widget
    }

    fn code_block(&self, code: &CodeBlock) -> Widget {
        let text = code
            .value()
            .iter(self.source)
            .fold(String::new(), |mut out, line| {
                out.push_str(line.as_ref());
                out
            });
        let language = markdown_code_language(code.language_str(self.source).unwrap_or(""));
        let mut children = Vec::new();
        if !language.is_empty() {
            children.push(
                Text::new(language.to_string())
                    .size(11.0)
                    .color(self.palette.text_secondary)
                    .weight(600)
                    .into(),
            );
        }
        children.push(
            Text::new(text.clone())
                .size(13.0)
                .line_height(18.0)
                .family(self.code_family.clone())
                .color(self.palette.text_primary)
                .into(),
        );

        let code_content = Container::new(VStack {
            spacing: Some(6.0),
            children,
        })
        .bg(self.palette.surface_raised)
        .border(self.palette.border.with_alpha(130), 1.0)
        .border_radius(8.0)
        .padding_all(12.0)
        .into();

        Column {
            children: vec![code_content],
            semantics: Some(markdown_code_semantics(language, text)),
            ..Default::default()
        }
        .into()
    }

    fn html_block(&self, html: &HtmlBlock) -> Widget {
        let text = html
            .value()
            .iter(self.source)
            .fold(String::new(), |mut out, line| {
                out.push_str(line.as_ref());
                out
            });
        self.text_node(text, self.body_size, self.palette.text_secondary)
    }

    fn blockquote(&self, node_ref: NodeRef) -> Widget {
        let content: Widget = VStack {
            spacing: Some(8.0),
            children: self.children_as_blocks(node_ref),
        }
        .into();

        Container::new(content)
            .bg(self.palette.primary_subtle.with_alpha(40))
            .border(self.palette.border.with_alpha(160), 1.0)
            .border_radius(8.0)
            .padding([14.0, 14.0, 10.0, 10.0])
            .into()
    }

    fn list(&self, node_ref: NodeRef, ordered: bool, start: u32) -> Widget {
        let start = if ordered { start.max(1) } else { 0 };
        let children = self.arena[node_ref]
            .children(self.arena)
            .enumerate()
            .filter_map(|(index, item_ref)| {
                if !matches!(self.arena[item_ref].kind_data(), KindData::ListItem(_)) {
                    return self.block(item_ref);
                }
                Some(self.list_item(item_ref, ordered, start + index as u32))
            })
            .collect();

        VStack {
            spacing: Some(6.0),
            children,
        }
        .into()
    }

    fn list_item(&self, item_ref: NodeRef, ordered: bool, number: u32) -> Widget {
        let marker = if ordered {
            format!("{number}.")
        } else {
            String::from("•")
        };

        let content = self.list_item_content(item_ref);
        Row {
            children: vec![
                Container::new(
                    Text::new(marker)
                        .size(self.body_size)
                        .color(self.palette.text_secondary),
                )
                .width(if ordered { 30.0 } else { 18.0 })
                .into(),
                Container::new(content).flex_grow(1.0).into(),
            ],
            gap: Some(6.0),
            align_items: AlignItems::Start,
            ..Default::default()
        }
        .into()
    }

    fn list_item_content(&self, item_ref: NodeRef) -> Widget {
        let mut blocks = self.children_as_blocks(item_ref);
        if blocks.len() == 1 {
            blocks.remove(0)
        } else {
            VStack {
                spacing: Some(8.0),
                children: blocks,
            }
            .into()
        }
    }

    fn table(&self, table_ref: NodeRef) -> Widget {
        let mut rows = Vec::new();
        for section_ref in self.arena[table_ref].children(self.arena) {
            let is_header = matches!(
                self.arena[section_ref].kind_data(),
                KindData::TableHeader(_)
            );
            for row_ref in self.arena[section_ref].children(self.arena) {
                if matches!(self.arena[row_ref].kind_data(), KindData::TableRow(_)) {
                    rows.push(self.table_row(row_ref, is_header));
                }
            }
        }

        Container::new(Column {
            children: rows,
            semantics: Some(markdown_semantics("markdown-table")),
            gap: Some(0.0),
            ..Default::default()
        })
        .border(self.palette.border, 1.0)
        .border_radius(8.0)
        .into()
    }

    fn table_row(&self, row_ref: NodeRef, is_header: bool) -> Widget {
        let cells = self.arena[row_ref]
            .children(self.arena)
            .map(|cell_ref| self.table_cell(cell_ref, is_header))
            .collect();
        Row {
            children: cells,
            semantics: Some(markdown_semantics(if is_header {
                "markdown-table-row:header"
            } else {
                "markdown-table-row:body"
            })),
            gap: Some(0.0),
            align_items: AlignItems::Start,
            ..Default::default()
        }
        .into()
    }

    fn table_cell(&self, cell_ref: NodeRef, is_header: bool) -> Widget {
        let alignment = match self.arena[cell_ref].kind_data() {
            KindData::TableCell(cell) => cell.alignment(),
            _ => TableCellAlignment::None,
        };
        let mut style = self.inline_style(self.body_size);
        if is_header {
            style.font_weight = Some(700);
        }

        let mut cell = Container::new(RichText::from_spans(self.inline_spans(cell_ref, style)))
            .padding_all(8.0)
            .border(self.palette.border.with_alpha(120), 1.0)
            .flex_grow(1.0);
        if is_header {
            cell = cell.bg(self.palette.surface_raised);
        } else {
            cell = cell.bg(self.palette.surface);
        }

        match alignment {
            TableCellAlignment::Center | TableCellAlignment::Right => {
                // Text alignment is omitted until Fission exposes per-cell table layout hooks.
            }
            _ => {}
        }

        let alignment = match alignment {
            TableCellAlignment::Left => "left",
            TableCellAlignment::Center => "center",
            TableCellAlignment::Right => "right",
            TableCellAlignment::None => "none",
            _ => "none",
        };
        Row {
            children: vec![cell.into()],
            semantics: Some(markdown_semantics(format!(
                "markdown-table-cell:{}:{alignment}",
                if is_header { "header" } else { "body" }
            ))),
            flex_grow: 1.0,
            align_items: AlignItems::Start,
            ..Default::default()
        }
        .into()
    }

    fn readable_plain_block(&self, node_ref: NodeRef) -> Widget {
        self.text_node(
            self.plain_text(node_ref),
            self.body_size,
            self.palette.text_primary,
        )
    }

    fn divider(&self) -> Widget {
        Container::new(VStack::default())
            .height(1.0)
            .bg(self.palette.border.with_alpha(180))
            .into()
    }

    fn text_node(&self, text: String, size: f32, color: Color) -> Widget {
        Text::new(text)
            .size(size)
            .line_height(self.line_height)
            .color(color)
            .into()
    }

    fn inline_style(&self, font_size: f32) -> InlineStyle {
        InlineStyle {
            font_size,
            color: self.palette.text_primary,
            underline: false,
            line_through: false,
            font_family: None,
            font_weight: None,
            font_style: TextFontStyle::Normal,
            background_color: None,
        }
    }

    fn inline_spans(&self, node_ref: NodeRef, style: InlineStyle) -> Vec<RichTextSpan> {
        let mut spans = Vec::new();
        self.push_children_inline(node_ref, &style, &mut spans);
        // Link geometry and accessibility pair a paragraph's annotations with
        // their focus nodes by identifier. A URL may occur more than once.
        let mut occurrences = std::collections::HashMap::new();
        for span in &mut spans {
            if let Some(link) = &span.hyperlink {
                let count = occurrences.entry(link.href.as_str()).or_insert(0usize);
                *count += 1;
                span.semantics_identifier = Some(if *count == 1 {
                    format!("markdown-link:{}", link.href)
                } else {
                    format!("markdown-link:{count}:{}", link.href)
                });
            }
        }
        spans
    }

    fn link_action(&self, hyperlink: &Hyperlink) -> Option<ActionEnvelope> {
        let action = self.on_link.as_ref()?;
        let event = MarkdownLinkActivated::new(hyperlink.clone());
        Some(if action.id == MarkdownLinkActivated::static_id() {
            action.with_action(&event)
        } else {
            action.with_component_input(MarkdownLinkActivated::EVENT_TYPE, event.encode())
        })
    }

    fn push_inline_span(
        &self,
        node_ref: NodeRef,
        style: &InlineStyle,
        runs: &mut Vec<RichTextSpan>,
    ) {
        match self.arena[node_ref].kind_data() {
            KindData::Text(text) => self.push_text_run(text, style, runs),
            KindData::CodeSpan(code) => self.push_code_span(code, style, runs),
            KindData::Emphasis(_) => {
                let mut nested = style.clone();
                nested.font_style = TextFontStyle::Italic;
                self.push_children_inline(node_ref, &nested, runs);
            }
            KindData::Strong(_) => {
                let mut nested = style.clone();
                nested.font_weight = Some(700);
                self.push_children_inline(node_ref, &nested, runs);
            }
            KindData::Link(link) => self.push_link(node_ref, link, style, runs),
            KindData::Image(image) => self.push_image(node_ref, image, style, runs),
            KindData::RawHtml(raw_html) => {
                self.push_run(raw_html.str(self.source).into_owned(), style, runs)
            }
            KindData::Strikethrough(_) => {
                let mut nested = style.clone();
                nested.line_through = true;
                self.push_children_inline(node_ref, &nested, runs);
            }
            _ => {
                let text = self.plain_text(node_ref);
                if !text.is_empty() {
                    self.push_run(text, style, runs);
                }
            }
        }
    }

    fn push_children_inline(
        &self,
        node_ref: NodeRef,
        style: &InlineStyle,
        runs: &mut Vec<RichTextSpan>,
    ) {
        for child_ref in self.arena[node_ref].children(self.arena) {
            self.push_inline_span(child_ref, style, runs);
        }
    }

    fn push_text_run(
        &self,
        text: &MarkdownText,
        style: &InlineStyle,
        runs: &mut Vec<RichTextSpan>,
    ) {
        let mut value = text.str(self.source).to_string();
        if text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
            || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK)
        {
            value.push('\n');
        }
        self.push_run(value, style, runs);
    }

    fn push_code_span(&self, code: &CodeSpan, style: &InlineStyle, runs: &mut Vec<RichTextSpan>) {
        let mut code_style = style.clone();
        code_style.font_family = Some(self.code_family.clone());
        code_style.background_color = Some(self.palette.surface_raised);
        code_style.font_size = (style.font_size - 1.0).max(10.0);
        self.push_run(code.str(self.source).into_owned(), &code_style, runs);
    }

    fn push_link(
        &self,
        node_ref: NodeRef,
        link: &Link,
        style: &InlineStyle,
        runs: &mut Vec<RichTextSpan>,
    ) {
        let Some(destination) = safe_link_destination(
            link.destination_str(self.source).as_ref(),
            self.on_link.is_some(),
        ) else {
            self.push_children_inline(node_ref, style, runs);
            return;
        };
        let mut link_style = style.clone();
        link_style.color = self.palette.text_link;
        link_style.underline = true;
        // A single Markdown link can contain several differently styled runs.
        // Only the parent owns the semantic range, focus stop and action.
        let hyperlink = Hyperlink::new(destination);
        let mut span = RichTextSpan::new("")
            .hyperlink(hyperlink.clone())
            .children(self.inline_spans(node_ref, link_style));
        if let Some(action) = self.link_action(&hyperlink) {
            span = span.on_tap(action);
        }
        runs.push(span);
    }

    fn push_image(
        &self,
        node_ref: NodeRef,
        image: &MarkdownImage,
        style: &InlineStyle,
        runs: &mut Vec<RichTextSpan>,
    ) {
        let alt = self.plain_text(node_ref);
        let label = if alt.trim().is_empty() {
            format!("[image: {}]", image.destination_str(self.source))
        } else {
            format!("[image: {alt}]")
        };
        self.push_run(label, style, runs);
    }

    fn push_run(&self, text: String, style: &InlineStyle, runs: &mut Vec<RichTextSpan>) {
        if text.is_empty() {
            return;
        }

        let mut run = RichTextSpan::new(text)
            .size(style.font_size)
            .color(style.color)
            .underline(style.underline)
            .line_height(self.line_height);
        if let Some(family) = &style.font_family {
            run = run.family(family.clone());
        }
        if let Some(weight) = style.font_weight {
            run = run.weight(weight);
        }
        if style.font_style == TextFontStyle::Italic {
            run = run.italic(true);
        }
        if let Some(background) = style.background_color {
            run = run.background_color(background);
        }
        if style.line_through {
            run = run.typography(TextTypography {
                decoration: TextDecoration {
                    lines: TextDecorationLines {
                        line_through: true,
                        ..TextDecorationLines::default()
                    },
                    ..Default::default()
                },
                ..TextTypography::default()
            });
        }
        runs.push(run);
    }

    fn plain_text(&self, node_ref: NodeRef) -> String {
        let mut out = String::new();
        self.collect_plain_text(node_ref, &mut out);
        out
    }

    fn collect_plain_text(&self, node_ref: NodeRef, out: &mut String) {
        match self.arena[node_ref].kind_data() {
            KindData::Text(text) => {
                out.push_str(text.str(self.source));
                if text.has_qualifiers(TextQualifier::SOFT_LINE_BREAK)
                    || text.has_qualifiers(TextQualifier::HARD_LINE_BREAK)
                {
                    out.push('\n');
                }
            }
            KindData::CodeSpan(code) => out.push_str(code.str(self.source).as_ref()),
            KindData::CodeBlock(code) => {
                for line in code.value().iter(self.source) {
                    out.push_str(line.as_ref());
                }
            }
            KindData::HtmlBlock(html) => {
                for line in html.value().iter(self.source) {
                    out.push_str(line.as_ref());
                }
            }
            KindData::RawHtml(raw_html) => out.push_str(raw_html.str(self.source).as_ref()),
            KindData::ThematicBreak(_) => out.push_str("---"),
            KindData::Image(image) => {
                let before = out.len();
                self.collect_children_plain_text(node_ref, out);
                if out.len() == before {
                    out.push_str(image.destination_str(self.source));
                }
            }
            _ => self.collect_children_plain_text(node_ref, out),
        }
    }

    fn collect_children_plain_text(&self, node_ref: NodeRef, out: &mut String) {
        for child_ref in self.arena[node_ref].children(self.arena) {
            let before = out.len();
            self.collect_plain_text(child_ref, out);
            if out.len() > before && !out.ends_with('\n') {
                match self.arena[child_ref].kind_data() {
                    KindData::Paragraph(_)
                    | KindData::Heading(_)
                    | KindData::ListItem(_)
                    | KindData::TableCell(_) => out.push('\n'),
                    _ => {}
                }
            }
        }
    }
}

fn safe_link_destination(destination: &str, allow_fission_route: bool) -> Option<String> {
    let destination = destination.trim();
    if destination.is_empty() || destination.chars().any(char::is_control) {
        return None;
    }

    let scheme = destination
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        None | Some("http" | "https" | "mailto") => Some(destination.to_string()),
        Some("fission") if allow_fission_route => Some(destination.to_string()),
        Some(_) => None,
    }
}

fn markdown_semantics(identifier: impl Into<String>) -> Semantics {
    Semantics {
        role: Role::Generic,
        identifier: Some(identifier.into()),
        ..Semantics::default()
    }
}

fn markdown_code_semantics(language: &str, code: String) -> Semantics {
    Semantics {
        role: Role::Generic,
        identifier: Some(format!("markdown-code-block:{language}")),
        label: Some(if language.is_empty() {
            "Code block".to_string()
        } else {
            format!("{language} code block")
        }),
        value: Some(code),
        ..Semantics::default()
    }
}

fn markdown_code_language(raw: &str) -> &str {
    raw.trim()
        .split(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';')
        .next()
        .unwrap_or("")
}

fn markdown_anchor(value: &str) -> String {
    let mut out = String::new();
    let mut previous_dash = false;
    for ch in value.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            previous_dash = false;
        } else if !previous_dash && !out.is_empty() {
            out.push('-');
            previous_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::authoring::{BuildCtx, LoweringContext};
    use fission_core::{build, Env, RuntimeState, View};
    use fission_ir::Op;

    #[test]
    fn markdown_link_callback_is_available_to_pointer_and_keyboard_activation() {
        let env = Env::default();
        let runtime = RuntimeState::default();
        let state = ();
        let view = View::new(&state, &runtime, &env, None);
        let mut build_ctx = BuildCtx::<()>::new();
        let widget = build::enter(&mut build_ctx, &view, || {
            MarkdownContent::new("[Open symbol](fission://symbol/fission::Widget)")
                .on_link(MarkdownLinkActivated::new(Hyperlink::new("/placeholder")))
                .into()
        });
        let mut lowering = LoweringContext::new(&env, &runtime, None, None);
        fission_core::internal::lower_widget(&widget, &mut lowering);

        let link_semantics = lowering
            .ir()
            .nodes
            .values()
            .find_map(|node| match &node.op {
                Op::Semantics(semantics) if semantics.role == Role::Link => Some(semantics),
                _ => None,
            })
            .expect("Markdown links should lower to semantic link nodes");
        assert_eq!(
            link_semantics
                .hyperlink
                .as_ref()
                .map(|link| link.href.as_str()),
            Some("fission://symbol/fission::Widget")
        );
        let keyboard_action = link_semantics
            .actions
            .entries
            .iter()
            .find(|entry| entry.trigger == fission_ir::ActionTrigger::Default)
            .expect("keyboard activation should carry the opt-in link action");
        assert_eq!(
            ActionId::from_u128(keyboard_action.action_id),
            MarkdownLinkActivated::static_id()
        );
        assert_eq!(
            serde_json::from_slice::<MarkdownLinkActivated>(
                keyboard_action.payload_data.as_deref().unwrap()
            )
            .unwrap()
            .hyperlink
            .href,
            "fission://symbol/fission::Widget"
        );

        let pointer_action = lowering
            .ir()
            .custom_render_objects
            .values()
            .filter_map(|object| object.downcast_ref::<Vec<fission_ir::op::RichTextAnnotation>>())
            .flat_map(|annotations| annotations.iter())
            .find(|annotation| annotation.hyperlink.is_some())
            .and_then(|annotation| {
                annotation
                    .actions
                    .iter()
                    .find(|entry| entry.trigger == fission_ir::ActionTrigger::Default)
            })
            .expect("pointer activation should carry the opt-in link action");
        assert_eq!(
            ActionId::from_u128(pointer_action.action_id),
            MarkdownLinkActivated::static_id()
        );
        assert_eq!(
            serde_json::from_slice::<MarkdownLinkActivated>(
                pointer_action.payload_data.as_deref().unwrap()
            )
            .unwrap()
            .hyperlink
            .href,
            "fission://symbol/fission::Widget"
        );
    }

    #[test]
    fn custom_markdown_schemes_require_an_explicit_link_handler() {
        assert_eq!(
            safe_link_destination("fission://symbol/fission::Widget", false),
            None
        );
        assert_eq!(
            safe_link_destination("fission://symbol/fission::Widget", true),
            Some("fission://symbol/fission::Widget".to_string())
        );
        assert_eq!(safe_link_destination("javascript:alert(1)", true), None);
    }
}
