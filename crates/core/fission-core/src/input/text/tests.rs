use super::*;
use crate::env::{
    ContextMenuState, GestureState, InteractionStateMap, ScrollStateMap, SelectableTextStateMap,
    TextEditStateMap,
};
use crate::input::{viewport::ViewportStateMap, TextEditingConvention};
use crate::ActionInput;
use crate::{TextEditCommand, TextEditingValue, TextPosition, TextRange, TextSelection};
use fission_ir::{ActionEntry, ActionSet, ActionTrigger, CoreIR, Op, Role, Semantics};
use fission_layout::{LayoutSize, LayoutSnapshot};

fn run_composition_command(
    model_text: &str,
    initial_value: TextEditingValue,
    command: TextEditCommand,
) -> (TextEditingValue, Vec<ActionInput>) {
    let input_id = WidgetId::explicit("composition-cancel.input");
    let mut ir = CoreIR::default();
    ir.add_node(
        input_id,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            value: Some(model_text.into()),
            actions: ActionSet {
                entries: vec![
                    ActionEntry {
                        trigger: ActionTrigger::TextChanged,
                        action_id: 1,
                        payload_data: Some(Vec::new()),
                    },
                    ActionEntry {
                        trigger: ActionTrigger::CursorChange,
                        action_id: 2,
                        payload_data: Some(Vec::new()),
                    },
                ],
            },
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(input_id);

    let mut text_edit = TextEditStateMap::default();
    let initial_caret = initial_value.selection.extent.utf8_offset();
    let initial_anchor = initial_value.selection.base.utf8_offset();
    let state = text_edit.get_mut_or_default(input_id);
    state.sync_from_model(model_text);
    state.caret = initial_caret;
    state.anchor = initial_anchor;
    state.sync_composing_value(initial_value);
    state.last_dispatched_cursor = Some((initial_caret, initial_anchor));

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
        editing_convention: TextEditingConvention::Standard,
        current_time: 0,
        clipboard: None,
        measurer: None,
        dispatched_actions: Vec::new(),
    };

    assert!(TextInputController.handle_text_edit_command_for(&mut ctx, input_id, command));
    let value = ctx.text_edit.get(input_id).unwrap().editing_value();
    let actions = ctx
        .dispatched_actions
        .into_iter()
        .map(|(_, _, input)| input)
        .collect();
    (value, actions)
}

fn composition_value(text: &str, start: usize, end: usize, caret: usize) -> TextEditingValue {
    TextEditingValue::new(
        text,
        TextSelection::collapsed(TextPosition::from_utf8(text, caret).unwrap()),
        Some(TextRange::new(text, start, end).unwrap()),
    )
    .unwrap()
}

#[test]
fn composition_cancel_restores_the_model_value_without_on_input() {
    let provisional = composition_value("aXb", 1, 2, 2);
    let expected_selection = provisional.selection;
    let (restored, actions) =
        run_composition_command("ab", provisional, TextEditCommand::CancelComposition);
    assert!(actions.is_empty());
    assert_eq!(restored.selection, expected_selection);
    assert!(restored.composing.is_none());
    assert_eq!(restored.text, "ab");
}

#[test]
fn composition_commit_dispatches_when_text_and_cursor_are_unchanged() {
    let (committed, actions) = run_composition_command(
        "ab",
        composition_value("ab", 2, 2, 2),
        TextEditCommand::CommitComposition {
            text: String::new(),
            source: crate::TextEditSource::Ime,
        },
    );
    let [ActionInput::TextChanged(update)] = actions.as_slice() else {
        panic!("expected one committed edit, got {actions:?}");
    };
    assert_eq!(update.phase, crate::TextEditPhase::CompositionCommitted);
    assert_eq!(update.old_value.text, update.new_value.text);
    assert_eq!(update.old_value.selection, update.new_value.selection);
    assert!(update.old_value.composing.is_some());
    assert!(update.new_value.composing.is_none());
    assert_eq!(update.new_value, committed);
}

#[test]
fn composition_range_updates_remain_in_the_editing_session() {
    let text = "aXb";
    let provisional = composition_value(text, 1, 2, 2);
    let expected_selection = provisional.selection;
    let expected_range = TextRange::new(text, 0, 1).unwrap();
    let (updated, actions) = run_composition_command(
        "ab",
        provisional,
        TextEditCommand::SetComposing {
            range: expected_range,
        },
    );
    assert!(actions.is_empty());
    assert_eq!(updated.text, text);
    assert_eq!(updated.selection, expected_selection);
    assert_eq!(updated.composing, Some(expected_range));
}

#[test]
fn line_bounds_treat_a_collapsed_fold_as_its_visible_placeholder() {
    let input_id = WidgetId::explicit("folded-line.input");
    let source = "a\nhidden\nz";
    let fold = crate::TextFoldRange::new("hidden-line", TextRange::new(source, 1, 8).unwrap(), "…");
    let mut ir = CoreIR::default();
    ir.add_node(
        input_id,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            value: Some(source.into()),
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(input_id);

    let layout = LayoutSnapshot::new(LayoutSize::new(200.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    text_edit.sync_from_runtime(input_id, source, None, None, false);
    text_edit.get_mut_or_default(input_id).editor.folds = vec![fold];
    let mut selectable_text = SelectableTextStateMap::default();
    let mut context_menu = ContextMenuState::default();
    let mut interaction = InteractionStateMap::default();
    let mut scroll = ScrollStateMap::default();
    let viewport = ViewportStateMap::default();
    let mut gesture = GestureState::default();
    let ctx = ControllerContext {
        ir: &ir,
        layout: &layout,
        text_edit: &mut text_edit,
        selectable_text: &mut selectable_text,
        context_menu: &mut context_menu,
        interaction: &mut interaction,
        scroll: &mut scroll,
        viewport: &viewport,
        gesture: &mut gesture,
        editing_convention: TextEditingConvention::Standard,
        current_time: 0,
        clipboard: None,
        measurer: None,
        dispatched_actions: Vec::new(),
    };

    let semantics = Semantics {
        role: Role::TextInput,
        multiline: true,
        ..Semantics::default()
    };
    assert_eq!(
        TextInputController::current_line_bounds(&ctx, input_id, &semantics, source, 1),
        (0, 8)
    );
}
