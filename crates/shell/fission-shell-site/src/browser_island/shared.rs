use super::{
    ActionEnvelope, BrowserIslandApp, BrowserIslandDomCommand, GlobalState, Widget, WidgetId,
};
use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::marker::PhantomData;

/// A typed, document-local value shared by independent browser islands.
///
/// Declare the same constant in the publishing and subscribing artifacts.
/// The last published value is replayed to late mounts. This isn't durable
/// storage: don't use it as the source of truth for an order or for secrets.
#[derive(Debug)]
pub struct BrowserIslandState<T> {
    key: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> Copy for BrowserIslandState<T> {}

impl<T> Clone for BrowserIslandState<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> BrowserIslandState<T> {
    /// Use a stable, namespaced key such as `cart.count.v1`.
    pub const fn new(key: &'static str) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }

    /// Dispatch this command with `ctx.effects.capability(BROWSER_ISLAND_DOM, command)`.
    /// Carry JSON as text to avoid rounding large integer IDs in JavaScript.
    pub fn set(self, value: &T) -> serde_json::Result<BrowserIslandDomCommand>
    where
        T: Serialize,
    {
        Ok(BrowserIslandDomCommand::SharedState {
            key: self.key.into(),
            value: Some(serde_json::to_string(value)?),
        })
    }

    /// Notify current and future subscribers that the value was removed.
    pub fn clear(self) -> BrowserIslandDomCommand {
        BrowserIslandDomCommand::SharedState {
            key: self.key.into(),
            value: None,
        }
    }
}

pub(super) type Subscription = Box<dyn Fn(Option<&str>) -> serde_json::Result<ActionEnvelope>>;

impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    /// Turn publications into normal reducer actions. Untouched keys leave
    /// the initial state alone. An explicit clear dispatches `None`.
    pub fn with_shared_state<T: DeserializeOwned, A: Into<ActionEnvelope>>(
        mut self,
        state: BrowserIslandState<T>,
        action: impl Fn(Option<T>) -> A + 'static,
    ) -> Self {
        self.shared_state.insert(
            state.key,
            Box::new(move |value| Ok(action(value.map(serde_json::from_str).transpose()?).into())),
        );
        self
    }

    pub(super) fn receive_state(&mut self, message: &Value) -> Result<bool> {
        let key = message["key"]
            .as_str()
            .context("missing shared state key")?;
        let Some(subscriber) = self.shared_state.get(key) else {
            return Ok(false);
        };
        let value = match message.get("value") {
            Some(Value::String(value)) => Some(value.as_str()),
            Some(Value::Null) => None,
            _ => anyhow::bail!("invalid state update for {key}"),
        };
        let action = subscriber(value).with_context(|| format!("invalid state for {key}"))?;
        self.runtime.dispatch(action, WidgetId::from_u128(0))?;
        Ok(true)
    }
}
