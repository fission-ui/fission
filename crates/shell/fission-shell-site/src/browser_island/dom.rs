use fission_core::{Action, ActionId, CapabilityType, OperationCapability};
use serde::{Deserialize, Serialize};

/// DOM events explicitly subscribed to by an island. The bridge sends these
/// to the island's reducer; it does not install page-wide app-specific handlers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BrowserIslandEvent {
    History {
        path: String,
        query: String,
        fragment: String,
    },
    Visibility {
        hidden: bool,
    },
    Key {
        target: String,
        key: String,
    },
    /// An activation point normalized to the subscribed element's bounds.
    Point {
        target: String,
        x: f64,
        y: f64,
    },
    Swipe {
        target: String,
        dx: f64,
        dy: f64,
    },
    Pinch {
        target: String,
        scale: f64,
        x: f64,
        y: f64,
    },
    DialogClosed {
        target: String,
    },
    /// An embedded browser provider emitted a JSON message from its host.
    HostMessage {
        target: String,
        topic: String,
        detail: serde_json::Value,
    },
}

impl Action for BrowserIslandEvent {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.browser_island.event")
    }
}

/// An event subscription scoped to a semantic region owned by the island.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BrowserIslandBinding {
    History,
    Visibility,
    /// Only these unmodified keys are consumed. Editable controls keep their
    /// native keyboard behaviour.
    Key {
        target: String,
        keys: Vec<String>,
    },
    Point {
        target: String,
    },
    Swipe {
        target: String,
    },
    Pinch {
        target: String,
    },
    DialogClosed {
        target: String,
    },
    HostMessage {
        target: String,
        topic: String,
    },
}

impl BrowserIslandBinding {
    pub(super) fn accepts(&self, event: &BrowserIslandEvent) -> bool {
        match (self, event) {
            (Self::History, BrowserIslandEvent::History { .. }) => true,
            (Self::Visibility, BrowserIslandEvent::Visibility { .. }) => true,
            (
                Self::Key { target, keys },
                BrowserIslandEvent::Key {
                    target: actual,
                    key,
                },
            ) => target == actual && keys.contains(key),
            (Self::Point { target }, BrowserIslandEvent::Point { target: actual, .. })
            | (Self::Swipe { target }, BrowserIslandEvent::Swipe { target: actual, .. })
            | (Self::Pinch { target }, BrowserIslandEvent::Pinch { target: actual, .. })
            | (
                Self::DialogClosed { target },
                BrowserIslandEvent::DialogClosed { target: actual },
            ) => target == actual,
            (
                Self::HostMessage { target, topic },
                BrowserIslandEvent::HostMessage {
                    target: actual,
                    topic: actual_topic,
                    ..
                },
            ) => target == actual && topic == actual_topic,
            _ => false,
        }
    }
}

/// A browser operation scoped to the current island. The command runs after
/// the island's HTML patch has been applied.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BrowserIslandDomCommand {
    /// Use [`super::BrowserIslandState`] for typed publication and removal.
    SharedState {
        key: String,
        value: Option<String>,
    },
    Focus {
        target: String,
    },
    Reveal {
        target: String,
        nearest: bool,
    },
    ShowModal {
        target: String,
    },
    CloseModal {
        target: String,
    },
    /// Scroll a zoom panel to a normalized point within its content.
    ScrollToPoint {
        target: String,
        x: f64,
        y: f64,
    },
    /// Update the current document URL without a full navigation. May only
    /// change the query and fragment of the current same-origin path.
    History {
        url: String,
        replace: bool,
    },
    /// Delivers a namespaced DOM CustomEvent to an embedded provider.
    NotifyHost {
        target: String,
        topic: String,
        detail: serde_json::Value,
    },
}

/// Browser provider for island-scoped native DOM commands.
pub struct BrowserIslandDom;

impl OperationCapability for BrowserIslandDom {
    type Request = BrowserIslandDomCommand;
    type Ok = ();
    type Err = BrowserIslandDomError;
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserIslandDomError {
    pub message: String,
}

pub const BROWSER_ISLAND_DOM: CapabilityType<BrowserIslandDom> =
    CapabilityType::new("fission.browser_island.dom");
