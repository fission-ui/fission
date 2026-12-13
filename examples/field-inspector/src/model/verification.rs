//! One scan belongs to exactly one order. Ignore late replies after navigation.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanStatus {
    Idle,
    Waiting,
    CameraUnavailable,
    NfcUnavailable,
    Unreadable,
    Verified,
    Mismatch,
}

impl FieldInspectorState {
    fn start_scan(&mut self) -> u64 {
        self.panel = InspectorPanel::Verify;
        self.scan = ScanStatus::Waiting;
        self.scanned_barcode = None;
        self.scanned_nfc = None;
        self.completed_checklist.remove("identity");
        self.completed_checklist.remove("report");
        self.scan_generation = self.scan_generation.wrapping_add(1);
        self.scan_generation
    }
}

#[fission_reducer(VerifyWithBarcode)]
pub fn on_verify_with_barcode(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    let request = state.start_scan();
    let next = ctx
        .effects
        .bind(CameraReady(request), reduce_with!(on_camera_ready));
    ctx.effects
        .camera()
        .request_permission(CameraPermissionRequest {
            reason: Some("Scan the selected asset label".into()),
        })
        .on_ok(next.clone())
        .on_err(next);
}

#[fission_reducer(CameraReady)]
fn on_camera_ready(
    state: &mut FieldInspectorState,
    request: u64,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if request != state.scan_generation {
        return;
    }
    if ctx.input.capability_ok(REQUEST_CAMERA_PERMISSION) != Some(CameraPermission::Granted) {
        state.scan = ScanStatus::CameraUnavailable;
        return;
    }
    let finish = ctx
        .effects
        .bind(ScanFinished(request), reduce_with!(on_scan_finished));
    ctx.effects
        .barcode_scanner()
        .scan(BarcodeScanRequest {
            formats: vec![BarcodeFormat::QrCode, BarcodeFormat::Code128],
            prompt: Some(format!("Scan {}", state.selected_order().asset.id)),
            camera_id: None,
            timeout_ms: Some(10_000),
            allow_multiple: false,
        })
        .on_ok(finish.clone())
        .on_err(finish);
}

#[fission_reducer(VerifyWithNfc)]
pub fn on_verify_with_nfc(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    let request = state.start_scan();
    let finish = ctx
        .effects
        .bind(ScanFinished(request), reduce_with!(on_scan_finished));
    ctx.effects
        .nfc()
        .scan_tag(NfcScanRequest {
            technologies: vec![NfcTechnology::Ndef],
            message: Some(format!("Tap {}", state.selected_order().asset.id)),
            timeout_ms: Some(10_000),
            read_multiple_records: false,
        })
        .on_ok(finish.clone())
        .on_err(finish);
}

#[fission_reducer(ScanFinished)]
fn on_scan_finished(
    state: &mut FieldInspectorState,
    request: u64,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if request != state.scan_generation || state.scan != ScanStatus::Waiting {
        return;
    }
    if let Some(results) = ctx.input.capability_ok(SCAN_BARCODE) {
        if results.items.is_empty() {
            state.scan = ScanStatus::Unreadable;
            return;
        }
        state.scanned_barcode = Some(results);
    } else if let Some(tag) = ctx.input.capability_ok(SCAN_NFC_TAG) {
        state.scanned_nfc = Some(tag);
    } else {
        state.scan = match ctx.input.unscoped() {
            ActionInput::CapabilityErr { capability, .. } if capability == SCAN_NFC_TAG.name => {
                ScanStatus::NfcUnavailable
            }
            _ => ScanStatus::CameraUnavailable,
        };
        return;
    }
    if state.asset_barcode_matches() || state.asset_nfc_matches() {
        state.complete_check("identity");
        state.scan = ScanStatus::Verified;
        ctx.effects.haptics().selection();
    } else {
        state.scan = ScanStatus::Mismatch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_matching_result_for_the_current_request_can_complete_identity() -> anyhow::Result<()>
    {
        let mut runtime = fission::core::Runtime::default();
        runtime.add_app_state(Box::new(FieldInspectorState::default()))?;
        let mut registry = fission::core::registry::ActionRegistry::new();
        registry.register(reduce_with!(on_scan_finished));
        runtime.absorb_registry(registry);

        let reply = |value: &str| ActionInput::CapabilityOk {
            capability: SCAN_BARCODE.name.into(),
            req_id: 1,
            payload: serde_json::to_vec(&BarcodeScanResults {
                items: vec![BarcodeScanResult {
                    value: value.to_string(),
                    format: BarcodeFormat::QrCode,
                    raw_bytes: Vec::new(),
                    bounds: Vec::new(),
                    symbology_identifier: None,
                }],
            })
            .unwrap(),
        };
        let widget = WidgetId::explicit("asset");
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        let id = state.start_scan();
        let correct = reply(state.selected_order().asset.expected_barcode);
        runtime.dispatch_with_input(ScanFinished(id).into(), widget, &correct)?;
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        assert_eq!(state.scan, ScanStatus::Verified);
        assert!(state.completed_checklist.contains("identity"));

        let id = state.start_scan();
        runtime.dispatch_with_input(ScanFinished(id).into(), widget, &reply("different asset"))?;
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        assert_eq!(state.scan, ScanStatus::Mismatch);
        assert!(!state.completed_checklist.contains("identity"));

        let old = state.start_scan();
        state.reset_for_order("WO-1052".into());
        state.start_scan();
        runtime.dispatch_with_input(ScanFinished(old).into(), widget, &correct)?;
        let state = runtime.get_app_state::<FieldInspectorState>().unwrap();
        assert_eq!(state.scan, ScanStatus::Waiting);
        assert!(state.scanned_barcode.is_none());
        Ok(())
    }
}
