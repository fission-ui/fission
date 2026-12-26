use crate::model::{show_orders, CapabilityProviderMode, FieldInspectorState, ShowOrders};
use fission::prelude::*;

fission_component! {
    pub(super) AppBar<FieldInspectorState> {
        back: bool,
    }

    view(bar, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
    } => Container(
        Row(
            align_items: ir_op::AlignItems::Center,
            gap: tokens.spacing.s,
            wrap: ir_op::FlexWrap::Wrap,
            children: [
                if bar.back {
                    Pressable(
                        Row(
                            align_items: ir_op::AlignItems::Center,
                            gap: tokens.spacing.s,
                            children: [
                                Icon::svg(material::navigation::arrow_back::round()).color(Color::WHITE),
                                Text(cx.view.tr("inspection.orders"))
                                    .color(Color::WHITE)
                                    .size(ty.heading_size)
                                    .weight(ty.font_weight_bold),
                            ],
                        ),
                    )
                        .semantics_identifier("field-inspector.back")
                        .role(PressableRole::Button)
                        .label(cx.view.tr("inspection.orders"))
                        .on_press(with_reducer!(cx.build, ShowOrders, show_orders))
                } else {
                    Row(
                        align_items: ir_op::AlignItems::Center,
                        gap: tokens.spacing.m,
                        children: [
                            Icon::svg(material::social::engineering::outlined())
                                .size(ty.heading1_size)
                                .color(Color::WHITE),
                            Text(cx.view.tr("inspection.title"))
                                .size(ty.heading2_size)
                                .weight(ty.font_weight_bold)
                                .color(Color::WHITE),
                        ],
                    )
                }
                if state.provider_mode == CapabilityProviderMode::DemoMemory {
                    Text(cx.view.tr("inspection.demo")).color(Color::WHITE).size(ty.font_size_sm)
                },
            ],
        ),
    )
        .width_length(Length::percent(100.0))
        .padding_all(tokens.spacing.m)
        .bg(tokens.colors.primary)
}
