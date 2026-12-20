use fission::prelude::*;

#[test]
fn editor_uses_source_offsets_through_the_public_prelude() {
    let text = "a日本語b";
    let range = TextRange::new(text, 1, text.len() - 1).unwrap();
    let editor = TextInputEditor::new(
        WidgetId::explicit("source"),
        TextInput::default().value(text),
    )
    .selections(TextSelectionSet::caret_at_end(text))
    .folds([TextFoldRange::new("middle", range, "…")]);

    let projection = TextFoldProjection::new(text, editor.fold_ranges()).unwrap();
    assert_eq!(projection.display_text(), "a…b");
    let selections = editor.selection_set().unwrap();
    let caret = selections.primary().extent.utf8_offset();
    assert_eq!(caret, text.len());
    assert_eq!(
        projection
            .source_to_display(text, caret, TextAffinity::Downstream)
            .unwrap(),
        TextFoldDisplayOffset::Display(TextPosition::from_utf8("a…b", "a…b".len()).unwrap())
    );
    let _: Widget = editor.into();
}
