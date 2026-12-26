use crate::labels::pounds;
use fission::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pages: u32,
    screens: u32,
}

impl Default for Quote {
    fn default() -> Self {
        Self {
            pages: 4,
            screens: 3,
        }
    }
}

impl Quote {
    fn total(&self) -> u32 {
        600 + self.pages * 45 + self.screens * 80
    }
}

impl GlobalState for Quote {}

fission_component! {
    pub Calculator<Quote>
    view(_calculator, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Center(
        Column(
            gap: tokens.spacing.m,
            align_items: ir_op::AlignItems::Center,
            children: [
                Text(cx.view.tr("quote.title")).size(tokens.typography.heading2_size),
                Text(cx.view.tr("quote.base")),
                Text(format!("{}: {}", cx.view.tr("quote.pages"), state.pages)),
                Row(
                    gap: tokens.spacing.s,
                    children: [
                        Button(
                            key: "remove-page",
                            child: Text(cx.view.tr("page.remove")),
                            disabled: state.pages == 1,
                            on_press: reduce { state.pages -= 1; },
                        )
                            .semantics_identifier("remove-page"),
                        Button(
                            key: "add-page",
                            child: Text(cx.view.tr("page.add")),
                            disabled: state.pages == 99,
                            on_press: reduce { state.pages += 1; },
                        )
                            .semantics_identifier("add-page"),
                    ],
                ),
                Text(format!("{}: {}", cx.view.tr("quote.screens"), state.screens)),
                Row(
                    gap: tokens.spacing.s,
                    children: [
                        Button(
                            key: "remove-screen",
                            child: Text(cx.view.tr("screen.remove")),
                            disabled: state.screens == 1,
                            on_press: reduce { state.screens -= 1; },
                        )
                            .semantics_identifier("remove-screen"),
                        Button(
                            key: "add-screen",
                            child: Text(cx.view.tr("screen.add")),
                            disabled: state.screens == 99,
                            on_press: reduce { state.screens += 1; },
                        )
                            .semantics_identifier("add-screen"),
                    ],
                ),
                Text(pounds(state.total())).size(tokens.typography.heading1_size),
                Button(
                    key: "reset",
                    child: Text(cx.view.tr("edit.reset")),
                    on_press: reduce { *state = Quote::default(); },
                )
                    .semantics_identifier("reset"),
            ],
        ),
    )
}
