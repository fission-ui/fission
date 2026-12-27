//! Generate media queries for a single set of grid children.

use super::*;
use fission_ir::op::{BoxGridPlacement, GridTemplate};
use std::fmt::Write;

impl HtmlRenderer<'_> {
    pub(super) fn grid_style(
        &mut self,
        node: &CoreNode,
        layout: &LayoutOp,
    ) -> (String, Vec<String>) {
        let class = "fission-site-grid";
        match layout {
            LayoutOp::Grid {
                columns,
                rows,
                column_gap,
                row_gap,
                padding,
            } => (
                class.into(),
                grid_layout_style(columns, rows, *column_gap, *row_gap, *padding),
            ),
            LayoutOp::ResponsiveGrid {
                base,
                breakpoints,
                padding,
            } => {
                let mut style = vec!["display:grid".into()];
                push_padding(&mut style, *padding);
                let mut rules = String::new();
                // Include every previously positioned cell in each subsequent
                // template, even when it returns to auto placement.
                let mut count = 0;
                let mut template = |rules: &mut String, template: &GridTemplate| {
                    count = count
                        .max(template.placements.len())
                        .min(node.children.len());
                    write_template(rules, template);
                    for (i, id) in node.children.iter().take(count).enumerate() {
                        let cell = template
                            .placements
                            .get(i)
                            .copied()
                            .unwrap_or_else(|| authored_placement(self.ir.nodes.get(id)));
                        write_placement(rules, i + 1, cell);
                    }
                };
                template(&mut rules, base);
                for case in breakpoints {
                    write!(
                        rules,
                        "@media (min-width:{}){{",
                        length_css(&case.min_width())
                    )
                    .unwrap();
                    template(&mut rules, &case.template);
                    rules.push('}');
                }
                (
                    format!("{class} {}", self.styles.scoped_rules(rules)),
                    style,
                )
            }
            _ => unreachable!("only grids have grid tracks"),
        }
    }
}

fn authored_placement(node: Option<&CoreNode>) -> BoxGridPlacement {
    match node.map(|n| &n.op) {
        Some(Op::Layout(LayoutOp::GridItem {
            row_start,
            row_end,
            col_start,
            col_end,
        })) => BoxGridPlacement {
            row_start: *row_start,
            row_end: *row_end,
            col_start: *col_start,
            col_end: *col_end,
        },
        Some(Op::Layout(LayoutOp::StyledBox { style, .. })) => style.grid.unwrap_or_default(),
        _ => BoxGridPlacement::default(),
    }
}

fn write_template(rules: &mut String, template: &GridTemplate) {
    let tracks = |tracks: &[GridTrack]| {
        if tracks.is_empty() {
            "none".into()
        } else {
            grid_tracks(tracks)
        }
    };
    let gap = |value: &Option<Length>| value.as_ref().map(length_css).unwrap_or_else(|| "0".into());
    write!(rules,
        "&{{grid-template-columns:{};grid-template-rows:{};column-gap:{};row-gap:{};align-items:{}}}",
        tracks(&template.columns), tracks(&template.rows), gap(&template.column_gap),
        gap(&template.row_gap), box_alignment_css(template.align_items)
    ).unwrap();
}

fn write_placement(rules: &mut String, index: usize, placement: BoxGridPlacement) {
    write!(rules, "&>:nth-child({index}){{grid-area:").unwrap();
    for (i, line) in [
        placement.row_start,
        placement.col_start,
        placement.row_end,
        placement.col_end,
    ]
    .into_iter()
    .enumerate()
    {
        if i != 0 {
            rules.push('/');
        }
        match line {
            GridPlacement::Auto => rules.push_str("auto"),
            GridPlacement::Line(line) => write!(rules, "{line}").unwrap(),
            GridPlacement::Span(n) => write!(rules, "span {n}").unwrap(),
        }
    }
    rules.push('}');
}
