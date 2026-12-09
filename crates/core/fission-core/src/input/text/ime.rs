use super::*;

impl TextInputController {
    pub(super) fn handle_ime(
        &mut self,
        ctx: &mut ControllerContext,
        ime: &crate::event::ImeEvent,
    ) -> bool {
        match ime {
            crate::event::ImeEvent::Commit { text } => {
                if ctx
                    .interaction
                    .focused
                    .is_some_and(|focused_id| Self::text_input_semantics(ctx, focused_id).is_none())
                    && Self::dispatch_text_entry(
                        ctx,
                        crate::TextEntryInput {
                            text: text.clone(),
                            source: crate::TextEditSource::Ime,
                            phase: crate::TextEntryPhase::CompositionCommitted,
                            cursor: None,
                        },
                    )
                {
                    return true;
                }
                if let Some(focused_id) = ctx.interaction.focused {
                    if let Some(node) = ctx.ir.nodes.get(&focused_id) {
                        if let Op::Semantics(semantics) = &node.op {
                            if semantics.supports_text_editing() {
                                if semantics.disabled || semantics.read_only {
                                    return true;
                                }
                                Self::sync_runtime_state(
                                    ctx,
                                    focused_id,
                                    semantics.value.as_deref().unwrap_or(""),
                                );
                                let (value, start, end) = {
                                    let st = ctx.text_edit.get_mut_or_default(focused_id);
                                    if let Some(preedit) = &st.preedit {
                                        let (start, end) = preedit.range;
                                        let committed = st.committed_text();
                                        // Legacy IME preedit is a display projection over the
                                        // committed buffer. Remove that projection before the
                                        // canonical transaction replaces its original range;
                                        // otherwise the replacement is compared with the already
                                        // projected display value and is incorrectly treated as a
                                        // no-op.
                                        st.clear_preedit();
                                        (committed, start, end)
                                    } else {
                                        let value = st.editing_value();
                                        let range = value.selection_range();
                                        (
                                            value.text,
                                            range.start.utf8_offset(),
                                            range.end.utf8_offset(),
                                        )
                                    }
                                };

                                if let Some(filtered_text) =
                                    Self::prepare_inserted_text(semantics, &value, start, end, text)
                                {
                                    if let Some(result) = Self::apply_text_edit_transaction(
                                        ctx,
                                        semantics,
                                        focused_id,
                                        start..end,
                                        filtered_text,
                                        crate::TextEditSource::Ime,
                                    ) {
                                        let caret = result.new_value.selection.extent.utf8_offset();
                                        let anchor = result.new_value.selection.base.utf8_offset();
                                        self.dispatch_edit_result(
                                            ctx, semantics, focused_id, result,
                                        );
                                        Self::dispatch_cursor_change(
                                            ctx, semantics, focused_id, caret, anchor,
                                        );
                                    }
                                } else {
                                    ctx.text_edit.get_mut_or_default(focused_id).clear_preedit();
                                }

                                return true;
                            }
                        }
                    }
                }
            }
            crate::event::ImeEvent::Preedit { text, cursor } => {
                if let Some(focused_id) = ctx.interaction.focused {
                    if Self::dispatch_text_entry(
                        ctx,
                        crate::TextEntryInput {
                            text: text.clone(),
                            source: crate::TextEditSource::Ime,
                            phase: crate::TextEntryPhase::CompositionPreedit,
                            cursor: *cursor,
                        },
                    ) {
                        return true;
                    }
                    if crate::hit_test::is_interaction_inert(ctx.ir, focused_id) {
                        return true;
                    }
                    let Some(semantics) = Self::text_input_semantics(ctx, focused_id) else {
                        return false;
                    };
                    if semantics.disabled || semantics.read_only {
                        return true;
                    }
                    Self::sync_runtime_state(
                        ctx,
                        focused_id,
                        semantics.value.as_deref().unwrap_or(""),
                    );
                    ctx.interaction.clear_active_descendant(focused_id);
                    let (old_value, new_value, phase) = {
                        let state = ctx.text_edit.get_mut_or_default(focused_id);
                        let old_value = state.editing_value();
                        let phase = match (old_value.composing.is_some(), text.is_empty()) {
                            (true, true) => crate::TextEditPhase::CompositionCancelled,
                            (true, false) => crate::TextEditPhase::CompositionUpdated,
                            (false, true) => return true,
                            (false, false) => crate::TextEditPhase::CompositionStarted,
                        };
                        state.set_preedit(text.clone(), *cursor);
                        (old_value, state.editing_value(), phase)
                    };
                    let caret = new_value.selection.extent.utf8_offset();
                    let anchor = new_value.selection.base.utf8_offset();
                    self.dispatch_edit_result(
                        ctx,
                        &semantics,
                        focused_id,
                        crate::TextEditResult {
                            old_value,
                            new_value,
                            source: crate::TextEditSource::Ime,
                            phase,
                        },
                    );
                    Self::dispatch_cursor_change(ctx, &semantics, focused_id, caret, anchor);
                    Self::auto_scroll_textinput(ctx, focused_id);
                    return true;
                }
            }
            crate::event::ImeEvent::Cancel => {
                if let Some(focused_id) = ctx.interaction.focused {
                    if Self::dispatch_text_entry(
                        ctx,
                        crate::TextEntryInput {
                            text: String::new(),
                            source: crate::TextEditSource::Ime,
                            phase: crate::TextEntryPhase::CompositionCancelled,
                            cursor: None,
                        },
                    ) {
                        return true;
                    }
                    if crate::hit_test::is_interaction_inert(ctx.ir, focused_id) {
                        return true;
                    }
                    let Some(semantics) = Self::text_input_semantics(ctx, focused_id) else {
                        return false;
                    };
                    if semantics.disabled || semantics.read_only {
                        return true;
                    }
                    Self::sync_runtime_state(
                        ctx,
                        focused_id,
                        semantics.value.as_deref().unwrap_or(""),
                    );
                    let (old_value, new_value) = {
                        let state = ctx.text_edit.get_mut_or_default(focused_id);
                        let old_value = state.editing_value();
                        state.clear_preedit();
                        (old_value, state.editing_value())
                    };
                    let caret = new_value.selection.extent.utf8_offset();
                    let anchor = new_value.selection.base.utf8_offset();
                    self.dispatch_edit_result(
                        ctx,
                        &semantics,
                        focused_id,
                        crate::TextEditResult {
                            old_value,
                            new_value,
                            source: crate::TextEditSource::Ime,
                            phase: crate::TextEditPhase::CompositionCancelled,
                        },
                    );
                    Self::dispatch_cursor_change(ctx, &semantics, focused_id, caret, anchor);
                    Self::auto_scroll_textinput(ctx, focused_id);
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{
        ContextMenuState, GestureState, InteractionStateMap, ScrollStateMap,
        SelectableTextStateMap, TextEditStateMap,
    };
    use crate::input::viewport::ViewportStateMap;
    use crate::{ActionInput, TextEditPhase, UpdateTextInput};
    use fission_ir::{
        ActionEntry, ActionSet, ActionTrigger, CoreIR, Op, Role, Semantics, WidgetId,
    };
    use fission_layout::{LayoutSize, LayoutSnapshot};

    fn run_ime_events(events: &[crate::event::ImeEvent]) -> Vec<UpdateTextInput> {
        let input_id = WidgetId::explicit("ime-lifecycle.input");
        let mut ir = CoreIR::default();
        ir.add_node(
            input_id,
            Op::Semantics(Semantics {
                role: Role::TextInput,
                value: Some("ab".into()),
                actions: ActionSet {
                    entries: vec![ActionEntry {
                        trigger: ActionTrigger::TextChanged,
                        action_id: 1,
                        payload_data: Some(Vec::new()),
                    }],
                },
                ..Semantics::default()
            }),
            Vec::new(),
        );
        ir.set_root(input_id);

        let mut text_edit = TextEditStateMap::default();
        let state = text_edit.get_mut_or_default(input_id);
        state.sync_from_model("ab");
        state.caret = 2;
        state.anchor = 2;

        let layout = LayoutSnapshot::new(LayoutSize::new(100.0, 40.0));
        let mut selectable_text = SelectableTextStateMap::default();
        let mut context_menu = ContextMenuState::default();
        let mut interaction = InteractionStateMap::default();
        interaction.set_focused(Some(input_id));
        let mut scroll = ScrollStateMap::default();
        let viewport = ViewportStateMap::default();
        let mut gesture = GestureState::default();
        let mut ctx = ControllerContext {
            ir: &ir,
            layout: &layout,
            text_edit: &mut text_edit,
            selectable_text: &mut selectable_text,
            context_menu: &mut context_menu,
            interaction: &mut interaction,
            scroll: &mut scroll,
            viewport: &viewport,
            gesture: &mut gesture,
            editing_convention: crate::input::TextEditingConvention::Standard,
            current_time: 0,
            clipboard: None,
            measurer: None,
            dispatched_actions: Vec::new(),
        };

        for event in events {
            assert!(TextInputController.handle_ime(&mut ctx, event));
        }
        ctx.dispatched_actions
            .into_iter()
            .filter_map(|(_, _, input)| match input {
                ActionInput::TextChanged(update) => Some(update),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn legacy_ime_preedit_updates_and_cancel_dispatch_complete_values() {
        let updates = run_ime_events(&[
            crate::event::ImeEvent::Preedit {
                text: "候補".into(),
                cursor: Some((0, 6)),
            },
            crate::event::ImeEvent::Preedit {
                text: "候補X".into(),
                cursor: Some((0, 7)),
            },
            crate::event::ImeEvent::Cancel,
        ]);

        assert_eq!(updates.len(), 3);
        assert_eq!(updates[0].phase, TextEditPhase::CompositionStarted);
        assert_eq!(updates[0].old_value.text, "ab");
        assert_eq!(updates[0].new_value.text, "ab候補");
        assert!(updates[0].new_value.composing.is_some());

        assert_eq!(updates[1].phase, TextEditPhase::CompositionUpdated);
        assert_eq!(updates[1].old_value.text, "ab候補");
        assert_eq!(updates[1].new_value.text, "ab候補X");
        assert!(updates[1].new_value.composing.is_some());

        assert_eq!(updates[2].phase, TextEditPhase::CompositionCancelled);
        assert_eq!(updates[2].old_value.text, "ab候補X");
        assert_eq!(updates[2].new_value.text, "ab");
        assert!(updates[2].old_value.composing.is_some());
        assert!(updates[2].new_value.composing.is_none());
    }
}
