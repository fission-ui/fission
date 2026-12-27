use crate::async_host::AsyncRegistry;
use fission_core::{
    collect_data_stream, single_chunk_data_stream, BarcodeFormat, BarcodePoint, BarcodeScanResult,
    BarcodeScanResults, BarcodeScannerError, BluetoothAdvertiseReceipt, BluetoothAdvertiseRequest,
    BluetoothAvailability, BluetoothConnection, BluetoothDevice, BluetoothError, BluetoothMode,
    BluetoothPermission, BluetoothPermissionRequest, BluetoothReadResult, BluetoothScanResult,
    BluetoothStopAdvertiseRequest, CameraAvailability, CameraCapture, CameraDevice, CameraError,
    CameraFacing, CameraFlashlightRequest, CameraImageFormat, CameraPermission,
    CameraPermissionRequest, GeolocationError, GeolocationPermission, GeolocationPermissionRequest,
    GeolocationPosition, HapticError, HapticImpactStyle, HapticPatternStep, MicrophoneAvailability,
    MicrophoneCapture, MicrophoneDevice, MicrophoneError, MicrophonePermission,
    MicrophonePermissionRequest, NfcAvailability, NfcEmulationRequest, NfcError, NfcRecord,
    NfcRecordTypeNameFormat, NfcSessionReceipt, NfcTag, NfcTechnology, NotificationError,
    NotificationPermission, NotificationPermissionRequest, NotificationReceipt,
    NotificationSchedule, NotificationSettings, PasskeyAuthenticationResult,
    PasskeyAuthenticatorAttachment, PasskeyAvailability, PasskeyError, PasskeyRegistrationResult,
    PasskeyTransport, PushRegistration, PushRegistrationRequest, VolumeError, VolumeLevel,
    WifiAvailability, WifiError, WifiPermission, ADJUST_VOLUME_LEVEL, AUTHENTICATE_BIOMETRIC,
    AUTHENTICATE_PASSKEY, CANCEL_ALL_NOTIFICATIONS, CANCEL_BARCODE_SCAN,
    CANCEL_BIOMETRIC_AUTHENTICATION, CANCEL_CAMERA_CAPTURE, CANCEL_MICROPHONE_CAPTURE,
    CANCEL_NFC_SESSION, CANCEL_NOTIFICATION, CANCEL_PASSKEY_OPERATION, CAPTURE_MICROPHONE_AUDIO,
    CAPTURE_PHOTO, CONNECT_BLUETOOTH_DEVICE, CONNECT_WIFI_NETWORK, DECODE_BARCODE_IMAGE,
    DISCONNECT_BLUETOOTH_DEVICE, DISCONNECT_WIFI_NETWORK, EMULATE_NFC_TAG,
    GET_BIOMETRIC_AVAILABILITY, GET_BLUETOOTH_AVAILABILITY, GET_CAMERA_AVAILABILITY,
    GET_CURRENT_POSITION, GET_GEOLOCATION_PERMISSION, GET_MICROPHONE_AVAILABILITY,
    GET_NFC_AVAILABILITY, GET_NOTIFICATION_SETTINGS, GET_PASSKEY_AVAILABILITY, GET_VOLUME_LEVEL,
    GET_WIFI_AVAILABILITY, HAPTIC_IMPACT, HAPTIC_NOTIFICATION, HAPTIC_PATTERN, HAPTIC_SELECTION,
    READ_BLUETOOTH_CHARACTERISTIC, REGISTER_PASSKEY, REGISTER_PUSH_NOTIFICATIONS,
    REQUEST_BLUETOOTH_PERMISSION, REQUEST_CAMERA_PERMISSION, REQUEST_GEOLOCATION_PERMISSION,
    REQUEST_MICROPHONE_PERMISSION, REQUEST_NOTIFICATION_PERMISSION, REQUEST_WIFI_PERMISSION,
    SCAN_BARCODE, SCAN_BLUETOOTH_DEVICES, SCAN_NFC_TAG, SCAN_WIFI_NETWORKS, SCHEDULE_NOTIFICATION,
    SET_BADGE_COUNT, SET_CAMERA_FLASHLIGHT, SET_VOLUME_LEVEL, SHOW_NOTIFICATION,
    START_BLUETOOTH_ADVERTISING, STOP_BLUETOOTH_ADVERTISING, UNREGISTER_PUSH_NOTIFICATIONS,
    WRITE_BLUETOOTH_CHARACTERISTIC, WRITE_NFC_TAG,
};
use fission_core::{BiometricAvailability, BiometricError};
use js_sys::{Array, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

mod clipboard;

#[wasm_bindgen(module = "/src/web_host/web_capabilities.js")]
extern "C" {
    fn fissionNotificationPermission() -> String;
    #[wasm_bindgen(catch)]
    fn fissionRequestNotificationPermission() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionShowNotification(
        id: &str,
        title: &str,
        body: &str,
        silent: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionScheduleNotification(
        id: &str,
        title: &str,
        body: &str,
        silent: bool,
        delay_ms: f64,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCancelNotification(
        id: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCancelAllNotifications(signal: &web_sys::AbortSignal) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionSetAppBadge(count: JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionClipboardReadText() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionClipboardWriteText(text: &str) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionClipboardReadContent() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionClipboardWriteContent(items: &Array) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionGeolocationPermission() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionRequestPositionPermission(
        precise: bool,
        background: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCurrentPosition(
        high_accuracy: bool,
        timeout_ms: f64,
        maximum_age_ms: f64,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionVibrate(pattern: JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionMediaAvailability(kind: &str) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionRequestMedia(kind: &str, signal: &web_sys::AbortSignal) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCapturePhoto(
        facing: &str,
        width: u32,
        height: u32,
        mime_type: &str,
        quality: u8,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionSetCameraTorch(
        enabled: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCaptureAudio(
        duration_ms: u32,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    fn fissionBarcodeAvailable() -> bool;
    #[wasm_bindgen(catch)]
    fn fissionBarcodeDecode(
        bytes: &Uint8Array,
        content_type: &str,
        formats: &Array,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBarcodeScan(
        formats: &Array,
        timeout_ms: f64,
        allow_multiple: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    fn fissionNfcAvailability() -> JsValue;
    #[wasm_bindgen(catch)]
    fn fissionNfcScan(timeout_ms: f64, signal: &web_sys::AbortSignal) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionNfcWrite(
        records_json: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothAvailability() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothScan(
        services: &Array,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothConnect(
        device_id: &str,
        services: &Array,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothDisconnect(
        connection_id: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothRead(
        connection_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionBluetoothWrite(
        connection_id: &str,
        service_uuid: &str,
        characteristic_uuid: &str,
        value: &Uint8Array,
        with_response: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionPasskeyAvailability() -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionPasskeyRegister(
        request_json: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionPasskeyAuthenticate(
        request_json: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
}

pub(crate) fn register_web_operation_capabilities(async_registry: &mut AsyncRegistry) {
    register_notifications(async_registry);
    clipboard::register_clipboard(async_registry);
    register_geolocation(async_registry);
    register_haptics(async_registry);
    register_camera(async_registry);
    register_microphone(async_registry);
    register_barcode(async_registry);
    register_nfc(async_registry);
    register_bluetooth(async_registry);
    register_passkeys(async_registry);
    register_unsupported_web_gaps(async_registry);
}

fn register_notifications(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_NOTIFICATION_SETTINGS, move |(), _| async {
        Ok(notification_settings_from_permission(
            &fissionNotificationPermission(),
        ))
    });

    async_registry.register_operation_capability(
        REQUEST_NOTIFICATION_PERMISSION,
        move |_request: NotificationPermissionRequest, _| async {
            let value = await_promise(fissionRequestNotificationPermission())
                .await
                .map_err(notification_error)?;
            Ok(notification_settings_from_permission(
                &value.as_string().unwrap_or_default(),
            ))
        },
    );

    async_registry.register_with_response(
        SHOW_NOTIFICATION,
        move |request, responses| async move {
            if !matches!(request.schedule, NotificationSchedule::Immediate) {
                return Err(NotificationError::unsupported("schedule"));
            }
            deliver_notification(request, scope, responses).await
        },
    );
    async_registry.register_with_response(SCHEDULE_NOTIFICATION, move |request, responses| {
        deliver_notification(request, scope, responses)
    });

    async_registry.register_operation_capability(
        CANCEL_NOTIFICATION,
        move |request, _| async move {
            await_promise(fissionCancelNotification(&request.id.0, &scope.signal()))
                .await
                .map_err(notification_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(
        CANCEL_ALL_NOTIFICATIONS,
        move |(), _| async move {
            await_promise(fissionCancelAllNotifications(&scope.signal()))
                .await
                .map_err(notification_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(SET_BADGE_COUNT, move |request, _| async move {
        let count = request
            .count
            .map(|count| JsValue::from_f64(count as f64))
            .unwrap_or(JsValue::NULL);
        await_promise(fissionSetAppBadge(count))
            .await
            .map_err(notification_error)?;
        Ok(())
    });
    async_registry.register_operation_capability(
        REGISTER_PUSH_NOTIFICATIONS,
        move |_request: PushRegistrationRequest, _| async {
            Err::<PushRegistration, _>(NotificationError::unsupported("register_push"))
        },
    );
    async_registry
        .register_operation_capability(UNREGISTER_PUSH_NOTIFICATIONS, move |(), _| async {
            Err::<(), _>(NotificationError::unsupported("unregister_push"))
        });
}

async fn deliver_notification(
    request: fission_core::NotificationRequest,
    scope: super::BrowserAbortScope,
    responses: crate::async_host::BrowserActionSink,
) -> Result<NotificationReceipt, NotificationError> {
    let delay = notification_delay_ms(&request.schedule);
    let silent = matches!(request.sound, fission_core::NotificationSound::Silent);
    let signal = scope.signal();
    let result = if delay == 0 {
        fissionShowNotification(
            &request.id.0,
            &request.title,
            &request.body,
            silent,
            &signal,
        )
    } else {
        fissionScheduleNotification(
            &request.id.0,
            &request.title,
            &request.body,
            silent,
            delay as f64,
            &signal,
        )
    };
    let receipt = await_promise(result).await.map_err(notification_error)?;
    let clicked = prop(&receipt, "clicked")
        .and_then(|value| value.dyn_into::<Promise>().ok())
        .ok_or_else(|| NotificationError::new("invalid_result", "missing notification response"))?;
    let response = fission_core::NotificationResponse {
        notification_id: request.id.clone(),
        deep_link: request.deep_link,
        ..Default::default()
    };
    // Report delivery now. A click is a separate host action, not a second
    // completion of the original request. Closing the host resolves false.
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(value) = JsFuture::from(clicked).await {
            if value.as_bool() == Some(true) && !signal.aborted() {
                responses.send(fission_core::NotificationResponseReceived { response });
            }
        }
    });
    Ok(NotificationReceipt {
        id: request.id,
        scheduled: delay != 0,
        delivered: delay == 0,
    })
}

fn notification_delay_ms(schedule: &NotificationSchedule) -> u64 {
    match schedule {
        NotificationSchedule::Immediate => 0,
        NotificationSchedule::AfterMillis(ms) => *ms,
        NotificationSchedule::AtUnixMillis(ms) => {
            let now_ms = js_sys::Date::now().max(0.0) as u64;
            ms.saturating_sub(now_ms)
        }
    }
}

#[cfg(test)]
mod clipboard_content_tests {
    use super::clipboard::supported_clipboard_content_type;

    #[test]
    fn clipboard_content_type_accepts_plain_and_html_mime_types() {
        assert_eq!(
            supported_clipboard_content_type("text/plain; charset=utf-8"),
            Some("text/plain")
        );
        assert_eq!(
            supported_clipboard_content_type("TEXT/HTML"),
            Some("text/html")
        );
    }

    #[test]
    fn clipboard_content_type_rejects_unimplemented_mime_types() {
        assert_eq!(supported_clipboard_content_type("image/png"), None);
    }
}

fn register_geolocation(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_GEOLOCATION_PERMISSION, move |(), _| async {
        let value = await_promise(fissionGeolocationPermission())
            .await
            .map_err(geolocation_error)?;
        Ok(geolocation_permission(
            &value.as_string().unwrap_or_default(),
        ))
    });
    async_registry.register_operation_capability(
        REQUEST_GEOLOCATION_PERMISSION,
        move |request: GeolocationPermissionRequest, _| async move {
            let value = await_promise(fissionRequestPositionPermission(
                request.precise,
                request.background,
                &scope.signal(),
            ))
            .await
            .map_err(geolocation_error)?;
            Ok(geolocation_permission(
                &value.as_string().unwrap_or_default(),
            ))
        },
    );
    async_registry.register_operation_capability(
        GET_CURRENT_POSITION,
        move |request, _| async move {
            let value = await_promise(fissionCurrentPosition(
                request.high_accuracy,
                request.timeout_ms.map(|value| value as f64).unwrap_or(-1.0),
                request
                    .maximum_age_ms
                    .map(|value| value as f64)
                    .unwrap_or(-1.0),
                &scope.signal(),
            ))
            .await
            .map_err(geolocation_error)?;
            Ok(GeolocationPosition {
                latitude: f64_prop(&value, "latitude").unwrap_or_default(),
                longitude: f64_prop(&value, "longitude").unwrap_or_default(),
                altitude_meters: f64_prop(&value, "altitude"),
                accuracy_meters: f64_prop(&value, "accuracy").unwrap_or_default(),
                altitude_accuracy_meters: f64_prop(&value, "altitudeAccuracy"),
                heading_degrees: f64_prop(&value, "heading"),
                speed_mps: f64_prop(&value, "speed"),
                timestamp_unix_ms: f64_prop(&value, "timestamp").unwrap_or_default() as u64,
            })
        },
    );
}

fn register_haptics(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(HAPTIC_SELECTION, move |(), _| async {
        vibrate(vec![10]).await
    });
    async_registry.register_operation_capability(HAPTIC_IMPACT, move |request, _| async move {
        let duration = match request.style {
            HapticImpactStyle::Light | HapticImpactStyle::Soft => 15,
            HapticImpactStyle::Medium => 30,
            HapticImpactStyle::Heavy | HapticImpactStyle::Rigid => 50,
        };
        vibrate(vec![duration]).await
    });
    async_registry.register_operation_capability(
        HAPTIC_NOTIFICATION,
        move |request, _| async move {
            let pattern = match request.kind {
                fission_core::HapticNotificationKind::Success => vec![20, 40, 20],
                fission_core::HapticNotificationKind::Warning => vec![35, 50, 35],
                fission_core::HapticNotificationKind::Error => vec![50, 40, 50, 40, 50],
            };
            vibrate(pattern).await
        },
    );
    async_registry.register_operation_capability(HAPTIC_PATTERN, move |request, _| async move {
        vibrate(haptic_pattern(request.steps)).await
    });
}

fn register_camera(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_CAMERA_AVAILABILITY, move |(), _| async {
        let value = await_promise(fissionMediaAvailability("videoinput"))
            .await
            .map_err(camera_error)?;
        Ok(CameraAvailability {
            permission: camera_permission(&string_prop(&value, "permission").unwrap_or_default()),
            devices: media_devices(&value)
                .into_iter()
                .map(|device| CameraDevice {
                    id: string_prop(&device, "id").unwrap_or_default(),
                    label: string_prop(&device, "label"),
                    facing: match string_prop(&device, "facing").as_deref() {
                        Some("front") => CameraFacing::Front,
                        Some("back") => CameraFacing::Back,
                        _ => CameraFacing::Unspecified,
                    },
                    has_flashlight: false,
                })
                .collect(),
        })
    });

    async_registry.register_operation_capability(
        REQUEST_CAMERA_PERMISSION,
        move |_request: CameraPermissionRequest, _| async move {
            let value = await_promise(fissionRequestMedia("videoinput", &scope.signal()))
                .await
                .map_err(camera_error)?;
            Ok(camera_permission(&value.as_string().unwrap_or_default()))
        },
    );

    async_registry.register_operation_capability(CAPTURE_PHOTO, move |request, ctx| async move {
        let (width, height) = request
            .resolution
            .map(|resolution| (resolution.width, resolution.height))
            .unwrap_or((0, 0));
        let value = await_promise(fissionCapturePhoto(
            camera_facing_str(request.facing),
            width,
            height,
            camera_mime_type(request.format),
            request.quality.unwrap_or(92),
            &scope.signal(),
        ))
        .await
        .map_err(camera_error)?;
        let bytes = bytes_prop(&value, "bytes");
        if bytes.is_empty() {
            return Err(CameraError::new(
                "capture_failed",
                "web camera capture returned no bytes",
            ));
        }
        let byte_len = bytes.len() as u64;
        let stream = ctx.register_data_stream(single_chunk_data_stream(bytes));
        Ok(CameraCapture {
            stream,
            byte_len: Some(byte_len),
            content_type: string_prop(&value, "contentType").unwrap_or_else(|| "image/png".into()),
            width: f64_prop(&value, "width").unwrap_or_default() as u32,
            height: f64_prop(&value, "height").unwrap_or_default() as u32,
            camera_id: string_prop(&value, "deviceId"),
        })
    });

    let torch = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(
        SET_CAMERA_FLASHLIGHT,
        move |request: CameraFlashlightRequest, _| async move {
            torch.cancel();
            await_promise(fissionSetCameraTorch(request.enabled, &torch.signal()))
                .await
                .map_err(camera_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(CANCEL_CAMERA_CAPTURE, move |(), _| async move {
        scope.cancel();
        Ok(())
    });
}

fn register_microphone(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_MICROPHONE_AVAILABILITY, move |(), _| async {
        let value = await_promise(fissionMediaAvailability("audioinput"))
            .await
            .map_err(microphone_error)?;
        Ok(MicrophoneAvailability {
            permission: microphone_permission(
                &string_prop(&value, "permission").unwrap_or_default(),
            ),
            devices: media_devices(&value)
                .into_iter()
                .enumerate()
                .map(|(index, device)| MicrophoneDevice {
                    id: string_prop(&device, "id").unwrap_or_default(),
                    label: string_prop(&device, "label"),
                    is_default: index == 0,
                })
                .collect(),
        })
    });

    async_registry.register_operation_capability(
        REQUEST_MICROPHONE_PERMISSION,
        move |_request: MicrophonePermissionRequest, _| async move {
            let value = await_promise(fissionRequestMedia("audioinput", &scope.signal()))
                .await
                .map_err(microphone_error)?;
            Ok(microphone_permission(
                &value.as_string().unwrap_or_default(),
            ))
        },
    );

    async_registry.register_operation_capability(
        CAPTURE_MICROPHONE_AUDIO,
        move |request, ctx| async move {
            let duration = request.duration_ms.min(u32::MAX as u64) as u32;
            let value = await_promise(fissionCaptureAudio(duration, &scope.signal()))
                .await
                .map_err(microphone_error)?;
            let bytes = bytes_prop(&value, "bytes");
            let byte_len = bytes.len() as u64;
            let stream = ctx.register_data_stream(single_chunk_data_stream(bytes));
            Ok(MicrophoneCapture {
                stream,
                byte_len: Some(byte_len),
                content_type: string_prop(&value, "contentType")
                    .unwrap_or_else(|| "audio/webm".into()),
                sample_rate_hz: request.sample_rate_hz.unwrap_or(48_000),
                channels: request.channels.unwrap_or(1),
                duration_ms: f64_prop(&value, "durationMs").unwrap_or(duration as f64) as u64,
                device_id: request.device_id,
            })
        },
    );

    async_registry.register_operation_capability(
        CANCEL_MICROPHONE_CAPTURE,
        move |(), _| async move {
            scope.cancel();
            Ok(())
        },
    );
}

fn register_barcode(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(SCAN_BARCODE, move |request, _| async move {
        let value = await_promise(fissionBarcodeScan(
            &barcode_format_array(&request.formats),
            request.timeout_ms.map(|value| value as f64).unwrap_or(-1.0),
            request.allow_multiple,
            &scope.signal(),
        ))
        .await
        .map_err(barcode_error)?;
        Ok(BarcodeScanResults {
            items: barcode_results(&value),
        })
    });

    async_registry.register_operation_capability(
        DECODE_BARCODE_IMAGE,
        move |request, ctx| async move {
            let stream = ctx.open_data_stream(request.stream).map_err(|error| {
                BarcodeScannerError::new("stream_open_failed", error.to_string())
            })?;
            let image = collect_data_stream(stream).await.map_err(|error| {
                BarcodeScannerError::new("stream_read_failed", error.to_string())
            })?;
            let bytes = Uint8Array::from(image.as_ref());
            let value = await_promise(fissionBarcodeDecode(
                &bytes,
                request.content_type.as_deref().unwrap_or("image/png"),
                &barcode_format_array(&request.formats),
            ))
            .await
            .map_err(barcode_error)?;
            Ok(BarcodeScanResults {
                items: barcode_results(&value),
            })
        },
    );

    async_registry.register_operation_capability(CANCEL_BARCODE_SCAN, move |(), _| async move {
        scope.cancel();
        Ok(())
    });
}

fn register_nfc(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_NFC_AVAILABILITY, move |(), _| async {
        let value = fissionNfcAvailability();
        Ok(NfcAvailability {
            supported: bool_prop(&value, "supported").unwrap_or(false),
            enabled: bool_prop(&value, "enabled").unwrap_or(false),
            read: bool_prop(&value, "read").unwrap_or(false),
            write: bool_prop(&value, "write").unwrap_or(false),
            card_emulation: bool_prop(&value, "cardEmulation").unwrap_or(false),
        })
    });

    async_registry.register_operation_capability(SCAN_NFC_TAG, move |request, _| async move {
        let value = await_promise(fissionNfcScan(
            request.timeout_ms.map(|value| value as f64).unwrap_or(-1.0),
            &scope.signal(),
        ))
        .await
        .map_err(nfc_error)?;
        Ok(NfcTag {
            id: string_prop(&value, "serialNumber").map(|serial| serial.into_bytes()),
            technologies: vec![NfcTechnology::Ndef],
            records: nfc_records(&value),
            raw_payload: None,
        })
    });

    async_registry.register_operation_capability(WRITE_NFC_TAG, move |request, _| async move {
        let records_json = serde_json::to_string(&request.records)
            .map_err(|error| NfcError::new("serialize_error", error.to_string()))?;
        let value = await_promise(fissionNfcWrite(&records_json, &scope.signal()))
            .await
            .map_err(nfc_error)?;
        Ok(NfcSessionReceipt {
            session_id: string_prop(&value, "sessionId"),
            completed: bool_prop(&value, "completed").unwrap_or(false),
        })
    });

    async_registry.register_operation_capability(
        EMULATE_NFC_TAG,
        move |_request: NfcEmulationRequest, _| async {
            Err::<NfcSessionReceipt, _>(NfcError::unsupported("emulate_tag"))
        },
    );
    async_registry.register_operation_capability(CANCEL_NFC_SESSION, move |(), _| async move {
        scope.cancel();
        Ok(())
    });
}

fn register_bluetooth(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_BLUETOOTH_AVAILABILITY, move |(), _| async {
        let value = await_promise(fissionBluetoothAvailability())
            .await
            .map_err(bluetooth_error)?;
        let supported = bool_prop(&value, "supported").unwrap_or(false);
        Ok(BluetoothAvailability {
            permission: if supported {
                BluetoothPermission::Unknown
            } else {
                BluetoothPermission::Denied
            },
            enabled: bool_prop(&value, "enabled").unwrap_or(false),
            supports_classic: false,
            supports_low_energy: supported,
        })
    });

    async_registry.register_operation_capability(
        REQUEST_BLUETOOTH_PERMISSION,
        move |_request: BluetoothPermissionRequest, _| async {
            let value = await_promise(fissionBluetoothAvailability())
                .await
                .map_err(bluetooth_error)?;
            if bool_prop(&value, "supported").unwrap_or(false) {
                Ok(BluetoothPermission::Unknown)
            } else {
                Err(BluetoothError::unsupported("request_permission"))
            }
        },
    );

    async_registry.register_operation_capability(
        SCAN_BLUETOOTH_DEVICES,
        move |request, _| async move {
            let value = await_promise(fissionBluetoothScan(
                &string_array(&request.service_uuids),
                &scope.signal(),
            ))
            .await
            .map_err(bluetooth_error)?;
            Ok(BluetoothScanResult {
                devices: bluetooth_devices(&value),
            })
        },
    );

    async_registry.register_operation_capability(
        CONNECT_BLUETOOTH_DEVICE,
        move |request, _| async move {
            let value = await_promise(fissionBluetoothConnect(
                &request.device_id,
                &string_array(&request.service_uuids),
                &scope.signal(),
            ))
            .await
            .map_err(bluetooth_error)?;
            Ok(BluetoothConnection {
                connection_id: string_prop(&value, "connectionId").unwrap_or_default(),
                device: prop(&value, "device")
                    .map(|device| bluetooth_device(&device))
                    .unwrap_or_default(),
            })
        },
    );

    async_registry.register_operation_capability(
        DISCONNECT_BLUETOOTH_DEVICE,
        move |request, _| async move {
            await_promise(fissionBluetoothDisconnect(
                &request.connection_id,
                &scope.signal(),
            ))
            .await
            .map_err(bluetooth_error)?;
            Ok(())
        },
    );

    async_registry.register_operation_capability(
        READ_BLUETOOTH_CHARACTERISTIC,
        move |request, _| async move {
            let value = await_promise(fissionBluetoothRead(
                &request.connection_id,
                &request.service_uuid,
                &request.characteristic_uuid,
                &scope.signal(),
            ))
            .await
            .map_err(bluetooth_error)?;
            Ok(BluetoothReadResult {
                value: Uint8Array::new(&value).to_vec(),
            })
        },
    );

    async_registry.register_operation_capability(
        WRITE_BLUETOOTH_CHARACTERISTIC,
        move |request, _| async move {
            let value = Uint8Array::from(request.value.as_slice());
            await_promise(fissionBluetoothWrite(
                &request.connection_id,
                &request.service_uuid,
                &request.characteristic_uuid,
                &value,
                request.with_response,
                &scope.signal(),
            ))
            .await
            .map_err(bluetooth_error)?;
            Ok(())
        },
    );

    async_registry.register_operation_capability(
        START_BLUETOOTH_ADVERTISING,
        move |_request: BluetoothAdvertiseRequest, _| async {
            Err::<BluetoothAdvertiseReceipt, _>(BluetoothError::unsupported("start_advertising"))
        },
    );
    async_registry.register_operation_capability(
        STOP_BLUETOOTH_ADVERTISING,
        move |_request: BluetoothStopAdvertiseRequest, _| async {
            Err::<(), _>(BluetoothError::unsupported("stop_advertising"))
        },
    );
}

fn register_passkeys(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(GET_PASSKEY_AVAILABILITY, move |(), _| async {
        let value = await_promise(fissionPasskeyAvailability())
            .await
            .map_err(passkey_error)?;
        Ok(PasskeyAvailability {
            supported: bool_prop(&value, "supported").unwrap_or(false),
            secure_context: bool_prop(&value, "secureContext").unwrap_or(false),
            platform_authenticator_available: bool_prop(&value, "platform").unwrap_or(false),
            conditional_ui_available: bool_prop(&value, "conditional").unwrap_or(false),
            cross_platform_authenticator_available: bool_prop(&value, "crossPlatform")
                .unwrap_or(false),
            reason: string_prop(&value, "reason"),
        })
    });

    async_registry.register_operation_capability(REGISTER_PASSKEY, move |request, _| async move {
        let request_json = serde_json::to_string(&request)
            .map_err(|error| PasskeyError::new("serialize_error", error.to_string()))?;
        let value = await_promise(fissionPasskeyRegister(&request_json, &scope.signal()))
            .await
            .map_err(passkey_error)?;
        Ok(PasskeyRegistrationResult {
            credential_id: bytes_prop(&value, "credentialId"),
            raw_id: bytes_prop(&value, "rawId"),
            client_data_json: bytes_prop(&value, "clientDataJSON"),
            attestation_object: bytes_prop(&value, "attestationObject"),
            authenticator_attachment: string_prop(&value, "authenticatorAttachment").and_then(
                |value| match value.as_str() {
                    "platform" => Some(PasskeyAuthenticatorAttachment::Platform),
                    "cross-platform" => Some(PasskeyAuthenticatorAttachment::CrossPlatform),
                    _ => None,
                },
            ),
            transports: string_vec_prop(&value, "transports")
                .into_iter()
                .map(passkey_transport)
                .collect(),
        })
    });

    async_registry.register_operation_capability(
        AUTHENTICATE_PASSKEY,
        move |request, _| async move {
            let request_json = serde_json::to_string(&request)
                .map_err(|error| PasskeyError::new("serialize_error", error.to_string()))?;
            let value = await_promise(fissionPasskeyAuthenticate(&request_json, &scope.signal()))
                .await
                .map_err(passkey_error)?;
            let user_handle = prop(&value, "userHandle").and_then(|value| {
                if value.is_null() || value.is_undefined() {
                    None
                } else {
                    Some(Uint8Array::new(&value).to_vec())
                }
            });
            Ok(PasskeyAuthenticationResult {
                credential_id: bytes_prop(&value, "credentialId"),
                raw_id: bytes_prop(&value, "rawId"),
                user_handle,
                client_data_json: bytes_prop(&value, "clientDataJSON"),
                authenticator_data: bytes_prop(&value, "authenticatorData"),
                signature: bytes_prop(&value, "signature"),
            })
        },
    );

    async_registry.register_operation_capability(
        CANCEL_PASSKEY_OPERATION,
        move |(), _| async move {
            scope.cancel();
            Ok(())
        },
    );
}

fn register_unsupported_web_gaps(async_registry: &mut AsyncRegistry) {
    // Shared reducers should see the typed non-desktop result in an island
    // as well as a canvas app, rather than a missing-handler callback.
    async_registry.register_operation_capability(fission_core::WINDOW_CONTROL, |_, _| async {
        Err(fission_core::WindowControlError::Unsupported)
    });
    async_registry.register_operation_capability(GET_BIOMETRIC_AVAILABILITY, move |(), _| async {
        Ok(BiometricAvailability {
            reason: Some("Standalone biometric authentication is not exposed by the web platform; use passkeys for biometric-backed sign-in.".into()),
            ..Default::default()
        })
    });
    async_registry.register_operation_capability(
        AUTHENTICATE_BIOMETRIC,
        move |_request, _| async {
            Err::<fission_core::BiometricAuthenticateResult, _>(BiometricError::unsupported(
                "authenticate",
            ))
        },
    );
    async_registry
        .register_operation_capability(CANCEL_BIOMETRIC_AUTHENTICATION, move |(), _| async {
            Err::<(), _>(BiometricError::unsupported("cancel_authentication"))
        });
    async_registry.register_operation_capability(GET_WIFI_AVAILABILITY, move |(), _| async {
        Ok(WifiAvailability {
            permission: WifiPermission::Denied,
            enabled: false,
            connected_network: None,
        })
    });
    async_registry.register_operation_capability(
        REQUEST_WIFI_PERMISSION,
        move |_request, _| async {
            Err::<WifiPermission, _>(WifiError::unsupported("request_permission"))
        },
    );
    async_registry.register_operation_capability(SCAN_WIFI_NETWORKS, move |_request, _| async {
        Err::<fission_core::WifiScanResult, _>(WifiError::unsupported("scan_networks"))
    });
    async_registry.register_operation_capability(CONNECT_WIFI_NETWORK, move |_request, _| async {
        Err::<fission_core::WifiConnection, _>(WifiError::unsupported("connect_network"))
    });
    async_registry
        .register_operation_capability(DISCONNECT_WIFI_NETWORK, move |_request, _| async {
            Err::<(), _>(WifiError::unsupported("disconnect_network"))
        });
    async_registry.register_operation_capability(GET_VOLUME_LEVEL, move |stream, _| async move {
        Err::<VolumeLevel, _>(VolumeError::unsupported(format!("get_level({stream:?})")))
    });
    async_registry.register_operation_capability(SET_VOLUME_LEVEL, move |_request, _| async {
        Err::<VolumeLevel, _>(VolumeError::unsupported("set_level"))
    });
    async_registry.register_operation_capability(ADJUST_VOLUME_LEVEL, move |_request, _| async {
        Err::<VolumeLevel, _>(VolumeError::unsupported("adjust_level"))
    });
}

async fn vibrate(pattern: Vec<u32>) -> Result<(), HapticError> {
    let array = Array::new();
    for value in pattern {
        array.push(&JsValue::from_f64(value as f64));
    }
    await_promise(fissionVibrate(array.into()))
        .await
        .map_err(haptic_error)?;
    Ok(())
}

fn haptic_pattern(steps: Vec<HapticPatternStep>) -> Vec<u32> {
    let mut out = Vec::new();
    for (index, step) in steps.into_iter().enumerate() {
        if index > 0 {
            out.push(20);
        }
        out.push(step.duration_ms.min(u32::MAX as u64) as u32);
    }
    out
}

async fn await_promise(result: Result<Promise, JsValue>) -> Result<JsValue, JsValue> {
    let promise = result?;
    JsFuture::from(promise).await
}

fn prop(value: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(value, &JsValue::from_str(name))
        .ok()
        .filter(|value| !value.is_undefined())
}

fn string_prop(value: &JsValue, name: &str) -> Option<String> {
    prop(value, name).and_then(|value| value.as_string())
}

fn string_vec_prop(value: &JsValue, name: &str) -> Vec<String> {
    prop(value, name)
        .and_then(|value| value.dyn_into::<Array>().ok())
        .map(|array| array.iter().filter_map(|value| value.as_string()).collect())
        .unwrap_or_default()
}

fn bool_prop(value: &JsValue, name: &str) -> Option<bool> {
    prop(value, name).and_then(|value| value.as_bool())
}

fn f64_prop(value: &JsValue, name: &str) -> Option<f64> {
    prop(value, name).and_then(|value| value.as_f64())
}

fn bytes_prop(value: &JsValue, name: &str) -> Vec<u8> {
    prop(value, name)
        .map(|value| Uint8Array::new(&value).to_vec())
        .unwrap_or_default()
}

fn media_devices(value: &JsValue) -> Vec<JsValue> {
    prop(value, "devices")
        .and_then(|devices| devices.dyn_into::<Array>().ok())
        .map(|array| array.iter().collect())
        .unwrap_or_default()
}

fn string_array(values: &[String]) -> Array {
    let array = Array::new();
    for value in values {
        array.push(&JsValue::from_str(value));
    }
    array
}

fn js_error(value: JsValue) -> (String, String) {
    let code = string_prop(&value, "name")
        .unwrap_or_else(|| "host_error".into())
        .to_ascii_lowercase();
    let message = string_prop(&value, "message")
        .or_else(|| value.as_string())
        .unwrap_or_else(|| format!("{value:?}"));
    (code, message)
}

fn notification_error(value: JsValue) -> NotificationError {
    let (code, message) = js_error(value);
    NotificationError::new(code, message)
}

fn geolocation_error(value: JsValue) -> GeolocationError {
    let (code, message) = js_error(value);
    GeolocationError::new(code, message)
}

fn haptic_error(value: JsValue) -> HapticError {
    let (code, message) = js_error(value);
    HapticError::new(code, message)
}

fn camera_error(value: JsValue) -> CameraError {
    let (code, message) = js_error(value);
    CameraError::new(code, message)
}

fn microphone_error(value: JsValue) -> MicrophoneError {
    let (code, message) = js_error(value);
    MicrophoneError::new(code, message)
}

fn barcode_error(value: JsValue) -> BarcodeScannerError {
    let (code, message) = js_error(value);
    BarcodeScannerError::new(code, message)
}

fn nfc_error(value: JsValue) -> NfcError {
    let (code, message) = js_error(value);
    NfcError::new(code, message)
}

fn bluetooth_error(value: JsValue) -> BluetoothError {
    let (code, message) = js_error(value);
    BluetoothError::new(code, message)
}

fn passkey_error(value: JsValue) -> PasskeyError {
    let (code, message) = js_error(value);
    PasskeyError::new(code, message)
}

fn notification_settings_from_permission(value: &str) -> NotificationSettings {
    let permission = match value {
        "granted" => NotificationPermission::Granted,
        "denied" => NotificationPermission::Denied,
        "unsupported" => NotificationPermission::Unsupported,
        _ => NotificationPermission::NotDetermined,
    };
    let enabled = matches!(permission, NotificationPermission::Granted);
    NotificationSettings {
        permission,
        alerts: enabled,
        badge: enabled,
        sound: enabled,
        scheduling: enabled,
        push: false,
    }
}

fn geolocation_permission(value: &str) -> GeolocationPermission {
    match value {
        "granted" => GeolocationPermission::Granted,
        "denied" => GeolocationPermission::Denied,
        "prompt" => GeolocationPermission::Prompt,
        "unsupported" => GeolocationPermission::Unsupported,
        _ => GeolocationPermission::Unknown,
    }
}

fn camera_permission(value: &str) -> CameraPermission {
    match value {
        "granted" => CameraPermission::Granted,
        "denied" => CameraPermission::Denied,
        _ => CameraPermission::Unknown,
    }
}

fn microphone_permission(value: &str) -> MicrophonePermission {
    match value {
        "granted" => MicrophonePermission::Granted,
        "denied" => MicrophonePermission::Denied,
        _ => MicrophonePermission::Unknown,
    }
}

fn camera_facing_str(facing: CameraFacing) -> &'static str {
    match facing {
        CameraFacing::Front => "front",
        CameraFacing::Back => "back",
        _ => "unspecified",
    }
}

fn camera_mime_type(format: CameraImageFormat) -> &'static str {
    match format {
        CameraImageFormat::Jpeg => "image/jpeg",
        CameraImageFormat::Png => "image/png",
        CameraImageFormat::Heif => "image/heif",
        CameraImageFormat::Raw => "image/png",
    }
}

fn barcode_format_array(formats: &[BarcodeFormat]) -> Array {
    let array = Array::new();
    for format in formats {
        let name = match format {
            BarcodeFormat::QrCode => "QrCode",
            BarcodeFormat::Aztec => "Aztec",
            BarcodeFormat::DataMatrix => "DataMatrix",
            BarcodeFormat::Ean13 => "Ean13",
            BarcodeFormat::Ean8 => "Ean8",
            BarcodeFormat::Code128 => "Code128",
            BarcodeFormat::Code39 => "Code39",
            BarcodeFormat::Code93 => "Code93",
            BarcodeFormat::Codabar => "Codabar",
            BarcodeFormat::Itf => "Itf",
            BarcodeFormat::Pdf417 => "Pdf417",
            BarcodeFormat::UpcA => "UpcA",
            BarcodeFormat::UpcE => "UpcE",
            BarcodeFormat::MaxiCode => "MaxiCode",
            BarcodeFormat::Rss14 => "Rss14",
            BarcodeFormat::RssExpanded => "RssExpanded",
            BarcodeFormat::Other(value) => value,
        };
        array.push(&JsValue::from_str(name));
    }
    array
}

fn barcode_results(value: &JsValue) -> Vec<BarcodeScanResult> {
    value
        .dyn_ref::<Array>()
        .map(|array| {
            array
                .iter()
                .map(|item| BarcodeScanResult {
                    value: string_prop(&item, "value").unwrap_or_default(),
                    format: barcode_format(&string_prop(&item, "format").unwrap_or_default()),
                    raw_bytes: bytes_prop(&item, "rawBytes"),
                    bounds: prop(&item, "bounds")
                        .and_then(|value| value.dyn_into::<Array>().ok())
                        .map(|array| {
                            array
                                .iter()
                                .map(|point| BarcodePoint {
                                    x: f64_prop(&point, "x").unwrap_or_default() as i32,
                                    y: f64_prop(&point, "y").unwrap_or_default() as i32,
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    symbology_identifier: string_prop(&item, "symbologyIdentifier"),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn barcode_format(value: &str) -> BarcodeFormat {
    match value {
        "QrCode" => BarcodeFormat::QrCode,
        "Aztec" => BarcodeFormat::Aztec,
        "DataMatrix" => BarcodeFormat::DataMatrix,
        "Ean13" => BarcodeFormat::Ean13,
        "Ean8" => BarcodeFormat::Ean8,
        "Code128" => BarcodeFormat::Code128,
        "Code39" => BarcodeFormat::Code39,
        "Code93" => BarcodeFormat::Code93,
        "Codabar" => BarcodeFormat::Codabar,
        "Itf" => BarcodeFormat::Itf,
        "Pdf417" => BarcodeFormat::Pdf417,
        "UpcA" => BarcodeFormat::UpcA,
        "UpcE" => BarcodeFormat::UpcE,
        "MaxiCode" => BarcodeFormat::MaxiCode,
        "Rss14" => BarcodeFormat::Rss14,
        "RssExpanded" => BarcodeFormat::RssExpanded,
        other => BarcodeFormat::Other(other.into()),
    }
}

fn nfc_records(value: &JsValue) -> Vec<NfcRecord> {
    prop(value, "records")
        .and_then(|records| records.dyn_into::<Array>().ok())
        .map(|array| {
            array
                .iter()
                .map(|record| NfcRecord {
                    type_name_format: match string_prop(&record, "recordType").as_deref() {
                        Some("text") | Some("url") => NfcRecordTypeNameFormat::WellKnown,
                        Some("mime") => NfcRecordTypeNameFormat::MimeMedia,
                        _ => NfcRecordTypeNameFormat::Unknown,
                    },
                    type_name: string_prop(&record, "mediaType")
                        .unwrap_or_default()
                        .into_bytes(),
                    id: bytes_prop(&record, "id"),
                    payload: bytes_prop(&record, "data"),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn bluetooth_devices(value: &JsValue) -> Vec<BluetoothDevice> {
    value
        .dyn_ref::<Array>()
        .map(|array| array.iter().map(|value| bluetooth_device(&value)).collect())
        .unwrap_or_default()
}

fn bluetooth_device(value: &JsValue) -> BluetoothDevice {
    BluetoothDevice {
        id: string_prop(value, "id").unwrap_or_default(),
        name: string_prop(value, "name"),
        address: string_prop(value, "address"),
        rssi: f64_prop(value, "rssi").map(|value| value as i16),
        paired: bool_prop(value, "paired").unwrap_or(false),
        modes: vec![BluetoothMode::LowEnergy],
    }
}

fn passkey_transport(value: String) -> PasskeyTransport {
    match value.as_str() {
        "usb" => PasskeyTransport::Usb,
        "nfc" => PasskeyTransport::Nfc,
        "ble" => PasskeyTransport::Ble,
        "internal" => PasskeyTransport::Internal,
        "hybrid" => PasskeyTransport::Hybrid,
        _ => PasskeyTransport::Unknown,
    }
}
