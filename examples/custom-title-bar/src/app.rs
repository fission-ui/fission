use crate::close_confirmation::CloseConfirmation;
use crate::state::AppState;
use crate::title_bar::TitleBar;
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub App<AppState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typeface = &tokens.typography;
        let ink = tokens.colors.text_primary;
        let compact = cx.view.viewport_size().width < 560.0;
        let inset = if compact {
            tokens.spacing.m
        } else {
            tokens.spacing.xl
        };
        let title_size = if compact {
            typeface.heading1_size
        } else {
            typeface.display_sm_size
        };
        let body_size = if compact {
            typeface.body_large_size
        } else {
            typeface.heading_size
        };
        let count = state.word_count();
        let noun = cx.view.tr(if count == 1 {
            "window.word"
        } else {
            "window.words"
        });
    } => Container(
        Column(
            children: [
                if state.embedded {
                    TitleBar()
                } else {
                    WindowDragRegion::new(TitleBar).semantics_identifier("window.drag")
                }
                if state.window_error {
                    Text(cx.view.tr("window.error")).color(tokens.colors.error)
                }
                if state.pending_close.is_some() {
                    Container(CloseConfirmation())
                        .flex_grow(1.0)
                        .padding_all(inset)
                        .border_bottom(tokens.colors.border, 1.0)
                } else {
                    Container(
                        Column(
                            gap: tokens.spacing.s,
                            children: [
                                TextInput(
                                    key: "heading",
                                    semantics_identifier: "window.heading".to_string(),
                                    bind: state.heading,
                                    placeholder: Some(cx.view.tr("window.new_heading").into()),
                                    borderless: true,
                                    font_size: Some(title_size),
                                    line_height: Some(title_size * typeface.line_height_heading),
                                    font_weight: Some(typeface.font_weight_bold),
                                    font_family: Some(typeface.font_family_serif.clone()),
                                    text_color: Some(ink),
                                    height: Some(title_size * 1.6),
                                ),
                                Container(
                                    TextInput(
                                        key: "note",
                                        semantics_identifier: "window.note".to_string(),
                                        bind: state.note,
                                        placeholder: Some(cx.view.tr("window.new_note").into()),
                                        borderless: true,
                                        multiline: true,
                                        expands: true,
                                        submit_on_enter: false,
                                        font_size: Some(body_size),
                                        line_height: Some(body_size * typeface.line_height_normal),
                                        font_family: Some(typeface.font_family_serif.clone()),
                                        text_color: Some(ink),
                                    ),
                                )
                                    .flex_grow(1.0),
                            ],
                        ),
                    )
                        .flex_grow(1.0)
                        .padding_all(inset)
                        .border_bottom(tokens.colors.border, 1.0)
                }
                Container(
                    Row(
                        align_items: AlignItems::Center,
                        children: [
                            Text(format!("{count} {noun}")).color(ink),
                            Spacer(flex_grow: 1.0),
                            Text(cx.view.tr("window.scope")).color(ink),
                        ],
                    ),
                )
                    .padding_all(tokens.spacing.m),
            ],
        ),
    )
        .width_length(Length::percent(100.0))
        .height_length(Length::percent(100.0))
        .bg(tokens.colors.background)
}
