use super::{downcast_text_input_runtime_config, TextInput};
use crate::authoring::{custom_widget, LowerWidget};
use crate::lowering::LoweringContext;
use crate::ui::Widget;
use crate::ActionEnvelope;
use fission_ir::{
    op::{PaintOp, TextRun},
    Op, WidgetId,
};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const WRAPPER_ID_PATH: u32 = u32::from_be_bytes(*b"EDIT");

/// A `TextInput` configured for source editors that need folding or multiple
/// selections. The wrapped `TextInput` remains the single source of truth for
/// the document and retains its existing public shape.
///
/// Fold ranges are display projections only: the semantic value and edit
/// offsets always refer to the original source. Selection ranges are UTF-8
/// byte ranges validated at grapheme boundaries.
#[derive(Clone, Debug)]
pub struct TextInputEditor {
    id: WidgetId,
    input: TextInput,
    input_widget: Widget,
    selections: Option<crate::TextSelectionSet>,
    folds: Vec<crate::TextFoldRange>,
    on_selection_change: Option<ActionEnvelope>,
    on_fold_toggle: Option<ActionEnvelope>,
}

impl TextInputEditor {
    /// Wraps an ordinary `TextInput` with a stable identity required for
    /// retained editor selections, fold state, and undo history.
    pub fn new(id: impl Into<WidgetId>, mut input: TextInput) -> Self {
        let id = id.into();
        input.id = Some(id);
        // The incremental text patch only updates a single source caret.
        // Rebuild this projection to keep folds and secondary carets in sync.
        input.coalesce_rebuilds_while_typing = false;
        let input_widget = input.clone().into();
        Self {
            id,
            input,
            input_widget,
            // `None` means the wrapped TextInput's ordinary single selection
            // initializes retained state. Keeping that distinction prevents
            // each app rebuild from resetting runtime-added carets.
            selections: None,
            folds: Vec::new(),
            on_selection_change: None,
            on_fold_toggle: None,
        }
    }

    /// Controls the full directional selection set. When omitted, the editor
    /// starts with the wrapped TextInput's ordinary single selection and keeps
    /// subsequent selections in retained runtime state.
    pub fn selections(mut self, selections: crate::TextSelectionSet) -> Self {
        self.selections = Some(selections);
        self.rebuild_input_widget();
        self
    }

    /// Supplies source ranges to collapse into visible placeholders. Nested
    /// folds are supported; a collapsed ancestor hides nested fold markers.
    pub fn folds(mut self, folds: impl Into<Vec<crate::TextFoldRange>>) -> Self {
        self.folds = folds.into();
        self
    }

    /// Reports selection-set changes, including grouped edits, through
    /// [`crate::ActionInput::TextSelectionSetChanged`].
    pub fn on_selection_change(mut self, action: ActionEnvelope) -> Self {
        self.on_selection_change = Some(action);
        self
    }

    /// Reports a click on a folded placeholder through
    /// [`crate::ActionInput::TextFoldToggled`]. The application owns the
    /// resulting `collapsed` value and should rebuild this editor with the
    /// updated fold list.
    pub fn on_fold_toggle(mut self, action: ActionEnvelope) -> Self {
        self.on_fold_toggle = Some(action);
        self
    }

    pub fn input(&self) -> &TextInput {
        &self.input
    }

    pub fn selection_set(&self) -> Option<&crate::TextSelectionSet> {
        self.selections.as_ref()
    }

    pub fn fold_ranges(&self) -> &[crate::TextFoldRange] {
        &self.folds
    }

    fn rebuild_input_widget(&mut self) {
        let mut input = self.input.clone();
        if let Some(selections) = &self.selections {
            input.selection = Some(selections.primary());
        }
        self.input_widget = input.into();
    }

    fn attach_runtime_config(&self, cx: &mut LoweringContext<'_>) {
        if self.input.obscure_text {
            // The masking path displays grapheme counts, not source offsets.
            // Do not install hidden secondary edit targets or fold actions.
            return;
        }
        let Some(existing) = cx
            .ir
            .custom_render_objects
            .get(&self.id)
            .and_then(downcast_text_input_runtime_config)
            .cloned()
        else {
            return;
        };
        let mut runtime = existing;
        runtime.editor = Some(TextInputEditorRuntimeConfig {
            selections: self.selections.clone(),
            initial_selection: self.input.selection.or_else(|| {
                self.input
                    .editing_value
                    .as_ref()
                    .map(|value| value.selection)
            }),
            folds: self.folds.clone(),
            on_selection_change: self.on_selection_change.clone(),
            on_fold_toggle: self.on_fold_toggle.clone(),
        });
        cx.ir
            .custom_render_objects
            .insert(self.id, Arc::new(runtime) as fission_ir::AnyRenderObject);
    }

    fn project_lowered_text(&self, cx: &mut LoweringContext<'_>) {
        let Some(semantics_node) = cx.ir.nodes.get(&self.id) else {
            return;
        };
        let Op::Semantics(semantics) = &semantics_node.op else {
            return;
        };
        let semantics = semantics.clone();
        if semantics.masked {
            // TextInput's masking path uses grapheme counts rather than source
            // byte offsets. Keep its ordinary single-selection rendering so
            // folds and secondary carets cannot expose or misaddress secrets.
            return;
        }
        let Some(source) = semantics.value.clone() else {
            return;
        };
        let text_id = super::text_input_text_node_id(self.id);
        let Some(text_node) = cx.ir.nodes.get(&text_id) else {
            return;
        };
        let Op::Paint(PaintOp::DrawRichText { runs, .. }) = &text_node.op else {
            return;
        };
        let runs = runs.clone();
        let retained_editor = cx
            .runtime_state()
            .text_edit
            .get(self.id)
            .map(|state| &state.editor);
        let folds = retained_editor
            .filter(|editor| editor.config_initialized && editor.configured_folds == self.folds)
            .map(|editor| editor.folds.clone())
            .unwrap_or_else(|| self.folds.clone());
        let selections = retained_editor
            .filter(|editor| {
                editor.config_initialized && editor.configured_selections == self.selections
            })
            .and_then(|editor| editor.selection_set.clone())
            .or_else(|| self.selections.clone())
            .or_else(|| {
                let selection = self
                    .input
                    .selection
                    .or_else(|| {
                        self.input
                            .editing_value
                            .as_ref()
                            .map(|value| value.selection)
                    })
                    .unwrap_or_else(|| {
                        crate::TextSelection::collapsed(crate::TextPosition::at_end(&source))
                    });
                crate::TextSelectionSet::new(&source, vec![selection], 0).ok()
            });
        // A live IME owns a replacement range in the unprojected source. Do not
        // hide any text until that composition has committed.
        let composing = cx
            .runtime_state
            .text_edit
            .get(self.id)
            .is_some_and(|state| state.preedit.is_some() || state.platform_composing.is_some())
            || self
                .input
                .editing_value
                .as_ref()
                .is_some_and(|value| value.composing.is_some());
        if composing {
            // Keep the normal TextInput rendering while its platform IME owns
            // the primary replacement range. Secondary carets/selections and
            // fold projections are temporarily suppressed, then restored or
            // remapped when composition commits/cancels.
            cx.ir.rich_text_caret_sets.remove(&text_id);
            return;
        }
        let Some(selections) = selections.filter(|set| set.validate(&source).is_ok()) else {
            return;
        };
        if let Some(node) = cx.ir.nodes.get_mut(&self.id) {
            if let Op::Semantics(semantics) = &mut node.op {
                let primary = selections.primary();
                // Semantics and controlled selection reconciliation both use
                // source (anchor, focus), never sorted or projected endpoints.
                semantics.text_selection =
                    Some((primary.base.utf8_offset(), primary.extent.utf8_offset()));
            }
        }
        if !folds.iter().any(|fold| fold.collapsed) && selections.selections().len() <= 1 {
            cx.ir.rich_text_caret_sets.remove(&text_id);
            return;
        }
        let projection = match crate::TextFoldProjection::new(&source, &folds) {
            Ok(projection) => projection,
            Err(error) => {
                #[cfg(debug_assertions)]
                eprintln!("Fission TextInputEditor ignored invalid fold ranges: {error}");
                return;
            }
        };
        let theme = &cx.env().theme.components.text_input;
        let tokens = &cx.env().theme.tokens;
        let focused = cx.runtime_state().interaction.is_focused(self.id);
        let caret_visible = focused
            && self.input.show_cursor
            && cx
                .runtime_state()
                .caret_visible
                .get(&self.id)
                .copied()
                .unwrap_or(true);
        let component_state = if focused {
            fission_theme::ComponentState::Focus
        } else {
            fission_theme::ComponentState::Default
        };
        let component_style = theme.resolve(self.input.size, component_state);
        let text_color = self
            .input
            .text_color
            .unwrap_or(component_style.text_color.unwrap_or(theme.text_color));
        let selection_color = self
            .input
            .selection_color
            .unwrap_or(tokens.colors.primary.with_alpha(52));
        let selection_text_color = self.input.selection_text_color.unwrap_or(text_color);
        let mut projected_runs = project_runs(&source, &runs, &folds);
        if projected_runs.is_empty() && !projection.display_text().is_empty() {
            return;
        }
        let projected_breaks = self
            .input
            .display_breaks
            .iter()
            .filter_map(|display_break| {
                map_source_offset_to_display(
                    &projection,
                    &source,
                    &folds,
                    display_break.text_offset,
                )
                .map(|text_offset| fission_ir::op::TextDisplayBreak {
                    text_offset,
                    gap_after: display_break.gap_after,
                })
            })
            .collect::<Vec<_>>();
        let projected_paragraph_styles =
            self.input
                .paragraph_styles
                .iter()
                .filter_map(|style| {
                    map_source_offset_to_display(&projection, &source, &folds, style.text_offset)
                        .map(|text_offset| fission_ir::op::TextParagraphStyleSpan {
                            text_offset,
                            ..*style
                        })
                })
                .collect::<Vec<_>>();
        let display_selections = selections
            .selections()
            .iter()
            .filter_map(|selection| {
                if selection.is_collapsed() {
                    return None;
                }
                let start = projection
                    .source_to_display(
                        &source,
                        selection.range().start.utf8_offset(),
                        crate::TextAffinity::Upstream,
                    )
                    .ok()?;
                let end = projection
                    .source_to_display(
                        &source,
                        selection.range().end.utf8_offset(),
                        crate::TextAffinity::Downstream,
                    )
                    .ok()?;
                let crate::TextFoldDisplayOffset::Display(start) = start else {
                    return None;
                };
                let crate::TextFoldDisplayOffset::Display(end) = end else {
                    return None;
                };
                Some(start.utf8_offset()..end.utf8_offset())
            })
            .collect::<Vec<_>>();
        apply_selection_styles(
            &mut projected_runs,
            &display_selections,
            selection_color,
            selection_text_color,
        );

        let primary = selections.primary();
        let caret = projection
            .source_to_display(&source, primary.extent.utf8_offset(), primary.affinity)
            .ok()
            .and_then(|offset| match offset {
                crate::TextFoldDisplayOffset::Display(position) => Some(position.utf8_offset()),
                crate::TextFoldDisplayOffset::Source(position) => Some(position.utf8_offset()),
                crate::TextFoldDisplayOffset::Placeholder {
                    source_position, ..
                } => {
                    // The primary selection is inside a collapsed range. Keep
                    // the source selection authoritative and draw its caret
                    // at the corresponding placeholder edge.
                    projection
                        .source_to_display(&source, source_position.utf8_offset(), primary.affinity)
                        .ok()
                        .and_then(|mapped| match mapped {
                            crate::TextFoldDisplayOffset::Display(position) => {
                                Some(position.utf8_offset())
                            }
                            _ => None,
                        })
                }
            });
        if let Some(node) = cx.ir.nodes.get_mut(&text_id) {
            if let Op::Paint(PaintOp::DrawRichText {
                runs,
                display_breaks,
                paragraph_styles,
                caret_index,
                ..
            }) = &mut node.op
            {
                *runs = projected_runs;
                *display_breaks = projected_breaks;
                *paragraph_styles = projected_paragraph_styles;
                *caret_index = caret_visible.then_some(caret).flatten();
            }
        }
        let mut secondary_carets = if caret_visible {
            selections
                .selections()
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != selections.primary_index())
                .filter_map(|(_, selection)| {
                    projection
                        .source_to_display(
                            &source,
                            selection.extent.utf8_offset(),
                            selection.affinity,
                        )
                        .ok()
                        .and_then(|offset| match offset {
                            crate::TextFoldDisplayOffset::Display(position)
                            | crate::TextFoldDisplayOffset::Source(position) => {
                                Some(position.utf8_offset())
                            }
                            crate::TextFoldDisplayOffset::Placeholder {
                                source_position, ..
                            } => projection
                                .source_to_display(
                                    &source,
                                    source_position.utf8_offset(),
                                    selection.affinity,
                                )
                                .ok()
                                .and_then(|mapped| match mapped {
                                    crate::TextFoldDisplayOffset::Display(position) => {
                                        Some(position.utf8_offset())
                                    }
                                    _ => None,
                                }),
                        })
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        secondary_carets.sort_unstable();
        secondary_carets.dedup();
        if secondary_carets.is_empty() {
            cx.ir.rich_text_caret_sets.remove(&text_id);
        } else {
            cx.ir.rich_text_caret_sets.insert(
                text_id,
                fission_ir::op::RichTextCaretSet {
                    indices: secondary_carets,
                    color: self.input.cursor_color.unwrap_or(theme.focus_color),
                    width: self.input.cursor_width.unwrap_or(2.0),
                    height: self.input.cursor_height,
                    radius: self.input.cursor_radius,
                },
            );
        }
        super::live_update::refresh_hashes_to_root(&mut cx.ir, text_id);
    }
}

impl LowerWidget for TextInputEditor {
    fn lower_dyn(&self, cx: &mut LoweringContext<'_>) -> WidgetId {
        let input_id = crate::internal::lower_widget(&self.input_widget, cx);
        // A conflicting input was replaced by a diagnostic, not another
        // editable field. Never attach this editor to the original owner.
        if input_id != self.id {
            return input_id;
        }
        self.attach_runtime_config(cx);
        self.project_lowered_text(cx);
        input_id
    }

    fn widget_id(&self) -> Option<WidgetId> {
        // The custom lowerer owns a structural group, not the editable
        // semantics node. Keep the public ID on the wrapped TextInput.
        Some(WidgetId::derived(self.id.as_u128(), &[WRAPPER_ID_PATH]))
    }

    fn stable_key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut hasher);
        self.selections.hash(&mut hasher);
        self.folds.hash(&mut hasher);
        hash_action(&self.on_selection_change, &mut hasher);
        hash_action(&self.on_fold_toggle, &mut hasher);
        hasher.finish()
    }

    fn children(&self) -> Vec<&Widget> {
        vec![&self.input_widget]
    }
}

fn hash_action(action: &Option<ActionEnvelope>, hasher: &mut impl Hasher) {
    match action {
        Some(action) => {
            true.hash(hasher);
            action.id.hash(hasher);
            action.payload.hash(hasher);
        }
        None => false.hash(hasher),
    }
}

impl From<TextInputEditor> for Widget {
    fn from(editor: TextInputEditor) -> Self {
        custom_widget("TextInputEditor", editor)
    }
}

fn project_runs(source: &str, runs: &[TextRun], folds: &[crate::TextFoldRange]) -> Vec<TextRun> {
    if runs.iter().map(|run| run.text.len()).sum::<usize>() != source.len()
        || !runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<String>()
            .eq(source)
    {
        return runs.to_vec();
    }
    let mut collapsed = folds
        .iter()
        .filter(|fold| fold.collapsed)
        .collect::<Vec<_>>();
    collapsed.sort_by_key(|fold| (fold.range.start, std::cmp::Reverse(fold.range.end)));
    let mut visible_folds: Vec<&crate::TextFoldRange> = Vec::new();
    for fold in collapsed {
        let start = fold.range.start.utf8_offset();
        let end = fold.range.end.utf8_offset();
        if visible_folds.last().is_some_and(|outer| {
            outer.range.start.utf8_offset() <= start && end <= outer.range.end.utf8_offset()
        }) {
            continue;
        }
        visible_folds.push(fold);
    }

    let mut projected = Vec::new();
    let mut source_cursor = 0;
    for fold in visible_folds {
        let start = fold.range.start.utf8_offset();
        let end = fold.range.end.utf8_offset();
        append_run_range(&mut projected, runs, source_cursor..start);
        if !fold.placeholder.is_empty() {
            let Some(style) = style_at_or_before(runs, start)
                .or_else(|| runs.first().map(|run| run.style.clone()))
            else {
                return runs.to_vec();
            };
            projected.push(TextRun {
                text: fold.placeholder.clone(),
                style,
            });
        }
        source_cursor = end;
    }
    append_run_range(&mut projected, runs, source_cursor..source.len());
    projected
}

fn map_source_offset_to_display(
    projection: &crate::TextFoldProjection,
    source: &str,
    folds: &[crate::TextFoldRange],
    offset: usize,
) -> Option<usize> {
    if folds.iter().any(|fold| {
        fold.collapsed
            && fold.range.start.utf8_offset() < offset
            && offset < fold.range.end.utf8_offset()
    }) {
        return None;
    }
    projection
        .source_to_display(source, offset, crate::TextAffinity::Downstream)
        .ok()
        .and_then(|mapped| match mapped {
            crate::TextFoldDisplayOffset::Display(position)
            | crate::TextFoldDisplayOffset::Source(position) => Some(position.utf8_offset()),
            crate::TextFoldDisplayOffset::Placeholder { .. } => None,
        })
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
    for run in runs {
        let run_end = run_start + run.text.len();
        if offset < run_end || offset == run_start {
            return Some(run.style.clone());
        }
        run_start = run_end;
    }
    runs.last().map(|run| run.style.clone())
}

fn apply_selection_styles(
    runs: &mut Vec<TextRun>,
    ranges: &[std::ops::Range<usize>],
    selection_color: fission_ir::op::Color,
    selection_text_color: fission_ir::op::Color,
) {
    if ranges.is_empty() {
        return;
    }
    let mut styled = Vec::new();
    let mut run_start = 0;
    for run in runs.iter() {
        let run_end = run_start + run.text.len();
        let mut boundaries = vec![0, run.text.len()];
        for range in ranges {
            let start = range.start.max(run_start);
            let end = range.end.min(run_end);
            if start < end {
                boundaries.push(start - run_start);
                boundaries.push(end - run_start);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        for pair in boundaries.windows(2) {
            let start = pair[0];
            let end = pair[1];
            if start == end {
                continue;
            }
            let mut style = run.style.clone();
            let source_start = run_start + start;
            let selected = ranges
                .iter()
                .any(|range| range.start <= source_start && source_start < range.end);
            if selected {
                style.color = selection_text_color;
                style.background_color = Some(selection_color);
                style.typography.foreground = None;
                style.typography.background = None;
            }
            styled.push(TextRun {
                text: run.text[start..end].to_owned(),
                style,
            });
        }
        run_start = run_end;
    }
    *runs = styled;
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct TextInputEditorRuntimeConfig {
    pub selections: Option<crate::TextSelectionSet>,
    pub initial_selection: Option<crate::TextSelection>,
    pub folds: Vec<crate::TextFoldRange>,
    pub on_selection_change: Option<ActionEnvelope>,
    pub on_fold_toggle: Option<ActionEnvelope>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Env, RuntimeState};

    fn lower_editor(editor: TextInputEditor, runtime: &RuntimeState) -> fission_ir::CoreIR {
        let env = Env::default();
        let widget: Widget = editor.into();
        let mut lowering = LoweringContext::new(&env, runtime, None, None);
        let root = crate::internal::lower_widget(&widget, &mut lowering);
        lowering.set_root(root);
        lowering.into_ir()
    }

    #[test]
    fn public_editor_identity_targets_the_input_not_its_structural_wrapper() {
        let id = WidgetId::explicit("editor.identity");
        let editor = TextInputEditor::new(id, TextInput::default().value("hello"));
        let mut runtime = RuntimeState::default();
        runtime.interaction.set_focused(Some(id));
        let env = Env::default();
        let mut lowering = LoweringContext::new(&env, &runtime, None, None);
        lowering.mark_text_input_scroll_dependency(id);
        let wrapper = crate::internal::lower_widget(&editor.into(), &mut lowering);
        let ir = lowering.into_ir();

        assert_ne!(wrapper, id);
        assert_eq!(ir.nodes[&id].parent, Some(wrapper));
        let Op::Semantics(semantics) = &ir.nodes[&id].op else {
            panic!("expected text input semantics");
        };
        assert!(semantics.supports_text_editing());
        assert_eq!(semantics.text_selection, Some((5, 5)));
        let scroll = crate::text_control::text_input_scroll_node_id(&ir, id).unwrap();
        assert!(ir.scroll_build_dependencies.contains(&scroll));
        let config = downcast_text_input_runtime_config(&ir.custom_render_objects[&id]).unwrap();
        assert!(config.editor.is_some());
    }

    #[test]
    fn two_editors_cannot_share_a_public_identity() {
        let id = WidgetId::explicit("editor.reused");
        let editor = TextInputEditor::new(id, TextInput::default());
        let widget: Widget = editor.into();
        let env = Env::default();
        let runtime = RuntimeState::default();
        let mut lowering = LoweringContext::new(&env, &runtime, None, None);
        crate::internal::lower_widget(&widget, &mut lowering);
        crate::internal::lower_widget(&widget, &mut lowering);
        assert!(lowering.try_into_ir().is_err());
    }

    #[test]
    fn directional_selection_preserves_anchor_and_focus_across_a_fold() {
        let id = WidgetId::explicit("editor.directional-selection");
        let source = "a hidden b";
        let mut runtime = RuntimeState::default();
        runtime.interaction.set_focused(Some(id));
        for (base, extent, visible_caret) in [(1, 9, 6), (9, 1, 1)] {
            let selection =
                crate::TextSelection::new(source, base, extent, crate::TextAffinity::Downstream)
                    .unwrap();
            let fold = crate::TextFoldRange::new(
                "body",
                crate::TextRange::new(source, 2, 8).unwrap(),
                "…",
            );
            let ir = lower_editor(
                TextInputEditor::new(id, TextInput::default().value(source))
                    .folds(vec![fold])
                    .selections(crate::TextSelectionSet::new(source, vec![selection], 0).unwrap()),
                &runtime,
            );
            let Op::Semantics(semantics) = &ir.nodes[&id].op else {
                panic!("expected text input semantics");
            };
            assert_eq!(semantics.text_selection, Some((base, extent)));
            let text_id = super::super::text_input_text_node_id(id);
            let Op::Paint(PaintOp::DrawRichText { caret_index, .. }) = &ir.nodes[&text_id].op
            else {
                panic!("expected rich text paint operation");
            };
            assert_eq!(*caret_index, Some(visible_caret));
        }
    }

    #[test]
    fn fold_projection_keeps_semantic_value_and_selection_in_source_coordinates() {
        let id = WidgetId::explicit("fold-projection.source-coordinates");
        let source = "let value = 1;\n    compute_expensive_value();\nlet next = 2;";
        let start = source.find("    compute").unwrap();
        let end = source[start..]
            .find('\n')
            .map(|offset| start + offset)
            .unwrap();
        let fold = crate::TextFoldRange::new(
            "function-body",
            crate::TextRange::new(source, start, end).unwrap(),
            " … ",
        );
        let selection = crate::TextSelection::collapsed(
            crate::TextPosition::from_utf8(source, start + 4).unwrap(),
        );
        let selections = crate::TextSelectionSet::new(source, vec![selection], 0).unwrap();
        let mut runtime = RuntimeState::default();
        runtime.interaction.set_focused(Some(id));

        let ir = lower_editor(
            TextInputEditor::new(id, TextInput::default().value(source))
                .folds(vec![fold])
                .selections(selections),
            &runtime,
        );

        let Op::Semantics(semantics) = &ir.nodes[&id].op else {
            panic!("expected text input semantics");
        };
        assert_eq!(semantics.value.as_deref(), Some(source));
        assert_eq!(semantics.text_selection, Some((start + 4, start + 4)));

        let text_id = super::super::text_input_text_node_id(id);
        let Op::Paint(PaintOp::DrawRichText {
            runs, caret_index, ..
        }) = &ir.nodes[&text_id].op
        else {
            panic!("expected rich text paint operation");
        };
        let display_text = format!("{} … {}", &source[..start], &source[end..]);
        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            display_text
        );
        assert_eq!(
            *caret_index,
            Some(source[..start].len() + " … ".len()),
            "a source caret inside the fold should paint at the placeholder's trailing edge"
        );
    }

    #[test]
    fn secondary_carets_are_painted_but_primary_accessibility_selection_stays_in_source() {
        let id = WidgetId::explicit("multi-caret.source-coordinates");
        let source = "alpha beta gamma";
        let selections = crate::TextSelectionSet::new(
            source,
            vec![
                crate::TextSelection::collapsed(crate::TextPosition::from_utf8(source, 0).unwrap()),
                crate::TextSelection::collapsed(crate::TextPosition::from_utf8(source, 6).unwrap()),
                crate::TextSelection::collapsed(
                    crate::TextPosition::from_utf8(source, 11).unwrap(),
                ),
            ],
            1,
        )
        .unwrap();
        let mut runtime = RuntimeState::default();
        runtime.interaction.set_focused(Some(id));

        let mut input = TextInput::default().value(source);
        input.coalesce_rebuilds_while_typing = true;
        let ir = lower_editor(
            TextInputEditor::new(id, input).selections(selections),
            &runtime,
        );
        assert!(!ir.coalesced_text_inputs.contains(&id));

        let Op::Semantics(semantics) = &ir.nodes[&id].op else {
            panic!("expected text input semantics");
        };
        assert_eq!(semantics.value.as_deref(), Some(source));
        assert_eq!(semantics.text_selection, Some((6, 6)));
        let text_id = super::super::text_input_text_node_id(id);
        assert_eq!(ir.rich_text_caret_sets[&text_id].indices, [0, 11]);
        let Op::Paint(PaintOp::DrawRichText { caret_index, .. }) = &ir.nodes[&text_id].op else {
            panic!("expected rich text paint operation");
        };
        assert_eq!(*caret_index, Some(6));
    }
}
