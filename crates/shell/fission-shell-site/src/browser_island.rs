use crate::{CssVariableMap, HtmlRenderOptions, StyleRegistry};
use anyhow::{anyhow, Context, Result};
use fission_core::authoring::BuildCtx;
use fission_core::authoring::LoweringContext;
use fission_core::registry::{VideoRegistration, WebRegistration};
use fission_core::ui::{Overlay, ZStack};
use fission_core::{
    ActionEnvelope, ActionId, ActionInput, CapabilityInvocationPayload, ClipboardError, Effect,
    EffectEnvelope, Env, GlobalState, LinkTarget, NavigationCommand, Runtime, RuntimeState,
    TextAffinity, TextEditCommand, TextEditSource, TextEditingValue, TextSelection, TextValuePhase,
    View, Widget, WidgetId, READ_CLIPBOARD_TEXT, WRITE_CLIPBOARD_TEXT,
};
use fission_ir::{semantics::ActionTrigger, CoreIR, Op, Semantics};
use fission_theme::{DesignMode, DesignSystem, Theme};
use serde_json::{json, Value};
use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;

mod async_host;
mod dom;
mod frame;
mod inbound;
mod providers;
mod routing;
mod shared;
mod video;
use async_host::{IslandAsyncHost, IslandEffects};
pub use dom::{
    BrowserIslandBinding, BrowserIslandDom, BrowserIslandDomCommand, BrowserIslandDomError,
    BrowserIslandEvent, BROWSER_ISLAND_DOM,
};
/// The same typed job, service and capability registry used by the Web shell.
pub use fission_shell::async_host::AsyncRegistry as BrowserIslandAsyncRegistry;
use routing::browser_navigation_messages;
pub use shared::BrowserIslandState;
pub use video::BrowserIslandVideoChanged;

thread_local! {
    static BROWSER_ISLANDS: RefCell<BTreeMap<String, Box<dyn Any>>> = RefCell::new(BTreeMap::new());
}

/// A focused browser-side Fission widget tree mounted into a server-rendered
/// page region.
///
/// Several islands can share a Wasm artifact. Each island keeps its own
/// state in browser memory, runs normal Fission
/// reducers for actions emitted by its widget tree, and returns renderer-owned
/// DOM patches to the server browser bridge. Plain-text clipboard operations
/// work in raw Wasm artifacts; module islands can also install an async host.
pub struct BrowserIslandApp<S, W>
where
    S: GlobalState,
    W: Clone + Into<Widget>,
{
    id: String,
    mount_id: String,
    runtime: Runtime,
    rendered_ir: Option<CoreIR>,
    frame: frame::IslandFrame,
    render_key_changed: Option<Box<dyn FnMut(&S) -> bool>>,
    videos: video::IslandVideos,
    widget: Option<W>,
    registry_ready: bool,
    mounted: bool,
    env: Env,
    current_route_path: String,
    route_scope: Option<String>,
    launch: inbound::LaunchEvents,
    shared_state: BTreeMap<&'static str, shared::Subscription>,
    pending_capabilities: BTreeMap<u64, PendingBrowserCapability>,
    async_host: Option<Box<dyn IslandEffects>>,
    last_browser_time: Option<u64>,
    browser_bindings: Vec<BrowserIslandBinding>,
    preserved_hosts: Vec<String>,
    register_reducers: Option<Box<dyn Fn(&mut fission_core::ActionRegistry<S>)>>,
    startup_action: Option<ActionEnvelope>,
    sync_env: Option<Box<dyn Fn(&S, &mut Env)>>,
    _state: std::marker::PhantomData<fn() -> S>,
}

impl<S: GlobalState> BrowserIslandApp<S, Widget> {
    /// Attach reducers and browser effects to existing server markup. No
    /// widget tree, stylesheet or replacement HTML is built on this path.
    /// Subscribe with `with_browser_events` and update named elements through
    /// `BROWSER_ISLAND_DOM`. Unsubscribed controls keep their native behaviour.
    pub fn controller(id: impl Into<String>, mount_id: impl Into<String>, state: S) -> Self {
        Self::from_root(id, mount_id, state, None)
    }
}

impl<S, W> BrowserIslandApp<S, W>
where
    S: GlobalState,
    W: Clone + Into<Widget>,
{
    /// Creates a browser island rooted at a semantic mount point.
    ///
    /// `id` identifies the route-local island instance and is used for
    /// diagnostics and generated stylesheet ids. `mount_id` must match the
    /// semantic identifier rendered by the server page, because the browser
    /// bridge replaces that region with the island's current widget output.
    pub fn new(id: impl Into<String>, mount_id: impl Into<String>, state: S, widget: W) -> Self {
        Self::from_root(id, mount_id, state, Some(widget))
    }

    fn from_root(
        id: impl Into<String>,
        mount_id: impl Into<String>,
        state: S,
        widget: Option<W>,
    ) -> Self {
        let runtime = Runtime::default().with_global_state(state);
        Self {
            id: id.into(),
            mount_id: mount_id.into(),
            runtime,
            rendered_ir: None,
            frame: frame::IslandFrame::default(),
            render_key_changed: None,
            videos: video::IslandVideos::default(),
            widget,
            registry_ready: false,
            mounted: false,
            env: Env::default(),
            current_route_path: "/".to_string(),
            route_scope: None,
            launch: inbound::LaunchEvents::default(),
            shared_state: BTreeMap::new(),
            pending_capabilities: BTreeMap::new(),
            async_host: None,
            last_browser_time: None,
            browser_bindings: Vec::new(),
            preserved_hosts: Vec::new(),
            register_reducers: None,
            startup_action: None,
            sync_env: None,
            _state: std::marker::PhantomData,
        }
    }

    /// Uses a non-default theme when rendering the island into browser HTML.
    ///
    /// Pass the same theme as the surrounding route when the island should
    /// visually blend into the server-rendered page. If omitted, the default
    /// Fission theme is used.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.env.theme = theme;
        self
    }

    /// Replaces the environment used to build and lower this browser island.
    ///
    /// Use the same prepared `Env` as the surrounding route when the island
    /// needs matching translations, locale, theme, or other presentation
    /// context. The island owns its copy and never mutates the server's request
    /// environment.
    pub fn with_env(mut self, env: Env) -> Self {
        self.env = env;
        self
    }

    /// Installs a generated design system's theme for the requested mode.
    pub fn with_design_system<D: DesignSystem>(mut self, mode: DesignMode) -> Self {
        self.env.theme = D::theme(mode);
        self
    }

    /// Mirrors island state into its environment before every build.
    ///
    /// This is the browser-island equivalent of the stateful shell builders'
    /// `with_sync_env`: use it for app-selected locale or theme values, not for
    /// side effects or durable product data.
    pub fn with_sync_env<F>(mut self, sync: F) -> Self
    where
        F: Fn(&S, &mut Env) + 'static,
    {
        self.sync_env = Some(Box::new(sync));
        self
    }

    /// Skip the widget build when this projection of global state is equal
    /// to the last rendered key. Include everything that affects the view,
    /// including bindings, resources, and values read by `with_sync_env`.
    /// For instance, a badge can use `|s| (s.count, s.locale.clone())` even
    /// if its reducers also track request IDs.
    ///
    /// This does not skip reducers, timers, effects or navigation. Native edits,
    /// route changes and explicit refreshes force a build, as do views with
    /// retained local widget state or video players. Controllers never build.
    pub fn with_render_key<K: Eq + 'static>(mut self, project: impl Fn(&S) -> K + 'static) -> Self {
        let mut previous = None;
        self.render_key_changed = Some(Box::new(move |state| {
            let key = project(state);
            if previous.as_ref() == Some(&key) {
                return false;
            }
            previous = Some(key);
            true
        }));
        self
    }

    /// Enables the Web shell's built-in browser providers and registers any
    /// app-specific async handlers. Calls compose: defaults are installed
    /// once, and the last registration for a particular operation wins.
    ///
    /// Declare the island with a `.mjs` artifact URL so its generated module
    /// can load browser imports and wake the island when work completes.
    pub fn with_async(mut self, configure: impl FnOnce(&mut BrowserIslandAsyncRegistry)) -> Self {
        if let Some(host) = &mut self.async_host {
            configure(host.registry());
            return self;
        }
        let mut registry = BrowserIslandAsyncRegistry::new();
        #[cfg(target_arch = "wasm32")]
        fission_shell::web_host::register_browser_capabilities(
            &mut registry,
            cfg!(feature = "filesystem"),
        );
        #[cfg(all(target_arch = "wasm32", feature = "store-sqlite-web"))]
        fission_shell::store_host::register_default_web_store(&mut registry);
        configure(&mut registry);
        self.async_host = Some(Box::new(IslandAsyncHost::new(self.id.clone(), registry)));
        self
    }

    /// Subscribes to additional browser events that ordinary widgets do not
    /// consume. Register a `BrowserIslandEvent` reducer with `with_reducers`.
    pub fn with_browser_events(
        mut self,
        bindings: impl IntoIterator<Item = BrowserIslandBinding>,
    ) -> Self {
        self.browser_bindings.extend(bindings);
        self
    }

    /// Keeps the children of a stable semantic host element under the
    /// provider's control while the island updates its surrounding widgets.
    /// Register the provider in the document (for example a payment SDK); the
    /// island exchanges JSON messages with it through browser events.
    pub fn preserve_browser_host(mut self, target: impl Into<String>) -> Self {
        self.preserved_hosts.push(target.into());
        self
    }

    /// Registers island-wide reducers, including handlers for history and
    /// gestures that are not tied to an individual widget's action binding.
    pub fn with_reducers(
        mut self,
        register: impl Fn(&mut fission_core::ActionRegistry<S>) + 'static,
    ) -> Self {
        self.register_reducers = Some(Box::new(register));
        self
    }

    /// Dispatches a registered action on hydration, once per mount. Use it
    /// for effects such as loading an initial page or initializing a host SDK.
    pub fn with_startup_action(mut self, action: impl Into<ActionEnvelope>) -> Self {
        self.startup_action = Some(action.into());
        self
    }

    fn handle(&mut self, input: &str) -> Result<String> {
        let message = parse_bridge_message(input);
        let turn = message.get("type").and_then(Value::as_str);
        if turn == Some("boot")
            && self.async_host.is_none()
            && self
                .browser_bindings
                .iter()
                .any(|b| matches!(b, BrowserIslandBinding::FilesDropped { .. }))
        {
            return Err(anyhow!(
                "FilesDropped requires a .mjs island with with_async"
            ));
        }
        if self.widget.is_none() {
            self.prepare_registry();
        }
        // A native control may already have changed in the DOM, even when
        // validation leaves the Rust value unmodified.
        if matches!(turn, Some("refresh" | "route" | "boot"))
            || is_browser_text_action(&message)
            || is_browser_range_action(&message)
            || message.get("checked").is_some_and(Value::is_boolean)
        {
            self.frame.invalidate();
        }
        let mut timer_changed = false;
        if self.async_host.is_some() {
            if let Some(now) = message.get("now_ms").and_then(Value::as_u64) {
                if let Some(previous) = self.last_browser_time {
                    if now >= previous {
                        let tick = self.runtime.tick(now - previous)?;
                        timer_changed = tick.resource_actions_dispatched != 0;
                    }
                }
                self.last_browser_time = Some(now.max(self.last_browser_time.unwrap_or(0)));
            }
        }
        if matches!(turn, Some("boot" | "route")) {
            self.sync_location(&message, turn == Some("boot"))?;
        }
        if turn == Some("file_drop") {
            if !self.receive_drop(&message)? && !timer_changed {
                return Ok(empty_bridge_output());
            }
        } else if turn == Some("video_state") {
            if !self.videos.receive(&mut self.runtime, &message)? && !timer_changed {
                return Ok(empty_bridge_output());
            }
        } else if turn == Some("shared_state") {
            if !self.receive_state(&message)? && !timer_changed {
                return Ok(empty_bridge_output());
            }
        } else if turn == Some("browser_event") {
            let event: BrowserIslandEvent = serde_json::from_value(
                message
                    .get("event")
                    .cloned()
                    .ok_or_else(|| anyhow!("browser event payload is missing"))?,
            )?;
            if !self
                .browser_bindings
                .iter()
                .any(|binding| binding.accepts(&event))
            {
                return Ok(empty_bridge_output());
            }
            self.runtime
                .dispatch(event.into(), WidgetId::from_u128(0))?;
        } else if is_action_event(&message) {
            if self.widget.is_none() {
                return Ok(empty_bridge_output());
            }
            // Some direct bridge users send an action as their first turn.
            // Normal browser actions always use the exact IR and reducers
            // that produced the interactive controls in the previous frame.
            if self.rendered_ir.is_none() {
                let output = self.build_widget();
                self.videos
                    .sync(&mut self.runtime, &output.video_registrations);
                self.rendered_ir = Some(lower_browser_island_widget(
                    output.node,
                    output.portals,
                    &output.env,
                    &self.runtime.runtime_state,
                )?);
                self.install_registry(output.registry);
            }
            self.dispatch_browser_action(&message)?;
        } else if is_browser_response(&message) {
            if !self.dispatch_browser_response(&message)? && !timer_changed {
                return Ok(empty_bridge_output());
            }
        } else if turn == Some("wake") {
            if let Some(host) = &mut self.async_host {
                if !host.complete(&mut self.runtime) && !timer_changed {
                    return Ok(empty_bridge_output());
                }
            }
        } else if turn == Some("boot") {
            self.dispatch_launch_events()?;
            if let Some(action) = self.startup_action.take() {
                self.prepare_registry();
                self.runtime.dispatch(action, WidgetId::from_u128(0))?;
            }
        }
        self.render_bridge_output(message.get("sequence").and_then(Value::as_u64).unwrap_or(1))
    }

    fn receive_drop(&mut self, message: &Value) -> Result<bool> {
        // Never accept stream handles from a JSON browser_event. Import
        // them from the native drop on our own mount, exactly once.
        let target = message["target"].as_str().unwrap_or_default();
        if !self.browser_bindings.iter().any(|binding| {
            matches!(binding, BrowserIslandBinding::FilesDropped { target: name } if name == target)
        }) {
            return Ok(false);
        }
        let host = self.async_host.as_ref().context("missing file drop host")?;
        let files = host
            .dropped_files(&self.mount_id)
            .map_err(anyhow::Error::msg)?;
        if files.is_empty() {
            return Ok(false);
        }
        let event = BrowserIslandEvent::FilesDropped {
            target: target.into(),
            files,
        };
        self.runtime
            .dispatch(event.into(), WidgetId::from_u128(0))?;
        Ok(true)
    }

    fn dispatch_browser_action(&mut self, message: &Value) -> Result<()> {
        if is_browser_text_action(message) {
            return self.dispatch_browser_text_action(message);
        }
        if is_browser_range_action(message) {
            return self.dispatch_browser_range_action(message);
        }
        let action = message
            .get("binding")
            .and_then(|binding| binding.get("message"))
            .ok_or_else(|| anyhow!("browser island event is missing action metadata"))?;
        let action_id = action
            .get("action_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island event is missing action_id"))?
            .parse::<u128>()
            .context("browser island action_id is not a u128")?;
        let target = action
            .get("target_node")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island event is missing target_node"))?
            .parse::<u128>()
            .context("browser island target_node is not a u128")?;
        let payload = action
            .get("payload_hex")
            .and_then(Value::as_str)
            .map(hex_decode)
            .transpose()?
            .unwrap_or_default();

        let dispatch = self.runtime.dispatch(
            ActionEnvelope {
                id: ActionId::from_u128(action_id),
                payload,
            },
            WidgetId::from_u128(target),
        );
        dispatch?;
        Ok(())
    }

    fn dispatch_browser_range_action(&mut self, message: &Value) -> Result<()> {
        let action = message
            .get("binding")
            .and_then(|binding| binding.get("message"))
            .ok_or_else(|| anyhow!("browser island range event is missing action metadata"))?;
        let target = action
            .get("target_node")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island range event is missing target_node"))?
            .parse::<u128>()
            .context("browser island range target_node is not a u128")?;
        let target = WidgetId::from_u128(target);
        let proposed = message
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island range event is missing value"))?
            .parse::<f32>()
            .context("browser island range value is not numeric")?;

        let ir = self
            .rendered_ir
            .as_ref()
            .context("missing island controls")?;
        let (owner, envelope, input) = fission_core::input::slider::prepare_slider_change(
            ir, target, proposed,
        )
        .ok_or_else(|| anyhow!("browser island range target {target} is not dispatchable"))?;
        self.runtime.dispatch_with_input(envelope, owner, &input)?;
        Ok(())
    }

    fn dispatch_browser_text_action(&mut self, message: &Value) -> Result<()> {
        let action = message
            .get("binding")
            .and_then(|binding| binding.get("message"))
            .ok_or_else(|| anyhow!("browser island text event is missing action metadata"))?;
        let target = action
            .get("target_node")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island text event is missing target_node"))?
            .parse::<u128>()
            .context("browser island text target_node is not a u128")?;
        let target = WidgetId::from_u128(target);
        let new_text = message
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("browser island text event is missing value"))?
            .to_string();
        let new_caret = bridge_text_offset(message, "caret", &new_text)?;
        let new_anchor = bridge_text_offset(message, "anchor", &new_text)?;
        let input_type = message
            .get("input_type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let source = match input_type {
            "insertReplacementText" => TextEditSource::Autocorrect,
            "insertFromAutoFill" => TextEditSource::Autofill,
            "insertFromPaste" | "deleteByCut" => TextEditSource::Clipboard,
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
        let selection =
            TextSelection::new(&new_text, new_anchor, new_caret, TextAffinity::Downstream)?;

        let ir = self
            .rendered_ir
            .as_ref()
            .context("missing island controls")?;
        let semantics = ir
            .nodes
            .get(&target)
            .and_then(|node| match &node.op {
                Op::Semantics(semantics) => Some(semantics),
                _ => None,
            })
            .ok_or_else(|| anyhow!("browser island text target {target} is not a semantic node"))?;
        validate_browser_text_target(target, semantics)?;
        let dispatch = self
            .runtime
            .apply_text_edit_command_to(
                ir,
                &fission_layout::LayoutSnapshot::default(),
                target,
                TextEditCommand::SetValue {
                    value: TextEditingValue::new(new_text, selection, None)?,
                    source,
                    phase,
                },
            )
            .map(|_| ());
        dispatch?;
        Ok(())
    }

    fn render_widget_ops(&mut self) -> Result<Vec<Value>> {
        let output = self.build_widget();
        self.videos
            .sync(&mut self.runtime, &output.video_registrations);
        let ir = lower_browser_island_widget(
            output.node,
            output.portals,
            &output.env,
            &self.runtime.runtime_state,
        )?;

        let options = HtmlRenderOptions {
            document_title: self.id.clone(),
            root_class: "fission-browser-island-root".to_string(),
            css_variables: CssVariableMap::from_theme(&output.env.theme),
            browser_action_bindings: true,
            current_route_path: self.current_route_path.clone(),
            motion_declarations: output.motion_declarations,
            video_registrations: output
                .video_registrations
                .into_iter()
                .map(|registration| (registration.node_id, registration))
                .collect(),
            web_registrations: output
                .web_registrations
                .into_iter()
                .map(|registration| (registration.node_id, registration))
                .collect(),
            ..Default::default()
        };
        let ops = self
            .frame
            .update(self.rendered_ir.as_ref(), &ir, options, &self.mount_id)?;
        if self.async_host.is_some() {
            self.runtime.reconcile_resources(output.resources)?;
        }
        self.install_registry(output.registry);
        self.rendered_ir = Some(ir);
        Ok(ops)
    }

    fn needs_widget_build(&mut self) -> bool {
        if self.widget.is_none() {
            return false;
        }
        let Some(changed) = &mut self.render_key_changed else {
            return true;
        };
        let Some(state) = self.runtime.get_global_state::<S>() else {
            return true;
        };
        // Record the key even when the frame has been forcibly invalidated.
        changed(state)
            || !self.frame.is_valid()
            || self.runtime.runtime_state.local_widget_state.len() != 0
            || !self.runtime.runtime_state.video.states.is_empty()
    }

    fn render_bridge_output(&mut self, sequence: u64) -> Result<String> {
        let ops = if self.needs_widget_build() {
            self.render_widget_ops()
                .inspect_err(|_| self.frame.invalidate())?
        } else {
            Vec::new()
        };
        let bridge_requests = self.take_browser_capability_requests()?;
        if let Some(host) = &mut self.async_host {
            host.process(&mut self.runtime);
        }
        let mut messages = Vec::new();
        if !self.mounted {
            self.mount_messages(&mut messages);
            self.mounted = true;
        }
        if !ops.is_empty() {
            messages.push(json!({
                "type": "dom_batch",
                "sequence": sequence,
                "transaction_id": self.id,
                "ops": ops
            }));
        }
        self.videos.flush(&mut self.runtime, &mut messages);
        for command in self.runtime.take_pending_navigation() {
            messages.extend(browser_navigation_messages(command));
        }
        messages.extend(bridge_requests);
        if self.async_host.is_some() {
            let now = self.runtime.clock().current_time();
            let delay = self
                .runtime
                .next_timer_deadline()
                .map(|deadline| deadline.saturating_sub(now));
            messages.push(json!({ "type": "island_timer", "delay_ms": delay }));
        }
        if messages.is_empty() {
            return Ok(empty_bridge_output());
        }
        Ok(json!({ "messages": messages, "bindings": [] }).to_string())
    }

    fn mount_messages(&self, messages: &mut Vec<Value>) {
        if !self.shared_state.is_empty() {
            messages.push(json!({ "type": "island_state", "keys": self.shared_state.keys().collect::<Vec<_>>() }));
        }
        if let Some(scope) = &self.route_scope {
            messages.push(json!({ "type": "island_route", "scope": scope }));
        }
        if !self.preserved_hosts.is_empty() {
            messages.push(json!({ "type": "island_hosts", "targets": self.preserved_hosts }));
        }
        if !self.browser_bindings.is_empty() {
            messages.push(json!({ "type": "island_events", "bindings": self.browser_bindings }));
        }
        if self.widget.is_none() {
            messages.push(json!({"type":"island_controller"}));
        }
    }

    fn build_widget(&self) -> BrowserIslandBuildOutput<S> {
        let mut env = self.env.clone();
        let state = self
            .runtime
            .get_global_state::<S>()
            .expect("browser island state is registered at construction");
        if let Some(sync_env) = &self.sync_env {
            sync_env(state, &mut env);
        }
        let view = View::new(state, &self.runtime.runtime_state, &env, None);
        let mut ctx = BuildCtx::<S>::new();
        let widget = self
            .widget
            .as_ref()
            .expect("only widget islands render a tree");
        let node = fission_core::build::enter(&mut ctx, &view, || widget.clone().into());
        let motion_declarations = ctx.take_motion_declarations();
        let video_registrations = ctx.take_video_registrations();
        let web_registrations = ctx.take_web_registrations();
        let portals = ctx.take_portals();
        let resources = ctx.take_resources();
        let mut registry = ctx.registry;
        if let Some(register) = &self.register_reducers {
            register(&mut registry);
        }
        BrowserIslandBuildOutput {
            node,
            registry,
            motion_declarations,
            video_registrations,
            web_registrations,
            portals,
            resources,
            env,
        }
    }

    fn prepare_registry(&mut self) {
        if self.registry_ready {
            return;
        }
        let registry = if self.widget.is_some() {
            let output = self.build_widget();
            self.videos
                .sync(&mut self.runtime, &output.video_registrations);
            output.registry
        } else {
            let mut registry = fission_core::ActionRegistry::new();
            if let Some(register) = &self.register_reducers {
                register(&mut registry);
            }
            registry
        };
        self.install_registry(registry);
    }

    fn install_registry(&mut self, registry: fission_core::registry::ActionRegistry<S>) {
        self.registry_ready = true;
        self.runtime.clear_reducers();
        self.runtime.absorb_registry(registry);
    }

    fn take_browser_capability_requests(&mut self) -> Result<Vec<Value>> {
        let effects = std::mem::take(&mut self.runtime.pending_effects);
        let mut requests = Vec::with_capacity(effects.len());

        for envelope in effects {
            if self.async_host.is_some() && !is_bridge_capability(&envelope) {
                self.runtime.pending_effects.push(envelope);
                continue;
            }
            let EffectEnvelope {
                req_id,
                effect,
                on_ok,
                on_err,
                service_bindings,
                resource,
            } = envelope;
            let Effect::Capability(CapabilityInvocationPayload::Operation(operation)) = effect
            else {
                return self.reject_unsupported_browser_effect(EffectEnvelope {
                    req_id,
                    effect,
                    on_ok,
                    on_err,
                    service_bindings,
                    resource,
                });
            };
            if service_bindings.is_some() || resource.is_some() {
                return self.reject_unsupported_browser_effect(EffectEnvelope {
                    req_id,
                    effect: Effect::Capability(CapabilityInvocationPayload::Operation(operation)),
                    on_ok,
                    on_err,
                    service_bindings,
                    resource,
                });
            }

            let kind = match operation.capability_name.as_str() {
                name if name == WRITE_CLIPBOARD_TEXT.name => "clipboard_write_text",
                name if name == READ_CLIPBOARD_TEXT.name => "clipboard_read_text",
                name if name == BROWSER_ISLAND_DOM.name => "island_dom",
                _ => {
                    return self.reject_unsupported_browser_effect(EffectEnvelope {
                        req_id,
                        effect: Effect::Capability(CapabilityInvocationPayload::Operation(
                            operation,
                        )),
                        on_ok,
                        on_err,
                        service_bindings: None,
                        resource: None,
                    });
                }
            };
            let payload: Value = serde_json::from_slice(&operation.request)
                .context("browser island capability request is not valid JSON")?;
            if kind == "clipboard_write_text"
                && !payload.get("text").and_then(Value::as_str).is_some()
            {
                anyhow::bail!("browser island clipboard write request is missing text");
            }
            if self
                .pending_capabilities
                .insert(
                    req_id,
                    PendingBrowserCapability {
                        capability_name: operation.capability_name,
                        on_ok,
                        on_err,
                    },
                )
                .is_some()
            {
                anyhow::bail!("browser island capability request id {req_id} is already pending");
            }
            requests.push(json!({
                "type": "request",
                "request_id": req_id,
                "kind": kind,
                "payload": payload
            }));
        }

        Ok(requests)
    }

    fn reject_unsupported_browser_effect<T>(&mut self, effect: EffectEnvelope) -> Result<T> {
        self.runtime.pending_effects.push(effect);
        let discarded_effects = self.runtime.discard_pending_effects();
        self.pending_capabilities.clear();
        anyhow::bail!(
            "browser island `{}` reducer queued unsupported effects; discarded {discarded_effects} effect envelope(s) and completion callback(s)",
            self.id
        )
    }

    fn dispatch_browser_response(&mut self, message: &Value) -> Result<bool> {
        let request_id = message
            .get("request_id")
            .and_then(Value::as_u64)
            .ok_or_else(|| anyhow!("browser island response is missing request_id"))?;
        let ok = message
            .get("ok")
            .and_then(Value::as_bool)
            .ok_or_else(|| anyhow!("browser island response is missing ok"))?;
        let Some(pending) = self.pending_capabilities.remove(&request_id) else {
            // A late or duplicate response must not re-run a reducer or
            // discard the callbacks for currently active requests.
            return Ok(false);
        };

        let (action, input) = if ok {
            let payload = if pending.capability_name == WRITE_CLIPBOARD_TEXT.name
                || pending.capability_name == BROWSER_ISLAND_DOM.name
            {
                serde_json::to_vec(&())?
            } else {
                serde_json::to_vec(message.get("payload").unwrap_or(&Value::Null))?
            };
            (
                pending.on_ok,
                ActionInput::CapabilityOk {
                    capability: pending.capability_name,
                    req_id: request_id,
                    payload,
                },
            )
        } else {
            let error = message
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("browser capability failed")
                .to_string();
            let payload = if pending.capability_name == BROWSER_ISLAND_DOM.name {
                serde_json::to_vec(&BrowserIslandDomError {
                    message: error.clone(),
                })?
            } else {
                serde_json::to_vec(&ClipboardError::new("browser_error", &error))?
            };
            (
                pending.on_err,
                ActionInput::CapabilityErr {
                    capability: pending.capability_name,
                    req_id: request_id,
                    payload: Some(payload),
                    message: Some(error),
                },
            )
        };

        if let Some(action) = action {
            self.runtime
                .dispatch_with_input(action, WidgetId::from_u128(0), &input)?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn is_bridge_capability(envelope: &EffectEnvelope) -> bool {
    envelope.resource.is_none()
        && envelope.service_bindings.is_none()
        && matches!(
            &envelope.effect,
            Effect::Capability(CapabilityInvocationPayload::Operation(operation))
                if operation.capability_name == BROWSER_ISLAND_DOM.name
        )
}

fn empty_bridge_output() -> String {
    r#"{"messages":[],"bindings":[]}"#.to_owned()
}

struct PendingBrowserCapability {
    capability_name: String,
    on_ok: Option<ActionEnvelope>,
    on_err: Option<ActionEnvelope>,
}

fn validate_browser_text_target(target: WidgetId, semantics: &Semantics) -> Result<()> {
    if !semantics.supports_text_editing() {
        anyhow::bail!("browser island text target {target} is not a text input");
    }
    if semantics.disabled {
        anyhow::bail!("browser island text target {target} is disabled");
    }
    if semantics.read_only {
        anyhow::bail!("browser island text target {target} is read-only");
    }
    if !semantics
        .actions
        .entries
        .iter()
        .any(|entry| entry.trigger == ActionTrigger::TextChanged)
    {
        anyhow::bail!("browser island text target {target} has no text-change action");
    }
    Ok(())
}

fn lower_browser_island_widget(
    node: Widget,
    portals: Vec<(Option<WidgetId>, Widget)>,
    env: &Env,
    runtime: &RuntimeState,
) -> Result<CoreIR> {
    let node = compose_browser_island_portals(node, portals);
    let mut lowering = LoweringContext::new(env, runtime, None, None);
    let root = fission_core::internal::lower_widget(&node, &mut lowering);
    lowering.set_root(root);
    Ok(lowering.try_into_ir()?)
}

fn bridge_text_offset(message: &Value, field: &str, text: &str) -> Result<usize> {
    let raw = message
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("browser island text event is missing {field}"))?;
    let offset = usize::try_from(raw)
        .with_context(|| format!("browser island text {field} does not fit usize"))?;
    if offset > text.len() || !text.is_char_boundary(offset) {
        anyhow::bail!("browser island text {field} is not a UTF-8 boundary");
    }
    Ok(offset)
}

struct BrowserIslandBuildOutput<S: GlobalState> {
    node: Widget,
    registry: fission_core::registry::ActionRegistry<S>,
    motion_declarations: Vec<fission_core::MotionDeclaration>,
    video_registrations: Vec<VideoRegistration>,
    web_registrations: Vec<WebRegistration>,
    portals: Vec<(Option<WidgetId>, Widget)>,
    resources: Vec<fission_core::RuntimeResourceDeclaration>,
    env: Env,
}

fn compose_browser_island_portals(
    node: Widget,
    portals: Vec<(Option<WidgetId>, Widget)>,
) -> Widget {
    if portals.is_empty() {
        return node;
    }
    Overlay {
        id: None,
        content: node,
        overlay: ZStack {
            id: None,
            children: portals.into_iter().map(|(_, portal)| portal).collect(),
        }
        .into(),
    }
    .into()
}

/// Runs or initializes a named browser island instance.
///
/// Call this from the island entry function compiled into the route-local WASM
/// artifact. Boot messages reset the named island instance; event and response
/// messages reuse it so reducer state and pending effect completions are retained.
pub fn run_browser_island<S, W, F>(id: &str, input: &str, create: F) -> String
where
    S: GlobalState + 'static,
    W: Clone + Into<Widget> + 'static,
    F: FnOnce() -> BrowserIslandApp<S, W>,
{
    let message = parse_bridge_message(input);
    let turn = message.get("type").and_then(Value::as_str);
    let reset = matches!(turn, None | Some("boot"));

    let result = BROWSER_ISLANDS.with(|instances| {
        let mut instances = instances.borrow_mut();
        if turn == Some("dispose") {
            instances.remove(id);
            return Ok(empty_bridge_output());
        }
        if !reset && turn != Some("event") && !instances.contains_key(id) {
            return Ok(empty_bridge_output());
        }
        if reset || !instances.contains_key(id) {
            instances.insert(id.to_string(), Box::new(create()));
        }
        let island = instances
            .get_mut(id)
            .and_then(|entry| entry.downcast_mut::<BrowserIslandApp<S, W>>())
            .ok_or_else(|| anyhow!("browser island `{id}` has a different concrete type"))?;
        island.handle(input)
    });

    match result {
        Ok(output) => output,
        Err(error) => browser_island_error(id, error),
    }
}

fn parse_bridge_message(input: &str) -> Value {
    serde_json::from_str(input).unwrap_or_else(|_| json!({ "type": "boot" }))
}

fn is_action_event(message: &Value) -> bool {
    message
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "event")
        && message
            .get("binding")
            .and_then(|binding| binding.get("message"))
            .is_some_and(|action| {
                action
                    .get("fission_browser_action")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || action
                        .get("fission_browser_text_action")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    || action
                        .get("fission_browser_range_action")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
            })
}

fn is_browser_response(message: &Value) -> bool {
    message
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "response")
}

fn is_browser_text_action(message: &Value) -> bool {
    message
        .get("binding")
        .and_then(|binding| binding.get("message"))
        .and_then(|action| action.get("fission_browser_text_action"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn is_browser_range_action(message: &Value) -> bool {
    message
        .get("binding")
        .and_then(|binding| binding.get("message"))
        .and_then(|action| action.get("fission_browser_range_action"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn browser_island_error(id: &str, error: anyhow::Error) -> String {
    json!({
        "messages": [
            {
                "type": "error",
                "message": format!("browser island `{id}` failed: {error}"),
                "stack": null
            }
        ],
        "bindings": []
    })
    .to_string()
}

fn hex_decode(value: &str) -> Result<Vec<u8>> {
    if value.len() % 2 != 0 {
        anyhow::bail!("hex payload has odd length");
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let high = hex_value(bytes[index]).ok_or_else(|| anyhow!("invalid hex payload"))?;
        let low = hex_value(bytes[index + 1]).ok_or_else(|| anyhow!("invalid hex payload"))?;
        out.push((high << 4) | low);
        index += 2;
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
