use fission::prelude::*;

fission_component! {
    pub CounterApp<()> {
        state {
            count: u64 = 0,
        }
    }

    view(counter, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typeface = &tokens.typography;
    } => Center(
        Column(
            align_items: ir_op::AlignItems::Center,
            gap: tokens.spacing.l,
            children: [
                Text("Counter").size(typeface.display_sm_size).weight(typeface.font_weight_bold),
                Text(counter.count.to_string())
                    .size(typeface.display_md_size * 2.0)
                    .weight(typeface.font_weight_bold),
                Button(
                    child: Text("Increment"),
                    width: 194.0,
                    height: 56.0,
                    background_fill: Fill::Solid(Color {
                        r: 39,
                        g: 89,
                        b: 230,
                        a: 255,
                    }),
                    size: ComponentSize::Xl,
                    key: "increment",
                    on_press: reduce { counter.count += 1; },
                )
                    .semantics_identifier("counter.increment"),
            ],
        ),
    )
}
