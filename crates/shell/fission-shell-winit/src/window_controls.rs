use winit::window::Window;

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod desktop;
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub(crate) use desktop::{
    CloseEffect, CloseGroup, CreateWindowQueue, WindowContextMap, WindowControls, WindowDragState,
    WinitWindowContext,
};

#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
pub(crate) fn register_unsupported(registry: &mut fission_shell::async_host::AsyncRegistry) {
    registry.register_operation_capability(fission_core::WINDOW_CONTROL, |_, _| async {
        Err(fission_core::WindowControlError::Unsupported)
    });
}

#[cfg(feature = "tray")]
pub(crate) fn hide_to_tray<S: fission_core::GlobalState>(
    window: &Window,
    tray: Option<&crate::tray::ActiveTray<S>>,
) -> bool {
    if let Some(tray) =
        tray.filter(|tray| tray.close_behavior() == crate::tray::WindowCloseBehavior::HideToTray)
    {
        crate::tray::hide_window_to_tray(window, tray.app_switcher_policy());
        true
    } else {
        false
    }
}

#[cfg(not(feature = "tray"))]
pub(crate) fn hide_to_tray(_window: &Window) -> bool {
    false
}
