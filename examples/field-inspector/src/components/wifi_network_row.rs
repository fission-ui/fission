use crate::components::ui::{MutedText, SoftPanel, StatusPill};
use crate::model::{CapabilityState, FieldInspectorState};
use fission::prelude::*;
fission_component! {
    pub WifiNetworkRow<FieldInspectorState> {
        network: WifiNetwork,
    }

    view(row, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
        let security = match row.network.security {
            WifiSecurity::Open => cx.view.tr("inspection.net.open"),
            WifiSecurity::Wep => "WEP".to_string(),
            WifiSecurity::Wpa => "WPA".to_string(),
            WifiSecurity::Wpa2 => "WPA2".to_string(),
            WifiSecurity::Wpa3 => "WPA3".to_string(),
            WifiSecurity::Enterprise => cx.view.tr("inspection.net.enterprise"),
            WifiSecurity::Unknown => cx.view.tr("inspection.net.unknown"),
        };
        let detail = row
            .network
            .rssi
            .map(|signal| format!("{security} · {signal} dBm"))
            .unwrap_or(security);
        let name = if row.network.ssid.is_empty() {
            cx.view.tr("inspection.net.unnamed")
        } else {
            row.network.ssid.clone()
        };
    } => SoftPanel(
        Row(
            gap: tokens.spacing.s,
            children: [
                Column(
                    gap: tokens.spacing.xs,
                    flex_grow: 1.0,
                    children: [
                        Text(name)
                            .size(typography.label_large_size)
                            .weight(typography.font_weight_bold),
                        MutedText(detail),
                    ],
                ),
                StatusPill(
                    if row.network.connected {
                        cx.view.tr("inspection.net.connected")
                    } else {
                        cx.view.tr("inspection.net.visible")
                    },
                    CapabilityState::Ready,
                ),
            ],
        ),
    )
}
