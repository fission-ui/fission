use super::text_input_text_node_id;
use crate::env::TextEditState;
use fission_ir::{
    op::{PaintOp, TextRun},
    CoreIR, Op, WidgetId,
};
use fission_text_engine::TextBuffer;
use std::hash::{Hash, Hasher};

/// Applies a committed, unmasked text edit to the retained TextInput IR.
///
/// This deliberately declines unsupported cases so the shell can fall back to
/// a complete authored-tree rebuild. In particular, placeholder display and
/// IME composition and range highlights need widget configuration that is not
/// represented by the current paint node alone.
pub(crate) fn patch_live_text_input(
    ir: &mut CoreIR,
    input_id: WidgetId,
    state: &TextEditState,
) -> bool {
    if !ir.coalesced_text_inputs.contains(&input_id)
        || state.preedit.is_some()
        || state.platform_composing.is_some()
    {
        return false;
    }

    let Some(semantics_node) = ir.nodes.get(&input_id) else {
        return false;
    };
    let Op::Semantics(semantics) = &semantics_node.op else {
        return false;
    };
    let previous_selection = semantics.text_selection.unwrap_or_default();
    if semantics.masked
        || state.anchor != state.caret
        || previous_selection.0 != previous_selection.1
    {
        // Selection color is written into the runs by normal TextInput
        // lowering. Don't reuse it when a range appears or is collapsed.
        return false;
    }
    let old_text = semantics.value.as_deref().unwrap_or_default();
    let text_id = text_input_text_node_id(input_id);
    let Some(text_node) = ir.nodes.get(&text_id) else {
        return false;
    };
    let Op::Paint(PaintOp::DrawRichText { runs, .. }) = &text_node.op else {
        return false;
    };

    if !displayed_runs_match_text(runs, old_text) {
        // A placeholder or another display projection is present. The widget
        // lowering path has the configuration required to render it correctly.
        return false;
    }
    if runs.is_empty() && !state.buffer.is_empty() {
        // The text paint node has no style to inherit yet. Rebuild once so the
        // widget's normal lowering path can create the first visible run.
        return false;
    }

    let caret_index = Some(state.caret);
    let selection = (state.anchor, state.caret);
    let previous_caret = match &text_node.op {
        Op::Paint(PaintOp::DrawRichText { caret_index, .. }) => *caret_index,
        _ => None,
    };
    let append_suffix = appended_suffix(old_text, previous_selection, state, !runs.is_empty());
    let buffer_matches_old_text =
        append_suffix.is_some() || buffer_matches_text(&state.buffer, old_text);
    let fallback_text =
        (!buffer_matches_old_text && append_suffix.is_none()).then(|| state.committed_text());
    let text_changed = append_suffix.is_some()
        || fallback_text
            .as_ref()
            .is_some_and(|new_text| new_text != old_text);
    let changed = text_changed || caret_index != previous_caret || selection != previous_selection;
    if !changed {
        return false;
    }

    let next_runs = (text_changed && append_suffix.is_none())
        .then(|| splice_runs(runs, old_text, fallback_text.as_deref().unwrap_or_default()));

    if let Some(node) = ir.nodes.get_mut(&text_id) {
        if let Op::Paint(PaintOp::DrawRichText {
            runs,
            caret_index: current_caret,
            ..
        }) = &mut node.op
        {
            if let Some(suffix) = append_suffix {
                append_text_to_last_run(runs, suffix);
            } else if let Some(next_runs) = next_runs {
                *runs = next_runs;
            }
            *current_caret = caret_index;
        }
    }
    if let Some(node) = ir.nodes.get_mut(&input_id) {
        if let Op::Semantics(semantics) = &mut node.op {
            if let Some(suffix) = append_suffix {
                semantics
                    .value
                    .get_or_insert_with(String::new)
                    .push_str(suffix);
            } else if let Some(new_text) = fallback_text {
                semantics.value = Some(new_text);
            }
            semantics.text_selection = Some(selection);
            semantics.ime_preedit_range = None;
            semantics.ime_preedit_cursor_range = None;
        }
    }
    refresh_hashes_to_root(ir, text_id);
    refresh_hashes_to_root(ir, input_id);
    true
}

fn displayed_runs_match_text(runs: &[TextRun], text: &str) -> bool {
    runs.iter()
        .flat_map(|run| run.text.bytes())
        .eq(text.bytes())
}

fn buffer_matches_text(buffer: &TextBuffer, text: &str) -> bool {
    buffer
        .text()
        .chunks()
        .flat_map(|chunk| chunk.bytes())
        .eq(text.bytes())
}

fn appended_suffix<'a>(
    old_text: &str,
    previous_selection: (usize, usize),
    state: &'a TextEditState,
    has_run: bool,
) -> Option<&'a str> {
    let entry = state.history.undo_stack.last()?;
    let [edit] = entry.transaction.edits.as_slice() else {
        return None;
    };
    let old_len = old_text.len();
    if !has_run
        || edit.new_text.is_empty()
        || !edit.old_text.is_empty()
        || edit.range != (old_len..old_len)
        || previous_selection != (old_len, old_len)
        || entry.before_caret != old_len
        || entry.before_anchor != old_len
    {
        return None;
    }

    let end = old_len.checked_add(edit.new_text.len())?;
    if state.anchor != end
        || state.caret != end
        || entry.after_caret != end
        || entry.after_anchor != end
    {
        return None;
    }

    let buffer = &state.buffer;
    if buffer.len_bytes() != end
        || !buffer.slice(0..old_len).chars().eq(old_text.chars())
        || !buffer.slice(old_len..end).chars().eq(edit.new_text.chars())
    {
        return None;
    }
    Some(edit.new_text.as_str())
}

fn append_text_to_last_run(runs: &mut Vec<TextRun>, suffix: &str) {
    if let Some(last) = runs.last_mut() {
        last.text.push_str(suffix);
    }
    while runs.len() > 1 {
        let last_index = runs.len() - 1;
        if runs[last_index - 1].style != runs[last_index].style {
            break;
        }
        let trailing = runs.pop().expect("last run exists");
        runs.last_mut()
            .expect("previous run exists")
            .text
            .push_str(&trailing.text);
    }
}

fn splice_runs(runs: &[TextRun], old_text: &str, new_text: &str) -> Vec<TextRun> {
    let prefix = common_prefix_len(old_text, new_text);
    let max_suffix = old_text
        .len()
        .saturating_sub(prefix)
        .min(new_text.len().saturating_sub(prefix));
    let suffix = common_suffix_len(old_text, new_text, max_suffix);
    let old_end = old_text.len() - suffix;
    let new_end = new_text.len() - suffix;
    let mut next = Vec::with_capacity(runs.len().saturating_add(2));
    append_run_range(&mut next, runs, 0..prefix);

    if prefix < new_end {
        if let Some(style) = style_at_or_before(runs, prefix) {
            next.push(TextRun {
                text: new_text[prefix..new_end].to_owned(),
                style,
            });
        }
    }

    append_run_range(&mut next, runs, old_end..old_text.len());
    merge_adjacent_runs(&mut next);

    if next.is_empty() {
        if let Some(style) = runs.first().map(|run| run.style.clone()) {
            next.push(TextRun {
                text: String::new(),
                style,
            });
        }
    }
    next
}

fn common_prefix_len(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(left, right)| left == right)
        .map(|(ch, _)| ch.len_utf8())
        .sum()
}

fn common_suffix_len(left: &str, right: &str, max_bytes: usize) -> usize {
    let mut left_chars = left.chars().rev();
    let mut right_chars = right.chars().rev();
    let mut suffix = 0;
    loop {
        let (Some(left), Some(right)) = (left_chars.next(), right_chars.next()) else {
            break;
        };
        if left != right || suffix + left.len_utf8() > max_bytes {
            break;
        }
        suffix += left.len_utf8();
    }
    suffix
}

fn append_run_range(output: &mut Vec<TextRun>, runs: &[TextRun], range: std::ops::Range<usize>) {
    if range.is_empty() {
        return;
    }
    let mut run_start = 0;
    for run in runs {
        let run_end = run_start + run.text.len();
        let start = range.start.max(run_start);
        let end = range.end.min(run_end);
        if start < end {
            output.push(TextRun {
                text: run.text[start - run_start..end - run_start].to_owned(),
                style: run.style.clone(),
            });
        }
        run_start = run_end;
        if run_start >= range.end {
            break;
        }
    }
}

fn style_at_or_before(runs: &[TextRun], offset: usize) -> Option<fission_ir::op::TextStyle> {
    let mut run_start = 0;
    let mut preceding = None;
    for run in runs {
        let run_end = run_start + run.text.len();
        if offset > run_start && offset <= run_end {
            return Some(run.style.clone());
        }
        if offset == run_start && preceding.is_none() {
            return Some(run.style.clone());
        }
        if run_end <= offset {
            preceding = Some(run.style.clone());
        }
        run_start = run_end;
    }
    preceding.or_else(|| runs.first().map(|run| run.style.clone()))
}

fn merge_adjacent_runs(runs: &mut Vec<TextRun>) {
    let mut merged: Vec<TextRun> = Vec::with_capacity(runs.len());
    for run in runs.drain(..) {
        if let Some(last) = merged.last_mut() {
            if last.style == run.style {
                last.text.push_str(&run.text);
                continue;
            }
        }
        merged.push(run);
    }
    *runs = merged;
}

pub(super) fn refresh_hashes_to_root(ir: &mut CoreIR, start: WidgetId) {
    let mut current = Some(start);
    while let Some(id) = current {
        let Some(node) = ir.nodes.get(&id) else {
            break;
        };
        let parent = node.parent;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        node.op.hash(&mut hasher);
        node.composite.hash(&mut hasher);
        for child_id in &node.children {
            if let Some(child) = ir.nodes.get(child_id) {
                child.hash.hash(&mut hasher);
            }
            child_id.hash(&mut hasher);
        }
        let hash = hasher.finish();
        if let Some(node) = ir.nodes.get_mut(&id) {
            node.hash = hash;
        }
        current = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::{patch_live_text_input, refresh_hashes_to_root, splice_runs};
    use crate::env::TextEditState;
    use fission_ir::{
        op::{Color, Op, PaintOp, TextRun, TextStyle},
        semantics::Semantics,
        CoreIR, WidgetId,
    };

    fn text_style(color: Color) -> TextStyle {
        TextStyle {
            font_size: 14.0,
            color,
            underline: false,
            font_family: None,
            locale: None,
            font_weight: 400,
            font_style: Default::default(),
            line_height: None,
            letter_spacing: 0.0,
            background_color: None,
            typography: Default::default(),
        }
    }

    fn color(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    #[test]
    fn run_splice_preserves_surrounding_syntax_styles_and_unicode_boundaries() {
        let keyword = text_style(color(0, 0, 255));
        let plain = text_style(color(0, 0, 0));
        let runs = vec![
            TextRun {
                text: "fn".into(),
                style: keyword.clone(),
            },
            TextRun {
                text: " main() { \"é\" }".into(),
                style: plain.clone(),
            },
        ];

        let next = splice_runs(&runs, "fn main() { \"é\" }", "fn main() { \"ø\" }");
        let rendered = next.iter().map(|run| run.text.as_str()).collect::<String>();
        assert_eq!(rendered, "fn main() { \"ø\" }");
        assert_eq!(next[0].style, keyword);
        assert!(next[1..].iter().all(|run| run.style == plain));
    }

    #[test]
    fn live_patch_updates_text_selection_and_retained_hashes() {
        let input_id = WidgetId::from_u128(17);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        let mut semantics = Semantics::default();
        semantics.value = Some("cat".into());
        semantics.text_selection = Some((3, 3));
        let paint = Op::Paint(PaintOp::DrawRichText {
            runs: vec![TextRun {
                text: "cat".into(),
                style: text_style(color(0, 0, 0)),
            }],
            display_breaks: Vec::new(),
            paragraph_styles: Vec::new(),
            wrap: true,
            caret_index: Some(3),
            caret_color: Some(color(0, 0, 0)),
            caret_width: Some(1.0),
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        });
        let input = Op::Semantics(semantics);
        ir.add_node(text_id, paint.clone(), Vec::new());
        ir.add_node(input_id, input.clone(), vec![text_id]);
        ir.set_root(input_id);
        refresh_hashes_to_root(&mut ir, text_id);
        let old_root_hash = ir.nodes[&input_id].hash;

        let mut state = TextEditState::default();
        state.sync_from_model("cat");
        state.apply_edit(1..2, "u", 2, 2);

        assert!(patch_live_text_input(&mut ir, input_id, &state));
        let Op::Semantics(semantics) = &ir.nodes[&input_id].op else {
            panic!("input semantics node");
        };
        assert_eq!(semantics.value.as_deref(), Some("cut"));
        assert_eq!(semantics.text_selection, Some((2, 2)));
        let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &ir.nodes[&text_id].op
        else {
            panic!("text paint node");
        };
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            "cut"
        );
        assert_eq!(*caret_index, Some(2));
        assert_ne!(ir.nodes[&input_id].hash, old_root_hash);
    }

    #[test]
    fn live_patch_appends_to_the_final_styled_run_without_rebuilding_the_prefix() {
        let input_id = WidgetId::from_u128(20);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let keyword = text_style(color(0, 0, 255));
        let plain = text_style(color(0, 0, 0));
        let mut final_run = String::with_capacity(16);
        final_run.push('t');
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![
                    TextRun {
                        text: "ca".into(),
                        style: keyword.clone(),
                    },
                    TextRun {
                        text: final_run,
                        style: plain.clone(),
                    },
                ],
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: Some(3),
                caret_color: Some(color(0, 0, 0)),
                caret_width: Some(1.0),
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        let mut semantics = Semantics::default();
        semantics.value = Some("cat".into());
        semantics.text_selection = Some((3, 3));
        ir.add_node(input_id, Op::Semantics(semantics), vec![text_id]);
        ir.set_root(input_id);
        let (prefix_pointer, final_run_pointer) = match &ir.nodes[&text_id].op {
            Op::Paint(PaintOp::DrawRichText { runs, .. }) => {
                (runs[0].text.as_ptr(), runs[1].text.as_ptr())
            }
            _ => panic!("text paint node"),
        };

        let mut state = TextEditState::default();
        state.sync_from_model("cat");
        state.caret = 3;
        state.anchor = 3;
        state.apply_edit(3..3, "é", 5, 5);

        assert!(patch_live_text_input(&mut ir, input_id, &state));
        let Op::Semantics(semantics) = &ir.nodes[&input_id].op else {
            panic!("input semantics node");
        };
        assert_eq!(semantics.value.as_deref(), Some("caté"));
        assert_eq!(semantics.text_selection, Some((5, 5)));
        let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &ir.nodes[&text_id].op
        else {
            panic!("text paint node");
        };
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "ca");
        assert_eq!(runs[0].text.as_ptr(), prefix_pointer);
        assert_eq!(runs[1].text, "té");
        assert_eq!(runs[1].text.as_ptr(), final_run_pointer);
        assert_eq!(runs[0].style, keyword);
        assert_eq!(runs[1].style, plain);
        assert_eq!(*caret_index, Some(5));

        state.apply_edit(5..5, "!", 6, 6);
        assert!(patch_live_text_input(&mut ir, input_id, &state));
        let Op::Semantics(semantics) = &ir.nodes[&input_id].op else {
            panic!("input semantics node");
        };
        assert_eq!(semantics.value.as_deref(), Some("caté!"));
        assert_eq!(semantics.text_selection, Some((6, 6)));
        let Op::Paint(PaintOp::DrawRichText { runs, .. }) = &ir.nodes[&text_id].op else {
            panic!("text paint node");
        };
        assert_eq!(runs[1].text, "té!");
        assert_eq!(runs[0].text.as_ptr(), prefix_pointer);
        assert_eq!(runs[1].text.as_ptr(), final_run_pointer);
    }

    #[test]
    fn caret_only_patch_keeps_the_existing_text_allocation() {
        let input_id = WidgetId::from_u128(21);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![TextRun {
                    text: "cat".into(),
                    style: text_style(color(0, 0, 0)),
                }],
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: Some(3),
                caret_color: Some(color(0, 0, 0)),
                caret_width: Some(1.0),
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        let mut semantics = Semantics::default();
        semantics.value = Some("cat".into());
        semantics.text_selection = Some((3, 3));
        ir.add_node(input_id, Op::Semantics(semantics), vec![text_id]);
        ir.set_root(input_id);
        let text_pointer = match &ir.nodes[&text_id].op {
            Op::Paint(PaintOp::DrawRichText { runs, .. }) => runs[0].text.as_ptr(),
            _ => panic!("text paint node"),
        };

        let mut state = TextEditState::default();
        state.sync_from_model("cat");
        state.caret = 1;
        state.anchor = 1;

        assert!(patch_live_text_input(&mut ir, input_id, &state));
        let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &ir.nodes[&text_id].op
        else {
            panic!("text paint node");
        };
        assert_eq!(runs[0].text, "cat");
        assert_eq!(runs[0].text.as_ptr(), text_pointer);
        assert_eq!(*caret_index, Some(1));
    }

    #[test]
    fn append_patch_stays_correct_after_external_model_replaces_the_buffer() {
        let input_id = WidgetId::from_u128(22);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![TextRun {
                    text: "cat".into(),
                    style: text_style(color(0, 0, 0)),
                }],
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: Some(3),
                caret_color: Some(color(0, 0, 0)),
                caret_width: Some(1.0),
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        let mut semantics = Semantics::default();
        semantics.value = Some("cat".into());
        semantics.text_selection = Some((3, 3));
        ir.add_node(input_id, Op::Semantics(semantics), vec![text_id]);
        ir.set_root(input_id);

        let mut state = TextEditState::default();
        state.sync_from_model("cat");
        state.caret = 3;
        state.anchor = 3;
        state.apply_edit(3..3, "é", 5, 5);
        assert!(patch_live_text_input(&mut ir, input_id, &state));
        assert_eq!(state.buffer.revision(), 1);

        // Simulate a full app rebuild with an external model value. The text
        // buffer is replaced and its local revision restarts at zero; a later
        // append reaches revision one again and must still patch the new text.
        if let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&input_id).unwrap().op {
            semantics.value = Some("dog".into());
            semantics.text_selection = Some((3, 3));
        }
        if let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &mut ir.nodes.get_mut(&text_id).unwrap().op
        {
            runs[0].text = "dog".into();
            *caret_index = Some(3);
        }
        state.sync_from_model("dog");
        state.apply_edit(3..3, "!", 4, 4);
        assert_eq!(state.buffer.revision(), 1);

        assert!(patch_live_text_input(&mut ir, input_id, &state));
        let Op::Semantics(semantics) = &ir.nodes[&input_id].op else {
            panic!("input semantics node");
        };
        assert_eq!(semantics.value.as_deref(), Some("dog!"));
        let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &ir.nodes[&text_id].op
        else {
            panic!("text paint node");
        };
        assert_eq!(runs[0].text, "dog!");
        assert_eq!(*caret_index, Some(4));
    }

    #[test]
    fn range_selection_changes_use_the_normal_paint_projection() {
        let input_id = WidgetId::from_u128(23);
        let text_id = super::text_input_text_node_id(input_id);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![TextRun {
                    text: "cat".into(),
                    style: text_style(Color::BLACK),
                }],
                display_breaks: vec![],
                paragraph_styles: vec![],
                wrap: true,
                caret_index: Some(3),
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            vec![],
        );
        ir.add_node(
            input_id,
            Op::Semantics(Semantics {
                value: Some("cat".into()),
                text_selection: Some((3, 3)),
                ..Default::default()
            }),
            vec![text_id],
        );
        let mut state = TextEditState::default();
        state.sync_from_model("cat");
        state.anchor = 1;
        state.caret = 3;
        assert!(!patch_live_text_input(&mut ir, input_id, &state));

        let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&input_id).unwrap().op else {
            panic!("expected input semantics");
        };
        semantics.text_selection = Some((1, 3));
        state.anchor = 3;
        assert!(!patch_live_text_input(&mut ir, input_id, &state));
    }

    #[test]
    fn live_patch_declines_placeholder_projection() {
        let input_id = WidgetId::from_u128(18);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![TextRun {
                    text: "Search".into(),
                    style: text_style(color(150, 150, 150)),
                }],
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        let mut semantics = Semantics::default();
        semantics.value = Some(String::new());
        ir.add_node(input_id, Op::Semantics(semantics), vec![text_id]);
        let mut state = TextEditState::default();
        state.apply_edit(0..0, "x", 1, 1);
        assert!(!patch_live_text_input(&mut ir, input_id, &state));
    }

    #[test]
    fn live_patch_declines_first_character_when_empty_input_has_no_style_run() {
        let input_id = WidgetId::from_u128(19);
        let text_id = WidgetId::derived(input_id.as_u128(), &[902]);
        let mut ir = CoreIR::new();
        ir.coalesced_text_inputs.insert(input_id);
        ir.add_node(
            text_id,
            Op::Paint(PaintOp::DrawRichText {
                runs: Vec::new(),
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: Some(0),
                caret_color: Some(color(0, 0, 0)),
                caret_width: Some(1.0),
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        let mut semantics = Semantics::default();
        semantics.value = Some(String::new());
        ir.add_node(input_id, Op::Semantics(semantics), vec![text_id]);
        let mut state = TextEditState::default();
        state.apply_edit(0..0, "x", 1, 1);

        assert!(!patch_live_text_input(&mut ir, input_id, &state));
    }
}
