use super::*;

fn selection_set(text: &str, ranges: &[(usize, usize)], primary: usize) -> crate::TextSelectionSet {
    let selections = ranges
        .iter()
        .map(|(base, extent)| {
            crate::TextSelection::new(text, *base, *extent, crate::TextAffinity::Downstream)
                .unwrap()
        })
        .collect::<Vec<_>>();
    crate::TextSelectionSet::new(text, selections, primary).unwrap()
}

fn editor_config(
    selections: Option<crate::TextSelectionSet>,
    folds: Vec<crate::TextFoldRange>,
) -> crate::ui::widgets::text_input::TextInputEditorRuntimeConfig {
    crate::ui::widgets::text_input::TextInputEditorRuntimeConfig {
        selections,
        initial_selection: None,
        folds,
        on_selection_change: None,
        on_fold_toggle: None,
    }
}

#[test]
fn editor_value_insertion_is_one_undo_step_and_restores_all_selections() {
    let mut state = TextEditState::default();
    state.sync_from_model("ac");
    let before = selection_set("ac", &[(0, 0), (2, 2)], 1);
    state.editor.selection_set = Some(before.clone());
    state.caret = 2;
    state.anchor = 2;
    let after = selection_set("abc", &[(1, 1), (3, 3)], 0);
    let inserted = state
        .apply_editor_value(crate::TextEditingValue::from_text("abc"), after.clone())
        .unwrap();
    assert_eq!(inserted, "abc");
    assert_eq!(state.history.undo_stack.len(), 1);
    assert_eq!(state.editor.selection_set, Some(after.clone()));
    assert_eq!((state.caret, state.anchor), (1, 1));
    let (undone, caret, anchor) = state.undo().unwrap();
    assert_eq!(undone, "ac");
    assert_eq!(state.editor.selection_set, Some(before.clone()));
    assert_eq!((caret, anchor), (2, 2));
    let (redone, caret, anchor) = state.redo().unwrap();
    assert_eq!(redone, "abc");
    assert_eq!(state.editor.selection_set, Some(after));
    assert_eq!((caret, anchor), (1, 1));
}

#[test]
fn editor_value_replacement_preserves_unicode_offsets_and_direction_in_history() {
    let mut state = TextEditState::default();
    state.sync_from_model("a🙂b");
    let before = selection_set("a🙂b", &[(1, 1), (6, 6)], 0);
    state.editor.selection_set = Some(before.clone());
    state.caret = 1;
    state.anchor = 1;
    let after = selection_set("a🐕b", &[(5, 1), (6, 6)], 0);
    state
        .apply_editor_value(crate::TextEditingValue::from_text("a🐕b"), after.clone())
        .unwrap();
    assert_eq!(state.committed_text(), "a🐕b");
    assert_eq!((state.caret, state.anchor), (1, 5));
    assert_eq!(state.editing_value().selection, after.primary());
    assert_eq!(state.undo().unwrap().0, "a🙂b");
    assert_eq!(state.editor.selection_set, Some(before));
    assert_eq!(state.redo().unwrap().0, "a🐕b");
    assert_eq!(state.editor.selection_set, Some(after));
}

#[test]
fn editor_commit_undo_restores_precomposition_text_and_selection_set() {
    let mut state = TextEditState::default();
    state.sync_from_model("ab");
    let before = selection_set("ab", &[(0, 0), (2, 2)], 1);
    state.editor.selection_set = Some(before.clone());
    state.caret = 2;
    state.anchor = 2;
    let composing_text = "aXb";
    let composing = crate::TextEditingValue::new(
        composing_text,
        crate::TextSelection::collapsed(crate::TextPosition::from_utf8(composing_text, 2).unwrap()),
        Some(crate::TextRange::new(composing_text, 1, 2).unwrap()),
    )
    .unwrap();
    state.sync_composing_value(composing);
    assert_eq!(state.editor.composition_selection_set, Some(before.clone()));
    let after = selection_set("aYb", &[(1, 1), (3, 3)], 0);
    state
        .apply_editor_value(crate::TextEditingValue::from_text("aYb"), after)
        .unwrap();
    assert_eq!(state.history.undo_stack.len(), 1);
    assert_eq!(state.undo().unwrap().0, "ab");
    assert_eq!(state.editor.selection_set, Some(before));
}

#[test]
fn ime_cancel_restores_all_carets_and_commit_maps_secondary_carets() {
    let original = "ab!cd";
    let before = selection_set(original, &[(1, 2), (5, 5)], 0);
    let mut cancelled = TextEditState::default();
    cancelled.sync_from_model(original);
    cancelled.sync_editor_config(&editor_config(Some(before.clone()), Vec::new()), false);

    let composing_text = "a漢!cd";
    let composing_value = crate::TextEditingValue::new(
        composing_text,
        crate::TextSelection::collapsed(crate::TextPosition::from_utf8(composing_text, 4).unwrap()),
        Some(crate::TextRange::new(composing_text, 1, 4).unwrap()),
    )
    .unwrap();
    cancelled.sync_composing_value(composing_value.clone());
    cancelled.clear_preedit();
    assert_eq!(cancelled.committed_text(), original);
    assert_eq!(cancelled.editor.selection_set, Some(before.clone()));

    let mut committed = TextEditState::default();
    committed.sync_from_model(original);
    committed.sync_editor_config(&editor_config(Some(before.clone()), Vec::new()), false);
    committed.sync_composing_value(composing_value);
    let committed_value = crate::TextEditingValue::new(
        "a漢!cd",
        crate::TextSelection::collapsed(crate::TextPosition::from_utf8("a漢!cd", 4).unwrap()),
        None,
    )
    .unwrap();
    committed.apply_editing_value(committed_value);

    let after = committed.editor.selection_set.as_ref().unwrap();
    assert_eq!(committed.committed_text(), "a漢!cd");
    assert_eq!(after.primary_index(), 0);
    assert_eq!(
        after
            .selections()
            .iter()
            .map(|selection| selection.extent.utf8_offset())
            .collect::<Vec<_>>(),
        [4, 7],
        "IME owns the primary range; secondary carets outside that range map through its edit"
    );
    assert_eq!(committed.undo().unwrap().0, original);
    assert_eq!(committed.editor.selection_set, Some(before));
}

#[test]
fn editor_fold_ranges_follow_edits_before_them_in_source_text() {
    let source = "fn first() {}\nfn second() { work(); }";
    let start = source.find("work").unwrap();
    let end = start + "work();".len();
    let fold = crate::TextFoldRange::new(
        "second-body",
        crate::TextRange::new(source, start, end).unwrap(),
        "…",
    );
    let selections = selection_set(source, &[(source.len(), source.len())], 0);
    let mut state = TextEditState::default();
    state.sync_from_model(source);
    state.sync_editor_config(&editor_config(Some(selections), vec![fold.clone()]), false);

    let updated = format!("// generated\n{source}");
    let updated_selections = selection_set(&updated, &[(updated.len(), updated.len())], 0);
    state
        .apply_editor_value(
            crate::TextEditingValue::from_text(updated.clone()),
            updated_selections,
        )
        .unwrap();

    let mapped = &state.editor.folds[0];
    assert_eq!(mapped.identifier, fold.identifier);
    assert_eq!(
        mapped.range.start.utf8_offset(),
        start + "// generated\n".len()
    );
    assert_eq!(mapped.range.end.utf8_offset(), end + "// generated\n".len());
    assert!(mapped.collapsed);
    let projection = crate::TextFoldProjection::new(&updated, &state.editor.folds).unwrap();
    assert!(projection.display_text().contains("…"));
    assert!(!projection.display_text().contains("work();"));
    state.undo().unwrap();
    assert_eq!(state.editor.folds, vec![fold]);
    state.redo().unwrap();
    assert_eq!(
        crate::TextFoldProjection::new(&updated, &state.editor.folds).unwrap(),
        projection
    );
}

#[test]
fn disjoint_edits_at_both_fold_edges_leave_insertions_visible_across_history() {
    let source = "a秘密z";
    let fold = crate::TextFoldRange::new("body", crate::TextRange::new(source, 1, 7).unwrap(), "…");
    let selections = selection_set(source, &[(1, 1), (7, 7)], 1);
    let mut state = TextEditState::default();
    state.sync_from_model(source);
    state.sync_editor_config(
        &editor_config(Some(selections.clone()), vec![fold.clone()]),
        false,
    );
    let (result, transaction) = crate::TextEditPipeline::default()
        .apply_selection_set_with(
            &state.editing_value(),
            &selections,
            |_| std::borrow::Cow::Borrowed("!"),
            crate::TextEditSource::Keyboard,
        )
        .unwrap();
    let text = state.commit_editor_transaction(transaction, result.new_selections);
    assert_eq!(text, "a!秘密!z");
    let projected = |state: &TextEditState| {
        crate::TextFoldProjection::new(&state.committed_text(), &state.editor.folds)
            .unwrap()
            .display_text()
            .to_owned()
    };
    assert_eq!(projected(&state), "a!…!z");
    state.undo().unwrap();
    assert_eq!(state.editor.folds, vec![fold]);
    assert_eq!(projected(&state), "a…z");
    state.redo().unwrap();
    assert_eq!(projected(&state), "a!…!z");
}

#[test]
fn undo_restores_a_deleted_fold_and_redo_removes_it_again() {
    let mut state = TextEditState::default();
    let source = "aBCDd";
    let fold = crate::TextFoldRange::new("body", crate::TextRange::new(source, 1, 4).unwrap(), "…");
    state.sync_from_model(source);
    state.sync_editor_config(&editor_config(None, vec![fold.clone()]), false);
    state.apply_editing_value(crate::TextEditingValue::from_text("ad"));
    assert!(state.editor.folds.is_empty());
    state.undo().unwrap();
    assert_eq!(state.editor.folds, vec![fold]);
    state.redo().unwrap();
    assert!(state.editor.folds.is_empty());
}

#[test]
fn editor_config_sync_preserves_runtime_changes_and_resets_invalid_ranges() {
    let mut state = TextEditState::default();
    state.sync_from_model("abcdef");
    let configured = selection_set("abcdef", &[(1, 1), (5, 5)], 0);
    let fold =
        crate::TextFoldRange::new("body", crate::TextRange::new("abcdef", 0, 2).unwrap(), "…");
    let config = crate::ui::widgets::text_input::TextInputEditorRuntimeConfig {
        selections: Some(configured),
        initial_selection: None,
        folds: vec![fold],
        on_selection_change: None,
        on_fold_toggle: None,
    };
    assert!(state.sync_editor_config(&config, false));
    let runtime_selections = selection_set("abcdef", &[(2, 2), (4, 4)], 1);
    state.editor.selection_set = Some(runtime_selections.clone());
    state.caret = 4;
    state.anchor = 4;
    state.editor.folds[0].collapsed = false;
    assert!(!state.sync_editor_config(&config, false));
    assert_eq!(state.editor.selection_set, Some(runtime_selections));
    assert!(!state.editor.folds[0].collapsed);
    state.sync_from_model("x");
    assert!(!state.sync_editor_config(&config, true));
    assert_eq!(
        state.editor.selection_set,
        Some(crate::TextSelectionSet::caret_at_end("x"))
    );
    assert!(state.editor.folds.is_empty());
    assert_eq!((state.anchor, state.caret), (1, 1));
    let configured_for_new_text = crate::ui::widgets::text_input::TextInputEditorRuntimeConfig {
        selections: Some(selection_set("x", &[(0, 0)], 0)),
        initial_selection: None,
        folds: vec![crate::TextFoldRange::new(
            "new-body",
            crate::TextRange::new("x", 0, 1).unwrap(),
            "…",
        )],
        on_selection_change: None,
        on_fold_toggle: None,
    };
    assert!(state.sync_editor_config(&configured_for_new_text, true));
    assert_eq!(
        state.editor.selection_set,
        configured_for_new_text.selections.clone()
    );
    assert_eq!((state.anchor, state.caret), (0, 0));
    assert_eq!(state.editor.folds, configured_for_new_text.folds);
}

#[test]
fn initial_selection_bootstraps_without_overwriting_runtime_selection() {
    let mut state = TextEditState::default();
    state.sync_from_model("alpha beta");
    let mut config = crate::ui::widgets::text_input::TextInputEditorRuntimeConfig {
        selections: None,
        initial_selection: Some(crate::TextSelection::collapsed(
            crate::TextPosition::from_utf8("alpha beta", 5).unwrap(),
        )),
        folds: Vec::new(),
        on_selection_change: None,
        on_fold_toggle: None,
    };

    assert!(state.sync_editor_config(&config, false));
    assert_eq!((state.anchor, state.caret), (5, 5));
    let runtime_selections = selection_set("alpha beta", &[(1, 1), (7, 7)], 1);
    state.editor.selection_set = Some(runtime_selections.clone());
    state.caret = 7;
    state.anchor = 7;
    assert!(!state.sync_editor_config(&config, false));
    assert_eq!(state.editor.selection_set, Some(runtime_selections.clone()));

    config.folds.push(crate::TextFoldRange::new(
        "word",
        crate::TextRange::new("alpha beta", 0, 5).unwrap(),
        "…",
    ));
    assert!(state.sync_editor_config(&config, false));
    assert_eq!(state.editor.selection_set, Some(runtime_selections.clone()));

    config.initial_selection = Some(crate::TextSelection::collapsed(crate::TextPosition::START));
    assert!(!state.sync_editor_config(&config, false));
    assert_eq!(state.editor.selection_set, Some(runtime_selections));

    state.sync_from_model("gamma");
    assert!(state.sync_editor_config(&config, true));
    assert_eq!(
        state.editor.selection_set,
        Some(
            crate::TextSelectionSet::new(
                "gamma",
                vec![crate::TextSelection::collapsed(crate::TextPosition::START)],
                0,
            )
            .unwrap()
        )
    );
    assert_eq!((state.anchor, state.caret), (0, 0));
}
