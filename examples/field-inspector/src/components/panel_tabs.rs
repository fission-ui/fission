use super::active_panel::ActiveInspectorPanel;
use crate::model::{on_select_panel, FieldInspectorState, InspectorPanel, SelectPanel};
use fission::prelude::*;

fission_component! {
    pub(super) Section<FieldInspectorState> {
        panel: InspectorPanel,
    }

    view(row, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let (key, icon) = match row.panel {
            InspectorPanel::Verify => (
                "verify",
                material::communication::qr_code_scanner::outlined(),
            ),
            InspectorPanel::Evidence => ("evidence", material::image::image::outlined()),
            InspectorPanel::Sensors => ("sensors", material::action::sensors::outlined()),
            InspectorPanel::Review => ("review", material::action::description::outlined()),
            InspectorPanel::Security => ("security", material::hardware::security::outlined()),
            InspectorPanel::Overview => ("overview", material::action::assignment::outlined()),
        };
        let open = state.panel == row.panel && state.panel_open;
        let label = cx.view.tr(&format!("inspection.{key}"));
        let identifier = format!("field-inspector.panel.{key}");
        let arrow = if open {
            material::navigation::expand_less::round()
        } else {
            material::navigation::expand_more::round()
        };
    } => Container(
        Column(
            children: [
                Pressable(
                    Container(
                        Row(
                            gap: tokens.spacing.m,
                            align_items: ir_op::AlignItems::Center,
                            children: [
                                Icon::svg(icon),
                                Text(label.clone())
                                    .size(tokens.typography.body_large_size)
                                    .weight(tokens.typography.font_weight_bold),
                                Spacer(flex_grow: 1.0),
                                Icon::svg(arrow),
                            ],
                        ),
                    )
                        .padding_all(tokens.spacing.m)
                        .bg(if open {
                            tokens.colors.primary_subtle
                        } else {
                            tokens.colors.surface
                        })
                        .border_radius(tokens.radii.medium),
                )
                    .id(WidgetId::explicit(&identifier))
                    .semantics_identifier(identifier)
                    .label(label)
                    .role(PressableRole::Button)
                    .on_press(with_reducer!(cx.build, SelectPanel(row.panel), on_select_panel)),
                if open {
                    ActiveInspectorPanel()
                },
            ],
        ),
    )
        .padding_all(1.0)
        .border(tokens.colors.border, 1.0)
        .border_radius(tokens.radii.medium)
}
