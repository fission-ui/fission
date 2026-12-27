use super::*;
use crate::{SiteScroll, SiteStyle, SiteStyleExt};
use fission_ir::op::BoxStyle;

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
