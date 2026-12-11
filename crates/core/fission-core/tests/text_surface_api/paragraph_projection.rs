use super::*;

#[test]
fn text_widgets_lower_display_breaks_without_changing_run_text() {
    let text = "one\ntwo";
    let display_break = TextDisplayBreak {
        text_offset: "one\n".len(),
        gap_after: 24.0,
    };
    let widgets: [Widget; 2] = [
        Text::new(text).display_breaks(vec![display_break]).into(),
        RichText::new(vec![RichTextRun::new("one\n"), RichTextRun::new("two")])
            .display_breaks(vec![display_break])
            .into(),
    ];

    for widget in widgets {
        let ir = lower_node(widget);
        let (runs, breaks) = paint_ops(&ir)
            .find_map(|op| match op {
                PaintOp::DrawRichText {
                    runs,
                    display_breaks,
                    ..
                } => Some((runs, display_breaks)),
                _ => None,
            })
            .expect("rich text paint op");
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            text
        );
        assert_eq!(breaks.as_slice(), &[display_break]);
    }
}

#[test]
fn text_input_lowers_paragraph_styles_into_shared_layout_boundaries() {
    let text = "first paragraph\nsecond paragraph";
    let second_start = "first paragraph\n".len();
    let ir = lower_node(
        TextInput {
            value: text.into(),
            multiline: true,
            paragraph_styles: vec![
                TextParagraphStyleSpan {
                    text_offset: 0,
                    style: TextParagraphLayoutStyle {
                        indent: 0.0,
                        text_align: TextAlign::Start,
                        text_direction: TextDirection::Ltr,
                    },
                },
                TextParagraphStyleSpan {
                    text_offset: second_start,
                    style: TextParagraphLayoutStyle {
                        indent: 28.0,
                        text_align: TextAlign::End,
                        text_direction: TextDirection::Ltr,
                    },
                },
            ],
            ..Default::default()
        }
        .into(),
    );

    let (runs, paragraph_styles) = paint_ops(&ir)
        .find_map(|op| match op {
            PaintOp::DrawRichText {
                runs,
                paragraph_styles,
                ..
            } => Some((runs, paragraph_styles)),
            _ => None,
        })
        .expect("TextInput rich-text paint op");

    assert_eq!(
        runs.iter().map(|run| run.text.as_str()).collect::<String>(),
        text,
        "paragraph layout metadata does not change the editable value"
    );
    assert_eq!(paragraph_styles.len(), 2);
    assert_eq!(paragraph_styles[0].text_offset, 0);
    assert_eq!(paragraph_styles[1].text_offset, second_start);
    assert_eq!(paragraph_styles[1].style.indent, 28.0);
    assert_eq!(paragraph_styles[1].style.text_align, TextAlign::End);
    let layout_nodes = fission_core::internal::build_layout_tree(&ir, &Env::default());
    let layout_styles = layout_nodes
        .iter()
        .find(|node| node.rich_text.is_some())
        .expect("TextInput layout node")
        .paragraph_styles
        .clone();
    assert_eq!(layout_styles.as_slice(), paragraph_styles.as_slice());
    let semantic_value = ir
        .nodes
        .values()
        .find_map(|node| match &node.op {
            Op::Semantics(semantics) if semantics.role == fission_ir::Role::TextInput => {
                semantics.value.as_deref()
            }
            _ => None,
        })
        .expect("TextInput semantics");
    assert_eq!(
        semantic_value, text,
        "layout styles are absent from semantics"
    );
}

#[test]
fn multiline_text_input_adds_neutral_paragraph_boundaries_for_rendering() {
    let text = "first line\nsecond line";
    let multiline = lower_node(
        TextInput {
            value: text.into(),
            multiline: true,
            ..Default::default()
        }
        .into(),
    );
    let single_line = lower_node(TextInput::default().value(text).into());

    let paragraph_styles = |ir: &CoreIR| {
        paint_ops(ir)
            .find_map(|op| match op {
                PaintOp::DrawRichText {
                    paragraph_styles, ..
                } => Some(paragraph_styles.clone()),
                _ => None,
            })
            .expect("TextInput rich-text paint op")
    };

    assert_eq!(
        paragraph_styles(&multiline),
        vec![TextParagraphStyleSpan {
            text_offset: 0,
            style: TextParagraphLayoutStyle::default(),
        }],
        "a neutral initial style activates hard-line paragraph segmentation"
    );
    assert!(
        paragraph_styles(&single_line).is_empty(),
        "single-line inputs retain their existing layout path"
    );

    let layout_nodes = fission_core::internal::build_layout_tree(&multiline, &Env::default());
    let layout_styles = layout_nodes
        .iter()
        .find(|node| node.rich_text.is_some())
        .expect("multiline TextInput layout node")
        .paragraph_styles
        .clone();
    assert_eq!(layout_styles, paragraph_styles(&multiline));

    let semantic_value = multiline
        .nodes
        .values()
        .find_map(|node| match &node.op {
            Op::Semantics(semantics) if semantics.role == fission_ir::Role::TextInput => {
                semantics.value.as_deref()
            }
            _ => None,
        })
        .expect("TextInput semantics");
    assert_eq!(
        semantic_value, text,
        "segmentation does not change the value"
    );
}
