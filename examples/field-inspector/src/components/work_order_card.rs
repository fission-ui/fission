use super::priority_badge::PriorityBadge;
use crate::data::WorkOrder;
use crate::model::{on_select_order, FieldInspectorState, SelectOrder};
use fission::prelude::*;

fission_component! {
    pub(super) WorkOrderCard<FieldInspectorState> {
        order: WorkOrder,
    }

    view(row, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
        let order = &row.order;
        let selected = order.id == state.selected_order_id;
        let identifier = format!("field-inspector.work-order.{}", order.id);
    } => Pressable(
        Container(
            Container(
                Row(
                    align_items: ir_op::AlignItems::Center,
                    gap: tokens.spacing.s,
                    children: [
                        Column(
                            gap: tokens.spacing.xs,
                            flex_grow: 1.0,
                            children: [
                                Row(
                                    gap: tokens.spacing.m,
                                    align_items: ir_op::AlignItems::Center,
                                    children: [
                                        Text(order.id)
                                            .size(ty.body_large_size)
                                            .weight(ty.font_weight_bold),
                                        PriorityBadge(order.priority),
                                    ],
                                ),
                                Text(order.title).size(ty.body_medium_size),
                                Text(format!("{} · {}", order.site, order.due))
                                    .size(ty.font_size_sm)
                                    .color(tokens.colors.text_secondary),
                            ],
                        ),
                        Icon::svg(material::navigation::chevron_right::round()),
                    ],
                ),
            )
                .padding_all(tokens.spacing.m)
                .bg(if selected {
                    tokens.colors.primary_subtle
                } else {
                    tokens.colors.surface
                })
                .border_bottom(tokens.colors.border, 1.0),
        )
            .padding([4.0, 0.0, 0.0, 0.0])
            .bg(if selected {
                tokens.colors.primary
            } else {
                tokens.colors.surface
            }),
    )
        .id(WidgetId::explicit(&identifier))
        .semantics_identifier(identifier)
        .label(format!("{} {}", order.id, order.title))
        .role(PressableRole::Button)
        .on_press(with_reducer!(cx.build, SelectOrder(order.id.to_string()), on_select_order))
}
