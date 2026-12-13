pub mod api;
pub mod components;
pub mod data;
pub mod model;

pub use api::{collect_stream_bytes, fetch_weather, STREAM_BYTES_JOB, WEATHER_JOB};
pub use components::app::FieldInspectorApp;
use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

pub fn translation_bundles() -> Vec<TranslationBundle> {
    [
        ("en-US", include_str!("../i18n/en-US.json")),
        ("es-ES", include_str!("../i18n/es-ES.json")),
    ]
    .into_iter()
    .map(|(locale, json)| TranslationBundle {
        locale: Locale::from(locale),
        messages: serde_json::from_str(json).expect("checked-in translations"),
    })
    .collect()
}

pub fn environment() -> Env {
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    let mut tokens = env.theme.tokens.clone();
    let colors = &mut tokens.colors;
    colors.primary = Color {
        r: 0,
        g: 100,
        b: 93,
        a: 255,
    };
    colors.primary_hover = Color {
        r: 0,
        g: 74,
        b: 69,
        a: 255,
    };
    colors.primary_subtle = Color {
        r: 231,
        g: 245,
        b: 242,
        a: 255,
    };
    // The small priority badges share these foregrounds with their tinted backgrounds.
    colors.warning = Color {
        r: 139,
        g: 73,
        b: 0,
        a: 255,
    };
    colors.error = Color {
        r: 163,
        g: 26,
        b: 49,
        a: 255,
    };
    colors.background = Color::WHITE;
    colors.surface = Color::WHITE;
    colors.border = Color {
        r: 211,
        g: 221,
        b: 222,
        a: 255,
    };
    colors.text_primary = Color {
        r: 12,
        g: 22,
        b: 28,
        a: 255,
    };
    colors.text_secondary = Color {
        r: 63,
        g: 78,
        b: 85,
        a: 255,
    };
    env.theme = Theme::from_tokens(tokens, DesignMode::Light);
    env
}
pub use model::FieldInspectorState;
use model::{
    on_capability_failed, on_capability_succeeded, on_deep_link_received,
    on_notification_response_received, CapabilityProviderMode,
};

#[cfg(target_os = "android")]
const ANDROID_TEST_CONTROL_PORT: u16 = 48761;

macro_rules! configure_field_inspector_app {
    ($app:expr) => {{
        let demo_hosts = cfg!(feature = "demo-hosts") && field_inspector_demo_hosts();
        let provider_mode = if demo_hosts {
            CapabilityProviderMode::DemoMemory
        } else {
            CapabilityProviderMode::Native
        };
        let env = environment();
        let app = $app
            .with_title(env.tr("inspection.title"))
            .with_env(env)
            .with_deep_link_scheme("field-inspector")
            .on_deep_link(reduce_with!(on_deep_link_received))
            .on_notification_response(reduce_with!(on_notification_response_received))
            .with_async(|asyncs| {
                asyncs.register_job(WEATHER_JOB, |request, _| async move {
                    fetch_weather(request).await
                });
                asyncs.register_job(STREAM_BYTES_JOB, |request, ctx| async move {
                    collect_stream_bytes(request, ctx).await
                });
            })
            .with_state_init(move |state: &mut FieldInspectorState| {
                state.provider_mode = provider_mode;
            });
        #[cfg(feature = "demo-hosts")]
        let app = if demo_hosts {
            app.with_notification_host(MemoryNotificationHost)
                .with_nfc_host(MemoryNfcHost::new(demo_nfc_tag()))
                .with_biometric_host(MemoryBiometricHost::default())
                .with_passkey_host(MemoryPasskeyHost::default())
                .with_bluetooth_host(demo_sensor_bridge())
                .with_barcode_scanner_host(MemoryBarcodeScannerHost::new(demo_barcode_results()))
                .with_camera_host(MemoryCameraHost::default())
                .with_clipboard_host(MemoryClipboardHost::default())
                .with_geolocation_host(MemoryGeolocationHost::new(demo_position()))
                .with_haptic_host(MemoryHapticHost::default())
                .with_microphone_host(MemoryMicrophoneHost::default())
                .with_wifi_host(MemoryWifiHost::default())
                .with_volume_host(MemoryVolumeHost::default())
        } else {
            app
        };
        app
    }};
}

fn field_inspector_demo_hosts() -> bool {
    std::env::var("FISSION_FIELD_INSPECTOR_DEMO_HOSTS")
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on" | "demo"
            )
        })
        .unwrap_or(false)
}

#[cfg(feature = "demo-hosts")]
fn demo_nfc_tag() -> NfcTag {
    NfcTag {
        id: Some(vec![0xF1, 0x04, 0x8A]),
        technologies: vec![NfcTechnology::Ndef],
        records: vec![NfcRecord::uri("fission://asset/CMP-7A-2219")],
        raw_payload: None,
    }
}

#[cfg(feature = "demo-hosts")]
fn demo_sensor_bridge() -> MemoryBluetoothHost {
    MemoryBluetoothHost::new(
        BluetoothAvailability {
            permission: BluetoothPermission::Granted,
            enabled: true,
            supports_low_energy: true,
            ..Default::default()
        },
        vec![BluetoothDevice {
            id: "cold-room-7a".into(),
            name: Some("CMP-7A-2219".into()),
            rssi: Some(-52),
            paired: true,
            modes: vec![BluetoothMode::LowEnergy],
            ..Default::default()
        }],
        BluetoothReadResult {
            value: b"CMP-7A-2219,3.8".to_vec(),
        },
    )
}

#[cfg(feature = "demo-hosts")]
fn demo_barcode_results() -> BarcodeScanResults {
    BarcodeScanResults {
        items: vec![BarcodeScanResult {
            value: "FIELD:CMP-7A-2219".into(),
            format: BarcodeFormat::QrCode,
            raw_bytes: b"FIELD:CMP-7A-2219".to_vec(),
            bounds: Vec::new(),
            symbology_identifier: None,
        }],
    }
}

#[cfg(feature = "demo-hosts")]
fn demo_position() -> GeolocationPosition {
    GeolocationPosition {
        latitude: 51.5074,
        longitude: -0.1278,
        altitude_meters: None,
        accuracy_meters: 8.0,
        altitude_accuracy_meters: None,
        heading_degrees: None,
        speed_mps: None,
        timestamp_unix_ms: 1_774_000_000_000,
    }
}

fn callback_reducers() -> fission::core::ActionRegistry<FieldInspectorState> {
    let mut registry = fission::core::ActionRegistry::new();
    registry.register(reduce_with!(on_capability_succeeded));
    registry.register(reduce_with!(on_capability_failed));
    registry
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn run_desktop() -> anyhow::Result<()> {
    let mut app = configure_field_inspector_app!(DesktopApp::<FieldInspectorState, _>::new(
        FieldInspectorApp
    ));
    app.absorb_registry(callback_reducers());
    app.run()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn mobile_app() -> MobileApp<FieldInspectorState, FieldInspectorApp> {
    let mut app =
        configure_field_inspector_app!(MobileApp::<FieldInspectorState, _>::new(FieldInspectorApp));
    app.absorb_registry(callback_reducers());
    #[cfg(target_os = "android")]
    let app = app.with_test_control_port(ANDROID_TEST_CONTROL_PORT);
    app
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn run_mobile() -> anyhow::Result<()> {
    mobile_app().run()
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app_handle: AndroidApp) {
    let _ = mobile_app().run_with_android_app(app_handle);
}

#[cfg(target_arch = "wasm32")]
pub fn web_app() -> WebApp<FieldInspectorState, FieldInspectorApp> {
    let mut app =
        configure_field_inspector_app!(WebApp::<FieldInspectorState, _>::new(FieldInspectorApp))
            .mount("#fission-web-mount");
    app.absorb_registry(callback_reducers());
    app
}

#[cfg(all(target_arch = "wasm32", feature = "standalone-entry"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    web_app()
        .run()
        .map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
