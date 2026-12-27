use super::*;
use crate::{SiteScroll, SiteStyle, SiteStyleExt};
use fission_ir::op::BoxStyle;

#[test]
fn semantic_lists_retain_layout_styles_and_give_the_outer_host_precedence() {
    let grid = Grid {
        columns: vec![GridTrack::Fr(1.0); 2],
        children: vec![generic_list_item("First"), generic_list_item("Second")],
        ..Default::default()
    }
    .site_style(SiteStyle {
        scroll: Some(SiteScroll::Horizontal),
        radius: Some(Length::rem(1.0)),
        ..Default::default()
    });
    let rendered = render_test_widget(SemanticsRegion::new(grid).role(Role::List).site_style(
        SiteStyle {
            radius: Some(Length::rem(2.0)),
            ..Default::default()
        },
    ));
    let (opening, content) = rendered_list_parts(&rendered.body_html);
    assert!(opening.contains("fission-site-grid"));
    assert!(opening.contains("fission-site-scroll-inline fs_rules_"));
    assert!(content.starts_with("<li "));
    assert!(content.contains("</li><li "));
    let (_, after_inner) = rendered.css.split_once("border-radius:1rem").unwrap();
    assert!(after_inner.contains("border-radius:2rem"));
}

#[test]
fn vector_host_style_is_on_the_svg_and_not_the_path() {
    let path = WidgetId::explicit("vector");
    let mut ir = CoreIR::new();
    ir.add_node(
        path,
        Op::Paint(PaintOp::DrawPath {
            path: "M0 0 L10 10".into(),
            fill: None,
            stroke: None,
            view_box: None,
        }),
        Vec::new(),
    );
    ir.set_root(path);
    ir.site_styles.insert(
        path,
        SiteStyle {
            layout: BoxStyle::default().width(Length::rem(2.0)),
            ..Default::default()
        },
    );
    let rendered = render_ir_to_html(&ir, &HtmlRenderOptions::default()).unwrap();
    assert!(rendered
        .body_html
        .contains(r#"<svg class="fission-site-svg fs_rules_"#));
    assert_eq!(rendered.body_html.matches("fs_rules_").count(), 1);
    assert!(rendered.css.contains("width:2rem"));
}

#[test]
fn container_separator_paints_only_the_requested_edge() {
    let rendered = render_test_widget(
        fission_core::ui::Container::new(Text::new("Details")).border_top(Color::BLACK, 1.0),
    );
    assert!(rendered.css.contains("border-top:1px solid #000000"));
    for edge in ["bottom", "left", "right"] {
        assert!(!rendered.css.contains(&format!("border-{edge}:")));
    }
}

#[test]
fn host_styles_are_deduplicated_and_follow_the_native_element() {
    let host = SiteStyle {
        layout: BoxStyle::default()
            .width(Length::min(vec![Length::vw(80.0), Length::rem(30.0)]))
            .max_height(Length::dvh(62.0))
            .padding_symmetric(Length::rem(0.75), Length::rem(0.5))
            .flex(0.0, 0.0),
        border: Some((Length::points(2.0), Color::BLACK)),
        scroll: Some(SiteScroll::Both),
        focus_outline_offset: Some(Length::rem(0.25)),
        scroll_margin_block: Some(Length::rem(1.0)),
        ..Default::default()
    };
    let element = |name| {
        SemanticsRegion::new(Text::new("Details"))
            .href("/details")
            .identifier(name)
            .site_style(host.clone())
    };
    let rendered = render_test_widget(Column {
        children: vec![element("first"), element("second")],
        ..Default::default()
    });
    let links: Vec<_> = rendered
        .html
        .split("<a ")
        .skip(1)
        .map(|s| s.split_once('>').unwrap().0)
        .collect();
    assert_eq!(links.len(), 2);
    for link in links {
        assert!(link.contains("fission-site-scroll-inline fs_rules_"));
        assert!(!link.contains("style="));
    }
    let rules: Vec<_> = rendered
        .css
        .lines()
        .filter(|line| line.starts_with(".fs_rules_"))
        .collect();
    assert_eq!(rules.len(), 1);
    for declaration in [
        "width:min(80vw, 30rem)",
        "max-height:62dvh",
        "overflow:auto",
        "padding:0.500rem 0.750rem 0.500rem 0.750rem",
        "flex-shrink:0",
        "scroll-margin-block:1rem",
        ":focus{outline-offset:0.250rem}",
    ] {
        assert!(
            rules[0].contains(declaration),
            "{declaration}: {}",
            rules[0]
        );
    }
    assert!(!rendered.css.contains("first"));
    assert!(!rendered.css.contains("second"));
}

#[test]
fn typed_form_fields_and_submit_styles_target_their_native_controls() {
    use crate::{SiteForm, SiteFormField};
    let form = SiteForm::get("finder", "/find", "Find & view")
        .field(SiteFormField::hidden("source", "filter"))
        .field(SiteFormField {
            required: true,
            max_length: Some(12),
            style: Some(SiteStyle {
                focus_outline_offset: Some(Length::points(3.0)),
                ..Default::default()
            }),
            ..SiteFormField::text("query", "Search <name>")
        })
        .field(SiteFormField::checkbox(
            "stock",
            "In stock",
            "available",
            true,
        ))
        .submit_style(SiteStyle {
            layout: BoxStyle::default().width(Length::percent(100.0)),
            ..Default::default()
        });
    let rendered = render_test_widget(form);
    for markup in [
        r#"method="get""#,
        r#"name="source" value="filter""#,
        r#"name="stock" type="checkbox" checked value="available""#,
        r#"name="query" required maxlength="12""#,
        "Search &lt;name&gt;",
        "Find &amp; view",
        "fission-site-form-submit fs_rules_",
        "fission-site-form-input fs_rules_",
    ] {
        assert!(
            rendered.html.contains(markup),
            "{markup}: {}",
            rendered.html
        );
    }
    assert!(rendered.css.contains("width:100%"));
    assert!(rendered.css.contains(":focus{outline-offset:3px}"));
}

#[test]
fn focus_offset_is_applied_to_the_input_not_its_label() {
    let rendered = render_test_widget(TextInput::default().site_style(SiteStyle {
        focus_outline_offset: Some(Length::points(5.0)),
        ..Default::default()
    }));
    assert!(
        rendered
            .html
            .contains(r#"<input class="fission-site-input fs_rules_"#),
        "{}",
        rendered.html
    );
    assert!(rendered.css.contains(":focus{outline-offset:5px}"));
}
