#![allow(unexpected_cfgs)]
#![cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, unused_imports, unused_variables)
)]

macro_rules! eprintln {
    () => {{
        #[cfg(target_arch = "wasm32")]
        crate::web_console::error("");
        #[cfg(not(target_arch = "wasm32"))]
        std::eprintln!();
    }};
    ($($arg:tt)*) => {{
        let message = format!($($arg)*);
        #[cfg(target_arch = "wasm32")]
        crate::web_console::error(&message);
        #[cfg(not(target_arch = "wasm32"))]
        std::eprintln!("{message}");
    }};
}

use anyhow::Result;
use fission_core::authoring::BuildCtx;
use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(any(target_arch = "wasm32", test))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[cfg(feature = "tray")]
use winit::event::StartCause;
#[cfg(target_os = "android")]
use winit::platform::android::{activity::AndroidApp, EventLoopBuilderExtAndroid};
#[cfg(target_os = "ios")]
use winit::platform::ios::WindowAttributesExtIOS;
#[cfg(target_os = "macos")]
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
#[cfg(target_os = "linux")]
use winit::platform::wayland::ActiveEventLoopExtWayland;
#[cfg(target_arch = "wasm32")]
use winit::platform::web::{
    EventLoopExtWebSys, WaitUntilStrategy, WindowAttributesExtWebSys, WindowExtWebSys,
};
#[cfg(target_os = "windows")]
use winit::platform::windows::WindowAttributesExtWindows;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{Event, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{
        ActiveEventLoop as EventLoopWindowTarget, ControlFlow, EventLoop, EventLoopProxy,
    },
    window::{CursorIcon, Theme as WindowTheme, Window, WindowAttributes, WindowId},
};

use fission_core::authoring::LoweringContext;
use fission_core::env::{VideoStatus, WindowInsets};
use fission_core::internal::downcast_render_object;
use fission_core::ui::VideoAudioOptions;
use fission_core::{
    Action, ActionEnvelope, ActionId, ActionRegistry, DeepLink, DeepLinkConfig, DeepLinkReceived,
    Env, ExternalDragEvent, GlobalState, InputEvent, KeyCode, KeyEvent as FissionKeyEvent,
    NotificationResponse, NotificationResponseReceived, OpenUrlRequest, PointerButton,
    PointerEvent, PointerId, PointerKind, PointerPhase, Runtime, ScrollAlignment, ScrollAxis,
    ScrollBehavior, ScrollDeltaMode, ScrollIntoViewRequest, ServiceBindings, View, Widget,
    WidgetIdExt, OPEN_URL,
};
use fission_core::{ActionInput, CapabilityInvocationPayload, Effect};
use fission_diagnostics::prelude as diag;
use fission_ir::semantics::{ActionTrigger, MouseCursor, Role, Semantics};
use fission_ir::{CoreIR, Op, WidgetId};
use fission_layout::{LayoutEngine, LayoutSize};
use fission_render::{LayoutPoint, LayoutRect};
#[cfg(feature = "scene3d")]
use fission_render_vello::gpu::ExternalTextureId;
use fission_render_vello::gpu::{ExternalTextureBindings, GpuSceneRenderer};
use fission_render_vello::parley::FontContext;
use fission_render_vello::VelloTextMeasurer;
use fission_shell::async_host::{
    AsyncMessage, AsyncRegistry, RunningServiceHandle, ServiceControlMessage,
};
use fission_shell::{NativeSurfaceHandler, NativeSurfaceHost, VideoEvent, VideoPlayer};
use fission_theme::fonts;
use fontique::{
    Blob, Collection, CollectionOptions, FontInfoOverride, FontStyle as FontiqueStyle, FontWeight,
    SourceCache,
};
use raw_window_handle::HasWindowHandle;
use read_fonts::types::Tag;

use fission_test_driver::{TestEvent, TestPointerKind, TestPointerPhase, TestScrollDeltaMode};

#[cfg(target_arch = "wasm32")]
static WEB_WAKE_EVENT_PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn send_wake_event(proxy: &EventLoopProxy<TestEvent>) {
    #[cfg(target_arch = "wasm32")]
    {
        if WEB_WAKE_EVENT_PENDING.swap(true, Ordering::AcqRel) {
            return;
        }

        // EventLoopProxy::send_event can synchronously re-enter Winit's Web
        // callback. If a reducer or effect sends another wake while that
        // callback is still applying state, nested event-loop passes can keep
        // the browser task from yielding to timers, RAF, or DevTools. Queue the
        // wake as a new browser task so the current callback can unwind first.
        let deferred_proxy = proxy.clone();
        let callback = Closure::once(move || {
            if deferred_proxy.send_event(TestEvent::Wake).is_err() {
                WEB_WAKE_EVENT_PENDING.store(false, Ordering::Release);
            }
        });
        if let Some(window) = web_sys::window() {
            if window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    callback.as_ref().unchecked_ref(),
                    0,
                )
                .is_ok()
            {
                callback.forget();
                return;
            }
        }
        drop(callback);
        // A missing Web timer should not lose an application wake. Keep the
        // immediate proxy path as a fallback for unusual shutdown states.
        if proxy.send_event(TestEvent::Wake).is_err() {
            WEB_WAKE_EVENT_PENDING.store(false, Ordering::Release);
        }
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    let _ = proxy.send_event(TestEvent::Wake);
}

#[cfg(any(target_arch = "wasm32", test))]
fn release_web_wake_gate_after_event_cycle(
    wake_dispatched_in_cycle: &mut bool,
    wake_event_pending: &AtomicBool,
) -> bool {
    if std::mem::take(wake_dispatched_in_cycle) {
        wake_event_pending.store(false, Ordering::Release);
        true
    } else {
        false
    }
}

// Vello / WGPU
#[cfg(not(target_arch = "wasm32"))]
use pollster::block_on;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
mod gpu_context;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod incoming_files;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "native_document_write.rs"]
mod native_document_write_tests;
mod semantic_records;
mod surface_blitter;
#[cfg(any(target_arch = "wasm32", test))]
mod web_gpu_queue;
#[cfg(target_arch = "wasm32")]
use web_gpu_queue::arm_webgpu_completion_timeout_diagnostic;
#[cfg(any(target_arch = "wasm32", test))]
use web_gpu_queue::{should_defer_webgpu_redraw, WebGpuQueueBackpressure};
#[cfg(target_arch = "wasm32")]
mod web_screenshot;
use gpu_context::{DeviceHandle, RenderContext, RenderSurface};
use semantic_records::*;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{closure::Closure, Clamped, JsCast, JsValue};
#[cfg(target_arch = "wasm32")]
use web_screenshot::gpu_screenshot_async;
#[cfg(target_arch = "wasm32")]
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

mod compositor;
use compositor::TextureLayerCompositor;
mod accessibility;
#[cfg(not(target_arch = "wasm32"))]
mod accessibility_adapter;
use accessibility::AccessibilityBridge;
mod pipeline;
mod platform_motion_preference;
mod platform_text_scale;
mod window_attributes;
mod window_controls;
pub use pipeline::{InvalidationSet, Pipeline};
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "ios")))]
use window_attributes::build_window;
#[cfg(test)]
use window_attributes::build_window_attributes;
#[cfg(not(target_os = "android"))]
use window_attributes::build_window_before_run;
use window_attributes::native_surface_host;
#[cfg(not(target_arch = "wasm32"))]
mod native_renderer_selection;
mod renderer_diagnostics;
#[cfg(not(target_arch = "wasm32"))]
use native_renderer_selection::should_auto_select_native_software;
#[cfg(feature = "scene3d")]
mod scene3d_renderer;
#[cfg(target_arch = "wasm32")]
use renderer_diagnostics::renderer_request_from_value;
use renderer_diagnostics::{emit_renderer_report, RendererReport, RendererRequest};
mod file_download;
mod native_surface;
#[cfg(target_arch = "wasm32")]
mod web_console;
#[cfg(any(target_arch = "wasm32", test))]
mod web_data_stream;
#[cfg(target_arch = "wasm32")]
mod web_file_download;
#[cfg(target_arch = "wasm32")]
mod web_file_picker;
#[cfg(all(target_arch = "wasm32", feature = "filesystem"))]
mod web_file_system;
mod web_input;
#[cfg(target_arch = "wasm32")]
mod web_links;
#[cfg(target_arch = "wasm32")]
mod web_print;
use native_surface::NativeSurfaceRegistry;
mod navigation;
pub use navigation::{WebNavigationConfig, WebRouteStrategy};
mod video_backend;
use video_backend::create_video_backend;
mod web_backend;
use web_backend::PlatformWebBackend;

mod clipboard;
use clipboard::DesktopClipboard;
pub use clipboard::{ClipboardHost, MemoryClipboardHost};
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
mod file_picker;
#[cfg(all(
    feature = "filesystem",
    not(any(target_os = "android", target_arch = "wasm32"))
))]
mod file_system;
mod geolocation;
#[cfg(not(target_arch = "wasm32"))]
mod native_print;
pub use geolocation::{GeolocationHost, MemoryGeolocationHost, UnsupportedGeolocationHost};
mod haptics;
pub use haptics::{HapticHost, MemoryHapticHost, UnsupportedHapticHost};
mod barcode;
#[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
mod barcode_decode;
pub use barcode::{BarcodeScannerHost, MemoryBarcodeScannerHost, UnsupportedBarcodeScannerHost};
mod biometric;
pub use biometric::{BiometricHost, MemoryBiometricHost, UnsupportedBiometricHost};
mod bluetooth;
pub use bluetooth::{BluetoothHost, MemoryBluetoothHost, UnsupportedBluetoothHost};
mod camera;
pub use camera::{CameraHost, MemoryCameraHost, UnsupportedCameraHost};
mod ime;
use ime::{DesktopImeHandler, TextInputConfig};
pub use web_input::BrowserDefaults;
mod microphone;
pub use microphone::{MemoryMicrophoneHost, MicrophoneHost, UnsupportedMicrophoneHost};
mod notifications;
pub use notifications::{MemoryNotificationHost, NotificationHost, UnsupportedNotificationHost};
mod nfc;
pub use nfc::{MemoryNfcHost, NfcHost, UnsupportedNfcHost};
mod passkey;
pub use passkey::{MemoryPasskeyHost, PasskeyHost, UnsupportedPasskeyHost};
#[cfg(feature = "tray")]
pub mod tray;
#[cfg(all(
    not(feature = "tray"),
    feature = "application-menu",
    target_os = "macos"
))]
mod tray;
#[cfg(feature = "tray")]
pub use tray::{
    TrayActivateBehavior, TrayAppSwitcherPolicy, TrayConfig, TrayHostAction, TrayIconSource,
    TrayMenu, TrayMenuAction, TrayMenuBuilder, TrayMenuEntry, TrayMenuItem, WindowCloseBehavior,
    WindowMinimizeBehavior,
};
#[cfg(all(feature = "application-menu", target_os = "macos"))]
mod application_menu;
#[cfg(all(feature = "application-menu", target_os = "macos"))]
pub use application_menu::ApplicationMenuConfig;
pub mod test_control;
mod wifi;
pub use wifi::{MemoryWifiHost, UnsupportedWifiHost, WifiHost};
mod volume;
pub use volume::{MemoryVolumeHost, UnsupportedVolumeHost, VolumeHost};
#[cfg(target_os = "android")]
mod android_capabilities;
#[cfg(target_os = "android")]
mod android_file_picker;
#[cfg(all(target_os = "android", feature = "filesystem"))]
mod android_file_system;
#[cfg(target_os = "android")]
mod android_incoming_files;
#[cfg(target_os = "android")]
mod android_print;
#[cfg(target_os = "android")]
mod android_text_input;
#[cfg(target_os = "ios")]
mod ios_capabilities;
#[cfg(target_os = "ios")]
mod ios_file_picker;
#[cfg(all(target_os = "ios", feature = "filesystem"))]
mod ios_file_system;
#[cfg(target_os = "ios")]
mod ios_incoming_files;
#[cfg(target_os = "ios")]
mod ios_print;
#[cfg(target_os = "macos")]
mod macos_capabilities;
#[cfg(target_os = "macos")]
mod macos_file_picker;
#[cfg(target_arch = "wasm32")]
mod web_capabilities;
#[cfg(target_arch = "wasm32")]
mod web_test_control;

#[inline(always)]
fn record_web_test_diagnostic(stage: u32, iteration: u32) {
    #[cfg(target_arch = "wasm32")]
    web_test_control::record_diagnostic(stage, iteration);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (stage, iteration);
}

#[cfg(any(target_arch = "wasm32", test))]
fn enqueue_bounded<T>(queue: &mut VecDeque<T>, value: T, capacity: usize) -> Result<(), T> {
    if queue.len() >= capacity {
        Err(value)
    } else {
        queue.push_back(value);
        Ok(())
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn take_one<T>(queue: &mut VecDeque<T>) -> Option<T> {
    queue.pop_front()
}

#[cfg(any(target_arch = "wasm32", test))]
const fn web_test_diagnostic_is_poll_stage(stage: u32) -> bool {
    matches!(stage, 430 | 432 | 435)
}

type EffectResult = AsyncMessage;

type ServiceKey = (String, String);
type ServiceBindingKey = (String, String, u64);

struct ActiveServiceHandle {
    runtime: RunningServiceHandle,
}

#[cfg(any(test, target_os = "windows"))]
fn windows_wide(value: &str) -> Result<Vec<u16>, String> {
    if value.encode_utf16().any(|unit| unit == 0) {
        return Err("Windows shell arguments cannot contain NUL characters".into());
    }

    Ok(value.encode_utf16().chain(std::iter::once(0)).collect())
}

#[cfg(any(test, target_os = "windows"))]
fn windows_shell_execute_succeeded(status: usize) -> bool {
    status > 32
}

#[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
fn open_host_url(url: &str, _in_app: bool) -> Result<(), String> {
    use ::windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND,
            UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        },
    };

    let operation = windows_wide("open")?;
    let target = windows_wide(url)?;
    // SAFETY: `operation` and `target` remain alive for the duration of the call
    // and are explicitly NUL-terminated. The optional parameters are null.
    let outcome = unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(operation.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let status = outcome.0 as usize;
    if windows_shell_execute_succeeded(status) {
        Ok(())
    } else {
        Err(format!(
            "Windows could not open the requested URL (ShellExecuteW status {status})"
        ))
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "windows")))]
fn open_host_url(url: &str, _in_app: bool) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    } else {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
fn open_host_url(url: &str, in_app: bool) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "browser window is not available".to_string())?;
    if in_app {
        window.location().set_href(url).map_err(js_error_to_string)
    } else {
        window
            .open_with_url_and_target(url, "_blank")
            .map_err(js_error_to_string)?
            .ok_or_else(|| format!("browser blocked opening url `{url}`"))?;
        Ok(())
    }
}

fn register_builtin_operation_capabilities(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(
        OPEN_URL,
        |request: OpenUrlRequest, _| async move {
            open_host_url(&request.url, request.in_app)?;
            Ok(())
        },
    );
    #[cfg(target_arch = "wasm32")]
    {
        web_file_download::register_web_download_file_capability(async_registry);
        web_capabilities::register_web_operation_capabilities(async_registry);
        web_file_picker::register_web_file_picker(async_registry);
        web_print::register_web_print_capability(async_registry);
        #[cfg(feature = "filesystem")]
        web_file_system::register_web_file_system_capabilities(async_registry);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        native_print::register_native_print_capability(async_registry);
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        file_picker::register_file_picker_capability(async_registry);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        register_unsupported_file_picker_capability(async_registry);

        notifications::register_notification_capabilities(
            async_registry,
            Arc::new(notifications::native_notification_host()),
        );
        nfc::register_nfc_capabilities(async_registry, Arc::new(UnsupportedNfcHost));
        biometric::register_biometric_capabilities(
            async_registry,
            Arc::new(UnsupportedBiometricHost),
        );
        passkey::register_passkey_capabilities(async_registry, Arc::new(UnsupportedPasskeyHost));
        bluetooth::register_bluetooth_capabilities(
            async_registry,
            Arc::new(UnsupportedBluetoothHost),
        );
        barcode::register_barcode_scanner_capabilities(
            async_registry,
            Arc::new(UnsupportedBarcodeScannerHost),
        );
        camera::register_camera_capabilities(async_registry, Arc::new(UnsupportedCameraHost));
        clipboard::register_clipboard_capabilities(
            async_registry,
            Arc::new(DesktopClipboard::new()),
        );
        geolocation::register_geolocation_capabilities(
            async_registry,
            Arc::new(UnsupportedGeolocationHost),
        );
        haptics::register_haptic_capabilities(
            async_registry,
            Arc::new(haptics::native_haptic_host()),
        );
        microphone::register_microphone_capabilities(
            async_registry,
            Arc::new(UnsupportedMicrophoneHost),
        );
        wifi::register_wifi_capabilities(async_registry, Arc::new(UnsupportedWifiHost));
        volume::register_volume_capabilities(
            async_registry,
            Arc::new(volume::native_volume_host()),
        );
        #[cfg(target_os = "macos")]
        macos_capabilities::register_macos_operation_capabilities(async_registry);
        #[cfg(target_os = "ios")]
        ios_capabilities::register_ios_operation_capabilities(async_registry);
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn register_unsupported_file_picker_capability(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(
        fission_core::PICK_OPEN_FILES,
        |_request: fission_core::PickOpenFilesRequest, _| async move {
            Err::<fission_core::PickOpenFilesResult, _>(
                fission_core::PickOpenFilesError::unsupported("pick_open_files"),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::OPEN_PERSISTENT_FILE,
        |_request: fission_core::OpenPersistentFileRequest, _| async move {
            Err::<fission_core::OpenPersistentFileResult, _>(
                fission_core::PersistentFileOperationError::new(
                    "unsupported",
                    "persistent file references are unavailable on this host",
                ),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::FORGET_PERSISTENT_FILE,
        |_request: fission_core::ForgetPersistentFileRequest, _| async move {
            Err::<(), _>(fission_core::PersistentFileOperationError::new(
                "unsupported",
                "persistent file references are unavailable on this host",
            ))
        },
    );
    async_registry.register_operation_capability(
        fission_core::PICK_SAVE_FILE,
        |_request: fission_core::PickSaveFileRequest, _| async move {
            Err::<fission_core::PickSaveFileResult, _>(fission_core::FileSystemError::unsupported(
                "pick_save_file",
            ))
        },
    );
    async_registry.register_operation_capability(
        fission_core::WRITE_PICKED_FILE,
        |_request: fission_core::WritePickedFileRequest, _| async move {
            Err::<fission_core::WritePickedFileResult, _>(
                fission_core::FileSystemError::unsupported("write_picked_file"),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::READ_PICKED_FILE,
        |_request: fission_core::ReadPickedFileRequest, _| async move {
            Err::<fission_core::ReadPickedFileResult, _>(
                fission_core::FileSystemError::unsupported("read_picked_file"),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::RESTORE_SAVE_FILE,
        |_request: fission_core::RestoreSaveFileRequest, _| async move {
            Err::<fission_core::RestoreSaveFileResult, _>(
                fission_core::FileSystemError::unsupported("restore_save_file"),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::FORGET_SAVE_FILE,
        |_request: fission_core::ForgetSaveFileRequest, _| async move {
            Err::<(), _>(fission_core::FileSystemError::unsupported(
                "forget_save_file",
            ))
        },
    );
    async_registry.register_operation_capability(
        fission_core::WRITABLE_FILE_PERMISSION,
        |_request: fission_core::WritableFilePermissionRequest, _| async move {
            Err::<fission_core::WritableFilePermissionResult, _>(
                fission_core::FileSystemError::unsupported("writable_file_permission"),
            )
        },
    );
    async_registry.register_operation_capability(
        fission_core::RELEASE_WRITABLE_FILE,
        |_request: fission_core::ReleaseWritableFileRequest, _| async move {
            Err::<(), _>(fission_core::FileSystemError::unsupported(
                "release_writable_file",
            ))
        },
    );
}

fn collect_startup_deep_links(config: &DeepLinkConfig) -> Vec<DeepLink> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut env_values = Vec::new();
    if let Ok(value) = std::env::var("FISSION_DEEP_LINK_URL") {
        env_values.push(value);
    }
    if let Ok(value) = std::env::var("FISSION_DEEP_LINKS") {
        env_values.extend(
            value
                .split('\n')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned),
        );
    }

    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        if let Ok(href) = window.location().href() {
            env_values.push(href);
        }
    }

    collect_startup_deep_links_from(config, args, env_values)
}

fn collect_startup_deep_links_from(
    config: &DeepLinkConfig,
    args: impl IntoIterator<Item = String>,
    env_values: impl IntoIterator<Item = String>,
) -> Vec<DeepLink> {
    let mut links = Vec::new();
    for url in env_values.into_iter().chain(args) {
        if config.matches(&url) {
            links.push(
                DeepLink::new(url.clone())
                    .cold_start(true)
                    .source(config.source_for(&url)),
            );
        }
    }
    links
}

#[cfg(target_arch = "wasm32")]
fn js_error_to_string(error: wasm_bindgen::JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| format!("JavaScript error: {error:?}"))
}

struct ActivePlayer {
    player: Box<dyn VideoPlayer>,
    source: String,
    audio: VideoAudioOptions,
    last_status: Option<VideoStatus>,
    last_rate: Option<f32>,
    last_volume: Option<f32>,
    last_muted: Option<bool>,
}

struct RenderState<'w> {
    surface: RenderSurface<'w>,
    target_texture_size: (u32, u32),
    #[cfg(feature = "scene3d")]
    scene3d_renderer: scene3d_renderer::Scene3DRenderer,
    #[cfg(feature = "scene3d")]
    scene3d_surfaces: HashMap<u64, Scene3DExternalSurface>,
    #[cfg(feature = "scene3d")]
    scene3d_hardware_supported: bool,
    main_renderer: MainRenderer,
    renderer_report: RendererReport,
}

#[cfg(feature = "scene3d")]
struct Scene3DExternalSurface {
    texture: wgpu::Texture,
    width: u32,
    height: u32,
    renderable: bool,
}

#[cfg(feature = "scene3d")]
impl Scene3DExternalSurface {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fission scene3d composited surface"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            texture,
            width,
            height,
            renderable: true,
        }
    }

    fn compatibility(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fission scene3d compatibility surface"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[196, 36, 48, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        Self {
            texture,
            width,
            height,
            renderable: false,
        }
    }
}

#[cfg(feature = "scene3d")]
fn bind_scene3d_compatibility_surface(
    surfaces: &mut HashMap<u64, Scene3DExternalSurface>,
    bindings: &mut ExternalTextureBindings,
    live: &mut HashSet<u64>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    surface_id: u64,
    width: u32,
    height: u32,
    reason: &str,
) {
    live.insert(surface_id);
    let cached = surfaces.entry(surface_id).or_insert_with(|| {
        log::warn!("Fission 3D compatibility surface: {reason}");
        Scene3DExternalSurface::compatibility(device, queue, width, height)
    });
    if cached.width != width || cached.height != height || cached.renderable {
        log::warn!("Fission 3D compatibility surface: {reason}");
        *cached = Scene3DExternalSurface::compatibility(device, queue, width, height);
    }
    bindings.insert(
        ExternalTextureId(surface_id),
        cached
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default()),
    );
}

#[cfg(feature = "scene3d")]
fn scene3d_hardware_adapter_supported(device_type: wgpu::DeviceType) -> bool {
    device_type != wgpu::DeviceType::Cpu
}

#[cfg(feature = "scene3d")]
fn render_scene3d_external_surfaces(
    render_state: &mut RenderState<'_>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    surfaces: &[fission_shell::NativeSurfaceFrame],
    scale_factor: f64,
) -> (ExternalTextureBindings, bool) {
    let mut bindings = ExternalTextureBindings::new();
    let mut live = HashSet::new();
    let mut all_ready = true;
    let max_dimension = device
        .limits()
        .max_texture_dimension_2d
        .min(u16::MAX as u32);

    for surface in surfaces {
        let modern = surface
            .payload
            .starts_with(fission_scene3d::SCENE3D_EMBED_MAGIC);
        #[cfg(feature = "three-d")]
        let legacy = if modern {
            None
        } else {
            fission_3d::decode_legacy_render_packet(
                &surface.payload,
                surface.rect.size.width,
                surface.rect.size.height,
            )
            .ok()
        };
        #[cfg(not(feature = "three-d"))]
        let legacy: Option<()> = None;
        if !modern && legacy.is_none() {
            continue;
        }
        let surface_id = fission_render::embed_surface_id(
            &fission_ir::EmbedKind::Custom(Vec::new()),
            surface.widget_id,
        );

        let width = (f64::from(surface.rect.size.width) * scale_factor)
            .round()
            .max(1.0) as u32;
        let height = (f64::from(surface.rect.size.height) * scale_factor)
            .round()
            .max(1.0) as u32;
        if !render_state.scene3d_hardware_supported {
            bind_scene3d_compatibility_surface(
                &mut render_state.scene3d_surfaces,
                &mut bindings,
                &mut live,
                device,
                queue,
                surface_id,
                width,
                height,
                "the selected adapter is software; Fission 3D requires a hardware GPU",
            );
            continue;
        }
        if width > max_dimension || height > max_dimension {
            bind_scene3d_compatibility_surface(
                &mut render_state.scene3d_surfaces,
                &mut bindings,
                &mut live,
                device,
                queue,
                surface_id,
                width,
                height,
                &format!("surface {width}x{height} exceeds the adapter limit {max_dimension}"),
            );
            continue;
        }

        live.insert(surface_id);
        let cached = render_state
            .scene3d_surfaces
            .entry(surface_id)
            .or_insert_with(|| Scene3DExternalSurface::new(device, width, height));
        if cached.width != width || cached.height != height || !cached.renderable {
            *cached = Scene3DExternalSurface::new(device, width, height);
        }
        let view = cached
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        render_state.scene3d_renderer.resize(device, width, height);
        let viewport = scene3d_renderer::Scene3DViewport {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        let report = if modern {
            render_state.scene3d_renderer.render_packet(
                surface_id,
                device,
                queue,
                &view,
                &surface.payload,
                viewport,
            )
        } else {
            #[cfg(feature = "three-d")]
            {
                render_state.scene3d_renderer.render_prepared(
                    device,
                    queue,
                    &view,
                    &legacy.expect("legacy packet was decoded").prepared,
                    viewport,
                )
            }
            #[cfg(not(feature = "three-d"))]
            {
                unreachable!("legacy surfaces are unavailable without the three-d feature")
            }
        };
        bindings.insert(ExternalTextureId(surface_id), view);
        all_ready &= report.ready;
        if report.first_meaningful_content {
            log::info!(
                "Fission 3D first meaningful content: draws={}, triangles={}, mesh_uploads={}, texture_uploads={}",
                report.draw_calls,
                report.triangles,
                report.uploaded_meshes,
                report.uploaded_textures,
            );
        }
        for diagnostic in report.diagnostics {
            log::warn!("Fission 3D {:?}: {}", diagnostic.kind, diagnostic.message);
        }
    }
    render_state
        .scene3d_surfaces
        .retain(|surface_id, _| live.contains(surface_id));
    render_state.scene3d_renderer.retain_packet_cache(&live);
    (bindings, all_ready)
}

enum MainRenderer {
    Vello {
        renderer: GpuSceneRenderer,
        texture_compositor: TextureLayerCompositor,
    },
    Software {
        cpu_renderer: fission_render_vello::cpu::CpuRenderer,
    },
}

#[cfg(target_arch = "wasm32")]
struct WebCanvasPresenter {
    canvas: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    cpu_renderer: fission_render_vello::cpu::CpuRenderer,
    report: RendererReport,
}

#[cfg(target_arch = "wasm32")]
impl WebCanvasPresenter {
    fn new(window: &Window) -> anyhow::Result<Self> {
        let canvas = window
            .canvas()
            .ok_or_else(|| anyhow::anyhow!("winit web window did not expose a canvas"))?;
        let context = canvas
            .get_context("2d")
            .map_err(|error| anyhow::anyhow!(js_error_to_string(error)))?
            .ok_or_else(|| anyhow::anyhow!("2D canvas context is unavailable"))?
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|error| anyhow::anyhow!(js_error_to_string(error.into())))?;
        Ok(Self {
            canvas,
            context,
            // The software fallback renders the same declared effects as the GPU path.
            cpu_renderer: fission_render_vello::cpu::CpuRenderer::new()
                .with_exact_root_clip_elision(true),
            report: RendererReport::new(
                "canvas2d-software",
                web_renderer_request(),
                None,
                None,
                None,
                0,
                0,
                1.0,
            ),
        })
    }

    fn present(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        scale_factor: f64,
    ) -> anyhow::Result<()> {
        let width = width.max(1);
        let height = height.max(1);
        // Assigning either canvas dimension clears its backing store and resets the
        // rendering context, even when the value did not change. Avoid reallocating
        // the full software surface on every frame.
        if self.canvas.width() != width {
            self.canvas.set_width(width);
        }
        if self.canvas.height() != height {
            self.canvas.set_height(height);
        }
        self.report.width = width.max(1);
        self.report.height = height.max(1);
        self.report.scale_factor = scale_factor;
        let image =
            ImageData::new_with_u8_clamped_array_and_sh(Clamped(rgba), width.max(1), height.max(1))
                .map_err(|error| anyhow::anyhow!(js_error_to_string(error)))?;
        self.context
            .put_image_data(&image, 0.0, 0.0)
            .map_err(|error| anyhow::anyhow!(js_error_to_string(error)))?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
struct WebGpuPresenter {
    render_cx: RenderContext,
    render_state: RenderState<'static>,
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebGpuPresenter {
    fn drop(&mut self) {
        // Releasing only Rust's wgpu handles leaves destruction of browser WebGPU
        // resources to later JS garbage collection. Explicitly destroy the device
        // when Winit suspends a page into the BFCache or the application exits.
        self.render_cx.devices[self.render_state.surface.dev_id]
            .device
            .destroy();
    }
}

#[cfg(target_arch = "wasm32")]
enum WebRenderer {
    WebGpu(WebGpuPresenter),
    Canvas2d(WebCanvasPresenter),
}

#[cfg(target_arch = "wasm32")]
impl WebRenderer {
    fn report(&self) -> &RendererReport {
        match self {
            Self::WebGpu(presenter) => &presenter.render_state.renderer_report,
            Self::Canvas2d(presenter) => &presenter.report,
        }
    }

    fn active_name(&self) -> &str {
        self.report().active.as_str()
    }
}

#[cfg(target_arch = "wasm32")]
type PendingWebGpuInit = Rc<RefCell<Option<Result<WebGpuPresenter, String>>>>;

#[cfg(target_arch = "wasm32")]
const WEBGPU_INIT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowViewportState {
    physical_size: PhysicalSize<u32>,
    scale_factor: f64,
}

impl WindowViewportState {
    fn from_window(window: &Window) -> Self {
        #[cfg(target_arch = "wasm32")]
        if let Some(viewport) = web_browser_viewport_state() {
            return viewport;
        }

        let reported_scale_factor = normalize_scale_factor(window.scale_factor());
        #[cfg(target_os = "ios")]
        {
            // Winit's iOS `inner_size` is the safe-area rectangle. The renderer
            // presents into the full view, so the viewport must use the outer
            // bounds and expose the safe-area separately through `Env`.
            let mut physical_size = window.outer_size();
            let effective_scale_factor = ios_effective_scale_factor(reported_scale_factor);
            if effective_scale_factor > reported_scale_factor && reported_scale_factor <= 1.0 {
                physical_size = logical_viewport_to_physical_size(
                    LayoutSize::new(physical_size.width as f32, physical_size.height as f32),
                    effective_scale_factor,
                );
            }
            return Self {
                physical_size,
                scale_factor: effective_scale_factor,
            };
        }

        #[cfg(not(target_os = "ios"))]
        {
            Self {
                physical_size: window.inner_size(),
                scale_factor: reported_scale_factor,
            }
        }
    }

    fn logical_size(self) -> LayoutSize {
        physical_size_to_layout_size(self.physical_size, self.scale_factor)
    }

    fn with_physical_size(self, physical_size: PhysicalSize<u32>) -> Self {
        Self {
            physical_size,
            ..self
        }
    }

    fn with_logical_size(self, logical_size: LayoutSize) -> Self {
        self.with_physical_size(logical_viewport_to_physical_size(
            logical_size,
            self.scale_factor,
        ))
    }

    #[cfg(any(test, not(target_os = "ios")))]
    fn with_scale_factor(self, scale_factor: f64) -> Self {
        let scale_factor = normalize_scale_factor(scale_factor);
        let logical_size = self.logical_size();
        Self {
            physical_size: logical_viewport_to_physical_size(logical_size, scale_factor),
            scale_factor,
        }
    }
}

#[cfg(any(test, target_os = "ios"))]
fn window_insets_from_safe_area_frames(
    inner_position: PhysicalPosition<i32>,
    outer_position: PhysicalPosition<i32>,
    inner_size: PhysicalSize<u32>,
    outer_size: PhysicalSize<u32>,
    scale_factor: f64,
) -> WindowInsets {
    let scale_factor = normalize_scale_factor(scale_factor) as f32;
    let left_px = (inner_position.x - outer_position.x).max(0) as i64;
    let top_px = (inner_position.y - outer_position.y).max(0) as i64;
    let right_px = (outer_size.width as i64 - inner_size.width as i64 - left_px).max(0);
    let bottom_px = (outer_size.height as i64 - inner_size.height as i64 - top_px).max(0);

    WindowInsets {
        top: top_px as f32 / scale_factor,
        bottom: bottom_px as f32 / scale_factor,
        left: left_px as f32 / scale_factor,
        right: right_px as f32 / scale_factor,
    }
}

fn window_safe_area_insets(window: &Window, scale_factor: f64) -> WindowInsets {
    #[cfg(target_os = "ios")]
    {
        if let (Ok(inner_position), Ok(outer_position)) =
            (window.inner_position(), window.outer_position())
        {
            return window_insets_from_safe_area_frames(
                inner_position,
                outer_position,
                window.inner_size(),
                window.outer_size(),
                scale_factor,
            );
        }
    }

    let _ = (window, scale_factor);
    WindowInsets::default()
}

#[cfg(not(target_arch = "wasm32"))]
fn create_render_state<'w>(
    render_cx: &mut RenderContext,
    window: Arc<Window>,
    viewport: WindowViewportState,
    linux_wayland: bool,
) -> anyhow::Result<RenderState<'w>> {
    let mut surface = block_on(render_cx.create_surface(
        window.clone(),
        viewport.physical_size.width,
        viewport.physical_size.height,
        wgpu::PresentMode::AutoVsync,
    ))
    .map_err(|error| anyhow::anyhow!("failed to create render surface: {error}"))?;

    let device_handle = &render_cx.devices[surface.dev_id];
    #[cfg(target_os = "ios")]
    device_handle
        .device
        .on_uncaptured_error(std::sync::Arc::new(|error| {
            eprintln!("wgpu uncaptured error: {error}");
        }));
    let surface_caps = surface.surface.get_capabilities(device_handle.adapter());
    surface.config.present_mode =
        preferred_native_present_mode(&surface_caps.present_modes, linux_wayland);
    surface.config.alpha_mode = preferred_surface_alpha_mode(&surface_caps.alpha_modes);
    surface
        .surface
        .configure(&device_handle.device, &surface.config);

    let target_texture_size = (surface.config.width, surface.config.height);
    recreate_target_texture(
        &mut surface,
        render_cx,
        target_texture_size.0,
        target_texture_size.1,
    );

    #[cfg(feature = "scene3d")]
    let scene3d_renderer = scene3d_renderer::Scene3DRenderer::new(
        &device_handle.device,
        &device_handle.queue,
        viewport.physical_size.width,
        viewport.physical_size.height,
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let request = native_renderer_request();
    let (main_renderer, renderer_report) = create_native_main_renderer(
        device_handle,
        request,
        viewport.physical_size.width,
        viewport.physical_size.height,
        viewport.scale_factor,
    )?;
    emit_renderer_report(&renderer_report);

    Ok(RenderState {
        surface,
        target_texture_size,
        #[cfg(feature = "scene3d")]
        scene3d_renderer,
        #[cfg(feature = "scene3d")]
        scene3d_surfaces: HashMap::new(),
        #[cfg(feature = "scene3d")]
        scene3d_hardware_supported: scene3d_hardware_adapter_supported(
            device_handle.adapter().get_info().device_type,
        ),
        main_renderer,
        renderer_report,
    })
}

fn preferred_native_present_mode(
    supported: &[wgpu::PresentMode],
    linux_wayland: bool,
) -> wgpu::PresentMode {
    if linux_wayland && supported.contains(&wgpu::PresentMode::Mailbox) {
        // FIFO presentation may synchronously wait for compositor dispatch on
        // Wayland, starving the event loop that must service that dispatch.
        // Mailbox remains tear-free while allowing presentation to return.
        wgpu::PresentMode::Mailbox
    } else {
        wgpu::PresentMode::AutoVsync
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn present_startup_clear_frame(
    render_state: &mut RenderState<'_>,
    render_cx: &RenderContext,
    window: &Window,
    clear_color: wgpu::Color,
) -> anyhow::Result<()> {
    let surface_texture = acquire_surface_texture(&render_state.surface.surface)
        .map_err(|error| anyhow::anyhow!("failed to get startup surface texture: {error}"))?;
    let target_view = surface_texture
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());
    let device_handle = &render_cx.devices[render_state.surface.dev_id];
    let mut encoder =
        device_handle
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Fission startup clear encoder"),
            });
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Fission startup clear pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    device_handle.queue.submit(Some(encoder.finish()));
    // The startup clear is deliberately skipped on Linux Wayland, so the
    // normal winit presentation coordination remains required here.
    present_native_surface_frame(window, surface_texture, false);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn present_native_surface_frame(
    window: &Window,
    surface_texture: wgpu::SurfaceTexture,
    linux_wayland: bool,
) {
    present_frame_with_winit_coordination(
        linux_wayland,
        || window.pre_present_notify(),
        || surface_texture.present(),
    );
}

fn present_frame_with_winit_coordination(
    linux_wayland: bool,
    pre_present_notify: impl FnOnce(),
    commit_surface_frame: impl FnOnce(),
) {
    // `pre_present_notify` is required for winit's native presentation
    // coordination on supported targets. On Linux Wayland it installs a frame
    // callback that can indefinitely suppress the next RedrawRequested event
    // on software/composited WSI paths. Fission already schedules bounded
    // redraws, so preserve the immediate redraw behavior that winit documents
    // for applications which omit this optional hint on Wayland.
    if !linux_wayland {
        pre_present_notify();
    }
    commit_surface_frame();
}

fn should_present_startup_clear_frame(linux_wayland: bool) -> bool {
    // A Wayland presentation can wait for compositor dispatch. Doing that
    // synchronously from `Event::Resumed` prevents the event loop from
    // servicing the dispatch it is waiting for. The normal first redraw is
    // already requested and presents the authored frame instead.
    !linux_wayland
}

#[cfg(target_os = "linux")]
fn is_linux_wayland_event_loop(event_loop: &EventLoopWindowTarget) -> bool {
    event_loop.is_wayland()
}

#[cfg(not(target_os = "linux"))]
fn is_linux_wayland_event_loop(_event_loop: &EventLoopWindowTarget) -> bool {
    false
}

fn theme_background_render_color(env: &Env) -> fission_render::Color {
    let background = env.theme.tokens.colors.background;
    fission_render::Color {
        r: background.r,
        g: background.g,
        b: background.b,
        a: background.a,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn theme_background_wgpu_color(env: &Env) -> wgpu::Color {
    wgpu::Color {
        r: f64::from(env.theme.tokens.colors.background.r) / 255.0,
        g: f64::from(env.theme.tokens.colors.background.g) / 255.0,
        b: f64::from(env.theme.tokens.colors.background.b) / 255.0,
        a: f64::from(env.theme.tokens.colors.background.a) / 255.0,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_renderer_request() -> RendererRequest {
    let request = RendererRequest::from_env();
    let force_cpu_vello = std::env::var("FISSION_VELLO_USE_CPU")
        .map(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    if force_cpu_vello {
        RendererRequest::NativeVelloCpu
    } else {
        request
    }
}

#[cfg(target_arch = "wasm32")]
fn web_renderer_request() -> RendererRequest {
    if let Some(window) = web_sys::window() {
        if let Ok(search) = window.location().search() {
            if let Some(value) = query_param(&search, "fission_renderer") {
                return renderer_request_from_value(Some(&value));
            }
        }
        let global = js_sys::global();
        if let Ok(value) = js_sys::Reflect::get(
            &global,
            &wasm_bindgen::JsValue::from_str("FISSION_RENDERER"),
        ) {
            if let Some(value) = value.as_string() {
                return renderer_request_from_value(Some(&value));
            }
        }
    }
    RendererRequest::Auto
}

#[cfg(target_arch = "wasm32")]
fn query_param(search: &str, name: &str) -> Option<String> {
    let search = search.strip_prefix('?').unwrap_or(search);
    search.split('&').find_map(|part| {
        let mut pieces = part.splitn(2, '=');
        let key = pieces.next()?;
        if key == name {
            pieces.next().map(|value| value.replace('+', " "))
        } else {
            None
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn create_native_main_renderer(
    device_handle: &DeviceHandle,
    request: RendererRequest,
    width: u32,
    height: u32,
    scale_factor: f64,
) -> anyhow::Result<(MainRenderer, RendererReport)> {
    let adapter_info = device_handle.adapter().get_info();
    let (backend, adapter) = adapter_labels_from_info(&adapter_info);
    let auto_software_adapter = should_auto_select_native_software(
        request,
        cfg!(target_os = "windows"),
        adapter_info.device_type,
        &adapter_info.name,
    );
    let software = |active: &str, reason: String| {
        (
            MainRenderer::Software {
                cpu_renderer: fission_render_vello::cpu::CpuRenderer::new()
                    .with_exact_root_clip_elision(true),
            },
            RendererReport::new(
                active,
                request,
                backend.clone(),
                adapter.clone(),
                Some(reason),
                width,
                height,
                scale_factor,
            ),
        )
    };
    // Both CPU requests render through vello_cpu now; they differ only in how they are reported.
    if matches!(request, RendererRequest::NativeSoftware) || auto_software_adapter {
        return Ok(software(
            "native-software-upload",
            if auto_software_adapter {
                if cfg!(target_os = "windows") {
                    "windows_software_adapter"
                } else {
                    "cpu_adapter"
                }
            } else {
                "forced_by_renderer_request"
            }
            .to_string(),
        ));
    }
    if matches!(request, RendererRequest::NativeVelloCpu) {
        return Ok(software("native-vello-cpu", "forced_cpu_vello".to_string()));
    }

    match create_vello_main_renderer(device_handle) {
        Ok(renderer) => {
            let active = if cfg!(target_os = "ios") || cfg!(target_os = "macos") {
                "metal-vello"
            } else {
                "native-vello"
            };
            Ok((
                renderer,
                RendererReport::new(
                    active,
                    request,
                    backend,
                    adapter,
                    None,
                    width,
                    height,
                    scale_factor,
                ),
            ))
        }
        Err(gpu_error) if request.is_explicit_gpu() => Err(anyhow::anyhow!(
            "requested native Vello GPU renderer but initialization failed: {gpu_error}"
        )),
        Err(gpu_error) => Ok(software(
            "native-vello-cpu",
            format!("gpu_vello_init_failed:{gpu_error}"),
        )),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn create_vello_main_renderer(device_handle: &DeviceHandle) -> anyhow::Result<MainRenderer> {
    // vello_gpu reports pipeline failures as device errors rather than returning them, so
    // creation runs inside a validation scope to let a broken adapter fall back to the CPU.
    let device = &device_handle.device;
    let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let renderer = GpuSceneRenderer::new(device, wgpu::TextureFormat::Rgba8Unorm);
    let texture_compositor = TextureLayerCompositor::new(device, wgpu::TextureFormat::Rgba8Unorm);
    if let Some(error) = block_on(validation_scope.pop()) {
        return Err(anyhow::anyhow!(
            "failed to create vello_gpu renderer: {error}"
        ));
    }
    Ok(MainRenderer::Vello {
        renderer,
        texture_compositor,
    })
}

#[cfg(target_arch = "wasm32")]
fn adapter_labels(adapter: &wgpu::Adapter) -> (Option<String>, Option<String>) {
    let info = adapter.get_info();
    adapter_labels_from_info(&info)
}

fn adapter_labels_from_info(info: &wgpu::AdapterInfo) -> (Option<String>, Option<String>) {
    let backend = Some(format!("{:?}", info.backend));
    let adapter = (!info.name.trim().is_empty()).then_some(info.name.clone());
    (backend, adapter)
}

fn preferred_surface_alpha_mode(
    supported: &[wgpu::CompositeAlphaMode],
) -> wgpu::CompositeAlphaMode {
    supported
        .iter()
        .copied()
        .find(|mode| *mode == wgpu::CompositeAlphaMode::PostMultiplied)
        .or_else(|| {
            supported
                .iter()
                .copied()
                .find(|mode| *mode == wgpu::CompositeAlphaMode::PreMultiplied)
        })
        .or_else(|| {
            supported
                .iter()
                .copied()
                .find(|mode| *mode == wgpu::CompositeAlphaMode::Opaque)
        })
        .or_else(|| supported.first().copied())
        .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
}

#[cfg(any(target_arch = "wasm32", test))]
fn preferred_web_surface_alpha_mode(
    supported: &[wgpu::CompositeAlphaMode],
) -> wgpu::CompositeAlphaMode {
    supported
        .iter()
        .copied()
        .find(|mode| *mode == wgpu::CompositeAlphaMode::Opaque)
        .or_else(|| {
            supported
                .iter()
                .copied()
                .find(|mode| *mode == wgpu::CompositeAlphaMode::PreMultiplied)
        })
        .or_else(|| {
            supported
                .iter()
                .copied()
                .find(|mode| *mode == wgpu::CompositeAlphaMode::PostMultiplied)
        })
        .or_else(|| supported.first().copied())
        .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
}

/// Why a surface texture could not be acquired for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceAcquireError {
    Timeout,
    Occluded,
    Outdated,
    Lost,
    Validation,
}

impl std::fmt::Display for SurfaceAcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Timeout => "timed out",
            Self::Occluded => "occluded",
            Self::Outdated => "outdated",
            Self::Lost => "lost",
            Self::Validation => "rejected by validation",
        })
    }
}

/// Acquire the next surface texture.
///
/// A suboptimal texture is still presentable, so it is used for this frame; the surface is
/// reconfigured when it next resizes rather than dropping a frame for it.
fn acquire_surface_texture(
    surface: &wgpu::Surface<'_>,
) -> Result<wgpu::SurfaceTexture, SurfaceAcquireError> {
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(texture)
        | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(texture),
        wgpu::CurrentSurfaceTexture::Timeout => Err(SurfaceAcquireError::Timeout),
        wgpu::CurrentSurfaceTexture::Occluded => Err(SurfaceAcquireError::Occluded),
        wgpu::CurrentSurfaceTexture::Outdated => Err(SurfaceAcquireError::Outdated),
        wgpu::CurrentSurfaceTexture::Lost => Err(SurfaceAcquireError::Lost),
        wgpu::CurrentSurfaceTexture::Validation => Err(SurfaceAcquireError::Validation),
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceAcquireRecovery {
    Reconfigure,
    Retry,
}

/// How a frame recovers from a failed acquisition.
///
/// wgpu 29 no longer reports running out of memory here, so every failure is recoverable. A
/// validation failure most often means the configuration no longer suits the surface, so it is
/// reconfigured like an outdated one.
#[cfg(not(target_arch = "wasm32"))]
fn surface_acquire_recovery(error: &SurfaceAcquireError) -> SurfaceAcquireRecovery {
    match error {
        SurfaceAcquireError::Lost
        | SurfaceAcquireError::Outdated
        | SurfaceAcquireError::Validation => SurfaceAcquireRecovery::Reconfigure,
        SurfaceAcquireError::Timeout | SurfaceAcquireError::Occluded => {
            SurfaceAcquireRecovery::Retry
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn create_webgpu_presenter(
    canvas: HtmlCanvasElement,
    viewport: WindowViewportState,
    request: RendererRequest,
) -> anyhow::Result<WebGpuPresenter> {
    canvas.set_width(viewport.physical_size.width.max(1));
    canvas.set_height(viewport.physical_size.height.max(1));
    let mut render_cx = RenderContext::new();

    // Acquire the adapter/device and construct Vello before asking the visible
    // canvas for its WebGPU context. A failed `getContext("webgpu")` ownership
    // transition cannot be undone; Canvas2D fallback must still be able to use
    // this canvas when GPU initialization fails.
    let dev_id = match render_cx.device_result(None).await {
        Ok(dev_id) => dev_id,
        Err(first_error) => {
            eprintln!(
                "webgpu device initialization failed; retrying once before software fallback: {first_error}"
            );
            render_cx.device_result(None).await.map_err(|second_error| {
                anyhow::anyhow!(
                    "webgpu device initialization failed twice; first: {first_error}; second: {second_error}"
                )
            })?
        }
    };
    let main_renderer = {
        let device_handle = &render_cx.devices[dev_id];
        device_handle
            .device
            .on_uncaptured_error(std::sync::Arc::new(|error| {
                eprintln!("webgpu uncaptured error: {error}");
            }));
        create_validated_webgpu_main_renderer(device_handle, request).await?
    };

    let surface = render_cx
        .instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(|error| anyhow::anyhow!("failed to create webgpu canvas surface: {error}"))?;
    let mut surface = render_cx
        .create_render_surface(
            surface,
            viewport.physical_size.width,
            viewport.physical_size.height,
            wgpu::PresentMode::AutoVsync,
        )
        .await
        .map_err(|error| anyhow::anyhow!("failed to create webgpu render surface: {error}"))?;

    let device_handle = &render_cx.devices[surface.dev_id];
    let surface_caps = surface.surface.get_capabilities(device_handle.adapter());
    surface.config.alpha_mode = preferred_web_surface_alpha_mode(&surface_caps.alpha_modes);
    surface.blitter = surface_blitter::SurfaceBlitter::new(
        &device_handle.device,
        surface.config.format,
        &surface.target_view,
        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
    );
    log::info!(
        "Fission WebGPU canvas surface: format={:?}, alpha_mode={:?}, supported_alpha_modes={:?}",
        surface.config.format,
        surface.config.alpha_mode,
        surface_caps.alpha_modes,
    );
    surface
        .surface
        .configure(&device_handle.device, &surface.config);

    let target_texture_size = (surface.config.width, surface.config.height);
    recreate_target_texture(
        &mut surface,
        &render_cx,
        target_texture_size.0,
        target_texture_size.1,
    );
    let active_renderer = match &main_renderer {
        MainRenderer::Vello { .. } => "webgpu-vello",
        MainRenderer::Software { .. } => "webgpu-software",
    };
    let (backend, adapter) = adapter_labels(device_handle.adapter());
    let renderer_report = RendererReport::new(
        active_renderer,
        request,
        backend,
        adapter,
        None,
        viewport.physical_size.width,
        viewport.physical_size.height,
        viewport.scale_factor,
    );
    let render_state = RenderState {
        surface,
        target_texture_size,
        #[cfg(feature = "scene3d")]
        scene3d_renderer: scene3d_renderer::Scene3DRenderer::new(
            &device_handle.device,
            &device_handle.queue,
            viewport.physical_size.width,
            viewport.physical_size.height,
            wgpu::TextureFormat::Rgba8Unorm,
        ),
        #[cfg(feature = "scene3d")]
        scene3d_surfaces: HashMap::new(),
        #[cfg(feature = "scene3d")]
        scene3d_hardware_supported: scene3d_hardware_adapter_supported(
            device_handle.adapter().get_info().device_type,
        ),
        main_renderer,
        renderer_report,
    };
    Ok(WebGpuPresenter {
        render_cx,
        render_state,
    })
}

#[cfg(target_arch = "wasm32")]
fn create_webgpu_main_renderer(
    device_handle: &DeviceHandle,
    request: RendererRequest,
) -> anyhow::Result<MainRenderer> {
    if matches!(request, RendererRequest::Canvas2dSoftware) {
        return Err(anyhow::anyhow!(
            "webgpu renderer disabled by renderer request"
        ));
    }
    let renderer = GpuSceneRenderer::new(&device_handle.device, wgpu::TextureFormat::Rgba8Unorm);
    let texture_compositor =
        TextureLayerCompositor::new(&device_handle.device, wgpu::TextureFormat::Rgba8Unorm);
    Ok(MainRenderer::Vello {
        renderer,
        texture_compositor,
    })
}

#[cfg(target_arch = "wasm32")]
async fn create_validated_webgpu_main_renderer(
    device_handle: &DeviceHandle,
    request: RendererRequest,
) -> anyhow::Result<MainRenderer> {
    let device = &device_handle.device;
    let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out_of_memory_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal_scope = device.push_error_scope(wgpu::ErrorFilter::Internal);

    let result = match create_webgpu_main_renderer(device_handle, request) {
        Ok(mut renderer) => preflight_webgpu_main_renderer(device_handle, &mut renderer)
            .await
            .map(|()| renderer),
        Err(error) => Err(error),
    };

    let mut gpu_errors = Vec::new();
    // Scopes form a stack, so they are popped innermost first.
    for (stage, scope) in [
        ("internal", internal_scope),
        ("out-of-memory", out_of_memory_scope),
        ("validation", validation_scope),
    ] {
        if let Some(error) = scope.pop().await {
            gpu_errors.push(format!("{stage}: {error}"));
        }
    }

    match (result, gpu_errors.is_empty()) {
        (Ok(renderer), true) => {
            log::info!("Fission WebGPU Vello pixel preflight passed");
            Ok(renderer)
        }
        (result, _) => {
            let mut reasons = Vec::new();
            if let Err(error) = result {
                reasons.push(error.to_string());
            }
            reasons.extend(gpu_errors);
            Err(anyhow::anyhow!(
                "webgpu Vello pixel preflight failed: {}",
                reasons.join("; ")
            ))
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn preflight_webgpu_main_renderer(
    device_handle: &DeviceHandle,
    renderer: &mut MainRenderer,
) -> anyhow::Result<()> {
    let MainRenderer::Vello { renderer, .. } = renderer else {
        return Ok(());
    };
    let texture = device_handle
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Fission WebGPU Vello preflight target"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let measurer = Arc::new(VelloTextMeasurer::new(Arc::new(Mutex::new(
        FontContext::new(),
    ))));
    let preflight_scene = fission_render::RenderScene::new(LayoutRect::new(0.0, 0.0, 16.0, 16.0));
    renderer
        .render(
            &device_handle.device,
            &device_handle.queue,
            &preflight_scene,
            measurer,
            1.0,
            &view,
            16,
            16,
            Some(fission_render::Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            }),
        )
        .map_err(|error| anyhow::anyhow!("webgpu Vello preflight submission failed: {error}"))?;

    const BYTES_PER_ROW: u32 = 256;
    const HEIGHT: u32 = 16;
    let readback = device_handle.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Fission WebGPU Vello preflight readback"),
        size: u64::from(BYTES_PER_ROW * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device_handle
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Fission WebGPU Vello preflight readback encoder"),
            });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(BYTES_PER_ROW),
                rows_per_image: Some(HEIGHT),
            },
        },
        wgpu::Extent3d {
            width: 16,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    device_handle.queue.submit(Some(encoder.finish()));

    // Some browser WebGPU implementations do not complete a MAP_READ request until the
    // submission which wrote the buffer has completed. The screenshot path uses this same
    // queue fence before mapping its readback buffer; keep renderer startup on that path too.
    let queue = device_handle.queue.clone();
    let work_done = js_sys::Promise::new(&mut |resolve, _reject| {
        let resolve = resolve.clone();
        queue.on_submitted_work_done(move || {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        });
    });
    wasm_bindgen_futures::JsFuture::from(work_done)
        .await
        .map_err(|error| {
            anyhow::anyhow!("webgpu Vello preflight queue completion failed: {error:?}")
        })?;

    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let resolve = resolve.clone();
        let reject = reject.clone();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| match result {
                Ok(()) => {
                    let _ = resolve.call0(&JsValue::UNDEFINED);
                }
                Err(error) => {
                    let _ =
                        reject.call1(&JsValue::UNDEFINED, &JsValue::from_str(&error.to_string()));
                }
            });
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|error| anyhow::anyhow!("webgpu Vello preflight readback failed: {error:?}"))?;

    let mapped = readback.slice(..).get_mapped_range();
    let mut non_black = 0_u32;
    let mut non_transparent = 0_u32;
    for row in mapped
        .chunks_exact(BYTES_PER_ROW as usize)
        .take(HEIGHT as usize)
    {
        for pixel in row[..16 * 4].chunks_exact(4) {
            non_black = non_black.saturating_add(u32::from(pixel[..3] != [0, 0, 0]));
            non_transparent = non_transparent.saturating_add(u32::from(pixel[3] != 0));
        }
    }
    drop(mapped);
    readback.unmap();

    if non_black == 0 || non_transparent == 0 {
        return Err(anyhow::anyhow!(
            "webgpu Vello preflight produced an empty texture (non_black={non_black}, non_transparent={non_transparent})"
        ));
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn publish_web_renderer_report(report: &RendererReport) {
    let line = report.concise_line();
    web_sys::console::info_1(&wasm_bindgen::JsValue::from_str(&format!(
        "fission-shell-winit: {line}"
    )));
    set_web_global_json("__FISSION_RENDERER_INFO", report);
}

#[cfg(target_arch = "wasm32")]
#[derive(serde::Serialize)]
struct WebFramePerf<'a> {
    renderer: &'a str,
    total_ms: f64,
}

#[cfg(target_arch = "wasm32")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WebFrameStagePerf<'a> {
    renderer: &'a str,
    update_ms: f64,
    build_ms: f64,
    layout_ms: f64,
    post_layout_ms: f64,
    focus_reconcile_ms: f64,
    runtime_post_layout_ms: f64,
    scrollbar_update_ms: f64,
    accessibility_update_ms: f64,
    prepare_ms: f64,
    render_present_ms: f64,
    surface_acquire_ms: f64,
    surface_blit_ms: f64,
    surface_submit_ms: f64,
    screenshot_ms: f64,
    surface_present_ms: f64,
    software_render_ms: f64,
    software_scene_recording_ms: f64,
    software_rasterization_ms: f64,
    software_output_copy_ms: f64,
    canvas_upload_ms: f64,
    total_ms: f64,
    rebuilt: bool,
    nodes: u32,
    layout_updates: u32,
    paint_hits: u32,
    paint_misses: u32,
}

#[cfg(target_arch = "wasm32")]
#[derive(serde::Serialize)]
struct WebInputLatency<'a> {
    renderer: &'a str,
    latency_ms: f64,
}

#[cfg(target_arch = "wasm32")]
fn publish_web_frame_perf(renderer: &str, total_ms: f64, rendered_frames: u64) {
    let perf = WebFramePerf { renderer, total_ms };
    append_web_perf_sample("frames", total_ms);
    diag::emit(
        diag::DiagCategory::Frame,
        diag::DiagLevel::Debug,
        diag::DiagEventKind::FramePerformance {
            renderer: renderer.to_string(),
            total_ms,
        },
    );
    set_web_global_json("__FISSION_LAST_FRAME_PERF", &perf);
    set_web_global_json("__FISSION_RENDERED_FRAME_COUNT", &rendered_frames);
}

#[cfg(target_arch = "wasm32")]
fn publish_web_frame_stage_perf(perf: &WebFrameStagePerf<'_>) {
    diag::emit(
        diag::DiagCategory::Frame,
        diag::DiagLevel::Debug,
        diag::DiagEventKind::FrameStagePerformance {
            renderer: perf.renderer.to_string(),
            update_ms: perf.update_ms,
            build_ms: perf.build_ms,
            layout_ms: perf.layout_ms,
            post_layout_ms: perf.post_layout_ms,
            focus_reconcile_ms: perf.focus_reconcile_ms,
            runtime_post_layout_ms: perf.runtime_post_layout_ms,
            scrollbar_update_ms: perf.scrollbar_update_ms,
            accessibility_update_ms: perf.accessibility_update_ms,
            prepare_ms: perf.prepare_ms,
            render_present_ms: perf.render_present_ms,
            surface_acquire_ms: perf.surface_acquire_ms,
            surface_blit_ms: perf.surface_blit_ms,
            surface_submit_ms: perf.surface_submit_ms,
            screenshot_ms: perf.screenshot_ms,
            surface_present_ms: perf.surface_present_ms,
            software_render_ms: perf.software_render_ms,
            software_scene_recording_ms: perf.software_scene_recording_ms,
            software_rasterization_ms: perf.software_rasterization_ms,
            software_output_copy_ms: perf.software_output_copy_ms,
            software_upload_ms: perf.canvas_upload_ms,
            total_ms: perf.total_ms,
            rebuilt: perf.rebuilt,
            nodes: perf.nodes,
            layout_updates: perf.layout_updates,
            paint_hits: perf.paint_hits,
            paint_misses: perf.paint_misses,
        },
    );
    set_web_global_json("__FISSION_LAST_FRAME_STAGE_PERF", perf);
}

fn publish_input_latency(renderer: &str, latency_ms: f64) {
    diag::emit(
        diag::DiagCategory::Input,
        diag::DiagLevel::Debug,
        diag::DiagEventKind::InputLatency {
            renderer: renderer.to_string(),
            latency_ms,
        },
    );
}

#[cfg(target_arch = "wasm32")]
fn publish_web_input_latency(renderer: &str, latency_ms: f64) {
    let latency = WebInputLatency {
        renderer,
        latency_ms,
    };
    append_web_perf_sample("inputLatencies", latency_ms);
    publish_input_latency(renderer, latency_ms);
    set_web_global_json("__FISSION_LAST_INPUT_LATENCY", &latency);
}

#[cfg(target_arch = "wasm32")]
fn set_web_global_json<T: serde::Serialize>(name: &str, value: &T) {
    let Ok(json) = serde_json::to_string(value) else {
        return;
    };
    let Ok(js_value) = js_sys::JSON::parse(&json) else {
        return;
    };
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &wasm_bindgen::JsValue::from_str(name),
        &js_value,
    );
}

#[cfg(target_arch = "wasm32")]
fn append_web_perf_sample(name: &str, value: f64) {
    let global = js_sys::global();
    let key = wasm_bindgen::JsValue::from_str("__FISSION_PERF");
    let perf = js_sys::Reflect::get(&global, &key)
        .ok()
        .filter(|value| value.is_object())
        .unwrap_or_else(|| {
            let object = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&global, &key, &object);
            object.into()
        });
    let sample_key = wasm_bindgen::JsValue::from_str(name);
    let samples = js_sys::Reflect::get(&perf, &sample_key)
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Array>().ok())
        .unwrap_or_else(|| {
            let array = js_sys::Array::new();
            let _ = js_sys::Reflect::set(&perf, &sample_key, &array);
            array
        });
    samples.push(&wasm_bindgen::JsValue::from_f64(value));
    while samples.length() > 240 {
        samples.shift();
    }
}

#[cfg(target_arch = "wasm32")]
fn web_bool_global(name: &str) -> bool {
    js_sys::Reflect::get(&js_sys::global(), &wasm_bindgen::JsValue::from_str(name))
        .ok()
        .and_then(|value| {
            value.as_bool().or_else(|| {
                value
                    .as_string()
                    .map(|s| matches!(s.as_str(), "1" | "true" | "yes"))
            })
        })
        .unwrap_or(false)
}

#[cfg(any(target_arch = "wasm32", test))]
fn classify_web_text_value(
    input_type: &str,
) -> (fission_core::TextEditSource, fission_core::TextValuePhase) {
    use fission_core::{TextEditSource, TextValuePhase};

    let source = match input_type {
        "insertReplacementText" => TextEditSource::Autocorrect,
        "insertFromPaste" | "deleteByCut" => TextEditSource::Clipboard,
        "insertFromAutoFill" => TextEditSource::Autofill,
        "insertFromDictation" => TextEditSource::Dictation,
        "insertFromHandwriting" => TextEditSource::Handwriting,
        "insertFromComposition" => TextEditSource::Ime,
        _ => TextEditSource::Keyboard,
    };
    let phase = if input_type == "insertFromComposition" {
        TextValuePhase::CompositionCommitted
    } else {
        TextValuePhase::Committed
    };
    (source, phase)
}

#[cfg(target_arch = "wasm32")]
fn canvas_for_mount_selector(selector: &str) -> anyhow::Result<web_sys::HtmlCanvasElement> {
    use wasm_bindgen::JsCast;

    let window =
        web_sys::window().ok_or_else(|| anyhow::anyhow!("browser window is not available"))?;
    let document = window
        .document()
        .ok_or_else(|| anyhow::anyhow!("browser document is not available"))?;
    let element = document
        .query_selector(selector)
        .map_err(|error| {
            anyhow::anyhow!(
                "invalid web mount selector `{}`: {}",
                selector,
                js_error_to_string(error)
            )
        })?
        .ok_or_else(|| {
            anyhow::anyhow!(
                "web mount selector `{}` did not match any element",
                selector
            )
        })?;

    if let Ok(canvas) = element.clone().dyn_into::<web_sys::HtmlCanvasElement>() {
        apply_web_canvas_style(&canvas)?;
        return Ok(canvas);
    }

    let canvas = document
        .create_element("canvas")
        .map_err(|error| {
            anyhow::anyhow!("failed to create web canvas: {}", js_error_to_string(error))
        })?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| anyhow::anyhow!("browser created a non-canvas element for `<canvas>`"))?;
    element.append_child(&canvas).map_err(|error| {
        anyhow::anyhow!(
            "failed to append web canvas to `{}`: {}",
            selector,
            js_error_to_string(error)
        )
    })?;
    apply_web_canvas_style(&canvas)?;
    Ok(canvas)
}

#[cfg(target_arch = "wasm32")]
fn apply_web_canvas_style(canvas: &web_sys::HtmlCanvasElement) -> anyhow::Result<()> {
    let existing = canvas.get_attribute("style").unwrap_or_default();
    let suffix = "display:block;width:100%;height:100%;border:0;outline:none;user-select:none;-webkit-user-drag:none;touch-action:none;-webkit-tap-highlight-color:transparent;";
    let style = if existing.trim().is_empty() {
        suffix.to_string()
    } else {
        format!("{existing};{suffix}")
    };
    canvas.set_attribute("style", &style).map_err(|error| {
        anyhow::anyhow!("failed to style web canvas: {}", js_error_to_string(error))
    })?;
    Ok(())
}

trait PlatformWindow {
    fn active_window(&self) -> Option<&Window>;
    fn active_window_arc(&self) -> Option<Arc<Window>>;

    fn active_window_id(&self) -> Option<WindowId> {
        self.active_window().map(Window::id)
    }
}

#[cfg(target_os = "android")]
type ActivePlatformWindow = Option<Arc<Window>>;
#[cfg(not(target_os = "android"))]
type ActivePlatformWindow = Arc<Window>;

#[cfg(target_os = "android")]
impl PlatformWindow for Option<Arc<Window>> {
    fn active_window(&self) -> Option<&Window> {
        self.as_deref()
    }

    fn active_window_arc(&self) -> Option<Arc<Window>> {
        self.clone()
    }
}

#[cfg(not(target_os = "android"))]
impl PlatformWindow for Arc<Window> {
    fn active_window(&self) -> Option<&Window> {
        Some(self)
    }

    fn active_window_arc(&self) -> Option<Arc<Window>> {
        Some(self.clone())
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
#[derive(Default)]
struct EventLoopControlFlowAccumulator {
    poll: bool,
    wake_at: Option<Instant>,
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
impl EventLoopControlFlowAccumulator {
    fn record(&mut self, flow: ControlFlow) {
        match flow {
            ControlFlow::Poll => self.poll = true,
            ControlFlow::Wait => {}
            ControlFlow::WaitUntil(wake_at) => {
                self.wake_at = Some(self.wake_at.map_or(wake_at, |current| current.min(wake_at)));
            }
        }
    }

    fn into_control_flow(self) -> ControlFlow {
        if self.poll {
            ControlFlow::Poll
        } else if let Some(wake_at) = self.wake_at {
            ControlFlow::WaitUntil(wake_at)
        } else {
            ControlFlow::Wait
        }
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
std::thread_local! {
    static EVENT_LOOP_CONTROL_FLOW: std::cell::RefCell<
        Option<Arc<Mutex<EventLoopControlFlowAccumulator>>>
    > = std::cell::RefCell::new(None);
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
struct EventLoopControlFlowGuard {
    previous: Option<Arc<Mutex<EventLoopControlFlowAccumulator>>>,
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
impl EventLoopControlFlowGuard {
    fn install(accumulator: Arc<Mutex<EventLoopControlFlowAccumulator>>) -> Self {
        let previous = EVENT_LOOP_CONTROL_FLOW.with(|current| current.replace(Some(accumulator)));
        Self { previous }
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
impl Drop for EventLoopControlFlowGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        EVENT_LOOP_CONTROL_FLOW.with(|current| {
            current.replace(previous);
        });
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
fn request_event_loop_control_flow(elwt: &EventLoopWindowTarget, flow: ControlFlow) {
    let accumulator = EVENT_LOOP_CONTROL_FLOW.with(|current| current.borrow().clone());
    if let Some(accumulator) = accumulator {
        match accumulator.lock() {
            Ok(mut accumulator) => accumulator.record(flow),
            Err(_) => elwt.set_control_flow(flow),
        }
    } else {
        elwt.set_control_flow(flow);
    }
}

#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
fn request_event_loop_control_flow(elwt: &EventLoopWindowTarget, flow: ControlFlow) {
    elwt.set_control_flow(flow);
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
fn apply_accumulated_control_flow(
    elwt: &EventLoopWindowTarget,
    accumulator: &Arc<Mutex<EventLoopControlFlowAccumulator>>,
) {
    let flow = accumulator
        .lock()
        .map(|mut accumulator| std::mem::take(&mut *accumulator).into_control_flow())
        .unwrap_or(ControlFlow::Wait);
    elwt.set_control_flow(flow);
}

fn request_redraw_once(window: &Window, frame_schedule: &mut FrameScheduleState) -> bool {
    if !frame_schedule.mark_redraw_scheduled() {
        return false;
    }

    #[cfg(target_arch = "wasm32")]
    if let Some(web_redraw) = frame_schedule.web_redraw.as_ref() {
        if let Err(error) = web_redraw.request() {
            eprintln!("failed to request Web animation frame: {error}");
            let _ = frame_schedule.redraw_started();
        } else {
            return true;
        }
    }

    // Native platforms use winit's redraw dispatch. Web schedules a single
    // owned animation frame so redraws yield to browser tasks and LiveTest CDP
    // commands instead of chaining microtask user events.
    window.request_redraw();
    frame_schedule.redraw_scheduled = true;
    true
}

fn request_capture_redraw_once(window: &Window, frame_schedule: &mut FrameScheduleState) -> bool {
    let scheduled = request_redraw_once(window, frame_schedule);
    #[cfg(target_arch = "wasm32")]
    frame_schedule.request_capture_fallback();
    scheduled
}

#[cfg(any(test, target_arch = "wasm32"))]
fn prepare_capture_redraw(redraw_pending: &mut bool, frame_schedule: &mut FrameScheduleState) {
    let _ = frame_schedule.redraw_started();
    *redraw_pending = false;
}

fn request_redraw_throttled(
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_schedule: &mut FrameScheduleState,
) {
    let now = Instant::now();
    match frame_schedule.redraw_timing(now, *last_redraw_at, min_frame) {
        RedrawRequestTiming::AlreadyScheduled => {
            *redraw_pending = false;
            record_web_test_diagnostic(366, 2);
        }
        RedrawRequestTiming::Ready => {
            *last_redraw_at = now;
            *redraw_pending = false;
            request_redraw_once(window, frame_schedule);
            record_web_test_diagnostic(366, 1);
        }
        RedrawRequestTiming::DeferredUntil(next) => {
            *redraw_pending = true;
            request_event_loop_control_flow(elwt, ControlFlow::WaitUntil(next));
            record_web_test_diagnostic(366, 0);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedrawRequestTiming {
    AlreadyScheduled,
    Ready,
    DeferredUntil(Instant),
}

fn frame_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("FISSION_FRAME_TRACE")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false)
    })
}

#[derive(Default)]
struct FrameScheduleState {
    enabled: bool,
    redraw_reasons: Vec<String>,
    redraw_scheduled: bool,
    redraw_requested_at: Option<Instant>,
    #[cfg(target_arch = "wasm32")]
    web_redraw: Option<WebRedrawScheduler>,
}

#[cfg(target_arch = "wasm32")]
struct WebRedrawScheduler {
    window: web_sys::Window,
    callback: wasm_bindgen::closure::Closure<dyn FnMut(f64)>,
    fallback_callback: wasm_bindgen::closure::Closure<dyn FnMut()>,
    handle: Rc<Cell<Option<i32>>>,
    fallback_handle: Rc<Cell<Option<i32>>>,
    scheduled: Rc<Cell<bool>>,
}

#[cfg(target_arch = "wasm32")]
impl WebRedrawScheduler {
    fn new(proxy: EventLoopProxy<TestEvent>) -> anyhow::Result<Self> {
        use wasm_bindgen::JsCast;

        let window =
            web_sys::window().ok_or_else(|| anyhow::anyhow!("browser window is unavailable"))?;
        let handle = Rc::new(Cell::new(None));
        let fallback_handle = Rc::new(Cell::new(None));
        let scheduled = Rc::new(Cell::new(false));
        let callback_handle = handle.clone();
        let callback_fallback_handle = fallback_handle.clone();
        let callback_scheduled = scheduled.clone();
        let callback_window = window.clone();
        let callback_proxy = proxy.clone();
        let callback = wasm_bindgen::closure::Closure::wrap(Box::new(move |_timestamp: f64| {
            if !callback_scheduled.replace(false) {
                return;
            }
            callback_handle.set(None);
            if let Some(fallback_handle) = callback_fallback_handle.take() {
                let _ = callback_window.clear_timeout_with_handle(fallback_handle);
            }
            record_web_test_diagnostic(438, 1);
            let _ = callback_proxy.send_event(TestEvent::WebRedrawFrame);
        }) as Box<dyn FnMut(f64)>);
        let fallback_window = window.clone();
        let fallback_handle_for_callback = fallback_handle.clone();
        let fallback_raf_handle = handle.clone();
        let fallback_scheduled = scheduled.clone();
        let fallback_callback = wasm_bindgen::closure::Closure::wrap(Box::new(move || {
            if !fallback_scheduled.replace(false) {
                return;
            }
            fallback_handle_for_callback.set(None);
            if let Some(handle) = fallback_raf_handle.take() {
                let _ = fallback_window.cancel_animation_frame(handle);
            }
            record_web_test_diagnostic(485, 1);
            // A LiveTest capture must not wait indefinitely for a paused or
            // starved animation-frame callback. This event enters the same
            // redraw path as the regular RAF callback.
            let sent = proxy.send_event(TestEvent::HeadlessFrame).is_ok();
            record_web_test_diagnostic(491, u32::from(sent));
        })
            as Box<dyn FnMut()>);

        Ok(Self {
            window,
            callback,
            fallback_callback,
            handle,
            fallback_handle,
            scheduled,
        })
    }

    fn request(&self) -> Result<(), String> {
        use wasm_bindgen::JsCast;

        if self.scheduled.replace(true) {
            return Ok(());
        }
        let handle = match self
            .window
            .request_animation_frame(self.callback.as_ref().unchecked_ref())
        {
            Ok(handle) => handle,
            Err(error) => {
                self.scheduled.set(false);
                return Err(js_error_to_string(error));
            }
        };
        self.handle.set(Some(handle));
        Ok(())
    }

    fn request_fallback(&self, delay_ms: i32) -> Result<(), String> {
        use wasm_bindgen::JsCast;

        if !self.scheduled.get() || self.fallback_handle.get().is_some() {
            return Ok(());
        }
        let handle = self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                self.fallback_callback.as_ref().unchecked_ref(),
                delay_ms,
            )
            .map_err(js_error_to_string)?;
        self.fallback_handle.set(Some(handle));
        Ok(())
    }

    fn cancel(&self) {
        self.scheduled.set(false);
        if let Some(handle) = self.handle.take() {
            let _ = self.window.cancel_animation_frame(handle);
        }
        if let Some(handle) = self.fallback_handle.take() {
            let _ = self.window.clear_timeout_with_handle(handle);
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebRedrawScheduler {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl FrameScheduleState {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            redraw_reasons: Vec::new(),
            redraw_scheduled: false,
            redraw_requested_at: None,
            #[cfg(target_arch = "wasm32")]
            web_redraw: None,
        }
    }

    fn mark_redraw_scheduled(&mut self) -> bool {
        self.mark_redraw_scheduled_at(Instant::now())
    }

    fn mark_redraw_scheduled_at(&mut self, requested_at: Instant) -> bool {
        if self.redraw_scheduled {
            return false;
        }
        self.redraw_scheduled = true;
        self.redraw_requested_at = Some(requested_at);
        true
    }

    fn request_redraw(&mut self, request: impl FnOnce()) -> bool {
        if !self.mark_redraw_scheduled() {
            return false;
        }

        // Keep one redraw request outstanding until RedrawRequested so bursts
        // of input and LiveTest events do not queue redundant frames.
        request();
        true
    }

    fn redraw_started(&mut self) -> Option<Duration> {
        self.redraw_started_at(Instant::now())
    }

    fn redraw_started_at(&mut self, now: Instant) -> Option<Duration> {
        let request_to_redraw = self
            .redraw_requested_at
            .take()
            .map(|requested_at| now.duration_since(requested_at));
        #[cfg(target_arch = "wasm32")]
        if let Some(web_redraw) = self.web_redraw.as_ref() {
            web_redraw.cancel();
        }
        self.redraw_scheduled = false;
        request_to_redraw
    }

    #[cfg(target_arch = "wasm32")]
    fn install_web_redraw_scheduler(
        &mut self,
        proxy: EventLoopProxy<TestEvent>,
    ) -> anyhow::Result<()> {
        self.web_redraw = Some(WebRedrawScheduler::new(proxy)?);
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn request_capture_fallback(&self) {
        if let Some(web_redraw) = self.web_redraw.as_ref() {
            if let Err(error) = web_redraw.request_fallback(250) {
                eprintln!("failed to schedule Web capture redraw fallback: {error}");
            }
        }
    }

    fn redraw_timing(
        &self,
        now: Instant,
        last_redraw_at: Instant,
        min_frame: Duration,
    ) -> RedrawRequestTiming {
        if self.redraw_scheduled {
            RedrawRequestTiming::AlreadyScheduled
        } else {
            let next = last_redraw_at + min_frame;
            if now >= next {
                RedrawRequestTiming::Ready
            } else {
                RedrawRequestTiming::DeferredUntil(next)
            }
        }
    }

    fn wait_for_redraw_or_deadline(&self, deadline: Instant) -> ControlFlow {
        record_web_test_diagnostic(473, u32::from(self.redraw_scheduled));
        if self.redraw_scheduled {
            ControlFlow::Wait
        } else {
            ControlFlow::WaitUntil(deadline)
        }
    }

    fn note_redraw_reason(&mut self, reason: impl Into<String>) {
        if !self.enabled {
            return;
        }
        let reason = reason.into();
        if !self
            .redraw_reasons
            .iter()
            .any(|existing| existing == &reason)
        {
            self.redraw_reasons.push(reason);
        }
    }

    fn take_redraw_reasons(&mut self) -> Vec<String> {
        if !self.enabled {
            return Vec::new();
        }
        std::mem::take(&mut self.redraw_reasons)
    }

    fn emit(
        &self,
        phase: &str,
        frame: u64,
        active_animation_keys: &[String],
        invalidations: InvalidationSet,
        reasons: &[String],
        detail: &str,
    ) {
        if !self.enabled {
            return;
        }
        let active = if active_animation_keys.is_empty() {
            "none".to_string()
        } else {
            active_animation_keys.join(",")
        };
        let reasons = if reasons.is_empty() {
            "none".to_string()
        } else {
            reasons.join(",")
        };
        eprintln!(
            "[frame-trace] phase={} frame={} invalidation={} active=[{}] reasons=[{}] {}",
            phase,
            frame,
            invalidations.labels().join("+"),
            active,
            reasons,
            detail,
        );
    }
}

fn request_redraw_logged(
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    reason: &str,
) {
    frame_trace.note_redraw_reason(reason);
    request_redraw_throttled(
        window,
        elwt,
        last_redraw_at,
        min_frame,
        redraw_pending,
        frame_trace,
    );
}

fn apply_authoritative_resize(
    window: &Window,
    elwt: &EventLoopWindowTarget,
    next_viewport: WindowViewportState,
    pending_resize: &mut Option<WindowViewportState>,
    resize_needs_settled_frame: &mut bool,
    pending_capture_settle: &mut bool,
    pending_screenshot_path: Option<&str>,
    live_resize: &mut LiveResizeController,
    invalidations: &mut InvalidationSet,
    last_redraw_at: &mut Instant,
    resize_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    reason: &str,
) {
    *pending_resize = Some(next_viewport);
    *resize_needs_settled_frame = true;
    if pending_screenshot_path.is_some() {
        *pending_capture_settle = true;
    }
    live_resize.note_resize(Instant::now());
    invalidations.mark_composite();
    request_redraw_logged(
        window,
        elwt,
        last_redraw_at,
        resize_frame,
        redraw_pending,
        frame_trace,
        reason,
    );
}

fn active_animation_keys(runtime: &Runtime) -> Vec<String> {
    let mut keys = runtime
        .runtime_state
        .motion
        .active
        .iter()
        .map(|((target, property), anim)| {
            let repeat = if anim.repeat { "repeat" } else { "finite" };
            format!("{}:{:?}:{}", target.as_u128(), property, repeat)
        })
        .collect::<Vec<_>>();
    keys.sort();
    keys
}

fn repeating_animation_redraw_interval(
    animation_map: &fission_core::MotionStateMap,
    default_repeat_frame: Duration,
) -> Option<Duration> {
    animation_map
        .active
        .values()
        .filter(|anim| anim.repeat)
        .map(|anim| {
            anim.frame_interval_ms
                .filter(|ms| *ms > 0)
                .map(Duration::from_millis)
                .unwrap_or(default_repeat_frame)
        })
        .min()
}

fn animation_redraw_interval(
    has_finite_animation: bool,
    repeat_animation_frame: Option<Duration>,
    has_playing_video: bool,
    min_frame: Duration,
) -> Option<Duration> {
    if has_finite_animation || has_playing_video {
        Some(min_frame)
    } else if let Some(repeat_frame) = repeat_animation_frame {
        Some(repeat_frame)
    } else {
        None
    }
}

#[cfg(any(all(target_arch = "wasm32", fission_web_test_control), test))]
fn web_live_test_event_loop_wait_until(now: Instant) -> ControlFlow {
    ControlFlow::WaitUntil(now + Duration::from_millis(16))
}

fn runtime_timer_wake_at(runtime: &Runtime, last_frame_time: Instant) -> Option<Instant> {
    runtime.next_timer_deadline().map(|deadline| {
        runtime_clock_deadline_wake_at(last_frame_time, runtime.clock().current_time(), deadline)
    })
}

fn runtime_clock_deadline_wake_at(
    last_frame_time: Instant,
    current_time: fission_core::CurrentTime,
    deadline: fission_core::CurrentTime,
) -> Instant {
    last_frame_time + Duration::from_millis(deadline.saturating_sub(current_time))
}

fn earliest_wake_at(
    base: Instant,
    candidates: impl IntoIterator<Item = Option<Instant>>,
) -> Instant {
    candidates
        .into_iter()
        .flatten()
        .fold(base, |wake_at, candidate| wake_at.min(candidate))
}

fn pending_work_redraw_interval(
    invalidations: InvalidationSet,
    pending_resize: bool,
    min_frame: Duration,
    resize_frame: Duration,
) -> Duration {
    if pending_resize && !invalidations.build && !invalidations.paint && !invalidations.composite {
        resize_frame
    } else {
        min_frame
    }
}

fn text_input_blink_enabled(
    override_setting: Option<&str>,
    software_renderer_active: bool,
) -> bool {
    override_setting
        .map(|value| !matches!(value.to_ascii_lowercase().as_str(), "0" | "false" | "no"))
        .unwrap_or(!software_renderer_active)
}

#[derive(Clone, Copy, Default)]
struct TestPumpState {
    has_current_frame: bool,
    invalidations: InvalidationSet,
    resize_unsettled: bool,
    capture_settle_pending: bool,
    redraw_pending: bool,
    active_animation: bool,
    playing_video: bool,
    has_dynamic_surfaces: bool,
    pending_effects: bool,
    pending_screenshot: bool,
    pending_image_cache: bool,
}

fn test_pump_can_ack_current_frame(state: TestPumpState) -> bool {
    state.has_current_frame
        && !state.invalidations.any()
        && !state.resize_unsettled
        && !state.capture_settle_pending
        && !state.redraw_pending
        && !state.active_animation
        && !state.playing_video
        && !state.has_dynamic_surfaces
        && !state.pending_effects
        && !state.pending_screenshot
        && !state.pending_image_cache
}

fn resize_is_unsettled(pending_resize: bool, needs_settled_frame: bool, live_resize: bool) -> bool {
    pending_resize || needs_settled_frame || live_resize
}

fn resolve_build_viewport(
    last_built_viewport: Option<LayoutSize>,
    target_viewport: LayoutSize,
    has_prev_ir: bool,
    invalidations: &mut InvalidationSet,
) -> LayoutSize {
    let built_viewport = last_built_viewport.unwrap_or(target_viewport);
    if built_viewport != target_viewport {
        // Viewport-sensitive build output must stay aligned with the layout viewport.
        invalidations.mark_build();
    }

    if invalidations.build || !has_prev_ir || last_built_viewport.is_none() {
        target_viewport
    } else {
        built_viewport
    }
}

#[derive(Debug)]
struct LiveResizeController {
    active_until: Option<Instant>,
    settle_delay: Duration,
}

impl LiveResizeController {
    fn new(settle_delay: Duration) -> Self {
        Self {
            active_until: None,
            settle_delay,
        }
    }

    fn note_resize(&mut self, now: Instant) {
        self.active_until = Some(now + self.settle_delay);
    }

    fn is_live(&self, now: Instant) -> bool {
        self.active_until
            .map(|deadline| now < deadline)
            .unwrap_or(false)
    }
}

/// Drain pending effects from the runtime, delegating capability work to the
/// async registry and runtime-control effects to the shell/runtime boundary.
///
/// Returns `true` if any synchronous callback was dispatched (caller should redraw).
fn process_pending_effects(
    runtime: &mut Runtime,
    effect_tx: &mpsc::Sender<AsyncMessage>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
) -> bool {
    let pending = std::mem::take(&mut runtime.pending_effects);
    if pending.is_empty() {
        return false;
    }

    let mut dispatched_callback = false;
    let wake = {
        let proxy = Arc::new(Mutex::new(event_proxy.clone()));
        Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                send_wake_event(&proxy);
            }
        })
    };

    for env in pending {
        match env.effect {
            Effect::Runtime(ref runtime_effect) => {
                diag::emit(
                    diag::DiagCategory::Input,
                    diag::DiagLevel::Debug,
                    diag::DiagEventKind::InputEvent {
                        kind: format!("runtime_effect:{:?}", runtime_effect),
                        target: None,
                        position: None,
                    },
                );
                if runtime.queue_runtime_effect(runtime_effect.clone()) {
                    for req_id in runtime.take_pending_job_cancellations() {
                        async_registry.cancel_job(req_id);
                    }
                    dispatched_callback = true;
                    (wake)();
                }
            }
            Effect::Capability(capability) => match capability {
                CapabilityInvocationPayload::Operation(op) => {
                    if !async_registry.spawn_capability(
                        &op.capability_name,
                        env.req_id,
                        op.request,
                        env.on_ok.clone(),
                        env.on_err.clone(),
                        env.resource.clone(),
                        effect_tx,
                        wake.clone(),
                    ) {
                        let _ = effect_tx.send(AsyncMessage::CapabilityErr {
                            capability_name: op.capability_name,
                            req_id: env.req_id,
                            payload: None,
                            on_err: env.on_err.clone(),
                            message: Some(
                                "no async operation capability handler registered".into(),
                            ),
                            resource: env.resource.clone(),
                        });
                        (wake)();
                    }
                }
            },
            Effect::Job(job) => {
                if !async_registry.spawn_job(
                    &job.job_name,
                    job.inline,
                    env.req_id,
                    job.payload,
                    env.on_ok.clone(),
                    env.on_err.clone(),
                    env.resource.clone(),
                    effect_tx,
                    wake.clone(),
                ) {
                    let _ = effect_tx.send(AsyncMessage::JobErr {
                        job_name: job.job_name,
                        req_id: env.req_id,
                        payload: None,
                        on_err: env.on_err.clone(),
                        message: Some("no async job handler registered".into()),
                        resource: env.resource.clone(),
                    });
                    (wake)();
                }
            }
            Effect::StartService(start) => {
                let key = (start.service_name.clone(), start.slot_key.clone());
                if let Some(previous) = active_services.remove(&key) {
                    let _ = previous
                        .runtime
                        .control_tx
                        .send(ServiceControlMessage::Stop);
                }

                let instance_id = *next_service_instance_id;
                *next_service_instance_id = next_service_instance_id.saturating_add(1);
                let bindings = env.service_bindings.clone().unwrap_or_default();
                service_bindings.insert(
                    (
                        start.service_name.clone(),
                        start.slot_key.clone(),
                        instance_id,
                    ),
                    bindings,
                );

                match async_registry.spawn_service(
                    &start.service_name,
                    &start.slot_key,
                    instance_id,
                    start.config,
                    env.resource.clone(),
                    effect_tx,
                    wake.clone(),
                ) {
                    Some(handle) => {
                        active_services.insert(key, ActiveServiceHandle { runtime: handle });
                    }
                    None => {
                        let _ = service_bindings.remove(&(
                            start.service_name.clone(),
                            start.slot_key.clone(),
                            instance_id,
                        ));
                        let _ = effect_tx.send(AsyncMessage::ServiceStartFailed {
                            service_name: start.service_name,
                            slot_key: start.slot_key,
                            instance_id,
                            payload: None,
                            message: Some("no async service handler registered".into()),
                            resource: env.resource.clone(),
                        });
                        (wake)();
                    }
                }
            }
            Effect::ServiceCommand(command) => {
                let key = (command.service_name.clone(), command.slot_key.clone());
                if let Some(handle) = active_services.get(&key) {
                    let _ = handle
                        .runtime
                        .control_tx
                        .send(ServiceControlMessage::Command {
                            req_id: env.req_id,
                            payload: command.payload,
                            on_ok: env.on_ok.clone(),
                            on_err: env.on_err.clone(),
                        });
                } else {
                    let _ = effect_tx.send(AsyncMessage::ServiceCommandErr {
                        service_name: command.service_name,
                        slot_key: command.slot_key,
                        instance_id: 0,
                        req_id: env.req_id,
                        payload: None,
                        on_err: env.on_err.clone(),
                        message: Some("service is not running".into()),
                        resource: env.resource.clone(),
                    });
                    (wake)();
                }
            }
            Effect::StopService(stop) => {
                let key = (stop.service_name.clone(), stop.slot_key.clone());
                if let Some(handle) = active_services.remove(&key) {
                    let _ = handle.runtime.control_tx.send(ServiceControlMessage::Stop);
                }
            }
        }
    }

    dispatched_callback
}

/// Drain completed background effect results from the channel and dispatch
/// their continuations on the main thread.
///
/// Returns `true` if any continuation was dispatched (caller should redraw).
fn drain_effect_results(
    runtime: &mut Runtime,
    effect_rx: &mpsc::Receiver<AsyncMessage>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
) -> bool {
    let mut dispatched = false;

    while let Ok(message) = effect_rx.try_recv() {
        match message {
            AsyncMessage::JobOk {
                job_name,
                req_id,
                payload,
                on_ok,
                resource,
            } => {
                if async_registry.finish_job(req_id) {
                    continue;
                }
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                if let Some(action) = on_ok {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobOk {
                            job_name,
                            req_id,
                            payload,
                        },
                    );
                    dispatched = true;
                }
            }
            AsyncMessage::JobErr {
                job_name,
                req_id,
                payload,
                on_err,
                message,
                resource,
            } => {
                if async_registry.finish_job(req_id) {
                    continue;
                }
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                if let Some(action) = on_err {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobErr {
                            job_name,
                            req_id,
                            payload,
                            message,
                        },
                    );
                    dispatched = true;
                }
            }
            AsyncMessage::ServiceStarted {
                service_name,
                slot_key,
                instance_id,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                let Some(current) = active_services.get(&key) else {
                    continue;
                };
                if current.runtime.instance_id != instance_id {
                    continue;
                }
                if let Some(bindings) =
                    service_bindings.get(&(service_name.clone(), slot_key.clone(), instance_id))
                {
                    if let Some(action) = bindings.on_started.clone() {
                        let _ = runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &ActionInput::ServiceStarted {
                                service_name,
                                slot_key,
                                instance_id,
                            },
                        );
                        dispatched = true;
                    }
                }
            }
            AsyncMessage::ServiceStartFailed {
                service_name,
                slot_key,
                instance_id,
                payload,
                message,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        service_bindings.remove(&(service_name, slot_key, instance_id));
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                let should_dispatch = active_services
                    .get(&key)
                    .map(|current| current.runtime.instance_id == instance_id)
                    .unwrap_or(true);
                active_services.remove(&key);
                let bindings =
                    service_bindings.remove(&(service_name.clone(), slot_key.clone(), instance_id));
                if should_dispatch {
                    if let Some(action) = bindings.and_then(|bindings| bindings.on_start_failed) {
                        let _ = runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &ActionInput::ServiceStartFailed {
                                service_name,
                                slot_key,
                                payload,
                                message,
                            },
                        );
                        dispatched = true;
                    }
                }
            }
            AsyncMessage::ServiceEvent {
                service_name,
                slot_key,
                instance_id,
                payload,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                let Some(current) = active_services.get(&key) else {
                    continue;
                };
                if current.runtime.instance_id != instance_id {
                    continue;
                }
                if let Some(bindings) =
                    service_bindings.get(&(service_name.clone(), slot_key.clone(), instance_id))
                {
                    if let Some(action) = bindings.on_event.clone() {
                        let _ = runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &ActionInput::ServiceEvent {
                                service_name,
                                slot_key,
                                instance_id,
                                payload,
                            },
                        );
                        dispatched = true;
                    }
                }
            }
            AsyncMessage::ServiceStopped {
                service_name,
                slot_key,
                instance_id,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        service_bindings.remove(&(service_name, slot_key, instance_id));
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                let should_dispatch = active_services
                    .get(&key)
                    .map(|current| current.runtime.instance_id == instance_id)
                    .unwrap_or(true);
                if should_dispatch {
                    active_services.remove(&key);
                }
                let bindings =
                    service_bindings.remove(&(service_name.clone(), slot_key.clone(), instance_id));
                if should_dispatch {
                    if let Some(action) = bindings.and_then(|bindings| bindings.on_stopped) {
                        let _ = runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &ActionInput::ServiceStopped {
                                service_name,
                                slot_key,
                                instance_id,
                            },
                        );
                        dispatched = true;
                    }
                }
            }
            AsyncMessage::ServiceCommandOk {
                service_name,
                slot_key,
                instance_id,
                req_id,
                payload,
                on_ok,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                let Some(current) = active_services.get(&key) else {
                    continue;
                };
                if current.runtime.instance_id != instance_id {
                    continue;
                }
                if let Some(action) = on_ok {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::ServiceCommandOk {
                            service_name,
                            slot_key,
                            instance_id,
                            req_id,
                            payload,
                        },
                    );
                    dispatched = true;
                }
            }
            AsyncMessage::ServiceCommandErr {
                service_name,
                slot_key,
                instance_id,
                req_id,
                payload,
                on_err,
                message,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                let key = (service_name.clone(), slot_key.clone());
                if instance_id != 0 {
                    let Some(current) = active_services.get(&key) else {
                        continue;
                    };
                    if current.runtime.instance_id != instance_id {
                        continue;
                    }
                }
                if let Some(action) = on_err {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::ServiceCommandErr {
                            service_name,
                            slot_key,
                            instance_id,
                            req_id,
                            payload,
                            message,
                        },
                    );
                    dispatched = true;
                }
            }
            AsyncMessage::CapabilityOk {
                capability_name,
                req_id,
                payload,
                on_ok,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                if let Some(action) = on_ok {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::CapabilityOk {
                            capability: capability_name,
                            req_id,
                            payload,
                        },
                    );
                    dispatched = true;
                }
            }
            AsyncMessage::CapabilityErr {
                capability_name,
                req_id,
                payload,
                on_err,
                message,
                resource,
            } => {
                if let Some(resource) = resource.as_ref() {
                    if !runtime.is_resource_current(resource) {
                        continue;
                    }
                }
                if let Some(action) = on_err {
                    let _ = runtime.dispatch_with_input(
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::CapabilityErr {
                            capability: capability_name,
                            req_id,
                            payload,
                            message,
                        },
                    );
                    dispatched = true;
                }
            }
        }
    }

    dispatched
}

fn focused_text_input_id(runtime: &Runtime, ir: Option<&CoreIR>) -> Option<WidgetId> {
    let focused = runtime.runtime_state.interaction.focused?;
    let ir = ir?;
    if fission_core::hit_test::is_interaction_inert(ir, focused) {
        return None;
    }
    let mut current = Some(focused);
    while let Some(id) = current {
        let node = ir.nodes.get(&id)?;
        if let Op::Semantics(sem) = &node.op {
            if sem.supports_text_editing() {
                return Some(id);
            }
        }
        current = node.parent;
    }
    None
}

fn patch_coalesced_text_input_ir(
    runtime: &Runtime,
    pipeline: &mut Pipeline,
    env: &Env,
    input_id: WidgetId,
) -> Option<InvalidationSet> {
    let trace = build_phase_trace_enabled();
    let clone_started = trace.then(Instant::now);
    let mut next_ir = pipeline.prev_ir.as_ref()?.clone();
    let clone_ms = clone_started
        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
        .unwrap_or_default();
    let patch_started = trace.then(Instant::now);
    if !runtime.patch_coalesced_text_input(&mut next_ir, input_id) {
        if trace {
            let patch_ms = patch_started
                .map(|started| started.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or_default();
            eprintln!(
                "[fission-perf] coalesced_text_patch applied=false nodes={} clone_ms={clone_ms:.3} live_update_ms={patch_ms:.3}",
                next_ir.nodes.len(),
            );
        }
        return None;
    }
    let patch_ms = patch_started
        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
        .unwrap_or_default();
    let node_count = next_ir.nodes.len();
    let replace_started = trace.then(Instant::now);
    let invalidations = pipeline.replace_ir(next_ir, env);
    if trace {
        let replace_ms = replace_started
            .map(|started| started.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or_default();
        eprintln!(
            "[fission-perf] coalesced_text_patch applied=true nodes={node_count} clone_ms={clone_ms:.3} live_update_ms={patch_ms:.3} replace_ir_ms={replace_ms:.3} invalidation={}",
            invalidations.highest_class(),
        );
    }
    Some(invalidations)
}

fn focused_text_input_config(runtime: &Runtime, ir: Option<&CoreIR>) -> Option<TextInputConfig> {
    let focused = runtime.runtime_state.interaction.focused?;
    let ir = ir?;
    if fission_core::hit_test::is_interaction_inert(ir, focused) {
        return None;
    }

    let semantic_owner = focused_text_input_id(runtime, Some(ir)).map(|id| id.to_string());
    let mut current = Some(focused);
    while let Some(id) = current {
        if let Some(render_object) = ir
            .custom_render_objects
            .get(&id)
            .and_then(downcast_render_object)
        {
            if render_object.accepts_text_input() {
                if let Some(semantics) = render_object.text_input_semantics() {
                    let mut config = TextInputConfig::from_semantics(&semantics);
                    config.web_text_owner_id = semantic_owner;
                    return Some(config);
                }
            }
        }
        current = ir.nodes.get(&id).and_then(|node| node.parent);
    }

    let id = focused_text_input_id(runtime, Some(ir))?;
    match &ir.nodes.get(&id)?.op {
        Op::Semantics(semantics) => Some(TextInputConfig::from_semantics(semantics)),
        _ => None,
    }
}

fn focused_custom_text_input(runtime: &Runtime, ir: Option<&CoreIR>) -> bool {
    let focused = match runtime.runtime_state.interaction.focused {
        Some(id) => id,
        None => return false,
    };
    let ir = match ir {
        Some(ir) => ir,
        None => return false,
    };
    if fission_core::hit_test::is_interaction_inert(ir, focused) {
        return false;
    }
    let mut current = Some(focused);
    while let Some(id) = current {
        if let Some(any_ro) = ir.custom_render_objects.get(&id) {
            if let Some(render_obj) = downcast_render_object(any_ro) {
                if render_obj.accepts_text_input() {
                    return true;
                }
            }
        }
        current = ir.nodes.get(&id).and_then(|node| node.parent);
    }
    false
}

fn reset_text_input_caret(
    runtime: &mut Runtime,
    ir: Option<&CoreIR>,
    last_blink_toggle: &mut Instant,
) {
    if let Some(id) = focused_text_input_id(runtime, ir) {
        runtime.runtime_state.caret_visible.insert(id, true);
        *last_blink_toggle = Instant::now();
    }
}

#[derive(Debug, Clone)]
struct PendingTextTrace {
    seq: u64,
    source: String,
    target: Option<WidgetId>,
    started_at: Instant,
    handled_at: Option<Instant>,
    effects_at: Option<Instant>,
    present_after_frame: u64,
}

fn start_text_trace(
    enabled: bool,
    traces: &mut VecDeque<PendingTextTrace>,
    next_seq: &mut u64,
    source: String,
    target: Option<WidgetId>,
    presented_frames: u64,
) -> Option<u64> {
    if !enabled {
        return None;
    }
    *next_seq += 1;
    let seq = *next_seq;
    traces.push_back(PendingTextTrace {
        seq,
        source,
        target,
        started_at: Instant::now(),
        handled_at: None,
        effects_at: None,
        present_after_frame: presented_frames + 1,
    });
    Some(seq)
}

fn mark_text_trace_handled(traces: &mut VecDeque<PendingTextTrace>, seq: Option<u64>) {
    if let Some(seq) = seq {
        if let Some(trace) = traces.iter_mut().rev().find(|trace| trace.seq == seq) {
            trace.handled_at = Some(Instant::now());
        }
    }
}

fn mark_text_trace_effects(traces: &mut VecDeque<PendingTextTrace>, seq: Option<u64>) {
    if let Some(seq) = seq {
        if let Some(trace) = traces.iter_mut().rev().find(|trace| trace.seq == seq) {
            trace.effects_at = Some(Instant::now());
        }
    }
}

fn set_text_trace_target(
    traces: &mut VecDeque<PendingTextTrace>,
    seq: Option<u64>,
    target: Option<WidgetId>,
) {
    if let Some(seq) = seq {
        if let Some(trace) = traces.iter_mut().rev().find(|trace| trace.seq == seq) {
            trace.target = target;
        }
    }
}

fn cancel_text_trace(traces: &mut VecDeque<PendingTextTrace>, seq: Option<u64>) {
    if let Some(seq) = seq {
        traces.retain(|trace| trace.seq != seq);
    }
}

fn flush_text_traces(
    enabled: bool,
    traces: &mut VecDeque<PendingTextTrace>,
    presented_frames: u64,
) {
    if !enabled {
        traces.clear();
        return;
    }

    loop {
        let should_flush = traces
            .front()
            .map(|trace| trace.present_after_frame <= presented_frames)
            .unwrap_or(false);
        if !should_flush {
            break;
        }

        let Some(trace) = traces.pop_front() else {
            break;
        };
        let now = Instant::now();
        let handled_at = trace.handled_at.unwrap_or(now);
        let effects_at = trace.effects_at.unwrap_or(handled_at);
        let total_ms = now.duration_since(trace.started_at).as_secs_f64() * 1000.0;
        let handle_ms = handled_at.duration_since(trace.started_at).as_secs_f64() * 1000.0;
        let effects_ms = effects_at.duration_since(handled_at).as_secs_f64() * 1000.0;
        let post_handler_to_present_ms = now.duration_since(effects_at).as_secs_f64() * 1000.0;

        let target_u128 = trace.target.map(|id| id.as_u128());
        let msg = format!(
            "text_input_latency seq={} src={} handle_ms={:.2} effects_ms={:.2} post_handler_to_present_ms={:.2} total_ms={:.2} frame={}",
            trace.seq,
            trace.source,
            handle_ms,
            effects_ms,
            post_handler_to_present_ms,
            total_ms,
            presented_frames
        );
        eprintln!("[text-trace] {}", msg);
        diag::emit(
            diag::DiagCategory::Input,
            diag::DiagLevel::Info,
            diag::DiagEventKind::InputEvent {
                kind: msg,
                target: target_u128,
                position: None,
            },
        );
    }
}

// ─── Extracted handler functions ─────────────────────────────────────────
// These are called by BOTH real WindowEvent handlers AND the TestEvent (UserEvent)
// handler, ensuring test infrastructure exercises the exact same code paths.

/// Map a test button index (0=left, 1=right, 2=middle) to a `PointerButton`.
fn map_test_button(button: u8) -> PointerButton {
    match button {
        0 => PointerButton::Primary,
        1 => PointerButton::Secondary,
        2 => PointerButton::Middle,
        n => PointerButton::Other(n),
    }
}

fn map_test_pointer_kind(kind: TestPointerKind) -> PointerKind {
    match kind {
        TestPointerKind::Mouse => PointerKind::Mouse,
        TestPointerKind::Touch => PointerKind::Touch,
        TestPointerKind::Stylus => PointerKind::Stylus,
        TestPointerKind::Unknown => PointerKind::Unknown,
    }
}

fn map_test_pointer_id(id: u64, kind: TestPointerKind) -> PointerId {
    if matches!(kind, TestPointerKind::Mouse) {
        PointerId::MOUSE
    } else {
        PointerId::contact(id)
    }
}

fn map_test_pointer_phase(phase: TestPointerPhase) -> PointerPhase {
    match phase {
        TestPointerPhase::Started => PointerPhase::Started,
        TestPointerPhase::Moved => PointerPhase::Moved,
        TestPointerPhase::Ended => PointerPhase::Ended,
        TestPointerPhase::Cancelled => PointerPhase::Cancelled,
    }
}

fn map_test_scroll_delta_mode(mode: TestScrollDeltaMode) -> ScrollDeltaMode {
    match mode {
        TestScrollDeltaMode::Line => ScrollDeltaMode::Line,
        TestScrollDeltaMode::Pixel => ScrollDeltaMode::Pixel,
    }
}

fn cursor_icon_for(cursor: MouseCursor) -> CursorIcon {
    match cursor {
        MouseCursor::Default => CursorIcon::Default,
        MouseCursor::Pointer => CursorIcon::Pointer,
        MouseCursor::Text => CursorIcon::Text,
        MouseCursor::Crosshair => CursorIcon::Crosshair,
        MouseCursor::Move => CursorIcon::Move,
        MouseCursor::NotAllowed => CursorIcon::NotAllowed,
        MouseCursor::Grab => CursorIcon::Grab,
        MouseCursor::Grabbing => CursorIcon::Grabbing,
        MouseCursor::Wait => CursorIcon::Wait,
        MouseCursor::Help => CursorIcon::Help,
        MouseCursor::VerticalText => CursorIcon::VerticalText,
    }
}

fn sync_window_cursor(window: &Window, runtime: &Runtime) {
    window.set_cursor(cursor_icon_for(runtime.runtime_state.interaction.cursor()));
}

const LINE_SCROLL_POINTS: f32 = 50.0;

fn normalize_winit_scroll_delta(
    delta: &MouseScrollDelta,
    scale_factor: f64,
) -> (f32, f32, ScrollDeltaMode) {
    let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    match delta {
        // Fission scroll offsets increase down/right. Winit reports positive
        // wheel lines upward/leftward; the OS has already applied any natural
        // scrolling preference before the event reaches us.
        MouseScrollDelta::LineDelta(x, y) => (
            -x * LINE_SCROLL_POINTS,
            -y * LINE_SCROLL_POINTS,
            ScrollDeltaMode::Line,
        ),
        MouseScrollDelta::PixelDelta(p) => (
            -(p.x / scale_factor) as f32,
            -(p.y / scale_factor) as f32,
            ScrollDeltaMode::Pixel,
        ),
    }
}

fn map_touch_phase(phase: TouchPhase) -> PointerPhase {
    match phase {
        TouchPhase::Started => PointerPhase::Started,
        TouchPhase::Moved => PointerPhase::Moved,
        TouchPhase::Ended => PointerPhase::Ended,
        TouchPhase::Cancelled => PointerPhase::Cancelled,
    }
}

fn magnification_scale_factor(delta: f64) -> f32 {
    let factor = 1.0 + delta as f32;
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

fn physical_position_to_layout_point(
    position: PhysicalPosition<f64>,
    scale_factor: f64,
    content_origin: PhysicalPosition<i32>,
) -> LayoutPoint {
    let scale_factor = normalize_scale_factor(scale_factor);
    LayoutPoint::new(
        ((position.x - content_origin.x as f64) / scale_factor) as f32,
        ((position.y - content_origin.y as f64) / scale_factor) as f32,
    )
}

fn window_content_origin_physical(window: &Window) -> PhysicalPosition<i32> {
    #[cfg(target_os = "ios")]
    {
        // Layout uses the full iOS view. Safe-area avoidance is exposed through
        // `Env.window_insets`, so pointer coordinates stay in full-view space.
        let _ = window;
        PhysicalPosition::new(0, 0)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = window;
        PhysicalPosition::new(0, 0)
    }
}

fn window_physical_position_to_layout_point(
    window: &Window,
    position: PhysicalPosition<f64>,
) -> LayoutPoint {
    physical_position_to_layout_point(
        position,
        window.scale_factor(),
        window_content_origin_physical(window),
    )
}

fn pointer_move_needs_build(
    hover_changed: bool,
    pointer_sequence_active: bool,
    custom_render_object_handled: bool,
) -> bool {
    hover_changed || pointer_sequence_active || custom_render_object_handled
}

fn text_input_focus_transition_can_be_coalesced(
    focused_text_input_before: Option<WidgetId>,
    focused_text_input_after: Option<WidgetId>,
) -> bool {
    focused_text_input_after.is_some()
        && (focused_text_input_before.is_none()
            || focused_text_input_before == focused_text_input_after)
}

fn coalesced_text_input_needs_state_build(
    input_in_current_burst: Option<WidgetId>,
    input_id: WidgetId,
) -> bool {
    input_in_current_burst != Some(input_id)
}

fn focus_path_has_action(ir: &CoreIR, start: WidgetId, trigger: ActionTrigger) -> bool {
    let mut current = Some(start);
    while let Some(id) = current {
        let Some(node) = ir.nodes.get(&id) else {
            break;
        };
        if matches!(&node.op, Op::Semantics(semantics)
            if semantics.actions.entries.iter().any(|entry| entry.trigger == trigger))
        {
            return true;
        }
        current = node.parent;
    }
    false
}

fn focus_path_has_custom_render_object(ir: &CoreIR, start: WidgetId) -> bool {
    let mut current = Some(start);
    while let Some(id) = current {
        if ir.custom_render_objects.contains_key(&id) {
            return true;
        }
        current = ir.nodes.get(&id).and_then(|node| node.parent);
    }
    false
}

fn focus_transition_requires_immediate_build(
    ir: &CoreIR,
    focused_before: Option<WidgetId>,
    focused_after: Option<WidgetId>,
) -> bool {
    if focused_before == focused_after {
        return false;
    }
    if let Some(id) = focused_before {
        if focus_path_has_action(ir, id, ActionTrigger::Blur)
            || focus_path_has_custom_render_object(ir, id)
        {
            return true;
        }
    }
    if let Some(id) = focused_after {
        if focus_path_has_action(ir, id, ActionTrigger::Focus) {
            return true;
        }
    }
    false
}

fn should_defer_text_input_pointer_build(
    input_handled: bool,
    focus_transition_is_safe: bool,
    opted_in: bool,
    selection_changed: bool,
    selection_patch_applied: bool,
) -> bool {
    if !input_handled || !focus_transition_is_safe || !opted_in {
        return false;
    }
    !selection_changed || selection_patch_applied
}

fn should_defer_timer_action_build(text_rebuild_deadline: Option<Instant>, now: Instant) -> bool {
    text_rebuild_deadline.is_some_and(|deadline| deadline > now)
}

fn should_defer_pending_build_for_text_input(
    text_input_rebuild_deferred: bool,
    selection_patch_applied: bool,
    effects_changed: bool,
) -> bool {
    text_input_rebuild_deferred && selection_patch_applied && !effects_changed
}

fn pointer_sequence_active(gesture: &fission_core::env::GestureState) -> bool {
    gesture.pressed_button.is_some()
        || gesture.is_panning
        || gesture.scrollbar_drag.is_some()
        || gesture.drag_session.is_some()
}

/// Handle cursor/mouse move — shared by WindowEvent::CursorMoved and TestEvent::MouseMove.
fn handle_cursor_moved(
    x: f32,
    y: f32,
    pointer_id: PointerId,
    kind: PointerKind,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let point = LayoutPoint { x, y };
        let previous_hover_path = runtime.runtime_state.interaction.hovered_path().to_vec();
        let previous_hovered_annotation = runtime
            .runtime_state
            .interaction
            .hovered_rich_text_annotation()
            .cloned();
        let previous_cursor = runtime.runtime_state.interaction.cursor();
        let pointer_sequence_was_active = pointer_sequence_active(&runtime.runtime_state.gesture);
        let event = InputEvent::Pointer(PointerEvent::Move {
            pointer_id,
            kind,
            point,
            modifiers,
        });
        let input_needs_build = match runtime.handle_input_with_outcome(event, ir, layout) {
            Ok(outcome) => {
                let interaction = &runtime.runtime_state.interaction;
                let hover_changed = previous_hover_path != interaction.hovered_path()
                    || previous_hovered_annotation.as_ref()
                        != interaction.hovered_rich_text_annotation()
                    || previous_cursor != interaction.cursor();
                let pointer_sequence_is_active = pointer_sequence_was_active
                    || pointer_sequence_active(&runtime.runtime_state.gesture);
                pointer_move_needs_build(
                    hover_changed,
                    pointer_sequence_is_active,
                    outcome.custom_render_object_handled,
                )
            }
            Err(error) => {
                eprintln!("Input handling error: {:?}", error);
                // Input handling may have changed retained runtime state before
                // failing. Keep the existing conservative redraw behavior.
                true
            }
        };
        sync_window_cursor(window, runtime);
        let effects_need_build = process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        );
        let needs_build = input_needs_build || effects_need_build;
        if needs_build {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                if effects_need_build {
                    "pointer_move:effects"
                } else {
                    "pointer_move"
                },
            );
        }
    }
}

/// Handle OS drag-and-drop events such as files dragged from Finder/Explorer.
fn handle_external_drag(
    event: ExternalDragEvent,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        if let Err(e) = runtime.handle_input(InputEvent::ExternalDrag(event), ir, layout) {
            eprintln!("External drag handling error: {:?}", e);
        }
        invalidations.mark_build();
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "external_drag:effects",
            );
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "external_drag",
        );
    }
}

/// Handle mouse button press/release — shared by WindowEvent::MouseInput and
/// TestEvent::MouseDown / TestEvent::MouseUp.
fn handle_mouse_button(
    x: f32,
    y: f32,
    button: PointerButton,
    is_pressed: bool,
    pointer_id: PointerId,
    kind: PointerKind,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &mut Pipeline,
    env: &Env,
    coalesced_text_rebuild_deadline: &mut Option<Instant>,
    pending_coalesced_text_focus_build: &mut Option<WidgetId>,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    text_trace_enabled: bool,
    pending_text_traces: &mut VecDeque<PendingTextTrace>,
    next_text_trace_seq: &mut u64,
    presented_frames: u64,
    last_blink_toggle: &mut Instant,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let invalidations_before_input = *invalidations;
        let is_primary_button = matches!(&button, PointerButton::Primary);
        let focused_widget_before = runtime.runtime_state.interaction.focused;
        let focused_text_input_before = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let selection_before = focused_text_input_before
            .and_then(|id| runtime.runtime_state.text_edit.get(id))
            .map(|state| (state.anchor, state.caret));
        let point = LayoutPoint { x, y };
        let pointer_event = if is_pressed {
            PointerEvent::Down {
                pointer_id,
                kind,
                point,
                button,
                modifiers,
            }
        } else {
            PointerEvent::Up {
                pointer_id,
                kind,
                point,
                button,
                modifiers,
            }
        };
        let input_event = InputEvent::Pointer(pointer_event);

        let trace_seq = if text_trace_enabled && is_pressed {
            start_text_trace(
                text_trace_enabled,
                pending_text_traces,
                next_text_trace_seq,
                "pointer_down".to_string(),
                None,
                presented_frames,
            )
        } else {
            None
        };

        let (input_handled, input_outcome) =
            match runtime.handle_input_with_outcome(input_event, ir, layout) {
                Ok(outcome) => (true, outcome),
                Err(error) => {
                    eprintln!("Input handling error: {error:?}");
                    (false, Default::default())
                }
            };
        sync_window_cursor(window, runtime);

        let focused_widget_after = runtime.runtime_state.interaction.focused;
        let focused_text_input_after = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let focus_transition_is_safe = text_input_focus_transition_can_be_coalesced(
            focused_text_input_before,
            focused_text_input_after,
        ) && !focus_transition_requires_immediate_build(
            ir,
            focused_widget_before,
            focused_widget_after,
        );
        // TextInput's built-in custom render object handles pointer-to-caret
        // events. That is exactly the selection change this opted-in retained
        // patch supports; only a focused input present in `coalesced_text_inputs`
        // can take this path, while unrelated custom renderers cannot.
        let opted_in_text_input = input_handled
            && is_primary_button
            && focus_transition_is_safe
            && focused_text_input_after.is_some_and(|id| {
                pipeline
                    .prev_ir
                    .as_ref()
                    .is_some_and(|ir| ir.coalesced_text_inputs.contains(&id))
            });
        let selection_after = focused_text_input_after
            .and_then(|id| runtime.runtime_state.text_edit.get(id))
            .map(|state| (state.anchor, state.caret));
        let selection_changed = selection_before != selection_after;
        let mut selection_patch_applied = false;

        if opted_in_text_input && selection_changed {
            if let Some(input_id) = focused_text_input_after {
                if let Some(patch_invalidations) =
                    patch_coalesced_text_input_ir(runtime, pipeline, env, input_id)
                {
                    invalidations.merge(patch_invalidations);
                    *coalesced_text_rebuild_deadline =
                        Some(Instant::now() + Duration::from_millis(100));
                    selection_patch_applied = true;
                }
            }
        }

        let defer_text_input_rebuild = should_defer_text_input_pointer_build(
            input_handled,
            focus_transition_is_safe,
            opted_in_text_input,
            selection_changed,
            selection_patch_applied,
        );
        if defer_text_input_rebuild && is_pressed && focused_text_input_before.is_none() {
            if let Some(input_id) = focused_text_input_after {
                // The retained text-input patch already reflects the new focus
                // and selection. Let it present immediately, then reconcile the
                // app tree with the existing coalescing deadline.
                *pending_coalesced_text_focus_build = Some(input_id);
                *coalesced_text_rebuild_deadline =
                    Some(Instant::now() + Duration::from_millis(100));
            }
        }
        if defer_text_input_rebuild && is_pressed && !selection_changed {
            // The focused input's selection is unchanged; repaint its caret
            // without rebuilding the app tree.
            invalidations.mark_paint();
        } else if !defer_text_input_rebuild {
            invalidations.mark_build();
        }

        mark_text_trace_handled(pending_text_traces, trace_seq);
        let effects_changed = process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        );
        if effects_changed {
            mark_text_trace_effects(pending_text_traces, trace_seq);
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                if is_pressed {
                    "pointer_down:effects"
                } else {
                    "pointer_up:effects"
                },
            );
        }
        if should_defer_pending_build_for_text_input(
            defer_text_input_rebuild,
            selection_patch_applied,
            effects_changed,
        ) {
            // A timer or earlier event may already have queued a tree rebuild
            // before this caret event arrives. The retained patch is valid for
            // the focused opted-in input, so let its paint happen first and
            // reconcile the latest app state at the existing coalescing deadline.
            // Keep layout invalidations intact (for example, a pending resize).
            invalidations.build = false;
            if build_phase_trace_enabled() {
                eprintln!(
                    "[fission-perf] deferred_build_source=pending_tree_build_during_text_coalescing"
                );
            }
        }
        if build_phase_trace_enabled()
            && (focused_text_input_before.is_some()
                || focused_text_input_after.is_some()
                || opted_in_text_input)
        {
            eprintln!(
                "[fission-perf] text_input_pointer_input handled={input_handled} custom_render_object_handled={} focus_safe={focus_transition_is_safe} opted_in={opted_in_text_input} selection_changed={selection_changed} patch_applied={selection_patch_applied} defer_build={defer_text_input_rebuild} effects_changed={effects_changed} invalidations_before=build:{} layout:{} paint:{} composite:{} invalidations_after=build:{} layout:{} paint:{} composite:{}",
                input_outcome.custom_render_object_handled,
                invalidations_before_input.build,
                invalidations_before_input.layout,
                invalidations_before_input.paint,
                invalidations_before_input.composite,
                invalidations.build,
                invalidations.layout,
                invalidations.paint,
                invalidations.composite,
            );
        }
        if is_pressed {
            let target = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
            if target.is_some() {
                set_text_trace_target(pending_text_traces, trace_seq, target);
            } else {
                cancel_text_trace(pending_text_traces, trace_seq);
            }
            reset_text_input_caret(runtime, pipeline.prev_ir.as_ref(), last_blink_toggle);
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            if is_pressed {
                "pointer_down"
            } else {
                "pointer_up"
            },
        );
    }
}

fn scroll_build_dependency_offsets(
    ir: &CoreIR,
    scroll: &fission_core::ScrollStateMap,
) -> Vec<(WidgetId, f32)> {
    ir.scroll_build_dependencies
        .iter()
        .map(|id| (*id, scroll.get_offset(*id)))
        .collect()
}

fn scroll_build_dependency_offsets_changed(
    before: &[(WidgetId, f32)],
    after: &fission_core::ScrollStateMap,
) -> bool {
    before
        .iter()
        .any(|(id, previous)| after.get_offset(*id).to_bits() != previous.to_bits())
}

/// Handle scroll — shared by WindowEvent::MouseWheel and TestEvent::Scroll.
fn handle_scroll(
    point_x: f32,
    point_y: f32,
    delta_x: f32,
    delta_y: f32,
    delta_mode: ScrollDeltaMode,
    phase: PointerPhase,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let build_dependency_offsets =
            scroll_build_dependency_offsets(ir, &runtime.runtime_state.scroll);
        let point = LayoutPoint {
            x: point_x,
            y: point_y,
        };
        let scroll_delta = LayoutPoint {
            x: delta_x,
            y: delta_y,
        };
        let event = InputEvent::Pointer(PointerEvent::Scroll {
            point,
            delta: scroll_delta,
            delta_mode,
            phase,
            modifiers,
        });
        if let Err(e) = runtime.handle_input(event, ir, layout) {
            eprintln!("Scroll error: {:?}", e);
        }
        sync_window_cursor(window, runtime);
        let rebuild = scroll_build_dependency_offsets_changed(
            &build_dependency_offsets,
            &runtime.runtime_state.scroll,
        );
        if rebuild {
            invalidations.mark_build();
        } else {
            // The retained scene owns ordinary scroll translation and scrollbar
            // presentation, so scrolling it needs no authored-tree rebuild.
            invalidations.mark_composite();
        }
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "scroll:effects",
            );
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "scroll",
        );
    }
}

fn handle_pointer_signal(
    event: PointerEvent,
    redraw_reason: &'static str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        if let Err(error) = runtime.handle_input(InputEvent::Pointer(event), ir, layout) {
            eprintln!("Pointer input error: {error:?}");
        }
        sync_window_cursor(window, runtime);
        invalidations.mark_build();
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            redraw_reason,
        );
    }
}

fn handle_cursor_left(
    last_cursor_position: Option<PhysicalPosition<f64>>,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let Some(ir) = &pipeline.prev_ir {
        let point = last_cursor_position
            .map(|position| window_physical_position_to_layout_point(window, position));
        match runtime.clear_hover_state(ir, point) {
            Ok(changed) => {
                sync_window_cursor(window, runtime);
                if changed {
                    invalidations.mark_build();
                    if process_pending_effects(
                        runtime,
                        effect_result_tx,
                        event_proxy,
                        async_registry,
                        active_services,
                        service_bindings,
                        next_service_instance_id,
                    ) {
                        invalidations.mark_build();
                        request_redraw_logged(
                            window,
                            elwt,
                            last_redraw_at,
                            min_frame,
                            redraw_pending,
                            frame_trace,
                            "cursor_left:effects",
                        );
                    }
                    request_redraw_logged(
                        window,
                        elwt,
                        last_redraw_at,
                        min_frame,
                        redraw_pending,
                        frame_trace,
                        "cursor_left",
                    );
                }
            }
            Err(error) => eprintln!("Cursor-left handling error: {:?}", error),
        }
    } else {
        sync_window_cursor(window, runtime);
    }
}

/// Parse a key name string into a `KeyCode`.
fn parse_key_code(key: &str) -> KeyCode {
    match key {
        "Shift" | "ShiftLeft" | "ShiftRight" => KeyCode::Shift,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Tab" => KeyCode::Tab,
        "Backspace" => KeyCode::Backspace,
        "Delete" => KeyCode::Delete,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        "Insert" => KeyCode::Insert,
        "Space" => KeyCode::Space,
        s if s.len() == 1 => KeyCode::Char(s.chars().next().unwrap()),
        _ => KeyCode::Space,
    }
}

fn winit_named_key_code(key: &winit::keyboard::NamedKey) -> Option<KeyCode> {
    use winit::keyboard::NamedKey;

    match key {
        NamedKey::Shift => Some(KeyCode::Shift),
        NamedKey::Space => Some(KeyCode::Space),
        NamedKey::Enter => Some(KeyCode::Enter),
        NamedKey::Escape => Some(KeyCode::Escape),
        NamedKey::Backspace => Some(KeyCode::Backspace),
        NamedKey::Delete => Some(KeyCode::Delete),
        NamedKey::Tab => Some(KeyCode::Tab),
        NamedKey::ArrowLeft => Some(KeyCode::Left),
        NamedKey::ArrowRight => Some(KeyCode::Right),
        NamedKey::ArrowUp => Some(KeyCode::Up),
        NamedKey::ArrowDown => Some(KeyCode::Down),
        NamedKey::Home => Some(KeyCode::Home),
        NamedKey::End => Some(KeyCode::End),
        NamedKey::PageUp => Some(KeyCode::PageUp),
        NamedKey::PageDown => Some(KeyCode::PageDown),
        NamedKey::Insert => Some(KeyCode::Insert),
        _ => None,
    }
}

fn winit_key_code(event: &winit::event::KeyEvent) -> Option<KeyCode> {
    use winit::keyboard::{Key, NamedKey};

    // Modifier repeats do not carry a useful application action. In
    // particular, app-level double-press shortcuts should only see distinct
    // presses, not the platform's auto-repeat while a modifier is held.
    if event.repeat && matches!(&event.logical_key, Key::Named(NamedKey::Shift)) {
        return None;
    }

    match &event.logical_key {
        Key::Named(key) => winit_named_key_code(key).or_else(|| {
            event
                .text
                .as_ref()
                .and_then(|text| text.chars().next())
                .map(KeyCode::Char)
        }),
        Key::Character(text) => text.chars().next().map(KeyCode::Char),
        _ => event
            .text
            .as_ref()
            .and_then(|text| text.chars().next())
            .map(KeyCode::Char),
    }
}

/// Handle a key-down event — shared by WindowEvent::KeyboardInput and
/// TestEvent::KeyDown / TestEvent::TextInput.
///
/// Returns `true` if the app key handler consumed the event.
/// Reports a frame the renderer could not draw. The frame is skipped and the app keeps running;
/// the first few failures are logged, then one in every few hundred so a persistent failure
/// cannot flood the log.
fn report_frame_failure(stage: &str, error: &dyn std::fmt::Display) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static FAILURES: AtomicU64 = AtomicU64::new(0);
    let count = FAILURES.fetch_add(1, Ordering::Relaxed);
    if count < 5 || count.is_multiple_of(600) {
        #[cfg(target_arch = "wasm32")]
        log::error!("fission-shell-winit: failed to {stage}; skipping frame ({count}): {error}");
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("fission-shell-winit: failed to {stage}; skipping frame ({count}): {error}");
    }
}

fn build_phase_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("FISSION_BUILD_PHASE_TRACE").is_some())
}

fn fission_key_down_event(code: KeyCode, modifiers: u8, produced_text: Option<&str>) -> InputEvent {
    // Native backends also attach control text to Tab/Enter/Escape. Preserve
    // their key identity so ordinary focus traversal and activation still run.
    // A literal Space follows the same path; layout-produced text (e.g. "t"
    // from a remapped Space key) must keep its actual text.
    let accepts_produced_text = matches!(code, KeyCode::Char(_) | KeyCode::Space);
    produced_text
        .filter(|text| {
            accepts_produced_text
                && !text.is_empty()
                && !text.chars().all(char::is_control)
                && !(code == KeyCode::Space && *text == " ")
        })
        .map_or_else(
            || {
                InputEvent::Keyboard(FissionKeyEvent::Down {
                    key_code: code.clone(),
                    modifiers,
                })
            },
            |text| {
                InputEvent::Keyboard(FissionKeyEvent::DownWithText {
                    key_code: code.clone(),
                    modifiers,
                    text: text.to_owned(),
                })
            },
        )
}

fn handle_key_down<S: GlobalState>(
    code: KeyCode,
    modifiers: u8,
    produced_text: Option<&str>,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    text_trace_enabled: bool,
    pending_text_traces: &mut VecDeque<PendingTextTrace>,
    next_text_trace_seq: &mut u64,
    presented_frames: u64,
    last_blink_toggle: &mut Instant,
    key_handler: Option<&KeyHandler<S>>,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) -> bool {
    let ir_and_snap = match (&pipeline.prev_ir, &pipeline.last_snapshot) {
        (Some(ir), Some(snap)) => Some((ir, snap)),
        _ => None,
    };

    // App-level key handler intercepts before framework
    if let Some(handler) = key_handler {
        let handler = handler.clone();
        if let Some(state) = runtime.get_global_state_mut::<S>() {
            if handler(state, &code, modifiers) {
                if process_pending_effects(
                    runtime,
                    effect_result_tx,
                    event_proxy,
                    async_registry,
                    active_services,
                    service_bindings,
                    next_service_instance_id,
                ) {
                    invalidations.mark_build();
                    request_redraw_logged(
                        window,
                        elwt,
                        last_redraw_at,
                        min_frame,
                        redraw_pending,
                        frame_trace,
                        "key_handler:effects",
                    );
                }
                invalidations.mark_build();
                request_redraw_logged(
                    window,
                    elwt,
                    last_redraw_at,
                    min_frame,
                    redraw_pending,
                    frame_trace,
                    "key_handler",
                );
                return true;
            }
        }
    }

    if let Some((ir, layout)) = ir_and_snap {
        let target = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let trace_seq = start_text_trace(
            text_trace_enabled && target.is_some(),
            pending_text_traces,
            next_text_trace_seq,
            format!("keyboard:{:?}", code),
            target,
            presented_frames,
        );
        let input_event = fission_key_down_event(code, modifiers, produced_text);
        let _ = runtime.handle_input(input_event, ir, layout);
        invalidations.mark_build();
        mark_text_trace_handled(pending_text_traces, trace_seq);
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            mark_text_trace_effects(pending_text_traces, trace_seq);
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "keyboard:effects",
            );
        }
        reset_text_input_caret(runtime, pipeline.prev_ir.as_ref(), last_blink_toggle);
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "keyboard",
        );
    }

    false
}

fn handle_key_up(
    code: KeyCode,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) else {
        return;
    };
    let focus_before = runtime.runtime_state.interaction.focused;
    let focus_visible_before = runtime.runtime_state.interaction.focus_visible;
    let outcome = runtime.handle_input_with_outcome(
        InputEvent::Keyboard(FissionKeyEvent::Up {
            key_code: code,
            modifiers,
        }),
        ir,
        layout,
    );
    let focus_changed = focus_before != runtime.runtime_state.interaction.focused;
    let focus_visibility_changed =
        focus_visible_before != runtime.runtime_state.interaction.focus_visible;
    let effects_changed = process_pending_effects(
        runtime,
        effect_result_tx,
        event_proxy,
        async_registry,
        active_services,
        service_bindings,
        next_service_instance_id,
    );
    if key_up_requires_build(
        &outcome,
        focus_changed,
        focus_visibility_changed,
        effects_changed,
    ) {
        invalidations.mark_build();
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "keyboard:release",
        );
    }
}

fn key_up_requires_build(
    outcome: &anyhow::Result<fission_core::runtime::InputOutcome>,
    focus_changed: bool,
    focus_visibility_changed: bool,
    effects_changed: bool,
) -> bool {
    outcome
        .as_ref()
        .map_or(true, |outcome| outcome.custom_render_object_handled)
        || focus_changed
        || focus_visibility_changed
        || effects_changed
}

fn rects_intersect(a: LayoutRect, b: LayoutRect) -> bool {
    a.x() < b.right() && a.right() > b.x() && a.y() < b.bottom() && a.bottom() > b.y()
}

fn visual_rect_for_node(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
) -> Option<LayoutRect> {
    let mut rect = snap.get_node_rect(node_id)?;
    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
        if let fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { direction, .. }) = &parent.op {
            let offset = scroll.get_offset(parent_id);
            match direction {
                fission_ir::FlexDirection::Row => rect.origin.x -= offset,
                fission_ir::FlexDirection::Column => rect.origin.y -= offset,
            }
        }
        current = parent.parent;
    }
    Some(rect)
}

fn rect_visible_in_scroll_ancestors(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
    rect: LayoutRect,
) -> bool {
    let viewport = LayoutRect::new(
        0.0,
        0.0,
        snap.viewport_size.width,
        snap.viewport_size.height,
    );
    if !rects_intersect(rect, viewport) {
        return false;
    }

    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
        if matches!(
            parent.op,
            fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { .. })
                | fission_ir::Op::Layout(fission_ir::LayoutOp::Clip { .. })
        ) {
            let Some(parent_rect) = visual_rect_for_node(ir, snap, scroll, parent_id) else {
                return false;
            };
            if !rects_intersect(rect, parent_rect) {
                return false;
            }
        }
        current = parent.parent;
    }

    true
}

fn intersect_rect(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let left = a.x().max(b.x());
    let top = a.y().max(b.y());
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    (right > left && bottom > top).then(|| LayoutRect::new(left, top, right - left, bottom - top))
}

fn clipped_visible_rect_for_node(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
) -> Option<LayoutRect> {
    let viewport = LayoutRect::new(
        0.0,
        0.0,
        snap.viewport_size.width,
        snap.viewport_size.height,
    );
    let mut visible = intersect_rect(visual_rect_for_node(ir, snap, scroll, node_id)?, viewport)?;

    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
        if matches!(
            parent.op,
            fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { .. })
                | fission_ir::Op::Layout(fission_ir::LayoutOp::Clip { .. })
        ) {
            let parent_rect = visual_rect_for_node(ir, snap, scroll, parent_id)?;
            visible = intersect_rect(visible, parent_rect)?;
        }
        current = parent.parent;
    }

    Some(visible)
}

fn dispatch_semantics_action(
    ir: &CoreIR,
    runtime: &mut Runtime,
    target: WidgetId,
    semantics: &Semantics,
    trigger: ActionTrigger,
    input: ActionInput,
) -> bool {
    if fission_core::hit_test::is_interaction_inert(ir, target) {
        return false;
    }
    let entry = semantics
        .actions
        .entries
        .iter()
        .find(|entry| entry.trigger == trigger);
    let input = scoped_action_input_for_node(ir, target, input);
    let mut handled = false;
    if let Some(entry) = entry {
        handled = runtime
            .dispatch_with_input(
                ActionEnvelope {
                    id: ActionId::from_u128(entry.action_id),
                    payload: entry.payload_data.clone().unwrap_or_default(),
                },
                target,
                &input,
            )
            .is_ok();
    }
    let navigation_already_bound = entry.is_some_and(|entry| {
        ActionId::from_u128(entry.action_id) == fission_core::NavigationRequested::static_id()
    });
    if trigger == ActionTrigger::Default && !navigation_already_bound {
        if let Some(hyperlink) = semantics.hyperlink.clone() {
            handled |= runtime
                .dispatch_with_input(
                    fission_core::NavigationRequested::new(fission_core::NavigationCommand::Open(
                        hyperlink,
                    ))
                    .into(),
                    target,
                    &input,
                )
                .is_ok();
        }
    }
    handled
}

fn scoped_action_input_for_node(ir: &CoreIR, target: WidgetId, input: ActionInput) -> ActionInput {
    let mut current_id = Some(target);
    while let Some(id) = current_id {
        let Some(node) = ir.nodes.get(&id) else {
            break;
        };
        if let Op::Semantics(semantics) = &node.op {
            if let Some(scope_id) = semantics.action_scope_id {
                return ActionInput::scoped_raw(scope_id, target, input);
            }
        }
        current_id = node.parent;
    }
    input
}

fn log_input_dispatch_failure(origin: &str, target: Option<WidgetId>) {
    match target {
        Some(target) => eprintln!("Fission input dispatch failed ({origin}, target {target})"),
        None => eprintln!("Fission input dispatch failed ({origin})"),
    }
}

fn set_focus_for_test(
    runtime: &mut Runtime,
    ir: &CoreIR,
    target: WidgetId,
    semantics: &Semantics,
) -> bool {
    if !semantics.focusable
        || semantics.disabled
        || fission_core::hit_test::is_interaction_inert(ir, target)
    {
        return false;
    }
    runtime
        .set_focused_widget(ir, Some(target), fission_core::TextEditSource::Programmatic)
        .unwrap_or(false)
}

fn set_text_value_for_test(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &fission_layout::LayoutSnapshot,
    record: &SemanticRecord,
    value: &str,
) -> bool {
    if !record.semantics.supports_text_editing()
        || record.semantics.disabled
        || record.semantics.read_only
        || !record
            .semantics
            .actions
            .entries
            .iter()
            .any(|entry| entry.trigger == ActionTrigger::TextChanged)
    {
        return false;
    }
    // 450–466 are reserved for FillText dispatch. The bridge's submit/query/
    // poll diagnostics use 410–435 and are recorded in the same trace stream.
    record_web_test_diagnostic(455, 0);
    set_focus_for_test(runtime, ir, record.id, &record.semantics);
    record_web_test_diagnostic(456, 0);
    record_web_test_diagnostic(457, 0);
    let applied = runtime
        .apply_text_edit_command_to(
            ir,
            layout,
            record.id,
            fission_core::TextEditCommand::SetValue {
                value: fission_core::TextEditingValue::from_text(value),
                source: fission_core::TextEditSource::Programmatic,
                phase: fission_core::TextValuePhase::Committed,
            },
        )
        .unwrap_or(false);
    record_web_test_diagnostic(458, applied as u32);
    applied
}

fn resolve_selector_response(
    pipeline: &Pipeline,
    runtime: &Runtime,
    query: &fission_test_driver::SelectorQuery,
) -> fission_test_driver::TestResponse {
    match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => fission_test_driver::TestResponse::SelectorResolved { node: record.node },
        Err(error) => error,
    }
}

fn handle_scroll_into_view_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> (fission_test_driver::TestResponse, bool) {
    let mut hidden_query = query.clone();
    hidden_query.include_hidden = true;
    match resolve_selector_record_with_runtime(pipeline, runtime, &hidden_query) {
        Ok(record) => {
            let needs_scroll =
                record.node.visibility != fission_test_driver::VisibilityState::FullyVisible;
            if needs_scroll {
                let target = pipeline
                    .prev_ir
                    .as_ref()
                    .zip(pipeline.last_snapshot.as_ref())
                    .and_then(|(ir, snapshot)| layout_target_for_semantic(ir, snapshot, record.id))
                    .unwrap_or(record.id);
                runtime.queue_scroll_into_view(ScrollIntoViewRequest {
                    container: None,
                    target,
                    axis: ScrollAxis::Both,
                    alignment: ScrollAlignment::Nearest,
                    padding: [8.0, 8.0, 8.0, 8.0],
                    behavior: ScrollBehavior::Instant,
                    if_needed: true,
                });
            }
            (
                fission_test_driver::TestResponse::SelectorResolved { node: record.node },
                needs_scroll,
            )
        }
        Err(error) => (error, false),
    }
}

fn handle_pointer_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    button: PointerButton,
    click: bool,
) -> fission_test_driver::TestResponse {
    let (Some(ir), Some(snap)) = (&pipeline.prev_ir, &pipeline.last_snapshot) else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    let Some(point) = selector_center(&record) else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::FoundButNotVisible,
            "selector target is not visible",
            vec![(record, Some("not visible".into()))],
        );
    };
    let event = if click {
        PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: button.clone(),
            modifiers: 0,
        }
    } else {
        PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            modifiers: 0,
        }
    };
    let _ = runtime.handle_input(InputEvent::Pointer(event), ir, snap);
    if click {
        let _ = runtime.handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                button,
                modifiers: 0,
            }),
            ir,
            snap,
        );
    }
    fission_test_driver::TestResponse::Ok {}
}

fn handle_activate_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !dispatch_semantics_action(
        pipeline
            .prev_ir
            .as_ref()
            .expect("selector resolved from rendered IR"),
        runtime,
        record.id,
        &record.semantics,
        ActionTrigger::Default,
        ActionInput::None,
    ) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target has no default semantic action",
            vec![(record, Some("missing Default action".into()))],
        );
    }
    fission_test_driver::TestResponse::Ok {}
}

fn handle_focus_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let Some(ir) = pipeline.prev_ir.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !record.semantics.focusable {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not focusable",
            vec![(record, Some("not focusable".into()))],
        );
    }
    set_focus_for_test(runtime, ir, record.id, &record.semantics);
    if let Some(layout) = pipeline.last_snapshot.as_ref() {
        runtime.update_focused_ime_state(ir, layout);
    }
    fission_test_driver::TestResponse::Ok {}
}

fn handle_fill_text_selector(
    query: &fission_test_driver::SelectorQuery,
    text: &str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    record_web_test_diagnostic(450, 0);
    let Some(ir) = pipeline.prev_ir.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    record_web_test_diagnostic(451, ir.nodes.len() as u32);
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    record_web_test_diagnostic(452, 0);
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if record.semantics.read_only {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::ReadOnly,
            "selector target is read-only",
            vec![(record, Some("read-only".into()))],
        );
    }
    if !record.semantics.supports_text_editing() {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not a text input",
            vec![(record, Some("not a text input".into()))],
        );
    }
    let Some(layout) = pipeline.last_snapshot.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no layout snapshot available",
            vec![(record, None)],
        );
    };
    record_web_test_diagnostic(453, 0);
    if set_text_value_for_test(runtime, ir, layout, &record, text) {
        record_web_test_diagnostic(454, 1);
        fission_test_driver::TestResponse::Ok {}
    } else {
        record_web_test_diagnostic(454, 0);
        selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "text input edit could not be dispatched",
            vec![(
                record,
                Some("text input action unavailable or rejected".into()),
            )],
        )
    }
}

fn handle_toggle_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !matches!(record.semantics.role, Role::Checkbox | Role::Switch) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not a checkbox or switch",
            vec![(record, Some("not toggleable".into()))],
        );
    }
    if !dispatch_semantics_action(
        pipeline
            .prev_ir
            .as_ref()
            .expect("selector resolved from rendered IR"),
        runtime,
        record.id,
        &record.semantics,
        ActionTrigger::Default,
        ActionInput::None,
    ) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target has no toggle action",
            vec![(record, Some("missing Default action".into()))],
        );
    }
    fission_test_driver::TestResponse::Ok {}
}

/// Build the response for a GetText query.
fn build_get_text_response(
    pipeline: &Pipeline,
    scroll: &fission_core::ScrollStateMap,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::{TestResponse, TextItem};
    let mut items = Vec::new();
    if let (Some(ir), Some(snap)) = (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref()) {
        let mut reachable = std::collections::HashSet::new();
        let mut stack = ir.root.into_iter().collect::<Vec<_>>();
        while let Some(node_id) = stack.pop() {
            if !reachable.insert(node_id) {
                continue;
            }
            if let Some(node) = ir.nodes.get(&node_id) {
                stack.extend(node.children.iter().copied());
            }
        }

        for id in reachable {
            let Some(node) = ir.nodes.get(&id) else {
                continue;
            };
            let text_content = match &node.op {
                fission_ir::Op::Paint(fission_ir::PaintOp::DrawText { text, .. }) => {
                    Some(text.clone())
                }
                fission_ir::Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. }) => {
                    Some(runs.iter().map(|r| r.text.clone()).collect::<String>())
                }
                _ => None,
            };
            if let Some(text) = text_content {
                if text.is_empty() {
                    continue;
                }
                let check_id = node.parent.unwrap_or(id);
                let rect = visual_rect_for_node(ir, snap, scroll, check_id)
                    .or_else(|| visual_rect_for_node(ir, snap, scroll, id));
                let (x, y, w, h) = rect
                    .filter(|r| rect_visible_in_scroll_ancestors(ir, snap, scroll, id, *r))
                    .map(|r| (r.x(), r.y(), r.width(), r.height()))
                    .unwrap_or((0.0, 0.0, 0.0, 0.0));
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                items.push(TextItem {
                    text,
                    x,
                    y,
                    width: w,
                    height: h,
                });
            }
        }
    }
    TestResponse::Text { items }
}

fn find_visible_text_center(
    pipeline: &Pipeline,
    scroll: &fission_core::ScrollStateMap,
    text: &str,
) -> Option<(f32, f32)> {
    let fission_test_driver::TestResponse::Text { items } =
        build_get_text_response(pipeline, scroll)
    else {
        return None;
    };
    items
        .into_iter()
        .find(|item| item.text.contains(text) && item.width > 0.0 && item.height > 0.0)
        .map(|item| (item.x + item.width / 2.0, item.y + item.height / 2.0))
}

/// Build the response for a GetTree query.
fn build_get_tree_response(
    pipeline: &Pipeline,
    runtime: &fission_core::Runtime,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::TestResponse;
    if let (Some(ir), Some(snap)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let nodes = collect_semantic_records_with_runtime(ir, snap, runtime)
            .into_iter()
            .map(|record| record.node)
            .collect();
        TestResponse::Tree { nodes }
    } else {
        TestResponse::Tree { nodes: Vec::new() }
    }
}

/// Handle TapText — find text in the IR, tap at its center.
fn handle_tap_text(
    text: &str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::TestResponse;
    if let (Some(ir), Some(snap)) = (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref()) {
        if let Some((cx, cy)) =
            find_visible_text_center(pipeline, &runtime.runtime_state.scroll, text)
        {
            let point = LayoutPoint::new(cx, cy);
            let _ = runtime.handle_input(
                InputEvent::Pointer(PointerEvent::Down {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                ir,
                snap,
            );
            let _ = runtime.handle_input(
                InputEvent::Pointer(PointerEvent::Up {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                ir,
                snap,
            );
            TestResponse::Ok {}
        } else {
            TestResponse::Error {
                message: format!("text '{}' not found", text),
            }
        }
    } else {
        TestResponse::Error {
            message: "no frame rendered yet".into(),
        }
    }
}

fn wrap_portal_for_viewport(
    id: Option<WidgetId>,
    node: fission_core::Widget,
    env: &Env,
) -> fission_core::Widget {
    let builder = fission_core::ui::Container::new(node)
        .width(env.viewport_size.width)
        .height(env.viewport_size.height);
    if let Some(id) = id {
        builder.id(fission_ir::WidgetId::derived(id.as_u128(), &[0x0000_F001]))
    } else {
        builder.into()
    }
}

fn texture_plan_fits_device_limits(
    plan: &crate::pipeline::CompositorTexturePlan,
    scale_factor: f64,
    max_texture_dimension_2d: u32,
) -> bool {
    if plan.scene.is_some() {
        let width = ((plan.bounds.size.width as f64 * scale_factor).ceil() as u32).max(1);
        let height = ((plan.bounds.size.height as f64 * scale_factor).ceil() as u32).max(1);
        if width > max_texture_dimension_2d || height > max_texture_dimension_2d {
            return false;
        }
    }
    plan.children
        .iter()
        .all(|child| texture_plan_fits_device_limits(child, scale_factor, max_texture_dimension_2d))
}

fn texture_plans_fit_device_limits(
    plans: &[crate::pipeline::CompositorTexturePlan],
    scale_factor: f64,
    max_texture_dimension_2d: u32,
) -> bool {
    plans
        .iter()
        .all(|plan| texture_plan_fits_device_limits(plan, scale_factor, max_texture_dimension_2d))
}

pub type KeyHandler<S> = Arc<dyn Fn(&mut S, &fission_core::KeyCode, u8) -> bool + Send + Sync>;
pub type FrameHook<S> = Arc<dyn Fn(&mut S) -> bool + Send + Sync>;

pub struct WinitApp<S: GlobalState, W>
where
    W: Clone + Into<Widget>,
{
    runtime: Runtime,
    layout_engine: LayoutEngine,
    root_widget: W,
    root_widget_id: WidgetId,
    env: Env,
    pipeline: Pipeline,
    measurer: Arc<VelloTextMeasurer>,
    #[cfg(target_arch = "wasm32")]
    clipboard: Arc<DesktopClipboard>,
    sync_env: Option<Arc<dyn Fn(&S, &mut Env) + Send + Sync>>,
    key_handler: Option<KeyHandler<S>>,
    frame_hook: Option<FrameHook<S>>,
    presented_frame_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    native_surface_handlers: NativeSurfaceRegistry,
    title: String,
    #[cfg(all(
        feature = "filesystem",
        not(target_arch = "wasm32"),
        not(any(target_os = "android", target_os = "ios"))
    ))]
    native_directory_persistence: file_system::NativeDirectoryPersistence,
    initial_maximized: bool,
    decorations: bool,
    web_mount_selector: Option<String>,
    browser_defaults: BrowserDefaults,
    web_navigation: WebNavigationConfig,
    test_control_port: Option<u16>,
    test_control_token: Option<String>,
    /// Channel pair for receiving completed background effect results.
    effect_result_tx: mpsc::Sender<AsyncMessage>,
    effect_result_rx: mpsc::Receiver<AsyncMessage>,
    async_registry: AsyncRegistry,
    startup_action: Option<ActionEnvelope>,
    #[cfg(feature = "tray")]
    tray_config: Option<tray::TrayConfig<S>>,
    #[cfg(all(feature = "application-menu", target_os = "macos"))]
    application_menu_config: Option<application_menu::ApplicationMenuConfig>,
    deep_link_config: DeepLinkConfig,
    startup_deep_links: Vec<DeepLink>,
    startup_notification_responses: Vec<NotificationResponse>,
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    window_factory: Option<Arc<dyn Fn() -> WinitApp<S, W>>>,
    _phantom: std::marker::PhantomData<S>,
}

impl<S, W> WinitApp<S, W>
where
    S: GlobalState + Default,
    W: Clone + Into<Widget> + 'static,
{
    pub fn new(root_widget: W) -> Self {
        Self::new_with_global_state(root_widget, S::default())
    }

    pub fn new_with_global_state(root_widget: W, global_state: S) -> Self {
        let mut runtime = Runtime::default();
        runtime.editing_convention = web_input::host_text_editing_convention();
        runtime.add_global_state(Box::new(global_state)).unwrap();

        let font_cx = Arc::new(Mutex::new(build_font_context()));
        register_packaged_fonts(&font_cx, fonts::default_font_faces());
        let measurer = Arc::new(VelloTextMeasurer::new_with_default_family(
            font_cx.clone(),
            fonts::DEFAULT_FONT_FAMILY,
        ));
        let env = Env::new(measurer.clone() as Arc<dyn fission_layout::TextMeasurer>);
        let clipboard = Arc::new(DesktopClipboard::new());

        let layout_engine = LayoutEngine::new().with_measurer(measurer.clone());
        let runtime = runtime
            .with_measurer(measurer.clone())
            .with_clipboard(clipboard.clone());

        let (effect_result_tx, effect_result_rx) = mpsc::channel();
        let mut async_registry = AsyncRegistry::new();
        register_builtin_operation_capabilities(&mut async_registry);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        incoming_files::register_open_incoming_file(&mut async_registry);
        #[cfg(all(
            feature = "filesystem",
            not(target_arch = "wasm32"),
            not(any(target_os = "android", target_os = "ios"))
        ))]
        let native_directory_persistence =
            file_system::register_file_system_capabilities(&mut async_registry, "Fission");

        Self {
            runtime,
            layout_engine,
            root_widget,
            root_widget_id: WidgetId::app_root(),
            env,
            pipeline: Pipeline::new(),
            measurer,
            #[cfg(target_arch = "wasm32")]
            clipboard,
            sync_env: None,
            key_handler: None,
            frame_hook: None,
            presented_frame_hook: None,
            native_surface_handlers: NativeSurfaceRegistry::default(),
            title: "Fission".into(),
            #[cfg(all(
                feature = "filesystem",
                not(target_arch = "wasm32"),
                not(any(target_os = "android", target_os = "ios"))
            ))]
            native_directory_persistence,
            initial_maximized: false,
            decorations: true,
            web_mount_selector: None,
            browser_defaults: BrowserDefaults::NONE,
            web_navigation: WebNavigationConfig::default(),
            test_control_port: None,
            test_control_token: None,
            effect_result_tx,
            effect_result_rx,
            async_registry,
            startup_action: None,
            #[cfg(feature = "tray")]
            tray_config: None,
            #[cfg(all(feature = "application-menu", target_os = "macos"))]
            application_menu_config: None,
            deep_link_config: DeepLinkConfig::default(),
            startup_deep_links: Vec::new(),
            startup_notification_responses: Vec::new(),
            #[cfg(all(
                not(target_arch = "wasm32"),
                not(target_os = "android"),
                not(target_os = "ios")
            ))]
            window_factory: None,
            _phantom: std::marker::PhantomData,
        }
    }

    /// Registers a factory that creates a fully independent app state and root
    /// for each additional native window requested through `WindowCommand::Create`.
    ///
    /// The returned app contributes its own runtime, layout engine, pipeline,
    /// focus, accessibility, and input state. Host-level event-loop services
    /// remain shared by the shell.
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    pub fn with_window_factory<F>(mut self, factory: F) -> Self
    where
        F: Fn() -> Self + 'static,
    {
        self.window_factory = Some(Arc::new(factory));
        self
    }

    pub fn with_global_state(mut self, global_state: S) -> Self {
        *self.runtime.get_global_state_mut::<S>().expect(
            "Fission global state must be registered before WinitApp::with_global_state is called",
        ) = global_state;
        self
    }

    /// Sets the stable identity namespace for the application's authored root.
    ///
    /// The default is [`WidgetId::app_root`]. An explicit ID set directly on
    /// the root widget remains authoritative.
    pub fn with_root_id(mut self, root_id: WidgetId) -> Self {
        self.root_widget_id = root_id;
        self
    }

    pub fn with_key_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn(&mut S, &fission_core::KeyCode, u8) -> bool + Send + Sync + 'static,
    {
        self.key_handler = Some(Arc::new(handler));
        self
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self.env.window.title = fission_core::WindowTitle::plain(self.title.clone());
        #[cfg(all(
            feature = "filesystem",
            not(target_arch = "wasm32"),
            not(any(target_os = "android", target_os = "ios"))
        ))]
        self.native_directory_persistence
            .set_application_name(&self.title);
        self
    }

    /// Requests that the native window start maximized.
    ///
    /// This is opt-in and defaults to `false`. The desktop window manager may
    /// choose whether to honor the request.
    pub fn with_initial_maximized(mut self, maximized: bool) -> Self {
        self.initial_maximized = maximized;
        self
    }

    /// Sets native window decorations. Desktop apps may provide a custom title bar.
    pub fn with_decorations(mut self, decorations: bool) -> Self {
        self.decorations = decorations;
        self
    }

    pub fn with_test_control_port(mut self, port: u16) -> Self {
        self.test_control_port = Some(port);
        self
    }

    /// Protects the native test-control endpoint with a bearer capability.
    pub fn with_test_control_token(mut self, token: impl Into<String>) -> Self {
        self.test_control_token = Some(token.into());
        self
    }

    pub fn with_mount_selector(mut self, selector: impl Into<String>) -> Self {
        self.web_mount_selector = Some(selector.into());
        self
    }

    /// Selectively delegates browser behavior while Fission continues to own
    /// all other Web input defaults.
    pub fn with_browser_defaults(mut self, defaults: BrowserDefaults) -> Self {
        self.browser_defaults = defaults;
        self
    }

    /// Mutate the initial application state before the first frame.
    pub fn with_state_init<F>(mut self, init: F) -> Self
    where
        F: FnOnce(&mut S),
    {
        if let Some(state) = self.runtime.get_global_state_mut::<S>() {
            init(state);
        }
        self
    }

    pub fn with_env(mut self, env: Env) -> Self {
        self.env = env;
        self
    }

    pub fn with_design_system<D: fission_theme::DesignSystem>(
        mut self,
        mode: fission_theme::DesignMode,
    ) -> Self {
        register_packaged_fonts(&self.measurer.font_cx(), D::font_faces());
        self.env.theme = D::theme(mode);
        self
    }

    /// Chooses Fission's own look on every platform (the default) or the host
    /// platform's native look: Cupertino on macOS and iOS, Material Design 3 on
    /// Android, Fluent 2 on Windows. Other platforms keep Fission's look.
    ///
    /// The choice is recorded on `Env::platform_look`, so an app's
    /// `with_sync_env` can re-apply it when the system switches light and dark.
    pub fn with_platform_look(
        mut self,
        look: fission_theme::PlatformLook,
        mode: fission_theme::DesignMode,
    ) -> Self {
        let platform = self.env.host_platform;
        register_packaged_fonts(&self.measurer.font_cx(), look.font_faces(platform));
        self.env.platform_look = look;
        self.env.theme = look.theme(platform, mode);
        self
    }

    /// Registers packaged application font faces with both text measurement
    /// and rendering before the first frame.
    pub fn with_fonts(self, fonts: &'static [fission_theme::PackagedFont]) -> Self {
        register_packaged_fonts(&self.measurer.font_cx(), fonts);
        self
    }

    pub fn with_sync_env<F>(mut self, f: F) -> Self
    where
        F: Fn(&S, &mut Env) + Send + Sync + 'static,
    {
        self.sync_env = Some(Arc::new(f));
        self
    }

    /// Register a hook that runs on every `AboutToWait` event with mutable
    /// access to the application state.  Return `true` to request a redraw.
    /// Useful for polling background services (e.g. LSP) between key events.
    pub fn with_frame_hook<F>(mut self, f: F) -> Self
    where
        F: Fn(&mut S) -> bool + Send + Sync + 'static,
    {
        self.frame_hook = Some(Arc::new(f));
        self
    }

    /// Registers a lightweight callback after each native frame is presented.
    /// The callback runs on the event-loop thread and must not block or request
    /// another redraw.
    pub fn with_presented_frame_hook<F>(mut self, f: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.presented_frame_hook = Some(Arc::new(f));
        self
    }

    /// Registers an extension that presents opaque `EmbedKind::Custom`
    /// surfaces in this native host.
    pub fn with_native_surface_handler<H>(mut self, handler: H) -> Self
    where
        H: NativeSurfaceHandler + 'static,
    {
        self.native_surface_handlers.register(handler);
        self
    }

    pub fn with_async<F>(mut self, configure: F) -> Self
    where
        F: FnOnce(&mut AsyncRegistry),
    {
        configure(&mut self.async_registry);
        self
    }

    /// Registers the host implementation used for notification effects.
    ///
    /// `host` receives requests emitted by `ctx.effects.notifications()`. Use
    /// this to install a real OS/browser notification provider in a shell, or a
    /// deterministic memory provider in tests.
    pub fn with_notification_host<H>(mut self, host: H) -> Self
    where
        H: NotificationHost,
    {
        notifications::register_notification_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Configures the explicit AppUserModelID used by unpackaged Windows apps.
    ///
    /// Packaged Windows apps continue to use their package identity. For an
    /// ordinary desktop installer, this value must also be assigned to the
    /// app's Start Menu shortcut as `System.AppUserModel.ID`. Windows limits
    /// AppUserModelIDs to 128 characters and does not allow spaces.
    ///
    /// This setting has no effect on non-Windows targets.
    pub fn with_windows_app_user_model_id(self, app_user_model_id: impl Into<String>) -> Self {
        #[cfg(target_os = "windows")]
        {
            let mut app = self;
            notifications::register_notification_capabilities(
                &mut app.async_registry,
                Arc::new(
                    notifications::native_notification_host_with_windows_app_user_model_id(
                        app_user_model_id,
                    ),
                ),
            );
            app
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = app_user_model_id;
            self
        }
    }

    /// Registers the host implementation used for NFC effects.
    ///
    /// `host` owns scanning, writing, emulation, and cancellation. Install a
    /// provider only for targets or attached reader hardware that can satisfy the
    /// NFC contract.
    pub fn with_nfc_host<H>(mut self, host: H) -> Self
    where
        H: NfcHost,
    {
        nfc::register_nfc_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for biometric authentication effects.
    ///
    /// `host` should map Fission requests to the platform local-authentication
    /// system and return typed errors for missing enrollment, cancellation, or
    /// unsupported hardware.
    pub fn with_biometric_host<H>(mut self, host: H) -> Self
    where
        H: BiometricHost,
    {
        biometric::register_biometric_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for passkey/WebAuthn effects.
    ///
    /// `host` should map Fission registration and authentication requests to
    /// the platform credential APIs and return WebAuthn data for server-side
    /// verification. It should not treat local biometric unlock as proof of
    /// identity without server verification.
    pub fn with_passkey_host<H>(mut self, host: H) -> Self
    where
        H: PasskeyHost,
    {
        passkey::register_passkey_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for Bluetooth effects.
    ///
    /// `host` owns adapter state, permission, scanning, connecting, reads, writes,
    /// and advertising. Use this boundary to keep platform Bluetooth APIs out of
    /// shared app reducers.
    pub fn with_bluetooth_host<H>(mut self, host: H) -> Self
    where
        H: BluetoothHost,
    {
        bluetooth::register_bluetooth_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for barcode scanner effects.
    ///
    /// `host` may run live camera scanning, decode supplied image streams, or both.
    /// Reducers should rely on this provider instead of depending on a specific
    /// camera or decoder library.
    pub fn with_barcode_scanner_host<H>(mut self, host: H) -> Self
    where
        H: BarcodeScannerHost,
    {
        barcode::register_barcode_scanner_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for camera and flashlight effects.
    ///
    /// `host` owns camera availability, permission, photo capture, torch control,
    /// and cancellation. Use memory hosts for tests and real OS providers for
    /// production shells.
    pub fn with_camera_host<H>(mut self, host: H) -> Self
    where
        H: CameraHost,
    {
        camera::register_camera_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for clipboard effects.
    ///
    /// `host` owns text and typed clipboard access. This is useful for tests,
    /// custom shells, or platforms where clipboard behavior differs from the
    /// default desktop provider.
    pub fn with_clipboard_host<H>(mut self, host: H) -> Self
    where
        H: ClipboardHost,
    {
        clipboard::register_clipboard_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for geolocation effects.
    ///
    /// `host` owns permission checks and current-position requests. It should map
    /// Fission accuracy and cache controls to the platform location service where
    /// available.
    pub fn with_geolocation_host<H>(mut self, host: H) -> Self
    where
        H: GeolocationHost,
    {
        geolocation::register_geolocation_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for haptic feedback effects.
    ///
    /// `host` owns impact, notification, selection, and pattern playback. It
    /// should return unsupported errors on devices without tactile hardware.
    pub fn with_haptic_host<H>(mut self, host: H) -> Self
    where
        H: HapticHost,
    {
        haptics::register_haptic_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for microphone effects.
    ///
    /// `host` owns input-device availability, permission, bounded recording, and
    /// cancellation. Keep recording code behind this provider boundary.
    pub fn with_microphone_host<H>(mut self, host: H) -> Self
    where
        H: MicrophoneHost,
    {
        microphone::register_microphone_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for Wi-Fi effects.
    ///
    /// `host` owns adapter availability, permission, scanning, connection, and
    /// disconnection. Platform Wi-Fi APIs are permission-sensitive, so unsupported
    /// and denied states should be reported explicitly.
    pub fn with_wifi_host<H>(mut self, host: H) -> Self
    where
        H: WifiHost,
    {
        wifi::register_wifi_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    /// Registers the host implementation used for volume-control effects.
    ///
    /// `host` maps Fission volume streams to the platform mixer or media control
    /// model. It should return unsupported errors when the target cannot expose
    /// system volume control to apps.
    pub fn with_volume_host<H>(mut self, host: H) -> Self
    where
        H: VolumeHost,
    {
        volume::register_volume_capabilities(&mut self.async_registry, Arc::new(host));
        self
    }

    pub fn with_startup_action<A: Action>(mut self, action: A) -> Self {
        self.startup_action = Some(action.into());
        self
    }

    /// Configures browser path/hash parsing and the deployment base path.
    pub fn with_web_navigation(mut self, config: WebNavigationConfig) -> Self {
        self.web_navigation = config;
        self
    }

    #[cfg(feature = "tray")]
    pub fn with_tray(mut self, config: tray::TrayConfig<S>) -> Self {
        self.tray_config = Some(config);
        self
    }

    #[cfg(all(feature = "application-menu", target_os = "macos"))]
    /// Installs a native application menu that dispatches app-owned actions.
    pub fn with_application_menu(
        mut self,
        config: application_menu::ApplicationMenuConfig,
    ) -> Self {
        self.application_menu_config = Some(config);
        self
    }

    /// Installs the deep-link filter used by this shell.
    ///
    /// `config` declares accepted schemes, domains, and path prefixes. The shell
    /// uses it to classify inbound links before dispatching `DeepLinkReceived`
    /// actions into the app.
    pub fn with_deep_link_config(mut self, config: DeepLinkConfig) -> Self {
        self.deep_link_config = config;
        self
    }

    /// Adds one accepted custom deep-link scheme.
    ///
    /// `scheme` is normalized by `DeepLinkConfig`. Use this for app-specific
    /// routes such as `myapp://item/123`.
    pub fn with_deep_link_scheme(mut self, scheme: impl Into<String>) -> Self {
        self.deep_link_config = self.deep_link_config.scheme(scheme);
        self
    }

    /// Adds one accepted HTTP or HTTPS deep-link domain.
    ///
    /// `domain` is normalized by `DeepLinkConfig`. Use this for verified app
    /// links, universal links, or web URLs that should enter the app.
    pub fn with_deep_link_domain(mut self, domain: impl Into<String>) -> Self {
        self.deep_link_config = self.deep_link_config.domain(domain);
        self
    }

    /// Queues a deep link to dispatch after the app starts.
    ///
    /// Use this from host startup code when the platform launched the app because
    /// of an external URL. The link is delivered through the normal action path.
    pub fn with_startup_deep_link(mut self, link: DeepLink) -> Self {
        self.startup_deep_links.push(link);
        self
    }

    /// Queues a notification response to dispatch after the app starts.
    ///
    /// Use this when a notification action or tap launched the app. The response
    /// is delivered as `NotificationResponseReceived` through the normal reducer
    /// path.
    pub fn with_startup_notification_response(mut self, response: NotificationResponse) -> Self {
        self.startup_notification_responses.push(response);
        self
    }

    /// Registers a reducer handler for inbound deep links.
    ///
    /// `handler` receives `DeepLinkReceived` actions from startup links and
    /// runtime host events. Use it to update routing state rather than parsing
    /// deep links inside widgets.
    pub fn on_deep_link<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, DeepLinkReceived> + Send + Sync + 'static,
    {
        let mut registry = ActionRegistry::<S>::new();
        registry.register(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    /// Registers a reducer for files delivered by the operating system.
    ///
    /// The action contains display metadata and an opaque file capability.
    /// Read the contents through `OPEN_INCOMING_FILE`; native URI and security
    /// scope details remain owned by the shell.
    pub fn on_incoming_file<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, fission_core::IncomingFileReceived>
            + Send
            + Sync
            + 'static,
    {
        let mut registry = ActionRegistry::<S>::new();
        registry.register(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    /// Registers a reducer handler for notification responses.
    ///
    /// `handler` receives `NotificationResponseReceived` actions when the user
    /// taps or acts on a notification. Use it to route the user or process action
    /// ids in normal app state.
    pub fn on_notification_response<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, NotificationResponseReceived>
            + Send
            + Sync
            + 'static,
    {
        let mut registry = ActionRegistry::<S>::new();
        registry.register(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    /// Register a reducer for host/shell route changes.
    ///
    /// The host dispatches [`fission_core::ShellRouteChanged`] when navigation
    /// updates. Applications should store route data in state and render the
    /// corresponding screen.
    pub fn with_route_handler(
        mut self,
        handler: fission_core::registry::Handler<S, fission_core::ShellRouteChanged>,
    ) -> Self {
        let mut registry = ActionRegistry::<S>::new();
        registry.register::<fission_core::ShellRouteChanged, _>(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    pub fn register_reducer(
        &mut self,
        action_id: ActionId,
        reducer: fission_core::action::Reducer<S>,
    ) -> Result<()> {
        self.runtime.register_reducer::<S>(action_id, reducer)
    }

    pub fn absorb_registry(&mut self, registry: fission_core::ActionRegistry<S>) {
        self.runtime.absorb_persistent_registry(registry);
    }

    /// Replaces the default key/value store with an application provider.
    #[cfg(all(feature = "store", not(target_arch = "wasm32")))]
    pub fn with_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::StoreProvider + Send + Sync,
    {
        fission_shell::store_host::register_store_provider(
            &mut self.async_registry,
            Arc::new(provider),
        );
        self
    }

    /// Replaces the default key/value store with an application provider.
    #[cfg(all(feature = "store", target_arch = "wasm32"))]
    pub fn with_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::StoreProvider + Send + Sync,
    {
        fission_shell::store_host::register_store_provider(
            &mut self.async_registry,
            Arc::new(provider),
        );
        self
    }

    /// Replaces the default SQLite provider with a provider that proves SQL support.
    #[cfg(all(feature = "store-sql", not(target_arch = "wasm32")))]
    pub fn with_sql_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::SqlStoreProvider + Send + Sync,
    {
        fission_shell::store_host::register_sql_store_provider(
            &mut self.async_registry,
            Arc::new(provider),
        );
        self
    }

    /// Replaces the default SQLite provider with a provider that proves SQL support.
    #[cfg(all(feature = "store-sql", target_arch = "wasm32"))]
    pub fn with_sql_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::SqlStoreProvider + Send + Sync,
    {
        fission_shell::store_host::register_sql_store_provider(
            &mut self.async_registry,
            Arc::new(provider),
        );
        self
    }

    pub fn run(self) -> Result<()> {
        self.run_inner(
            #[cfg(target_os = "android")]
            None,
        )
    }

    #[cfg(target_os = "android")]
    pub fn run_with_android_app(self, android_app: AndroidApp) -> Result<()> {
        self.run_inner(Some(android_app))
    }

    fn run_inner(
        mut self,
        #[cfg(target_os = "android")] android_app: Option<AndroidApp>,
    ) -> Result<()> {
        #[cfg(target_arch = "wasm32")]
        web_console::install();
        diag::init_from_env();
        #[cfg(all(
            feature = "store-sqlite-native",
            not(target_arch = "wasm32"),
            not(target_os = "android")
        ))]
        fission_shell::store_host::register_default_native_store(
            &mut self.async_registry,
            &self.title,
        )?;
        #[cfg(all(feature = "store-sqlite-native", target_os = "android"))]
        {
            if !self
                .async_registry
                .has_operation_capability(fission_core::SQL_QUERY)
            {
                let data_directory = android_app
                    .as_ref()
                    .and_then(AndroidApp::internal_data_path)
                    .ok_or_else(|| {
                        anyhow::anyhow!("Android did not expose its internal data path")
                    })?;
                fission_shell::store_host::register_native_store_at_path(
                    &mut self.async_registry,
                    data_directory.join("fission/store.sqlite3"),
                )?;
            }
        }
        #[cfg(all(feature = "store-sqlite-web", target_arch = "wasm32"))]
        fission_shell::store_host::register_default_web_store(&mut self.async_registry);
        #[cfg(target_arch = "wasm32")]
        set_web_global_json("__FISSION_RENDERED_FRAME_COUNT", &0_u64);
        diag::emit(
            diag::DiagCategory::Frame,
            diag::DiagLevel::Info,
            diag::DiagEventKind::FrameStart { root: None },
        );

        // Build event loop with TestEvent as the user event type.
        // This allows the test control server to inject events via EventLoopProxy.
        let background_test_mode = std::env::var_os("FISSION_BACKGROUND_TEST").is_some();
        let mut event_loop_builder = EventLoop::<TestEvent>::with_user_event();
        #[cfg(target_os = "android")]
        if let Some(app) = android_app.as_ref() {
            android_text_input::install(app);
            android_capabilities::register_android_operation_capabilities(
                &mut self.async_registry,
                app,
            );
            android_incoming_files::mark_runtime_ready(app);
        }
        #[cfg(target_os = "android")]
        if let Some(app) = android_app {
            event_loop_builder.with_android_app(app);
        }
        #[cfg(all(feature = "tray", not(target_os = "android")))]
        let tray_skip_taskbar = self
            .tray_config
            .as_ref()
            .map(|config| tray::should_skip_taskbar(config.app_switcher_policy, true))
            .unwrap_or(false);
        #[cfg(any(not(feature = "tray"), target_os = "android"))]
        let tray_skip_taskbar = false;
        #[cfg(all(feature = "tray", target_os = "macos"))]
        let tray_starts_as_accessory = self
            .tray_config
            .as_ref()
            .map(|config| tray::macos_starts_as_accessory(config.app_switcher_policy))
            .unwrap_or(false);
        #[cfg(any(not(feature = "tray"), not(target_os = "macos")))]
        let tray_starts_as_accessory = false;
        #[cfg(target_os = "macos")]
        if background_test_mode || tray_starts_as_accessory {
            event_loop_builder.with_activation_policy(ActivationPolicy::Accessory);
            event_loop_builder.with_activate_ignoring_other_apps(false);
            event_loop_builder.with_default_menu(false);
        }
        #[cfg(all(feature = "application-menu", target_os = "macos"))]
        if self.application_menu_config.is_some() {
            event_loop_builder.with_default_menu(false);
        }
        let event_loop = event_loop_builder
            .build()
            .map_err(|e| anyhow::anyhow!("Event loop error: {}", e))?;
        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
        event_loop.set_wait_until_strategy(WaitUntilStrategy::Worker);
        #[cfg(target_arch = "wasm32")]
        let web_navigation_config = self.web_navigation.clone();
        let event_proxy = event_loop.create_proxy();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        incoming_files::install_event_proxy(event_proxy.clone());
        #[cfg(target_os = "ios")]
        ios_incoming_files::install();
        #[cfg(target_arch = "wasm32")]
        let browser_route_queue = Rc::new(RefCell::new(VecDeque::new()));
        #[cfg(target_arch = "wasm32")]
        let web_link_activation_queue = Rc::new(RefCell::new(VecDeque::new()));
        #[cfg(target_arch = "wasm32")]
        let (initial_browser_route, initial_browser_strategy) =
            navigation::current_browser_location(&web_navigation_config)
                .map_err(anyhow::Error::msg)?;
        #[cfg(target_arch = "wasm32")]
        let active_web_route_strategy = Rc::new(Cell::new(initial_browser_strategy));
        #[cfg(target_arch = "wasm32")]
        let web_navigation_listeners = {
            let mut listeners = Vec::<Closure<dyn FnMut(web_sys::Event)>>::new();
            if let Some(browser_window) = web_sys::window() {
                for event_name in ["popstate", "hashchange"] {
                    let queue = browser_route_queue.clone();
                    let strategy = active_web_route_strategy.clone();
                    let proxy = event_proxy.clone();
                    let config = web_navigation_config.clone();
                    let listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
                        match navigation::current_browser_location(&config) {
                            Ok((location, resolved)) => {
                                strategy.set(resolved);
                                queue.borrow_mut().push_back(location);
                                send_wake_event(&proxy);
                            }
                            Err(error) => eprintln!(
                                "fission-shell-winit: browser route change failed: {error}"
                            ),
                        }
                    }) as Box<dyn FnMut(_)>);
                    browser_window
                        .add_event_listener_with_callback(
                            event_name,
                            listener.as_ref().unchecked_ref(),
                        )
                        .map_err(|error| anyhow::anyhow!(js_error_to_string(error)))?;
                    listeners.push(listener);
                }
            }
            listeners
        };
        #[cfg(target_arch = "wasm32")]
        let web_motion_preference_changed = Rc::new(Cell::new(false));
        #[cfg(target_arch = "wasm32")]
        let web_motion_preference_listener = {
            if let Some(query) = platform_motion_preference::browser_query() {
                let changed = web_motion_preference_changed.clone();
                let proxy = event_proxy.clone();
                let listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
                    changed.set(true);
                    send_wake_event(&proxy);
                }) as Box<dyn FnMut(_)>);
                query
                    .add_event_listener_with_callback("change", listener.as_ref().unchecked_ref())
                    .map_err(|error| anyhow::anyhow!(js_error_to_string(error)))?;
                Some((query, listener))
            } else {
                None
            }
        };
        #[cfg(target_os = "macos")]
        let notification_response_queue = Arc::new(Mutex::new(VecDeque::new()));
        #[cfg(target_os = "macos")]
        notifications::install_notification_response_handler({
            let queue = notification_response_queue.clone();
            let proxy = event_proxy.clone();
            Arc::new(move |response| {
                if let Ok(mut queue) = queue.lock() {
                    queue.push_back(response);
                }
                send_wake_event(&proxy);
            })
        });
        #[cfg(any(
            feature = "tray",
            all(feature = "application-menu", target_os = "macos")
        ))]
        let shared_tray_event_rx = Arc::new(Mutex::new({
            #[cfg(feature = "tray")]
            let has_tray_config = self.tray_config.is_some();
            #[cfg(not(feature = "tray"))]
            let has_tray_config = false;
            #[cfg(all(feature = "application-menu", target_os = "macos"))]
            let has_application_menu = self.application_menu_config.is_some();
            #[cfg(not(all(feature = "application-menu", target_os = "macos")))]
            let has_application_menu = false;
            (has_tray_config || has_application_menu)
                .then(|| tray::install_event_forwarders(event_proxy.clone()))
        }));
        #[cfg(feature = "tray")]
        let shared_tray_config = self.tray_config.clone();
        #[cfg(feature = "tray")]
        let shared_active_tray = Arc::new(Mutex::new(None::<tray::ActiveTray<S>>));
        let window_title = self.title.clone();
        #[cfg(all(feature = "application-menu", target_os = "macos"))]
        let shared_active_application_menu = Arc::new(Mutex::new(
            self.application_menu_config
                .clone()
                .map(|config| {
                    application_menu::ActiveApplicationMenu::build(config, &window_title, &self.env)
                })
                .transpose()?,
        ));
        let initial_maximized = self.initial_maximized;
        let decorations = self.decorations;
        let web_mount_selector = self.web_mount_selector.clone();
        let browser_defaults = self.browser_defaults;

        #[cfg(not(target_os = "android"))]
        let platform_window = build_window_before_run(
            &window_title,
            initial_maximized,
            decorations,
            background_test_mode,
            tray_skip_taskbar,
            &event_loop,
            web_mount_selector.as_deref(),
            browser_defaults,
        )?;
        #[cfg(target_os = "android")]
        let mut platform_window: Option<Arc<Window>> = None;

        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        let root_factory = self.window_factory.clone();
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        let shared_create_window_requests: window_controls::CreateWindowQueue =
            Arc::new(Mutex::new(Vec::new()));
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        let dispatcher_create_window_requests = shared_create_window_requests.clone();
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        let shared_active_window = Arc::new(Mutex::new(None::<WindowId>));
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        let dispatcher_active_window = shared_active_window.clone();

        let context_event_proxy = event_proxy.clone();
        let mut build_context = move |mut app: Self,
                                      platform_window: ActivePlatformWindow,
                                      _is_initial: bool|
              -> Result<(
            ActivePlatformWindow,
            Box<dyn FnMut(Event<TestEvent>, &EventLoopWindowTarget)>,
            Arc<std::sync::atomic::AtomicBool>,
        )> {
            let event_proxy = context_event_proxy.clone();
            #[cfg(target_os = "android")]
            let mut platform_window = platform_window;
            #[cfg(not(target_os = "android"))]
            let platform_window = platform_window;
            #[cfg(all(
                feature = "store-sqlite-native",
                not(target_arch = "wasm32"),
                not(target_os = "android"),
                not(target_os = "ios")
            ))]
            if !_is_initial {
                fission_shell::store_host::register_default_native_store(
                    &mut app.async_registry,
                    &app.title,
                )?;
            }
            #[cfg(target_os = "macos")]
            let notification_response_queue = notification_response_queue.clone();
            let close_requested = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let context_window = platform_window.clone();
            #[cfg(all(
                any(
                    feature = "tray",
                    all(feature = "application-menu", target_os = "macos")
                ),
                not(target_arch = "wasm32"),
                not(target_os = "android"),
                not(target_os = "ios")
            ))]
            let context_window_id = platform_window.active_window_id();
            #[cfg(all(
                any(
                    feature = "tray",
                    all(feature = "application-menu", target_os = "macos")
                ),
                not(target_arch = "wasm32"),
                not(target_os = "android"),
                not(target_os = "ios")
            ))]
            let shared_active_window = shared_active_window.clone();
            let mut accessibility_bridge = AccessibilityBridge::new(event_proxy.clone());
            #[cfg(any(
                feature = "tray",
                all(feature = "application-menu", target_os = "macos")
            ))]
            let tray_event_rx = shared_tray_event_rx.clone();
            #[cfg(feature = "tray")]
            let tray_config = shared_tray_config.clone();
            #[cfg(feature = "tray")]
            let active_tray = shared_active_tray.clone();
            #[cfg(all(feature = "application-menu", target_os = "macos"))]
            let active_application_menu = shared_active_application_menu.clone();
            #[cfg(all(
                not(target_arch = "wasm32"),
                not(target_os = "android"),
                not(target_os = "ios")
            ))]
            let create_window_requests = shared_create_window_requests.clone();
            let window_title = app.title.clone();
            let initial_maximized = app.initial_maximized;
            let decorations = app.decorations;
            let web_mount_selector = app.web_mount_selector.clone();
            let browser_defaults = app.browser_defaults;
            let ime_handler = Arc::new(DesktopImeHandler::default());
            app.runtime = app.runtime.with_ime_handler(ime_handler.clone());
            #[cfg(not(target_os = "android"))]
            ime_handler.set_window(Some(platform_window.clone()));
            #[cfg(target_arch = "wasm32")]
            let mut web_link_overlay = platform_window
                .canvas()
                .map(web_links::WebLinkOverlay::new)
                .transpose()
                .map_err(anyhow::Error::msg)?;

            // Rendering state is created lazily so Android can wait for a valid
            // native surface after the first resume event.
            #[cfg(target_os = "android")]
            if std::env::var_os("WGPU_BACKEND").is_none() {
                eprintln!("fission-shell-winit: forcing WGPU_BACKEND=gl on Android");
                std::env::set_var("WGPU_BACKEND", "gl");
            }
            #[cfg(not(target_arch = "wasm32"))]
            let mut render_cx = RenderContext::new();
            #[cfg(not(target_arch = "wasm32"))]
            let mut render_state: Option<RenderState<'_>> = None;
            #[cfg(target_arch = "wasm32")]
            let mut web_renderer: Option<WebRenderer> = None;
            #[cfg(target_arch = "wasm32")]
            let pending_webgpu_init: PendingWebGpuInit = Rc::new(RefCell::new(None));
            #[cfg(target_arch = "wasm32")]
            let mut webgpu_init_in_flight = false;
            #[cfg(target_arch = "wasm32")]
            let mut webgpu_init_started_at: Option<Instant> = None;
            #[cfg(target_arch = "wasm32")]
            let webgpu_init_generation = Rc::new(Cell::new(0_u64));
            #[cfg(target_arch = "wasm32")]
            let mut web_renderer_reported = false;
            #[cfg(target_arch = "wasm32")]
            let mut web_rendered_frames: u64 = 0;
            #[cfg(target_arch = "wasm32")]
            let mut webgpu_queue_backpressure = WebGpuQueueBackpressure::default();

            let mut runtime = app.runtime;
            let mut env = app.env;
            #[cfg(target_arch = "wasm32")]
            {
                env.current_route = initial_browser_route.clone();
                runtime.dispatch(
                    fission_core::ShellRouteChanged {
                        location: initial_browser_route,
                    }
                    .into(),
                    WidgetId::from_u128(0),
                )?;
            }
            #[cfg(not(target_arch = "wasm32"))]
            runtime.dispatch(
                fission_core::ShellRouteChanged {
                    location: env.current_route.clone(),
                }
                .into(),
                WidgetId::from_u128(0),
            )?;
            let mut startup_deep_links = app.startup_deep_links.clone();
            startup_deep_links.extend(collect_startup_deep_links(&app.deep_link_config));
            let startup_notification_responses = app.startup_notification_responses.clone();

            for link in startup_deep_links {
                runtime.dispatch(DeepLinkReceived { link }.into(), WidgetId::from_u128(0))?;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            for received in incoming_files::drain_pending() {
                runtime.dispatch(received.into(), WidgetId::from_u128(0))?;
            }
            for response in startup_notification_responses {
                runtime.dispatch(
                    NotificationResponseReceived { response }.into(),
                    WidgetId::from_u128(0),
                )?;
            }
            let mut layout_engine = app.layout_engine;
            let root_widget = app.root_widget;
            let root_widget_id = app.root_widget_id;
            env.window.title = fission_core::WindowTitle::plain(window_title.clone());
            let mut applied_window_title = window_title.clone();
            let mut pipeline = app.pipeline;
            let mut native_surface_handlers = app.native_surface_handlers;
            let measurer = app.measurer;
            let effect_result_tx = app.effect_result_tx;
            let effect_result_rx = app.effect_result_rx;
            let mut async_registry = app.async_registry;
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            let window_controls = window_controls::WindowControls::new(
                &mut async_registry,
                event_proxy.clone(),
                create_window_requests.clone(),
            );
            #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
            window_controls::register_unsupported(&mut async_registry);
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            let mut window_drag = window_controls::WindowDragState::default();
            let startup_action = app.startup_action;
            let mut startup_dispatched = false;
            let mut next_service_instance_id = 1_u64;
            let mut active_services: HashMap<ServiceKey, ActiveServiceHandle> = HashMap::new();
            let mut service_bindings: HashMap<ServiceBindingKey, ServiceBindings> = HashMap::new();

            #[cfg(not(target_os = "android"))]
            let video_backend = create_video_backend(Some(&platform_window));
            #[cfg(target_os = "android")]
            let video_backend = create_video_backend(platform_window.as_deref());
            #[cfg(not(target_os = "android"))]
            let web_backend = PlatformWebBackend::new(Some(&platform_window));
            #[cfg(target_os = "android")]
            let web_backend = PlatformWebBackend::new(platform_window.as_deref());
            let mut players: HashMap<WidgetId, ActivePlayer> = HashMap::new();

            let mut last_cursor_position: Option<PhysicalPosition<f64>> = None;
            #[cfg(target_arch = "wasm32")]
            let mut last_web_secondary_up: Option<(LayoutPoint, Instant)> = None;
            let mut touch_positions: HashMap<u64, PhysicalPosition<f64>> = HashMap::new();
            let max_fps = std::env::var("FISSION_MAX_FPS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(60);
            let min_frame = Duration::from_secs_f32(1.0 / max_fps as f32);
            let repeat_animation_fps = std::env::var("FISSION_REPEAT_ANIMATION_FPS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v > 0)
                .map(|v| v.min(max_fps))
                .unwrap_or(10);
            let repeat_animation_frame = Duration::from_secs_f32(1.0 / repeat_animation_fps as f32);
            let resize_fps = std::env::var("FISSION_RESIZE_FPS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| *v > 0)
                .map(|v| v.min(max_fps))
                .unwrap_or(60);
            let resize_frame = Duration::from_secs_f32(1.0 / resize_fps as f32);
            let resize_settle_delay = Duration::from_millis(
                std::env::var("FISSION_RESIZE_SETTLE_MS")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .filter(|v| *v > 0)
                    .unwrap_or(90),
            );
            let mut last_redraw_at = Instant::now()
                .checked_sub(min_frame)
                .unwrap_or_else(Instant::now);
            let mut redraw_pending = false;
            // Set while the window is covered and its surface cannot be acquired. Redraws pause
            // until the window is visible again instead of retrying every frame.
            let mut surface_occluded = false;
            let mut last_frame_time = Instant::now();
            let mut test_animations_paused = false;
            let mut pending_test_clock_advance_ms: Option<u64> = None;
            let blink_override = std::env::var("FISSION_TEXTINPUT_BLINK").ok();
            let blink_period = Duration::from_millis(
                std::env::var("FISSION_TEXTINPUT_BLINK_MS")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .filter(|v| *v > 0)
                    .unwrap_or(530),
            );
            let mut last_blink_toggle = Instant::now();
            let mut blink_focus_id: Option<WidgetId> = None;
            let text_trace_enabled = std::env::var("FISSION_TEXT_TRACE")
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
                .unwrap_or(false);
            let mut frame_trace = FrameScheduleState::new(frame_trace_enabled());
            #[cfg(target_arch = "wasm32")]
            let mut web_wake_dispatched_in_cycle = false;
            #[cfg(target_arch = "wasm32")]
            if let Err(error) = frame_trace.install_web_redraw_scheduler(event_proxy.clone()) {
                eprintln!("failed to install Web animation-frame scheduler: {error}");
            }
            let mut presented_frames: u64 = 0;
            #[cfg(not(target_arch = "wasm32"))]
            let mut software_frame_valid = false;
            let mut next_text_trace_seq: u64 = 0;
            let mut pending_text_traces: VecDeque<PendingTextTrace> = VecDeque::new();
            let mut pending_input_at: Option<Instant> = None;
            let mut current_mods: u8 = 0;

            #[cfg(not(target_os = "android"))]
            request_redraw_once(&platform_window, &mut frame_trace);

            // Test control (enabled via FISSION_TEST_CONTROL_PORT env var).
            // The TCP server injects TestEvents via the EventLoopProxy. Query
            // events carry per-command response channels, so a timed-out command
            // cannot poison the next command with a stale response.
            #[cfg(not(target_arch = "wasm32"))]
            let test_control_port = if _is_initial {
                app.test_control_port.or_else(|| {
                    std::env::var("FISSION_TEST_CONTROL_PORT")
                        .ok()
                        .and_then(|v| v.parse::<u16>().ok())
                })
            } else {
                None
            };
            #[cfg(all(target_os = "android", not(target_arch = "wasm32")))]
            let pending_test_events = test_control::create_pending_event_queue();
            #[cfg(not(target_arch = "wasm32"))]
            let test_control_enabled = test_control_port
                .map(|port| {
                    #[cfg(target_os = "android")]
                    let injector = test_control::EventInjector::Queue {
                        queue: pending_test_events.clone(),
                        wake_proxy: Some(event_proxy.clone()),
                    };
                    #[cfg(not(target_os = "android"))]
                    let injector = test_control::EventInjector::Proxy(event_proxy.clone());
                    test_control::spawn_server(port, app.test_control_token.clone(), injector);
                    true
                })
                .unwrap_or(false);
            #[cfg(target_arch = "wasm32")]
            let test_control_enabled = web_test_control::install(event_proxy.clone());
            #[cfg(not(target_os = "android"))]
            let _ = test_control_enabled;
            // Pending screenshot requests are capture barriers; LiveTest pump waiters
            // are completed after an ordinary frame without forcing a full repaint.
            let mut pending_screenshot_path: Option<String> = None;
            let mut pending_screenshot_response_tx: Option<test_control::ResponseSender> = None;
            let mut pending_pump_response_txs: Vec<test_control::ResponseSender> = Vec::new();
            #[cfg(not(target_os = "android"))]
            let mut window_viewport = WindowViewportState::from_window(&platform_window);
            #[cfg(target_os = "android")]
            let mut window_viewport: Option<WindowViewportState> = None;
            #[cfg(not(target_os = "android"))]
            let mut pending_resize = Some(window_viewport);
            #[cfg(target_os = "android")]
            let mut pending_resize = None;
            let mut resize_needs_settled_frame = pending_resize.is_some();
            let mut pending_capture_settle = false;
            let mut last_built_viewport: Option<LayoutSize> = None;
            let mut live_resize = LiveResizeController::new(resize_settle_delay);
            let mut invalidations = InvalidationSet {
                build: true,
                layout: true,
                paint: true,
                composite: true,
            };
            let mut coalesced_text_rebuild_deadline: Option<Instant> = None;
            // Full app-tree rebuilds remain coalesced during a typing burst, but
            // the first committed edit must publish app-state changes (for example
            // dirty markers) immediately. Later edits patch the retained input;
            // the idle deadline performs the final full rebuild.
            let mut coalesced_text_input_burst: Option<WidgetId> = None;
            let mut coalesced_text_state_build_pending = false;
            let mut pending_coalesced_text_focus_build: Option<WidgetId> = None;
            let mut vello_image_cache_generation = fission_render_vello::image_cache_generation();
            #[cfg(not(target_arch = "wasm32"))]
            let mut navigation_history =
                navigation::NavigationHistory::new(env.current_route.clone());

            let close_signal = close_requested.clone();
            let event_handler = move |event: Event<TestEvent>, elwt: &EventLoopWindowTarget| {
                #[cfg(target_arch = "wasm32")]
                let _keep_navigation_listeners_alive = &web_navigation_listeners;
                #[cfg(target_arch = "wasm32")]
                let _keep_motion_preference_listener_alive = &web_motion_preference_listener;
                #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                record_web_test_diagnostic(
                    492,
                    match &event {
                        Event::UserEvent(TestEvent::HeadlessFrame) => 1,
                        Event::UserEvent(TestEvent::WebRedrawFrame) => 2,
                        Event::WindowEvent {
                            event: WindowEvent::RedrawRequested,
                            ..
                        } => 3,
                        _ => 0,
                    },
                );
                request_event_loop_control_flow(elwt, ControlFlow::Wait);
                // A covered window receives no redraws, so live test commands waiting on a frame run
                // one through this event instead.
                let event = match event {
                    Event::UserEvent(TestEvent::HeadlessFrame) => {
                        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                        record_web_test_diagnostic(493, 1);
                        let Some(window_id) = platform_window.active_window_id() else {
                            #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                            record_web_test_diagnostic(494, 0);
                            return;
                        };
                        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                        record_web_test_diagnostic(494, 1);
                        Event::WindowEvent {
                            window_id,
                            event: WindowEvent::RedrawRequested,
                        }
                    }
                    Event::UserEvent(TestEvent::WebRedrawFrame) => {
                        record_web_test_diagnostic(439, 1);
                        let Some(window_id) = platform_window.active_window_id() else {
                            return;
                        };
                        Event::WindowEvent {
                            window_id,
                            event: WindowEvent::RedrawRequested,
                        }
                    }
                    other => other,
                };
                let debug_android_events = cfg!(target_os = "android")
                    && std::env::var_os("FISSION_DEBUG_ANDROID_EVENTS").is_some();

                let mut handle_test_event = |test_event: TestEvent| {
                    if debug_android_events {
                        eprintln!("[android-events] user_event={test_event:?}");
                    }
                    let diagnostic_kind = match &test_event {
                        TestEvent::MouseMove { .. } => 1,
                        TestEvent::MouseDown { .. } => 2,
                        TestEvent::MouseUp { .. } => 3,
                        TestEvent::PointerDown { .. } => 4,
                        TestEvent::PointerMove { .. } => 5,
                        TestEvent::PointerUp { .. } => 6,
                        TestEvent::PointerCancel { .. } => 7,
                        TestEvent::KeyDown { .. } => 8,
                        TestEvent::KeyUp { .. } => 9,
                        TestEvent::TextInput { .. } => 10,
                        TestEvent::ImePreedit { .. } => 11,
                        TestEvent::ImeCommit { .. } => 12,
                        TestEvent::ImeCancel => 13,
                        TestEvent::Scroll { .. } => 14,
                        TestEvent::PointerScroll { .. } => 15,
                        TestEvent::Magnify { .. } => 16,
                        TestEvent::ExternalFileHover { .. } => 17,
                        TestEvent::ExternalFileDrop { .. } => 18,
                        TestEvent::ExternalFileCancel => 19,
                        TestEvent::Resize { .. } => 20,
                        TestEvent::Screenshot { .. } => 21,
                        TestEvent::CaptureScreenshot { .. } => 22,
                        TestEvent::PauseAnimations { .. } => 23,
                        TestEvent::ResumeAnimations { .. } => 24,
                        TestEvent::AdvanceClock { .. } => 25,
                        TestEvent::CaptureAt { .. } => 26,
                        TestEvent::MotionStatus { .. } => 27,
                        TestEvent::GetText { .. } => 28,
                        TestEvent::GetTree { .. } => 29,
                        TestEvent::Pump { .. } => 30,
                        TestEvent::Wake => 31,
                        TestEvent::HeadlessFrame => 32,
                        TestEvent::Quit => 33,
                        TestEvent::TapText { .. } => 34,
                        TestEvent::ResolveSelector { .. } => 35,
                        TestEvent::TapSelector { .. } => 36,
                        TestEvent::ActivateSelector { .. } => 37,
                        TestEvent::FocusSelector { .. } => 38,
                        TestEvent::HoverSelector { .. } => 39,
                        TestEvent::RightClickSelector { .. } => 40,
                        TestEvent::ScrollIntoView { .. } => 41,
                        TestEvent::FillText { .. } => 42,
                        TestEvent::ClearText { .. } => 43,
                        TestEvent::Toggle { .. } => 44,
                        TestEvent::SelectOption { .. } => 45,
                        TestEvent::Wait { .. } => 46,
                        TestEvent::WebRedrawFrame => 47,
                    };
                    record_web_test_diagnostic(90, diagnostic_kind);
                    match test_event {
                        TestEvent::MouseMove { x, y } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            let scale_factor = window.scale_factor();
                            last_cursor_position = Some(PhysicalPosition::new(
                                (x as f64) * scale_factor,
                                (y as f64) * scale_factor,
                            ));
                            handle_cursor_moved(
                                x,
                                y,
                                PointerId::MOUSE,
                                PointerKind::Mouse,
                                0,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::MouseDown { x, y, button } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            let btn = map_test_button(button);
                            handle_mouse_button(
                                x,
                                y,
                                btn,
                                true,
                                PointerId::MOUSE,
                                PointerKind::Mouse,
                                0,
                                &mut runtime,
                                &mut pipeline,
                                &env,
                                &mut coalesced_text_rebuild_deadline,
                                &mut pending_coalesced_text_focus_build,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                text_trace_enabled,
                                &mut pending_text_traces,
                                &mut next_text_trace_seq,
                                presented_frames,
                                &mut last_blink_toggle,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::MouseUp { x, y, button } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            let btn = map_test_button(button);
                            handle_mouse_button(
                                x,
                                y,
                                btn,
                                false,
                                PointerId::MOUSE,
                                PointerKind::Mouse,
                                0,
                                &mut runtime,
                                &mut pipeline,
                                &env,
                                &mut coalesced_text_rebuild_deadline,
                                &mut pending_coalesced_text_focus_build,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                text_trace_enabled,
                                &mut pending_text_traces,
                                &mut next_text_trace_seq,
                                presented_frames,
                                &mut last_blink_toggle,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::PointerDown {
                            pointer_id,
                            kind,
                            x,
                            y,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_mouse_button(
                                x,
                                y,
                                PointerButton::Primary,
                                true,
                                map_test_pointer_id(pointer_id, kind),
                                map_test_pointer_kind(kind),
                                modifiers,
                                &mut runtime,
                                &mut pipeline,
                                &env,
                                &mut coalesced_text_rebuild_deadline,
                                &mut pending_coalesced_text_focus_build,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                text_trace_enabled,
                                &mut pending_text_traces,
                                &mut next_text_trace_seq,
                                presented_frames,
                                &mut last_blink_toggle,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::PointerMove {
                            pointer_id,
                            kind,
                            x,
                            y,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_cursor_moved(
                                x,
                                y,
                                map_test_pointer_id(pointer_id, kind),
                                map_test_pointer_kind(kind),
                                modifiers,
                                &mut runtime,
                                &mut pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::PointerUp {
                            pointer_id,
                            kind,
                            x,
                            y,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_mouse_button(
                                x,
                                y,
                                PointerButton::Primary,
                                false,
                                map_test_pointer_id(pointer_id, kind),
                                map_test_pointer_kind(kind),
                                modifiers,
                                &mut runtime,
                                &mut pipeline,
                                &env,
                                &mut coalesced_text_rebuild_deadline,
                                &mut pending_coalesced_text_focus_build,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                text_trace_enabled,
                                &mut pending_text_traces,
                                &mut next_text_trace_seq,
                                presented_frames,
                                &mut last_blink_toggle,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::PointerCancel {
                            pointer_id,
                            kind,
                            x,
                            y,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_pointer_signal(
                                PointerEvent::Cancel {
                                    pointer_id: map_test_pointer_id(pointer_id, kind),
                                    kind: map_test_pointer_kind(kind),
                                    point: LayoutPoint::new(x, y),
                                    modifiers,
                                },
                                "test_pointer_cancel",
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::KeyDown {
                            key_code,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            let code = parse_key_code(&key_code);
                            handle_key_down::<S>(
                                code,
                                modifiers,
                                None,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                text_trace_enabled,
                                &mut pending_text_traces,
                                &mut next_text_trace_seq,
                                presented_frames,
                                &mut last_blink_toggle,
                                app.key_handler.as_ref(),
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::KeyUp {
                            key_code,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_key_up(
                                parse_key_code(&key_code),
                                modifiers,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::TextInput { text } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            if let (Some(ir), Some(layout)) =
                                (&pipeline.prev_ir, &pipeline.last_snapshot)
                            {
                                let invalidations_before_input = invalidations;
                                let target =
                                    focused_text_input_id(&runtime, pipeline.prev_ir.as_ref());
                                let publish_app_state = target.is_some_and(|input_id| {
                                    coalesced_text_input_needs_state_build(
                                        coalesced_text_input_burst,
                                        input_id,
                                    )
                                });
                                if target.is_some()
                                    || focused_custom_text_input(
                                        &runtime,
                                        pipeline.prev_ir.as_ref(),
                                    )
                                {
                                    let trace_seq = start_text_trace(
                                        text_trace_enabled && target.is_some(),
                                        &mut pending_text_traces,
                                        &mut next_text_trace_seq,
                                        format!("test_text_input:{}", text.chars().count()),
                                        target,
                                        presented_frames,
                                    );
                                    let _ = runtime.handle_input(
                                        InputEvent::Ime(fission_core::event::ImeEvent::Commit {
                                            text: text.clone(),
                                        }),
                                        ir,
                                        layout,
                                    );
                                    let patched = target.and_then(|input_id| {
                                        patch_coalesced_text_input_ir(
                                            &runtime,
                                            &mut pipeline,
                                            &env,
                                            input_id,
                                        )
                                    });
                                    let coalesced_text_patched = patched.is_some();
                                    let patch_invalidation = patched.unwrap_or_default();
                                    if build_phase_trace_enabled() {
                                        let opted_in = target.is_some_and(|input_id| {
                                            pipeline.prev_ir.as_ref().is_some_and(|ir| {
                                                ir.coalesced_text_inputs.contains(&input_id)
                                            })
                                        });
                                        eprintln!(
                                        "[fission-perf] text_input_live_patch opted_in={opted_in} patched={coalesced_text_patched}"
                                    );
                                    }
                                    if coalesced_text_patched {
                                        invalidations.merge(patch_invalidation);
                                        if let Some(input_id) = target {
                                            if publish_app_state {
                                                invalidations.mark_build();
                                                coalesced_text_state_build_pending = true;
                                            }
                                            coalesced_text_input_burst = Some(input_id);
                                        }
                                        coalesced_text_rebuild_deadline =
                                            Some(Instant::now() + Duration::from_millis(100));
                                    } else {
                                        invalidations.mark_build();
                                        coalesced_text_input_burst = None;
                                        coalesced_text_state_build_pending = false;
                                    }
                                    mark_text_trace_handled(&mut pending_text_traces, trace_seq);
                                    let effects_changed = process_pending_effects(
                                        &mut runtime,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                    );
                                    if effects_changed {
                                        mark_text_trace_effects(
                                            &mut pending_text_traces,
                                            trace_seq,
                                        );
                                        if !coalesced_text_patched {
                                            invalidations.mark_build();
                                        }
                                    }
                                    if build_phase_trace_enabled() {
                                        eprintln!(
                                        "[fission-perf] text_input_invalidations before={} patch={} effects_changed={} after={}",
                                        invalidations_before_input.highest_class(),
                                        patch_invalidation.highest_class(),
                                        effects_changed,
                                        invalidations.highest_class(),
                                    );
                                    }
                                    request_redraw_logged(
                                        window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "test_text_input",
                                    );
                                } else {
                                    for ch in text.chars() {
                                        let key = if ch == ' ' {
                                            KeyCode::Space
                                        } else if ch == '\n' {
                                            KeyCode::Enter
                                        } else {
                                            KeyCode::Char(ch)
                                        };
                                        handle_key_down::<S>(
                                            key,
                                            0,
                                            None,
                                            &mut runtime,
                                            &pipeline,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            text_trace_enabled,
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            presented_frames,
                                            &mut last_blink_toggle,
                                            app.key_handler.as_ref(),
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                    }
                                }
                            }
                        }
                        TestEvent::ImePreedit { text, cursor } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            if let (Some(ir), Some(layout)) =
                                (&pipeline.prev_ir, &pipeline.last_snapshot)
                            {
                                let target =
                                    focused_text_input_id(&runtime, pipeline.prev_ir.as_ref());
                                let trace_seq = start_text_trace(
                                    text_trace_enabled && target.is_some(),
                                    &mut pending_text_traces,
                                    &mut next_text_trace_seq,
                                    format!("test_ime_preedit:{}", text.chars().count()),
                                    target,
                                    presented_frames,
                                );
                                let _ = runtime.handle_input(
                                    InputEvent::Ime(fission_core::event::ImeEvent::Preedit {
                                        text,
                                        cursor,
                                    }),
                                    ir,
                                    layout,
                                );
                                invalidations.mark_build();
                                mark_text_trace_handled(&mut pending_text_traces, trace_seq);
                                request_redraw_logged(
                                    window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "test_ime_preedit",
                                );
                            }
                        }
                        TestEvent::ImeCommit { text } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            if let (Some(ir), Some(layout)) =
                                (&pipeline.prev_ir, &pipeline.last_snapshot)
                            {
                                let target =
                                    focused_text_input_id(&runtime, pipeline.prev_ir.as_ref());
                                let trace_seq = start_text_trace(
                                    text_trace_enabled && target.is_some(),
                                    &mut pending_text_traces,
                                    &mut next_text_trace_seq,
                                    format!("test_ime_commit:{}", text.chars().count()),
                                    target,
                                    presented_frames,
                                );
                                let _ = runtime.handle_input(
                                    InputEvent::Ime(fission_core::event::ImeEvent::Commit { text }),
                                    ir,
                                    layout,
                                );
                                invalidations.mark_build();
                                mark_text_trace_handled(&mut pending_text_traces, trace_seq);
                                request_redraw_logged(
                                    window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "test_ime_commit",
                                );
                            }
                        }
                        TestEvent::ImeCancel => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            if let (Some(ir), Some(layout)) =
                                (&pipeline.prev_ir, &pipeline.last_snapshot)
                            {
                                let target =
                                    focused_text_input_id(&runtime, pipeline.prev_ir.as_ref());
                                let trace_seq = start_text_trace(
                                    text_trace_enabled && target.is_some(),
                                    &mut pending_text_traces,
                                    &mut next_text_trace_seq,
                                    "test_ime_cancel".to_string(),
                                    target,
                                    presented_frames,
                                );
                                let _ = runtime.handle_input(
                                    InputEvent::Ime(fission_core::event::ImeEvent::Cancel),
                                    ir,
                                    layout,
                                );
                                invalidations.mark_build();
                                mark_text_trace_handled(&mut pending_text_traces, trace_seq);
                                request_redraw_logged(
                                    window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "test_ime_cancel",
                                );
                            }
                        }
                        TestEvent::Scroll { x, y, dx, dy } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_scroll(
                                x,
                                y,
                                dx,
                                dy,
                                ScrollDeltaMode::Pixel,
                                PointerPhase::Moved,
                                0,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::PointerScroll {
                            x,
                            y,
                            dx,
                            dy,
                            delta_mode,
                            phase,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_scroll(
                                x,
                                y,
                                dx,
                                dy,
                                map_test_scroll_delta_mode(delta_mode),
                                map_test_pointer_phase(phase),
                                modifiers,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::Magnify {
                            x,
                            y,
                            scale_factor,
                            phase,
                            modifiers,
                        } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_pointer_signal(
                                PointerEvent::Magnify {
                                    point: LayoutPoint::new(x, y),
                                    scale_factor,
                                    phase: map_test_pointer_phase(phase),
                                    modifiers,
                                },
                                "test_magnify",
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::ExternalFileHover { x, y, paths } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_external_drag(
                                ExternalDragEvent::Hover {
                                    point: LayoutPoint { x, y },
                                    paths,
                                    modifiers: 0,
                                },
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::ExternalFileDrop { x, y, paths } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_external_drag(
                                ExternalDragEvent::Drop {
                                    point: LayoutPoint { x, y },
                                    paths,
                                    modifiers: 0,
                                },
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::ExternalFileCancel => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            handle_external_drag(
                                ExternalDragEvent::Cancel,
                                &mut runtime,
                                &pipeline,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                &mut invalidations,
                            );
                        }
                        TestEvent::Resize { width, height } => {
                            let Some(window) = platform_window.active_window() else {
                                return;
                            };
                            if width > 0 && height > 0 {
                                let requested_logical_size =
                                    LayoutSize::new(width as f32, height as f32);
                                let current_viewport = pending_resize
                                    .unwrap_or_else(|| WindowViewportState::from_window(window))
                                    .with_logical_size(requested_logical_size);
                                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                                {
                                    let _ = window.request_inner_size(
                                        native_window_size_for_logical_viewport(
                                            requested_logical_size,
                                        ),
                                    );
                                }
                                #[cfg(not(target_os = "android"))]
                                {
                                    window_viewport = current_viewport;
                                }
                                #[cfg(target_os = "android")]
                                {
                                    window_viewport = Some(current_viewport);
                                }
                                apply_authoritative_resize(
                                    window,
                                    elwt,
                                    current_viewport,
                                    &mut pending_resize,
                                    &mut resize_needs_settled_frame,
                                    &mut pending_capture_settle,
                                    pending_screenshot_path.as_deref(),
                                    &mut live_resize,
                                    &mut invalidations,
                                    &mut last_redraw_at,
                                    resize_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "test_resize",
                                );
                            }
                        }
                        TestEvent::TapText { text, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_tap_text(&text, &mut runtime, &pipeline);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_tap_text",
                            );
                        }
                        TestEvent::ResolveSelector { query, response_tx } => {
                            record_web_test_diagnostic(
                                100,
                                pipeline
                                    .prev_ir
                                    .as_ref()
                                    .map_or(0, |ir| ir.nodes.len() as u32),
                            );
                            let resp = resolve_selector_response(&pipeline, &runtime, &query);
                            record_web_test_diagnostic(101, 0);
                            let _ = response_tx.send(resp);
                            record_web_test_diagnostic(102, 0);
                        }
                        TestEvent::ScrollIntoView { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let (resp, needs_scroll) =
                                handle_scroll_into_view_selector(&query, &mut runtime, &pipeline);
                            if needs_scroll {
                                invalidations.mark_build();
                            }
                            let _ = response_tx.send(resp);
                            if needs_scroll {
                                request_redraw_logged(
                                    window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "test_scroll_into_view",
                                );
                            }
                        }
                        TestEvent::TapSelector { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_pointer_selector(
                                &query,
                                &mut runtime,
                                &pipeline,
                                PointerButton::Primary,
                                true,
                            );
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_tap_selector",
                            );
                        }
                        TestEvent::HoverSelector { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_pointer_selector(
                                &query,
                                &mut runtime,
                                &pipeline,
                                PointerButton::Primary,
                                false,
                            );
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_hover_selector",
                            );
                        }
                        TestEvent::RightClickSelector { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_pointer_selector(
                                &query,
                                &mut runtime,
                                &pipeline,
                                PointerButton::Secondary,
                                true,
                            );
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_right_click_selector",
                            );
                        }
                        TestEvent::ActivateSelector { query, response_tx }
                        | TestEvent::SelectOption { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_activate_selector(&query, &mut runtime, &pipeline);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_activate_selector",
                            );
                        }
                        TestEvent::FocusSelector { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_focus_selector(&query, &mut runtime, &pipeline);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_focus_selector",
                            );
                        }
                        TestEvent::FillText {
                            query,
                            text,
                            response_tx,
                        } => {
                            record_web_test_diagnostic(460, 0);
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp =
                                handle_fill_text_selector(&query, &text, &mut runtime, &pipeline);
                            record_web_test_diagnostic(461, 0);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                record_web_test_diagnostic(462, 0);
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                                record_web_test_diagnostic(463, 0);
                            }
                            record_web_test_diagnostic(464, 0);
                            let _ = response_tx.send(resp);
                            record_web_test_diagnostic(465, 0);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_fill_text_selector",
                            );
                            // 467 brackets the 466 console diagnostic. If 467 appears but 476 does
                            // not, the callback is stuck while recording 466 rather than in cleanup.
                            record_web_test_diagnostic(467, 0);
                            record_web_test_diagnostic(466, 0);
                            record_web_test_diagnostic(476, 0);
                            // Keep the final Web LiveTest callback boundary visible. The response
                            // sender and selector strings normally drop at the end of this arm; make
                            // those drops explicit so a browser-side stall can be narrowed to a
                            // specific destructor instead of appearing as a missing event exit.
                            record_web_test_diagnostic(474, 0);
                            drop(response_tx);
                            record_web_test_diagnostic(475, 0);
                            record_web_test_diagnostic(468, 0);
                            drop(query);
                            record_web_test_diagnostic(469, 0);
                            drop(text);
                            record_web_test_diagnostic(470, 0);
                        }
                        TestEvent::ClearText { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp =
                                handle_fill_text_selector(&query, "", &mut runtime, &pipeline);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_clear_text_selector",
                            );
                        }
                        TestEvent::Toggle { query, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            let resp = handle_toggle_selector(&query, &mut runtime, &pipeline);
                            if matches!(resp, fission_test_driver::TestResponse::Ok { .. }) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            let _ = response_tx.send(resp);
                            request_redraw_logged(
                                window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "test_toggle_selector",
                            );
                        }
                        TestEvent::Screenshot { path, response_tx } => {
                            record_web_test_diagnostic(346, 0);
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            pending_screenshot_path = Some(path);
                            pending_screenshot_response_tx = Some(response_tx);
                            pending_capture_settle = resize_is_unsettled(
                                pending_resize.is_some(),
                                resize_needs_settled_frame,
                                live_resize.is_live(Instant::now()),
                            );
                            // A capture reads the complete retained target texture. Force every
                            // compositor layer to repaint so the image cannot contain only the
                            // regions damaged by the preceding interaction.
                            // A capture is a barrier: discard a coalesced web RAF request that may
                            // have gone stale while browser test commands continued to arrive.
                            #[cfg(target_arch = "wasm32")]
                            prepare_capture_redraw(&mut redraw_pending, &mut frame_trace);
                            invalidations.mark_paint();
                            let scheduled = request_capture_redraw_once(window, &mut frame_trace);
                            record_web_test_diagnostic(347, u32::from(scheduled));
                        }
                        TestEvent::CaptureScreenshot { response_tx } => {
                            #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                            if pending_screenshot_path.is_some()
                                || pending_screenshot_response_tx.is_some()
                            {
                                if let Err(response_tx) =
                                    web_test_control::requeue_pending_capture_request(response_tx)
                                {
                                    let _ = response_tx.send(
                                        fission_test_driver::TestResponse::Error {
                                            message: "too many pending browser screenshot requests"
                                                .into(),
                                        },
                                    );
                                }
                                return;
                            }
                            record_web_test_diagnostic(481, 1);
                            record_web_test_diagnostic(346, 1);
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            pending_screenshot_path = Some("__capture__".into());
                            pending_screenshot_response_tx = Some(response_tx);
                            pending_capture_settle = resize_is_unsettled(
                                pending_resize.is_some(),
                                resize_needs_settled_frame,
                                live_resize.is_live(Instant::now()),
                            );
                            // Keep LiveTest captures from waiting behind an older coalesced RAF.
                            #[cfg(target_arch = "wasm32")]
                            prepare_capture_redraw(&mut redraw_pending, &mut frame_trace);
                            invalidations.mark_paint();
                            let scheduled = request_capture_redraw_once(window, &mut frame_trace);
                            record_web_test_diagnostic(347, u32::from(scheduled));
                        }
                        TestEvent::PauseAnimations { response_tx } => {
                            test_animations_paused = true;
                            let _ = response_tx.send(fission_test_driver::TestResponse::Ok {});
                        }
                        TestEvent::ResumeAnimations { response_tx } => {
                            test_animations_paused = false;
                            last_frame_time = Instant::now();
                            if let Some(window) = platform_window.active_window() {
                                request_redraw_once(window, &mut frame_trace);
                            }
                            let _ = response_tx.send(fission_test_driver::TestResponse::Ok {});
                        }
                        TestEvent::AdvanceClock { ms, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            pending_test_clock_advance_ms = Some(
                                pending_test_clock_advance_ms
                                    .unwrap_or_default()
                                    .saturating_add(ms),
                            );
                            let _ = response_tx.send(fission_test_driver::TestResponse::Ok {});
                            request_redraw_once(window, &mut frame_trace);
                        }
                        TestEvent::CaptureAt { ms, response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            pending_test_clock_advance_ms = Some(
                                pending_test_clock_advance_ms
                                    .unwrap_or_default()
                                    .saturating_add(ms),
                            );
                            pending_screenshot_path = Some("__capture__".into());
                            pending_screenshot_response_tx = Some(response_tx);
                            pending_capture_settle = resize_is_unsettled(
                                pending_resize.is_some(),
                                resize_needs_settled_frame,
                                live_resize.is_live(Instant::now()),
                            );
                            invalidations.mark_paint();
                            request_capture_redraw_once(window, &mut frame_trace);
                        }
                        TestEvent::MotionStatus { response_tx } => {
                            let finite = runtime
                                .runtime_state
                                .motion
                                .active
                                .values()
                                .filter(|motion| !motion.repeat)
                                .count();
                            let repeating = runtime
                                .runtime_state
                                .motion
                                .active
                                .values()
                                .filter(|motion| motion.repeat)
                                .count();
                            let ripples = runtime
                                .runtime_state
                                .motion
                                .ripples
                                .values()
                                .map(Vec::len)
                                .sum();
                            let _ =
                                response_tx.send(fission_test_driver::TestResponse::MotionStatus {
                                    finite,
                                    repeating,
                                    ripples,
                                });
                        }
                        TestEvent::GetText { response_tx } => {
                            let resp =
                                build_get_text_response(&pipeline, &runtime.runtime_state.scroll);
                            let _ = response_tx.send(resp);
                        }
                        TestEvent::GetTree { response_tx } => {
                            let resp = build_get_tree_response(&pipeline, &runtime);
                            let _ = response_tx.send(resp);
                        }
                        TestEvent::Pump { response_tx } => {
                            let Some(window) = platform_window.active_window() else {
                                let _ =
                                    response_tx.send(fission_test_driver::TestResponse::Error {
                                        message: "window not ready".into(),
                                    });
                                return;
                            };
                            if drain_effect_results(
                                &mut runtime,
                                &effect_result_rx,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                            ) {
                                invalidations.mark_build();
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                }
                            }
                            // Pump is a synchronization point for application work as
                            // well as rendering. Run the hook now so a no-op hook does
                            // not force a capture frame merely because one is installed.
                            let frame_hook_wants_redraw = app
                                .frame_hook
                                .as_ref()
                                .and_then(|hook| {
                                    runtime.get_global_state_mut::<S>().map(|state| hook(state))
                                })
                                .unwrap_or(false);
                            if frame_hook_wants_redraw {
                                invalidations.mark_build();
                            }
                            let renderer_ready = {
                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    render_state.is_some()
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    web_renderer.is_some()
                                }
                            };
                            let pump_state = TestPumpState {
                                has_current_frame: pipeline.prev_ir.is_some() && renderer_ready,
                                invalidations,
                                resize_unsettled: resize_is_unsettled(
                                    pending_resize.is_some(),
                                    resize_needs_settled_frame,
                                    live_resize.is_live(Instant::now()),
                                ),
                                capture_settle_pending: pending_capture_settle,
                                redraw_pending: redraw_pending || frame_trace.redraw_scheduled,
                                active_animation: !runtime.runtime_state.motion.active.is_empty(),
                                playing_video: runtime
                                    .runtime_state
                                    .video
                                    .states
                                    .values()
                                    .any(|state| state.status == VideoStatus::Playing),
                                has_dynamic_surfaces: !pipeline.video_surfaces.is_empty()
                                    || !pipeline.web_surfaces.is_empty()
                                    || !pipeline.native_surfaces.is_empty(),
                                pending_effects: !runtime.pending_effects.is_empty(),
                                pending_screenshot: pending_screenshot_path.is_some(),
                                pending_image_cache: fission_render_vello::image_cache_has_pending(
                                ),
                            };
                            if test_pump_can_ack_current_frame(pump_state) {
                                let _ = response_tx.send(fission_test_driver::TestResponse::Ok {});
                            } else {
                                pending_pump_response_txs.push(response_tx);
                                if invalidations.any() {
                                    request_redraw_logged(
                                        window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "test_pump",
                                    );
                                }
                            }
                        }
                        // Mapped to a redraw before dispatch.
                        TestEvent::HeadlessFrame => {}
                        // Mapped to a redraw before dispatch.
                        TestEvent::WebRedrawFrame => {}
                        TestEvent::Wake => {
                            #[cfg(any(target_os = "android", target_os = "ios"))]
                            {
                                let incoming_files = incoming_files::drain_pending();
                                let received_incoming_file = !incoming_files.is_empty();
                                for received in incoming_files {
                                    if let Err(error) =
                                        runtime.dispatch(received.into(), WidgetId::from_u128(0))
                                    {
                                        eprintln!(
                                        "fission-shell-winit: incoming file dispatch failed: {error}"
                                    );
                                    }
                                }
                                if received_incoming_file {
                                    invalidations.mark_build();
                                    if process_pending_effects(
                                        &mut runtime,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                    ) {
                                        invalidations.mark_build();
                                    }
                                }
                            }
                            #[cfg(not(any(
                                target_arch = "wasm32",
                                target_os = "android",
                                target_os = "ios"
                            )))]
                            if let Some(window) = platform_window.active_window() {
                                let outcome = window_controls.apply_pending(window);
                                if outcome.changed {
                                    invalidations.mark_build();
                                    window.request_redraw();
                                }
                                if outcome.close {
                                    #[cfg(feature = "tray")]
                                    let hidden = active_tray.lock().ok().is_some_and(|active| {
                                        window_controls::hide_to_tray(window, active.as_ref())
                                    });
                                    #[cfg(not(feature = "tray"))]
                                    let hidden = window_controls::hide_to_tray(window);
                                    if !hidden {
                                        #[cfg(all(
                                            not(target_arch = "wasm32"),
                                            not(target_os = "android"),
                                            not(target_os = "ios")
                                        ))]
                                        close_signal
                                            .store(true, std::sync::atomic::Ordering::Relaxed);
                                        #[cfg(any(
                                            target_arch = "wasm32",
                                            target_os = "android",
                                            target_os = "ios"
                                        ))]
                                        elwt.exit();
                                    }
                                }
                            }
                            #[cfg(target_arch = "wasm32")]
                            {
                                if web_motion_preference_changed.replace(false) {
                                    invalidations.mark_build();
                                }
                                let activations = web_link_activation_queue
                                    .borrow_mut()
                                    .drain(..)
                                    .collect::<Vec<_>>();
                                for target in activations {
                                    let semantics = pipeline.prev_ir.as_ref().and_then(|ir| {
                                        ir.nodes.get(&target).and_then(|node| match &node.op {
                                            Op::Semantics(semantics) => Some(semantics.clone()),
                                            _ => None,
                                        })
                                    });
                                    if let (Some(ir), Some(semantics)) =
                                        (pipeline.prev_ir.as_ref(), semantics)
                                    {
                                        if dispatch_semantics_action(
                                            ir,
                                            &mut runtime,
                                            target,
                                            &semantics,
                                            ActionTrigger::Default,
                                            ActionInput::None,
                                        ) {
                                            invalidations.mark_build();
                                        }
                                    }
                                }
                                let mut newest_route = None;
                                while let Some(location) =
                                    browser_route_queue.borrow_mut().pop_front()
                                {
                                    newest_route = Some(location);
                                }
                                if let Some(location) = newest_route {
                                    if env.current_route != location {
                                        env.current_route = location.clone();
                                        if let Err(error) = runtime.dispatch(
                                            fission_core::ShellRouteChanged { location }.into(),
                                            WidgetId::from_u128(0),
                                        ) {
                                            eprintln!(
                                            "fission-shell-winit: browser route dispatch failed: {error}"
                                        );
                                        }
                                        invalidations.mark_build();
                                    }
                                }
                            }
                            #[cfg(target_os = "macos")]
                            let handled_notification_response = {
                                let responses = notification_response_queue
                                    .lock()
                                    .map(|mut queue| queue.drain(..).collect::<Vec<_>>())
                                    .unwrap_or_default();
                                let handled = !responses.is_empty();
                                for response in responses {
                                    if let Err(error) = runtime.dispatch(
                                        NotificationResponseReceived { response }.into(),
                                        WidgetId::from_u128(0),
                                    ) {
                                        eprintln!(
                                        "fission-shell-winit: notification response dispatch failed: {error}"
                                    );
                                    }
                                }
                                if handled {
                                    invalidations.mark_build();
                                    if process_pending_effects(
                                        &mut runtime,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                    ) {
                                        invalidations.mark_build();
                                    }
                                }
                                handled
                            };
                            #[cfg(not(target_os = "macos"))]
                            let handled_notification_response = false;
                            if let Some(window) = platform_window.active_window() {
                                if handled_notification_response {
                                    window.set_visible(true);
                                    window.set_minimized(false);
                                    window.focus_window();
                                }
                                if accessibility_bridge.drain_events(
                                    &mut runtime,
                                    pipeline.prev_ir.as_ref(),
                                    pipeline.last_snapshot.as_ref(),
                                ) {
                                    invalidations.mark_build();
                                    if process_pending_effects(
                                        &mut runtime,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                    ) {
                                        invalidations.mark_build();
                                    }
                                }
                                request_redraw_logged(
                                    window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "wake",
                                );
                            }
                        }
                        TestEvent::Wait { ms: _, response_tx } => {
                            let _ = response_tx.send(fission_test_driver::TestResponse::Ok {});
                        }
                        TestEvent::Quit => {
                            elwt.exit();
                        }
                    }
                    record_web_test_diagnostic(91, diagnostic_kind);
                };

                #[cfg(target_os = "android")]
                let mut drain_pending_test_events = || loop {
                    let pending = {
                        let mut pending = pending_test_events
                            .lock()
                            .expect("pending test events lock poisoned");
                        pending.pop_front()
                    };
                    let Some(test_event) = pending else {
                        break;
                    };
                    if debug_android_events {
                        eprintln!("[android-debug] draining_test_queue");
                    }
                    handle_test_event(test_event);
                };

                match event {
                    #[cfg(feature = "tray")]
                    Event::NewEvents(StartCause::Init) => {
                        if let Ok(mut active_tray) = active_tray.lock() {
                            if active_tray.is_none() {
                                if let Some(config) = tray_config.clone() {
                                    match tray::ActiveTray::build(config) {
                                        Ok(tray) => {
                                            *active_tray = Some(tray);
                                        }
                                        Err(error) => {
                                            eprintln!("Fission tray setup error: {error:?}");
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Event::Resumed => {
                        if debug_android_events {
                            eprintln!("[android-events] resumed");
                        }
                        #[cfg(target_os = "android")]
                        if platform_window.is_none() {
                            match build_window(
                                &window_title,
                                initial_maximized,
                                decorations,
                                background_test_mode,
                                elwt,
                                web_mount_selector.as_deref(),
                                browser_defaults,
                            ) {
                                Ok(new_window) => {
                                    ime_handler.set_window(Some(new_window.clone()));
                                    sync_window_cursor(&new_window, &runtime);
                                    platform_window = Some(new_window);
                                }
                                Err(err) => {
                                    eprintln!("window build error: {err}");
                                    elwt.exit();
                                    return;
                                }
                            }
                        }
                        let Some(window) = platform_window.active_window() else {
                            return;
                        };
                        if let Some(host) = native_surface_host(window) {
                            native_surface_handlers.attach_host(host);
                        }
                        accessibility_bridge.ensure_adapter(elwt, window);
                        if accessibility::window_must_start_hidden() && !background_test_mode {
                            window.set_visible(true);
                        }
                        let current_viewport = WindowViewportState::from_window(window);
                        #[cfg(not(target_os = "android"))]
                        {
                            window_viewport = current_viewport;
                        }
                        #[cfg(target_os = "android")]
                        {
                            window_viewport = Some(current_viewport);
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        if render_state.is_none()
                            && current_viewport.physical_size.width > 0
                            && current_viewport.physical_size.height > 0
                        {
                            if let Some(render_window) = platform_window.active_window_arc() {
                                match create_render_state(
                                    &mut render_cx,
                                    render_window,
                                    current_viewport,
                                    is_linux_wayland_event_loop(elwt),
                                ) {
                                    Ok(mut state) => {
                                        if should_present_startup_clear_frame(
                                            is_linux_wayland_event_loop(elwt),
                                        ) {
                                            if let Err(err) = present_startup_clear_frame(
                                                &mut state,
                                                &render_cx,
                                                window,
                                                theme_background_wgpu_color(&env),
                                            ) {
                                                eprintln!("startup clear frame failed: {err}");
                                            }
                                        }
                                        render_state = Some(state);
                                    }
                                    Err(err) => {
                                        eprintln!("render surface not ready on resume: {err}");
                                    }
                                }
                            }
                        }
                        pending_resize = Some(current_viewport);
                        resize_needs_settled_frame = true;
                        if pending_screenshot_path.is_some() {
                            pending_capture_settle = true;
                        }
                        invalidations.mark_composite();
                        request_redraw_logged(
                            window,
                            elwt,
                            &mut last_redraw_at,
                            min_frame,
                            &mut redraw_pending,
                            &mut frame_trace,
                            "app_resumed",
                        );
                    }
                    Event::Suspended => {
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            render_state = None;
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            webgpu_queue_backpressure.reset();
                            web_renderer = None;
                            webgpu_init_in_flight = false;
                            webgpu_init_started_at = None;
                            webgpu_init_generation
                                .set(webgpu_init_generation.get().wrapping_add(1));
                            *pending_webgpu_init.borrow_mut() = None;
                            web_renderer_reported = false;
                        }
                        #[cfg(target_os = "android")]
                        {
                            native_surface_handlers.detach_host();
                            ime_handler.set_window(None);
                            platform_window = None;
                            window_viewport = None;
                            pending_resize = None;
                            resize_needs_settled_frame = false;
                            pending_capture_settle = false;
                            last_built_viewport = None;
                            last_cursor_position = None;
                            touch_positions.clear();
                        }
                    }
                    Event::LoopExiting => {
                        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                        web_test_control::fail_pending_capture_requests();
                        #[cfg(target_arch = "wasm32")]
                        {
                            // Programmatic exit may leave the document alive. Release
                            // owned GPU resources instead of assuming browser teardown.
                            webgpu_init_generation
                                .set(webgpu_init_generation.get().wrapping_add(1));
                            if let Some(renderer) = web_renderer.take() {
                                drop(renderer);
                            }
                            if let Some(Ok(presenter)) = pending_webgpu_init.borrow_mut().take() {
                                drop(presenter);
                            }
                            webgpu_init_in_flight = false;
                            webgpu_init_started_at = None;
                            record_web_test_diagnostic(497, 0);
                            record_web_test_diagnostic(498, 0);
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        native_surface_handlers.detach_host();
                    }
                    // ═══════════════════════════════════════════════════════
                    // UserEvent — injected by test control server via proxy
                    // ═══════════════════════════════════════════════════════
                    Event::UserEvent(test_event) => {
                        if matches!(
                            &test_event,
                            TestEvent::MouseDown { .. }
                                | TestEvent::MouseUp { .. }
                                | TestEvent::PointerDown { .. }
                                | TestEvent::PointerUp { .. }
                                | TestEvent::PointerCancel { .. }
                                | TestEvent::KeyDown { .. }
                                | TestEvent::KeyUp { .. }
                                | TestEvent::TextInput { .. }
                                | TestEvent::ImePreedit { .. }
                                | TestEvent::ImeCommit { .. }
                                | TestEvent::ImeCancel
                                | TestEvent::Scroll { .. }
                                | TestEvent::PointerScroll { .. }
                                | TestEvent::Magnify { .. }
                                | TestEvent::TapText { .. }
                                | TestEvent::TapSelector { .. }
                                | TestEvent::ActivateSelector { .. }
                                | TestEvent::FocusSelector { .. }
                                | TestEvent::RightClickSelector { .. }
                                | TestEvent::FillText { .. }
                                | TestEvent::ClearText { .. }
                                | TestEvent::Toggle { .. }
                                | TestEvent::SelectOption { .. }
                        ) {
                            pending_input_at.get_or_insert_with(Instant::now);
                        }
                        let diagnostic_kind = match &test_event {
                            TestEvent::Pump { .. } => 30,
                            TestEvent::Wake => 31,
                            TestEvent::FillText { .. } => 42,
                            TestEvent::CaptureScreenshot { .. } => 43,
                            TestEvent::Screenshot { .. } => 44,
                            _ => 0,
                        };
                        if matches!(diagnostic_kind, 43 | 44) {
                            record_web_test_diagnostic(436, diagnostic_kind);
                        }
                        if matches!(&test_event, TestEvent::Wake) {
                            record_web_test_diagnostic(428, 1);
                        }
                        #[cfg(target_arch = "wasm32")]
                        if matches!(&test_event, TestEvent::Wake) {
                            web_wake_dispatched_in_cycle = true;
                        }
                        #[cfg(target_os = "android")]
                        if matches!(test_event, TestEvent::Wake) {
                            if debug_android_events {
                                eprintln!("[android-debug] wake_received");
                            }
                            drain_pending_test_events();
                            return;
                        }
                        handle_test_event(test_event);
                        if diagnostic_kind == 31 {
                            record_web_test_diagnostic(429, 1);
                        }
                        record_web_test_diagnostic(437, diagnostic_kind);
                    }

                    // ═══════════════════════════════════════════════════════
                    // AboutToWait — idle / animation / blink / effects
                    // ═══════════════════════════════════════════════════════
                    Event::AboutToWait => {
                        record_web_test_diagnostic(360, 0);
                        // A successful EventLoopProxy send only means Winit accepted
                        // the channel message; Web dispatches it in a later task.
                        // Keep capture requests in the bridge until the regular
                        // LiveTest event-loop pass can hand them to the render path.
                        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                        if let Some(response_tx) =
                            web_test_control::take_next_pending_capture_request()
                        {
                            handle_test_event(TestEvent::CaptureScreenshot { response_tx });
                        }
                        let Some(window) = platform_window.active_window() else {
                            request_event_loop_control_flow(elwt, ControlFlow::Wait);
                            #[cfg(target_arch = "wasm32")]
                            if release_web_wake_gate_after_event_cycle(
                                &mut web_wake_dispatched_in_cycle,
                                &WEB_WAKE_EVENT_PENDING,
                            ) {
                                record_web_test_diagnostic(
                                    557,
                                    presented_frames.try_into().unwrap_or(u32::MAX),
                                );
                            }
                            return;
                        };
                        // Queued test events are drained before the pending screenshot is read: the
                        // drain holds the test event handler, which owns that screenshot slot.
                        #[cfg(target_os = "android")]
                        drain_pending_test_events();
                        if surface_occluded
                            && (pending_screenshot_response_tx.is_some()
                                || !pending_pump_response_txs.is_empty())
                        {
                            let _ = event_proxy.send_event(TestEvent::HeadlessFrame);
                        }
                        #[cfg(feature = "tray")]
                        if let Ok(active_tray) = active_tray.lock() {
                            if let Some(tray) = active_tray.as_ref() {
                                if tray.minimize_behavior()
                                    == tray::WindowMinimizeBehavior::HideToTray
                                    && window.is_visible().unwrap_or(true)
                                    && window.is_minimized() == Some(true)
                                {
                                    tray::hide_window_to_tray(window, tray.app_switcher_policy());
                                }
                            }
                        }
                        for command in runtime.take_pending_navigation() {
                            #[cfg(target_arch = "wasm32")]
                            match navigation::apply_browser_navigation(
                                &command,
                                &web_navigation_config,
                                active_web_route_strategy.get(),
                            ) {
                                Ok(true) => {
                                    match navigation::current_browser_location(
                                        &web_navigation_config,
                                    ) {
                                        Ok((location, resolved)) => {
                                            active_web_route_strategy.set(resolved);
                                            if env.current_route != location {
                                                env.current_route = location.clone();
                                                if let Err(error) = runtime.dispatch(
                                                    fission_core::ShellRouteChanged { location }
                                                        .into(),
                                                    WidgetId::from_u128(0),
                                                ) {
                                                    eprintln!(
                                                    "fission-shell-winit: navigation dispatch failed: {error}"
                                                );
                                                }
                                                invalidations.mark_build();
                                            }
                                        }
                                        Err(error) => eprintln!(
                                        "fission-shell-winit: cannot read browser location: {error}"
                                    ),
                                    }
                                }
                                Ok(false) => {}
                                Err(error) => {
                                    eprintln!(
                                        "fission-shell-winit: browser navigation failed: {error}"
                                    )
                                }
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                if let fission_core::NavigationCommand::Open(link) = &command {
                                    if !navigation::is_internal_route(&link.href)
                                        || !matches!(link.target, fission_core::LinkTarget::Current)
                                    {
                                        if let Err(error) = open_host_url(&link.href, false) {
                                            eprintln!(
                                            "fission-shell-winit: opening navigation target failed: {error}"
                                        );
                                        }
                                        continue;
                                    }
                                }
                                if matches!(command, fission_core::NavigationCommand::Reload) {
                                    invalidations.mark_build();
                                    continue;
                                }
                                if let Some(location) = navigation_history.apply(&command) {
                                    if env.current_route != location {
                                        env.current_route = location.clone();
                                        if let Err(error) = runtime.dispatch(
                                            fission_core::ShellRouteChanged { location }.into(),
                                            WidgetId::from_u128(0),
                                        ) {
                                            eprintln!(
                                            "fission-shell-winit: navigation dispatch failed: {error}"
                                        );
                                        }
                                        invalidations.mark_build();
                                    }
                                }
                            }
                        }
                        record_web_test_diagnostic(361, 0);
                        #[cfg(all(
                            any(
                                feature = "tray",
                                all(feature = "application-menu", target_os = "macos")
                            ),
                            not(target_arch = "wasm32"),
                            not(target_os = "android"),
                            not(target_os = "ios")
                        ))]
                        let is_active_context = shared_active_window
                            .lock()
                            .ok()
                            .is_some_and(|active| *active == context_window_id);
                        #[cfg(all(
                            any(
                                feature = "tray",
                                all(feature = "application-menu", target_os = "macos")
                            ),
                            any(target_arch = "wasm32", target_os = "android", target_os = "ios")
                        ))]
                        let is_active_context = true;
                        #[cfg(any(
                            feature = "tray",
                            all(feature = "application-menu", target_os = "macos")
                        ))]
                        if is_active_context {
                            if let Ok(receiver) = tray_event_rx.lock() {
                                if let Some(rx) = receiver.as_ref() {
                                    while let Ok(event) = rx.try_recv() {
                                        let mut redraw = false;
                                        #[cfg(all(
                                            feature = "application-menu",
                                            target_os = "macos"
                                        ))]
                                        if let tray::TrayRuntimeEvent::Menu(menu_event) = &event {
                                            let action = active_application_menu
                                                .lock()
                                                .ok()
                                                .and_then(|menu| {
                                                    menu.as_ref().and_then(|menu| {
                                                        menu.action_for_event(menu_event)
                                                    })
                                                });
                                            if let Some(action) = action {
                                                match runtime
                                                    .dispatch(action, WidgetId::from_u128(0))
                                                {
                                                    Ok(()) => redraw = true,
                                                    Err(error) => {
                                                        eprintln!(
                                                            "native menu action failed: {error}"
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                        #[cfg(feature = "tray")]
                                        if let Ok(mut active_tray) = active_tray.lock() {
                                            if let Some(active) = active_tray.as_mut() {
                                                match active.handle_event(
                                                    event,
                                                    window,
                                                    &mut runtime,
                                                ) {
                                                    Ok(outcome) => {
                                                        if outcome.quit {
                                                            elwt.exit();
                                                            return;
                                                        }
                                                        redraw |= outcome.redraw;
                                                    }
                                                    Err(error) => {
                                                        eprintln!(
                                                            "native tray event failed: {error:?}"
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                        if redraw {
                                            invalidations.mark_build();
                                            if process_pending_effects(
                                                &mut runtime,
                                                &effect_result_tx,
                                                &event_proxy,
                                                &async_registry,
                                                &mut active_services,
                                                &mut service_bindings,
                                                &mut next_service_instance_id,
                                            ) {
                                                invalidations.mark_build();
                                            }
                                            request_redraw_logged(
                                                window,
                                                elwt,
                                                &mut last_redraw_at,
                                                min_frame,
                                                &mut redraw_pending,
                                                &mut frame_trace,
                                                "application_menu_action",
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        let now = Instant::now();

                        // Video Logic
                        let mut surfaces = pipeline.video_surfaces.clone();
                        let mut active_nodes = std::collections::HashSet::new();

                        for surface in &mut surfaces {
                            active_nodes.insert(surface.widget_id);

                            if let Some(state) =
                                runtime.runtime_state.video.states.get(&surface.widget_id)
                            {
                                let source = state.asset_source.clone();
                                let audio = state.audio.clone();
                                let needs_player = players
                                    .get(&surface.widget_id)
                                    .map(|active| active.source != source || active.audio != audio)
                                    .unwrap_or(true);
                                if source.is_empty() {
                                    players.remove(&surface.widget_id);
                                } else if needs_player {
                                    let player = video_backend.create_player(&source, &audio);
                                    surface.surface_id = player.surface_id();
                                    if let Some(state) = runtime
                                        .runtime_state
                                        .video
                                        .states
                                        .get_mut(&surface.widget_id)
                                    {
                                        state.surface_id = Some(surface.surface_id);
                                    }
                                    players.insert(
                                        surface.widget_id,
                                        ActivePlayer {
                                            player,
                                            source,
                                            audio,
                                            last_status: None,
                                            last_rate: None,
                                            last_volume: None,
                                            last_muted: None,
                                        },
                                    );
                                }
                            }
                            if let Some(active_player) = players.get(&surface.widget_id) {
                                surface.surface_id = active_player.player.surface_id();
                            }
                        }

                        // Cleanup inactive players
                        players.retain(|id, _| active_nodes.contains(id));

                        // Update backend
                        video_backend.present_surfaces(&surfaces);
                        let web_surfaces = pipeline.web_surfaces.clone();
                        web_backend.present_surfaces(&web_surfaces);
                        native_surface_handlers.present_surfaces(&pipeline.native_surfaces);
                        record_web_test_diagnostic(362, surfaces.len() as u32);

                        // Video Logic - Process Player Events and Sync State
                        for (widget_id, active_player) in players.iter_mut() {
                            if let Some(video_state) =
                                runtime.runtime_state.video.states.get_mut(widget_id)
                            {
                                let player = &mut active_player.player;

                                // Sync player controls from runtime state
                                if active_player.last_status != Some(video_state.status) {
                                    match video_state.status {
                                        VideoStatus::Playing => player.play(),
                                        VideoStatus::Paused => player.pause(),
                                        VideoStatus::Stopped => player.stop(),
                                        _ => {}
                                    }
                                    active_player.last_status = Some(video_state.status);
                                }

                                // Update runtime state from player events
                                for event in player.poll_events() {
                                    match event {
                                        VideoEvent::Ready { duration } => {
                                            video_state.duration_ms = Some(duration);
                                            if video_state.status == VideoStatus::Playing {
                                                player.play();
                                            }
                                        }
                                        VideoEvent::Ended => {
                                            if video_state.looped {
                                                player.seek_to(0);
                                                player.play();
                                                video_state.status = VideoStatus::Playing;
                                                video_state.pending_seek = None;
                                                active_player.last_status = None;
                                            } else {
                                                video_state.status = VideoStatus::Ended;
                                                active_player.last_status =
                                                    Some(VideoStatus::Ended);
                                            }
                                            request_redraw_logged(
                                                &window,
                                                elwt,
                                                &mut last_redraw_at,
                                                min_frame,
                                                &mut redraw_pending,
                                                &mut frame_trace,
                                                "video_ended",
                                            );
                                        }
                                        VideoEvent::Error(e) => {
                                            eprintln!(
                                                "Video playback error for {:?}: {:?}",
                                                widget_id, e
                                            );
                                            video_state.status = VideoStatus::Error;
                                            active_player.last_status = Some(VideoStatus::Error);
                                            request_redraw_logged(
                                                &window,
                                                elwt,
                                                &mut last_redraw_at,
                                                min_frame,
                                                &mut redraw_pending,
                                                &mut frame_trace,
                                                "video_error",
                                            );
                                        }
                                    }
                                }
                                // Sync other properties
                                video_state.position_ms = player.position();

                                if active_player.last_rate != Some(video_state.rate) {
                                    player.set_rate(video_state.rate);
                                    active_player.last_rate = Some(video_state.rate);
                                }
                                if active_player.last_volume != Some(video_state.volume) {
                                    player.set_volume(video_state.volume);
                                    active_player.last_volume = Some(video_state.volume);
                                }
                                if active_player.last_muted != Some(video_state.muted) {
                                    player.set_muted(video_state.muted);
                                    active_player.last_muted = Some(video_state.muted);
                                }

                                if let Some(seek_pos) = video_state.pending_seek.take() {
                                    player.seek_to(seek_pos);
                                }
                            }
                        }

                        let has_finite_animation = !test_animations_paused
                            && runtime
                                .runtime_state
                                .motion
                                .active
                                .values()
                                .any(|anim| !anim.repeat);
                        let resize_unsettled = resize_is_unsettled(
                            pending_resize.is_some(),
                            resize_needs_settled_frame,
                            live_resize.is_live(now),
                        );
                        let repeat_animation_interval =
                            if test_animations_paused || resize_unsettled || pending_capture_settle
                            {
                                None
                            } else {
                                repeating_animation_redraw_interval(
                                    &runtime.runtime_state.motion,
                                    repeat_animation_frame,
                                )
                            };
                        let has_playing_video = players.iter().any(|(widget_id, _)| {
                            runtime
                                .runtime_state
                                .video
                                .states
                                .get(widget_id)
                                .map(|state| state.status == VideoStatus::Playing)
                                .unwrap_or(false)
                        });
                        let animation_frame = animation_redraw_interval(
                            has_finite_animation,
                            repeat_animation_interval,
                            has_playing_video,
                            min_frame,
                        );

                        ime_handler.set_text_input_config(focused_text_input_config(
                            &runtime,
                            pipeline.prev_ir.as_ref(),
                        ));
                        record_web_test_diagnostic(363, 0);
                        let focused_text_input =
                            focused_text_input_id(&runtime, pipeline.prev_ir.as_ref());
                        if focused_text_input != blink_focus_id {
                            let defer_focus_build = focused_text_input.is_some()
                                && pending_coalesced_text_focus_build.take() == focused_text_input;
                            if focused_text_input.is_none() {
                                pending_coalesced_text_focus_build = None;
                            }
                            if let Some(prev) = blink_focus_id {
                                runtime.runtime_state.caret_visible.remove(&prev);
                            }
                            blink_focus_id = focused_text_input;
                            if let Some(id) = blink_focus_id {
                                runtime.runtime_state.caret_visible.insert(id, true);
                                last_blink_toggle = now;
                                if defer_focus_build {
                                    invalidations.mark_paint();
                                } else {
                                    invalidations.mark_build();
                                }
                                request_redraw_logged(
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    if defer_focus_build {
                                        "caret_focus_changed_coalesced"
                                    } else {
                                        "caret_focus_changed"
                                    },
                                );
                            }
                        }

                        let software_renderer_active = {
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                render_state.as_ref().is_some_and(|state| {
                                    matches!(&state.main_renderer, MainRenderer::Software { .. })
                                })
                            }
                            #[cfg(target_arch = "wasm32")]
                            {
                                web_renderer.as_ref().is_some_and(|renderer| {
                                    matches!(renderer, WebRenderer::Canvas2d(_))
                                })
                            }
                        };
                        let blink_enabled = text_input_blink_enabled(
                            blink_override.as_deref(),
                            software_renderer_active,
                        );

                        // Keep the caret visible on CPU renderers. Blinking it would invalidate and
                        // rerasterize the entire retained frame every half-second.
                        if blink_enabled {
                            if let Some(id) = blink_focus_id {
                                if now.duration_since(last_blink_toggle) >= blink_period {
                                    let visible = runtime
                                        .runtime_state
                                        .caret_visible
                                        .get(&id)
                                        .copied()
                                        .unwrap_or(true);
                                    runtime.runtime_state.caret_visible.insert(id, !visible);
                                    last_blink_toggle = now;
                                    invalidations.mark_build();
                                    request_redraw_logged(
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "caret_blink",
                                    );
                                }
                            }
                        }

                        let blink_wake_at = if blink_enabled && blink_focus_id.is_some() {
                            Some(last_blink_toggle + blink_period)
                        } else {
                            None
                        };

                        // Drain completed background effect results and dispatch
                        // their continuations back into the runtime on the main thread.
                        let effect_results_dispatched = drain_effect_results(
                            &mut runtime,
                            &effect_result_rx,
                            &async_registry,
                            &mut active_services,
                            &mut service_bindings,
                        );
                        if effect_results_dispatched {
                            invalidations.mark_build();
                            // Background work completed — process any new effects
                            // the continuation reducers may have emitted.
                            if process_pending_effects(
                                &mut runtime,
                                &effect_result_tx,
                                &event_proxy,
                                &async_registry,
                                &mut active_services,
                                &mut service_bindings,
                                &mut next_service_instance_id,
                            ) {
                                invalidations.mark_build();
                                request_redraw_logged(
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "effect_continuation",
                                );
                            }
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "effect_result",
                            );
                        }

                        // Application frame hook (e.g. LSP polling).
                        let frame_hook_wants_redraw = if let Some(ref hook) = app.frame_hook {
                            let hook = hook.clone();
                            if let Some(state) = runtime.get_global_state_mut::<S>() {
                                hook(state)
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if frame_hook_wants_redraw {
                            invalidations.mark_build();
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "frame_hook",
                            );
                        }

                        let next_vello_image_generation =
                            fission_render_vello::image_cache_generation();
                        let image_cache_changed =
                            next_vello_image_generation != vello_image_cache_generation;
                        if image_cache_changed {
                            vello_image_cache_generation = next_vello_image_generation;
                            invalidations.mark_paint();
                            let stats = fission_render_vello::image_cache_stats();
                            diag::emit(
                                diag::DiagCategory::Raster,
                                diag::DiagLevel::Debug,
                                diag::DiagEventKind::ImageCacheSummary {
                                    renderer: "vello".to_string(),
                                    entries: stats.entries,
                                    weighted_bytes: stats.weighted_bytes,
                                    max_bytes: stats.max_bytes,
                                    pending: stats.pending,
                                    hits: stats.hits,
                                    misses: stats.misses,
                                    loads_started: stats.loads_started,
                                    loads_completed: stats.loads_completed,
                                    loads_failed: stats.loads_failed,
                                    evictions: stats.evictions,
                                    offscreen_skips: stats.offscreen_skips,
                                },
                            );
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                min_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "image_cache",
                            );
                        }
                        let image_cache_pending = fission_render_vello::image_cache_has_pending();

                        // When a frame_hook is registered, ensure the event loop
                        // wakes at least every 2 seconds so the hook fires even
                        // when no user input or animation is happening (e.g. for
                        // asynchronous LSP diagnostics).
                        let frame_hook_wake_at = if app.frame_hook.is_some() {
                            Some(now + Duration::from_secs(2))
                        } else {
                            None
                        };

                        let current_runtime_time = runtime.clock().current_time();
                        let long_press_wake_at =
                            runtime.next_long_press_deadline().map(|deadline| {
                                runtime_clock_deadline_wake_at(
                                    last_frame_time,
                                    current_runtime_time,
                                    deadline,
                                )
                            });
                        let long_press_due =
                            long_press_wake_at.is_some_and(|wake_at| wake_at <= now);
                        if long_press_due {
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                Duration::ZERO,
                                &mut redraw_pending,
                                &mut frame_trace,
                                "input:long_press",
                            );
                        }

                        let next_timer_wake_at = runtime_timer_wake_at(&runtime, last_frame_time);
                        let resource_timer_due =
                            next_timer_wake_at.is_some_and(|wake_at| wake_at <= now);
                        let coalesced_text_rebuild_due =
                            coalesced_text_rebuild_deadline.is_some_and(|deadline| deadline <= now);
                        if coalesced_text_rebuild_due {
                            coalesced_text_rebuild_deadline = None;
                            coalesced_text_input_burst = None;
                            coalesced_text_state_build_pending = false;
                            invalidations.mark_build();
                            if build_phase_trace_enabled() {
                                eprintln!(
                                    "[fission-perf] deferred_build_source=text_rebuild_deadline"
                                );
                            }
                        }
                        let timer_due = resource_timer_due || coalesced_text_rebuild_due;
                        // A due timer has already caused pending work below. Only
                        // future deadlines participate in the wait calculation;
                        // using an expired deadline there would spin while a
                        // redraw is deferred by the frame-rate limit.
                        let timer_wake_at = [
                            next_timer_wake_at.filter(|_| !resource_timer_due),
                            coalesced_text_rebuild_deadline,
                        ]
                        .into_iter()
                        .flatten()
                        .min();

                        let has_pending_work = effect_results_dispatched
                            || frame_hook_wants_redraw
                            || image_cache_changed
                            || long_press_due
                            || timer_due
                            || !pending_pump_response_txs.is_empty()
                            || invalidations.any()
                            || resize_unsettled
                            || pending_capture_settle;
                        let active_keys = active_animation_keys(&runtime);
                        record_web_test_diagnostic(364, has_pending_work as u32);

                        #[cfg(target_arch = "wasm32")]
                        if webgpu_queue_backpressure.is_work_in_flight() {
                            let redraw_expected = has_pending_work
                                || animation_frame.is_some()
                                || blink_wake_at.is_some()
                                || frame_hook_wake_at.is_some()
                                || long_press_wake_at.is_some()
                                || timer_wake_at.is_some()
                                || image_cache_pending
                                || !pending_pump_response_txs.is_empty()
                                || pending_screenshot_path.is_some()
                                || pending_screenshot_response_tx.is_some();
                            if redraw_expected {
                                webgpu_queue_backpressure.defer_redraw();
                                record_web_test_diagnostic(
                                    551,
                                    presented_frames.try_into().unwrap_or(u32::MAX),
                                );
                            }
                            #[cfg(target_arch = "wasm32")]
                            if release_web_wake_gate_after_event_cycle(
                                &mut web_wake_dispatched_in_cycle,
                                &WEB_WAKE_EVENT_PENDING,
                            ) {
                                record_web_test_diagnostic(
                                    557,
                                    presented_frames.try_into().unwrap_or(u32::MAX),
                                );
                            }
                            request_event_loop_control_flow(elwt, ControlFlow::Wait);
                            return;
                        }

                        if has_pending_work {
                            let pending_frame = pending_work_redraw_interval(
                                invalidations,
                                resize_unsettled || pending_capture_settle,
                                min_frame,
                                resize_frame,
                            );
                            let redraw_reason = if resize_unsettled {
                                "pending_resize"
                            } else if pending_capture_settle {
                                "pending_capture_settle"
                            } else if invalidations.build {
                                "pending_work:build"
                            } else if invalidations.layout {
                                "pending_work:layout"
                            } else if invalidations.paint {
                                "pending_work:paint"
                            } else if invalidations.composite {
                                "pending_work:composite"
                            } else if coalesced_text_rebuild_due {
                                "text_input:coalesced_rebuild"
                            } else if resource_timer_due {
                                "resource:timer"
                            } else if effect_results_dispatched {
                                "pending_work:effects"
                            } else if frame_hook_wants_redraw {
                                "pending_work:frame_hook"
                            } else {
                                "pending_work"
                            };
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                pending_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                redraw_reason,
                            );
                            // A capture can need more than one frame to settle after a resize.
                            // Keep the timer fallback armed for those follow-up frames too, so a
                            // paused browser RAF cannot strand the screenshot response.
                            #[cfg(target_arch = "wasm32")]
                            if pending_screenshot_path.is_some()
                                || pending_screenshot_response_tx.is_some()
                            {
                                frame_trace.request_capture_fallback();
                            }
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                                "about_to_wait",
                                presented_frames + 1,
                                &active_keys,
                                invalidations,
                                &reasons,
                                &format!(
                                    "schedule=pending interval_ms={} pending_resize={} redraw_pending={} highest={}",
                                    pending_frame.as_millis(),
                                    resize_unsettled || pending_capture_settle,
                                    redraw_pending,
                                    invalidations.highest_class(),
                                ),
                            );
                            let wake_at = earliest_wake_at(
                                last_redraw_at + pending_frame,
                                [
                                    blink_wake_at,
                                    frame_hook_wake_at,
                                    long_press_wake_at,
                                    timer_wake_at,
                                ],
                            );
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if let Some(animation_frame) = animation_frame {
                            request_redraw_logged(
                                &window,
                                elwt,
                                &mut last_redraw_at,
                                animation_frame,
                                &mut redraw_pending,
                                &mut frame_trace,
                                if has_finite_animation {
                                    "animation:finite"
                                } else if has_playing_video {
                                    "animation:video"
                                } else {
                                    "animation:repeat"
                                },
                            );
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                                "about_to_wait",
                                presented_frames + 1,
                                &active_keys,
                                invalidations,
                                &reasons,
                                &format!(
                                    "schedule=animation interval_ms={} pending_resize={} redraw_pending={} highest={}",
                                    animation_frame.as_millis(),
                                    resize_unsettled || pending_capture_settle,
                                    redraw_pending,
                                    invalidations.highest_class(),
                                ),
                            );
                            let wake_at = earliest_wake_at(
                                last_redraw_at + animation_frame,
                                [
                                    blink_wake_at,
                                    frame_hook_wake_at,
                                    long_press_wake_at,
                                    timer_wake_at,
                                ],
                            );
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if image_cache_pending {
                            let wake_at = earliest_wake_at(
                                now + Duration::from_millis(50),
                                [long_press_wake_at, timer_wake_at],
                            );
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if let Some(blink_at) = blink_wake_at {
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                                "about_to_wait",
                                presented_frames + 1,
                                &active_keys,
                                invalidations,
                                &reasons,
                                "schedule=blink_wait pending_resize=false redraw_pending=false highest=none",
                            );
                            let wake_at = earliest_wake_at(
                                blink_at,
                                [frame_hook_wake_at, long_press_wake_at, timer_wake_at],
                            );
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if let Some(hook_at) = frame_hook_wake_at {
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                                "about_to_wait",
                                presented_frames + 1,
                                &active_keys,
                                invalidations,
                                &reasons,
                                "schedule=hook_wait pending_resize=false redraw_pending=false highest=none",
                            );
                            let wake_at =
                                earliest_wake_at(hook_at, [long_press_wake_at, timer_wake_at]);
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if let Some(long_press_at) = long_press_wake_at {
                            let wake_at = earliest_wake_at(long_press_at, [timer_wake_at]);
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(wake_at),
                            );
                        } else if let Some(timer_at) = timer_wake_at {
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                            "about_to_wait",
                            presented_frames + 1,
                            &active_keys,
                            invalidations,
                            &reasons,
                            "schedule=timer_wait pending_resize=false redraw_pending=false highest=none",
                        );
                            request_event_loop_control_flow(
                                elwt,
                                frame_trace.wait_for_redraw_or_deadline(timer_at),
                            );
                        } else {
                            let reasons = frame_trace.take_redraw_reasons();
                            frame_trace.emit(
                            "about_to_wait",
                            presented_frames + 1,
                            &active_keys,
                            invalidations,
                            &reasons,
                            "schedule=idle pending_resize=false redraw_pending=false highest=none",
                        );
                            #[cfg(target_os = "android")]
                            if test_control_enabled {
                                request_event_loop_control_flow(elwt, ControlFlow::Poll);
                            } else {
                                request_event_loop_control_flow(
                                    elwt,
                                    ControlFlow::WaitUntil(now + Duration::from_millis(16)),
                                );
                            }
                            #[cfg(not(target_os = "android"))]
                            request_event_loop_control_flow(elwt, ControlFlow::Wait);
                        }
                        // LiveTest uses EventLoopProxy from browser tasks. Keep its event loop on a
                        // timer cadence so queued user events are drained even when requestAnimationFrame
                        // is throttled or paused by the browser's responsive/headless capture state.
                        #[cfg(all(target_arch = "wasm32", fission_web_test_control))]
                        if test_control_enabled {
                            request_event_loop_control_flow(
                                elwt,
                                web_live_test_event_loop_wait_until(now),
                            );
                            record_web_test_diagnostic(479, 1);
                        }
                        record_web_test_diagnostic(365, redraw_pending as u32);
                        // Keep the wake gate closed through event handling and the complete
                        // synchronous AboutToWait pass. Effects may dispatch more synchronous
                        // state work; clearing here coalesces those reentrant requests while still
                        // allowing later browser tasks to enqueue a follow-up wake.
                        #[cfg(target_arch = "wasm32")]
                        if release_web_wake_gate_after_event_cycle(
                            &mut web_wake_dispatched_in_cycle,
                            &WEB_WAKE_EVENT_PENDING,
                        ) {
                            record_web_test_diagnostic(
                                557,
                                presented_frames.try_into().unwrap_or(u32::MAX),
                            );
                        }
                    }

                    // ═══════════════════════════════════════════════════════
                    // WindowEvent — real user interaction
                    // ═══════════════════════════════════════════════════════
                    Event::WindowEvent { window_id, event }
                        if platform_window.active_window_id() == Some(window_id) =>
                    {
                        let Some(window) = platform_window.active_window() else {
                            return;
                        };
                        accessibility_bridge.process_window_event(window, &event);
                        match event {
                            WindowEvent::Resized(size) => {
                                if size.width > 0 && size.height > 0 {
                                    #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
                                    let next_viewport = WindowViewportState::from_window(window);
                                    #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
                                    let next_viewport = pending_resize
                                        .unwrap_or_else(|| WindowViewportState::from_window(window))
                                        .with_physical_size(size);
                                    #[cfg(not(target_os = "android"))]
                                    {
                                        window_viewport = next_viewport;
                                    }
                                    #[cfg(target_os = "android")]
                                    {
                                        window_viewport = Some(next_viewport);
                                    }
                                    apply_authoritative_resize(
                                        &window,
                                        elwt,
                                        next_viewport,
                                        &mut pending_resize,
                                        &mut resize_needs_settled_frame,
                                        &mut pending_capture_settle,
                                        pending_screenshot_path.as_deref(),
                                        &mut live_resize,
                                        &mut invalidations,
                                        &mut last_redraw_at,
                                        resize_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "window_resized",
                                    );
                                }
                            }
                            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                                #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
                                let _ = scale_factor;
                                #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
                                let next_viewport = WindowViewportState::from_window(window);
                                #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
                                let next_viewport = pending_resize
                                    .unwrap_or_else(|| WindowViewportState::from_window(window))
                                    .with_scale_factor(scale_factor);
                                #[cfg(not(target_os = "android"))]
                                {
                                    window_viewport = next_viewport;
                                }
                                #[cfg(target_os = "android")]
                                {
                                    window_viewport = Some(next_viewport);
                                }
                                apply_authoritative_resize(
                                    &window,
                                    elwt,
                                    next_viewport,
                                    &mut pending_resize,
                                    &mut resize_needs_settled_frame,
                                    &mut pending_capture_settle,
                                    pending_screenshot_path.as_deref(),
                                    &mut live_resize,
                                    &mut invalidations,
                                    &mut last_redraw_at,
                                    resize_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    "scale_factor_changed",
                                );
                            }
                            WindowEvent::ThemeChanged(theme) => {
                                env.system_theme_mode = match theme {
                                    WindowTheme::Light => fission_theme::DesignMode::Light,
                                    WindowTheme::Dark => fission_theme::DesignMode::Dark,
                                };
                                invalidations.mark_build();
                                frame_trace.note_redraw_reason("system_theme_changed");
                                request_redraw_once(window, &mut frame_trace);
                                redraw_pending = true;
                            }
                            WindowEvent::Focused(false) => {
                                if let Some(ir) = pipeline.prev_ir.as_ref() {
                                    if let Err(error) = runtime.set_focused_widget(
                                        ir,
                                        None,
                                        fission_core::TextEditSource::Programmatic,
                                    ) {
                                        eprintln!(
                                            "Failed to clear focus after window blur: {error:?}"
                                        );
                                    }
                                }
                                current_mods = 0;
                                invalidations.mark_build();
                                frame_trace.note_redraw_reason("window_focus_lost");
                                request_redraw_once(window, &mut frame_trace);
                                redraw_pending = true;
                            }
                            WindowEvent::Focused(true) => {}
                            WindowEvent::Occluded(occluded) => {
                                surface_occluded = occluded;
                                if occluded {
                                    let _ = frame_trace.redraw_started();
                                } else {
                                    invalidations.mark_paint();
                                    frame_trace.note_redraw_reason("window_unoccluded");
                                    request_redraw_once(window, &mut frame_trace);
                                    redraw_pending = true;
                                }
                            }
                            WindowEvent::RedrawRequested => {
                                #[cfg(target_arch = "wasm32")]
                                if webgpu_queue_backpressure.take_device_lost() {
                                    record_web_test_diagnostic(556, 1);
                                    let request = web_renderer_request();
                                    if request.is_explicit_gpu() {
                                        panic!("webgpu-vello device was lost after initialization");
                                    }
                                    let viewport = WindowViewportState::from_window(window);
                                    match WebCanvasPresenter::new(window) {
                                        Ok(mut presenter) => {
                                            presenter.report = RendererReport::new(
                                                "canvas2d-software",
                                                request,
                                                None,
                                                None,
                                                Some("webgpu_vello_device_lost".to_string()),
                                                viewport.physical_size.width,
                                                viewport.physical_size.height,
                                                viewport.scale_factor,
                                            );
                                            publish_web_renderer_report(&presenter.report);
                                            web_renderer = Some(WebRenderer::Canvas2d(presenter));
                                            web_renderer_reported = true;
                                        }
                                        Err(error) => {
                                            eprintln!(
                                            "WebGPU device was lost and Canvas2D fallback failed: {error}"
                                        );
                                            return;
                                        }
                                    }
                                }
                                #[cfg(target_arch = "wasm32")]
                                if should_defer_webgpu_redraw(
                                    web_renderer.as_ref().is_some_and(|renderer| {
                                        matches!(renderer, WebRenderer::WebGpu(_))
                                    }),
                                    webgpu_queue_backpressure.is_work_in_flight(),
                                ) {
                                    let _ = frame_trace.redraw_started();
                                    redraw_pending = false;
                                    webgpu_queue_backpressure.defer_redraw();
                                    record_web_test_diagnostic(
                                        550,
                                        presented_frames.try_into().unwrap_or(u32::MAX),
                                    );
                                    return;
                                }
                                record_web_test_diagnostic(495, 1);
                                let request_to_redraw = frame_trace.redraw_started();
                                if let Some(wait) = request_to_redraw {
                                    frame_trace.emit(
                                        "redraw_start",
                                        presented_frames + 1,
                                        &[],
                                        InvalidationSet::default(),
                                        &[],
                                        &format!(
                                            "request_to_redraw_ms={:.3}",
                                            wait.as_secs_f64() * 1000.0
                                        ),
                                    );
                                }
                                record_web_test_diagnostic(496, 1);
                                record_web_test_diagnostic(
                                    300,
                                    pipeline
                                        .prev_ir
                                        .as_ref()
                                        .map_or(0, |ir| ir.nodes.len() as u32),
                                );
                                if debug_android_events {
                                    eprintln!("[android-events] redraw_requested");
                                }
                                redraw_pending = false;
                                diag::begin_frame(None);
                                let now = Instant::now();
                                let dt = now.duration_since(last_frame_time);
                                last_frame_time = now;
                                let dt_ms =
                                    pending_test_clock_advance_ms.take().unwrap_or_else(|| {
                                        if test_animations_paused {
                                            0
                                        } else {
                                            dt.as_millis() as u64
                                        }
                                    });
                                let pre_tick_active = active_animation_keys(&runtime);
                                match runtime.tick(dt_ms) {
                                    Ok(tick_result) => {
                                        if tick_result.resource_actions_dispatched > 0 {
                                            if should_defer_timer_action_build(
                                                coalesced_text_rebuild_deadline,
                                                Instant::now(),
                                            ) {
                                                if build_phase_trace_enabled() {
                                                    eprintln!(
                                                    "[fission-perf] deferred_build_source=runtime_timer_actions_during_text_coalescing count={}",
                                                    tick_result.resource_actions_dispatched,
                                                );
                                                }
                                            } else {
                                                invalidations.mark_build();
                                                if build_phase_trace_enabled() {
                                                    eprintln!(
                                                    "[fission-perf] deferred_build_source=runtime_timer_actions count={}",
                                                    tick_result.resource_actions_dispatched,
                                                );
                                                }
                                            }
                                        }
                                        let tick_invalidations = pipeline
                                            .classify_animation_updates(
                                                &tick_result.changed_motions,
                                                &runtime.runtime_state.motion,
                                            );
                                        invalidations.merge(tick_invalidations);
                                        let reasons = if tick_result.changed_motions.is_empty() {
                                            Vec::new()
                                        } else {
                                            tick_result
                                                .changed_motions
                                                .iter()
                                                .map(|(target, property)| {
                                                    format!(
                                                        "tick:{}:{:?}:{}",
                                                        target.as_u128(),
                                                        property,
                                                        tick_invalidations.highest_class()
                                                    )
                                                })
                                                .collect::<Vec<_>>()
                                        };
                                        frame_trace.emit(
                                            "redraw_requested",
                                            presented_frames + 1,
                                            &pre_tick_active,
                                            tick_invalidations,
                                            &reasons,
                                            &format!("dt_ms={}", dt_ms),
                                        );
                                    }
                                    Err(e) => {
                                        eprintln!("Runtime tick error: {:?}", e);
                                    }
                                }
                                record_web_test_diagnostic(301, 0);
                                if let (Some(ir), Some(layout)) =
                                    (&pipeline.prev_ir, &pipeline.last_snapshot)
                                {
                                    match runtime.dispatch_due_long_press(ir, layout) {
                                        Ok(true) => invalidations.mark_build(),
                                        Ok(false) => {}
                                        Err(error) => {
                                            eprintln!("Long-press dispatch error: {error:?}")
                                        }
                                    }
                                }
                                if process_pending_effects(
                                    &mut runtime,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                ) {
                                    invalidations.mark_build();
                                    request_redraw_logged(
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "redraw:effects",
                                    );
                                }
                                record_web_test_diagnostic(302, 0);
                                let viewport_state = pending_resize.unwrap_or_else(|| {
                                    #[cfg(not(target_os = "android"))]
                                    {
                                        window_viewport
                                    }
                                    #[cfg(target_os = "android")]
                                    {
                                        window_viewport.unwrap_or_else(|| {
                                            WindowViewportState::from_window(window)
                                        })
                                    }
                                });
                                #[cfg(not(target_os = "android"))]
                                {
                                    window_viewport = viewport_state;
                                }
                                #[cfg(target_os = "android")]
                                {
                                    window_viewport = Some(viewport_state);
                                }
                                let swapchain_size = viewport_state.physical_size;
                                if swapchain_size.width == 0 || swapchain_size.height == 0 {
                                    diag::end_frame(diag::FrameStats::default());
                                    return;
                                }

                                let scale_factor = viewport_state.scale_factor;
                                let pending_layout_viewport = viewport_state.logical_size();
                                let render_target_size =
                                    (swapchain_size.width, swapchain_size.height);

                                #[cfg(target_arch = "wasm32")]
                                if web_renderer.is_none() {
                                    let request = web_renderer_request();
                                    if webgpu_init_in_flight
                                        && webgpu_init_started_at.is_some_and(|started| {
                                            Instant::now().duration_since(started)
                                                >= WEBGPU_INIT_TIMEOUT
                                        })
                                    {
                                        webgpu_init_in_flight = false;
                                        webgpu_init_started_at = None;
                                        webgpu_init_generation
                                            .set(webgpu_init_generation.get().wrapping_add(1));
                                        *pending_webgpu_init.borrow_mut() = Some(Err(format!(
                                            "initialization timed out after {} seconds",
                                            WEBGPU_INIT_TIMEOUT.as_secs()
                                        )));
                                    }
                                    if matches!(request, RendererRequest::Canvas2dSoftware) {
                                        match WebCanvasPresenter::new(window) {
                                            Ok(mut presenter) => {
                                                presenter.report = RendererReport::new(
                                                    "canvas2d-software",
                                                    request,
                                                    None,
                                                    None,
                                                    Some("forced_by_renderer_request".to_string()),
                                                    render_target_size.0,
                                                    render_target_size.1,
                                                    scale_factor,
                                                );
                                                web_renderer =
                                                    Some(WebRenderer::Canvas2d(presenter));
                                            }
                                            Err(err) => {
                                                eprintln!("web canvas not ready yet: {err}");
                                                request_redraw_logged(
                                                    &window,
                                                    elwt,
                                                    &mut last_redraw_at,
                                                    min_frame,
                                                    &mut redraw_pending,
                                                    &mut frame_trace,
                                                    "web_canvas_pending",
                                                );
                                                diag::end_frame(diag::FrameStats::default());
                                                return;
                                            }
                                        }
                                    } else if let Some(result) =
                                        pending_webgpu_init.borrow_mut().take()
                                    {
                                        webgpu_init_in_flight = false;
                                        webgpu_init_started_at = None;
                                        match result {
                                            Ok(presenter) => {
                                                let device_handle = &presenter.render_cx.devices
                                                    [presenter.render_state.surface.dev_id];
                                                // Callbacks from an older device must never cancel or
                                                // release the queue gate for its replacement.
                                                webgpu_queue_backpressure =
                                                    WebGpuQueueBackpressure::default();
                                                let queue_backpressure =
                                                    webgpu_queue_backpressure.clone();
                                                let proxy = event_proxy.clone();
                                                device_handle.device.set_device_lost_callback(
                                                move |reason, message| {
                                                    eprintln!(
                                                        "Fission WebGPU device lost ({reason:?}): {message}"
                                                    );
                                                    queue_backpressure.mark_device_lost();
                                                    record_web_test_diagnostic(555, 1);
                                                    send_wake_event(&proxy);
                                                },
                                            );
                                                web_renderer = Some(WebRenderer::WebGpu(presenter));
                                            }
                                            Err(error) if request.is_explicit_gpu() => {
                                                eprintln!(
                                                "webgpu-vello renderer requested but initialization failed: {error}"
                                            );
                                                diag::end_frame(diag::FrameStats::default());
                                                panic!(
                                                "webgpu-vello renderer requested but initialization failed: {error}"
                                            );
                                            }
                                            Err(error) => match WebCanvasPresenter::new(window) {
                                                Ok(mut presenter) => {
                                                    presenter.report = RendererReport::new(
                                                        "canvas2d-software",
                                                        request,
                                                        None,
                                                        None,
                                                        Some(format!(
                                                            "webgpu_vello_init_failed:{error}"
                                                        )),
                                                        render_target_size.0,
                                                        render_target_size.1,
                                                        scale_factor,
                                                    );
                                                    web_renderer =
                                                        Some(WebRenderer::Canvas2d(presenter));
                                                }
                                                Err(err) => {
                                                    eprintln!(
                                                    "web renderer fallback failed; webgpu error: {error}; canvas error: {err}"
                                                );
                                                    request_redraw_logged(
                                                        &window,
                                                        elwt,
                                                        &mut last_redraw_at,
                                                        min_frame,
                                                        &mut redraw_pending,
                                                        &mut frame_trace,
                                                        "web_canvas_pending",
                                                    );
                                                    diag::end_frame(diag::FrameStats::default());
                                                    return;
                                                }
                                            },
                                        }
                                    } else {
                                        if !webgpu_init_in_flight {
                                            match window.canvas() {
                                                Some(canvas) => {
                                                    let pending = pending_webgpu_init.clone();
                                                    let proxy = event_proxy.clone();
                                                    let init_viewport = viewport_state;
                                                    let generation = webgpu_init_generation.clone();
                                                    let started_generation = generation.get();
                                                    webgpu_init_in_flight = true;
                                                    webgpu_init_started_at = Some(Instant::now());
                                                    wasm_bindgen_futures::spawn_local(async move {
                                                        let result = create_webgpu_presenter(
                                                            canvas,
                                                            init_viewport,
                                                            request,
                                                        )
                                                        .await
                                                        .map_err(|error| error.to_string());
                                                        if generation.get() == started_generation {
                                                            *pending.borrow_mut() = Some(result);
                                                            send_wake_event(&proxy);
                                                        }
                                                        // A stale result is dropped normally: suspension
                                                        // or app exit does not imply document destruction.
                                                    });
                                                }
                                                None => {
                                                    eprintln!("web canvas not ready yet");
                                                }
                                            }
                                        }
                                        request_redraw_logged(
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            "webgpu_renderer_pending",
                                        );
                                        diag::end_frame(diag::FrameStats::default());
                                        return;
                                    }

                                    if !web_renderer_reported {
                                        if let Some(renderer) = web_renderer.as_ref() {
                                            publish_web_renderer_report(renderer.report());
                                            web_renderer_reported = true;
                                        }
                                    }
                                }

                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    if render_state.is_none() {
                                        let Some(render_window) =
                                            platform_window.active_window_arc()
                                        else {
                                            diag::end_frame(diag::FrameStats::default());
                                            return;
                                        };
                                        match create_render_state(
                                            &mut render_cx,
                                            render_window,
                                            viewport_state,
                                            is_linux_wayland_event_loop(elwt),
                                        ) {
                                            Ok(state) => {
                                                render_state = Some(state);
                                            }
                                            Err(err) => {
                                                eprintln!("render surface not ready yet: {err}");
                                                request_redraw_logged(
                                                    &window,
                                                    elwt,
                                                    &mut last_redraw_at,
                                                    min_frame,
                                                    &mut redraw_pending,
                                                    &mut frame_trace,
                                                    "render_surface_pending",
                                                );
                                                diag::end_frame(diag::FrameStats::default());
                                                return;
                                            }
                                        }
                                    }
                                    let render_state = render_state.as_mut().expect("render state");

                                    let mut surface_target_replaced = false;
                                    if swapchain_size.width != render_state.surface.config.width
                                        || swapchain_size.height
                                            != render_state.surface.config.height
                                    {
                                        render_cx.resize_surface(
                                            &mut render_state.surface,
                                            swapchain_size.width,
                                            swapchain_size.height,
                                        );
                                        let device_handle =
                                            &render_cx.devices[render_state.surface.dev_id];
                                        render_state.surface.surface.configure(
                                            &device_handle.device,
                                            &render_state.surface.config,
                                        );
                                        sync_tracked_target_texture_size_to_surface(
                                            &mut render_state.target_texture_size,
                                            swapchain_size,
                                        );
                                        surface_target_replaced = true;
                                    }
                                    if surface_target_replaced
                                        || render_target_size != render_state.target_texture_size
                                    {
                                        recreate_target_texture(
                                            &mut render_state.surface,
                                            &render_cx,
                                            render_target_size.0,
                                            render_target_size.1,
                                        );
                                        #[cfg(feature = "scene3d")]
                                        {
                                            let device_handle =
                                                &render_cx.devices[render_state.surface.dev_id];
                                            // Keep the 3D depth target in lockstep with the shared render target.
                                            render_state.scene3d_renderer.resize(
                                                &device_handle.device,
                                                render_target_size.0,
                                                render_target_size.1,
                                            );
                                        }
                                        render_state.target_texture_size = render_target_size;
                                        software_frame_valid = false;
                                    }
                                }

                                let resize_settled =
                                    resize_needs_settled_frame && !live_resize.is_live(now);
                                let target_viewport = pending_layout_viewport;
                                let build_viewport = resolve_build_viewport(
                                    last_built_viewport,
                                    target_viewport,
                                    pipeline.prev_ir.is_some(),
                                    &mut invalidations,
                                );
                                env.viewport_size = build_viewport;
                                env.window_insets =
                                    window_safe_area_insets(window, viewport_state.scale_factor);
                                env.system_theme_mode = match window.theme() {
                                    Some(WindowTheme::Dark) => fission_theme::DesignMode::Dark,
                                    Some(WindowTheme::Light) | None => {
                                        fission_theme::DesignMode::Light
                                    }
                                };
                                #[cfg(target_arch = "wasm32")]
                                if let Some(preference) = platform_motion_preference::current() {
                                    env.motion_preference = preference;
                                }
                                env.text_scaler = platform_text_scale::current(elwt);

                                if let Some(sync) = &app.sync_env {
                                    let state = runtime.get_global_state::<S>().unwrap();
                                    sync(state, &mut env);
                                }
                                runtime.set_hit_target_policy(
                                    fission_core::hit_test::HitTargetPolicy::from_tokens(
                                        &env.theme.tokens.sizing,
                                    ),
                                );
                                #[cfg(not(any(
                                    target_arch = "wasm32",
                                    target_os = "android",
                                    target_os = "ios"
                                )))]
                                {
                                    let maximized = Some(window.is_maximized());
                                    if env.window.maximized != maximized {
                                        invalidations.mark_build();
                                    }
                                    env.window.maximized = maximized;
                                }
                                let desired_window_title = env.window.title.plain_text();
                                if desired_window_title != applied_window_title {
                                    if let Some(window) = platform_window.active_window() {
                                        window.set_title(desired_window_title);
                                    }
                                    applied_window_title = desired_window_title.to_string();
                                }

                                record_web_test_diagnostic(303, 0);
                                let update_ms = now.elapsed().as_secs_f64() * 1000.0;
                                let build_started = Instant::now();
                                let rebuilt = invalidations.build || pipeline.prev_ir.is_none();
                                if invalidations.build {
                                    if coalesced_text_state_build_pending {
                                        coalesced_text_state_build_pending = false;
                                    } else {
                                        coalesced_text_rebuild_deadline = None;
                                        coalesced_text_input_burst = None;
                                    }
                                }
                                let trace_build_phases = build_phase_trace_enabled();
                                let widget_tree_ms;
                                let identity_resolution_ms;
                                let ir_lowering_ms;
                                let ir_diff_ms;
                                record_web_test_diagnostic(310, u32::from(rebuilt));
                                if rebuilt {
                                    let (
                                        node_tree,
                                        registry,
                                        resources,
                                        motion_declarations,
                                        videos,
                                        web_views,
                                        portals,
                                        route_outcome,
                                        scroll_build_dependencies,
                                    ) = {
                                        let state = runtime.get_global_state::<S>().unwrap();
                                        let view = View::new(
                                            state,
                                            &runtime.runtime_state,
                                            &env,
                                            pipeline.last_snapshot.as_ref(),
                                        );
                                        let mut ctx = BuildCtx::new();
                                        record_web_test_diagnostic(311, 0);
                                        let widget_tree_started =
                                            trace_build_phases.then(Instant::now);
                                        let node = fission_core::build::enter_with_root(
                                            &mut ctx,
                                            &view,
                                            root_widget_id,
                                            || root_widget.clone().into(),
                                        );
                                        widget_tree_ms = widget_tree_started
                                            .map(|started| started.elapsed().as_secs_f64() * 1000.0)
                                            .unwrap_or_default();
                                        record_web_test_diagnostic(312, 0);
                                        let identity_resolution_started =
                                            trace_build_phases.then(Instant::now);
                                        let node =
                                            fission_core::internal::resolve_widget_identities_owned(
                                                node,
                                                root_widget_id,
                                            );
                                        identity_resolution_ms = identity_resolution_started
                                            .map(|started| started.elapsed().as_secs_f64() * 1000.0)
                                            .unwrap_or_default();
                                        record_web_test_diagnostic(313, 0);
                                        let resources = ctx.take_resources();
                                        let motion_declarations = ctx.take_motion_declarations();
                                        let videos = ctx.take_video_registrations();
                                        let web_views = ctx.take_web_registrations();
                                        let portals_with_ids = ctx.take_portals();
                                        let route_outcome = ctx.take_route_outcome();
                                        let scroll_build_dependencies =
                                            ctx.take_scroll_build_dependencies();

                                        let portals = portals_with_ids
                                            .into_iter()
                                            .map(|(id, node)| {
                                                wrap_portal_for_viewport(id, node, &env)
                                            })
                                            .collect::<Vec<_>>();

                                        diag::emit(
                                            diag::DiagCategory::Layout,
                                            diag::DiagLevel::Debug,
                                            diag::DiagEventKind::PortalsComposed {
                                                portal_count: portals.len() as u32,
                                            },
                                        );
                                        (
                                            node,
                                            ctx.registry,
                                            resources,
                                            motion_declarations,
                                            videos,
                                            web_views,
                                            portals,
                                            route_outcome,
                                            scroll_build_dependencies,
                                        )
                                    };

                                    #[cfg(feature = "tray")]
                                    let tray_registry = if is_active_context {
                                        if let Ok(mut active_tray) = active_tray.lock() {
                                            if let Some(tray) = active_tray.as_mut() {
                                                match tray.refresh_menu(&runtime, &env, &pipeline) {
                                                    Ok(registry) => Some(registry),
                                                    Err(err) => {
                                                        eprintln!(
                                                            "Runtime tray menu rebuild error: {:?}",
                                                            err
                                                        );
                                                        None
                                                    }
                                                }
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    };

                                    runtime.clear_reducers();
                                    runtime.absorb_registry(registry);
                                    #[cfg(feature = "tray")]
                                    if let Some(registry) = tray_registry {
                                        runtime.absorb_registry(registry);
                                    }
                                    if let Err(err) = runtime.reconcile_resources(resources) {
                                        eprintln!(
                                            "Runtime resource reconciliation error: {:?}",
                                            err
                                        );
                                    }
                                    let mut startup_needs_rebuild = false;
                                    if !startup_dispatched {
                                        if let Some(action) = startup_action.clone() {
                                            match runtime.dispatch(action, WidgetId::from_u128(0)) {
                                                Ok(()) => startup_needs_rebuild = true,
                                                Err(err) => {
                                                    eprintln!("Startup action error: {:?}", err);
                                                }
                                            }
                                        }
                                        startup_dispatched = true;
                                    }
                                    if startup_needs_rebuild {
                                        invalidations.mark_build();
                                        request_redraw_logged(
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            "startup_action",
                                        );
                                        diag::end_frame(diag::FrameStats::default());
                                        return;
                                    }
                                    runtime.sync_motion_declarations(
                                        &motion_declarations,
                                        pipeline.last_snapshot.as_ref(),
                                    );
                                    runtime.sync_video_nodes(&videos);
                                    runtime.sync_web_nodes(&web_views);
                                    if let Some(fission_core::RouteBuildOutcome::Redirect(
                                        redirect,
                                    )) = route_outcome
                                    {
                                        let destination = fission_core::RouteLocation::from_route(
                                            &redirect.destination,
                                        );
                                        if destination.logical_route()
                                            == env.current_route.logical_route()
                                        {
                                            log::error!(
                                            "protected route redirects to its current location `{}`",
                                            redirect.destination
                                        );
                                        } else {
                                            runtime.queue_runtime_effect(
                                                fission_core::RuntimeEffect::Navigate(
                                                    redirect.navigation_command(),
                                                ),
                                            );
                                        }
                                    }

                                    let final_root: fission_core::Widget =
                                        fission_core::ui::Overlay {
                                            id: None,
                                            content: node_tree,
                                            overlay: fission_core::ui::ZStack {
                                                children: portals,
                                                ..Default::default()
                                            }
                                            .into(),
                                        }
                                        .into();

                                    let ir_lowering_started = trace_build_phases.then(Instant::now);
                                    let ir = {
                                        let mut lower_cx = LoweringContext::new(
                                            &env,
                                            &runtime.runtime_state,
                                            runtime.measurer.as_ref(),
                                            pipeline.last_snapshot.as_ref(),
                                        );
                                        for scroll_id in scroll_build_dependencies {
                                            lower_cx.mark_scroll_build_dependency(scroll_id);
                                        }
                                        let shell_root_id =
                                            fission_core::internal::shell_root_id(root_widget_id);
                                        let root_id =
                                            fission_core::internal::lower_widget_with_root_owned(
                                                final_root,
                                                &mut lower_cx,
                                                shell_root_id,
                                            );
                                        lower_cx.set_root(root_id);
                                        lower_cx.into_ir()
                                    };
                                    ir_lowering_ms = ir_lowering_started
                                        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
                                        .unwrap_or_default();

                                    match runtime.reconcile_focus(&ir) {
                                        Ok(true) => invalidations.mark_build(),
                                        Ok(false) => {}
                                        Err(err) => {
                                            eprintln!(
                                                "Runtime focus reconciliation error: {err:?}"
                                            );
                                        }
                                    }

                                    let ir_diff_started = trace_build_phases.then(Instant::now);
                                    let pipeline_invalidations = pipeline.replace_ir(ir, &env);
                                    ir_diff_ms = ir_diff_started
                                        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
                                        .unwrap_or_default();
                                    invalidations.merge(pipeline_invalidations);
                                    last_built_viewport = Some(build_viewport);
                                    if trace_build_phases {
                                        let total_ms =
                                            build_started.elapsed().as_secs_f64() * 1000.0;
                                        let measured_ms = widget_tree_ms
                                            + identity_resolution_ms
                                            + ir_lowering_ms
                                            + ir_diff_ms;
                                        let node_count = pipeline
                                            .prev_ir
                                            .as_ref()
                                            .map_or(0, |ir| ir.nodes.len());
                                        eprintln!(
                                        "[fission-perf] build_phases nodes={node_count} widget_tree_ms={widget_tree_ms:.3} identity_ms={identity_resolution_ms:.3} lower_ir_ms={ir_lowering_ms:.3} diff_ir_ms={ir_diff_ms:.3} other_ms={:.3}",
                                        (total_ms - measured_ms).max(0.0),
                                    );
                                    }
                                }
                                record_web_test_diagnostic(314, 0);
                                let build_ms = build_started.elapsed().as_secs_f64() * 1000.0;

                                if let Some(ir) = pipeline.prev_ir.as_ref() {
                                    runtime.reconcile_ir(ir);
                                }

                                let layout_started = Instant::now();
                                record_web_test_diagnostic(320, 0);
                                let layout_updates = match pipeline.ensure_layout(
                                    LayoutRect::new(
                                        0.0,
                                        0.0,
                                        target_viewport.width,
                                        target_viewport.height,
                                    ),
                                    &mut layout_engine,
                                    &runtime.runtime_state.scroll,
                                ) {
                                    Ok(updates) => updates,
                                    Err(e) => {
                                        eprintln!("Layout error: {:?}", e);
                                        diag::end_frame(diag::FrameStats::default());
                                        return;
                                    }
                                };
                                record_web_test_diagnostic(321, layout_updates as u32);
                                let layout_ms = layout_started.elapsed().as_secs_f64() * 1000.0;

                                let post_layout_started = Instant::now();
                                record_web_test_diagnostic(322, 0);
                                let focus_reconcile_started = Instant::now();
                                if let (Some(ir), Some(layout)) =
                                    (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref())
                                {
                                    match runtime.reconcile_focus_with_layout(ir, layout) {
                                        Ok(true) => invalidations.mark_build(),
                                        Ok(false) => {}
                                        Err(err) => {
                                            eprintln!(
                                            "Runtime post-layout focus reconciliation error: {err:?}"
                                        );
                                        }
                                    }
                                }
                                let focus_reconcile_ms =
                                    focus_reconcile_started.elapsed().as_secs_f64() * 1000.0;
                                let refresh_hover = invalidations.build
                                    || layout_updates > 0
                                    || pipeline
                                        .scroll_offsets_changed(&runtime.runtime_state.scroll);
                                let runtime_post_layout_started = Instant::now();
                                if let (Some(ir), Some(layout)) =
                                    (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref())
                                {
                                    if runtime.post_layout_hook_after_frame(
                                        ir,
                                        layout,
                                        refresh_hover,
                                    ) {
                                        // Runtime-owned viewport inertia can change the visible
                                        // world used by authored canvas grid/edge batches.
                                        invalidations.mark_build();
                                    }
                                }
                                let runtime_post_layout_ms =
                                    runtime_post_layout_started.elapsed().as_secs_f64() * 1000.0;
                                pipeline.set_viewport_state(&runtime.runtime_state.viewport);
                                // An overlay scrollbar only comes forward for the
                                // pane the pointer is in, or the thumb being dragged.
                                let scrollbar_update_started = Instant::now();
                                let active_bars = pipeline
                                    .prev_ir
                                    .as_ref()
                                    .map(|ir| {
                                        fission_core::scrollbar::active_scrollbar_nodes(
                                            ir,
                                            runtime.runtime_state.interaction.hovered_path(),
                                            runtime.runtime_state.gesture.scrollbar_drag,
                                        )
                                    })
                                    .unwrap_or_default();
                                pipeline.set_active_scrollbars(active_bars);
                                let scrollbar_update_ms =
                                    scrollbar_update_started.elapsed().as_secs_f64() * 1000.0;
                                let accessibility_update_started = Instant::now();
                                if let (Some(ir), Some(layout)) =
                                    (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref())
                                {
                                    record_web_test_diagnostic(323, 0);
                                    accessibility_bridge.update_tree(
                                        ir,
                                        layout,
                                        &runtime,
                                        scale_factor,
                                    );
                                    record_web_test_diagnostic(324, 0);
                                }
                                let accessibility_update_ms =
                                    accessibility_update_started.elapsed().as_secs_f64() * 1000.0;
                                record_web_test_diagnostic(330, 0);
                                let post_layout_ms =
                                    post_layout_started.elapsed().as_secs_f64() * 1000.0;

                                let prepare_started = Instant::now();
                                record_web_test_diagnostic(340, 0);
                                match pipeline.prepare_current(
                                    target_viewport,
                                    target_viewport,
                                    false,
                                    &runtime.runtime_state.scroll,
                                    &runtime.runtime_state.motion,
                                    &runtime.runtime_state.video,
                                    &runtime.runtime_state.web,
                                ) {
                                    Ok(stats) => {
                                        record_web_test_diagnostic(341, 0);
                                        let prepare_ms =
                                            prepare_started.elapsed().as_secs_f64() * 1000.0;
                                        record_web_test_diagnostic(350, 0);
                                        let render_started = Instant::now();
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let mut software_render_ms = 0.0;
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let mut software_scene_recording_ms = 0.0;
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let mut software_rasterization_ms = 0.0;
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let mut software_output_copy_ms = 0.0;
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let mut software_upload_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        let mut software_render_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        let mut software_scene_recording_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        let mut software_rasterization_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        let mut software_output_copy_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        let mut canvas_upload_ms = 0.0;
                                        #[cfg(target_arch = "wasm32")]
                                        {
                                            let Some(renderer) = web_renderer.as_mut() else {
                                                eprintln!("web renderer is unavailable");
                                                diag::end_frame(diag::FrameStats::default());
                                                return;
                                            };
                                            let active_renderer =
                                                renderer.active_name().to_string();
                                            let web_frame_has_content = pipeline
                                                .retained_scene()
                                                .is_some_and(|scene| !scene.roots.is_empty());
                                            match renderer {
                                                WebRenderer::Canvas2d(presenter) => {
                                                    let retained_scene = pipeline
                                                    .retained_scene()
                                                    .expect(
                                                    "retained render scene missing before render",
                                                );
                                                    record_web_test_diagnostic(367, 1);
                                                    let software_render_started = Instant::now();
                                                    let Ok((rgba, timings)) = presenter
                                                        .cpu_renderer
                                                        .render_to_rgba8_with_timings(
                                                            retained_scene,
                                                            render_target_size.0,
                                                            render_target_size.1,
                                                            fission_render::Color {
                                                                r: env
                                                                    .theme
                                                                    .tokens
                                                                    .colors
                                                                    .background
                                                                    .r,
                                                                g: env
                                                                    .theme
                                                                    .tokens
                                                                    .colors
                                                                    .background
                                                                    .g,
                                                                b: env
                                                                    .theme
                                                                    .tokens
                                                                    .colors
                                                                    .background
                                                                    .b,
                                                                a: env
                                                                    .theme
                                                                    .tokens
                                                                    .colors
                                                                    .background
                                                                    .a,
                                                            },
                                                            scale_factor,
                                                            measurer.clone(),
                                                        )
                                                        .inspect_err(|error| {
                                                            report_frame_failure(
                                                                "rasterize software web frame",
                                                                error,
                                                            )
                                                        })
                                                    else {
                                                        diag::end_frame(diag::FrameStats::default());
                                                        return;
                                                    };
                                                    record_web_test_diagnostic(368, 1);
                                                    software_render_ms = software_render_started
                                                        .elapsed()
                                                        .as_secs_f64()
                                                        * 1000.0;
                                                    software_scene_recording_ms =
                                                        timings.scene_recording.as_secs_f64()
                                                            * 1000.0;
                                                    software_rasterization_ms =
                                                        timings.rasterization.as_secs_f64()
                                                            * 1000.0;
                                                    software_output_copy_ms =
                                                        timings.output_copy.as_secs_f64() * 1000.0;

                                                    let canvas_upload_started = Instant::now();
                                                    if let Err(err) = presenter.present(
                                                        &rgba,
                                                        render_target_size.0,
                                                        render_target_size.1,
                                                        scale_factor,
                                                    ) {
                                                        eprintln!(
                                                        "failed to present web canvas frame: {err}"
                                                    );
                                                        diag::end_frame(diag::FrameStats::default());
                                                        return;
                                                    }
                                                    record_web_test_diagnostic(369, 1);
                                                    canvas_upload_ms = canvas_upload_started
                                                        .elapsed()
                                                        .as_secs_f64()
                                                        * 1000.0;
                                                }
                                                WebRenderer::WebGpu(presenter) => {
                                                    if test_control_enabled {
                                                        fission_render_vello::trace_webgpu_frame(
                                                            presented_frames
                                                                .saturating_add(1)
                                                                .try_into()
                                                                .unwrap_or(u32::MAX),
                                                        );
                                                    }
                                                    if swapchain_size.width
                                                        != presenter
                                                            .render_state
                                                            .surface
                                                            .config
                                                            .width
                                                        || swapchain_size.height
                                                            != presenter
                                                                .render_state
                                                                .surface
                                                                .config
                                                                .height
                                                    {
                                                        presenter.render_cx.resize_surface(
                                                            &mut presenter.render_state.surface,
                                                            swapchain_size.width,
                                                            swapchain_size.height,
                                                        );
                                                        let device_handle = &presenter
                                                            .render_cx
                                                            .devices
                                                            [presenter.render_state.surface.dev_id];
                                                        presenter
                                                            .render_state
                                                            .surface
                                                            .surface
                                                            .configure(
                                                                &device_handle.device,
                                                                &presenter
                                                                    .render_state
                                                                    .surface
                                                                    .config,
                                                            );
                                                        sync_tracked_target_texture_size_to_surface(
                                                            &mut presenter
                                                                .render_state
                                                                .target_texture_size,
                                                            swapchain_size,
                                                        );
                                                    }
                                                    if render_target_size
                                                        != presenter
                                                            .render_state
                                                            .target_texture_size
                                                    {
                                                        recreate_target_texture(
                                                            &mut presenter.render_state.surface,
                                                            &presenter.render_cx,
                                                            render_target_size.0,
                                                            render_target_size.1,
                                                        );
                                                        presenter
                                                            .render_state
                                                            .target_texture_size =
                                                            render_target_size;
                                                    }

                                                    let surface_texture =
                                                        match acquire_surface_texture(
                                                            &presenter.render_state.surface.surface,
                                                        ) {
                                                            Ok(texture) => texture,
                                                            Err(err) => {
                                                                eprintln!(
                                                            "failed to get webgpu surface texture: {err}"
                                                        );
                                                                diag::end_frame(
                                                                    diag::FrameStats::default(),
                                                                );
                                                                return;
                                                            }
                                                        };
                                                    record_web_test_diagnostic(367, 2);
                                                    // Create the frame's surface view before Vello
                                                    // submits its render work. Keep this view alive
                                                    // through the later blit/present step instead of
                                                    // synchronously creating it while the GPU queue is
                                                    // busy with the frame submission.
                                                    let surface_view =
                                                        surface_texture.texture.create_view(
                                                            &wgpu::TextureViewDescriptor::default(),
                                                        );
                                                    record_web_test_diagnostic(506, 0);
                                                    let device_handle =
                                                        &presenter.render_cx.devices
                                                            [presenter.render_state.surface.dev_id];

                                                    let clear_color = wgpu::Color {
                                                        r: env.theme.tokens.colors.background.r
                                                            as f64
                                                            / 255.0,
                                                        g: env.theme.tokens.colors.background.g
                                                            as f64
                                                            / 255.0,
                                                        b: env.theme.tokens.colors.background.b
                                                            as f64
                                                            / 255.0,
                                                        a: env.theme.tokens.colors.background.a
                                                            as f64
                                                            / 255.0,
                                                    };
                                                    match &mut presenter.render_state.main_renderer
                                                    {
                                                        MainRenderer::Vello {
                                                            renderer,
                                                            texture_compositor,
                                                        } => {
                                                            let texture_plans =
                                                                pipeline.texture_compositor_plans();
                                                            let texture_plans_fit_limits =
                                                                texture_plans_fit_device_limits(
                                                                    texture_plans,
                                                                    scale_factor,
                                                                    device_handle
                                                                        .device
                                                                        .limits()
                                                                        .max_texture_dimension_2d,
                                                                );
                                                            let has_active_scroll_offsets = runtime
                                                                .runtime_state
                                                                .scroll
                                                                .offsets
                                                                .values()
                                                                .any(|offset| offset.abs() > 0.5);
                                                            let enable_texture_compositor =
                                                            web_bool_global(
                                                                "FISSION_ENABLE_TEXTURE_COMPOSITOR",
                                                            );
                                                            if !enable_texture_compositor
                                                                || texture_plans.is_empty()
                                                                || !texture_plans_fit_limits
                                                                || has_active_scroll_offsets
                                                            {
                                                                let retained_scene = pipeline
                                                                .retained_scene()
                                                                .expect(
                                                                    "retained render scene missing before render",
                                                                );
                                                                if web_rendered_frames == 0 {
                                                                    log::info!(
                                                                    "Fission WebGPU first content frame: roots={}, target={}x{}",
                                                                    retained_scene.roots.len(),
                                                                    render_target_size.0,
                                                                    render_target_size.1,
                                                                );
                                                                }
                                                                renderer
                                                                .render(
                                                                    &device_handle.device,
                                                                    &device_handle.queue,
                                                                    retained_scene,
                                                                    measurer.clone(),
                                                                    scale_factor,
                                                                    &presenter
                                                                        .render_state
                                                                        .surface
                                                                        .target_view,
                                                                    render_target_size.0,
                                                                    render_target_size.1,
                                                                    Some(theme_background_render_color(&env)),
                                                                )
                                                                .inspect_err(|error| report_frame_failure("render webgpu frame", error))
.ok();
                                                            } else {
                                                                let force_full_compositor_redraw =
                                                                    invalidations.build
                                                                        || invalidations.layout
                                                                        || invalidations.paint;
                                                                let _compositor_stats =
                                                                    texture_compositor
                                                                        .render_layers(
                                                                            &device_handle.device,
                                                                            &device_handle.queue,
                                                                            renderer,
                                                                            measurer.clone(),
                                                                            scale_factor,
                                                                            render_target_size.0,
                                                                            render_target_size.1,
                                                                            pipeline
                                                                                .texture_compositor_root_transform(),
                                                                            texture_plans,
                                                                            force_full_compositor_redraw,
                                                                            clear_color,
                                                                            &presenter
                                                                                .render_state
                                                                                .surface
                                                                                .target_view,
                                                                        )
                                                                        .inspect_err(|error| report_frame_failure("composite webgpu texture layers", error))
.ok();
                                                            }
                                                        }
                                                        MainRenderer::Software { .. } => {}
                                                    }
                                                    record_web_test_diagnostic(368, 2);
                                                    record_web_test_diagnostic(499, 0);

                                                    let mut encoder = device_handle
                                                        .device
                                                        .create_command_encoder(
                                                            &wgpu::CommandEncoderDescriptor {
                                                                label: Some("WebGPU Surface Blit"),
                                                            },
                                                        );
                                                    record_web_test_diagnostic(507, 0);
                                                    {
                                                        let _pass = encoder.begin_render_pass(
                                                        &wgpu::RenderPassDescriptor {
                                                            label: Some(
                                                                "Fission WebGPU Surface Clear",
                                                            ),
                                                            color_attachments: &[Some(
                                                                wgpu::RenderPassColorAttachment {
                                                                    view: &surface_view,
                                                                    resolve_target: None,
                                                                    depth_slice: None,
                                                                    ops: wgpu::Operations {
                                                                        load: wgpu::LoadOp::Clear(
                                                                            clear_color,
                                                                        ),
                                                                        store: wgpu::StoreOp::Store,
                                                                    },
                                                                },
                                                            )],
                                                            depth_stencil_attachment: None,
                                                            timestamp_writes: None,
                                                            occlusion_query_set: None,
                                                            multiview_mask: None,
                                                        },
                                                    );
                                                    }
                                                    record_web_test_diagnostic(508, 0);
                                                    record_web_test_diagnostic(500, 0);
                                                    presenter
                                                        .render_state
                                                        .surface
                                                        .blitter
                                                        .copy(&mut encoder, &surface_view);
                                                    record_web_test_diagnostic(501, 0);
                                                    if test_control_enabled {
                                                        fission_render_vello::trace_webgpu_queue_submission(4);
                                                    }
                                                    device_handle
                                                        .queue
                                                        .submit(Some(encoder.finish()));
                                                    record_web_test_diagnostic(502, 0);
                                                    surface_texture.present();
                                                    record_web_test_diagnostic(503, 0);
                                                    drop(surface_view);
                                                    record_web_test_diagnostic(369, 2);
                                                }
                                            }

                                            let capture_ready =
                                                !pending_capture_settle || resize_settled;
                                            if capture_ready {
                                                pending_capture_settle = false;
                                                if let Some(path) = pending_screenshot_path.take() {
                                                    if let Some(response_tx) =
                                                        pending_screenshot_response_tx.take()
                                                    {
                                                        if path == "__pump__" {
                                                            record_web_test_diagnostic(504, 0);
                                                            let _ = response_tx.send(
                                                            fission_test_driver::TestResponse::Ok {},
                                                        );
                                                            record_web_test_diagnostic(505, 0);
                                                        } else if let WebRenderer::WebGpu(
                                                            presenter,
                                                        ) = renderer
                                                        {
                                                            record_web_test_diagnostic(367, 3);
                                                            let screenshot_texture = &presenter
                                                                .render_state
                                                                .surface
                                                                .target_texture;
                                                            // Web captures describe the canvas backing store,
                                                            // not its CSS-pixel layout size (which differs at DPR > 1).
                                                            let screenshot_dimensions = (
                                                                screenshot_texture.width(),
                                                                screenshot_texture.height(),
                                                            );
                                                            let device_handle = &presenter
                                                                .render_cx
                                                                .devices[presenter
                                                                .render_state
                                                                .surface
                                                                .dev_id];
                                                            gpu_screenshot_async(
                                                                &presenter.render_cx.instance,
                                                                &device_handle.device,
                                                                &device_handle.queue,
                                                                screenshot_texture,
                                                                screenshot_dimensions.0,
                                                                screenshot_dimensions.1,
                                                                screenshot_dimensions.0,
                                                                screenshot_dimensions.1,
                                                                response_tx,
                                                            );
                                                            record_web_test_diagnostic(368, 3);
                                                        } else {
                                                            let _ = response_tx.send(
                                                            fission_test_driver::TestResponse::Error {
                                                                message: "renderer_screenshot_unavailable: use browser-host capture with the Canvas2D renderer".into(),
                                                            },
                                                        );
                                                        }
                                                    }
                                                }
                                            }

                                            #[cfg(target_arch = "wasm32")]
                                            if let WebRenderer::WebGpu(presenter) = renderer {
                                                let device_handle = &presenter.render_cx.devices
                                                    [presenter.render_state.surface.dev_id];
                                                let queue = device_handle.queue.clone();
                                                let queue_backpressure =
                                                    webgpu_queue_backpressure.clone();
                                                let completion_proxy = event_proxy.clone();
                                                let submitted_frame = presented_frames
                                                    .saturating_add(1)
                                                    .try_into()
                                                    .unwrap_or(u32::MAX);
                                                let submitted_at = Instant::now();
                                                let submission_generation =
                                                    queue_backpressure.mark_submitted();
                                                if test_control_enabled
                                                && fission_render_vello::webgpu_queue_diagnostics_enabled()
                                            {
                                                arm_webgpu_completion_timeout_diagnostic(
                                                    queue_backpressure.clone(),
                                                    submission_generation,
                                                    submitted_frame,
                                                );
                                            }
                                                record_web_test_diagnostic(552, submitted_frame);
                                                queue.on_submitted_work_done(move || {
                                                    if !queue_backpressure.is_submission_in_flight(
                                                        submission_generation,
                                                    ) {
                                                        return;
                                                    }
                                                    record_web_test_diagnostic(
                                                        553,
                                                        submitted_frame,
                                                    );
                                                    let queue_wait_ms = Instant::now()
                                                        .duration_since(submitted_at)
                                                        .as_millis()
                                                        .try_into()
                                                        .unwrap_or(u32::MAX);
                                                    record_web_test_diagnostic(558, queue_wait_ms);
                                                    if queue_backpressure.complete_work() {
                                                        record_web_test_diagnostic(
                                                            554,
                                                            submitted_frame,
                                                        );
                                                        send_wake_event(&completion_proxy);
                                                    }
                                                });
                                            }

                                            pending_resize = None;
                                            if resize_settled {
                                                resize_needs_settled_frame = false;
                                            }
                                            invalidations = InvalidationSet::default();

                                            record_web_test_diagnostic(351, 0);
                                            presented_frames = presented_frames.saturating_add(1);
                                            if !resize_needs_settled_frame
                                                && !live_resize.is_live(Instant::now())
                                            {
                                                for response_tx in
                                                    pending_pump_response_txs.drain(..)
                                                {
                                                    let _ = response_tx.send(
                                                        fission_test_driver::TestResponse::Ok {},
                                                    );
                                                }
                                            }
                                            if web_frame_has_content {
                                                web_rendered_frames =
                                                    web_rendered_frames.saturating_add(1);
                                            }
                                            flush_text_traces(
                                                text_trace_enabled,
                                                &mut pending_text_traces,
                                                presented_frames,
                                            );

                                            let total_ms = now.elapsed().as_secs_f64() * 1000.0;
                                            publish_web_frame_perf(
                                                &active_renderer,
                                                total_ms,
                                                web_rendered_frames,
                                            );
                                            // The opt-in test bridge owns the submitted-layout
                                            // acknowledgement; compositor paint is observed by
                                            // the Chromium-owning test driver.
                                            if test_control_enabled {
                                                web_test_control::publish_frame(
                                                    target_viewport.width,
                                                    target_viewport.height,
                                                    web_rendered_frames,
                                                );
                                            }
                                            publish_web_frame_stage_perf(&WebFrameStagePerf {
                                                renderer: &active_renderer,
                                                update_ms,
                                                build_ms,
                                                layout_ms,
                                                post_layout_ms,
                                                focus_reconcile_ms,
                                                runtime_post_layout_ms,
                                                scrollbar_update_ms,
                                                accessibility_update_ms,
                                                prepare_ms,
                                                render_present_ms: render_started
                                                    .elapsed()
                                                    .as_secs_f64()
                                                    * 1000.0,
                                                surface_acquire_ms: 0.0,
                                                surface_blit_ms: 0.0,
                                                surface_submit_ms: 0.0,
                                                screenshot_ms: 0.0,
                                                surface_present_ms: 0.0,
                                                software_render_ms,
                                                software_scene_recording_ms,
                                                software_rasterization_ms,
                                                software_output_copy_ms,
                                                canvas_upload_ms,
                                                total_ms,
                                                rebuilt,
                                                nodes: pipeline
                                                    .prev_ir
                                                    .as_ref()
                                                    .map_or(0, |ir| ir.nodes.len() as u32),
                                                layout_updates: layout_updates as u32,
                                                paint_hits: stats.paint_hits as u32,
                                                paint_misses: stats.paint_misses as u32,
                                            });
                                            if let Some(input_at) = pending_input_at.take() {
                                                publish_web_input_latency(
                                                    &active_renderer,
                                                    input_at.elapsed().as_secs_f64() * 1000.0,
                                                );
                                            }

                                            if let (Some(overlay), Some(ir), Some(layout)) = (
                                                web_link_overlay.as_mut(),
                                                pipeline.prev_ir.as_ref(),
                                                pipeline.last_snapshot.as_ref(),
                                            ) {
                                                let records = collect_semantic_records_with_runtime(
                                                    ir, layout, runtime,
                                                );
                                                if let Err(error) = overlay.sync(
                                                    &records,
                                                    target_viewport,
                                                    &web_link_activation_queue,
                                                    &event_proxy,
                                                ) {
                                                    eprintln!(
                                                    "fission-shell-winit: link DOM projection failed: {error}"
                                                );
                                                }
                                            }

                                            diag::end_frame(diag::FrameStats::default());
                                        }
                                        #[cfg(not(target_arch = "wasm32"))]
                                        {
                                            let render_state =
                                                render_state.as_mut().expect("render state");
                                            let surface_acquire_started = Instant::now();
                                            let (surface_texture, surface_acquire_ms) =
                                                match acquire_surface_texture(
                                                    &render_state.surface.surface,
                                                ) {
                                                    Ok(texture) => (
                                                        texture,
                                                        surface_acquire_started
                                                            .elapsed()
                                                            .as_secs_f64()
                                                            * 1000.0,
                                                    ),
                                                    Err(error) => {
                                                        match surface_acquire_recovery(&error) {
                                                            SurfaceAcquireRecovery::Reconfigure => {
                                                                let device_handle = &render_cx
                                                                    .devices
                                                                    [render_state.surface.dev_id];
                                                                // A failed frame must discard any synthetic
                                                                // or otherwise stale pending viewport. If it
                                                                // remains pending, the next frame immediately
                                                                // configures the surface back to the rejected
                                                                // dimensions and enters a retry loop.
                                                                let recovered_viewport =
                                                                WindowViewportState::from_window(
                                                                    window,
                                                                );
                                                                #[cfg(not(target_os = "android"))]
                                                                {
                                                                    window_viewport =
                                                                        recovered_viewport;
                                                                }
                                                                #[cfg(target_os = "android")]
                                                                {
                                                                    window_viewport =
                                                                        Some(recovered_viewport);
                                                                }
                                                                pending_resize =
                                                                    Some(recovered_viewport);
                                                                let physical_size =
                                                                    recovered_viewport
                                                                        .physical_size;
                                                                if physical_size.width > 0
                                                                    && physical_size.height > 0
                                                                {
                                                                    render_state
                                                                        .surface
                                                                        .config
                                                                        .width =
                                                                        physical_size.width;
                                                                    render_state
                                                                        .surface
                                                                        .config
                                                                        .height =
                                                                        physical_size.height;
                                                                }
                                                                let capabilities = render_state
                                                                    .surface
                                                                    .surface
                                                                    .get_capabilities(
                                                                        device_handle.adapter(),
                                                                    );
                                                                render_state
                                                                    .surface
                                                                    .config
                                                                    .alpha_mode =
                                                                    preferred_surface_alpha_mode(
                                                                        &capabilities.alpha_modes,
                                                                    );
                                                                render_state
                                                                    .surface
                                                                    .surface
                                                                    .configure(
                                                                        &device_handle.device,
                                                                        &render_state
                                                                            .surface
                                                                            .config,
                                                                    );
                                                                eprintln!(
                                                            "render surface became {error}; reconfigured and retrying"
                                                        );
                                                            }
                                                            SurfaceAcquireRecovery::Retry => {
                                                                if matches!(
                                                                    error,
                                                                    SurfaceAcquireError::Occluded
                                                                ) {
                                                                    if !surface_occluded {
                                                                        eprintln!(
                                                                    "render surface is occluded; pausing redraws until the window is visible"
                                                                );
                                                                    }
                                                                    surface_occluded = true;
                                                                } else {
                                                                    eprintln!(
                                                                "render surface acquisition was {error}; retrying"
                                                            );
                                                                }
                                                            }
                                                        }
                                                        if !surface_occluded {
                                                            request_redraw_logged(
                                                                &window,
                                                                elwt,
                                                                &mut last_redraw_at,
                                                                min_frame,
                                                                &mut redraw_pending,
                                                                &mut frame_trace,
                                                                "surface_acquire_recovery",
                                                            );
                                                        }
                                                        // A covered window cannot present, but live test commands
                                                        // waiting on this frame are still answered: a pump once the
                                                        // frame is built, a screenshot from a software rendering of it.
                                                        if surface_occluded {
                                                            if let (Some(path), Some(tx)) = (
                                                                pending_screenshot_path.take(),
                                                                pending_screenshot_response_tx
                                                                    .take(),
                                                            ) {
                                                                pending_capture_settle = false;
                                                                let response = if path == "__pump__"
                                                                {
                                                                    fission_test_driver::TestResponse::Ok {}
                                                                } else {
                                                                    let background = env
                                                                        .theme
                                                                        .tokens
                                                                        .colors
                                                                        .background;
                                                                    covered_window_screenshot(
                                                                pipeline.retained_scene().map(|scene| {
fission_render_vello::cpu::render_to_rgba8(
                                                                        scene,
                                                                        render_target_size.0,
                                                                        render_target_size.1,
                                                                        fission_render::Color {
                                                                            r: background.r,
                                                                            g: background.g,
                                                                            b: background.b,
                                                                            a: background.a,
                                                                        },
                                                                        scale_factor,
                                                                        measurer.clone(),
                                                                    )
                                                                }),
                                                                render_target_size,
                                                                layout_size_to_image_dimensions(
                                                                    target_viewport,
                                                                ),
                                                                (path != "__capture__")
                                                                    .then_some(path.as_str()),
                                                            )
                                                                };
                                                                let _ = tx.send(response);
                                                            }
                                                        }
                                                        diag::end_frame(diag::FrameStats::default());
                                                        return;
                                                    }
                                                };
                                            let device_handle =
                                                &render_cx.devices[render_state.surface.dev_id];

                                            let clear_color = wgpu::Color {
                                                r: env.theme.tokens.colors.background.r as f64
                                                    / 255.0,
                                                g: env.theme.tokens.colors.background.g as f64
                                                    / 255.0,
                                                b: env.theme.tokens.colors.background.b as f64
                                                    / 255.0,
                                                a: env.theme.tokens.colors.background.a as f64
                                                    / 255.0,
                                            };
                                            #[cfg(feature = "scene3d")]
                                            let (scene3d_bindings, scene3d_ready) = if matches!(
                                                &render_state.main_renderer,
                                                MainRenderer::Vello { .. }
                                            ) {
                                                render_scene3d_external_surfaces(
                                                    render_state,
                                                    &device_handle.device,
                                                    &device_handle.queue,
                                                    &pipeline.native_surfaces,
                                                    scale_factor,
                                                )
                                            } else {
                                                (ExternalTextureBindings::new(), true)
                                            };
                                            #[cfg(feature = "scene3d")]
                                            if !scene3d_ready {
                                                request_redraw_logged(
                                                    &window,
                                                    elwt,
                                                    &mut last_redraw_at,
                                                    min_frame,
                                                    &mut redraw_pending,
                                                    &mut frame_trace,
                                                    "scene3d_assets_loading",
                                                );
                                            }
                                            #[cfg(not(feature = "scene3d"))]
                                            let scene3d_bindings = ExternalTextureBindings::new();
                                            match &mut render_state.main_renderer {
                                                MainRenderer::Vello {
                                                    renderer,
                                                    texture_compositor,
                                                } => {
                                                    let texture_plans =
                                                        pipeline.texture_compositor_plans();
                                                    let texture_plans_fit_limits =
                                                        texture_plans_fit_device_limits(
                                                            texture_plans,
                                                            scale_factor,
                                                            device_handle
                                                                .device
                                                                .limits()
                                                                .max_texture_dimension_2d,
                                                        );
                                                    let has_active_scroll_offsets = runtime
                                                        .runtime_state
                                                        .scroll
                                                        .offsets
                                                        .values()
                                                        .any(|offset| offset.abs() > 0.5);
                                                    let enable_texture_compositor = std::env::var(
                                                        "FISSION_ENABLE_TEXTURE_COMPOSITOR",
                                                    )
                                                    .ok()
                                                    .as_deref()
                                                        == Some("1");
                                                    if !enable_texture_compositor
                                                        || texture_plans.is_empty()
                                                        || !texture_plans_fit_limits
                                                        || has_active_scroll_offsets
                                                        || !pipeline.native_surfaces.is_empty()
                                                    {
                                                        let retained_scene = pipeline
                                                        .retained_scene()
                                                        .expect(
                                                            "retained render scene missing before render",
                                                        );
                                                        renderer
                                                            .render_with_external_textures(
                                                                &device_handle.device,
                                                                &device_handle.queue,
                                                                retained_scene,
                                                                measurer.clone(),
                                                                scale_factor,
                                                                &render_state.surface.target_view,
                                                                render_target_size.0,
                                                                render_target_size.1,
                                                                Some(
                                                                    theme_background_render_color(
                                                                        &env,
                                                                    ),
                                                                ),
                                                                &scene3d_bindings,
                                                            )
                                                            .inspect_err(|error| {
                                                                report_frame_failure(
                                                                    "render frame",
                                                                    error,
                                                                )
                                                            })
                                                            .ok();
                                                    } else {
                                                        let force_full_compositor_redraw =
                                                            invalidations.build
                                                                || invalidations.layout
                                                                || invalidations.paint;
                                                        let _compositor_stats = texture_compositor
                                                        .render_layers(
                                                            &device_handle.device,
                                                            &device_handle.queue,
                                                            renderer,
                                                            measurer.clone(),
                                                            scale_factor,
                                                            render_target_size.0,
                                                            render_target_size.1,
                                                            pipeline
                                                                .texture_compositor_root_transform(
                                                                ),
                                                            texture_plans,
                                                            force_full_compositor_redraw,
                                                            clear_color,
                                                            &render_state.surface.target_view,
                                                        )
                                                        .inspect_err(|error| {
                                                            report_frame_failure(
                                                                "composite texture layers",
                                                                error,
                                                            )
                                                        })
                                                        .ok();
                                                    }
                                                }
                                                MainRenderer::Software { cpu_renderer } => {
                                                    let has_dynamic_surfaces = stats.video_surfaces
                                                        > 0
                                                        || !pipeline.web_surfaces.is_empty()
                                                        || !pipeline.native_surfaces.is_empty();
                                                    if crate::pipeline::software_frame_needs_raster(
                                                        software_frame_valid,
                                                        invalidations,
                                                        stats.paint_misses,
                                                        has_dynamic_surfaces,
                                                    ) {
                                                        let retained_scene = pipeline
                                                        .retained_scene()
                                                        .expect(
                                                            "retained render scene missing before render",
                                                        );
                                                        let software_render_started =
                                                            Instant::now();
                                                        let Ok((rgba, timings)) = cpu_renderer
                                                            .render_to_rgba8_with_timings(
                                                                retained_scene,
                                                                render_target_size.0,
                                                                render_target_size.1,
                                                                fission_render::Color {
                                                                    r: env
                                                                        .theme
                                                                        .tokens
                                                                        .colors
                                                                        .background
                                                                        .r,
                                                                    g: env
                                                                        .theme
                                                                        .tokens
                                                                        .colors
                                                                        .background
                                                                        .g,
                                                                    b: env
                                                                        .theme
                                                                        .tokens
                                                                        .colors
                                                                        .background
                                                                        .b,
                                                                    a: env
                                                                        .theme
                                                                        .tokens
                                                                        .colors
                                                                        .background
                                                                        .a,
                                                                },
                                                                scale_factor,
                                                                measurer.clone(),
                                                            )
                                                            .inspect_err(|error| {
                                                                report_frame_failure(
                                                                    "rasterize software frame",
                                                                    error,
                                                                )
                                                            })
                                                        else {
                                                            diag::end_frame(
                                                                diag::FrameStats::default(),
                                                            );
                                                            return;
                                                        };
                                                        software_render_ms = software_render_started
                                                            .elapsed()
                                                            .as_secs_f64()
                                                            * 1000.0;
                                                        software_scene_recording_ms =
                                                            timings.scene_recording.as_secs_f64()
                                                                * 1000.0;
                                                        software_rasterization_ms =
                                                            timings.rasterization.as_secs_f64()
                                                                * 1000.0;
                                                        software_output_copy_ms =
                                                            timings.output_copy.as_secs_f64()
                                                                * 1000.0;
                                                        let software_upload_started =
                                                            Instant::now();
                                                        device_handle.queue.write_texture(
                                                            wgpu::TexelCopyTextureInfo {
                                                                texture: &render_state
                                                                    .surface
                                                                    .target_texture,
                                                                mip_level: 0,
                                                                origin: wgpu::Origin3d::ZERO,
                                                                aspect: wgpu::TextureAspect::All,
                                                            },
                                                            &rgba,
                                                            wgpu::TexelCopyBufferLayout {
                                                                offset: 0,
                                                                bytes_per_row: Some(
                                                                    render_target_size.0 * 4,
                                                                ),
                                                                rows_per_image: Some(
                                                                    render_target_size.1,
                                                                ),
                                                            },
                                                            wgpu::Extent3d {
                                                                width: render_target_size.0,
                                                                height: render_target_size.1,
                                                                depth_or_array_layers: 1,
                                                            },
                                                        );
                                                        software_upload_ms = software_upload_started
                                                            .elapsed()
                                                            .as_secs_f64()
                                                            * 1000.0;
                                                        software_frame_valid = true;
                                                    }
                                                }
                                            }

                                            let surface_blit_started = Instant::now();
                                            let surface_view = surface_texture.texture.create_view(
                                                &wgpu::TextureViewDescriptor::default(),
                                            );

                                            let mut encoder =
                                                device_handle.device.create_command_encoder(
                                                    &wgpu::CommandEncoderDescriptor {
                                                        label: Some("Surface Blit"),
                                                    },
                                                );

                                            render_state
                                                .surface
                                                .blitter
                                                .copy(&mut encoder, &surface_view);

                                            let command_buffer = encoder.finish();
                                            let surface_blit_ms =
                                                surface_blit_started.elapsed().as_secs_f64()
                                                    * 1000.0;
                                            let surface_submit_started = Instant::now();
                                            device_handle.queue.submit(Some(command_buffer));
                                            let surface_submit_ms =
                                                surface_submit_started.elapsed().as_secs_f64()
                                                    * 1000.0;

                                            let screenshot_started = Instant::now();
                                            let capture_ready =
                                                !pending_capture_settle || resize_settled;
                                            if capture_ready {
                                                pending_capture_settle = false;
                                            }
                                            if capture_ready {
                                                if let Some(path) = pending_screenshot_path.take() {
                                                    let screenshot_dimensions =
                                                        layout_size_to_image_dimensions(
                                                            target_viewport,
                                                        );
                                                    if let Some(tx) =
                                                        pending_screenshot_response_tx.take()
                                                    {
                                                        if path == "__pump__" {
                                                            let _ = tx.send(
                                                            fission_test_driver::TestResponse::Ok {},
                                                        );
                                                        } else if path == "__capture__" {
                                                            let resp = gpu_screenshot(
                                                                &device_handle.device,
                                                                &device_handle.queue,
                                                                &render_state
                                                                    .surface
                                                                    .target_texture,
                                                                render_target_size.0,
                                                                render_target_size.1,
                                                                screenshot_dimensions.0,
                                                                screenshot_dimensions.1,
                                                                None,
                                                            );
                                                            let _ = tx.send(resp);
                                                        } else {
                                                            let resp = gpu_screenshot(
                                                                &device_handle.device,
                                                                &device_handle.queue,
                                                                &render_state
                                                                    .surface
                                                                    .target_texture,
                                                                render_target_size.0,
                                                                render_target_size.1,
                                                                screenshot_dimensions.0,
                                                                screenshot_dimensions.1,
                                                                Some(&path),
                                                            );
                                                            let _ = tx.send(resp);
                                                        }
                                                    }
                                                }
                                            }

                                            let screenshot_ms =
                                                screenshot_started.elapsed().as_secs_f64() * 1000.0;
                                            let surface_present_started = Instant::now();
                                            present_native_surface_frame(
                                                window,
                                                surface_texture,
                                                is_linux_wayland_event_loop(elwt),
                                            );
                                            if let Some(hook) = &app.presented_frame_hook {
                                                hook();
                                            }
                                            let surface_present_ms =
                                                surface_present_started.elapsed().as_secs_f64()
                                                    * 1000.0;
                                            pending_resize = None;
                                            if resize_settled {
                                                resize_needs_settled_frame = false;
                                            }
                                            invalidations = InvalidationSet::default();

                                            presented_frames = presented_frames.saturating_add(1);
                                            if !resize_needs_settled_frame
                                                && !live_resize.is_live(Instant::now())
                                            {
                                                for response_tx in
                                                    pending_pump_response_txs.drain(..)
                                                {
                                                    let _ = response_tx.send(
                                                        fission_test_driver::TestResponse::Ok {},
                                                    );
                                                }
                                            }
                                            flush_text_traces(
                                                text_trace_enabled,
                                                &mut pending_text_traces,
                                                presented_frames,
                                            );
                                            if let Some(input_at) = pending_input_at.take() {
                                                publish_input_latency(
                                                    &render_state.renderer_report.active,
                                                    input_at.elapsed().as_secs_f64() * 1000.0,
                                                );
                                            }

                                            diag::emit(
                                                diag::DiagCategory::Frame,
                                                diag::DiagLevel::Debug,
                                                diag::DiagEventKind::FramePerformance {
                                                    renderer: render_state
                                                        .renderer_report
                                                        .active
                                                        .clone(),
                                                    total_ms: now.elapsed().as_secs_f64() * 1000.0,
                                                },
                                            );
                                            diag::emit(
                                                diag::DiagCategory::Frame,
                                                diag::DiagLevel::Debug,
                                                diag::DiagEventKind::FrameStagePerformance {
                                                    renderer: render_state
                                                        .renderer_report
                                                        .active
                                                        .clone(),
                                                    update_ms,
                                                    build_ms,
                                                    layout_ms,
                                                    post_layout_ms,
                                                    focus_reconcile_ms,
                                                    runtime_post_layout_ms,
                                                    scrollbar_update_ms,
                                                    accessibility_update_ms,
                                                    prepare_ms,
                                                    render_present_ms: render_started
                                                        .elapsed()
                                                        .as_secs_f64()
                                                        * 1000.0,
                                                    surface_acquire_ms,
                                                    surface_blit_ms,
                                                    surface_submit_ms,
                                                    screenshot_ms,
                                                    surface_present_ms,
                                                    software_render_ms,
                                                    software_scene_recording_ms,
                                                    software_rasterization_ms,
                                                    software_output_copy_ms,
                                                    software_upload_ms,
                                                    total_ms: now.elapsed().as_secs_f64() * 1000.0,
                                                    rebuilt,
                                                    nodes: pipeline
                                                        .prev_ir
                                                        .as_ref()
                                                        .map_or(0, |ir| ir.nodes.len() as u32),
                                                    layout_updates: layout_updates as u32,
                                                    paint_hits: stats.paint_hits as u32,
                                                    paint_misses: stats.paint_misses as u32,
                                                },
                                            );
                                            record_web_test_diagnostic(352, 0);
                                            diag::end_frame(diag::FrameStats::default());
                                        }
                                    }
                                    Err(e) => {
                                        eprintln!("Pipeline error: {:?}", e);
                                        diag::end_frame(diag::FrameStats::default());
                                    }
                                }
                            }
                            WindowEvent::CloseRequested => {
                                #[cfg(feature = "tray")]
                                let hidden = active_tray.lock().ok().is_some_and(|active| {
                                    window_controls::hide_to_tray(window, active.as_ref())
                                });
                                #[cfg(not(feature = "tray"))]
                                let hidden = window_controls::hide_to_tray(window);
                                if !hidden {
                                    #[cfg(all(
                                        not(target_arch = "wasm32"),
                                        not(target_os = "android"),
                                        not(target_os = "ios")
                                    ))]
                                    close_signal.store(true, std::sync::atomic::Ordering::Relaxed);
                                    #[cfg(any(
                                        target_arch = "wasm32",
                                        target_os = "android",
                                        target_os = "ios"
                                    ))]
                                    elwt.exit();
                                }
                            }
                            // Input Handling — delegates to the same extracted functions
                            // that TestEvent handlers use.
                            WindowEvent::CursorMoved { position, .. } => {
                                last_cursor_position = Some(position);
                                let point =
                                    window_physical_position_to_layout_point(window, position);
                                handle_cursor_moved(
                                    point.x,
                                    point.y,
                                    PointerId::MOUSE,
                                    PointerKind::Mouse,
                                    current_mods,
                                    &mut runtime,
                                    &pipeline,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    &mut invalidations,
                                );
                            }
                            WindowEvent::CursorLeft { .. } => {
                                handle_cursor_left(
                                    last_cursor_position,
                                    &mut runtime,
                                    &pipeline,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    &mut invalidations,
                                );
                                last_cursor_position = None;
                            }
                            WindowEvent::HoveredFile(path) => {
                                if let Some(position) = last_cursor_position {
                                    let point =
                                        window_physical_position_to_layout_point(window, position);
                                    handle_external_drag(
                                        ExternalDragEvent::Hover {
                                            point,
                                            paths: vec![path.to_string_lossy().into_owned()],
                                            modifiers: current_mods,
                                        },
                                        &mut runtime,
                                        &pipeline,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        &mut invalidations,
                                    );
                                }
                            }
                            WindowEvent::HoveredFileCancelled => {
                                handle_external_drag(
                                    ExternalDragEvent::Cancel,
                                    &mut runtime,
                                    &pipeline,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    &mut invalidations,
                                );
                            }
                            WindowEvent::DroppedFile(path) => {
                                if let Some(position) = last_cursor_position {
                                    let point =
                                        window_physical_position_to_layout_point(window, position);
                                    handle_external_drag(
                                        ExternalDragEvent::Drop {
                                            point,
                                            paths: vec![path.to_string_lossy().into_owned()],
                                            modifiers: current_mods,
                                        },
                                        &mut runtime,
                                        &pipeline,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        &mut invalidations,
                                    );
                                }
                            }
                            WindowEvent::MouseInput { state, button, .. } => {
                                pending_input_at.get_or_insert_with(Instant::now);
                                if let Some(position) = last_cursor_position {
                                    let point =
                                        window_physical_position_to_layout_point(window, position);
                                    if let Some(btn) = map_mouse_button(button) {
                                        let is_pressed = state.is_pressed();
                                        #[cfg(not(any(
                                            target_arch = "wasm32",
                                            target_os = "android",
                                            target_os = "ios"
                                        )))]
                                        if is_pressed
                                            && btn == PointerButton::Primary
                                            && window_drag
                                                .handle_press(window, &runtime, &pipeline, point)
                                        {
                                            invalidations.mark_build();
                                            window.request_redraw();
                                            return;
                                        }
                                        #[cfg(target_arch = "wasm32")]
                                        let is_secondary_release =
                                            !is_pressed && matches!(btn, PointerButton::Secondary);
                                        handle_mouse_button(
                                            point.x,
                                            point.y,
                                            btn,
                                            is_pressed,
                                            PointerId::MOUSE,
                                            PointerKind::Mouse,
                                            current_mods,
                                            &mut runtime,
                                            &mut pipeline,
                                            &env,
                                            &mut coalesced_text_rebuild_deadline,
                                            &mut pending_coalesced_text_focus_build,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            text_trace_enabled,
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            presented_frames,
                                            &mut last_blink_toggle,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                        #[cfg(target_arch = "wasm32")]
                                        if is_secondary_release {
                                            last_web_secondary_up = Some((point, Instant::now()));
                                        }
                                    }
                                }
                            }
                            WindowEvent::MouseWheel { delta, phase, .. } => {
                                pending_input_at.get_or_insert_with(Instant::now);
                                if let Some(position) = last_cursor_position {
                                    let scale_factor = window.scale_factor();
                                    let point =
                                        window_physical_position_to_layout_point(window, position);

                                    let (dx, dy, delta_mode) =
                                        normalize_winit_scroll_delta(&delta, scale_factor);

                                    if std::env::var("FISSION_SCROLL_TRACE").ok().as_deref()
                                        == Some("1")
                                    {
                                        eprintln!(
                                        "[scroll-trace] mousewheel raw={:?} point=({:.1},{:.1}) delta=({:.1},{:.1})",
                                        delta, point.x, point.y, dx, dy
                                    );
                                    }
                                    handle_scroll(
                                        point.x,
                                        point.y,
                                        dx,
                                        dy,
                                        delta_mode,
                                        map_touch_phase(phase),
                                        current_mods,
                                        &mut runtime,
                                        &pipeline,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        &mut invalidations,
                                    );
                                }
                            }
                            WindowEvent::PinchGesture { delta, phase, .. } => {
                                let physical_point = last_cursor_position.unwrap_or_else(|| {
                                    let size = window.inner_size();
                                    PhysicalPosition::new(
                                        f64::from(size.width) * 0.5,
                                        f64::from(size.height) * 0.5,
                                    )
                                });
                                let point = window_physical_position_to_layout_point(
                                    window,
                                    physical_point,
                                );
                                handle_pointer_signal(
                                    PointerEvent::Magnify {
                                        point,
                                        scale_factor: magnification_scale_factor(delta),
                                        phase: map_touch_phase(phase),
                                        modifiers: current_mods,
                                    },
                                    "magnify",
                                    &mut runtime,
                                    &pipeline,
                                    &effect_result_tx,
                                    &event_proxy,
                                    &async_registry,
                                    &mut active_services,
                                    &mut service_bindings,
                                    &mut next_service_instance_id,
                                    &window,
                                    elwt,
                                    &mut last_redraw_at,
                                    min_frame,
                                    &mut redraw_pending,
                                    &mut frame_trace,
                                    &mut invalidations,
                                );
                            }
                            WindowEvent::Touch(touch) => {
                                pending_input_at.get_or_insert_with(Instant::now);
                                let current_position = touch.location;
                                // Some mobile backends report the end/cancel location after the
                                // contact has already been cleared. Keep the last active touch
                                // position so a normal tap releases over the same hit target.
                                let position = match touch.phase {
                                    TouchPhase::Ended | TouchPhase::Cancelled => touch_positions
                                        .get(&touch.id)
                                        .copied()
                                        .unwrap_or(current_position),
                                    TouchPhase::Started | TouchPhase::Moved => current_position,
                                };
                                last_cursor_position = Some(position);

                                let point =
                                    window_physical_position_to_layout_point(window, position);
                                let pointer_id = PointerId::contact(touch.id);

                                match touch.phase {
                                    TouchPhase::Started => {
                                        touch_positions.insert(touch.id, position);
                                        handle_cursor_moved(
                                            point.x,
                                            point.y,
                                            pointer_id,
                                            PointerKind::Touch,
                                            current_mods,
                                            &mut runtime,
                                            &pipeline,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                        handle_mouse_button(
                                            point.x,
                                            point.y,
                                            PointerButton::Primary,
                                            true,
                                            pointer_id,
                                            PointerKind::Touch,
                                            current_mods,
                                            &mut runtime,
                                            &mut pipeline,
                                            &env,
                                            &mut coalesced_text_rebuild_deadline,
                                            &mut pending_coalesced_text_focus_build,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            text_trace_enabled,
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            presented_frames,
                                            &mut last_blink_toggle,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                    }
                                    TouchPhase::Moved => {
                                        touch_positions.insert(touch.id, position);
                                        handle_cursor_moved(
                                            point.x,
                                            point.y,
                                            pointer_id,
                                            PointerKind::Touch,
                                            current_mods,
                                            &mut runtime,
                                            &pipeline,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                    }
                                    TouchPhase::Ended => {
                                        handle_mouse_button(
                                            point.x,
                                            point.y,
                                            PointerButton::Primary,
                                            false,
                                            pointer_id,
                                            PointerKind::Touch,
                                            current_mods,
                                            &mut runtime,
                                            &mut pipeline,
                                            &env,
                                            &mut coalesced_text_rebuild_deadline,
                                            &mut pending_coalesced_text_focus_build,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            text_trace_enabled,
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            presented_frames,
                                            &mut last_blink_toggle,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                        touch_positions.remove(&touch.id);
                                    }
                                    TouchPhase::Cancelled => {
                                        handle_pointer_signal(
                                            PointerEvent::Cancel {
                                                pointer_id,
                                                kind: PointerKind::Touch,
                                                point,
                                                modifiers: current_mods,
                                            },
                                            "touch_cancel",
                                            &mut runtime,
                                            &pipeline,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                        touch_positions.remove(&touch.id);
                                    }
                                }
                            }
                            WindowEvent::ModifiersChanged(modifiers) => {
                                current_mods = 0;
                                if modifiers.state().shift_key() {
                                    current_mods |= 1;
                                }
                                if modifiers.state().alt_key() {
                                    current_mods |= 2;
                                }
                                if modifiers.state().control_key() {
                                    current_mods |= 4;
                                }
                                if modifiers.state().super_key() {
                                    current_mods |= 8;
                                }
                            }
                            WindowEvent::KeyboardInput { event, .. } => {
                                pending_input_at.get_or_insert_with(Instant::now);
                                if event.state.is_pressed() {
                                    use winit::keyboard::{Key, NamedKey};
                                    let history_command = match &event.logical_key {
                                        Key::Named(NamedKey::BrowserBack) => {
                                            Some(fission_core::NavigationCommand::Back)
                                        }
                                        Key::Named(NamedKey::BrowserForward) => {
                                            Some(fission_core::NavigationCommand::Forward)
                                        }
                                        _ => None,
                                    };
                                    if let Some(command) = history_command {
                                        if let Err(error) = runtime.dispatch(
                                            fission_core::NavigationRequested::new(command).into(),
                                            WidgetId::from_u128(0),
                                        ) {
                                            eprintln!(
                                            "fission-shell-winit: history key dispatch failed: {error}"
                                        );
                                        }
                                        invalidations.mark_build();
                                        request_redraw_once(window, &mut frame_trace);
                                        redraw_pending = true;
                                        return;
                                    }
                                    let key_code = winit_key_code(&event);

                                    if let Some(code) = key_code {
                                        #[cfg(target_arch = "wasm32")]
                                        let browser_clipboard_chord = runtime
                                            .editing_convention
                                            .has_primary_shortcut(current_mods)
                                            && matches!(
                                                code,
                                                KeyCode::Char('c' | 'C' | 'x' | 'X' | 'v' | 'V')
                                            );
                                        #[cfg(not(target_arch = "wasm32"))]
                                        let browser_clipboard_chord = false;
                                        if browser_clipboard_chord {
                                            return;
                                        }
                                        handle_key_down::<S>(
                                            code,
                                            current_mods,
                                            event.text.as_deref(),
                                            &mut runtime,
                                            &pipeline,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            text_trace_enabled,
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            presented_frames,
                                            &mut last_blink_toggle,
                                            app.key_handler.as_ref(),
                                            &mut frame_trace,
                                            &mut invalidations,
                                        );
                                    }
                                } else if let Some(code) = winit_key_code(&event) {
                                    handle_key_up(
                                        code,
                                        current_mods,
                                        &mut runtime,
                                        &pipeline,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        &mut invalidations,
                                    );
                                }
                            }
                            #[cfg(target_arch = "wasm32")]
                            WindowEvent::WebInput(web_input) => {
                                use fission_core::env::Clipboard as _;
                                use fission_core::event::EditingCommand;
                                use fission_core::{
                                    TextAffinity, TextEditCommand, TextEditSource,
                                    TextEditingValue, TextPosition, TextSelection,
                                };
                                use winit::event::{
                                    WebClipboardAction, WebInputEvent, WebSelectionDirection,
                                };

                                pending_input_at.get_or_insert_with(Instant::now);
                                let input_event = match &web_input {
                                    WebInputEvent::ContextMenuRequested { position, .. } => {
                                        if browser_defaults.contains(BrowserDefaults::CONTEXT_MENU)
                                        {
                                            return;
                                        }
                                        let point = window_physical_position_to_layout_point(
                                            &window, *position,
                                        );
                                        let duplicate = last_web_secondary_up.is_some_and(
                                            |(last_point, at)| {
                                                at.elapsed() <= Duration::from_millis(500)
                                                    && (last_point.x - point.x).abs() <= 2.0
                                                    && (last_point.y - point.y).abs() <= 2.0
                                            },
                                        );
                                        if duplicate {
                                            None
                                        } else {
                                            Some(InputEvent::ContextMenuRequested {
                                                point,
                                                modifiers: current_mods,
                                            })
                                        }
                                    }
                                    WebInputEvent::Clipboard(event) => {
                                        if browser_defaults.contains(BrowserDefaults::CLIPBOARD) {
                                            return;
                                        }
                                        let command = match event.action {
                                            WebClipboardAction::Copy => EditingCommand::Copy,
                                            WebClipboardAction::Cut => EditingCommand::Cut,
                                            WebClipboardAction::Paste => EditingCommand::Paste(
                                                event.text.clone().unwrap_or_default(),
                                            ),
                                        };
                                        if !matches!(event.action, WebClipboardAction::Paste) {
                                            app.clipboard.set_text("");
                                        }
                                        Some(InputEvent::Editing(command))
                                    }
                                    WebInputEvent::TextInput(event) => {
                                        // Composition is represented by winit's portable IME
                                        // pre-edit events. Reconcile the complete DOM value once
                                        // the browser reports a non-composing input transaction.
                                        let composition_active = runtime
                                            .runtime_state
                                            .interaction
                                            .focused
                                            .and_then(|id| runtime.runtime_state.text_edit.get(id))
                                            .is_some_and(|state| {
                                                state.preedit.is_some()
                                                    || state.platform_composing.is_some()
                                            });
                                        if composition_active
                                            || event.is_composing
                                            || event.input_type == "insertCompositionText"
                                        {
                                            None
                                        } else {
                                            let start = TextPosition::from_utf16(
                                                &event.value,
                                                event.selection_start as usize,
                                            );
                                            let end = TextPosition::from_utf16(
                                                &event.value,
                                                event.selection_end as usize,
                                            );
                                            match (start, end) {
                                                (Ok(start), Ok(end)) => {
                                                    let (base, extent) =
                                                        match event.selection_direction {
                                                            WebSelectionDirection::Backward => {
                                                                (end, start)
                                                            }
                                                            WebSelectionDirection::Forward
                                                            | WebSelectionDirection::None => {
                                                                (start, end)
                                                            }
                                                        };
                                                    let (source, phase) =
                                                        classify_web_text_value(&event.input_type);
                                                    Some(InputEvent::TextEdit(
                                                        TextEditCommand::SetValue {
                                                            value: TextEditingValue {
                                                                text: event.value.clone(),
                                                                selection: TextSelection {
                                                                    base,
                                                                    extent,
                                                                    affinity:
                                                                        TextAffinity::Downstream,
                                                                },
                                                                composing: None,
                                                            },
                                                            source,
                                                            phase,
                                                        },
                                                    ))
                                                }
                                                _ => {
                                                    eprintln!(
                                                    "Fission ignored browser text state with invalid UTF-16 selection offsets"
                                                );
                                                    None
                                                }
                                            }
                                        }
                                    }
                                };

                                if let (Some(input_event), Some(ir), Some(layout)) = (
                                    input_event,
                                    pipeline.prev_ir.as_ref(),
                                    pipeline.last_snapshot.as_ref(),
                                ) {
                                    if let Err(error) =
                                        runtime.handle_input(input_event, ir, layout)
                                    {
                                        eprintln!("Web input handling error: {error:?}");
                                    }
                                    if let WebInputEvent::Clipboard(event) = web_input {
                                        if !matches!(event.action, WebClipboardAction::Paste) {
                                            event.set_text(
                                                app.clipboard.get_text().unwrap_or_default(),
                                            );
                                        }
                                    }
                                    invalidations.mark_build();
                                    let _ = process_pending_effects(
                                        &mut runtime,
                                        &effect_result_tx,
                                        &event_proxy,
                                        &async_registry,
                                        &mut active_services,
                                        &mut service_bindings,
                                        &mut next_service_instance_id,
                                    );
                                    reset_text_input_caret(
                                        &mut runtime,
                                        pipeline.prev_ir.as_ref(),
                                        &mut last_blink_toggle,
                                    );
                                    request_redraw_logged(
                                        &window,
                                        elwt,
                                        &mut last_redraw_at,
                                        min_frame,
                                        &mut redraw_pending,
                                        &mut frame_trace,
                                        "web_input",
                                    );
                                }
                            }
                            WindowEvent::Ime(ime) => {
                                pending_input_at.get_or_insert_with(Instant::now);
                                let commit_input = matches!(&ime, Ime::Commit(_));
                                if let (Some(ir), Some(layout)) =
                                    (&pipeline.prev_ir, &pipeline.last_snapshot)
                                {
                                    let (input_event, source) = match ime {
                                        Ime::Commit(text) => (
                                            Some(InputEvent::Ime(
                                                fission_core::event::ImeEvent::Commit {
                                                    text: text.clone(),
                                                },
                                            )),
                                            Some(format!("ime_commit:{}", text.chars().count())),
                                        ),
                                        Ime::Preedit(text, cursor) => (
                                            Some(InputEvent::Ime(
                                                fission_core::event::ImeEvent::Preedit {
                                                    text: text.clone(),
                                                    cursor,
                                                },
                                            )),
                                            Some(format!("ime_preedit:{}", text.chars().count())),
                                        ),
                                        Ime::State(state) => {
                                            let command =
                                                match ime::text_edit_command_from_ime_state(&state)
                                                {
                                                    Ok(command) => command,
                                                    Err(reason) => {
                                                        eprintln!(
                                                    "Fission ignored invalid platform text state: {reason}"
                                                );
                                                        return;
                                                    }
                                                };
                                            (
                                                Some(InputEvent::TextEdit(command)),
                                                Some(format!(
                                                    "ime_state:{}",
                                                    state.text.chars().count()
                                                )),
                                            )
                                        }
                                        Ime::Disabled => (
                                            Some(InputEvent::Ime(
                                                fission_core::event::ImeEvent::Cancel,
                                            )),
                                            Some("ime_cancel".to_string()),
                                        ),
                                        _ => (None, None),
                                    };

                                    if let Some(e) = input_event {
                                        let target = focused_text_input_id(
                                            &runtime,
                                            pipeline.prev_ir.as_ref(),
                                        );
                                        let publish_app_state = commit_input
                                            && target.is_some_and(|input_id| {
                                                coalesced_text_input_needs_state_build(
                                                    coalesced_text_input_burst,
                                                    input_id,
                                                )
                                            });
                                        let trace_seq = start_text_trace(
                                            text_trace_enabled && target.is_some(),
                                            &mut pending_text_traces,
                                            &mut next_text_trace_seq,
                                            source.unwrap_or_else(|| "ime".to_string()),
                                            target,
                                            presented_frames,
                                        );
                                        let _ = runtime.handle_input(e, ir, layout);
                                        let patched = if commit_input {
                                            target.and_then(|input_id| {
                                                patch_coalesced_text_input_ir(
                                                    &runtime,
                                                    &mut pipeline,
                                                    &env,
                                                    input_id,
                                                )
                                            })
                                        } else {
                                            None
                                        };
                                        let coalesced_text_patched = patched.is_some();
                                        if let Some(patched) = patched {
                                            invalidations.merge(patched);
                                            if commit_input {
                                                if let Some(input_id) = target {
                                                    if publish_app_state {
                                                        invalidations.mark_build();
                                                        coalesced_text_state_build_pending = true;
                                                    }
                                                    coalesced_text_input_burst = Some(input_id);
                                                }
                                            }
                                            coalesced_text_rebuild_deadline =
                                                Some(Instant::now() + Duration::from_millis(100));
                                        } else {
                                            invalidations.mark_build();
                                            coalesced_text_input_burst = None;
                                            coalesced_text_state_build_pending = false;
                                        }
                                        mark_text_trace_handled(
                                            &mut pending_text_traces,
                                            trace_seq,
                                        );
                                        if process_pending_effects(
                                            &mut runtime,
                                            &effect_result_tx,
                                            &event_proxy,
                                            &async_registry,
                                            &mut active_services,
                                            &mut service_bindings,
                                            &mut next_service_instance_id,
                                        ) {
                                            mark_text_trace_effects(
                                                &mut pending_text_traces,
                                                trace_seq,
                                            );
                                            if !coalesced_text_patched {
                                                invalidations.mark_build();
                                            }
                                            request_redraw_logged(
                                                &window,
                                                elwt,
                                                &mut last_redraw_at,
                                                min_frame,
                                                &mut redraw_pending,
                                                &mut frame_trace,
                                                "ime:effects",
                                            );
                                        }
                                        reset_text_input_caret(
                                            &mut runtime,
                                            pipeline.prev_ir.as_ref(),
                                            &mut last_blink_toggle,
                                        );
                                        request_redraw_logged(
                                            &window,
                                            elwt,
                                            &mut last_redraw_at,
                                            min_frame,
                                            &mut redraw_pending,
                                            &mut frame_trace,
                                            "ime",
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            };

            Ok((context_window, Box::new(event_handler), close_requested))
        };

        let (context_window, event_handler, close_requested) =
            build_context(self, platform_window, true)?;

        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "android"),
            not(target_os = "ios")
        ))]
        {
            let Some(window) = context_window.active_window_arc() else {
                anyhow::bail!("native window context has no window");
            };
            let window_id = window.id();
            let mut contexts = window_controls::WindowContextMap::default();
            contexts.insert(
                window_id,
                window_controls::WinitWindowContext {
                    window,
                    handler: event_handler,
                    close_requested,
                },
            );
            if let Ok(mut active_window) = dispatcher_active_window.lock() {
                *active_window = Some(window_id);
            }
            let mut build_context = build_context;
            let root_factory = root_factory;
            let create_window_requests = dispatcher_create_window_requests;
            let shared_active_window = dispatcher_active_window;
            let mut event_handler =
                move |event: Event<TestEvent>, elwt: &EventLoopWindowTarget| match event {
                    Event::WindowEvent { window_id, event } => {
                        let close_requested = matches!(&event, WindowEvent::CloseRequested);
                        contexts
                            .dispatch_window_event(Event::WindowEvent { window_id, event }, elwt);
                        if let Ok(mut active_window) = shared_active_window.lock() {
                            *active_window = contexts.active_id();
                        }
                        if close_requested && contexts.is_close_requested(window_id) {
                            if let Some((_, last_window)) = contexts.remove(window_id) {
                                if let Ok(mut active_window) = shared_active_window.lock() {
                                    *active_window = contexts.active_id();
                                }
                                if last_window {
                                    elwt.exit();
                                }
                            }
                        }
                    }
                    Event::AboutToWait => {
                        if let Ok(mut active_window) = shared_active_window.lock() {
                            *active_window = contexts.active_id();
                        }
                        let control_flow =
                            Arc::new(Mutex::new(EventLoopControlFlowAccumulator::default()));
                        let control_flow_guard =
                            EventLoopControlFlowGuard::install(control_flow.clone());
                        contexts
                            .with_active_mut(|context| (context.handler)(Event::AboutToWait, elwt));
                        contexts.for_each_inactive_mut(|_, context| {
                            (context.handler)(Event::AboutToWait, elwt)
                        });

                        let requests = create_window_requests
                            .lock()
                            .map(|mut requests| std::mem::take(&mut *requests))
                            .unwrap_or_default();
                        for request in requests {
                            let Some(factory) = root_factory.as_ref() else {
                                request
                                    .complete(Err(fission_core::WindowControlError::Unsupported));
                                continue;
                            };
                            let app = factory();
                            let new_window = match build_window(
                                &app.title,
                                app.initial_maximized,
                                app.decorations,
                                background_test_mode,
                                tray_skip_taskbar,
                                elwt,
                                app.web_mount_selector.as_deref(),
                                app.browser_defaults,
                            ) {
                                Ok(window) => window,
                                Err(error) => {
                                    eprintln!("window creation failed: {error}");
                                    request.complete(Err(
                                        fission_core::WindowControlError::Unavailable,
                                    ));
                                    continue;
                                }
                            };
                            let new_window_id = new_window.id();
                            match build_context(app, new_window, false) {
                                Ok((new_context_window, handler, close_requested)) => {
                                    let Some(window) = new_context_window.active_window_arc()
                                    else {
                                        request.complete(Err(
                                            fission_core::WindowControlError::Unavailable,
                                        ));
                                        continue;
                                    };
                                    let mut context = window_controls::WinitWindowContext {
                                        window,
                                        handler,
                                        close_requested,
                                    };
                                    (context.handler)(Event::Resumed, elwt);
                                    contexts.insert(new_window_id, context);
                                    if let Ok(mut active_window) = shared_active_window.lock() {
                                        *active_window = contexts.active_id();
                                    }
                                    request.complete(Ok(()));
                                }
                                Err(error) => {
                                    eprintln!("window context setup failed: {error}");
                                    request.complete(Err(
                                        fission_core::WindowControlError::Unavailable,
                                    ));
                                }
                            }
                        }

                        let mut closing_windows = Vec::new();
                        contexts.for_each_mut(|window_id, context| {
                            if context
                                .close_requested
                                .load(std::sync::atomic::Ordering::Relaxed)
                            {
                                closing_windows.push(window_id);
                            }
                        });
                        for window_id in closing_windows {
                            if let Some((_, last_window)) = contexts.remove(window_id) {
                                if let Ok(mut active_window) = shared_active_window.lock() {
                                    *active_window = contexts.active_id();
                                }
                                if last_window {
                                    elwt.exit();
                                }
                            }
                        }
                        if contexts.is_empty() {
                            elwt.exit();
                        }
                        drop(control_flow_guard);
                        apply_accumulated_control_flow(elwt, &control_flow);
                    }
                    Event::Resumed => {
                        let control_flow =
                            Arc::new(Mutex::new(EventLoopControlFlowAccumulator::default()));
                        let control_flow_guard =
                            EventLoopControlFlowGuard::install(control_flow.clone());
                        contexts.for_each_mut(|_, context| (context.handler)(Event::Resumed, elwt));
                        drop(control_flow_guard);
                        apply_accumulated_control_flow(elwt, &control_flow);
                    }
                    Event::Suspended => {
                        let control_flow =
                            Arc::new(Mutex::new(EventLoopControlFlowAccumulator::default()));
                        let control_flow_guard =
                            EventLoopControlFlowGuard::install(control_flow.clone());
                        contexts
                            .for_each_mut(|_, context| (context.handler)(Event::Suspended, elwt));
                        drop(control_flow_guard);
                        apply_accumulated_control_flow(elwt, &control_flow);
                    }
                    Event::LoopExiting => contexts
                        .for_each_mut(|_, context| (context.handler)(Event::LoopExiting, elwt)),
                    Event::UserEvent(TestEvent::Wake) => {
                        let control_flow =
                            Arc::new(Mutex::new(EventLoopControlFlowAccumulator::default()));
                        let control_flow_guard =
                            EventLoopControlFlowGuard::install(control_flow.clone());
                        contexts.for_each_mut(|_, context| {
                            (context.handler)(Event::UserEvent(TestEvent::Wake), elwt)
                        });
                        drop(control_flow_guard);
                        apply_accumulated_control_flow(elwt, &control_flow);
                    }
                    event @ Event::NewEvents(_) | event @ Event::UserEvent(_) => {
                        contexts.dispatch_active_event(event, elwt);
                    }
                    event => {
                        contexts.dispatch_active_event(event, elwt);
                    }
                };
            #[allow(deprecated)]
            event_loop
                .run(event_handler)
                .map_err(|error| anyhow::anyhow!("Event loop error: {}", error))
        }
        #[cfg(target_arch = "wasm32")]
        {
            #[allow(deprecated)]
            event_loop.spawn(event_handler);
            Ok(())
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            #[allow(deprecated)]
            event_loop
                .run(event_handler)
                .map_err(|e| anyhow::anyhow!("Event loop error: {}", e))
        }
    }
}

fn build_font_context() -> FontContext {
    let use_system_fonts = std::env::var("FISSION_USE_SYSTEM_FONTS")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    let options = CollectionOptions {
        shared: false,
        system_fonts: use_system_fonts,
    };
    FontContext {
        collection: Collection::new(options),
        source_cache: SourceCache::default(),
    }
}

fn register_packaged_fonts(
    font_cx: &Arc<Mutex<FontContext>>,
    fonts: &'static [fission_theme::PackagedFont],
) {
    let mut font_cx = font_cx.lock().unwrap();
    for font in fonts {
        let axes = font
            .axes
            .iter()
            .map(|axis| (Tag::new(&axis.tag), axis.value))
            .collect::<Vec<_>>();
        let style = match font.style {
            fission_theme::PackagedFontStyle::Normal => FontiqueStyle::Normal,
            fission_theme::PackagedFontStyle::Italic => FontiqueStyle::Italic,
            fission_theme::PackagedFontStyle::Oblique => FontiqueStyle::Oblique(None),
        };
        let info_override = FontInfoOverride {
            family_name: Some(font.family),
            style: Some(style),
            weight: Some(FontWeight::new(f32::from(font.weight))),
            axes: (!axes.is_empty()).then_some(axes.as_slice()),
            ..Default::default()
        };
        font_cx
            .collection
            .register_fonts(Blob::new(Arc::new(font.data)), Some(info_override));
    }
}

// Helpers...
fn map_mouse_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Other(id) => Some(PointerButton::Other(id as u8)),
        _ => None,
    }
}

mod capture;
#[cfg(test)]
use capture::{clamp_copy_extent_to_texture, downscale_rgba_box};
use capture::{covered_window_screenshot, gpu_screenshot, layout_size_to_image_dimensions};

mod viewport;
#[cfg(target_os = "ios")]
use viewport::ios_effective_scale_factor;
#[cfg(test)]
use viewport::logical_viewport_to_render_target_size;
#[cfg(any(test, not(any(target_os = "android", target_os = "ios"))))]
use viewport::native_window_size_for_logical_viewport;
#[cfg(target_arch = "wasm32")]
use viewport::web_browser_viewport_state;
#[cfg(any(test, target_arch = "wasm32"))]
use viewport::web_effective_render_scale;
use viewport::{
    logical_viewport_to_physical_size, normalize_scale_factor, physical_size_to_layout_size,
    recreate_target_texture, sync_tracked_target_texture_size_to_surface,
};

#[cfg(test)]
mod tests;
