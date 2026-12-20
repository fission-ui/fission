#[path = "support/text_controller.rs"]
pub mod support;

use fission_core::{
    TextAffinity, TextEditPipeline, TextEditSource, TextEditingValue, TextFoldDisplayOffset,
    TextFoldProjection, TextFoldRange, TextPosition, TextRange, TextSelection, TextSelectionSet,
};
use support::*;

fn editor_runtime_config(
    selections: Option<fission_core::TextSelectionSet>,
    folds: Vec<fission_core::TextFoldRange>,
) -> TextInputRuntimeConfig {
    TextInputRuntimeConfig {
        drag_start_behavior: Default::default(),
        undo_controller: None,
        restoration_id: None,
        spell_check_configuration: None,
        custom_input_formatters: Vec::new(),
        select_all_on_focus: false,
        controlled_selection: false,
        submit_on_enter: false,
        scroll_policy: Default::default(),
        scroll_physics: Default::default(),
        form_id: None,
        validator: None,
        editor: Some(
            fission_core::ui::widgets::text_input::TextInputEditorRuntimeConfig {
                selections,
                initial_selection: None,
                folds,
                on_selection_change: None,
                on_fold_toggle: None,
            },
        ),
    }
}

#[test]
fn text_input_editor_replaces_all_carets_and_restores_them_through_undo() {
    let input_id = WidgetId::derived(601, &[0]);
    let source = "ab\ncd\nef";
    let mut ir = create_text_node(input_id, source, true);
    let selections = fission_core::TextSelectionSet::new(
        source,
        vec![
            fission_core::TextSelection::collapsed(
                fission_core::TextPosition::from_utf8(source, 1).unwrap(),
            ),
            fission_core::TextSelection::collapsed(
                fission_core::TextPosition::from_utf8(source, 4).unwrap(),
            ),
        ],
        1,
    )
    .unwrap();
    attach_text_input_runtime_config(
        &mut ir,
        input_id,
        editor_runtime_config(Some(selections), Vec::new()),
    );

    let layout = LayoutSnapshot::new(LayoutSize::new(300.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    let mut interaction = InteractionStateMap::default();
    interaction.set_focused(Some(input_id));
    let mut scroll = ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard: Arc<dyn Clipboard> = Arc::new(MockClipboard::new());
    let measurer: Arc<dyn TextMeasurer> = Arc::new(MockTextMeasurer);
    let mut ctx = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        Some(&measurer),
    );
    let replace = || fission_core::TextEditCommand::Replace {
        range: TextRange::collapsed(TextPosition::from_utf8(source, 7).unwrap()),
        text: "X".into(),
        source: fission_core::TextEditSource::Keyboard,
    };

    let mut controller = TextInputController;
    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Keyboard(KeyEvent::Down {
            key_code: KeyCode::Down,
            modifiers: 0,
        })
    ));
    assert_eq!(ctx.text_edit.get(input_id).unwrap().caret, 7);
    assert!(controller.handle_event(&mut ctx, &InputEvent::TextEdit(replace())));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        "ab\ncXd\neXf"
    );
    assert!(controller.handle_event(&mut ctx, &InputEvent::Editing(EditingCommand::Undo)));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        source
    );
    assert_eq!(ctx.text_edit.get(input_id).unwrap().caret, 7);

    assert!(controller.handle_event(&mut ctx, &InputEvent::TextEdit(replace())));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        "ab\ncXd\neXf",
        "vertical movement and undo must retain the complete selection set, not just its primary caret"
    );
    for (range, source_kind, expected) in [
        (0..2, TextEditSource::Keyboard, "X\ncd\nef"),
        (7..7, TextEditSource::Programmatic, "ab\ncd\neXf"),
    ] {
        assert!(controller.handle_event(&mut ctx, &InputEvent::Editing(EditingCommand::Undo)));
        assert!(controller.handle_event(
            &mut ctx,
            &InputEvent::TextEdit(fission_core::TextEditCommand::Replace {
                range: TextRange::new(source, range.start, range.end).unwrap(),
                text: "X".into(),
                source: source_kind,
            })
        ));
        assert_eq!(
            ctx.text_edit.get(input_id).unwrap().committed_text(),
            expected
        );
    }
}

fn exercise_editor(
    source: &str,
    ranges: &[(usize, usize)],
    configure: impl FnOnce(&mut TextInputRuntimeConfig, &mut Semantics),
    exercise: impl FnOnce(&mut ControllerContext<'_>, WidgetId),
) {
    let input_id = WidgetId::explicit("text-editor.test");
    let mut ir = create_text_node(input_id, source, true);
    let selections: Vec<_> = ranges
        .iter()
        .map(|&(base, extent)| {
            TextSelection::new(source, base, extent, TextAffinity::Downstream).unwrap()
        })
        .collect();
    let selections = TextSelectionSet::new(source, selections, 0).unwrap();
    let mut config = editor_runtime_config(Some(selections), Vec::new());
    let Op::Semantics(semantics) = &mut ir.nodes.get_mut(&input_id).unwrap().op else {
        unreachable!();
    };
    configure(&mut config, semantics);
    attach_text_input_runtime_config(&mut ir, input_id, config);
    let layout = LayoutSnapshot::new(LayoutSize::new(300.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    let mut interaction = InteractionStateMap::default();
    interaction.set_focused(Some(input_id));
    let mut scroll = ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard: Arc<dyn Clipboard> = Arc::new(MockClipboard::new());
    let measurer: Arc<dyn TextMeasurer> = Arc::new(MockTextMeasurer);
    let mut ctx = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        Some(&measurer),
    );
    exercise(&mut ctx, input_id);
}

fn key(key_code: KeyCode, modifiers: u8) -> InputEvent {
    InputEvent::Keyboard(KeyEvent::Down {
        key_code,
        modifiers,
    })
}

#[test]
fn enter_indents_each_line_and_tab_uses_the_same_undo_group() {
    let source = "  x\n    y";
    exercise_editor(
        source,
        &[(3, 3), (9, 9)],
        |_, semantics| {
            semantics.auto_indent = true;
            semantics.capture_tab = true;
        },
        |ctx, id| {
            for (event, expected) in [
                (key(KeyCode::Enter, 0), "  x\n  \n    y\n    "),
                (key(KeyCode::Tab, 0), "  x    \n    y    "),
            ] {
                assert!(TextInputController.handle_event(ctx, &event));
                let state = ctx.text_edit.get(id).unwrap();
                assert_eq!(state.committed_text(), expected);
                assert_eq!(state.history.undo_stack.len(), 1);
                assert_eq!(state.history.undo_stack[0].transaction.edits.len(), 2);
                assert!(TextInputController
                    .handle_event(ctx, &InputEvent::Editing(EditingCommand::Undo)));
                assert_eq!(ctx.text_edit.get(id).unwrap().committed_text(), source);
            }
        },
    );
}

#[test]
fn editor_preserves_platform_shortcuts_and_page_navigation_before_typing() {
    exercise_editor(
        "ab\ncd\nef\ngh",
        &[(1, 1)],
        |_, _| {},
        |ctx, id| {
            for (event, caret) in [
                (key(KeyCode::PageDown, 0), 7),
                (key(KeyCode::PageUp, 0), 1),
                (key(KeyCode::End, MOD_CTRL), 11),
                (key(KeyCode::Home, MOD_CTRL), 0),
                (key(KeyCode::PageDown, 0), 6),
            ] {
                assert!(TextInputController.handle_event(ctx, &event));
                assert_eq!(ctx.text_edit.get(id).unwrap().caret, caret);
            }
            assert!(TextInputController.handle_event(ctx, &key(KeyCode::Char('X'), 0)));
            assert_eq!(
                ctx.text_edit.get(id).unwrap().committed_text(),
                "ab\ncd\nXef\ngh"
            );
            ctx.editing_convention = TextEditingConvention::Apple;
            assert!(TextInputController.handle_event(ctx, &key(KeyCode::End, 0)));
            assert!(TextInputController.handle_event(ctx, &key(KeyCode::Backspace, MOD_SUPER)));
            assert_eq!(
                ctx.text_edit.get(id).unwrap().committed_text(),
                "ab\ncd\n\ngh"
            );
        },
    );
}

#[test]
fn rejected_edit_does_not_expand_a_fold_or_create_history() {
    #[derive(Debug)]
    struct Reject;
    impl fission_core::CompleteTextInputFormatter for Reject {
        fn format(&self, old: &TextEditingValue, _: TextEditingValue) -> TextEditingValue {
            old.clone()
        }
    }
    exercise_editor(
        "abcd",
        &[(1, 3)],
        |config, _| {
            config.custom_input_formatters.push(Arc::new(Reject));
            let editor = config.editor.as_mut().unwrap();
            editor.folds.push(TextFoldRange::new(
                "body",
                TextRange::new("abcd", 1, 3).unwrap(),
                "…",
            ));
            editor.on_fold_toggle = Some(fission_core::ActionEnvelope {
                id: fission_core::ActionId::from_u128(31),
                payload: Vec::new(),
            });
        },
        |ctx, id| {
            assert!(TextInputController.handle_event(ctx, &key(KeyCode::Char('x'), 0)));
            let state = ctx.text_edit.get(id).unwrap();
            assert_eq!(state.committed_text(), "abcd");
            assert_eq!((state.anchor, state.caret), (1, 3));
            assert!(state.history.undo_stack.is_empty());
            assert!(ctx.dispatched_actions.is_empty());
        },
    );
}

#[test]
fn text_input_editor_copy_cut_and_paste_apply_to_every_selection() {
    let input_id = WidgetId::derived(602, &[0]);
    let source = "one two three";
    let mut ir = create_text_node(input_id, source, true);
    let selections = fission_core::TextSelectionSet::new(
        source,
        vec![
            fission_core::TextSelection::new(source, 0, 3, fission_core::TextAffinity::Downstream)
                .unwrap(),
            fission_core::TextSelection::new(source, 8, 13, fission_core::TextAffinity::Downstream)
                .unwrap(),
        ],
        1,
    )
    .unwrap();
    attach_text_input_runtime_config(
        &mut ir,
        input_id,
        editor_runtime_config(Some(selections), Vec::new()),
    );

    let layout = LayoutSnapshot::new(LayoutSize::new(300.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    let mut interaction = InteractionStateMap::default();
    interaction.set_focused(Some(input_id));
    let mut scroll = ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard_impl = Arc::new(MockClipboard::new());
    let clipboard: Arc<dyn Clipboard> = clipboard_impl.clone();
    let measurer: Arc<dyn TextMeasurer> = Arc::new(MockTextMeasurer);
    let mut ctx = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        Some(&measurer),
    );
    let mut controller = TextInputController;

    assert!(controller.handle_event(&mut ctx, &InputEvent::Editing(EditingCommand::Copy)));
    assert_eq!(clipboard_impl.get_text().as_deref(), Some("one\nthree"));
    assert!(controller.handle_event(&mut ctx, &InputEvent::Editing(EditingCommand::Cut)));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        " two "
    );
    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Editing(EditingCommand::Paste("X".into()))
    ));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        "X two X"
    );
}

#[test]
fn text_input_editor_navigation_and_delete_treat_a_fold_as_one_visible_unit() {
    let input_id = WidgetId::derived(603, &[0]);
    let source = "alpha hidden words omega";
    let start = source.find("hidden").unwrap();
    let end = start + "hidden words".len();
    let fold = fission_core::TextFoldRange::new(
        "folded-name",
        fission_core::TextRange::new(source, start, end).unwrap(),
        "…",
    );
    let first = TextFoldRange::new(
        "first-word",
        TextRange::new(source, start, start + "hidden".len()).unwrap(),
        "…",
    );
    let last = TextFoldRange::new(
        "last-word",
        TextRange::new(source, end - "words".len(), end).unwrap(),
        "…",
    );
    let selection = fission_core::TextSelection::collapsed(
        fission_core::TextPosition::from_utf8(source, start).unwrap(),
    );
    let selections = fission_core::TextSelectionSet::new(source, vec![selection], 0).unwrap();
    let mut ir = create_text_node(input_id, source, true);
    attach_text_input_runtime_config(
        &mut ir,
        input_id,
        editor_runtime_config(Some(selections), vec![first, last, fold]),
    );

    let layout = LayoutSnapshot::new(LayoutSize::new(300.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    let mut interaction = InteractionStateMap::default();
    interaction.set_focused(Some(input_id));
    let mut scroll = ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard: Arc<dyn Clipboard> = Arc::new(MockClipboard::new());
    let measurer: Arc<dyn TextMeasurer> = Arc::new(MockTextMeasurer);
    let mut ctx = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        Some(&measurer),
    );
    let mut controller = TextInputController;

    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Keyboard(KeyEvent::Down {
            key_code: KeyCode::Right,
            modifiers: 0,
        })
    ));
    assert_eq!(ctx.text_edit.get(input_id).unwrap().caret, end);
    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Keyboard(KeyEvent::Down {
            key_code: KeyCode::Backspace,
            modifiers: 0,
        })
    ));
    assert_eq!(
        ctx.text_edit.get(input_id).unwrap().committed_text(),
        "alpha  omega"
    );
}

#[test]
fn text_input_editor_ime_commit_expands_the_edited_fold_and_maps_other_carets() {
    let input_id = WidgetId::derived(604, &[0]);
    let source = "aBCd";
    let fold = fission_core::TextFoldRange::new(
        "folded-token",
        fission_core::TextRange::new(source, 1, 3).unwrap(),
        "…",
    );
    let selections = fission_core::TextSelectionSet::new(
        source,
        vec![
            fission_core::TextSelection::new(source, 1, 3, fission_core::TextAffinity::Downstream)
                .unwrap(),
            fission_core::TextSelection::collapsed(
                fission_core::TextPosition::from_utf8(source, 4).unwrap(),
            ),
        ],
        0,
    )
    .unwrap();
    let mut ir = create_text_node(input_id, source, true);
    let mut config = editor_runtime_config(Some(selections), vec![fold]);
    let editor_config = config.editor.as_mut().unwrap();
    editor_config.on_selection_change = Some(fission_core::ActionEnvelope {
        id: fission_core::ActionId::from_u128(6041),
        payload: Vec::new(),
    });
    editor_config.on_fold_toggle = Some(fission_core::ActionEnvelope {
        id: fission_core::ActionId::from_u128(6042),
        payload: Vec::new(),
    });
    attach_text_input_runtime_config(&mut ir, input_id, config);

    let layout = LayoutSnapshot::new(LayoutSize::new(300.0, 40.0));
    let mut text_edit = TextEditStateMap::default();
    let mut interaction = InteractionStateMap::default();
    interaction.set_focused(Some(input_id));
    let mut scroll = ScrollStateMap::default();
    let mut gesture = fission_core::env::GestureState::default();
    let clipboard: Arc<dyn Clipboard> = Arc::new(MockClipboard::new());
    let measurer: Arc<dyn TextMeasurer> = Arc::new(MockTextMeasurer);
    let mut ctx = setup_ctx(
        &ir,
        &layout,
        &mut text_edit,
        &mut interaction,
        &mut scroll,
        &mut gesture,
        &clipboard,
        Some(&measurer),
    );
    let mut controller = TextInputController;

    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Ime(ImeEvent::Preedit {
            text: "漢".into(),
            cursor: Some((3, 3)),
        })
    ));
    assert!(
        !ctx.dispatched_actions
            .iter()
            .any(|(_, envelope, _)| envelope.id == fission_core::ActionId::from_u128(6042)),
        "folding remains suppressed during provisional IME composition"
    );
    assert!(controller.handle_event(
        &mut ctx,
        &InputEvent::Ime(ImeEvent::Commit { text: "漢".into() })
    ));

    let state = ctx.text_edit.get(input_id).unwrap();
    assert_eq!(state.committed_text(), "a漢d");
    let fold_toggle = ctx
        .dispatched_actions
        .iter()
        .find_map(|(_, envelope, input)| {
            (envelope.id == fission_core::ActionId::from_u128(6042)).then_some(input)
        })
        .expect("committing inside a folded range should report its expansion");
    assert!(matches!(
        fold_toggle,
        fission_core::ActionInput::TextFoldToggled {
            identifier,
            collapsed: false,
        } if identifier == "folded-token"
    ));
    let changed_selections = ctx
        .dispatched_actions
        .iter()
        .find_map(|(_, envelope, input)| {
            (envelope.id == fission_core::ActionId::from_u128(6041)).then_some(input)
        })
        .expect("IME commit should report the mapped selection set");
    let fission_core::ActionInput::TextSelectionSetChanged(selections) = changed_selections else {
        panic!("expected a selection-set change action");
    };
    assert_eq!(
        selections
            .selections()
            .iter()
            .map(|selection| selection.extent.utf8_offset())
            .collect::<Vec<_>>(),
        [4, 5]
    );
}

#[test]
fn grouped_replacement_preserves_document_order_and_primary_selection() {
    let text = "one two";
    let value = TextEditingValue::from_text(text);
    let selections = TextSelectionSet::new(
        text,
        vec![
            TextSelection::new(text, 0, 3, TextAffinity::Downstream).unwrap(),
            TextSelection::new(text, 4, 7, TextAffinity::Upstream).unwrap(),
        ],
        1,
    )
    .unwrap();

    let result = TextEditPipeline::default()
        .apply_selection_set(&value, &selections, "word", TextEditSource::Keyboard)
        .unwrap();

    assert_eq!(result.new_value.text, "word word");
    assert_eq!(result.new_selections.primary_index(), 1);
    assert_eq!(
        result
            .new_selections
            .selections()
            .iter()
            .map(|selection| selection.extent.utf8_offset())
            .collect::<Vec<_>>(),
        [4, 9]
    );
    assert_eq!(result.new_value.selection, result.new_selections.primary());
}

#[test]
fn fold_projection_keeps_source_and_maps_placeholder_to_real_boundaries() {
    let source = "fn run() {\n    do_work();\n}\nnext();";
    let start = source.find("    do_work").unwrap();
    let end = source.find("}\n").unwrap();
    let fold = TextFoldRange::new(
        "run-body",
        TextRange::new(source, start, end).unwrap(),
        " … ",
    );
    let projection = TextFoldProjection::new(source, &[fold]).unwrap();

    assert_eq!(projection.display_text(), "fn run() {\n … }\nnext();");
    assert_eq!(source, "fn run() {\n    do_work();\n}\nnext();");

    let placeholder = projection.display_text().find(" … ").unwrap();
    for (affinity, expected) in [
        (TextAffinity::Upstream, start),
        (TextAffinity::Downstream, end),
    ] {
        assert!(matches!(
            projection
                .display_to_source(source, placeholder + 1, affinity)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder { source_position, .. }
                if source_position.utf8_offset() == expected
        ));
    }
    assert_eq!(
        projection
            .source_to_display(source, start + 4, TextAffinity::Downstream)
            .unwrap(),
        TextFoldDisplayOffset::Display(
            TextPosition::from_utf8(
                projection.display_text(),
                projection.display_text().find('}').unwrap(),
            )
            .unwrap()
        )
    );
}
