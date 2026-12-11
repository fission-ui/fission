use anyhow::{Context, Result};
use fission_core::authoring::BuildCtx;
use fission_core::{
    ActionEnvelope, ActionRegistry, BuildCtxHandle, Env, GlobalState, Runtime, View, ViewHandle,
    WidgetId,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItemBuilder, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::Pipeline;
use fission_test_driver::TestEvent;

const TRAY_MENU_ITEM_PREFIX: &str = "fission-tray-menu-";

/// What the desktop shell should do when the main window receives a close request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowCloseBehavior {
    /// Close the process when the window is closed.
    Exit,
    /// Hide the main window while keeping the app and tray icon alive.
    HideToTray,
}

impl Default for WindowCloseBehavior {
    fn default() -> Self {
        Self::Exit
    }
}

/// What the desktop shell should do when the main window is minimised.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowMinimizeBehavior {
    /// Keep the window minimised using the platform's normal window behavior.
    Minimize,
    /// Hide the main window while keeping the app and tray icon alive.
    HideToTray,
}

impl Default for WindowMinimizeBehavior {
    fn default() -> Self {
        Self::Minimize
    }
}

/// What the desktop shell should do when the tray icon itself is activated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayActivateBehavior {
    None,
    ShowMainWindow,
    ToggleMainWindow,
}

impl Default for TrayActivateBehavior {
    fn default() -> Self {
        Self::ToggleMainWindow
    }
}

/// Whether a tray-enabled desktop app should appear in the OS app switcher,
/// dock, or taskbar where the platform exposes that control.
///
/// `Hidden` is the default for tray apps because tray-first apps should keep
/// running in the status area without also occupying Cmd+Tab, the Dock, or the
/// Windows taskbar. Linux window managers do not expose one portable switcher
/// contract through winit, so Fission applies the policy on a best-effort basis
/// there by keeping hidden tray windows out of the switcher.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAppSwitcherPolicy {
    /// Hide the tray app from switchers, docks, and taskbars where possible.
    Hidden,
    /// Keep regular foreground app behavior.
    Visible,
    /// Use regular foreground behavior while the window is visible, then hide
    /// from switchers/docks/taskbars when the window is sent to tray.
    HiddenWhenWindowHidden,
}

impl Default for TrayAppSwitcherPolicy {
    fn default() -> Self {
        Self::Hidden
    }
}

/// Built-in shell actions that can be used from a tray menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayHostAction {
    ShowMainWindow,
    HideMainWindow,
    ToggleMainWindow,
    QuitApp,
}

/// Icon source used when creating the OS tray/status item.
#[derive(Clone, Debug)]
pub enum TrayIconSource {
    Rgba {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
    PngBytes(Vec<u8>),
    Path(PathBuf),
}

impl TrayIconSource {
    pub fn rgba(rgba: Vec<u8>, width: u32, height: u32) -> Self {
        Self::Rgba {
            rgba,
            width,
            height,
        }
    }

    pub fn png_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self::PngBytes(bytes.into())
    }

    pub fn path(path: impl Into<PathBuf>) -> Self {
        Self::Path(path.into())
    }
}

/// Action stored behind a tray menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuAction {
    Host(TrayHostAction),
    App(ActionEnvelope),
}

impl TrayMenuAction {
    pub fn host(action: TrayHostAction) -> Self {
        Self::Host(action)
    }

    pub fn app(action: ActionEnvelope) -> Self {
        Self::App(action)
    }
}

/// A single tray menu item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuItem {
    pub label: String,
    pub enabled: bool,
    pub action: TrayMenuAction,
}

impl TrayMenuItem {
    pub fn new(label: impl Into<String>, action: TrayMenuAction) -> Self {
        Self {
            label: label.into(),
            enabled: true,
            action,
        }
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

/// Entries in a tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuEntry {
    Item(TrayMenuItem),
    Separator,
}

/// A platform-neutral menu description produced by a tray menu builder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenu {
    entries: Vec<TrayMenuEntry>,
}

impl TrayMenu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn item(mut self, label: impl Into<String>, action: TrayMenuAction) -> Self {
        self.entries
            .push(TrayMenuEntry::Item(TrayMenuItem::new(label, action)));
        self
    }

    pub fn disabled_item(mut self, label: impl Into<String>, action: TrayMenuAction) -> Self {
        self.entries.push(TrayMenuEntry::Item(
            TrayMenuItem::new(label, action).disabled(),
        ));
        self
    }

    pub fn separator(mut self) -> Self {
        self.entries.push(TrayMenuEntry::Separator);
        self
    }

    pub fn push(&mut self, entry: TrayMenuEntry) {
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[TrayMenuEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn same_presentation(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .zip(&other.entries)
                .all(|(before, after)| match (before, after) {
                    (TrayMenuEntry::Item(before), TrayMenuEntry::Item(after)) => {
                        before.label == after.label && before.enabled == after.enabled
                    }
                    (TrayMenuEntry::Separator, TrayMenuEntry::Separator) => true,
                    _ => false,
                })
    }

    fn action_for_native_id(&self, id: &str) -> Option<&TrayMenuAction> {
        let index = id
            .strip_prefix(TRAY_MENU_ITEM_PREFIX)?
            .parse::<usize>()
            .ok()?;
        match self.entries.get(index)? {
            TrayMenuEntry::Item(item) if item.enabled => Some(&item.action),
            _ => None,
        }
    }

    fn with_default_quit(mut self) -> Self {
        if !self.entries.is_empty() {
            self.entries.push(TrayMenuEntry::Separator);
        }
        self.entries.push(TrayMenuEntry::Item(TrayMenuItem::new(
            "Exit",
            TrayMenuAction::host(TrayHostAction::QuitApp),
        )));
        self
    }
}

/// A Fission tray menu builder. It participates in the same state/view/action model as
/// visual widgets but produces a native tray menu model instead of a visual node tree.
pub trait TrayMenuBuilder<S: GlobalState>: Send + Sync + 'static {
    fn menu(&self, ctx: BuildCtxHandle<S>, view: ViewHandle<S>) -> TrayMenu;
}

impl<S, F> TrayMenuBuilder<S> for F
where
    S: GlobalState,
    F: Fn(BuildCtxHandle<S>, ViewHandle<S>) -> TrayMenu + Send + Sync + 'static,
{
    fn menu(&self, ctx: BuildCtxHandle<S>, view: ViewHandle<S>) -> TrayMenu {
        self(ctx, view)
    }
}

pub struct TrayConfig<S: GlobalState> {
    pub icon: TrayIconSource,
    pub tooltip: Option<String>,
    pub title: Option<String>,
    pub icon_is_template: bool,
    pub close_behavior: WindowCloseBehavior,
    pub minimize_behavior: WindowMinimizeBehavior,
    pub activate_behavior: TrayActivateBehavior,
    pub app_switcher_policy: TrayAppSwitcherPolicy,
    pub menu_on_left_click: bool,
    pub menu_on_right_click: bool,
    pub include_default_quit: bool,
    pub menu: Option<Arc<dyn TrayMenuBuilder<S>>>,
}

impl<S: GlobalState> Clone for TrayConfig<S> {
    fn clone(&self) -> Self {
        Self {
            icon: self.icon.clone(),
            tooltip: self.tooltip.clone(),
            title: self.title.clone(),
            icon_is_template: self.icon_is_template,
            close_behavior: self.close_behavior,
            minimize_behavior: self.minimize_behavior,
            activate_behavior: self.activate_behavior,
            app_switcher_policy: self.app_switcher_policy,
            menu_on_left_click: self.menu_on_left_click,
            menu_on_right_click: self.menu_on_right_click,
            include_default_quit: self.include_default_quit,
            menu: self.menu.clone(),
        }
    }
}

impl<S: GlobalState> TrayConfig<S> {
    pub fn new(icon: TrayIconSource) -> Self {
        Self {
            icon,
            tooltip: None,
            title: None,
            icon_is_template: false,
            close_behavior: WindowCloseBehavior::Exit,
            minimize_behavior: WindowMinimizeBehavior::Minimize,
            activate_behavior: TrayActivateBehavior::ToggleMainWindow,
            app_switcher_policy: TrayAppSwitcherPolicy::Hidden,
            menu_on_left_click: false,
            menu_on_right_click: true,
            include_default_quit: true,
            menu: None,
        }
    }

    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn icon_template(mut self, icon_is_template: bool) -> Self {
        self.icon_is_template = icon_is_template;
        self
    }

    pub fn close_behavior(mut self, behavior: WindowCloseBehavior) -> Self {
        self.close_behavior = behavior;
        self
    }

    pub fn minimize_behavior(mut self, behavior: WindowMinimizeBehavior) -> Self {
        self.minimize_behavior = behavior;
        self
    }

    pub fn activate_behavior(mut self, behavior: TrayActivateBehavior) -> Self {
        self.activate_behavior = behavior;
        self
    }

    pub fn app_switcher_policy(mut self, policy: TrayAppSwitcherPolicy) -> Self {
        self.app_switcher_policy = policy;
        self
    }

    pub fn menu_on_left_click(mut self, enabled: bool) -> Self {
        self.menu_on_left_click = enabled;
        self
    }

    pub fn menu_on_right_click(mut self, enabled: bool) -> Self {
        self.menu_on_right_click = enabled;
        self
    }

    pub fn include_default_quit(mut self, include: bool) -> Self {
        self.include_default_quit = include;
        self
    }

    pub fn menu<M>(mut self, menu: M) -> Self
    where
        M: TrayMenuBuilder<S>,
    {
        self.menu = Some(Arc::new(menu));
        self
    }
}

pub(crate) enum TrayRuntimeEvent {
    TrayIcon(TrayIconEvent),
    Menu(MenuEvent),
}

pub(crate) enum NativeMenuEvent {
    Tray(TrayRuntimeEvent),
    Application(MenuEvent),
}

/// One native event source, with separate delivery ownership for tray events
/// (primary window) and application menu actions (currently active window).
pub(crate) struct NativeMenuEvents {
    receiver: std::sync::mpsc::Receiver<NativeMenuEvent>,
    pending: Vec<NativeMenuEvent>,
}

impl NativeMenuEvents {
    pub(crate) fn for_window(&mut self, primary: bool, active: bool) -> Vec<NativeMenuEvent> {
        if !primary && !active {
            return Vec::new();
        }
        self.pending.extend(self.receiver.try_iter());
        self.pending
            .extract_if(.., |event| match event {
                NativeMenuEvent::Tray(_) => primary,
                NativeMenuEvent::Application(_) => active,
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TrayEventOutcome {
    pub(crate) redraw: bool,
    pub(crate) quit: bool,
}

pub(crate) struct ActiveTray<S: GlobalState> {
    config: TrayConfig<S>,
    _tray_icon: TrayIcon,
    _menu: Menu,
    tray_menu: TrayMenu,
}

impl<S: GlobalState> ActiveTray<S> {
    pub(crate) fn close_behavior(&self) -> WindowCloseBehavior {
        self.config.close_behavior
    }

    pub(crate) fn minimize_behavior(&self) -> WindowMinimizeBehavior {
        self.config.minimize_behavior
    }

    pub(crate) fn app_switcher_policy(&self) -> TrayAppSwitcherPolicy {
        self.config.app_switcher_policy
    }

    pub(crate) fn build(config: TrayConfig<S>) -> Result<Self> {
        initialise_native_tray_runtime()?;
        let icon = load_icon(&config.icon)?;
        let tray_menu = fallback_tray_menu(&config);
        let menu = native_menu_from_tray_menu(&tray_menu)?;
        let mut builder = TrayIconBuilder::new()
            .with_icon(icon)
            .with_menu(Box::new(menu.clone()))
            .with_icon_as_template(config.icon_is_template)
            .with_menu_on_left_click(config.menu_on_left_click)
            .with_menu_on_right_click(config.menu_on_right_click);
        if let Some(tooltip) = &config.tooltip {
            builder = builder.with_tooltip(tooltip);
        }
        if let Some(title) = &config.title {
            builder = builder.with_title(title);
        }
        let tray_icon = builder
            .build()
            .context("failed to create Fission tray icon")?;
        Ok(Self {
            config,
            _tray_icon: tray_icon,
            _menu: menu,
            tray_menu,
        })
    }

    pub(crate) fn refresh_menu(
        &mut self,
        runtime: &Runtime,
        env: &Env,
        pipeline: &Pipeline,
    ) -> Result<ActionRegistry<S>> {
        let (tray_menu, registry) = build_tray_menu(&self.config, runtime, env, pipeline)?;
        refresh_native_menu(&mut self.tray_menu, tray_menu, |next| {
            let menu = native_menu_from_tray_menu(next)?;
            self._tray_icon.set_menu(Some(Box::new(menu.clone())));
            self._menu = menu;
            Ok(())
        })?;
        Ok(registry)
    }

    pub(crate) fn handle_event(
        &self,
        event: TrayRuntimeEvent,
        window: &Window,
        runtime: &mut Runtime,
    ) -> Result<TrayEventOutcome> {
        match event {
            TrayRuntimeEvent::TrayIcon(event) => {
                if should_activate_from_tray_event(&event) {
                    apply_activate_behavior(
                        self.config.activate_behavior,
                        self.config.app_switcher_policy,
                        window,
                    );
                }
                Ok(TrayEventOutcome::default())
            }
            TrayRuntimeEvent::Menu(event) => {
                let Some(action) = self
                    .tray_menu
                    .action_for_native_id(event.id.as_ref())
                    .cloned()
                else {
                    return Ok(TrayEventOutcome::default());
                };
                match action {
                    TrayMenuAction::Host(action) => {
                        if action == TrayHostAction::QuitApp {
                            return Ok(TrayEventOutcome {
                                redraw: false,
                                quit: true,
                            });
                        }
                        apply_host_action(action, self.config.app_switcher_policy, window);
                        Ok(TrayEventOutcome::default())
                    }
                    TrayMenuAction::App(action) => {
                        runtime.dispatch(action, WidgetId::from_u128(0))?;
                        Ok(TrayEventOutcome {
                            redraw: true,
                            quit: false,
                        })
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn initialise_native_tray_runtime() -> Result<()> {
    gtk::init().context("failed to initialise GTK for the Fission tray")
}

#[cfg(not(target_os = "linux"))]
fn initialise_native_tray_runtime() -> Result<()> {
    Ok(())
}

pub(crate) fn install_event_forwarders(
    proxy: EventLoopProxy<TestEvent>,
    has_tray: bool,
    has_application_menu: bool,
) -> NativeMenuEvents {
    let (tx, rx) = std::sync::mpsc::channel();
    let proxy = Arc::new(std::sync::Mutex::new(proxy));
    let tray_tx = tx.clone();
    let tray_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if has_tray {
            let _ = tray_tx.send(NativeMenuEvent::Tray(TrayRuntimeEvent::TrayIcon(event)));
            if let Ok(proxy) = tray_proxy.lock() {
                crate::send_wake_event(&proxy);
            }
        }
    }));
    let menu_tx = tx;
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let event = if event.id.as_ref().starts_with(TRAY_MENU_ITEM_PREFIX) {
            if !has_tray {
                return;
            }
            NativeMenuEvent::Tray(TrayRuntimeEvent::Menu(event))
        } else if has_application_menu {
            NativeMenuEvent::Application(event)
        } else {
            return;
        };
        let _ = menu_tx.send(event);
        if let Ok(proxy) = proxy.lock() {
            crate::send_wake_event(&proxy);
        }
    }));
    NativeMenuEvents {
        receiver: rx,
        pending: Vec::new(),
    }
}

pub(crate) fn hide_window_to_tray(window: &Window, policy: TrayAppSwitcherPolicy) {
    window.set_visible(false);
    apply_runtime_app_switcher_policy(window, policy, false);
}

pub(crate) fn show_window_from_tray(window: &Window, policy: TrayAppSwitcherPolicy) {
    apply_runtime_app_switcher_policy(window, policy, true);
    window.set_visible(true);
    window.set_minimized(false);
    window.focus_window();
}

/// Claims a coalesced reopen request for the primary window only. Read native
/// state lazily: a secondary must not consume the request or touch AppKit.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn take_main_window_reopen(
    pending: &std::sync::atomic::AtomicBool,
    primary: bool,
    closing: bool,
    read_window: impl FnOnce() -> Option<(TrayAppSwitcherPolicy, Option<bool>, Option<bool>)>,
) -> Option<TrayAppSwitcherPolicy> {
    if !primary || !pending.swap(false, std::sync::atomic::Ordering::Relaxed) || closing {
        return None;
    }
    let (policy, visible, minimized) = read_window()?;
    (visible == Some(false) || minimized == Some(true)).then_some(policy)
}

pub(crate) fn apply_host_action(
    action: TrayHostAction,
    policy: TrayAppSwitcherPolicy,
    window: &Window,
) {
    match action {
        TrayHostAction::ShowMainWindow => show_window_from_tray(window, policy),
        TrayHostAction::HideMainWindow => hide_window_to_tray(window, policy),
        TrayHostAction::ToggleMainWindow => {
            if window.is_visible().unwrap_or(true) {
                hide_window_to_tray(window, policy);
            } else {
                show_window_from_tray(window, policy);
            }
        }
        TrayHostAction::QuitApp => {
            // The event loop owns actual process exit; this variant is handled by caller.
        }
    }
}

pub(crate) fn apply_activate_behavior(
    behavior: TrayActivateBehavior,
    policy: TrayAppSwitcherPolicy,
    window: &Window,
) {
    match behavior {
        TrayActivateBehavior::None => {}
        TrayActivateBehavior::ShowMainWindow => show_window_from_tray(window, policy),
        TrayActivateBehavior::ToggleMainWindow => {
            apply_host_action(TrayHostAction::ToggleMainWindow, policy, window)
        }
    }
}

pub(crate) fn should_skip_taskbar(policy: TrayAppSwitcherPolicy, visible: bool) -> bool {
    match policy {
        TrayAppSwitcherPolicy::Hidden => true,
        TrayAppSwitcherPolicy::Visible => false,
        TrayAppSwitcherPolicy::HiddenWhenWindowHidden => !visible,
    }
}

pub(crate) fn macos_starts_as_accessory(policy: TrayAppSwitcherPolicy) -> bool {
    matches!(policy, TrayAppSwitcherPolicy::Hidden)
}

#[cfg(target_os = "windows")]
fn apply_runtime_app_switcher_policy(
    window: &Window,
    policy: TrayAppSwitcherPolicy,
    visible: bool,
) {
    use winit::platform::windows::WindowExtWindows;

    window.set_skip_taskbar(should_skip_taskbar(policy, visible));
}

#[cfg(target_os = "macos")]
fn apply_runtime_app_switcher_policy(
    _window: &Window,
    policy: TrayAppSwitcherPolicy,
    visible: bool,
) {
    use cocoa::appkit::{NSApp, NSApplication, NSApplicationActivationPolicy};

    let activation_policy = if should_skip_taskbar(policy, visible) {
        NSApplicationActivationPolicy::NSApplicationActivationPolicyAccessory
    } else {
        NSApplicationActivationPolicy::NSApplicationActivationPolicyRegular
    };
    unsafe {
        NSApp().setActivationPolicy_(activation_policy);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn apply_runtime_app_switcher_policy(
    _window: &Window,
    _policy: TrayAppSwitcherPolicy,
    _visible: bool,
) {
}

fn should_activate_from_tray_event(event: &TrayIconEvent) -> bool {
    matches!(
        event,
        TrayIconEvent::Click {
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        }
    )
}

fn build_tray_menu<S: GlobalState>(
    config: &TrayConfig<S>,
    runtime: &Runtime,
    env: &Env,
    pipeline: &Pipeline,
) -> Result<(TrayMenu, ActionRegistry<S>)> {
    let mut ctx = BuildCtx::new();
    let tray_menu = if let Some(menu_widget) = &config.menu {
        let state = runtime
            .get_global_state::<S>()
            .context("tray menu requested before app state was available")?;
        let view = View::new(
            state,
            &runtime.runtime_state,
            env,
            pipeline.last_snapshot.as_ref(),
        );
        fission_core::build::enter(&mut ctx, &view, || {
            let (ctx, view) = fission_core::build::current::<S>();
            menu_widget.menu(ctx, view)
        })
    } else {
        TrayMenu::new()
    };
    let tray_menu = if config.include_default_quit {
        tray_menu.with_default_quit()
    } else {
        tray_menu
    };
    Ok((tray_menu, ctx.registry))
}

fn fallback_tray_menu<S: GlobalState>(config: &TrayConfig<S>) -> TrayMenu {
    let tray_menu = TrayMenu::new();
    if config.include_default_quit {
        tray_menu.with_default_quit()
    } else {
        tray_menu
    }
}

fn refresh_native_menu(
    current: &mut TrayMenu,
    next: TrayMenu,
    replace_menu: impl FnOnce(&TrayMenu) -> Result<()>,
) -> Result<()> {
    // Replacing an open native menu closes it. Keep the menu for action-only
    // changes, but dispatch against the latest menu description on every build.
    if !current.same_presentation(&next) {
        replace_menu(&next)?;
    }
    *current = next;
    Ok(())
}

fn native_menu_from_tray_menu(tray_menu: &TrayMenu) -> Result<Menu> {
    let menu = Menu::new();

    for (idx, entry) in tray_menu.entries().iter().enumerate() {
        match entry {
            TrayMenuEntry::Separator => {
                menu.append(&PredefinedMenuItem::separator())?;
            }
            TrayMenuEntry::Item(item) => {
                let native_item = MenuItemBuilder::new()
                    .id(MenuId::new(format!("{TRAY_MENU_ITEM_PREFIX}{idx}")))
                    .text(&item.label)
                    .enabled(item.enabled)
                    .build();
                menu.append(&native_item)?;
            }
        }
    }
    Ok(menu)
}

fn load_icon(source: &TrayIconSource) -> Result<Icon> {
    match source {
        TrayIconSource::Rgba {
            rgba,
            width,
            height,
        } => Icon::from_rgba(rgba.clone(), *width, *height)
            .map_err(|error| anyhow::anyhow!("invalid tray icon RGBA data: {error}")),
        TrayIconSource::PngBytes(bytes) => icon_from_image(image::load_from_memory(bytes)?),
        TrayIconSource::Path(path) => icon_from_path(path),
    }
}

fn icon_from_path(path: &Path) -> Result<Icon> {
    let image = image::open(path)
        .with_context(|| format!("failed to read tray icon image {}", path.display()))?;
    icon_from_image(image)
}

fn icon_from_image(image: image::DynamicImage) -> Result<Icon> {
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Icon::from_rgba(rgba.into_raw(), width, height)
        .map_err(|error| anyhow::anyhow!("invalid tray icon image: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::{Action, ActionId};
    use serde::{Deserialize, Serialize};

    #[test]
    fn only_a_live_main_window_consumes_and_can_act_on_a_reopen_request() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let pending = AtomicBool::new(true);
        assert_eq!(
            take_main_window_reopen(&pending, false, false, || panic!("secondary read")),
            None,
        );
        assert!(pending.load(Ordering::Relaxed));
        assert_eq!(
            take_main_window_reopen(&pending, true, true, || panic!("closing window read")),
            None,
        );
        assert!(!pending.load(Ordering::Relaxed));
        assert_eq!(
            take_main_window_reopen(&pending, true, false, || panic!("unsolicited read")),
            None,
        );

        pending.store(true, Ordering::Relaxed);
        assert_eq!(
            take_main_window_reopen(&pending, true, false, || None),
            None
        );
        assert!(!pending.load(Ordering::Relaxed));

        let policy = TrayAppSwitcherPolicy::Visible;
        for (visible, minimized, expected) in [
            (Some(false), Some(false), Some(policy)),
            (Some(true), Some(true), Some(policy)),
            (Some(true), Some(false), None),
            (None, None, None),
        ] {
            pending.store(true, Ordering::Relaxed);
            assert_eq!(
                take_main_window_reopen(&pending, true, false, || Some((
                    policy, visible, minimized,
                ))),
                expected,
            );
            assert!(!pending.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn tray_and_application_menu_events_go_to_their_owning_windows() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut events = NativeMenuEvents {
            receiver,
            pending: Vec::new(),
        };
        let tray = || {
            NativeMenuEvent::Tray(TrayRuntimeEvent::Menu(MenuEvent {
                id: MenuId::new(format!("{TRAY_MENU_ITEM_PREFIX}0")),
            }))
        };
        let app = || {
            NativeMenuEvent::Application(MenuEvent {
                id: MenuId::new("application-menu.about"),
            })
        };

        assert!(sender.send(tray()).is_ok());
        assert!(sender.send(app()).is_ok());
        assert!(events.for_window(false, false).is_empty());
        // A foreground secondary window consumes the application menu action
        // but cannot steal "show main window" from the primary.
        assert!(matches!(
            events.for_window(false, true).as_slice(),
            [NativeMenuEvent::Application(_)]
        ));
        assert!(matches!(
            events.for_window(true, false).as_slice(),
            [NativeMenuEvent::Tray(_)]
        ));
        assert!(events.for_window(true, true).is_empty());

        assert!(sender.send(app()).is_ok());
        assert!(sender.send(tray()).is_ok());
        assert!(matches!(
            events.for_window(true, true).as_slice(),
            [NativeMenuEvent::Application(_), NativeMenuEvent::Tray(_)]
        ));
    }

    #[derive(Default, Debug)]
    struct TrayTestState {
        refreshes: u32,
    }

    impl GlobalState for TrayTestState {}

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct RefreshTray;

    impl Action for RefreshTray {
        fn static_id() -> ActionId {
            ActionId::from_name("fission.shell.tray.tests.RefreshTray")
        }
    }

    fn refresh_tray(
        state: &mut TrayTestState,
        _action: RefreshTray,
        _ctx: &mut fission_core::ReducerContext<'_, '_, '_, TrayTestState>,
    ) {
        state.refreshes += 1;
    }

    struct DynamicTrayMenu;

    impl TrayMenuBuilder<TrayTestState> for DynamicTrayMenu {
        fn menu(
            &self,
            ctx: BuildCtxHandle<TrayTestState>,
            view: ViewHandle<TrayTestState>,
        ) -> TrayMenu {
            let refresh = ctx.bind(RefreshTray, refresh_tray as fission_core::Handler<_, _>);
            TrayMenu::new().item(
                format!("Refresh {}", view.state().refreshes),
                TrayMenuAction::app(refresh),
            )
        }
    }

    #[test]
    fn action_only_refresh_preserves_the_native_tray_menu() {
        let mut current = TrayMenu::new()
            .item(
                "Window",
                TrayMenuAction::host(TrayHostAction::ShowMainWindow),
            )
            .separator()
            .disabled_item("Exit", TrayMenuAction::host(TrayHostAction::QuitApp));
        let next = TrayMenu::new()
            .item(
                "Window",
                TrayMenuAction::host(TrayHostAction::HideMainWindow),
            )
            .separator()
            .disabled_item("Exit", TrayMenuAction::host(TrayHostAction::QuitApp));

        refresh_native_menu(&mut current, next, |_| panic!("menu should stay open")).unwrap();

        assert_eq!(
            current.action_for_native_id("fission-tray-menu-0"),
            Some(&TrayMenuAction::host(TrayHostAction::HideMainWindow))
        );
        assert_eq!(current.action_for_native_id("fission-tray-menu-1"), None);
        assert_eq!(current.action_for_native_id("fission-tray-menu-2"), None);
        assert_eq!(
            current.action_for_native_id("fission-application-menu-0"),
            None
        );
    }

    #[test]
    fn presentation_changes_replace_the_native_tray_menu() {
        let open = TrayMenuAction::host(TrayHostAction::ShowMainWindow);
        let mut current = TrayMenu::new().item("Open", open.clone());
        let mut replacements = 0;
        for next in [
            TrayMenu::new().item("Show", open.clone()),
            TrayMenu::new().disabled_item("Show", open.clone()),
            TrayMenu::new().separator().disabled_item("Show", open),
        ] {
            refresh_native_menu(&mut current, next, |_| {
                replacements += 1;
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(replacements, 3);
    }

    #[test]
    fn default_quit_is_added_after_custom_items() {
        let menu = TrayMenu::new()
            .item("Open", TrayMenuAction::host(TrayHostAction::ShowMainWindow))
            .with_default_quit();
        assert_eq!(menu.entries().len(), 3);
        assert!(matches!(menu.entries()[1], TrayMenuEntry::Separator));
        let TrayMenuEntry::Item(item) = &menu.entries()[2] else {
            panic!("expected quit item");
        };
        assert_eq!(item.label, "Exit");
        assert_eq!(item.action, TrayMenuAction::host(TrayHostAction::QuitApp));
    }

    #[test]
    fn default_quit_is_the_only_entry_when_no_custom_menu_exists() {
        let menu = TrayMenu::new().with_default_quit();
        assert_eq!(menu.entries().len(), 1);
        let TrayMenuEntry::Item(item) = &menu.entries()[0] else {
            panic!("expected quit item");
        };
        assert_eq!(item.label, "Exit");
        assert_eq!(item.action, TrayMenuAction::host(TrayHostAction::QuitApp));
    }

    #[test]
    fn app_switcher_policy_maps_to_taskbar_skip_state() {
        assert!(should_skip_taskbar(TrayAppSwitcherPolicy::Hidden, true));
        assert!(should_skip_taskbar(TrayAppSwitcherPolicy::Hidden, false));
        assert!(!should_skip_taskbar(TrayAppSwitcherPolicy::Visible, true));
        assert!(!should_skip_taskbar(TrayAppSwitcherPolicy::Visible, false));
        assert!(!should_skip_taskbar(
            TrayAppSwitcherPolicy::HiddenWhenWindowHidden,
            true,
        ));
        assert!(should_skip_taskbar(
            TrayAppSwitcherPolicy::HiddenWhenWindowHidden,
            false,
        ));
    }

    #[test]
    fn tray_config_defaults_to_hidden_app_switcher_policy() {
        let config =
            TrayConfig::<TrayTestState>::new(TrayIconSource::rgba(vec![255, 255, 255, 255], 1, 1));

        assert_eq!(config.app_switcher_policy, TrayAppSwitcherPolicy::Hidden);
        assert_eq!(config.minimize_behavior, WindowMinimizeBehavior::Minimize);
    }

    #[test]
    fn tray_config_builder_sets_desktop_policy_and_click_behavior() {
        let config =
            TrayConfig::<TrayTestState>::new(TrayIconSource::rgba(vec![255, 255, 255, 255], 1, 1))
                .tooltip("Fission")
                .title("Running")
                .icon_template(true)
                .close_behavior(WindowCloseBehavior::HideToTray)
                .minimize_behavior(WindowMinimizeBehavior::HideToTray)
                .activate_behavior(TrayActivateBehavior::ShowMainWindow)
                .app_switcher_policy(TrayAppSwitcherPolicy::Visible)
                .menu_on_left_click(true)
                .menu_on_right_click(false)
                .include_default_quit(false);

        assert_eq!(config.tooltip.as_deref(), Some("Fission"));
        assert_eq!(config.title.as_deref(), Some("Running"));
        assert!(config.icon_is_template);
        assert_eq!(config.close_behavior, WindowCloseBehavior::HideToTray);
        assert_eq!(config.minimize_behavior, WindowMinimizeBehavior::HideToTray);
        assert_eq!(
            config.activate_behavior,
            TrayActivateBehavior::ShowMainWindow
        );
        assert_eq!(config.app_switcher_policy, TrayAppSwitcherPolicy::Visible);
        assert!(config.menu_on_left_click);
        assert!(!config.menu_on_right_click);
        assert!(!config.include_default_quit);
    }

    #[test]
    fn tray_menu_preserves_host_and_app_actions() {
        let app_action = TrayMenuAction::app(RefreshTray.into());
        let menu = TrayMenu::new()
            .item("Show", TrayMenuAction::host(TrayHostAction::ShowMainWindow))
            .separator()
            .disabled_item("Refresh", app_action.clone());

        assert_eq!(menu.entries().len(), 3);
        let TrayMenuEntry::Item(show) = &menu.entries()[0] else {
            panic!("expected show item");
        };
        assert_eq!(show.label, "Show");
        assert!(show.enabled);
        assert_eq!(
            show.action,
            TrayMenuAction::host(TrayHostAction::ShowMainWindow)
        );
        assert!(matches!(menu.entries()[1], TrayMenuEntry::Separator));
        let TrayMenuEntry::Item(refresh) = &menu.entries()[2] else {
            panic!("expected refresh item");
        };
        assert_eq!(refresh.label, "Refresh");
        assert!(!refresh.enabled);
        assert_eq!(refresh.action, app_action);
    }

    #[test]
    fn tray_menu_widget_build_returns_frame_registry_for_app_actions() {
        let mut runtime = Runtime::default();
        runtime
            .add_global_state(Box::new(TrayTestState::default()))
            .unwrap();
        let config =
            TrayConfig::<TrayTestState>::new(TrayIconSource::rgba(vec![255, 255, 255, 255], 1, 1))
                .include_default_quit(false)
                .menu(DynamicTrayMenu);
        let env = Env::default();
        let pipeline = Pipeline::new();

        let (menu, registry) = build_tray_menu(&config, &runtime, &env, &pipeline).unwrap();
        assert_eq!(menu.entries().len(), 1);
        let TrayMenuEntry::Item(item) = &menu.entries()[0] else {
            panic!("expected refresh item");
        };
        assert_eq!(item.label, "Refresh 0");
        let TrayMenuAction::App(action) = item.action.clone() else {
            panic!("expected app action");
        };

        runtime.clear_reducers();
        runtime
            .dispatch(action.clone(), WidgetId::from_u128(0))
            .unwrap();
        assert_eq!(
            runtime
                .get_global_state::<TrayTestState>()
                .unwrap()
                .refreshes,
            0
        );
        runtime.absorb_registry(registry);
        runtime.dispatch(action, WidgetId::from_u128(0)).unwrap();
        assert_eq!(
            runtime
                .get_global_state::<TrayTestState>()
                .unwrap()
                .refreshes,
            1
        );
    }

    #[test]
    fn rgba_icon_source_validates_buffer_size() {
        assert!(load_icon(&TrayIconSource::rgba(vec![0, 0, 0, 255], 1, 1)).is_ok());
        assert!(load_icon(&TrayIconSource::rgba(vec![0, 0, 0], 1, 1)).is_err());
    }

    #[test]
    fn click_activation_only_uses_left_button_release() {
        let rect = tray_icon::Rect::default();
        let pos = tray_icon::dpi::PhysicalPosition::new(10.0, 20.0);
        assert!(should_activate_from_tray_event(&TrayIconEvent::Click {
            id: tray_icon::TrayIconId::new("tray"),
            position: pos,
            rect,
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
        }));
        assert!(!should_activate_from_tray_event(&TrayIconEvent::Click {
            id: tray_icon::TrayIconId::new("tray"),
            position: pos,
            rect,
            button: tray_icon::MouseButton::Right,
            button_state: tray_icon::MouseButtonState::Up,
        }));
        assert!(!should_activate_from_tray_event(&TrayIconEvent::Click {
            id: tray_icon::TrayIconId::new("tray"),
            position: pos,
            rect,
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Down,
        }));
    }
}
