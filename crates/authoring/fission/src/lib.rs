//! # Fission
//!
//! A cross-platform, GPU-accelerated UI framework for Rust.
//!
//! This crate re-exports all Fission sub-crates so applications only need
//! a single dependency:
//!
//! ```toml
//! [dependencies]
//! fission = { version = "0.16.0", default-features = false, features = ["desktop"] }
//! ```
//!
//! Then use via:
//! ```rust,ignore
//! use fission::prelude::*;           // Common widget + action types
//! use fission::core::*;              // Low-level runtime/action APIs
//! use fission::widgets::*;           // Authoring widgets (Modal, Popover, etc.)
//! use fission::theme::*;             // Theming
//! use fission::icons::material::*;   // Material icons
//! use fission::shell::DesktopApp;    // Desktop shell
//! use fission::text_engine::*;       // Rope-backed text buffer
//! ```

#![cfg_attr(
    feature = "interactive-canvas",
    doc = r#"
Graphical application features expose the interactive canvas widgets:

```rust
use fission::{InfiniteCanvas, InteractiveViewer};
```
"#
)]
#![cfg_attr(
    not(feature = "store"),
    doc = r#"
Store APIs are intentionally absent from unsupported targets such as a static
site-only build:

```compile_fail
use fission::store::StoreKey;
```
"#
)]
#![cfg_attr(
    not(feature = "interactive-canvas"),
    doc = r#"
Interactive canvas widgets are intentionally absent without a graphical
application feature:

```compile_fail
use fission::{InfiniteCanvas, InteractiveViewer};
```
"#
)]

extern crate self as fission;
// ── Sub-crate re-exports ─────────────────────────────────────────────────

/// Core runtime, widgets, actions, reducers, effects.
pub mod core {
    pub use fission_core::public::*;
}

/// Layout engine — constraint-based layout with Box, Flex, Grid, Scroll, etc.
pub mod layout {
    pub use fission_layout::*;
}

/// Theming — design tokens, component themes, dark/light mode.
pub mod theme {
    pub use fission_theme::*;
}

/// Internationalisation — locale registry, string lookups.
pub mod i18n {
    pub use fission_i18n::*;
}

/// Text editing engine — rope-backed buffers, line indexes, and edit history.
pub mod text_engine {
    pub use fission_text_engine::*;
}

/// Asset provenance and licence metadata used by build and release tooling.
#[cfg(feature = "assets")]
pub mod assets {
    pub use fission_assets::*;
}

/// Deterministic clocks and runtime primitives shared by 2D and 3D games.
#[cfg(feature = "game")]
pub mod game {
    pub use fission_game::*;
}

/// Shared retained-scene identities, asset handles, diagnostics, and math.
#[cfg(feature = "scene")]
pub mod scene {
    pub use fission_scene::*;
}

/// Retained, renderer-neutral 2D scenes and their Fission widget adapter.
#[cfg(feature = "scene2d")]
pub mod scene2d {
    pub use fission_scene::*;
    pub use fission_scene2d::*;
}

/// Retained, renderer-neutral 3D scenes and their Fission widget adapter.
#[cfg(feature = "scene3d")]
pub mod scene3d {
    pub use fission_scene::*;
    pub use fission_scene3d::*;
}

/// Backend-neutral 2D and 3D physics contracts.
#[cfg(feature = "physics")]
pub mod physics {
    pub use fission_physics::*;
}

/// Optional Rapier 2D provider.
#[cfg(feature = "physics-rapier2d")]
pub mod physics_rapier2d {
    pub use fission_physics_rapier2d::*;
}

/// Optional Rapier 3D provider.
#[cfg(feature = "physics-rapier3d")]
pub mod physics_rapier3d {
    pub use fission_physics_rapier3d::*;
}

#[cfg(feature = "game")]
pub use fission_game::{FixedStepClock, StepBatch, StepDuration, Tick};

/// Authoring widgets — Modal, Popover, Tooltip, Menu, Combobox, SplitView, etc.
pub mod widgets {
    pub use fission_core::motion::*;
    pub use fission_widgets::*;
}

/// Chart widgets and data-visualization primitives.
#[cfg(feature = "charts")]
pub mod charts {
    pub use fission_charts::*;
}

/// 3D scene and embed primitives.
#[cfg(feature = "three-d")]
pub mod three_d {
    pub use fission_3d::*;
}

/// Derive and attribute macros — `#[fission_action]`, `#[fission_reducer]`, and friends.
pub mod macros {
    pub use fission_core::{
        reduce, reduce_with, video_asset, video_file, video_network, widgets, with_reducer,
    };
    pub use fission_macros::*;
}

/// Declarative component composition, typed controls, scopes, and events.
pub mod compose {
    pub use fission_compose::*;
}

/// Advanced widget authoring for cases where built-in widgets do not emit the
/// IR structure an application needs. Most applications should use ordinary
/// widgets or Compose components instead.
pub mod authoring {
    pub use fission_core::authoring::*;
}

/// Material Design icons.
pub mod icons {
    pub use fission_icons::*;
}

/// Platform shells for desktop, Web, mobile, Terminal, Static site, and SSR hosts.
pub mod shell {
    #[cfg(all(
        any(feature = "desktop", feature = "platform-shells"),
        not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))
    ))]
    pub use fission_shell_desktop::*;
    #[cfg(all(
        any(
            feature = "android",
            feature = "ios",
            feature = "mobile",
            feature = "platform-shells"
        ),
        any(target_os = "android", target_os = "ios")
    ))]
    pub use fission_shell_mobile::*;
    #[cfg(feature = "server")]
    pub use fission_shell_server::*;
    #[cfg(feature = "site")]
    pub use fission_shell_site::*;
    #[cfg(feature = "terminal-shell")]
    pub use fission_shell_terminal::*;
    #[cfg(all(
        any(feature = "web", feature = "platform-shells"),
        target_arch = "wasm32"
    ))]
    pub use fission_shell_web::*;
}

/// Static site shell APIs.
#[cfg(feature = "site")]
pub mod site {
    pub use fission_shell_site::*;
}

/// Server-side web shell APIs.
#[cfg(feature = "server")]
pub mod server {
    pub use fission_shell_server::*;
}

/// Terminal shell APIs.
#[cfg(feature = "terminal-shell")]
pub mod terminal {
    pub use fission_shell_terminal::*;
}

/// Rendering primitives — DisplayList, DisplayOp, TextStyle, Color.
pub mod render {
    pub use fission_render::*;
}

/// Diagnostics system — structured logging, performance tracing.
pub mod diagnostics {
    pub use fission_diagnostics::*;
}

/// Persistent key/value storage contracts.
#[cfg(feature = "store")]
pub mod store {
    pub use fission_store::*;
}

/// SQLite-compatible query and transaction contracts.
#[cfg(feature = "store-sql")]
pub mod sql {
    pub use fission_store::{
        FromSqlValue, SqlColumn, SqlError, SqlErrorKind, SqlExecuteResult, SqlMigration,
        SqlMigrationResult, SqlMigrations, SqlParameters, SqlQuery, SqlRow, SqlRows, SqlStatement,
        SqlStepResult, SqlTransaction, SqlTransactionResult, SqlTransactionStep, SqlValue,
    };
}

#[cfg(any(feature = "store-sqlite-native", feature = "store-sqlite-web"))]
pub mod sqlite {
    pub use fission_store_sqlite::*;
}

pub use fission_compose::{
    fission_component, fission_effect, read, state_scope, ComposeBind, Control, ControlSource,
    DefaultScope, Event, ManySource, Press, Scope, Source, TextChanged, Toggle, UiKey,
};
pub use fission_core::Bytes;
pub use fission_core::{KeyAction, KeyBinding};
/// Serialization traits and derives used by Fission action macros.
pub use serde;

/// Test driver — LiveTestClient, TestCommand, TestResponse.
#[cfg(feature = "test-driver")]
pub mod test_driver {
    pub use fission_test_driver::*;
}

/// Declarative motion specifications, transitions, curves, and animated values.
///
/// These types describe framework-owned motion without embedding imperative
/// animation loops in application widgets. Most application code can import
/// them directly from [`prelude`].
pub mod motion {
    pub use fission_core::motion::*;
}

// ── Flat re-exports for convenience ──────────────────────────────────────

// Core widget types (Button, Text, Container, Row, Column, etc.)
pub use fission_core::ui::{
    provider, ActionScope, Align, AnchoredPositioned, BadgeTone, Builder, Button, ButtonContent,
    ButtonContentAlign, ButtonHierarchy, ButtonIconContent, ButtonMotion, ButtonStyleOverride,
    ButtonVariant, CardPattern, Checkbox, Column, ComponentSize, ComponentState, Composite,
    Container, CustomWidget, FocusScope, FollowPath, FontFeature, FontVariation, GestureDetector,
    Grid, GridItem, HttpHeader, Icon, IgnorePointer, Image, ImageAlignment, ImageCachePolicy,
    ImageErrorBehavior, ImageLoadingBehavior, ImageRequest, ImageSource, IosAudioSessionCategory,
    IosAudioSessionCategoryOption, IosAudioSessionMode, IosVideoAudioOptions, LayoutBuilder,
    LazyColumn, Overlay, Positioned, Pressable, PressableRole, PressableStyle, Provider, Radio,
    Responsive, ResponsiveCase, ResponsiveQuery, RichText, RichTextRun, Row, SafeArea, Scroll,
    SelectionPlatformStyle, SelectionRegion, SelectionRegionControls, SemanticsRegion, Slider,
    Spacer, Switch, Text, TextBaseline, TextContent, TextDecoration, TextDecorationLines,
    TextDecorationStyle, TextFontStyle, TextHyphenation, TextInput, TextInputEditor,
    TextLeadingDistribution, TextLineBreakPolicy, TextRunStyle, TextScaler, TextShadow,
    TextTypography, VectorPath, Video, VideoAudioActivation, VideoAudioOptions, VideoAudioPolicy,
    VideoSource, Widget, WidgetIdExt, WindowDragRegion, ZStack,
};

// Core action/state types
pub use fission_core::{
    Action, ActionEnvelope, ActionId, ActionInput, ActionScopeId, AuthenticateBiometricCapability,
    BiometricAuthenticateRequest, BiometricAuthenticateResult, BiometricAvailability,
    BiometricEffects, BiometricError, BiometricKind, BiometricStrength, BoxFissionDataStream,
    BuildCtxHandle, CancelAllNotificationsCapability, CancelBiometricAuthenticationCapability,
    CancelNotificationCapability, CancelNotificationRequest, CompleteTextInputFormatter,
    ComputedView, DataStreamId, DataStreamRegistry, DeepLink, DeepLinkConfig, DeepLinkReceived,
    DeepLinkSource, EmulateNfcTagCapability, FissionDataStream, FissionDataStreamError,
    FissionDataStreamErrorKind, FissionViewField, FlexDirection, FocusPolicy,
    GetBiometricAvailabilityCapability, GetNfcAvailabilityCapability,
    GetNotificationSettingsCapability, GlobalState, Handler, Hyperlink, InputFormatter,
    KeyPressInput, LinkTarget, MaxLengthEnforcement, NavigationCommand, NavigationRequested,
    NfcAvailability, NfcEffects, NfcEmulationRequest, NfcError, NfcRecord, NfcRecordTypeNameFormat,
    NfcScanRequest, NfcSessionReceipt, NfcTag, NfcTagDiscovered, NfcTechnology, NfcWriteRequest,
    NotificationActionButton, NotificationError, NotificationId, NotificationPermission,
    NotificationPermissionRequest, NotificationReceipt, NotificationRequest, NotificationResponse,
    NotificationResponseReceived, NotificationSchedule, NotificationSettings, NotificationSound,
    Op, PopoverAction, PopoverTarget, PopupKind, PortalLayer, PushPlatform, PushRegistration,
    PushRegistrationRequest, ReducerContext, RegisterPushNotificationsCapability,
    RequestNotificationPermissionCapability, Role, RouteBuildOutcome, RouteDecision, RouteRedirect,
    RouteRedirectHistory, ScanNfcTagCapability, ScheduleNotificationCapability, ScrollAlignment,
    ScrollAxis, ScrollBehavior, ScrollIntoViewRequest, SelectionRegionCommand,
    SelectionRegionController, SelectionRegionError, Selector, SemanticOrientation, Semantics,
    SetBadgeCountCapability, SetBadgeCountRequest, SharedTextInputFormatter,
    ShowNotificationCapability, TextAffinity, TextCapitalization, TextControlError,
    TextEditBoundary, TextEditCommand, TextEditDirection, TextEditPhase, TextEditResult,
    TextEditSource, TextEditingCommand, TextEditingController, TextEditingFeatureError,
    TextEditingValue, TextEntryInput, TextEntryPhase, TextFieldValidationState,
    TextFoldDisplayOffset, TextFoldProjection, TextFoldRange, TextFormController,
    TextFormValidation, TextInputAction, TextInputScrollSnapshot, TextInputScrollStateMap,
    TextInputType, TextPosition, TextRange, TextRegionPosition, TextRegionSelection,
    TextScrollCommand, TextScrollController, TextSelection, TextSelectionSet,
    TextSelectionSetEditResult, TextValuePhase, TextWrapMode,
    UnregisterPushNotificationsCapability, UpdateTextInput, ValueView, ViewHandle, WidgetId,
    WindowCloseRequestDecision, WindowCloseRequestSource, WindowCloseRequested, WindowCommand,
    WindowControlCapability, WindowControlError, WriteNfcTagCapability, AUTHENTICATE_BIOMETRIC,
    CANCEL_ALL_NOTIFICATIONS, CANCEL_BIOMETRIC_AUTHENTICATION, CANCEL_NFC_SESSION,
    CANCEL_NOTIFICATION, EMULATE_NFC_TAG, GET_BIOMETRIC_AVAILABILITY, GET_NFC_AVAILABILITY,
    GET_NOTIFICATION_SETTINGS, REGISTER_PUSH_NOTIFICATIONS, REQUEST_NOTIFICATION_PERMISSION,
    SCAN_NFC_TAG, SCHEDULE_NOTIFICATION, SET_BADGE_COUNT, SHOW_NOTIFICATION,
    UNREGISTER_PUSH_NOTIFICATIONS, WINDOW_CONTROL, WRITE_NFC_TAG,
};
pub use fission_core::{
    AdjustVolumeLevelCapability, GetVolumeLevelCapability, SetVolumeLevelCapability,
    VolumeAdjustDirection, VolumeAdjustRequest, VolumeEffects, VolumeError, VolumeLevel,
    VolumeSetRequest, VolumeStream, ADJUST_VOLUME_LEVEL, GET_VOLUME_LEVEL, SET_VOLUME_LEVEL,
};
pub use fission_core::{
    AudioSampleFormat, CancelMicrophoneCaptureCapability, CaptureMicrophoneAudioCapability,
    GetMicrophoneAvailabilityCapability, MicrophoneAvailability, MicrophoneCapture,
    MicrophoneCaptureRequest, MicrophoneDevice, MicrophoneEffects, MicrophoneError,
    MicrophonePermission, MicrophonePermissionRequest, RequestMicrophonePermissionCapability,
    CANCEL_MICROPHONE_CAPTURE, CAPTURE_MICROPHONE_AUDIO, GET_MICROPHONE_AVAILABILITY,
    REQUEST_MICROPHONE_PERMISSION,
};
pub use fission_core::{
    AuthenticatePasskeyCapability, CancelPasskeyOperationCapability,
    GetPasskeyAvailabilityCapability, PasskeyAlgorithm, PasskeyAttestationConveyance,
    PasskeyAuthenticationRequest, PasskeyAuthenticationResult, PasskeyAuthenticatorAttachment,
    PasskeyAuthenticatorSelection, PasskeyAvailability, PasskeyCredentialDescriptor,
    PasskeyEffects, PasskeyError, PasskeyMediation, PasskeyRegistrationRequest,
    PasskeyRegistrationResult, PasskeyRelyingParty, PasskeyResidentKeyRequirement,
    PasskeyTransport, PasskeyUser, PasskeyUserVerification, RegisterPasskeyCapability,
    AUTHENTICATE_PASSKEY, CANCEL_PASSKEY_OPERATION, GET_PASSKEY_AVAILABILITY, REGISTER_PASSKEY,
};
pub use fission_core::{
    BarcodeFormat, BarcodeImageDecodeRequest, BarcodePoint, BarcodeScanRequest, BarcodeScanResult,
    BarcodeScanResults, BarcodeScannerEffects, BarcodeScannerError, CancelBarcodeScanCapability,
    DecodeBarcodeImageCapability, ScanBarcodeCapability, CANCEL_BARCODE_SCAN, DECODE_BARCODE_IMAGE,
    SCAN_BARCODE,
};
pub use fission_core::{
    BluetoothAdvertiseReceipt, BluetoothAdvertiseRequest, BluetoothAvailability,
    BluetoothConnectRequest, BluetoothConnection, BluetoothDevice, BluetoothDisconnectRequest,
    BluetoothEffects, BluetoothError, BluetoothMode, BluetoothPermission,
    BluetoothPermissionRequest, BluetoothReadRequest, BluetoothReadResult, BluetoothScanRequest,
    BluetoothScanResult, BluetoothStopAdvertiseRequest, BluetoothWriteRequest,
    ConnectBluetoothDeviceCapability, DisconnectBluetoothDeviceCapability,
    GetBluetoothAvailabilityCapability, ReadBluetoothCharacteristicCapability,
    RequestBluetoothPermissionCapability, ScanBluetoothDevicesCapability,
    StartBluetoothAdvertisingCapability, StopBluetoothAdvertisingCapability,
    WriteBluetoothCharacteristicCapability, CONNECT_BLUETOOTH_DEVICE, DISCONNECT_BLUETOOTH_DEVICE,
    GET_BLUETOOTH_AVAILABILITY, READ_BLUETOOTH_CHARACTERISTIC, REQUEST_BLUETOOTH_PERMISSION,
    SCAN_BLUETOOTH_DEVICES, START_BLUETOOTH_ADVERTISING, STOP_BLUETOOTH_ADVERTISING,
    WRITE_BLUETOOTH_CHARACTERISTIC,
};
pub use fission_core::{
    CameraAvailability, CameraCapture, CameraCaptureRequest, CameraDevice, CameraEffects,
    CameraError, CameraFacing, CameraFlashMode, CameraFlashlightRequest, CameraImageFormat,
    CameraPermission, CameraPermissionRequest, CameraResolution, CancelCameraCaptureCapability,
    CapturePhotoCapability, GetCameraAvailabilityCapability, RequestCameraPermissionCapability,
    SetCameraFlashlightCapability, CANCEL_CAMERA_CAPTURE, CAPTURE_PHOTO, GET_CAMERA_AVAILABILITY,
    REQUEST_CAMERA_PERMISSION, SET_CAMERA_FLASHLIGHT,
};
pub use fission_core::{
    ClearClipboardCapability, ClipboardContent, ClipboardEffects, ClipboardError, ClipboardItem,
    ClipboardText, ClipboardWriteTextRequest, ReadClipboardContentCapability,
    ReadClipboardTextCapability, WriteClipboardContentCapability, WriteClipboardTextCapability,
    CLEAR_CLIPBOARD, READ_CLIPBOARD_CONTENT, READ_CLIPBOARD_TEXT, WRITE_CLIPBOARD_CONTENT,
    WRITE_CLIPBOARD_TEXT,
};
pub use fission_core::{
    ConnectWifiNetworkCapability, DisconnectWifiNetworkCapability, GetWifiAvailabilityCapability,
    RequestWifiPermissionCapability, ScanWifiNetworksCapability, WifiAvailability,
    WifiConnectRequest, WifiConnection, WifiDisconnectRequest, WifiEffects, WifiError, WifiNetwork,
    WifiPermission, WifiPermissionRequest, WifiScanRequest, WifiScanResult, WifiSecurity,
    CONNECT_WIFI_NETWORK, DISCONNECT_WIFI_NETWORK, GET_WIFI_AVAILABILITY, REQUEST_WIFI_PERMISSION,
    SCAN_WIFI_NETWORKS,
};
pub use fission_core::{
    ForgetPersistentFileCapability, ForgetPersistentFileRequest, OpenPersistentFileCapability,
    OpenPersistentFileRequest, OpenPersistentFileResult, OpenUrlCapability, OpenUrlRequest,
    PersistentFileOperationError, PersistentFileReference, PersistentFileReferenceError,
    PersistentFileReferenceState, PickOpenFilesCapability, PickOpenFilesError,
    PickOpenFilesRequest, PickOpenFilesResult, PickOpenFilesWithReferencesCapability,
    PickOpenFilesWithReferencesResult, PickedFile, PickedFileWithReference, FORGET_PERSISTENT_FILE,
    OPEN_PERSISTENT_FILE, OPEN_URL, PICK_OPEN_FILES, PICK_OPEN_FILES_WITH_REFERENCES,
};
pub use fission_core::{
    GeolocationEffects, GeolocationError, GeolocationPermission, GeolocationPermissionRequest,
    GeolocationPosition, GeolocationPositionRequest, GetCurrentPositionCapability,
    GetGeolocationPermissionCapability, RequestGeolocationPermissionCapability,
    GET_CURRENT_POSITION, GET_GEOLOCATION_PERMISSION, REQUEST_GEOLOCATION_PERMISSION,
};
pub use fission_core::{
    HapticEffects, HapticError, HapticImpactCapability, HapticImpactRequest, HapticImpactStyle,
    HapticNotificationCapability, HapticNotificationKind, HapticNotificationRequest,
    HapticPatternCapability, HapticPatternRequest, HapticPatternStep, HapticSelectionCapability,
    HAPTIC_IMPACT, HAPTIC_NOTIFICATION, HAPTIC_PATTERN, HAPTIC_SELECTION,
};

// Build-scope access for authoring code. The facade intentionally exposes the
// scoped authoring functions, not the framework-only build entry point used by
// shells and test harnesses.
/// Build-scope access used while converting components into widget trees.
///
/// Handles returned here borrow the current build and must not be stored in
/// application state, services, async tasks, or statics. Use them to read state,
/// register reducers, or access a provider only during component conversion.
pub mod build {
    pub use fission_core::build::{current, provide, read, try_read, BuildCtxHandle, ViewHandle};
}

// Core event types
pub use fission_core::event::{
    InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent, PointerId, PointerKind,
    PointerPhase, ScrollDeltaMode,
};
pub use fission_core::{reduce, reduce_with, widgets, with_reducer};
pub use fission_core::{
    CanvasConnectionTarget, CanvasInteraction, CanvasInteractionKind, CanvasInteractionPhase,
    CanvasNodeBoundsChange, RangeSliderChangeSource, RangeSliderChanged, RangeSliderThumb,
    ViewportInputKind, ViewportInteraction, ViewportInteractionPhase,
};

// Core env types
pub use fission_core::env::{Env, LayoutDirection, MotionPreference, WidgetMotion};

// IR op types (Color, LayoutOp, PaintOp, etc.)
pub use fission_ir::op;
pub use fission_ir::op::{
    BoxAlignment, BoxGridPlacement, BoxPosition, BoxStyle, GridBreakpoint, GridPlacement,
    GridTemplate, GridTrack, Length, Overflow,
};

// Layout types
pub use fission_layout::{
    LayoutInspection, LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutUnit,
};

// Authoring widgets (HStack, VStack, etc.)
#[cfg(feature = "interactive-canvas")]
pub use fission_widgets::{
    CanvasConnectionPreview, CanvasEdgeEndpoint, CanvasEdgeId, CanvasEdgeLabel, CanvasEdgeMarker,
    CanvasEdgeRoute, CanvasGrid, CanvasGridPattern, CanvasNodeAnchor, CanvasNodeId,
    CanvasOverlayHitTest, CanvasOverlayLayer, CanvasPortId, CanvasPortRef, CanvasSelectionPolicy,
    CanvasSnap, InfiniteCanvas, InfiniteCanvasActions, InfiniteCanvasEdge, InfiniteCanvasNode,
    InfiniteCanvasPort, InteractiveViewer, ViewportBoundary, ViewportClip, ViewportMargin,
    ViewportPanAxis, ViewportTransform, ViewportZoomPolicy,
};
pub use fission_widgets::{HStack, VStack};

// Platform shells
#[cfg(all(feature = "application-menu", target_os = "macos"))]
pub use fission_shell_desktop::ApplicationMenuConfig;
#[cfg(all(
    any(feature = "desktop", feature = "platform-shells"),
    not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))
))]
pub use fission_shell_desktop::{
    AppCommandCall, AppCommandContext, AppCommandError, AppCommandHandle, AppCommandRequestId,
    AppCommandResponder, BarcodeScannerHost, BiometricHost, BluetoothHost, CameraHost,
    ClipboardHost, DesktopApp, GeolocationHost, HapticHost, MemoryBarcodeScannerHost,
    MemoryBiometricHost, MemoryBluetoothHost, MemoryCameraHost, MemoryClipboardHost,
    MemoryGeolocationHost, MemoryHapticHost, MemoryMicrophoneHost, MemoryNfcHost,
    MemoryNotificationHost, MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost, MicrophoneHost,
    NfcHost, NotificationHost, PasskeyHost, UnsupportedBarcodeScannerHost,
    UnsupportedBiometricHost, UnsupportedBluetoothHost, UnsupportedCameraHost,
    UnsupportedGeolocationHost, UnsupportedHapticHost, UnsupportedMicrophoneHost,
    UnsupportedNfcHost, UnsupportedNotificationHost, UnsupportedPasskeyHost, UnsupportedVolumeHost,
    UnsupportedWifiHost, VolumeHost, WifiHost,
};
#[cfg(all(
    feature = "desktop-tray",
    not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))
))]
pub use fission_shell_desktop::{
    TrayActivateBehavior, TrayAppSwitcherPolicy, TrayConfig, TrayHostAction, TrayIconSource,
    TrayMenu, TrayMenuAction, TrayMenuBuilder, TrayMenuEntry, TrayMenuItem, WindowCloseBehavior,
    WindowMinimizeBehavior,
};
#[cfg(all(
    any(
        feature = "android",
        feature = "ios",
        feature = "mobile",
        feature = "platform-shells"
    ),
    any(target_os = "android", target_os = "ios")
))]
pub use fission_shell_mobile::{
    BarcodeScannerHost, BiometricHost, BluetoothHost, CameraHost, ClipboardHost, GeolocationHost,
    HapticHost, MemoryBarcodeScannerHost, MemoryBiometricHost, MemoryBluetoothHost,
    MemoryCameraHost, MemoryClipboardHost, MemoryGeolocationHost, MemoryHapticHost,
    MemoryMicrophoneHost, MemoryNfcHost, MemoryNotificationHost, MemoryPasskeyHost,
    MemoryVolumeHost, MemoryWifiHost, MicrophoneHost, MobileApp, NfcHost, NotificationHost,
    PasskeyHost, UnsupportedBarcodeScannerHost, UnsupportedBiometricHost, UnsupportedBluetoothHost,
    UnsupportedCameraHost, UnsupportedGeolocationHost, UnsupportedHapticHost,
    UnsupportedMicrophoneHost, UnsupportedNfcHost, UnsupportedNotificationHost,
    UnsupportedPasskeyHost, UnsupportedVolumeHost, UnsupportedWifiHost, VolumeHost, WifiHost,
};
#[cfg(feature = "terminal-shell")]
pub use fission_shell_terminal::{
    write_frame_png, ScreenshotOptions, TerminalApp, TerminalCell, TerminalColor, TerminalFrame,
    TerminalLiveTest, TerminalRenderer, TerminalRunOptions, TerminalStyle, TerminalSupportError,
    TerminalTextMeasurer,
};
#[cfg(all(
    any(feature = "web", feature = "platform-shells"),
    target_arch = "wasm32"
))]
pub use fission_shell_web::{
    BarcodeScannerHost, BiometricHost, BluetoothHost, BrowserDefaults, CameraHost, ClipboardHost,
    GeolocationHost, HapticHost, MemoryBarcodeScannerHost, MemoryBiometricHost,
    MemoryBluetoothHost, MemoryCameraHost, MemoryClipboardHost, MemoryGeolocationHost,
    MemoryHapticHost, MemoryMicrophoneHost, MemoryNfcHost, MemoryNotificationHost,
    MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost, MicrophoneHost, NfcHost, NotificationHost,
    PasskeyHost, UnsupportedBarcodeScannerHost, UnsupportedBiometricHost, UnsupportedBluetoothHost,
    UnsupportedCameraHost, UnsupportedGeolocationHost, UnsupportedHapticHost,
    UnsupportedMicrophoneHost, UnsupportedNfcHost, UnsupportedNotificationHost,
    UnsupportedPasskeyHost, UnsupportedVolumeHost, UnsupportedWifiHost, VolumeHost, WebApp,
    WebNavigationConfig, WebRouteStrategy, WifiHost,
};

// Macros
pub use fission_core::{video_asset, video_file, video_network};
pub use fission_macros::{
    fission_action, fission_reducer, with_local_state, Action as ActionDerive, FissionGlobalState,
    FissionStateView,
};

// ── Prelude ──────────────────────────────────────────────────────────────

/// Complete application-authoring prelude.
///
/// `use fission::prelude::*` exposes every built-in type that Fission presents
/// through its public facade, together with all authoring widgets. Target- and
/// capability-specific APIs remain controlled by their Cargo features, so for
/// example `DesktopApp` appears only in a desktop build and Store types appear
/// only when storage is enabled.
///
/// The glob from the facade is intentional: the crate root is the authority for
/// conflict-resolved public names, and the prelude must not drift into a second
/// manually maintained list. Namespaces such as [`crate::render`] and
/// [`crate::text_engine`] remain available when two subsystems use an equally
/// appropriate short type name.
pub mod prelude {
    // Keep the facade root as the authority for public names. Explicit imports
    // below provide whole widget/theme families that the root intentionally
    // exposes primarily through namespaces.
    pub use crate::authoring::{
        custom_widget, custom_widget_with_render_object, lower_widget, lower_widget_to_ir,
        lower_widget_to_ir_in, lower_widget_to_ir_with_root, lower_widget_with_root, IrBuilder,
        Lower, LowerWidget, LoweringContext,
    };
    pub use crate::*;
    pub use fission_core::public::*;
    pub use fission_diagnostics::{
        begin_frame, emit, end_frame, init, init_from_env, DiagCategory, DiagEvent, DiagEventKind,
        DiagLevel, DiagSink, DiagnosticsConfig, FrameStats, SnapshotBlob, SnapshotKind,
        SnapshotProvider,
    };
    pub use fission_i18n::*;
    pub use fission_layout::*;
    pub use fission_render::{
        embed_surface_id, surface_placeholder_color, DisplayList, DisplayOp, LayerClip, LayerStyle,
        RenderLayer, RenderNode, RenderScene, Renderer,
    };
    pub use fission_render::{
        BoxShadow as RenderBoxShadow, Color as RenderColor, Fill as RenderFill,
        ImageFit as RenderImageFit, LineCap as RenderLineCap, LineJoin as RenderLineJoin,
        Stroke as RenderStroke, TextRun as RenderTextRun, TextStyle as RenderTextStyle,
    };
    pub use fission_text_engine::*;

    #[cfg(feature = "three-d")]
    pub use fission_3d::*;
    #[cfg(feature = "charts")]
    pub use fission_charts::*;

    // Store items reach the prelude through `fission_core::public`, which
    // re-exports `fission_store` whenever the `store` feature is on.
    #[cfg(any(feature = "store-sqlite-native", feature = "store-sqlite-web"))]
    pub use fission_store_sqlite::*;

    // Widgets
    pub use fission_core::ui::{
        ActionScope, Align, AnchoredPositioned, BadgeTone, Builder, Button, ButtonContent,
        ButtonContentAlign, ButtonHierarchy, ButtonIconContent, ButtonMotion, ButtonStyleOverride,
        ButtonVariant, CardPattern, Checkbox, Column, ComponentSize, ComponentState, Composite,
        Container, CustomWidget, FocusScope, FollowPath, FontFeature, FontVariation,
        GestureDetector, Grid, GridItem, HttpHeader, Icon, IgnorePointer, Image, ImageAlignment,
        ImageCachePolicy, ImageErrorBehavior, ImageLoadingBehavior, ImageRequest, ImageSource,
        IosAudioSessionCategory, IosAudioSessionCategoryOption, IosAudioSessionMode,
        IosVideoAudioOptions, LayoutBuilder, LazyColumn, Overlay, Positioned, Pressable,
        PressableRole, PressableStyle, Radio, Responsive, ResponsiveCase, ResponsiveQuery,
        RichText, RichTextRun, Row, SafeArea, Scroll, SelectionPlatformStyle, SelectionRegion,
        SelectionRegionControls, SemanticsRegion, Slider, Spacer, Switch, Text, TextBaseline,
        TextContent, TextDecoration, TextDecorationLines, TextDecorationStyle, TextFontStyle,
        TextHyphenation, TextInput, TextInputEditor, TextLeadingDistribution, TextLineBreakPolicy,
        TextRunStyle, TextScaler, TextShadow, TextTypography, VectorPath, Video,
        VideoAudioActivation, VideoAudioOptions, VideoAudioPolicy, VideoSource, Widget,
        WidgetIdExt, WindowDragRegion, ZStack,
    };
    pub use fission_widgets::*;

    // Actions
    pub use fission_core::env::{Env, LayoutDirection, MotionPreference, WidgetMotion};
    pub use fission_core::event::{
        InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent, PointerId, PointerKind,
        PointerPhase, ScrollDeltaMode,
    };
    pub use fission_core::op::{
        BoxAlignment, BoxGridPlacement, BoxPosition, BoxStyle, Color, Fill, GridBreakpoint,
        GridPlacement, GridTemplate, GridTrack, Length, Overflow, PaintOp, TextAlign,
        TextDirection, TextParagraphLayoutStyle, TextParagraphStyleSpan,
    };
    pub use fission_core::Bytes;
    pub use fission_core::{
        reduce, reduce_with, video_asset, video_file, video_network, widgets, with_reducer,
    };
    pub use fission_core::{
        Action, ActionEnvelope, ActionId, ActionInput, ActionScopeId,
        AuthenticateBiometricCapability, BiometricAuthenticateRequest, BiometricAuthenticateResult,
        BiometricAvailability, BiometricEffects, BiometricError, BiometricKind, BiometricStrength,
        BoxFissionDataStream, BuildCtxHandle, CancelAllNotificationsCapability,
        CancelBiometricAuthenticationCapability, CancelNotificationCapability,
        CancelNotificationRequest, CompleteTextInputFormatter, ComputedView, DataStreamId,
        DataStreamRegistry, DeepLink, DeepLinkConfig, DeepLinkReceived, DeepLinkSource, Effects,
        EmulateNfcTagCapability, FissionDataStream, FissionDataStreamError,
        FissionDataStreamErrorKind, FissionViewField, FlexDirection, FocusPolicy,
        GetBiometricAvailabilityCapability, GetNfcAvailabilityCapability,
        GetNotificationSettingsCapability, GlobalState, Handler, Hyperlink, InputFormatter,
        KeyPressInput, LinkTarget, MaxLengthEnforcement, NavigationCommand, NavigationRequested,
        NfcAvailability, NfcEffects, NfcEmulationRequest, NfcError, NfcRecord,
        NfcRecordTypeNameFormat, NfcScanRequest, NfcSessionReceipt, NfcTag, NfcTagDiscovered,
        NfcTechnology, NfcWriteRequest, NotificationActionButton, NotificationEffects,
        NotificationError, NotificationId, NotificationPermission, NotificationPermissionRequest,
        NotificationReceipt, NotificationRequest, NotificationResponse,
        NotificationResponseReceived, NotificationSchedule, NotificationSettings,
        NotificationSound, Op, PopoverAction, PopoverTarget, PortalLayer, Provider, PushPlatform,
        PushRegistration, PushRegistrationRequest, ReducerContext,
        RegisterPushNotificationsCapability, RequestNotificationPermissionCapability, Role,
        RouteBuildOutcome, RouteDecision, RouteRedirect, RouteRedirectHistory,
        ScanNfcTagCapability, ScheduleNotificationCapability, ScrollAlignment, ScrollAxis,
        ScrollBehavior, ScrollIntoViewRequest, SelectionRegionCommand, SelectionRegionController,
        SelectionRegionError, Selector, Semantics, SetBadgeCountCapability, SetBadgeCountRequest,
        SharedTextInputFormatter, ShowNotificationCapability, TextAffinity, TextCapitalization,
        TextControlError, TextEditBoundary, TextEditCommand, TextEditDirection, TextEditPhase,
        TextEditResult, TextEditSource, TextEditingCommand, TextEditingController,
        TextEditingFeatureError, TextEditingValue, TextEntryInput, TextEntryPhase,
        TextFieldValidationState, TextFoldDisplayOffset, TextFoldProjection, TextFoldRange,
        TextFormController, TextFormValidation, TextInputAction, TextInputType, TextPosition,
        TextRange, TextRegionPosition, TextRegionSelection, TextScrollCommand,
        TextScrollController, TextSelection, TextSelectionSet, TextSelectionSetEditResult,
        TextValuePhase, TextWrapMode, UnregisterPushNotificationsCapability, UpdateTextInput,
        ValueView, ViewHandle, WidgetId, WindowEnv, WindowTitle, WriteNfcTagCapability,
        AUTHENTICATE_BIOMETRIC, CANCEL_ALL_NOTIFICATIONS, CANCEL_BIOMETRIC_AUTHENTICATION,
        CANCEL_NFC_SESSION, CANCEL_NOTIFICATION, EMULATE_NFC_TAG, GET_BIOMETRIC_AVAILABILITY,
        GET_NFC_AVAILABILITY, GET_NOTIFICATION_SETTINGS, REGISTER_PUSH_NOTIFICATIONS,
        REQUEST_NOTIFICATION_PERMISSION, SCAN_NFC_TAG, SCHEDULE_NOTIFICATION, SET_BADGE_COUNT,
        SHOW_NOTIFICATION, UNREGISTER_PUSH_NOTIFICATIONS, WRITE_NFC_TAG,
    };
    pub use fission_core::{
        AdjustVolumeLevelCapability, GetVolumeLevelCapability, SetVolumeLevelCapability,
        VolumeAdjustDirection, VolumeAdjustRequest, VolumeEffects, VolumeError, VolumeLevel,
        VolumeSetRequest, VolumeStream, ADJUST_VOLUME_LEVEL, GET_VOLUME_LEVEL, SET_VOLUME_LEVEL,
    };
    pub use fission_core::{
        AudioSampleFormat, CancelMicrophoneCaptureCapability, CaptureMicrophoneAudioCapability,
        GetMicrophoneAvailabilityCapability, MicrophoneAvailability, MicrophoneCapture,
        MicrophoneCaptureRequest, MicrophoneDevice, MicrophoneEffects, MicrophoneError,
        MicrophonePermission, MicrophonePermissionRequest, RequestMicrophonePermissionCapability,
        CANCEL_MICROPHONE_CAPTURE, CAPTURE_MICROPHONE_AUDIO, GET_MICROPHONE_AVAILABILITY,
        REQUEST_MICROPHONE_PERMISSION,
    };
    pub use fission_core::{
        AuthenticatePasskeyCapability, CancelPasskeyOperationCapability,
        GetPasskeyAvailabilityCapability, PasskeyAlgorithm, PasskeyAttestationConveyance,
        PasskeyAuthenticationRequest, PasskeyAuthenticationResult, PasskeyAuthenticatorAttachment,
        PasskeyAuthenticatorSelection, PasskeyAvailability, PasskeyCredentialDescriptor,
        PasskeyEffects, PasskeyError, PasskeyMediation, PasskeyRegistrationRequest,
        PasskeyRegistrationResult, PasskeyRelyingParty, PasskeyResidentKeyRequirement,
        PasskeyTransport, PasskeyUser, PasskeyUserVerification, RegisterPasskeyCapability,
        AUTHENTICATE_PASSKEY, CANCEL_PASSKEY_OPERATION, GET_PASSKEY_AVAILABILITY, REGISTER_PASSKEY,
    };
    pub use fission_core::{
        BarcodeFormat, BarcodeImageDecodeRequest, BarcodePoint, BarcodeScanRequest,
        BarcodeScanResult, BarcodeScanResults, BarcodeScannerEffects, BarcodeScannerError,
        CancelBarcodeScanCapability, DecodeBarcodeImageCapability, ScanBarcodeCapability,
        CANCEL_BARCODE_SCAN, DECODE_BARCODE_IMAGE, SCAN_BARCODE,
    };
    pub use fission_core::{
        BluetoothAdvertiseReceipt, BluetoothAdvertiseRequest, BluetoothAvailability,
        BluetoothConnectRequest, BluetoothConnection, BluetoothDevice, BluetoothDisconnectRequest,
        BluetoothEffects, BluetoothError, BluetoothMode, BluetoothPermission,
        BluetoothPermissionRequest, BluetoothReadRequest, BluetoothReadResult,
        BluetoothScanRequest, BluetoothScanResult, BluetoothStopAdvertiseRequest,
        BluetoothWriteRequest, ConnectBluetoothDeviceCapability,
        DisconnectBluetoothDeviceCapability, GetBluetoothAvailabilityCapability,
        ReadBluetoothCharacteristicCapability, RequestBluetoothPermissionCapability,
        ScanBluetoothDevicesCapability, StartBluetoothAdvertisingCapability,
        StopBluetoothAdvertisingCapability, WriteBluetoothCharacteristicCapability,
        CONNECT_BLUETOOTH_DEVICE, DISCONNECT_BLUETOOTH_DEVICE, GET_BLUETOOTH_AVAILABILITY,
        READ_BLUETOOTH_CHARACTERISTIC, REQUEST_BLUETOOTH_PERMISSION, SCAN_BLUETOOTH_DEVICES,
        START_BLUETOOTH_ADVERTISING, STOP_BLUETOOTH_ADVERTISING, WRITE_BLUETOOTH_CHARACTERISTIC,
    };
    pub use fission_core::{
        CameraAvailability, CameraCapture, CameraCaptureRequest, CameraDevice, CameraEffects,
        CameraError, CameraFacing, CameraFlashMode, CameraFlashlightRequest, CameraImageFormat,
        CameraPermission, CameraPermissionRequest, CameraResolution, CancelCameraCaptureCapability,
        CapturePhotoCapability, GetCameraAvailabilityCapability, RequestCameraPermissionCapability,
        SetCameraFlashlightCapability, CANCEL_CAMERA_CAPTURE, CAPTURE_PHOTO,
        GET_CAMERA_AVAILABILITY, REQUEST_CAMERA_PERMISSION, SET_CAMERA_FLASHLIGHT,
    };
    pub use fission_core::{
        CanvasConnectionTarget, CanvasInteraction, CanvasInteractionKind, CanvasInteractionPhase,
        CanvasNodeBoundsChange, RangeSliderChangeSource, RangeSliderChanged, RangeSliderThumb,
        ViewportInputKind, ViewportInteraction, ViewportInteractionPhase,
    };
    pub use fission_core::{
        ClearClipboardCapability, ClipboardContent, ClipboardEffects, ClipboardError,
        ClipboardItem, ClipboardText, ClipboardWriteTextRequest, ReadClipboardContentCapability,
        ReadClipboardTextCapability, WriteClipboardContentCapability, WriteClipboardTextCapability,
        CLEAR_CLIPBOARD, READ_CLIPBOARD_CONTENT, READ_CLIPBOARD_TEXT, WRITE_CLIPBOARD_CONTENT,
        WRITE_CLIPBOARD_TEXT,
    };
    pub use fission_core::{
        ConnectWifiNetworkCapability, DisconnectWifiNetworkCapability,
        GetWifiAvailabilityCapability, RequestWifiPermissionCapability, ScanWifiNetworksCapability,
        WifiAvailability, WifiConnectRequest, WifiConnection, WifiDisconnectRequest, WifiEffects,
        WifiError, WifiNetwork, WifiPermission, WifiPermissionRequest, WifiScanRequest,
        WifiScanResult, WifiSecurity, CONNECT_WIFI_NETWORK, DISCONNECT_WIFI_NETWORK,
        GET_WIFI_AVAILABILITY, REQUEST_WIFI_PERMISSION, SCAN_WIFI_NETWORKS,
    };
    pub use fission_core::{
        ForgetPersistentFileCapability, ForgetPersistentFileRequest, OpenPersistentFileCapability,
        OpenPersistentFileRequest, OpenPersistentFileResult, OpenUrlCapability, OpenUrlRequest,
        PersistentFileOperationError, PersistentFileReference, PersistentFileReferenceError,
        PersistentFileReferenceState, PickOpenFilesCapability, PickOpenFilesError,
        PickOpenFilesRequest, PickOpenFilesResult, PickOpenFilesWithReferencesCapability,
        PickOpenFilesWithReferencesResult, PickedFile, PickedFileWithReference,
        FORGET_PERSISTENT_FILE, OPEN_PERSISTENT_FILE, OPEN_URL, PICK_OPEN_FILES,
        PICK_OPEN_FILES_WITH_REFERENCES,
    };
    pub use fission_core::{
        GeolocationEffects, GeolocationError, GeolocationPermission, GeolocationPermissionRequest,
        GeolocationPosition, GeolocationPositionRequest, GetCurrentPositionCapability,
        GetGeolocationPermissionCapability, RequestGeolocationPermissionCapability,
        GET_CURRENT_POSITION, GET_GEOLOCATION_PERMISSION, REQUEST_GEOLOCATION_PERMISSION,
    };
    pub use fission_core::{
        HapticEffects, HapticError, HapticImpactCapability, HapticImpactRequest, HapticImpactStyle,
        HapticNotificationCapability, HapticNotificationKind, HapticNotificationRequest,
        HapticPatternCapability, HapticPatternRequest, HapticPatternStep,
        HapticSelectionCapability, HAPTIC_IMPACT, HAPTIC_NOTIFICATION, HAPTIC_PATTERN,
        HAPTIC_SELECTION,
    };
    #[cfg(all(
        feature = "desktop-tray",
        not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))
    ))]
    pub use fission_shell_desktop::{
        TrayActivateBehavior, TrayAppSwitcherPolicy, TrayConfig, TrayHostAction, TrayIconSource,
        TrayMenu, TrayMenuAction, TrayMenuBuilder, TrayMenuEntry, TrayMenuItem,
        WindowCloseBehavior, WindowMinimizeBehavior,
    };

    // Layout
    pub use fission_layout::{
        LayoutInspection, LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize,
    };

    // Design systems and generated themes.
    pub use fission_theme::*;

    // IR
    pub use fission_ir::op as ir_op;

    // Icons
    pub use fission_icons::material;

    // Macros
    pub use fission_macros::{
        fission_action, fission_reducer, with_local_state, Action, FissionGlobalState,
        FissionStateView,
    };

    // Shell
    #[cfg(all(feature = "application-menu", target_os = "macos"))]
    pub use fission_shell_desktop::ApplicationMenuConfig;
    #[cfg(all(
        any(feature = "desktop", feature = "platform-shells"),
        not(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))
    ))]
    pub use fission_shell_desktop::{
        AppCommandCall, AppCommandContext, AppCommandError, AppCommandHandle, AppCommandRequestId,
        AppCommandResponder, BarcodeScannerHost, BiometricHost, BluetoothHost, CameraHost,
        ClipboardHost, DesktopApp, GeolocationHost, HapticHost, MemoryBarcodeScannerHost,
        MemoryBiometricHost, MemoryBluetoothHost, MemoryCameraHost, MemoryClipboardHost,
        MemoryGeolocationHost, MemoryHapticHost, MemoryMicrophoneHost, MemoryNfcHost,
        MemoryNotificationHost, MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost,
        MicrophoneHost, NfcHost, NotificationHost, PasskeyHost, UnsupportedBarcodeScannerHost,
        UnsupportedBiometricHost, UnsupportedBluetoothHost, UnsupportedCameraHost,
        UnsupportedGeolocationHost, UnsupportedHapticHost, UnsupportedMicrophoneHost,
        UnsupportedNfcHost, UnsupportedNotificationHost, UnsupportedPasskeyHost,
        UnsupportedVolumeHost, UnsupportedWifiHost, VolumeHost, WifiHost,
    };
    #[cfg(all(
        any(feature = "android", feature = "mobile", feature = "platform-shells"),
        target_os = "android"
    ))]
    pub use fission_shell_mobile::AndroidApp;
    #[cfg(all(
        any(
            feature = "android",
            feature = "ios",
            feature = "mobile",
            feature = "platform-shells"
        ),
        any(target_os = "android", target_os = "ios")
    ))]
    pub use fission_shell_mobile::{
        BarcodeScannerHost, BiometricHost, BluetoothHost, CameraHost, ClipboardHost,
        GeolocationHost, HapticHost, MemoryBarcodeScannerHost, MemoryBiometricHost,
        MemoryBluetoothHost, MemoryCameraHost, MemoryClipboardHost, MemoryGeolocationHost,
        MemoryHapticHost, MemoryMicrophoneHost, MemoryNfcHost, MemoryNotificationHost,
        MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost, MicrophoneHost, MobileApp, NfcHost,
        NotificationHost, PasskeyHost, UnsupportedBarcodeScannerHost, UnsupportedBiometricHost,
        UnsupportedBluetoothHost, UnsupportedCameraHost, UnsupportedGeolocationHost,
        UnsupportedHapticHost, UnsupportedMicrophoneHost, UnsupportedNfcHost,
        UnsupportedNotificationHost, UnsupportedPasskeyHost, UnsupportedVolumeHost,
        UnsupportedWifiHost, VolumeHost, WifiHost,
    };
    #[cfg(feature = "server")]
    pub use fission_shell_server::*;
    #[cfg(feature = "site")]
    pub use fission_shell_site::*;
    #[cfg(feature = "terminal-shell")]
    pub use fission_shell_terminal::{
        write_frame_png, ScreenshotOptions, TerminalApp, TerminalCell, TerminalColor,
        TerminalFrame, TerminalLiveTest, TerminalRenderer, TerminalRunOptions, TerminalStyle,
        TerminalSupportError, TerminalTextMeasurer,
    };
    #[cfg(all(
        any(feature = "web", feature = "platform-shells"),
        target_arch = "wasm32"
    ))]
    pub use fission_shell_web::{
        BarcodeScannerHost, BiometricHost, BluetoothHost, BrowserDefaults, CameraHost,
        ClipboardHost, GeolocationHost, HapticHost, MemoryBarcodeScannerHost, MemoryBiometricHost,
        MemoryBluetoothHost, MemoryCameraHost, MemoryClipboardHost, MemoryGeolocationHost,
        MemoryHapticHost, MemoryMicrophoneHost, MemoryNfcHost, MemoryNotificationHost,
        MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost, MicrophoneHost, NfcHost,
        NotificationHost, PasskeyHost, UnsupportedBarcodeScannerHost, UnsupportedBiometricHost,
        UnsupportedBluetoothHost, UnsupportedCameraHost, UnsupportedGeolocationHost,
        UnsupportedHapticHost, UnsupportedMicrophoneHost, UnsupportedNfcHost,
        UnsupportedNotificationHost, UnsupportedPasskeyHost, UnsupportedVolumeHost,
        UnsupportedWifiHost, VolumeHost, WebApp, WebNavigationConfig, WebRouteStrategy, WifiHost,
    };

    // Serde (commonly needed for actions)
    pub use serde::{Deserialize, Serialize};
}
