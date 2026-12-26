use super::{CompletedFooter, ThemeSwitch, TodoComposer, TodoHeader, TodoList};
use crate::state::TodoState;
use fission::op::AlignItems;
use fission::prelude::*;

const READING_WIDTH: f32 = 620.0;

fission_component! {
    pub TodoApp<TodoState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let inset = if cx.view.viewport_size().width < 520.0 {
            tokens.spacing.m
        } else {
            tokens.spacing.xl
        };
    } => Container(
        Scroll(
            direction: FlexDirection::Column,
            child: Column(
                align_items: AlignItems::Center,
                gap: tokens.spacing.l,
                children: [
                    Row(
                        align_items: AlignItems::Center,
                        children: [
                            Text(cx.view.tr("todo.today"))
                                .family(tokens.typography.font_family_serif.clone())
                                .weight(tokens.typography.font_weight_bold)
                                .color(tokens.colors.heading),
                            Spacer(flex_grow: 1.0),
                            ThemeSwitch(),
                        ],
                    ),
                    Container(
                        Column(
                            gap: tokens.spacing.l,
                            children: [
                                TodoHeader(),
                                TodoComposer(),
                                TodoList(),
                                if state.completed_count() > 0 {
                                    CompletedFooter()
                                },
                            ],
                        ),
                    )
                        .width_length(Length::percent(100.0))
                        .max_width(READING_WIDTH),
                ],
            ),
        ),
    )
        .width_length(Length::percent(100.0))
        .height_length(Length::percent(100.0))
        .bg(tokens.colors.background)
        .padding_all(inset)
}
