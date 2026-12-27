use super::hero::AppBar;
use super::main_column::Inspection;
use super::work_orders::WorkOrders;
use crate::model::FieldInspectorState;
use fission::prelude::*;

const WIDE: f32 = 860.0;
const RAIL: f32 = 328.0;

fission_component! {
    pub FieldInspectorApp<FieldInspectorState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let compact = cx.view.viewport_size().width < WIDE;
    } => Container(
        SafeArea(
            id: WidgetId::explicit("field-inspector.safe-area"),
            child: Column(
                children: [
                    AppBar(compact && !state.orders_visible),
                    if !compact {
                        Row(
                            align_items: ir_op::AlignItems::Stretch,
                            flex_grow: 1.0,
                            children: [
                                Container(Container(WorkOrders()).bg(tokens.colors.surface))
                                    .width(RAIL)
                                    .padding([0.0, 1.0, 0.0, 0.0])
                                    .bg(tokens.colors.border),
                                Container(Inspection(false)).flex_grow(1.0).flex_shrink(1.0),
                            ],
                        )
                    } else {
                        Container(
                            if state.orders_visible {
                                WorkOrders()
                            } else {
                                Inspection(true)
                            },
                        )
                            .flex_grow(1.0)
                            .min_height(0.0)
                    },
                ],
            ),
        ),
    )
        .height_length(Length::percent(100.0))
        .width_length(Length::percent(100.0))
        .bg(tokens.colors.background)
}
