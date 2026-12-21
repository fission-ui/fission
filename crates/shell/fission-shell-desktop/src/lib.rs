#![allow(unexpected_cfgs)]

//! Native macOS, Windows, and Linux application shell.
//!
//! [`DesktopApp`] owns the window/event loop and desktop host integrations
//! while preserving Fission's shared state, reducer, environment, and widget
//! contracts.

use anyhow::Result;
use fission_core::{Action, ActionId, Env, GlobalState, Widget, WidgetId};
use fission_shell::{async_host::AsyncRegistry, NativeSurfaceHandler};
use fission_shell_winit::WinitApp;
use std::time::Duration;

#[cfg(all(
    not(target_arch = "wasm32"),
    not(target_os = "android"),
    not(target_os = "ios")
))]
pub use fission_shell_winit::offscreen;
#[cfg(all(feature = "application-menu", target_os = "macos"))]
pub use fission_shell_winit::ApplicationMenuConfig;
pub use fission_shell_winit::{
    test_control, AppCommandCall, AppCommandContext, AppCommandError, AppCommandHandle,
    AppCommandRequestId, AppCommandResponder, BarcodeScannerHost, BiometricHost, BluetoothHost,
    CameraHost, ClipboardHost, GeolocationHost, HapticHost, InvalidationSet,
    MemoryBarcodeScannerHost, MemoryBiometricHost, MemoryBluetoothHost, MemoryCameraHost,
    MemoryClipboardHost, MemoryGeolocationHost, MemoryHapticHost, MemoryMicrophoneHost,
    MemoryNfcHost, MemoryNotificationHost, MemoryPasskeyHost, MemoryVolumeHost, MemoryWifiHost,
    MicrophoneHost, NfcHost, NotificationHost, PasskeyHost, Pipeline,
    UnsupportedBarcodeScannerHost, UnsupportedBiometricHost, UnsupportedBluetoothHost,
    UnsupportedCameraHost, UnsupportedGeolocationHost, UnsupportedHapticHost,
    UnsupportedMicrophoneHost, UnsupportedNfcHost, UnsupportedNotificationHost,
    UnsupportedPasskeyHost, UnsupportedVolumeHost, UnsupportedWifiHost, VolumeHost, WifiHost,
};
#[cfg(feature = "tray")]
pub use fission_shell_winit::{
    TrayActivateBehavior, TrayAppSwitcherPolicy, TrayConfig, TrayHostAction, TrayIconSource,
    TrayMenu, TrayMenuAction, TrayMenuBuilder, TrayMenuEntry, TrayMenuItem, WindowCloseBehavior,
    WindowMinimizeBehavior,
};

/// Stateful Fission application hosted in a native desktop window.
pub struct DesktopApp<S: GlobalState, W>
where
    W: Clone + Into<Widget>,
{
    inner: WinitApp<S, W>,
}

impl<S, W> DesktopApp<S, W>
where
    S: GlobalState + Default,
    W: Clone + Into<Widget> + 'static,
{
    /// Creates a desktop app using `S::default()` as global state.
    pub fn new(root_widget: W) -> Self {
        Self {
            inner: WinitApp::new(root_widget),
        }
    }

    /// Creates a desktop app with explicitly prepared global state.
    pub fn new_with_global_state(root_widget: W, global_state: S) -> Self {
        Self {
            inner: WinitApp::new_with_global_state(root_widget, global_state),
        }
    }

    /// Replaces global state before the app starts.
    pub fn with_global_state(mut self, global_state: S) -> Self {
        self.inner = self.inner.with_global_state(global_state);
        self
    }

    /// Sets the stable identity from which implicit descendant IDs derive.
    pub fn with_root_id(mut self, root_id: WidgetId) -> Self {
        self.inner = self.inner.with_root_id(root_id);
        self
    }

    /// Registers a factory that creates an independent app state and root for
    /// each additional native window requested through `WindowCommand::Create`.
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    pub fn with_window_factory<F>(mut self, factory: F) -> Self
    where
        F: Fn() -> Self + 'static,
    {
        self.inner = self.inner.with_window_factory(move || factory().inner);
        self
    }

    /// Registers a handler for keys delivered to this app before widget
    /// routing; return `true` to consume the key. It is not a system-wide
    /// hotkey or input monitor and never receives keys sent to other apps.
    pub fn with_key_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn(&mut S, &fission_core::KeyCode, u8) -> bool + Send + Sync + 'static,
    {
        self.inner = self.inner.with_key_handler(handler);
        self
    }

    /// Registers one typed, UI-thread command and returns its submission
    /// capability. Keep the handle inside an authenticated application-owned
    /// transport; Fission does not open an IPC listener. The handler may
    /// dispatch typed actions through the regular reducer/effect pipeline and
    /// retain its responder while an application approval flow is shown.
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(any(target_os = "android", target_os = "ios"))
    ))]
    pub fn register_app_command<C, R, F>(mut self, handler: F) -> (Self, AppCommandHandle<C, R>)
    where
        C: Send + 'static,
        R: Send + 'static,
        F: for<'a> Fn(
                C,
                AppCommandResponder<R>,
                &mut AppCommandContext<'a>,
            ) -> Result<(), AppCommandError>
            + Send
            + Sync
            + 'static,
    {
        let (inner, handle) = self.inner.register_app_command(handler);
        self.inner = inner;
        (self, handle)
    }

    /// Let the app-wide handler match macOS Option shortcuts against the
    /// active layout's unmodified key, without changing text or widget input.
    /// Has no effect on other hosts.
    pub fn with_macos_option_shortcuts(mut self) -> Self {
        self.inner = self.inner.with_macos_option_shortcuts();
        self
    }

    /// Sets the native window and application title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.inner = self.inner.with_title(title);
        self
    }

    /// Requests that the native desktop window start maximized.
    ///
    /// This is opt-in and defaults to `false`. The desktop window manager may
    /// choose whether to honor the request.
    pub fn with_initial_maximized(mut self, maximized: bool) -> Self {
        self.inner = self.inner.with_initial_maximized(maximized);
        self
    }

    /// Keeps native decorations by default. Set `false` when providing a custom
    /// title bar with [`fission_core::ui::WindowDragRegion`] and window controls.
    pub fn with_decorations(mut self, decorations: bool) -> Self {
        self.inner = self.inner.with_decorations(decorations);
        self
    }

    /// Opens the native live-test control listener on `port` in test builds.
    pub fn with_test_control_port(mut self, port: u16) -> Self {
        self.inner = self.inner.with_test_control_port(port);
        self
    }

    /// Requires `token` from clients connecting to the live-test port.
    pub fn with_test_control_token(mut self, token: impl Into<String>) -> Self {
        self.inner = self.inner.with_test_control_token(token);
        self
    }

    /// Mutates initial global state synchronously before the first frame.
    pub fn with_state_init<F>(mut self, init: F) -> Self
    where
        F: FnOnce(&mut S),
    {
        self.inner = self.inner.with_state_init(init);
        self
    }

    /// Replaces the base environment used to build every frame.
    pub fn with_env(mut self, env: Env) -> Self {
        self.inner = self.inner.with_env(env);
        self
    }

    /// Installs a generated design system's theme and packaged fonts.
    pub fn with_design_system<D: fission_theme::DesignSystem>(
        mut self,
        mode: fission_theme::DesignMode,
    ) -> Self {
        self.inner = self.inner.with_design_system::<D>(mode);
        self
    }

    /// Chooses Fission's own look everywhere (the default) or the host
    /// platform's native look. See `PlatformLook`.
    pub fn with_platform_look(
        mut self,
        look: fission_theme::PlatformLook,
        mode: fission_theme::DesignMode,
    ) -> Self {
        self.inner = self.inner.with_platform_look(look, mode);
        self
    }

    /// Registers packaged application font faces before the first frame.
    pub fn with_fonts(mut self, fonts: &'static [fission_theme::PackagedFont]) -> Self {
        self.inner = self.inner.with_fonts(fonts);
        self
    }

    /// Mirrors global-state presentation values into `Env` before each build.
    pub fn with_sync_env<F>(mut self, f: F) -> Self
    where
        F: Fn(&S, &mut Env) + Send + Sync + 'static,
    {
        self.inner = self.inner.with_sync_env(f);
        self
    }

    /// Runs a lightweight host hook between frames; return `true` to redraw.
    pub fn with_frame_hook<F>(mut self, f: F) -> Self
    where
        F: Fn(&mut S) -> bool + Send + Sync + 'static,
    {
        self.inner = self.inner.with_frame_hook(f);
        self
    }

    /// Sets the maximum idle time between frame-hook calls. The default is
    /// two seconds; shorter intervals wake the native event loop more often.
    /// The minimum is one millisecond. An interval too large for the platform
    /// clock falls back to the default.
    pub fn with_frame_hook_poll_interval(mut self, interval: Duration) -> Self {
        self.inner = self.inner.with_frame_hook_poll_interval(interval);
        self
    }

    /// Registers a lightweight callback after each native frame is presented.
    /// The callback runs on the event-loop thread and must not block or request
    /// another redraw.
    pub fn with_presented_frame_hook<F>(mut self, f: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.inner = self.inner.with_presented_frame_hook(f);
        self
    }

    /// Registers an extension that presents opaque custom surfaces in the
    /// desktop host.
    pub fn with_native_surface_handler<H>(mut self, handler: H) -> Self
    where
        H: NativeSurfaceHandler + 'static,
    {
        self.inner = self.inner.with_native_surface_handler(handler);
        self
    }

    /// Registers app jobs, services, and operation capability handlers with
    /// the desktop shell's asynchronous host.
    pub fn with_async<F>(mut self, configure: F) -> Self
    where
        F: FnOnce(&mut AsyncRegistry),
    {
        self.inner = self.inner.with_async(configure);
        self
    }

    #[cfg(feature = "store")]
    /// Replaces the key/value store provider used by Store effects.
    pub fn with_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::StoreProvider + Send + Sync,
    {
        self.inner = self.inner.with_store_provider(provider);
        self
    }

    #[cfg(feature = "store-sql")]
    /// Replaces the SQL-capable provider used by Store and SQL effects.
    pub fn with_sql_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::SqlStoreProvider + Send + Sync,
    {
        self.inner = self.inner.with_sql_store_provider(provider);
        self
    }

    /// Installs the implementation used by notification effects.
    pub fn with_notification_host<H>(mut self, host: H) -> Self
    where
        H: NotificationHost,
    {
        self.inner = self.inner.with_notification_host(host);
        self
    }

    /// Configures the explicit AppUserModelID used by unpackaged Windows apps.
    ///
    /// Packaged Windows apps continue to use their package identity. Ordinary
    /// desktop installers must assign the same value to the app's Start Menu
    /// shortcut as `System.AppUserModel.ID`. This setting has no effect on
    /// non-Windows targets.
    pub fn with_windows_app_user_model_id(mut self, app_user_model_id: impl Into<String>) -> Self {
        self.inner = self.inner.with_windows_app_user_model_id(app_user_model_id);
        self
    }

    /// Installs the implementation used by NFC effects.
    pub fn with_nfc_host<H>(mut self, host: H) -> Self
    where
        H: NfcHost,
    {
        self.inner = self.inner.with_nfc_host(host);
        self
    }

    /// Installs the implementation used by biometric authentication effects.
    pub fn with_biometric_host<H>(mut self, host: H) -> Self
    where
        H: BiometricHost,
    {
        self.inner = self.inner.with_biometric_host(host);
        self
    }

    /// Installs the implementation used by passkey registration and sign-in.
    pub fn with_passkey_host<H>(mut self, host: H) -> Self
    where
        H: PasskeyHost,
    {
        self.inner = self.inner.with_passkey_host(host);
        self
    }

    /// Installs the implementation used by Bluetooth effects.
    pub fn with_bluetooth_host<H>(mut self, host: H) -> Self
    where
        H: BluetoothHost,
    {
        self.inner = self.inner.with_bluetooth_host(host);
        self
    }

    /// Installs the implementation used by barcode scanning effects.
    pub fn with_barcode_scanner_host<H>(mut self, host: H) -> Self
    where
        H: BarcodeScannerHost,
    {
        self.inner = self.inner.with_barcode_scanner_host(host);
        self
    }

    /// Installs the implementation used by camera effects.
    pub fn with_camera_host<H>(mut self, host: H) -> Self
    where
        H: CameraHost,
    {
        self.inner = self.inner.with_camera_host(host);
        self
    }

    /// Installs the implementation used by clipboard effects.
    pub fn with_clipboard_host<H>(mut self, host: H) -> Self
    where
        H: ClipboardHost,
    {
        self.inner = self.inner.with_clipboard_host(host);
        self
    }

    /// Installs the implementation used by geolocation effects.
    pub fn with_geolocation_host<H>(mut self, host: H) -> Self
    where
        H: GeolocationHost,
    {
        self.inner = self.inner.with_geolocation_host(host);
        self
    }

    /// Installs the implementation used by haptic feedback effects.
    pub fn with_haptic_host<H>(mut self, host: H) -> Self
    where
        H: HapticHost,
    {
        self.inner = self.inner.with_haptic_host(host);
        self
    }

    /// Installs the implementation used by microphone capture effects.
    pub fn with_microphone_host<H>(mut self, host: H) -> Self
    where
        H: MicrophoneHost,
    {
        self.inner = self.inner.with_microphone_host(host);
        self
    }

    /// Installs the implementation used by Wi-Fi effects.
    pub fn with_wifi_host<H>(mut self, host: H) -> Self
    where
        H: WifiHost,
    {
        self.inner = self.inner.with_wifi_host(host);
        self
    }

    /// Installs the implementation used by system/media volume effects.
    pub fn with_volume_host<H>(mut self, host: H) -> Self
    where
        H: VolumeHost,
    {
        self.inner = self.inner.with_volume_host(host);
        self
    }

    /// Dispatches one typed action after the first widget registry is built.
    pub fn with_startup_action<A: Action>(mut self, action: A) -> Self {
        self.inner = self.inner.with_startup_action(action);
        self
    }

    #[cfg(feature = "tray")]
    /// Installs the desktop tray menu and window-lifecycle policy.
    pub fn with_tray(mut self, config: TrayConfig<S>) -> Self {
        self.inner = self.inner.with_tray(config);
        self
    }

    /// Restores the existing hidden or minimized main tray window when macOS
    /// reopens the running app (for example from the Dock or Finder).
    ///
    /// Off by default. Requires [`Self::with_tray`]. The Dock icon must be
    /// visible for a user to click it; [`TrayAppSwitcherPolicy::Visible`] keeps
    /// it available when the window is hidden to the tray.
    ///
    /// This opts into exclusive handling of the macOS reopen Apple event for
    /// this app, replacing AppKit's default behavior for that event. Do not
    /// register a second reopen handler.
    #[cfg(all(feature = "tray", target_os = "macos"))]
    pub fn with_macos_reopen_main_window(mut self) -> Self {
        self.inner = self.inner.with_macos_reopen_main_window();
        self
    }

    #[cfg(all(feature = "application-menu", target_os = "macos"))]
    /// Installs the native application menu with app-owned About and Quit actions.
    pub fn with_application_menu(mut self, config: ApplicationMenuConfig) -> Self {
        self.inner = self.inner.with_application_menu(config);
        self
    }

    /// Sets the accepted schemes, domains, and path prefixes for inbound links.
    pub fn with_deep_link_config(mut self, config: fission_core::DeepLinkConfig) -> Self {
        self.inner = self.inner.with_deep_link_config(config);
        self
    }

    /// Adds an accepted custom URI scheme to the deep-link policy.
    pub fn with_deep_link_scheme(mut self, scheme: impl Into<String>) -> Self {
        self.inner = self.inner.with_deep_link_scheme(scheme);
        self
    }

    /// Adds an accepted HTTP(S) host to the deep-link policy.
    pub fn with_deep_link_domain(mut self, domain: impl Into<String>) -> Self {
        self.inner = self.inner.with_deep_link_domain(domain);
        self
    }

    /// Queues an already-resolved inbound link for startup dispatch.
    pub fn with_startup_deep_link(mut self, link: fission_core::DeepLink) -> Self {
        self.inner = self.inner.with_startup_deep_link(link);
        self
    }

    /// Queues a notification interaction received before app startup.
    pub fn with_startup_notification_response(
        mut self,
        response: fission_core::NotificationResponse,
    ) -> Self {
        self.inner = self.inner.with_startup_notification_response(response);
        self
    }

    /// Registers a persistent typed reducer for accepted inbound deep links.
    pub fn on_deep_link<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, fission_core::DeepLinkReceived>
            + Send
            + Sync
            + 'static,
    {
        self.inner = self.inner.on_deep_link(handler);
        self
    }

    /// Registers a persistent typed reducer for notification interactions.
    pub fn on_notification_response<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, fission_core::NotificationResponseReceived>
            + Send
            + Sync
            + 'static,
    {
        self.inner = self.inner.on_notification_response(handler);
        self
    }

    /// Opts in to cancellable native window-close requests.
    ///
    /// The handler runs in the requesting window's reducer. Leave the request
    /// unanswered while presenting a prompt or saving, then resolve its exact
    /// `request_id` through `WindowCommand::ResolveCloseRequest`. Without this
    /// handler, native close behavior is unchanged.
    #[cfg(all(
        not(target_arch = "wasm32"),
        not(target_os = "android"),
        not(target_os = "ios")
    ))]
    pub fn on_window_close_requested<H>(mut self, handler: H) -> Self
    where
        H: fission_core::registry::IntoHandler<S, fission_core::WindowCloseRequested>
            + Send
            + Sync
            + 'static,
    {
        self.inner = self.inner.on_window_close_requested(handler);
        self
    }

    /// Registers the persistent reducer that mirrors host route changes into
    /// application state.
    pub fn with_route_handler(
        mut self,
        handler: fission_core::registry::Handler<S, fission_core::ShellRouteChanged>,
    ) -> Self {
        self.inner = self.inner.with_route_handler(handler);
        self
    }

    /// Registers one host-owned reducer in the persistent action registry.
    pub fn register_reducer(
        &mut self,
        action_id: ActionId,
        reducer: fission_core::action::Reducer<S>,
    ) -> Result<()> {
        self.inner.register_reducer(action_id, reducer)
    }

    /// Merges host-owned reducers into the persistent registry.
    pub fn absorb_registry(&mut self, registry: fission_core::ActionRegistry<S>) {
        self.inner.absorb_registry(registry);
    }

    /// Creates the native window and runs its event/render loop until exit.
    pub fn run(self) -> Result<()> {
        self.inner.run()
    }

    #[cfg(target_os = "android")]
    /// Internal compatibility entrypoint for builds that reuse this wrapper
    /// with an Android activity. Mobile apps should prefer `MobileApp`.
    pub fn run_with_android_app(
        self,
        android_app: winit::platform::android::activity::AndroidApp,
    ) -> Result<()> {
        self.inner.run_with_android_app(android_app)
    }
}
