use super::work_order_card::WorkOrderCard;
use crate::model::FieldInspectorState;
use fission::prelude::*;

fission_component! {
    pub(super) WorkOrders<FieldInspectorState>
    view(_list, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Scroll(
        id: WidgetId::explicit("field-inspector.orders"),
        flex_grow: 1.0,
        child: Column(
            children: [
                Container(
                    Text(cx.view.tr("inspection.orders"))
                        .size(tokens.typography.heading2_size)
                        .weight(tokens.typography.font_weight_bold),
                )
                    .padding_all(tokens.spacing.l),
                for order in &state.orders {
                    WorkOrderCard(order.clone(), key: order.id)
                },
            ],
        ),
    )
}
