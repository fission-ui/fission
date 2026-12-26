use crate::frame::{TerminalColor, TerminalFrame};
use crate::render::TerminalRenderer;
use crate::screenshot::{write_frame_png, ScreenshotOptions};
use crate::text::TerminalTextMeasurer;
use crate::verify::verify_terminal_ir;
use anyhow::{Context, Result};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode as CtKeyCode, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::style::{
    Color as CtColor, Print, ResetColor, SetBackgroundColor, SetForegroundColor,
};
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use fission_core::authoring::BuildCtx;
use fission_core::authoring::LoweringContext;
use fission_core::event::ImeEvent;
use fission_core::internal::build_layout_tree;
use fission_core::ui::{Container, Overlay, Widget, ZStack};
use fission_core::{
    Action, ActionEnvelope, ActionId, ActionRegistry, Effect, Env, GlobalState, InputEvent,
    KeyCode, KeyEvent, LayoutEngine, LayoutPoint, LayoutSize, LayoutSnapshot, NavigationCommand,
    PointerButton, PointerEvent, RouteLocation, Runtime, RuntimeEffect, RuntimeState,
    ShellRouteChanged, View, WidgetId, WidgetIdExt, WindowTitle,
};
use fission_ir::CoreIR;
use fission_layout::TextMeasurer;
use std::io::{stdout, Stdout, Write};
use std::path::PathBuf;
#[cfg(feature = "store")]
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
/// Runtime and capture options for [`TerminalApp::run_with_options`].
pub struct TerminalRunOptions {
    /// Fixed terminal width, or `None` to use the current TTY width.
    pub width: Option<u16>,
    /// Fixed terminal height, or `None` to use the current TTY height.
    pub height: Option<u16>,
    /// Optional PNG path written after each rendered frame.
    pub screenshot: Option<PathBuf>,
    /// Render once and return instead of entering the interactive input loop.
    pub exit_after_render: bool,
    /// Maximum interval between terminal input/state polling iterations.
    pub poll_interval: Duration,
}

impl Default for TerminalRunOptions {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            screenshot: None,
            exit_after_render: false,
            poll_interval: Duration::from_millis(33),
        }
    }
}

/// Stateful Fission application hosted in a terminal cell grid.
///
/// `S` is the app's [`GlobalState`] and `W` is its retained root widget. The
/// shell uses the normal build, lower, layout, action, and reducer pipeline,
/// then verifies that the resulting Core IR can be represented honestly in a
/// terminal before drawing it.
pub struct TerminalApp<S, W>
where
    S: GlobalState + 'static,
    W: Clone + Into<Widget>,
{
    root: W,
    root_id: WidgetId,
    runtime: Runtime,
    layout_engine: LayoutEngine,
    env: Env,
    application_name: String,
    #[cfg(feature = "store")]
    async_registry: fission_shell::async_host::AsyncRegistry,
    #[cfg(feature = "store")]
    effect_tx: mpsc::Sender<fission_shell::async_host::AsyncMessage>,
    #[cfg(feature = "store")]
    effect_rx: mpsc::Receiver<fission_shell::async_host::AsyncMessage>,
    sync_env: Option<Box<dyn Fn(&S, &mut Env)>>,
    state_update: Option<Box<dyn FnMut(&mut S, &mut RuntimeState, &Env) -> bool>>,
    exit_request: Option<Box<dyn FnMut(&mut S, &mut RuntimeState, &Env) -> bool>>,
    should_exit: Option<Box<dyn Fn(&S, &RuntimeState, &Env) -> bool>>,
    key_handler: Option<Box<dyn FnMut(&mut S, &KeyCode, u8) -> bool>>,
    measurer: Arc<dyn TextMeasurer>,
    last_ir: Option<CoreIR>,
    last_snapshot: Option<LayoutSnapshot>,
    route_initialized: bool,
    navigation_entries: Vec<RouteLocation>,
    navigation_index: usize,
    startup_action: Option<ActionEnvelope>,
    _state: std::marker::PhantomData<S>,
}

impl<S, W> TerminalApp<S, W>
where
    S: GlobalState + Default + 'static,
    W: Clone + Into<Widget>,
{
    /// Creates a terminal app with `S::default()` as its global state.
    pub fn new(root: W) -> Self {
        Self::new_with_global_state(root, S::default())
    }
}

impl<S, W> TerminalApp<S, W>
where
    S: GlobalState + 'static,
    W: Clone + Into<Widget>,
{
    /// Creates a terminal app with an explicitly prepared global state.
    pub fn new_with_global_state(root: W, state: S) -> Self {
        let measurer: Arc<dyn TextMeasurer> = Arc::new(TerminalTextMeasurer);
        let mut runtime = Runtime::default().with_measurer(measurer.clone());
        runtime
            .add_global_state(Box::new(state))
            .expect("failed to register terminal global state");
        let mut env = Env::new(measurer.clone());
        env.viewport_size = LayoutSize::new(100.0, 32.0);
        #[cfg(feature = "store")]
        let (effect_tx, effect_rx) = mpsc::channel();
        Self {
            root,
            root_id: WidgetId::app_root(),
            runtime,
            layout_engine: LayoutEngine::new().with_measurer(measurer.clone()),
            env,
            application_name: "Fission".to_string(),
            #[cfg(feature = "store")]
            async_registry: fission_shell::async_host::AsyncRegistry::new(),
            #[cfg(feature = "store")]
            effect_tx,
            #[cfg(feature = "store")]
            effect_rx,
            sync_env: None,
            state_update: None,
            exit_request: None,
            should_exit: None,
            key_handler: None,
            measurer,
            last_ir: None,
            last_snapshot: None,
            route_initialized: false,
            navigation_entries: vec![RouteLocation::default()],
            navigation_index: 0,
            startup_action: None,
            _state: std::marker::PhantomData,
        }
    }

    #[doc(hidden)]
    pub fn with_state(root: W, state: S) -> Self {
        Self::new_with_global_state(root, state)
    }

    /// Replaces the registered global state before the first frame.
    pub fn with_global_state(mut self, global_state: S) -> Self {
        *self.runtime.get_global_state_mut::<S>().expect(
            "Fission global state must be registered before TerminalApp::with_global_state is called",
        ) = global_state;
        self
    }

    /// Sets the stable identity from which implicit descendant widget IDs are
    /// derived. Use a durable app-specific value when several roots coexist.
    pub fn with_root_id(mut self, root_id: WidgetId) -> Self {
        self.root_id = root_id;
        self
    }

    /// Sets the terminal title and the app name used by default host services.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        let title = title.into();
        self.env.window.title = WindowTitle::plain(title.clone());
        self.application_name = title;
        self
    }

    #[cfg(feature = "store")]
    /// Replaces the key/value provider used by terminal Store effects.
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

    #[cfg(feature = "store-sql")]
    /// Replaces the SQL-capable provider used by terminal Store and SQL effects.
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

    /// Replaces the environment used to build terminal frames.
    ///
    /// This has the same contract as the graphical app builders: pass a
    /// complete base environment containing translation bundles, an initial
    /// locale, theme, and other app-wide presentation inputs. The terminal
    /// shell restores its own text measurer and viewport before every frame.
    pub fn with_env(mut self, env: Env) -> Self {
        self.env = env;
        self
    }

    /// Mutates the terminal shell's initial environment in place.
    ///
    /// This preserves the older terminal convenience API without giving
    /// `with_env` a different meaning from every other shell.
    pub fn configure_env(mut self, configure: impl FnOnce(&mut Env)) -> Self {
        configure(&mut self.env);
        self
    }

    /// Installs a generated design system's theme for the requested mode.
    ///
    /// Packaged font faces are intentionally not registered: a terminal
    /// emulator, rather than Fission, owns the font used to draw terminal
    /// cells. All non-font design tokens remain available to widgets.
    pub fn with_design_system<D: fission_theme::DesignSystem>(
        mut self,
        mode: fission_theme::DesignMode,
    ) -> Self {
        self.env.theme = D::theme(mode);
        self
    }

    /// Mutates the initial global state before the first terminal frame.
    pub fn with_state_init<F>(mut self, init: F) -> Self
    where
        F: FnOnce(&mut S),
    {
        if let Some(state) = self.runtime.get_global_state_mut::<S>() {
            init(state);
        }
        self
    }

    /// Queues one typed action for dispatch when the terminal runtime starts.
    ///
    /// Dispatch is deferred until the first frame so persistent handlers may
    /// be registered later in the builder chain without making method order
    /// observable.
    pub fn with_startup_action<A: Action>(mut self, action: A) -> Self {
        self.startup_action = Some(action.into());
        self
    }

    /// Mirrors global-state presentation choices into the environment before
    /// each build. The closure must not perform I/O or mutate app state.
    pub fn with_sync_env<F>(mut self, sync: F) -> Self
    where
        F: Fn(&S, &mut Env) + 'static,
    {
        self.sync_env = Some(Box::new(sync));
        self
    }

    /// Installs a terminal polling hook with access to app state, retained
    /// runtime state, and the current environment.
    ///
    /// Return `true` when a state change requires another frame.
    pub fn with_state_update<F>(mut self, update: F) -> Self
    where
        F: FnMut(&mut S, &mut RuntimeState, &Env) -> bool + 'static,
    {
        self.state_update = Some(Box::new(update));
        self
    }

    /// Runs a lightweight state hook between terminal input polls.
    ///
    /// Return `true` to request another frame. Use [`Self::with_state_update`]
    /// when the hook also needs terminal runtime state or environment access.
    pub fn with_frame_hook<F>(self, hook: F) -> Self
    where
        F: Fn(&mut S) -> bool + 'static,
    {
        self.with_state_update(move |state, _runtime, _env| hook(state))
    }

    /// Handles a user-requested exit, such as `Esc` or `Ctrl+C`.
    ///
    /// Return `true` to leave the interactive loop. The hook may update state
    /// to present confirmation UI and return `false` instead.
    pub fn with_exit_request<F>(mut self, request: F) -> Self
    where
        F: FnMut(&mut S, &mut RuntimeState, &Env) -> bool + 'static,
    {
        self.exit_request = Some(Box::new(request));
        self
    }

    /// Adds a state predicate checked after updates to end the interactive
    /// terminal loop without requiring a key event.
    pub fn with_should_exit<F>(mut self, should_exit: F) -> Self
    where
        F: Fn(&S, &RuntimeState, &Env) -> bool + 'static,
    {
        self.should_exit = Some(Box::new(should_exit));
        self
    }

    /// Registers an app-wide key handler before normal widget input routing.
    /// Return `true` to consume the key.
    pub fn with_key_handler<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&mut S, &KeyCode, u8) -> bool + 'static,
    {
        self.key_handler = Some(Box::new(handler));
        self
    }

    /// Registers the same host-route handler available on graphical shells.
    pub fn with_route_handler(
        mut self,
        handler: fission_core::registry::Handler<S, ShellRouteChanged>,
    ) -> Self {
        let mut registry = ActionRegistry::<S>::new();
        registry.register::<ShellRouteChanged, _>(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    /// Registers one reducer in the shell's persistent action registry.
    pub fn register_reducer(
        &mut self,
        action_id: ActionId,
        reducer: fission_core::action::Reducer<S>,
    ) -> Result<()> {
        self.runtime.register_reducer::<S>(action_id, reducer)
    }

    /// Merges an action registry into the shell's persistent registry.
    pub fn absorb_registry(&mut self, registry: ActionRegistry<S>) {
        self.runtime.absorb_persistent_registry(registry);
    }

    /// Builds, lays out, verifies, and renders one frame at the given cell
    /// dimensions. Runtime state and reducers remain alive for later frames.
    pub fn render_frame(&mut self, width: u16, height: u16) -> Result<TerminalFrame> {
        if !self.route_initialized {
            self.route_initialized = true;
            self.navigation_entries[0] = self.env.current_route.clone();
            self.runtime.dispatch(
                ShellRouteChanged {
                    location: self.env.current_route.clone(),
                }
                .into(),
                WidgetId::from_u128(0),
            )?;
        }
        self.process_navigation()?;
        let width = width.max(1);
        let height = height.max(1);
        let viewport = LayoutSize::new(f32::from(width), f32::from(height));
        self.env.viewport_size = viewport;
        self.env.measurer = Some(self.measurer.clone());
        if let Some(sync_env) = &self.sync_env {
            let state = self
                .runtime
                .get_global_state::<S>()
                .context("terminal app state is missing")?;
            sync_env(state, &mut self.env);
            self.env.viewport_size = viewport;
            self.env.measurer = Some(self.measurer.clone());
        }

        let route_before_build = self.env.current_route.clone();
        let mut node_tree = self.build_widget_tree(viewport)?;
        if let Some(action) = self.startup_action.take() {
            self.runtime.dispatch(action, WidgetId::from_u128(0))?;
            self.process_navigation()?;
            node_tree = self.build_widget_tree(viewport)?;
        }
        self.process_navigation()?;
        #[cfg(not(feature = "store"))]
        if self.fail_unsupported_download_effects()? {
            node_tree = self.build_widget_tree(viewport)?;
        }
        if self.env.current_route != route_before_build {
            node_tree = self.build_widget_tree(viewport)?;
        }
        let (ir, root_id) = {
            let mut cx = LoweringContext::new(
                &self.env,
                &self.runtime.runtime_state,
                Some(&self.measurer),
                self.last_snapshot.as_ref(),
            );
            cx.use_text_diagnostics();
            let shell_root_id = fission_core::internal::shell_root_id(self.root_id);
            let root_id = fission_core::internal::lower_widget_with_root_owned(
                node_tree,
                &mut cx,
                shell_root_id,
            );
            cx.set_root(root_id);
            (cx.into_ir(), root_id)
        };
        verify_terminal_ir(&ir).context("terminal shell support check failed")?;
        self.runtime.reconcile_focus(&ir)?;
        self.runtime.reconcile_ir(&ir);

        let layout_input_nodes = build_layout_tree(&ir, &self.env);
        self.layout_engine
            .set_layout_direction(self.env.layout_direction);
        self.layout_engine
            .verify_post_update(&layout_input_nodes, root_id)?;
        let snapshot =
            self.layout_engine
                .compute_layout(&layout_input_nodes, root_id, viewport, &|id| {
                    self.runtime.runtime_state.scroll.get_offset(id)
                })?;

        let renderer = TerminalRenderer::from_theme(&self.env.theme);
        let frame = renderer.render(
            &ir,
            &snapshot,
            &self.runtime.runtime_state.scroll,
            width,
            height,
        )?;
        self.last_ir = Some(ir);
        self.last_snapshot = Some(snapshot);
        Ok(frame)
    }

    /// Sends one normalized Fission input event through the most recently
    /// rendered IR and layout snapshot.
    ///
    /// Events sent before the first frame are ignored because no hit-test or
    /// focus geometry exists yet.
    pub fn send_event(&mut self, event: InputEvent) -> Result<()> {
        let (Some(ir), Some(snapshot)) = (&self.last_ir, &self.last_snapshot) else {
            return Ok(());
        };
        self.runtime.handle_input(event, ir, snapshot)?;
        self.process_navigation()?;
        #[cfg(feature = "store")]
        self.launch_store_effects();
        #[cfg(not(feature = "store"))]
        self.fail_unsupported_download_effects()?;
        Ok(())
    }

    fn process_navigation(&mut self) -> Result<()> {
        let pending = std::mem::take(&mut self.runtime.pending_effects);
        for envelope in pending {
            match &envelope.effect {
                Effect::Runtime(RuntimeEffect::Navigate(command)) => {
                    self.runtime
                        .queue_runtime_effect(RuntimeEffect::Navigate(command.clone()));
                }
                _ => self.runtime.pending_effects.push(envelope),
            }
        }
        for command in self.runtime.take_pending_navigation() {
            let location = match command {
                NavigationCommand::Push(path) => {
                    self.navigation_entries.truncate(self.navigation_index + 1);
                    self.navigation_entries
                        .push(RouteLocation::from_route(path));
                    self.navigation_index += 1;
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Replace(path) => {
                    self.navigation_entries[self.navigation_index] =
                        RouteLocation::from_route(path);
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Open(link)
                    if link.href.starts_with('/') || link.href.starts_with("#/") =>
                {
                    self.navigation_entries.truncate(self.navigation_index + 1);
                    self.navigation_entries
                        .push(RouteLocation::from_route(&link.href));
                    self.navigation_index += 1;
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Back => {
                    self.navigation_index = self.navigation_index.saturating_sub(1);
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Forward => {
                    self.navigation_index = (self.navigation_index + 1)
                        .min(self.navigation_entries.len().saturating_sub(1));
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Go(delta) => {
                    self.navigation_index = (self.navigation_index as i64 + i64::from(delta))
                        .clamp(0, self.navigation_entries.len().saturating_sub(1) as i64)
                        as usize;
                    Some(self.navigation_entries[self.navigation_index].clone())
                }
                NavigationCommand::Reload | NavigationCommand::Open(_) => None,
            };
            if let Some(location) = location {
                self.env.current_route = location.clone();
                self.runtime.dispatch(
                    ShellRouteChanged { location }.into(),
                    WidgetId::from_u128(0),
                )?;
            }
        }
        Ok(())
    }

    fn handle_key_handler(&mut self, event: &InputEvent) -> Result<bool> {
        let Some(handler) = &mut self.key_handler else {
            return Ok(false);
        };
        let InputEvent::Keyboard(KeyEvent::Down {
            key_code,
            modifiers,
        }) = event
        else {
            return Ok(false);
        };
        let state = self
            .runtime
            .get_global_state_mut::<S>()
            .context("terminal app state is missing")?;
        Ok(handler(state, key_code, *modifiers))
    }

    /// Runs an interactive terminal app using detected TTY dimensions and the
    /// default polling interval.
    pub fn run(self) -> Result<()> {
        self.run_with_options(TerminalRunOptions::default())
    }

    /// Runs the terminal app with explicit sizing, capture, and loop options.
    pub fn run_with_options(mut self, options: TerminalRunOptions) -> Result<()> {
        #[cfg(feature = "store-sqlite-native")]
        fission_shell::store_host::register_default_native_store(
            &mut self.async_registry,
            &self.application_name,
        )?;
        let (width, height) = terminal_size_or_options(&options)?;
        let mut frame = self.render_frame(width, height)?;
        if let Some(path) = &options.screenshot {
            write_frame_png(&frame, path, ScreenshotOptions::default())?;
        }
        if options.exit_after_render {
            return Ok(());
        }

        let mut stdout = stdout();
        let _guard = TerminalGuard::enter(&mut stdout)?;
        let mut current_size = (width, height);
        render_to_terminal(&mut stdout, &frame, true)?;

        loop {
            if !event::poll(options.poll_interval)? {
                if self.update_state()? {
                    let next_size = terminal_size_or_options(&options)?;
                    let clear = next_size != current_size;
                    current_size = next_size;
                    frame = self.render_frame(next_size.0, next_size.1)?;
                    render_to_terminal(&mut stdout, &frame, clear)?;
                }
                continue;
            }

            let mut dirty = self.update_state()?;
            if self.should_exit()? {
                break;
            }
            let mut clear = false;
            match event::read()? {
                Event::Key(key) if should_exit_key(key.code, key.modifiers) => {
                    if self.request_exit()? {
                        break;
                    }
                    dirty = true;
                }
                Event::Key(key) => {
                    if let Some(input) = map_key_event(key.code, key.kind, key.modifiers) {
                        let consumed = self.handle_key_handler(&input)?;
                        if !consumed {
                            self.send_event(input)?;
                        }
                        dirty = true;
                    }
                }
                Event::Paste(text) => {
                    self.send_event(InputEvent::Ime(ImeEvent::Commit { text }))?;
                    dirty = true;
                }
                Event::Mouse(mouse) => {
                    if let Some(input) =
                        map_mouse_event(mouse.kind, mouse.column, mouse.row, mouse.modifiers)
                    {
                        self.send_event(input)?;
                        dirty = true;
                    }
                }
                Event::Resize(width, height) => {
                    self.send_event(InputEvent::Lifecycle(
                        fission_core::event::LifecycleEvent::Resize {
                            size: LayoutSize::new(f32::from(width), f32::from(height)),
                        },
                    ))?;
                    dirty = true;
                    clear = true;
                }
                Event::FocusGained | Event::FocusLost => {}
            }

            if dirty {
                if self.should_exit()? {
                    break;
                }
                let next_size = terminal_size_or_options(&options)?;
                clear |= next_size != current_size;
                current_size = next_size;
                frame = self.render_frame(next_size.0, next_size.1)?;
                render_to_terminal(&mut stdout, &frame, clear)?;
            }
        }
        Ok(())
    }

    fn request_exit(&mut self) -> Result<bool> {
        let Some(request) = &mut self.exit_request else {
            return Ok(true);
        };
        let mut app_states = std::mem::take(&mut self.runtime.app_states);
        let state = app_states
            .get_mut(&std::any::TypeId::of::<S>())
            .and_then(|state| state.downcast_mut::<S>())
            .context("terminal app state is missing")?;
        let should_exit = request(state, &mut self.runtime.runtime_state, &self.env);
        self.runtime.app_states = app_states;
        Ok(should_exit)
    }

    fn should_exit(&self) -> Result<bool> {
        let Some(should_exit) = &self.should_exit else {
            return Ok(false);
        };
        let state = self
            .runtime
            .get_global_state::<S>()
            .context("terminal app state is missing")?;
        Ok(should_exit(state, &self.runtime.runtime_state, &self.env))
    }

    fn update_state(&mut self) -> Result<bool> {
        #[cfg(feature = "store")]
        let mut changed = self.drain_store_results()?;
        #[cfg(not(feature = "store"))]
        let mut changed = self.fail_unsupported_download_effects()?;
        let Some(update) = &mut self.state_update else {
            return Ok(changed);
        };
        let mut app_states = std::mem::take(&mut self.runtime.app_states);
        let state = app_states
            .get_mut(&std::any::TypeId::of::<S>())
            .and_then(|state| state.downcast_mut::<S>())
            .context("terminal app state is missing")?;
        changed |= update(state, &mut self.runtime.runtime_state, &self.env);
        self.runtime.app_states = app_states;
        Ok(changed)
    }

    #[cfg(not(feature = "store"))]
    fn fail_unsupported_download_effects(&mut self) -> Result<bool> {
        use fission_core::CapabilityInvocationPayload;

        // This shell configuration has no host stream registry. Reject the
        // capability without decoding its input or touching a stream ID.
        let (downloads, retained): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.runtime.pending_effects)
                .into_iter()
                .partition(|envelope| {
                    matches!(
                        &envelope.effect,
                        Effect::Capability(CapabilityInvocationPayload::Operation(operation))
                            if operation.capability_name == fission_core::DOWNLOAD_FILE.name
                    )
                });
        // Restore unrelated effects before callbacks dispatch more work.
        self.runtime.pending_effects = retained;
        let mut changed = false;
        for envelope in downloads {
            if envelope
                .resource
                .as_ref()
                .is_some_and(|resource| !self.runtime.is_resource_current(resource))
            {
                continue;
            }
            if let Some(action) = envelope.on_err {
                let error = fission_core::FileSystemError::unsupported("download_file");
                let (payload, message) = serde_json::to_vec(&error)
                    .map(|payload| (Some(payload), None))
                    .unwrap_or_else(|_| {
                        (
                            None,
                            Some("capability error serialization failed".to_string()),
                        )
                    });
                self.runtime.dispatch_with_input(
                    action,
                    WidgetId::from_u128(0),
                    &fission_core::ActionInput::CapabilityErr {
                        capability: fission_core::DOWNLOAD_FILE.name.into(),
                        req_id: envelope.req_id,
                        payload,
                        message,
                    },
                )?;
                changed = true;
            }
        }
        Ok(changed)
    }

    #[cfg(feature = "store")]
    fn launch_store_effects(&mut self) {
        use fission_core::{CapabilityInvocationPayload, Effect};
        use fission_shell::async_host::{AsyncMessage, WakeFn};

        let wake: WakeFn = Arc::new(|| {});
        let mut retained = Vec::new();
        for effect in std::mem::take(&mut self.runtime.pending_effects) {
            let Effect::Capability(CapabilityInvocationPayload::Operation(operation)) =
                &effect.effect
            else {
                retained.push(effect);
                continue;
            };
            if !self.async_registry.spawn_capability(
                &operation.capability_name,
                effect.req_id,
                operation.request.clone(),
                effect.on_ok.clone(),
                effect.on_err.clone(),
                effect.resource.clone(),
                &self.effect_tx,
                wake.clone(),
            ) {
                let _ = self.effect_tx.send(AsyncMessage::CapabilityErr {
                    capability_name: operation.capability_name.clone(),
                    req_id: effect.req_id,
                    payload: None,
                    on_err: effect.on_err,
                    message: Some("no store capability provider registered".to_string()),
                    resource: effect.resource,
                });
            }
        }
        self.runtime.pending_effects = retained;
    }

    #[cfg(feature = "store")]
    fn drain_store_results(&mut self) -> Result<bool> {
        use fission_shell::async_host::AsyncMessage;

        self.launch_store_effects();
        let mut changed = false;
        while let Ok(message) = self.effect_rx.try_recv() {
            match message {
                AsyncMessage::CapabilityOk {
                    capability_name,
                    req_id,
                    payload,
                    on_ok,
                    resource,
                } => {
                    if resource
                        .as_ref()
                        .is_some_and(|resource| !self.runtime.is_resource_current(resource))
                    {
                        continue;
                    }
                    if let Some(action) = on_ok {
                        self.runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &fission_core::ActionInput::CapabilityOk {
                                capability: capability_name,
                                req_id,
                                payload,
                            },
                        )?;
                        changed = true;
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
                    if resource
                        .as_ref()
                        .is_some_and(|resource| !self.runtime.is_resource_current(resource))
                    {
                        continue;
                    }
                    if let Some(action) = on_err {
                        self.runtime.dispatch_with_input(
                            action,
                            WidgetId::from_u128(0),
                            &fission_core::ActionInput::CapabilityErr {
                                capability: capability_name,
                                req_id,
                                payload,
                                message,
                            },
                        )?;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        Ok(changed)
    }

    fn build_widget_tree(&mut self, viewport: LayoutSize) -> Result<Widget> {
        let state = self
            .runtime
            .get_global_state::<S>()
            .context("terminal app state is missing")?;
        let view = View::new(
            state,
            &self.runtime.runtime_state,
            &self.env,
            self.last_snapshot.as_ref(),
        );
        let mut ctx = BuildCtx::<S>::new();
        let tree = fission_core::build::enter_with_root(&mut ctx, &view, self.root_id, || {
            self.root.clone().into()
        });
        let tree = fission_core::internal::resolve_widget_identities_owned(tree, self.root_id);

        self.runtime.clear_reducers();
        let motion_declarations = ctx.take_motion_declarations();
        let video_nodes = ctx.take_video_registrations();
        let web_nodes = ctx.take_web_registrations();
        let portals_with_ids = ctx.take_portals();
        if let Some(fission_core::RouteBuildOutcome::Redirect(redirect)) = ctx.take_route_outcome()
        {
            let destination = RouteLocation::from_route(&redirect.destination);
            if destination.logical_route() == self.env.current_route.logical_route() {
                eprintln!(
                    "protected route redirects to its current location `{}`",
                    redirect.destination
                );
            } else {
                self.runtime
                    .queue_runtime_effect(RuntimeEffect::Navigate(redirect.navigation_command()));
            }
        }
        self.runtime.absorb_registry(ctx.registry);
        self.runtime
            .sync_motion_declarations(&motion_declarations, self.last_snapshot.as_ref());
        self.runtime.sync_video_nodes(&video_nodes);
        self.runtime.sync_web_nodes(&web_nodes);

        let portals = portals_with_ids
            .into_iter()
            .map(|(id, node)| {
                if let Some(id) = id {
                    let wrapper_id = fission_ir::WidgetId::derived(id.as_u128(), &[0x0000_F001]);
                    Container::new(node)
                        .width(viewport.width)
                        .height(viewport.height)
                        .id(wrapper_id)
                } else {
                    node
                }
            })
            .collect::<Vec<_>>();

        if portals.is_empty() {
            Ok(tree)
        } else {
            Ok(Overlay {
                id: None,
                content: Container::new(tree)
                    .width(viewport.width)
                    .height(viewport.height)
                    .into(),
                overlay: ZStack {
                    id: None,
                    children: portals,
                }
                .into(),
            }
            .into())
        }
    }
}

fn terminal_size_or_options(options: &TerminalRunOptions) -> Result<(u16, u16)> {
    let (term_width, term_height) = terminal::size().unwrap_or((100, 32));
    Ok((
        options.width.unwrap_or(term_width).max(1),
        options.height.unwrap_or(term_height).max(1),
    ))
}

fn render_to_terminal(stdout: &mut Stdout, frame: &TerminalFrame, clear: bool) -> Result<()> {
    queue!(stdout, MoveTo(0, 0))?;
    if clear {
        queue!(stdout, Clear(ClearType::All))?;
    }
    for y in 0..frame.height {
        queue!(stdout, MoveTo(0, y))?;
        for x in 0..frame.width {
            let Some(cell) = frame.get(x, y) else {
                continue;
            };
            queue!(
                stdout,
                SetForegroundColor(to_crossterm_color(cell.style.fg)),
                SetBackgroundColor(to_crossterm_color(cell.style.bg)),
                Print(cell.ch)
            )?;
        }
    }
    queue!(stdout, ResetColor)?;
    stdout.flush()?;
    Ok(())
}

fn to_crossterm_color(color: TerminalColor) -> CtColor {
    CtColor::Rgb {
        r: color.r,
        g: color.g,
        b: color.b,
    }
}

fn should_exit_key(code: CtKeyCode, modifiers: KeyModifiers) -> bool {
    matches!(code, CtKeyCode::Esc)
        || matches!(code, CtKeyCode::Char('q'))
        || (matches!(code, CtKeyCode::Char('c')) && modifiers.contains(KeyModifiers::CONTROL))
}

fn map_key_event(
    code: CtKeyCode,
    kind: KeyEventKind,
    modifiers: KeyModifiers,
) -> Option<InputEvent> {
    let key_code = match code {
        CtKeyCode::Backspace => KeyCode::Backspace,
        CtKeyCode::Enter => KeyCode::Enter,
        CtKeyCode::Left => KeyCode::Left,
        CtKeyCode::Right => KeyCode::Right,
        CtKeyCode::Up => KeyCode::Up,
        CtKeyCode::Down => KeyCode::Down,
        CtKeyCode::Home => KeyCode::Home,
        CtKeyCode::End => KeyCode::End,
        CtKeyCode::PageUp => KeyCode::PageUp,
        CtKeyCode::PageDown => KeyCode::PageDown,
        CtKeyCode::Tab | CtKeyCode::BackTab => KeyCode::Tab,
        CtKeyCode::Delete => KeyCode::Delete,
        CtKeyCode::Insert
        | CtKeyCode::F(_)
        | CtKeyCode::Null
        | CtKeyCode::CapsLock
        | CtKeyCode::ScrollLock
        | CtKeyCode::NumLock
        | CtKeyCode::PrintScreen
        | CtKeyCode::Pause
        | CtKeyCode::Menu
        | CtKeyCode::KeypadBegin
        | CtKeyCode::Media(_)
        | CtKeyCode::Modifier(_) => return None,
        CtKeyCode::Esc => KeyCode::Escape,
        CtKeyCode::Char(' ') => KeyCode::Space,
        CtKeyCode::Char(ch) => KeyCode::Char(ch),
    };
    let modifiers = modifier_bits(modifiers);
    match kind {
        KeyEventKind::Press | KeyEventKind::Repeat => Some(InputEvent::Keyboard(KeyEvent::Down {
            key_code,
            modifiers,
        })),
        KeyEventKind::Release => Some(InputEvent::Keyboard(KeyEvent::Up {
            key_code,
            modifiers,
        })),
    }
}

fn map_mouse_event(
    kind: MouseEventKind,
    column: u16,
    row: u16,
    modifiers: KeyModifiers,
) -> Option<InputEvent> {
    let point = LayoutPoint::new(f32::from(column), f32::from(row));
    let modifiers = modifier_bits(modifiers);
    match kind {
        MouseEventKind::Down(button) => Some(InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: map_mouse_button(button),
            modifiers,
        })),
        MouseEventKind::Up(button) => Some(InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: map_mouse_button(button),
            modifiers,
        })),
        MouseEventKind::Drag(_) | MouseEventKind::Moved => {
            Some(InputEvent::Pointer(PointerEvent::Move {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                modifiers,
            }))
        }
        MouseEventKind::ScrollDown => Some(InputEvent::Pointer(PointerEvent::Scroll {
            delta_mode: Default::default(),
            phase: Default::default(),
            point,
            delta: LayoutPoint::new(0.0, 3.0),
            modifiers,
        })),
        MouseEventKind::ScrollUp => Some(InputEvent::Pointer(PointerEvent::Scroll {
            delta_mode: Default::default(),
            phase: Default::default(),
            point,
            delta: LayoutPoint::new(0.0, -3.0),
            modifiers,
        })),
        MouseEventKind::ScrollLeft => Some(InputEvent::Pointer(PointerEvent::Scroll {
            delta_mode: Default::default(),
            phase: Default::default(),
            point,
            delta: LayoutPoint::new(-3.0, 0.0),
            modifiers,
        })),
        MouseEventKind::ScrollRight => Some(InputEvent::Pointer(PointerEvent::Scroll {
            delta_mode: Default::default(),
            phase: Default::default(),
            point,
            delta: LayoutPoint::new(3.0, 0.0),
            modifiers,
        })),
    }
}

fn map_mouse_button(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
    }
}

fn modifier_bits(modifiers: KeyModifiers) -> u8 {
    let mut bits = 0;
    if modifiers.contains(KeyModifiers::SHIFT) {
        bits |= fission_core::event::MOD_SHIFT;
    }
    if modifiers.contains(KeyModifiers::ALT) {
        bits |= fission_core::event::MOD_ALT;
    }
    if modifiers.contains(KeyModifiers::CONTROL) {
        bits |= fission_core::event::MOD_CTRL;
    }
    if modifiers.contains(KeyModifiers::SUPER) {
        bits |= fission_core::event::MOD_SUPER;
    }
    bits
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter(stdout: &mut Stdout) -> Result<Self> {
        terminal::enable_raw_mode()?;
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture, Hide)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = stdout();
        let _ = execute!(
            stdout,
            Show,
            ResetColor,
            DisableMouseCapture,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    use fission_core::{NavigationRequested, ShellRouteChanged};

    #[derive(Debug, Default)]
    struct RouteState {
        path: String,
        changes: usize,
    }

    impl GlobalState for RouteState {}

    fn route_changed(
        state: &mut RouteState,
        action: ShellRouteChanged,
        _ctx: &mut fission_core::ReducerContext<'_, '_, '_, RouteState>,
    ) {
        state.path = action.location.pathname;
        state.changes += 1;
    }

    #[test]
    fn terminal_dispatches_initial_and_programmatic_route_changes() {
        let mut app = TerminalApp::<RouteState, _>::new(fission_core::ui::Text::new("route"))
            .configure_env(|env| env.current_route = RouteLocation::new("/initial"))
            .with_route_handler(route_changed);

        app.render_frame(40, 10).expect("initial frame");
        assert_eq!(
            app.runtime.get_global_state::<RouteState>().unwrap().path,
            "/initial"
        );

        app.runtime
            .dispatch(
                NavigationRequested::new(NavigationCommand::Push("/next".into())).into(),
                WidgetId::from_u128(0),
            )
            .expect("navigation action");
        app.process_navigation().expect("process navigation");
        let state = app.runtime.get_global_state::<RouteState>().unwrap();
        assert_eq!(state.path, "/next");
        assert_eq!(state.changes, 2);
    }

    #[test]
    fn terminal_accepts_the_common_environment_and_startup_contract() {
        let mut env = Env::default();
        env.current_route = RouteLocation::new("/initial");
        let mut app = TerminalApp::<RouteState, _>::new(fission_core::ui::Text::new("route"))
            .with_env(env)
            .with_state_init(|state| state.path = "/prepared".into())
            .with_route_handler(route_changed)
            .with_startup_action(ShellRouteChanged {
                location: RouteLocation::new("/startup"),
            });

        app.render_frame(40, 10).expect("initial frame");
        let state = app.runtime.get_global_state::<RouteState>().unwrap();
        assert_eq!(state.path, "/startup");
        assert_eq!(state.changes, 2);
        assert_eq!(app.env.current_route.pathname, "/initial");
    }
}

#[cfg(all(test, not(feature = "store")))]
mod download_tests {
    use super::*;
    use fission_core::capability::OperationCapabilityInvocation;
    use fission_core::registry::Handler;
    use fission_core::{
        CapabilityInvocationPayload, DataStreamId, DownloadFileRequest, EffectEnvelope,
        FileSystemError, FileWriteSource, DOWNLOAD_FILE,
    };

    #[derive(Debug, Default)]
    struct DownloadState {
        errors: Vec<FileSystemError>,
    }

    impl GlobalState for DownloadState {}

    #[test]
    fn terminal_without_store_reports_typed_unsupported_for_downloads() {
        let mut app = TerminalApp::<DownloadState, _>::new(fission_core::ui::Text::new("download"));
        // Use an existing typed action as the effect's callback; this test does
        // not register or dispatch a navigation request.
        let mut registry = ActionRegistry::<DownloadState>::new();
        let record_error: Handler<DownloadState, ShellRouteChanged> = |state, _, ctx| {
            state.errors.push(
                ctx.input
                    .capability_error(DOWNLOAD_FILE)
                    .expect("typed download error"),
            );
        };
        registry.register(record_error);
        app.absorb_registry(registry);

        let unrelated = EffectEnvelope {
            req_id: 1,
            effect: Effect::Runtime(RuntimeEffect::ReleaseResource { resource_id: 23 }),
            on_ok: None,
            on_err: None,
            service_bindings: None,
            resource: None,
        };
        app.runtime.pending_effects.push(unrelated.clone());
        for (index, source) in [
            FileWriteSource::Bytes(vec![3]),
            FileWriteSource::Stream(DataStreamId(5)),
        ]
        .into_iter()
        .enumerate()
        {
            let request = DownloadFileRequest {
                filename: "report.txt".into(),
                content_type: "text/plain".into(),
                source,
            };
            let on_err = ShellRouteChanged {
                location: RouteLocation::new("/download-error"),
            };
            app.runtime.pending_effects.push(EffectEnvelope {
                req_id: index as u64 + 2,
                effect: Effect::Capability(CapabilityInvocationPayload::Operation(
                    OperationCapabilityInvocation {
                        capability_name: DOWNLOAD_FILE.name.into(),
                        request: serde_json::to_vec(&request).expect("encode download request"),
                    },
                )),
                on_ok: None,
                on_err: Some(on_err.into()),
                service_bindings: None,
                resource: None,
            });
        }

        assert!(app.update_state().expect("drain download effects"));
        assert_eq!(app.runtime.pending_effects, vec![unrelated]);
        assert_eq!(
            app.runtime
                .get_global_state::<DownloadState>()
                .unwrap()
                .errors,
            vec![FileSystemError::unsupported("download_file"); 2]
        );
    }
}
