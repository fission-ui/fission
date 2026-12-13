//! Desktop window operations requested through the normal host-effect boundary.

use crate::{Action, ActionId, CapabilityType, OperationCapability};
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

/// A command for the desktop window that issued the operation.
///
/// Emit with `ctx.effects.capability(WINDOW_CONTROL, command).dispatch()` from a
/// reducer. Moving the window requires a native pointer press and is provided by
/// [`crate::ui::WindowDragRegion`] instead of an asynchronous command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCommand {
    /// Creates a new native window using the shell's registered state/root factory.
    Create,
    Minimize,
    Maximize,
    /// Leaves maximization; restoring a minimized Wayland window belongs to its compositor.
    Restore,
    /// Closes the requesting window using its native close policy, including tray apps.
    /// While a cancellable close request is pending, this explicitly accepts
    /// that request and closes instead of hiding the window to the tray.
    Close,
    /// Resolves a close request previously delivered to this window's reducer.
    /// Omit a response while saving or prompting to defer the request.
    ResolveCloseRequest {
        request_id: u64,
        decision: WindowCloseRequestDecision,
    },
}

/// Origin of an opt-in native window close request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCloseRequestSource {
    /// The user used the window's native close control or platform equivalent.
    TitleBar,
    /// The user chose Quit from the application's tray menu.
    TrayQuit,
}

/// App decision for a pending native window close request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCloseRequestDecision {
    /// Approve this window's close, bypassing hide-to-tray. Tray Quit waits
    /// for all participating windows before exiting the application.
    Accept,
    /// Keep the requesting window open. On tray Quit, cancel the entire quit.
    Cancel,
}

/// A cancellable close request delivered to the reducer of the requesting window.
/// The request ID is scoped to the owning window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowCloseRequested {
    pub request_id: u64,
    pub source: WindowCloseRequestSource,
}

impl Action for WindowCloseRequested {
    fn static_id() -> ActionId {
        lazy_static! {
            static ref WINDOW_CLOSE_REQUESTED_ACTION_ID: ActionId =
                ActionId::from_name("fission_core::WindowCloseRequested");
        }
        *WINDOW_CLOSE_REQUESTED_ACTION_ID
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowControlError {
    /// The current shell does not host a desktop window.
    Unsupported,
    /// The window's event loop has stopped.
    Unavailable,
    /// The close request is no longer pending or belongs to another window.
    UnknownCloseRequest,
}

pub struct WindowControlCapability;

impl OperationCapability for WindowControlCapability {
    type Request = WindowCommand;
    type Ok = ();
    type Err = WindowControlError;
}

pub const WINDOW_CONTROL: CapabilityType<WindowControlCapability> =
    CapabilityType::new("fission.ui.window_control");

#[cfg(test)]
mod tests {
    use super::{
        WindowCloseRequestDecision, WindowCloseRequestSource, WindowCloseRequested, WindowCommand,
    };

    #[test]
    fn create_window_command_round_trips() {
        let encoded = serde_json::to_string(&WindowCommand::Create).expect("serialize command");
        assert_eq!(encoded, "\"Create\"");

        let decoded: WindowCommand = serde_json::from_str(&encoded).expect("deserialize command");
        assert_eq!(decoded, WindowCommand::Create);
    }

    #[test]
    fn close_request_and_resolution_round_trip() {
        let request = WindowCloseRequested {
            request_id: 7,
            source: WindowCloseRequestSource::TitleBar,
        };
        let encoded = serde_json::to_string(&request).expect("serialize close request");
        assert_eq!(
            serde_json::from_str::<WindowCloseRequested>(&encoded).unwrap(),
            request
        );

        let command = WindowCommand::ResolveCloseRequest {
            request_id: 7,
            decision: WindowCloseRequestDecision::Accept,
        };
        let encoded = serde_json::to_string(&command).expect("serialize close resolution");
        assert_eq!(
            serde_json::from_str::<WindowCommand>(&encoded).unwrap(),
            command
        );
    }
}
