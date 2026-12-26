use crate::state::{confirm_close, AppState, ConfirmClose};
use fission::prelude::*;

const PROMPT_WIDTH: f32 = 360.0;

fission_component! {
    pub(crate) CloseConfirmation<AppState>
    view(_dialog, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let keep = cx.build.bind(
            ConfirmClose(WindowCloseRequestDecision::Cancel),
            reduce_with!(confirm_close),
        );
        let discard = cx.build.bind(
            ConfirmClose(WindowCloseRequestDecision::Accept),
            reduce_with!(confirm_close),
        );
        let action_height = tokens.sizing.min_touch_target;
        let typeface = &tokens.typography;
    } => Center(
        Container(
            Column(
                gap: tokens.spacing.m,
                children: [
                    Text(cx.view.tr("window.unsaved"))
                        .family(typeface.font_family_serif.clone())
                        .size(typeface.heading_size)
                        .weight(typeface.font_weight_bold),
                    Text(cx.view.tr("window.unsaved_detail"))
                        .size(typeface.body_medium_size)
                        .line_height(typeface.body_medium_size * typeface.line_height_normal)
                        .color(tokens.colors.text_secondary),
                    Button(
                        child: Text(cx.view.tr("window.keep_editing")),
                        height: action_height,
                        width_length: Length::percent(100.0),
                        on_press: keep,
                    )
                        .semantics_identifier("window.keep_editing"),
                    Button(
                        child: Text(cx.view.tr("window.discard")),
                        height: action_height,
                        width_length: Length::percent(100.0),
                        variant: ButtonVariant::Ghost,
                        on_press: discard,
                    )
                        .semantics_identifier("window.discard"),
                ],
            ),
        )
            .width_length(Length::percent(100.0))
            .max_width(PROMPT_WIDTH),
    )
}
