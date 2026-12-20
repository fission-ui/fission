use fission_core::{Env, ScrollStateMap};
use fission_ir::op::{Color, PaintOp, TextRun, TextStyle};
use fission_ir::{CoreIR, Op, RichTextCaretSet, WidgetId};
use fission_layout::{LayoutNodeGeometry, LayoutRect, LayoutSize, LayoutSnapshot};
use fission_shell_terminal::{TerminalFrame, TerminalRenderer};

fn render(
    runs: &[&str],
    width: u16,
    height: u16,
    primary: usize,
    secondary: &[usize],
) -> TerminalFrame {
    let id = WidgetId::explicit("rich");
    let mut ir = CoreIR::new();
    let runs = runs
        .iter()
        .enumerate()
        .map(|(index, text)| TextRun {
            text: text.to_string(),
            style: TextStyle {
                font_size: 12.0,
                color: Color::BLACK,
                underline: index == 1,
                font_family: None,
                locale: None,
                font_weight: 400,
                font_style: Default::default(),
                line_height: None,
                letter_spacing: 0.0,
                background_color: None,
                typography: Default::default(),
            },
        })
        .collect();
    ir.add_node(
        id,
        Op::Paint(PaintOp::DrawRichText {
            runs,
            wrap: true,
            display_breaks: vec![],
            paragraph_styles: vec![],
            caret_index: Some(primary),
            caret_color: Some(Color::BLACK),
            caret_width: None,
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        }),
        vec![],
    );
    ir.set_root(id);
    ir.rich_text_caret_sets.insert(
        id,
        RichTextCaretSet {
            indices: secondary.to_vec(),
            color: Color::WHITE,
            width: 1.0,
            height: None,
            radius: None,
        },
    );
    let size = LayoutSize::new(width.into(), height.into());
    let mut layout = LayoutSnapshot::new(size);
    layout.nodes.insert(
        id,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, size.width, size.height),
            content_size: size,
        },
    );
    TerminalRenderer::from_theme(&Env::default().theme)
        .render(&ir, &layout, &ScrollStateMap::default(), width, height)
        .expect("render rich text")
}

#[test]
fn styled_runs_share_a_line_with_primary_and_secondary_carets() {
    let frame = render(&["ab", "cd"], 6, 1, 4, &[1]);
    assert_eq!(frame.as_plain_text(), "a|cd| ");
    assert!(frame.get(2, 0).unwrap().style.underline);
}

#[test]
fn caret_at_soft_wrap_follows_the_wide_glyph_across_styles() {
    let frame = render(&["abc", "界d\ne"], 4, 3, 3, &[8, 6]);
    assert_eq!(frame.as_plain_text(), "abc \n| | \n|   ");
}
