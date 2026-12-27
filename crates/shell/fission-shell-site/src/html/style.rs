//! Share box declarations between layout widgets and their browser hosts.
use super::*;
use fission_ir::op::BoxStyle;
use fission_ir::site_style::{SiteScroll, SiteStyle};
use std::fmt::Write;

pub(super) fn box_declarations(style: &mut Vec<String>, box_style: &BoxStyle) {
    push_length_property(style, "width", box_style.width.as_ref());
    push_length_property(style, "height", box_style.height.as_ref());
    push_length_property(style, "min-width", box_style.min_width.as_ref());
    push_length_property(style, "max-width", box_style.max_width.as_ref());
    push_length_property(style, "min-height", box_style.min_height.as_ref());
    push_length_property(style, "max-height", box_style.max_height.as_ref());
    if let Some(edges) = box_style.padding_directional.as_ref() {
        style.push(format!(
            "padding-inline:{} {}",
            length_css(&edges[0]),
            length_css(&edges[1])
        ));
        style.push(format!(
            "padding-block:{} {}",
            length_css(&edges[2]),
            length_css(&edges[3])
        ));
    } else if let Some(padding) = box_style.padding.as_ref() {
        style.push(format!(
            "padding:{} {} {} {}",
            length_css(&padding[2]),
            length_css(&padding[1]),
            length_css(&padding[3]),
            length_css(&padding[0])
        ));
    }
    if let Some(edges) = box_style.margin_directional.as_ref() {
        style.push(format!(
            "margin-inline:{} {}",
            length_css(&edges[0]),
            length_css(&edges[1])
        ));
        style.push(format!(
            "margin-block:{} {}",
            length_css(&edges[2]),
            length_css(&edges[3])
        ));
    } else if let Some(margin) = box_style.margin.as_ref() {
        style.push(format!(
            "margin:{} {} {} {}",
            length_css(&margin[2]),
            length_css(&margin[1]),
            length_css(&margin[3]),
            length_css(&margin[0])
        ));
    }
    if let Some(aspect_ratio) = box_style.aspect_ratio {
        style.push(format!("aspect-ratio:{}", aspect_ratio.0));
    }
    if box_style.overflow == Overflow::Clip {
        style.push("overflow:hidden".into());
    }
    match box_style.alignment {
        fission_ir::op::BoxAlignment::Start => {}
        alignment => {
            style.push("display:flex".into());
            let alignment = match alignment {
                fission_ir::op::BoxAlignment::Start => "flex-start",
                fission_ir::op::BoxAlignment::Center => "center",
                fission_ir::op::BoxAlignment::End => "flex-end",
                fission_ir::op::BoxAlignment::Stretch => "stretch",
            };
            style.push(format!("align-items:{alignment}"));
            style.push(format!("justify-content:{alignment}"));
        }
    }
    if let Some(position) = box_style.position.as_ref() {
        style.push("position:absolute".into());
        push_length_property(style, "left", position.left.as_ref());
        push_length_property(style, "top", position.top.as_ref());
        push_length_property(style, "right", position.right.as_ref());
        push_length_property(style, "bottom", position.bottom.as_ref());
    }
    if let Some(grid) = box_style.grid {
        push_grid_placement(style, "grid-row-start", grid.row_start);
        push_grid_placement(style, "grid-row-end", grid.row_end);
        push_grid_placement(style, "grid-column-start", grid.col_start);
        push_grid_placement(style, "grid-column-end", grid.col_end);
    }
}

impl HtmlRenderer<'_> {
    /// A space-prefixed class suffix; leave unstyled markup unchanged.
    pub(super) fn site_class(&mut self, id: WidgetId) -> String {
        if self.ir.site_styles.is_empty() {
            return String::new();
        }
        let Some(style) = self.ir.site_styles.get(&id) else {
            return String::new();
        };
        self.site_style_class(style)
    }

    pub(super) fn site_style_class(&mut self, style: &SiteStyle) -> String {
        self.host_styles([style])
    }

    /// A semantic list absorbs its layout node to keep list items direct
    /// children. Preserve both sets of properties on the single element.
    /// The outer host wins conflicts, independent of stylesheet sort order.
    pub(super) fn list_site_class(&mut self, layout: WidgetId, host: WidgetId) -> String {
        let styles = &self.ir.site_styles;
        self.host_styles(
            [styles.get(&layout), styles.get(&host)]
                .into_iter()
                .flatten(),
        )
    }

    fn host_styles<'a>(&mut self, styles: impl IntoIterator<Item = &'a SiteStyle>) -> String {
        let mut rules = String::new();
        let mut suffix = String::new();
        for style in styles {
            if matches!(
                style.scroll,
                Some(SiteScroll::Horizontal | SiteScroll::Both)
            ) && suffix.is_empty()
            {
                suffix.push_str(" fission-site-scroll-inline");
            }
            self.push_host_rules(style, &mut rules);
        }
        if !rules.is_empty() {
            suffix.push(' ');
            suffix.push_str(&self.styles.scoped_rules(rules));
        }
        suffix
    }

    fn push_host_rules(&self, style: &SiteStyle, rules: &mut String) {
        let mut declarations = Vec::new();
        let layout = &style.layout;
        box_declarations(&mut declarations, layout);
        if let Some(grow) = layout.flex_grow {
            declarations.push(format!("flex-grow:{}", grow.0));
        }
        if let Some(shrink) = layout.flex_shrink {
            declarations.push(format!("flex-shrink:{}", shrink.0));
        }
        if let Some(color) = style.foreground {
            declarations.push(format!("color:{}", self.color_css(color)));
        }
        if let Some(color) = style.background {
            declarations.push(format!("background:{}", self.color_css(color)));
        }
        if let Some((width, color)) = &style.border {
            declarations.push(format!(
                "border:{} solid {}",
                length_css(width),
                self.color_css(*color)
            ));
        }
        push_length_property(&mut declarations, "border-radius", style.radius.as_ref());
        push_length_property(
            &mut declarations,
            "scroll-margin-block",
            style.scroll_margin_block.as_ref(),
        );
        if style.system_font {
            declarations.push("font-family:system-ui,sans-serif".into());
        }
        if style.underline {
            declarations.push("text-decoration:underline".into());
        }
        if let Some(scroll) = style.scroll {
            declarations.push(
                match scroll {
                    SiteScroll::Horizontal => "overflow-x:auto",
                    SiteScroll::Vertical => "overflow-y:auto",
                    SiteScroll::Both => "overflow:auto",
                }
                .into(),
            );
        }

        // Two class selectors intentionally outrank native control resets
        // such as button.fission-site-semantics, independent of load order.
        if !declarations.is_empty() {
            write!(rules, "&&{{{}}}", declarations.join(";")).unwrap();
        }
        if let Some(offset) = &style.focus_outline_offset {
            write!(rules, "&&:focus{{outline-offset:{}}}", length_css(offset)).unwrap();
        }
        if let Some(color) = style.backdrop {
            write!(rules, "&::backdrop{{background:{}}}", self.color_css(color)).unwrap();
        }
    }
}
