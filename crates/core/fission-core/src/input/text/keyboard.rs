use super::*;

impl TextInputController {
    pub(super) fn indented_newline(value: &str, caret: usize) -> String {
        let start = value[..caret].rfind('\n').map_or(0, |index| index + 1);
        let mut newline = String::from("\n");
        newline.extend(
            value[start..]
                .chars()
                .take_while(|c| matches!(c, ' ' | '\t')),
        );
        newline
    }

    pub(super) fn handle_key_with_produced_text(
        &mut self,
        ctx: &mut ControllerContext,
        key_code: KeyCode,
        modifiers: u8,
        text: &str,
    ) -> bool {
        let shortcut = ctx.editing_convention.has_primary_shortcut(modifiers)
            && !ctx.editing_convention.is_alt_gr(modifiers);
        let text_key = matches!(key_code, KeyCode::Char(_) | KeyCode::Space);
        // Control chords are commands on every host, AltGr aside, even when the platform also
        // reports the letter as produced text, as browsers do.
        let control_chord =
            Self::has_ctrl(modifiers) && !ctx.editing_convention.is_alt_gr(modifiers);
        if shortcut || control_chord || !text_key || text.is_empty() {
            return self.handle_key(ctx, key_code, modifiers);
        }
        let Some(focused_id) = ctx.interaction.focused else {
            return false;
        };
        let Some(semantics) = Self::text_input_semantics(ctx, focused_id) else {
            return Self::dispatch_text_entry(
                ctx,
                crate::TextEntryInput {
                    text: text.to_owned(),
                    source: crate::TextEditSource::Keyboard,
                    phase: crate::TextEntryPhase::Committed,
                    cursor: None,
                },
            );
        };
        if semantics.disabled || semantics.read_only {
            return true;
        }
        Self::sync_runtime_state(
            ctx,
            focused_id,
            semantics.value.as_deref().unwrap_or_default(),
        );
        if let Some(handled) = self.handle_editor_insert(
            ctx,
            focused_id,
            &semantics,
            text,
            crate::TextEditSource::Keyboard,
        ) {
            return handled;
        }
        let value = ctx.text_edit.get_mut_or_default(focused_id).editing_value();
        self.handle_text_edit_command(
            ctx,
            crate::TextEditCommand::Replace {
                range: value.selection_range(),
                text: text.to_string(),
                source: crate::TextEditSource::Keyboard,
            },
        )
    }

    pub(super) fn handle_key(
        &mut self,
        ctx: &mut ControllerContext,
        key_code: KeyCode,
        modifiers: u8,
    ) -> bool {
        let focused_id = if let Some(id) = ctx.interaction.focused {
            id
        } else {
            return false;
        };

        let Some(semantics) = Self::text_input_semantics(ctx, focused_id) else {
            if key_code == KeyCode::Space && modifiers == 0 {
                return Self::dispatch_text_entry(
                    ctx,
                    crate::TextEntryInput {
                        text: " ".into(),
                        source: crate::TextEditSource::Keyboard,
                        phase: crate::TextEntryPhase::Committed,
                        cursor: None,
                    },
                );
            }
            return false;
        };
        let semantics = &semantics;
        let submit_on_enter = key_code == KeyCode::Enter
            && !semantics.disabled
            && ctx
                .ir
                .custom_render_objects
                .get(&focused_id)
                .and_then(downcast_text_input_runtime_config)
                .is_some_and(|config| config.submit_on_enter);
        if submit_on_enter {
            // Some hosts forward key events during composition. Enter here belongs to
            // the IME; keep the composing value intact until its commit event.
            if ctx
                .text_edit
                .get(focused_id)
                .is_some_and(|state| state.preedit.is_some() || state.platform_composing.is_some())
            {
                return true;
            }
            // Preserve any host/application handling of modified Return shortcuts.
            if modifiers != 0 && modifiers != MOD_SHIFT {
                return false;
            }
        }

        if semantics.disabled {
            return false;
        }
        if Self::runtime_config(ctx, focused_id).is_some_and(|config| config.editor.is_some()) {
            Self::sync_runtime_state(
                ctx,
                focused_id,
                semantics.value.as_deref().unwrap_or_default(),
            );
            if let Some(handled) =
                self.handle_editor_key(ctx, focused_id, semantics, &key_code, modifiers)
            {
                return handled;
            }
        }

        let (value, mut caret, mut anchor) =
            Self::resolve_editing_value(ctx, focused_id, semantics.value.as_deref().unwrap_or(""));
        if let Some(st) = ctx.text_edit.states.get_mut(&focused_id) {
            st.clear_preedit();
        }

        caret = Self::clamp_caret_to_value(&value, caret);
        anchor = Self::clamp_caret_to_value(&value, anchor);

        let sel = if caret != anchor {
            Some((caret.min(anchor), caret.max(anchor)))
        } else {
            None
        };

        // Logic for state changes
        let mut next_caret = caret;
        let mut next_anchor = anchor;
        let mut next_edit: Option<(std::ops::Range<usize>, String)> = None;
        let mut handled = false;

        let read_only = semantics.read_only;
        let disabled = semantics.disabled;
        let convention = ctx.editing_convention;
        let is_apple = convention.is_apple();
        let shift = Self::has_shift(modifiers);
        let primary_shortcut =
            convention.has_primary_shortcut(modifiers) && !convention.is_alt_gr(modifiers);
        let word_modifier = convention.has_word_modifier(modifiers);

        if disabled {
            return false;
        }

        match key_code {
            KeyCode::Space => {
                if read_only {
                    handled = true;
                } else {
                    let (s, e) = sel.unwrap_or((caret, caret));
                    if let Some(inserted) =
                        Self::prepare_inserted_text(semantics, &value, s, e, " ")
                    {
                        next_caret = s + inserted.len();
                        next_anchor = next_caret;
                        next_edit = Some((s..e, inserted));
                    }
                    handled = true;
                }
            }
            KeyCode::Char(ch) => {
                let lower = ch.to_ascii_lowercase();
                if primary_shortcut {
                    let command = match lower {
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
                    return command
                        .map_or(true, |command| self.handle_editing_command(ctx, &command));
                }

                if !handled
                    && is_apple
                    && Self::has_ctrl(modifiers)
                    && !Self::has_alt(modifiers)
                    && !Self::has_super(modifiers)
                {
                    match lower {
                        'a' => {
                            let (line_start, _) = Self::current_line_bounds(
                                ctx, focused_id, semantics, &value, caret,
                            );
                            next_caret = line_start;
                            next_anchor = if shift { anchor } else { line_start };
                            handled = true;
                        }
                        'e' => {
                            let (_, line_end) = Self::current_line_bounds(
                                ctx, focused_id, semantics, &value, caret,
                            );
                            next_caret = line_end;
                            next_anchor = if shift { anchor } else { line_end };
                            handled = true;
                        }
                        'f' => {
                            let next = Self::next_grapheme_boundary(&value, caret);
                            next_caret = next;
                            next_anchor = if shift { anchor } else { next };
                            handled = true;
                        }
                        'b' => {
                            let prev = Self::prev_grapheme_boundary(&value, caret);
                            next_caret = prev;
                            next_anchor = if shift { anchor } else { prev };
                            handled = true;
                        }
                        'n' if semantics.multiline => {
                            self.handle_vertical_navigation(
                                ctx, focused_id, semantics, &value, caret, modifiers, false,
                            );
                            return true;
                        }
                        'p' if semantics.multiline => {
                            self.handle_vertical_navigation(
                                ctx, focused_id, semantics, &value, caret, modifiers, true,
                            );
                            return true;
                        }
                        'h' => {
                            handled = true;
                            if !read_only {
                                let (s, e) = sel.unwrap_or_else(|| {
                                    if caret == 0 {
                                        (0, 0)
                                    } else {
                                        (Self::prev_grapheme_boundary(&value, caret), caret)
                                    }
                                });
                                next_edit = Some((s..e, String::new()));
                                next_caret = s;
                                next_anchor = s;
                            }
                        }
                        'd' => {
                            handled = true;
                            if !read_only {
                                let (s, e) = sel.unwrap_or_else(|| {
                                    let next = Self::next_grapheme_boundary(&value, caret);
                                    (caret, next)
                                });
                                next_edit = Some((s..e, String::new()));
                                next_caret = s;
                                next_anchor = s;
                            }
                        }
                        _ => {}
                    }
                }

                if !handled {
                    // A Control chord without a binding is not text.
                    if read_only || (Self::has_ctrl(modifiers) && !convention.is_alt_gr(modifiers))
                    {
                        handled = true;
                    } else {
                        let (s, e) = sel.unwrap_or((caret, caret));
                        if let Some(inserted) =
                            Self::prepare_inserted_text(semantics, &value, s, e, &ch.to_string())
                        {
                            next_caret = s + inserted.len();
                            next_anchor = next_caret;
                            next_edit = Some((s..e, inserted));
                        }
                        handled = true;
                    }
                }
            }
            KeyCode::Backspace => {
                handled = true;
                if !read_only {
                    let (s, e) = if let Some((s, e)) = sel {
                        (s, e)
                    } else if is_apple && Self::has_super(modifiers) {
                        let (line_start, _) =
                            Self::current_line_bounds(ctx, focused_id, semantics, &value, caret);
                        (line_start, caret)
                    } else if word_modifier {
                        (Self::prev_word_boundary(&value, caret), caret)
                    } else if caret == 0 {
                        (0, 0)
                    } else {
                        (Self::prev_grapheme_boundary(&value, caret), caret)
                    };
                    next_edit = Some((s..e, String::new()));
                    next_caret = s;
                    next_anchor = s;
                }
            }
            KeyCode::Delete => {
                handled = true;
                if !read_only {
                    let (s, e) = if let Some((s, e)) = sel {
                        (s, e)
                    } else if is_apple && Self::has_super(modifiers) {
                        let (_, line_end) =
                            Self::current_line_bounds(ctx, focused_id, semantics, &value, caret);
                        (caret, line_end)
                    } else if word_modifier {
                        (caret, Self::next_word_boundary(&value, caret))
                    } else {
                        let next = Self::next_grapheme_boundary(&value, caret);
                        (caret, next)
                    };
                    next_edit = Some((s..e, String::new()));
                    next_caret = s;
                    next_anchor = s;
                }
            }
            KeyCode::Left => {
                let prev = if let Some((s, _)) = sel {
                    if !shift && !word_modifier && !(is_apple && Self::has_super(modifiers)) {
                        s
                    } else if is_apple && Self::has_super(modifiers) {
                        Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).0
                    } else if word_modifier {
                        Self::prev_word_boundary(&value, caret)
                    } else {
                        Self::prev_grapheme_boundary(&value, caret)
                    }
                } else if is_apple && Self::has_super(modifiers) {
                    Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).0
                } else if word_modifier {
                    Self::prev_word_boundary(&value, caret)
                } else {
                    Self::prev_grapheme_boundary(&value, caret)
                };
                next_caret = prev;
                next_anchor = if shift { anchor } else { prev };
                handled = true;
            }
            KeyCode::Right => {
                let next = if let Some((_, e)) = sel {
                    if !shift && !word_modifier && !(is_apple && Self::has_super(modifiers)) {
                        e
                    } else if is_apple && Self::has_super(modifiers) {
                        Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).1
                    } else if word_modifier {
                        Self::next_word_boundary(&value, caret)
                    } else {
                        Self::next_grapheme_boundary(&value, caret)
                    }
                } else if is_apple && Self::has_super(modifiers) {
                    Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).1
                } else if word_modifier {
                    Self::next_word_boundary(&value, caret)
                } else {
                    Self::next_grapheme_boundary(&value, caret)
                };
                next_caret = next;
                next_anchor = if shift { anchor } else { next };
                handled = true;
            }
            KeyCode::Home => {
                next_caret = if semantics.multiline && !(Self::has_ctrl(modifiers) && !is_apple) {
                    Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).0
                } else {
                    0
                };
                next_anchor = if shift { anchor } else { next_caret };
                handled = true;
            }
            KeyCode::End => {
                next_caret = if semantics.multiline && !(Self::has_ctrl(modifiers) && !is_apple) {
                    Self::current_line_bounds(ctx, focused_id, semantics, &value, caret).1
                } else {
                    value.len()
                };
                next_anchor = if shift { anchor } else { next_caret };
                handled = true;
            }
            KeyCode::Enter => {
                if semantics.multiline && (!submit_on_enter || shift) {
                    handled = true;
                    if !read_only {
                        let insert_str = if semantics.auto_indent {
                            Self::indented_newline(&value, caret)
                        } else {
                            "\n".to_string()
                        };
                        let (s, e) = sel.unwrap_or((caret, caret));
                        if let Some(inserted) =
                            Self::prepare_inserted_text(semantics, &value, s, e, &insert_str)
                        {
                            next_caret = s + inserted.len();
                            next_anchor = next_caret;
                            next_edit = Some((s..e, inserted));
                        }
                    }
                } else if Self::dispatch_submit(ctx, semantics, focused_id, &value)
                    || submit_on_enter
                {
                    return true;
                }
            }
            KeyCode::Up => {
                if is_apple && Self::has_super(modifiers) {
                    next_caret = 0;
                    next_anchor = if shift { anchor } else { 0 };
                    handled = true;
                } else if semantics.multiline {
                    self.handle_vertical_navigation(
                        ctx, focused_id, semantics, &value, caret, modifiers, true,
                    );
                    return true;
                }
            }
            KeyCode::Down => {
                if is_apple && Self::has_super(modifiers) {
                    next_caret = value.len();
                    next_anchor = if shift { anchor } else { value.len() };
                    handled = true;
                } else if semantics.multiline {
                    self.handle_vertical_navigation(
                        ctx, focused_id, semantics, &value, caret, modifiers, false,
                    );
                    return true;
                }
            }
            KeyCode::PageUp => {
                if semantics.multiline {
                    self.handle_page_navigation(
                        ctx, focused_id, semantics, &value, caret, modifiers, true,
                    );
                    return true;
                }
            }
            KeyCode::PageDown => {
                if semantics.multiline {
                    self.handle_page_navigation(
                        ctx, focused_id, semantics, &value, caret, modifiers, false,
                    );
                    return true;
                }
            }
            KeyCode::Tab => {
                if semantics.capture_tab {
                    handled = true;
                    if !read_only {
                        let tab_str = "    ";
                        let (s, e) = sel.unwrap_or((caret, caret));
                        if let Some(inserted) =
                            Self::prepare_inserted_text(semantics, &value, s, e, tab_str)
                        {
                            next_caret = s + inserted.len();
                            next_anchor = next_caret;
                            next_edit = Some((s..e, inserted));
                        }
                    }
                }
            }
            _ => {}
        }

        if let Some((range, replacement)) = next_edit {
            if let Some(result) = Self::apply_text_edit_transaction(
                ctx,
                semantics,
                focused_id,
                range,
                replacement,
                crate::TextEditSource::Keyboard,
            ) {
                next_caret = result.new_value.selection.extent.utf8_offset();
                next_anchor = result.new_value.selection.base.utf8_offset();
                self.dispatch_edit_result(ctx, semantics, focused_id, result);
                Self::dispatch_cursor_change(ctx, semantics, focused_id, next_caret, next_anchor);
            }
            Self::sync_text_input_affordances(
                ctx,
                focused_id,
                semantics,
                value.as_str(),
                false,
                None,
            );
        } else if handled {
            // Cursor movement only
            let st = ctx.text_edit.get_mut_or_default(focused_id);
            st.caret = next_caret;
            st.anchor = next_anchor;
            st.clear_preedit();
            Self::auto_scroll_textinput(ctx, focused_id);
            Self::dispatch_cursor_change(ctx, semantics, focused_id, next_caret, next_anchor);
            Self::sync_text_input_affordances(
                ctx,
                focused_id,
                semantics,
                value.as_str(),
                false,
                None,
            );
        }

        handled
    }
}
