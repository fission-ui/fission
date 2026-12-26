use crate::components::ui::{ActionButton, Metric};
use crate::model::{
    on_capture_evidence_photo, on_record_voice_note, on_toggle_torch, CaptureEvidencePhoto,
    FieldInspectorState, RecordVoiceNote, ToggleTorch,
};
use fission::prelude::*;
fission_component! {
    pub EvidenceControls<FieldInspectorState> {}
    view(_controls, state, cx) {
        let capture = with_reducer!(cx.build, CaptureEvidencePhoto, on_capture_evidence_photo);
        let torch = with_reducer!(cx.build, ToggleTorch, on_toggle_torch);
        let record = with_reducer!(cx.build, RecordVoiceNote, on_record_voice_note);
    } => Column(
        gap: cx.view.env().theme.tokens.spacing.s,
        children: [
            ActionButton(
                "field-inspector.evidence.capture".to_string(),
                cx.view.tr("inspection.evidence.capture"),
                capture,
                ButtonVariant::Primary,
            ),
            ActionButton(
                "field-inspector.evidence.torch".to_string(),
                if state.torch_on {
                    cx.view.tr("inspection.evidence.torch_off")
                } else {
                    cx.view.tr("inspection.evidence.torch_on")
                },
                torch,
                ButtonVariant::SecondaryGray,
            ),
            ActionButton(
                "field-inspector.evidence.voice-note".to_string(),
                cx.view.tr("inspection.evidence.record"),
                record,
                ButtonVariant::SecondaryColor,
            ),
            Metric(
                cx.view.tr("inspection.evidence.cameras"),
                state
                    .camera_availability
                    .as_ref()
                    .map(|value| value.devices.len().to_string())
                    .unwrap_or_else(|| cx.view.tr("inspection.status.unchecked")),
                key: "evidence_controls.camera",
            ),
            Metric(
                cx.view.tr("inspection.evidence.microphones"),
                state
                    .microphone_availability
                    .as_ref()
                    .map(|value| value.devices.len().to_string())
                    .unwrap_or_else(|| cx.view.tr("inspection.status.unchecked")),
                key: "evidence_controls.microphone",
            ),
        ],
    )
}
