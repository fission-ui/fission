use fission::prelude::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CounterState {
    count: u32,
}

impl GlobalState for CounterState {}

fission_component! {
    pub CounterApp<CounterState>
    view(_counter, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Center(
        Column(
            gap: tokens.spacing.m,
            align_items: ir_op::AlignItems::Center,
            children: [
                Text(format!("Count: {}", state.count)),
                Button(
                    key: "increment",
                    child: Text("Increment"),
                    on_press: reduce { state.count += 1; },
                )
                    .semantics_identifier("counter.increment"),
            ],
        ),
    )
}
