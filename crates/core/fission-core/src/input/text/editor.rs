use super::*;
use crate::TextSelection;
use std::borrow::Cow;

impl TextInputController {
    pub(super) fn handle_editor_insert(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        text: &str,
        source: crate::TextEditSource,
    ) -> Option<bool> {
        let config = Self::runtime_config(ctx, focused_id)?.editor?;
        if semantics.disabled || semantics.read_only {
            return Some(true);
        }
        let state = ctx.text_edit.get(focused_id)?;
        if state.preedit.is_some() || state.platform_composing.is_some() {
            // While an IME owns the primary range, native composition remains
            // a single-selection operation. Do not apply a second edit path.
            return None;
        }
        let value = state.editing_value();
        let selections = state
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        let primary = selections.primary().range();
        let replacement = Self::prepare_inserted_text(
            semantics,
            &value.text,
            primary.start.utf8_offset(),
            primary.end.utf8_offset(),
            text,
        );
        let Some(replacement) = replacement else {
            return Some(true);
        };
        Some(self.apply_editor_replacement(
            ctx,
            focused_id,
            semantics,
            &config,
            &selections,
            &replacement,
            source,
        ))
    }

    pub(super) fn handle_editor_key(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        key_code: &KeyCode,
        modifiers: u8,
    ) -> Option<bool> {
        let runtime = Self::runtime_config(ctx, focused_id)?;
        runtime.editor.as_ref()?;
        if ctx
            .text_edit
            .get(focused_id)
            .is_some_and(|state| state.preedit.is_some() || state.platform_composing.is_some())
        {
            // The platform IME owns the primary range until composition ends.
            return None;
        }
        let value = ctx.text_edit.get_mut_or_default(focused_id).editing_value();
        let selections = ctx
            .text_edit
            .get(focused_id)?
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        let primary_shortcut = ctx.editing_convention.has_primary_shortcut(modifiers)
            && !ctx.editing_convention.is_alt_gr(modifiers);
        let word_modifier = ctx.editing_convention.has_word_modifier(modifiers);
        let is_apple = ctx.editing_convention.is_apple();
        let shift = Self::has_shift(modifiers);

        if let KeyCode::Char(ch) = key_code {
            if primary_shortcut {
                let command = match ch.to_ascii_lowercase() {
                    'a' => Some(EditingCommand::SelectAll),
                    'c' => Some(EditingCommand::Copy),
                    'x' => Some(EditingCommand::Cut),
                    'v' => Some(EditingCommand::Paste(
                        ctx.clipboard
                            .and_then(|clipboard| clipboard.get_text())
                            .unwrap_or_default(),
                    )),
                    'z' if shift => Some(EditingCommand::Redo),
                    'z' => Some(EditingCommand::Undo),
                    'y' if !is_apple => Some(EditingCommand::Redo),
                    _ => None,
                };
                return command.map(|command| {
                    self.handle_editor_editing_command(ctx, focused_id, semantics, &command)
                        .unwrap_or(false)
                });
            }
            if ctx.editing_convention.is_alt_gr(modifiers)
                || (!Self::has_ctrl(modifiers)
                    && !Self::has_alt(modifiers)
                    && !Self::has_super(modifiers))
            {
                return self.handle_editor_insert(
                    ctx,
                    focused_id,
                    semantics,
                    &ch.to_string(),
                    crate::TextEditSource::Keyboard,
                );
            }
            return None;
        }

        match key_code {
            KeyCode::Space => self.handle_editor_insert(
                ctx,
                focused_id,
                semantics,
                " ",
                crate::TextEditSource::Keyboard,
            ),
            KeyCode::Enter if semantics.multiline && (!runtime.submit_on_enter || shift) => self
                .handle_editor_insert(
                    ctx,
                    focused_id,
                    semantics,
                    "\n",
                    crate::TextEditSource::Keyboard,
                ),
            KeyCode::Tab if semantics.capture_tab => self.handle_editor_insert(
                ctx,
                focused_id,
                semantics,
                "    ",
                crate::TextEditSource::Keyboard,
            ),
            KeyCode::Backspace | KeyCode::Delete => {
                let direction = if *key_code == KeyCode::Backspace {
                    crate::TextEditDirection::Backward
                } else {
                    crate::TextEditDirection::Forward
                };
                let boundary = if is_apple && Self::has_super(modifiers) {
                    crate::TextEditBoundary::Line
                } else if word_modifier {
                    crate::TextEditBoundary::Word
                } else {
                    crate::TextEditBoundary::Grapheme
                };
                self.handle_editor_text_edit_command(
                    ctx,
                    focused_id,
                    semantics,
                    &crate::TextEditCommand::Delete {
                        direction,
                        boundary,
                        source: crate::TextEditSource::Keyboard,
                    },
                )
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                let forward = matches!(key_code, KeyCode::Right | KeyCode::End);
                let mut moved = Vec::with_capacity(selections.selections().len());
                for selection in selections.selections() {
                    let range = selection.range();
                    let extent = selection.extent.utf8_offset();
                    let target = match key_code {
                        KeyCode::Left | KeyCode::Right => {
                            if !shift
                                && !word_modifier
                                && !(is_apple && Self::has_super(modifiers))
                                && !range.is_collapsed()
                            {
                                if forward {
                                    range.end.utf8_offset()
                                } else {
                                    range.start.utf8_offset()
                                }
                            } else if is_apple && Self::has_super(modifiers) {
                                let (start, end) = Self::current_line_bounds(
                                    ctx,
                                    focused_id,
                                    semantics,
                                    &value.text,
                                    extent,
                                );
                                if forward {
                                    end
                                } else {
                                    start
                                }
                            } else if word_modifier {
                                editor_word_boundary(ctx, focused_id, &value.text, extent, forward)
                            } else if forward {
                                next_visible_boundary(ctx, focused_id, &value.text, extent)
                            } else {
                                previous_visible_boundary(ctx, focused_id, &value.text, extent)
                            }
                        }
                        KeyCode::Home if !is_apple && Self::has_ctrl(modifiers) => 0,
                        KeyCode::End if !is_apple && Self::has_ctrl(modifiers) => value.text.len(),
                        KeyCode::Home => {
                            Self::current_line_bounds(
                                ctx,
                                focused_id,
                                semantics,
                                &value.text,
                                extent,
                            )
                            .0
                        }
                        KeyCode::End => {
                            Self::current_line_bounds(
                                ctx,
                                focused_id,
                                semantics,
                                &value.text,
                                extent,
                            )
                            .1
                        }
                        _ => unreachable!(),
                    };
                    moved.push(
                        TextSelection::new(
                            &value.text,
                            if shift {
                                selection.base.utf8_offset()
                            } else {
                                target
                            },
                            target,
                            selection.affinity,
                        )
                        .ok()?,
                    );
                }
                let moved =
                    crate::TextSelectionSet::new(&value.text, moved, selections.primary_index())
                        .ok()?;
                Some(self.set_editor_selection_set(
                    ctx,
                    focused_id,
                    semantics,
                    moved,
                    crate::TextEditSource::Keyboard,
                ))
            }
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                let is_up = matches!(key_code, KeyCode::Up | KeyCode::PageUp);
                let by_page = matches!(key_code, KeyCode::PageUp | KeyCode::PageDown);
                let by_document = !by_page && is_apple && Self::has_super(modifiers);
                if !by_document && !semantics.multiline {
                    return None;
                }
                let mut moved = Vec::with_capacity(selections.selections().len());
                for selection in selections.selections() {
                    let target = if by_document {
                        if is_up {
                            0
                        } else {
                            value.text.len()
                        }
                    } else {
                        let Some(target) = Self::vertical_navigation_target(
                            ctx,
                            focused_id,
                            &value.text,
                            selection.extent.utf8_offset(),
                            is_up,
                            by_page,
                        ) else {
                            // Match ordinary multiline TextInput behavior when
                            // no text measurer is installed: consume the key
                            // without inventing a source offset.
                            return Some(true);
                        };
                        target
                    };
                    moved.push(
                        TextSelection::new(
                            &value.text,
                            if shift {
                                selection.base.utf8_offset()
                            } else {
                                target
                            },
                            target,
                            selection.affinity,
                        )
                        .ok()?,
                    );
                }
                let moved =
                    crate::TextSelectionSet::new(&value.text, moved, selections.primary_index())
                        .ok()?;
                Some(self.set_editor_selection_set(
                    ctx,
                    focused_id,
                    semantics,
                    moved,
                    crate::TextEditSource::Keyboard,
                ))
            }
            _ => None,
        }
    }

    pub(super) fn handle_editor_text_edit_command(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        command: &crate::TextEditCommand,
    ) -> Option<bool> {
        let config = Self::runtime_config(ctx, focused_id)?.editor?;
        let state = ctx.text_edit.get(focused_id)?;
        if state.preedit.is_some() || state.platform_composing.is_some() {
            return None;
        }
        let value = state.editing_value();
        let selections = state
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        match command {
            crate::TextEditCommand::Replace {
                range,
                text,
                source,
            } => {
                // A caller can target an arbitrary source range independently
                // of the current selection. Never fan that edit out to other
                // carets. Only keyboard typing at the primary is simultaneous.
                if *source != crate::TextEditSource::Keyboard
                    || *range != selections.primary().range()
                    || text.is_empty()
                {
                    return None;
                }
                if semantics.disabled || semantics.read_only {
                    return Some(true);
                }
                let primary = selections.primary().range();
                let replacement = Self::prepare_inserted_text(
                    semantics,
                    &value.text,
                    primary.start.utf8_offset(),
                    primary.end.utf8_offset(),
                    text,
                );
                let Some(replacement) = replacement else {
                    return Some(true);
                };
                Some(self.apply_editor_replacement(
                    ctx,
                    focused_id,
                    semantics,
                    &config,
                    &selections,
                    &replacement,
                    *source,
                ))
            }
            crate::TextEditCommand::SetSelection { selection, source } => {
                let mut next = selections.selections().to_vec();
                next[selections.primary_index()] = *selection;
                let next =
                    crate::TextSelectionSet::new(&value.text, next, selections.primary_index())
                        .ok()?;
                Some(self.set_editor_selection_set(ctx, focused_id, semantics, next, *source))
            }
            crate::TextEditCommand::Delete {
                direction,
                boundary,
                source,
            } => {
                if semantics.disabled || semantics.read_only {
                    return Some(true);
                }
                let mut ranges = Vec::with_capacity(selections.selections().len());
                for selection in selections.selections() {
                    let selected = selection.range();
                    let (start, end) = if !selected.is_collapsed() {
                        (selected.start.utf8_offset(), selected.end.utf8_offset())
                    } else {
                        let caret = selection.extent.utf8_offset();
                        let target = match (direction, boundary) {
                            (
                                crate::TextEditDirection::Backward,
                                crate::TextEditBoundary::Grapheme,
                            ) => previous_visible_boundary(ctx, focused_id, &value.text, caret),
                            (
                                crate::TextEditDirection::Forward,
                                crate::TextEditBoundary::Grapheme,
                            ) => next_visible_boundary(ctx, focused_id, &value.text, caret),
                            (crate::TextEditDirection::Backward, crate::TextEditBoundary::Word) => {
                                editor_word_boundary(ctx, focused_id, &value.text, caret, false)
                            }
                            (crate::TextEditDirection::Forward, crate::TextEditBoundary::Word) => {
                                editor_word_boundary(ctx, focused_id, &value.text, caret, true)
                            }
                            (
                                crate::TextEditDirection::Backward,
                                crate::TextEditBoundary::Line | crate::TextEditBoundary::Paragraph,
                            ) => {
                                Self::current_line_bounds(
                                    ctx,
                                    focused_id,
                                    semantics,
                                    &value.text,
                                    caret,
                                )
                                .0
                            }
                            (
                                crate::TextEditDirection::Forward,
                                crate::TextEditBoundary::Line | crate::TextEditBoundary::Paragraph,
                            ) => {
                                Self::current_line_bounds(
                                    ctx,
                                    focused_id,
                                    semantics,
                                    &value.text,
                                    caret,
                                )
                                .1
                            }
                            (
                                crate::TextEditDirection::Backward,
                                crate::TextEditBoundary::Document,
                            ) => 0,
                            (
                                crate::TextEditDirection::Forward,
                                crate::TextEditBoundary::Document,
                            ) => value.text.len(),
                        };
                        (caret.min(target), caret.max(target))
                    };
                    ranges.push(
                        TextSelection::new(&value.text, start, end, selection.affinity).ok()?,
                    );
                }
                let ranges =
                    crate::TextSelectionSet::new(&value.text, ranges, selections.primary_index())
                        .ok()?;
                Some(self.apply_editor_replacement(
                    ctx, focused_id, semantics, &config, &ranges, "", *source,
                ))
            }
            crate::TextEditCommand::MoveSelection {
                direction,
                boundary,
                extend,
                source,
            } => {
                let mut moved = Vec::with_capacity(selections.selections().len());
                for selection in selections.selections() {
                    let extent = selection.extent.utf8_offset();
                    let target = match (direction, boundary) {
                        (crate::TextEditDirection::Backward, crate::TextEditBoundary::Grapheme) => {
                            previous_visible_boundary(ctx, focused_id, &value.text, extent)
                        }
                        (crate::TextEditDirection::Forward, crate::TextEditBoundary::Grapheme) => {
                            next_visible_boundary(ctx, focused_id, &value.text, extent)
                        }
                        (crate::TextEditDirection::Backward, crate::TextEditBoundary::Word) => {
                            editor_word_boundary(ctx, focused_id, &value.text, extent, false)
                        }
                        (crate::TextEditDirection::Forward, crate::TextEditBoundary::Word) => {
                            editor_word_boundary(ctx, focused_id, &value.text, extent, true)
                        }
                        (
                            crate::TextEditDirection::Backward,
                            crate::TextEditBoundary::Line | crate::TextEditBoundary::Paragraph,
                        ) => {
                            Self::current_line_bounds(
                                ctx,
                                focused_id,
                                semantics,
                                &value.text,
                                extent,
                            )
                            .0
                        }
                        (
                            crate::TextEditDirection::Forward,
                            crate::TextEditBoundary::Line | crate::TextEditBoundary::Paragraph,
                        ) => {
                            Self::current_line_bounds(
                                ctx,
                                focused_id,
                                semantics,
                                &value.text,
                                extent,
                            )
                            .1
                        }
                        (crate::TextEditDirection::Backward, crate::TextEditBoundary::Document) => {
                            0
                        }
                        (crate::TextEditDirection::Forward, crate::TextEditBoundary::Document) => {
                            value.text.len()
                        }
                    };
                    moved.push(
                        TextSelection::new(
                            &value.text,
                            if *extend {
                                selection.base.utf8_offset()
                            } else {
                                target
                            },
                            target,
                            selection.affinity,
                        )
                        .ok()?,
                    );
                }
                let moved =
                    crate::TextSelectionSet::new(&value.text, moved, selections.primary_index())
                        .ok()?;
                Some(self.set_editor_selection_set(ctx, focused_id, semantics, moved, *source))
            }
            _ => None,
        }
    }

    pub(super) fn handle_editor_editing_command(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        command: &EditingCommand,
    ) -> Option<bool> {
        let config = Self::runtime_config(ctx, focused_id)?.editor?;
        let state = ctx.text_edit.get(focused_id)?;
        if state.preedit.is_some() || state.platform_composing.is_some() {
            // While composition is active, only the primary platform range is
            // valid; leave clipboard commands to the ordinary TextInput path.
            return None;
        }
        let value = state.editing_value();
        let selections = state
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        let selected_text = || {
            selections
                .selections()
                .iter()
                .filter_map(|selection| {
                    let range = selection.range();
                    (!range.is_collapsed()).then(|| {
                        value.text[range.start.utf8_offset()..range.end.utf8_offset()].to_owned()
                    })
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        match command {
            EditingCommand::Copy => {
                let text = selected_text();
                if !text.is_empty() {
                    if let Some(clipboard) = ctx.clipboard {
                        clipboard.set_text(&text);
                    }
                }
            }
            EditingCommand::Cut => {
                let text = selected_text();
                if !text.is_empty() {
                    if let Some(clipboard) = ctx.clipboard {
                        clipboard.set_text(&text);
                    }
                    if !semantics.read_only && !semantics.disabled {
                        return Some(self.apply_editor_replacement(
                            ctx,
                            focused_id,
                            semantics,
                            &config,
                            &selections,
                            "",
                            crate::TextEditSource::Clipboard,
                        ));
                    }
                }
            }
            EditingCommand::Paste(text) => {
                if semantics.read_only || semantics.disabled {
                    return Some(true);
                }
                if !text.is_empty() {
                    let primary = selections.primary().range();
                    if let Some(text) = Self::prepare_inserted_text(
                        semantics,
                        &value.text,
                        primary.start.utf8_offset(),
                        primary.end.utf8_offset(),
                        text,
                    ) {
                        return Some(self.apply_editor_replacement(
                            ctx,
                            focused_id,
                            semantics,
                            &config,
                            &selections,
                            &text,
                            crate::TextEditSource::Clipboard,
                        ));
                    }
                }
            }
            EditingCommand::SelectAll => {
                let selection = TextSelection::new(
                    &value.text,
                    0,
                    value.text.len(),
                    crate::TextAffinity::Downstream,
                )
                .ok()?;
                let selection_set =
                    crate::TextSelectionSet::new(&value.text, vec![selection], 0).ok()?;
                return Some(self.set_editor_selection_set(
                    ctx,
                    focused_id,
                    semantics,
                    selection_set,
                    crate::TextEditSource::Keyboard,
                ));
            }
            EditingCommand::Undo | EditingCommand::Redo => {
                if semantics.read_only || semantics.disabled {
                    return Some(true);
                }
                let result = {
                    let state = ctx.text_edit.get_mut_or_default(focused_id);
                    match command {
                        EditingCommand::Undo => state.undo(),
                        EditingCommand::Redo => state.redo(),
                        _ => unreachable!(),
                    }
                };
                if let Some((text, caret, anchor)) = result {
                    self.dispatch_change(
                        ctx,
                        semantics,
                        focused_id,
                        text,
                        crate::TextEditSource::Keyboard,
                    );
                    Self::dispatch_editor_selection_change(
                        ctx,
                        focused_id,
                        crate::TextEditSource::Keyboard,
                    );
                    Self::dispatch_cursor_change_from(
                        ctx,
                        semantics,
                        focused_id,
                        caret,
                        anchor,
                        crate::TextEditSource::Keyboard,
                    );
                }
            }
        }
        let displayed_value = ctx
            .text_edit
            .get(focused_id)
            .map(|state| state.committed_text())
            .unwrap_or(value.text);
        Self::sync_text_input_affordances(
            ctx,
            focused_id,
            semantics,
            &displayed_value,
            false,
            None,
        );
        Some(true)
    }

    fn apply_editor_replacement(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        config: &crate::ui::widgets::text_input::TextInputEditorRuntimeConfig,
        selections: &crate::TextSelectionSet,
        replacement: &str,
        source: crate::TextEditSource,
    ) -> bool {
        if semantics.disabled || semantics.read_only {
            return true;
        }
        let old_value = ctx.text_edit.get_mut_or_default(focused_id).editing_value();
        let mut formatters = semantics.input_formatters.clone();
        if !semantics.multiline && !formatters.contains(&InputFormatter::SingleLine) {
            formatters.push(InputFormatter::SingleLine);
        }
        let runtime = Self::runtime_config(ctx, focused_id);
        let pipeline = crate::TextEditPipeline {
            formatters,
            custom_formatters: runtime
                .as_ref()
                .map(|config| config.custom_input_formatters.clone())
                .unwrap_or_default(),
            max_length: semantics.max_length,
            max_length_enforcement: semantics.max_length_enforcement,
        };
        let insert = |selection: &TextSelection| {
            if replacement == "\n"
                && source == crate::TextEditSource::Keyboard
                && semantics.auto_indent
            {
                Cow::Owned(Self::indented_newline(
                    &old_value.text,
                    selection.extent.utf8_offset(),
                ))
            } else {
                Cow::Borrowed(replacement)
            }
        };
        let Ok((result, transaction)) =
            pipeline.apply_selection_set_with(&old_value, selections, insert, source)
        else {
            return true;
        };
        if result.old_value == result.new_value {
            return true;
        }
        let state = ctx.text_edit.get_mut_or_default(focused_id);
        let selection_changed = state.editor.selection_set.as_ref() != Some(&result.new_selections);
        let text_changed = result.old_value.text != result.new_value.text;
        if !text_changed {
            if selection_changed {
                let state = ctx.text_edit.get_mut_or_default(focused_id);
                state.editor.selection_set = Some(result.new_selections.clone());
                let primary = result.new_selections.primary();
                state.caret = primary.extent.utf8_offset();
                state.anchor = primary.base.utf8_offset();
                state.clear_preedit();
                Self::dispatch_editor_selection_change(ctx, focused_id, source);
                Self::dispatch_cursor_change_from(
                    ctx,
                    semantics,
                    focused_id,
                    primary.extent.utf8_offset(),
                    primary.base.utf8_offset(),
                    source,
                );
            }
            return true;
        }

        let next_value = result.new_value.clone();
        let next_selections = result.new_selections.clone();
        let previous_folds = config
            .on_fold_toggle
            .as_ref()
            .map(|_| state.editor.folds.clone());
        state.commit_editor_transaction(transaction, next_selections);
        if let Some(previous) = previous_folds {
            Self::dispatch_fold_changes(ctx, focused_id, &previous);
        }
        if !self.dispatch_edit_result(
            ctx,
            semantics,
            focused_id,
            crate::TextEditResult {
                old_value: result.old_value,
                new_value: next_value.clone(),
                source,
                phase: crate::TextEditPhase::Committed,
            },
        ) {
            Self::auto_scroll_textinput(ctx, focused_id);
        }
        if selection_changed {
            Self::dispatch_editor_selection_change(ctx, focused_id, source);
        }
        Self::dispatch_cursor_change_from(
            ctx,
            semantics,
            focused_id,
            next_value.selection.extent.utf8_offset(),
            next_value.selection.base.utf8_offset(),
            source,
        );
        Self::sync_text_input_affordances(
            ctx,
            focused_id,
            semantics,
            &next_value.text,
            false,
            None,
        );
        true
    }

    pub(super) fn set_editor_selection_set(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        selections: crate::TextSelectionSet,
        source: crate::TextEditSource,
    ) -> bool {
        let old = ctx
            .text_edit
            .get(focused_id)
            .and_then(|state| state.editor.selection_set.clone());
        if old.as_ref() == Some(&selections) {
            return true;
        }
        let primary = selections.primary();
        let state = ctx.text_edit.get_mut_or_default(focused_id);
        state.editor.selection_set = Some(selections);
        state.caret = primary.extent.utf8_offset();
        state.anchor = primary.base.utf8_offset();
        state.clear_preedit();
        Self::auto_scroll_textinput(ctx, focused_id);
        Self::dispatch_editor_selection_change(ctx, focused_id, source);
        Self::dispatch_cursor_change_from(
            ctx,
            semantics,
            focused_id,
            primary.extent.utf8_offset(),
            primary.base.utf8_offset(),
            source,
        );
        let value = ctx.text_edit.get(focused_id).unwrap().committed_text();
        Self::sync_text_input_affordances(ctx, focused_id, semantics, &value, false, None);
        true
    }

    pub(super) fn set_editor_pointer_selection(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        offset: usize,
        extend_primary: bool,
        add_caret: bool,
    ) -> Option<bool> {
        let state = ctx.text_edit.get(focused_id)?;
        let value = state.editing_value();
        let selections = state
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        let offset = crate::TextPosition::floor(&value.text, offset).utf8_offset();
        let next = if extend_primary {
            let mut next = selections.selections().to_vec();
            let primary = selections.primary();
            next[selections.primary_index()] = TextSelection::new(
                &value.text,
                primary.base.utf8_offset(),
                offset,
                primary.affinity,
            )
            .ok()?;
            crate::TextSelectionSet::new(&value.text, next, selections.primary_index()).ok()?
        } else if add_caret {
            let mut next = selections.selections().to_vec();
            next.push(TextSelection::collapsed(
                crate::TextPosition::from_utf8(&value.text, offset).ok()?,
            ));
            let primary = next.len() - 1;
            crate::TextSelectionSet::new(&value.text, next, primary).ok()?
        } else {
            let caret =
                TextSelection::collapsed(crate::TextPosition::from_utf8(&value.text, offset).ok()?);
            crate::TextSelectionSet::new(&value.text, vec![caret], 0).ok()?
        };
        Some(self.set_editor_selection_set(
            ctx,
            focused_id,
            semantics,
            next,
            crate::TextEditSource::Pointer,
        ))
    }

    pub(super) fn set_editor_handle_selection(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        handle: crate::env::TextSelectionHandleKind,
        offset: usize,
    ) -> Option<bool> {
        let state = ctx.text_edit.get(focused_id)?;
        let value = state.editing_value();
        let selections = state
            .editor
            .selection_set
            .clone()
            .or_else(|| single_selection_set(&value.text, value.selection))?;
        let primary = selections.primary();
        let offset = crate::TextPosition::floor(&value.text, offset).utf8_offset();
        let (base, extent) = match handle {
            crate::env::TextSelectionHandleKind::Caret => (offset, offset),
            crate::env::TextSelectionHandleKind::Start if primary.base <= primary.extent => {
                (offset, primary.extent.utf8_offset())
            }
            crate::env::TextSelectionHandleKind::Start => (primary.base.utf8_offset(), offset),
            crate::env::TextSelectionHandleKind::End if primary.base <= primary.extent => {
                (primary.base.utf8_offset(), offset)
            }
            crate::env::TextSelectionHandleKind::End => (offset, primary.extent.utf8_offset()),
        };
        let changed = TextSelection::new(&value.text, base, extent, primary.affinity).ok()?;
        let mut next = selections.selections().to_vec();
        next[selections.primary_index()] = changed;
        let next =
            crate::TextSelectionSet::new(&value.text, next, selections.primary_index()).ok()?;
        Some(self.set_editor_selection_set(
            ctx,
            focused_id,
            semantics,
            next,
            crate::TextEditSource::Pointer,
        ))
    }

    pub(super) fn expand_editor_fold_from_pointer(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        identifier: &str,
    ) -> bool {
        let (source, fold_range) = {
            let Some(state) = ctx.text_edit.states.get_mut(&focused_id) else {
                return true;
            };
            let Some(fold) = state
                .editor
                .folds
                .iter_mut()
                .find(|fold| fold.identifier == identifier && fold.collapsed)
            else {
                return true;
            };
            fold.collapsed = false;
            let range = fold.range;
            (state.committed_text(), range)
        };
        let Some(selection) = crate::TextSelection::new(
            &source,
            fold_range.start.utf8_offset(),
            fold_range.start.utf8_offset(),
            crate::TextAffinity::Downstream,
        )
        .ok() else {
            return true;
        };
        if let Ok(selections) = crate::TextSelectionSet::new(&source, vec![selection], 0) {
            self.set_editor_selection_set(
                ctx,
                focused_id,
                semantics,
                selections,
                crate::TextEditSource::Pointer,
            );
        }
        if let Some(action) = Self::runtime_config(ctx, focused_id)
            .and_then(|config| config.editor)
            .and_then(|config| config.on_fold_toggle)
        {
            let input = crate::input::scoped_action_input(
                ctx.ir,
                focused_id,
                crate::ActionInput::TextFoldToggled {
                    identifier: identifier.to_owned(),
                    collapsed: false,
                },
            );
            ctx.dispatched_actions.push((focused_id, action, input));
        }
        true
    }

    pub(super) fn dispatch_editor_selection_change(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        _source: crate::TextEditSource,
    ) {
        let Some(config) = Self::runtime_config(ctx, focused_id).and_then(|config| config.editor)
        else {
            return;
        };
        let Some(action) = config.on_selection_change else {
            return;
        };
        let Some(selections) = ctx
            .text_edit
            .get(focused_id)
            .and_then(|state| state.editor.selection_set.clone())
        else {
            return;
        };
        let input = crate::input::scoped_action_input(
            ctx.ir,
            focused_id,
            crate::ActionInput::TextSelectionSetChanged(selections),
        );
        ctx.dispatched_actions.push((focused_id, action, input));
    }

    /// Compare committed fold states only. An invalid edit or a formatter
    /// returning the previous value must not expand a fold or send an action.
    pub(super) fn dispatch_fold_changes(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        previous: &[crate::TextFoldRange],
    ) {
        let Some(action) = Self::runtime_config(ctx, focused_id)
            .and_then(|config| config.editor)
            .and_then(|editor| editor.on_fold_toggle)
        else {
            return;
        };
        let Some(state) = ctx.text_edit.get(focused_id) else {
            return;
        };
        for fold in previous {
            let collapsed = state
                .editor
                .folds
                .iter()
                .find(|current| current.identifier == fold.identifier)
                .is_some_and(|current| current.collapsed);
            if collapsed != fold.collapsed {
                let input = crate::input::scoped_action_input(
                    ctx.ir,
                    focused_id,
                    crate::ActionInput::TextFoldToggled {
                        identifier: fold.identifier.clone(),
                        collapsed,
                    },
                );
                ctx.dispatched_actions
                    .push((focused_id, action.clone(), input));
            }
        }
    }
}

fn single_selection_set(text: &str, selection: TextSelection) -> Option<crate::TextSelectionSet> {
    crate::TextSelectionSet::new(text, vec![selection], 0).ok()
}

fn editor_word_boundary(
    ctx: &ControllerContext<'_>,
    focused_id: WidgetId,
    text: &str,
    offset: usize,
    forward: bool,
) -> usize {
    if let Some(edge) = outer_fold_edge(ctx, focused_id, offset, forward) {
        return edge;
    }

    let Some(projection) = TextInputController::editor_fold_projection(ctx, focused_id, text)
    else {
        return if forward {
            TextInputController::next_word_boundary(text, offset)
        } else {
            TextInputController::prev_word_boundary(text, offset)
        };
    };

    let affinity = if forward {
        crate::TextAffinity::Downstream
    } else {
        crate::TextAffinity::Upstream
    };
    let display_offset = projection
        .source_to_display(text, offset, affinity)
        .ok()
        .map(|mapped| match mapped {
            crate::TextFoldDisplayOffset::Display(position)
            | crate::TextFoldDisplayOffset::Source(position) => position.utf8_offset(),
            crate::TextFoldDisplayOffset::Placeholder {
                source_position, ..
            } => source_position.utf8_offset(),
        })
        .unwrap_or(offset.min(projection.display_text().len()));
    let display_text = projection.display_text();
    let display_target = if forward {
        TextInputController::next_word_boundary(display_text, display_offset)
    } else {
        TextInputController::prev_word_boundary(display_text, display_offset)
    };

    projection
        .display_to_source(text, display_target, affinity)
        .ok()
        .map(|mapped| match mapped {
            crate::TextFoldDisplayOffset::Display(position)
            | crate::TextFoldDisplayOffset::Source(position) => position.utf8_offset(),
            crate::TextFoldDisplayOffset::Placeholder {
                source_position, ..
            } => source_position.utf8_offset(),
        })
        .unwrap_or(offset.min(text.len()))
}

/// Only the outer placeholder is visible, regardless of the order in which
/// nested folds were supplied. Never move a caret into a hidden inner fold.
fn outer_fold_edge(
    ctx: &ControllerContext,
    focused_id: WidgetId,
    offset: usize,
    forward: bool,
) -> Option<usize> {
    ctx.text_edit
        .get(focused_id)?
        .editor
        .folds
        .iter()
        .filter(|fold| fold.collapsed)
        .filter_map(|fold| {
            let start = fold.range.start.utf8_offset();
            let end = fold.range.end.utf8_offset();
            if forward {
                (start <= offset && offset < end).then_some(end)
            } else {
                (start < offset && offset <= end).then_some(start)
            }
        })
        .max_by_key(|edge| edge.abs_diff(offset))
}

fn next_visible_boundary(
    ctx: &ControllerContext,
    focused_id: WidgetId,
    text: &str,
    offset: usize,
) -> usize {
    outer_fold_edge(ctx, focused_id, offset, true)
        .unwrap_or_else(|| TextInputController::next_grapheme_boundary(text, offset))
}

fn previous_visible_boundary(
    ctx: &ControllerContext,
    focused_id: WidgetId,
    text: &str,
    offset: usize,
) -> usize {
    outer_fold_edge(ctx, focused_id, offset, false)
        .unwrap_or_else(|| TextInputController::prev_grapheme_boundary(text, offset))
}
