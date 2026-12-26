use crate::model::{
    nfc_uri_for_display, on_verify_with_barcode, on_verify_with_nfc, FieldInspectorState,
    ScanStatus, VerifyWithBarcode, VerifyWithNfc,
};
use fission::prelude::*;

fission_component! {
    pub VerifyPanel<FieldInspectorState>
    view(_panel, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
        let waiting = state.scan == ScanStatus::Waiting;
        let feedback = match state.scan {
            ScanStatus::Idle | ScanStatus::Waiting => None,
            ScanStatus::Verified => Some("inspection.match"),
            ScanStatus::Mismatch => Some("inspection.mismatch"),
            ScanStatus::CameraUnavailable => Some("inspection.camera_unavailable"),
            ScanStatus::NfcUnavailable => Some("inspection.nfc_unavailable"),
            ScanStatus::Unreadable => Some("inspection.empty_scan"),
        };
    } => Container(
        Column(
            gap: tokens.spacing.m,
            children: [
                Column(
                    gap: tokens.spacing.xs,
                    children: [
                        Text(cx.view.tr("inspection.equipment"))
                            .color(tokens.colors.text_secondary),
                        Text(state.selected_order().asset.id)
                            .size(ty.heading_size)
                            .weight(ty.font_weight_bold),
                    ],
                ),
                Button(
                    size: ComponentSize::Xl,
                    height: 48.0,
                    disabled: waiting,
                    variant: ButtonVariant::Filled,
                    on_press: with_reducer!(cx.build, VerifyWithBarcode, on_verify_with_barcode),
                    content: ButtonContent::new(cx.view.tr("inspection.barcode")).leading_icon(Icon::svg(
                        material::communication::qr_code_scanner::outlined(),
                    )),
                )
                    .width_length(Length::percent(100.0))
                    .semantics_identifier("field-inspector.verify.barcode"),
                Button(
                    size: ComponentSize::Xl,
                    height: 48.0,
                    disabled: waiting,
                    variant: ButtonVariant::Outline,
                    on_press: with_reducer!(cx.build, VerifyWithNfc, on_verify_with_nfc),
                    content: ButtonContent::new(cx.view.tr("inspection.nfc"))
                        .leading_icon(Icon::svg(material::device::nfc::outlined())),
                )
                    .width_length(Length::percent(100.0))
                    .semantics_identifier("field-inspector.verify.nfc"),
                if waiting {
                    Row(
                        gap: tokens.spacing.s,
                        align_items: ir_op::AlignItems::Center,
                        children: [
                            Spinner(
                                id: WidgetId::explicit("asset.scan.pending"),
                                label: None,
                                color: None,
                                motion: SpinnerMotion::Default,
                            ),
                            Text(cx.view.tr("inspection.waiting")),
                        ],
                    )
                }
                if let Some(message) = feedback {
                    Text(cx.view.tr(message))
                        .color(if state.scan == ScanStatus::Verified {
                            tokens.colors.primary
                        } else {
                            tokens.colors.error
                        }),
                }
                if let Some(code) = state
                    .scanned_barcode
                    .as_ref()
                    .and_then(|result| result.items.first()) {
                    Text(code.value.clone()).color(tokens.colors.text_secondary)
                }
                if let Some(uri) = state.scanned_nfc.as_ref().and_then(nfc_uri_for_display) {
                    Text(uri).color(tokens.colors.text_secondary)
                },
            ],
        ),
    )
        .padding_all(tokens.spacing.m)
}
