use super::*;
use fission_core::{RouteLocation, ShellRouteChanged};

impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    /// Handle same-origin links and navigation commands below this absolute
    /// path in the current document. The prefix matches whole path segments;
    /// out-of-scope URLs keep normal document navigation. Serve deep links on
    /// the server too, so refresh and direct visits still work.
    pub fn with_route_scope(mut self, prefix: impl Into<String>) -> Self {
        self.route_scope = Some(prefix.into());
        self
    }

    /// Mirrors browser location changes into app state alongside Env.current_route.
    pub fn with_route_handler(
        mut self,
        handler: fission_core::registry::Handler<S, ShellRouteChanged>,
    ) -> Self {
        let mut registry = fission_core::ActionRegistry::<S>::new();
        registry.register::<ShellRouteChanged, _>(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    pub(super) fn sync_location(&mut self, message: &Value, boot: bool) -> Result<()> {
        let location = if let Some(value) = message.get("location") {
            serde_json::from_value::<RouteLocation>(value.clone())?
        } else if let Some(route) = message.get("route").and_then(Value::as_str) {
            RouteLocation::from_route(route)
        } else {
            return Ok(());
        };
        if !location.pathname.starts_with('/') || location.pathname.starts_with("//") {
            anyhow::bail!("invalid island location");
        }
        if let Some(prefix) = self.route_scope.as_deref() {
            if !prefix.starts_with('/')
                || prefix.starts_with("//")
                || prefix.contains(['?', '#', '\\'])
                || prefix.split('/').any(|part| matches!(part, "." | ".."))
            {
                anyhow::bail!("expected an absolute path for the island route scope");
            }
        }
        self.current_route_path = location.pathname.clone();
        let changed = self.env.current_route != location;
        self.env.current_route = location.clone();
        if self.route_scope.is_some() && (changed || boot) {
            if boot {
                let initial = self.build_widget();
                self.install_registry(initial.registry);
            }
            self.runtime.dispatch(
                ShellRouteChanged { location }.into(),
                WidgetId::from_u128(0),
            )?;
        }
        Ok(())
    }
}

pub(super) fn browser_navigation_messages(command: NavigationCommand) -> Vec<Value> {
    match command {
        NavigationCommand::Push(url) => vec![json!({
            "type": "navigate",
            "url": url,
            "mode": "full_document"
        })],
        NavigationCommand::Replace(url) => vec![json!({
            "type": "navigate", "url": url, "mode": "replace_document"
        })],
        NavigationCommand::Open(link) if matches!(link.target, LinkTarget::Current) => {
            vec![json!({
                "type": "navigate",
                "url": link.href,
                "mode": "full_document"
            })]
        }
        NavigationCommand::Open(link) => vec![json!({
            "type": "navigate", "url": link.href, "mode": "open", "target": link.target.as_html_target()
        })],
        NavigationCommand::Back => vec![json!({ "type": "navigate", "mode": "go", "delta": -1 })],
        NavigationCommand::Forward => vec![json!({ "type": "navigate", "mode": "go", "delta": 1 })],
        NavigationCommand::Go(delta) => {
            vec![json!({ "type": "navigate", "mode": "go", "delta": delta })]
        }
        NavigationCommand::Reload => vec![json!({ "type": "navigate", "mode": "reload" })],
    }
}
