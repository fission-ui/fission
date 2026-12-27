//! Inbound links and notification responses use the same persistent actions
//! as the Web shell. These events are distinct from in-page Router updates.
use super::{BrowserIslandApp, GlobalState, Widget, WidgetId};
use fission_core::{
    registry::IntoHandler, ActionRegistry, DeepLink, DeepLinkConfig, DeepLinkReceived,
    NotificationResponse, NotificationResponseReceived,
};

#[derive(Default)]
pub(super) struct LaunchEvents {
    config: DeepLinkConfig,
    links: Vec<DeepLink>,
    responses: Vec<NotificationResponse>,
}

impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    /// Filter the URL at hydration with the same rules as WebApp.
    pub fn with_deep_link_config(mut self, config: DeepLinkConfig) -> Self {
        self.launch.config = config;
        self
    }

    /// Accept an additional deep-link scheme.
    pub fn with_deep_link_scheme(mut self, scheme: impl Into<String>) -> Self {
        self.launch.config = self.launch.config.scheme(scheme);
        self
    }

    /// Accept an additional launch URL domain.
    pub fn with_deep_link_domain(mut self, domain: impl Into<String>) -> Self {
        self.launch.config = self.launch.config.domain(domain);
        self
    }

    /// Supply an explicit host link in addition to the filtered browser URL.
    pub fn with_startup_deep_link(mut self, link: DeepLink) -> Self {
        self.launch.links.push(link);
        self
    }

    /// Deliver a notification interaction supplied by the launching host.
    pub fn with_startup_notification_response(mut self, response: NotificationResponse) -> Self {
        self.launch.responses.push(response);
        self
    }

    /// Receive startup links through a persistent app reducer.
    pub fn on_deep_link<H>(mut self, handler: H) -> Self
    where
        H: IntoHandler<S, DeepLinkReceived> + Send + Sync + 'static,
    {
        let mut registry = ActionRegistry::<S>::new();
        registry.register(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    /// Receive notification interactions through a persistent app reducer.
    pub fn on_notification_response<H>(mut self, handler: H) -> Self
    where
        H: IntoHandler<S, NotificationResponseReceived> + Send + Sync + 'static,
    {
        let mut registry = ActionRegistry::<S>::new();
        registry.register(handler);
        self.runtime.absorb_persistent_registry(registry);
        self
    }

    pub(super) fn dispatch_launch_events(&mut self) -> anyhow::Result<()> {
        let LaunchEvents {
            config,
            mut links,
            responses,
        } = std::mem::take(&mut self.launch);
        if let Some(url) = self
            .env
            .current_route
            .href
            .as_deref()
            .filter(|url| config.matches(url))
        {
            links.push(
                DeepLink::new(url)
                    .cold_start(true)
                    .source(config.source_for(url)),
            );
        }
        if links.is_empty() && responses.is_empty() {
            return Ok(());
        }
        self.prepare_registry();
        for link in links {
            self.runtime
                .dispatch(DeepLinkReceived { link }.into(), WidgetId::from_u128(0))?;
        }
        for response in responses {
            self.runtime.dispatch(
                NotificationResponseReceived { response }.into(),
                WidgetId::from_u128(0),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::{reduce_with, NotificationId, ReducerContext};

    #[derive(Debug, Default)]
    struct Inbox(Vec<String>);
    impl GlobalState for Inbox {}

    fn link(state: &mut Inbox, event: DeepLinkReceived, _: &mut ReducerContext<Inbox>) {
        state
            .0
            .push(format!("{}:{}", event.link.cold_start, event.link.url));
    }

    fn click(
        state: &mut Inbox,
        event: NotificationResponseReceived,
        _: &mut ReducerContext<Inbox>,
    ) {
        state.0.push(event.response.notification_id.0);
    }

    #[test]
    fn startup_respects_domain_and_path_filters_and_runs_only_once() {
        let mut island = BrowserIslandApp::controller("reader", "mount", Inbox::default())
            .with_deep_link_config(DeepLinkConfig::new().path_prefix("/articles"))
            .with_deep_link_domain("example.test")
            .with_startup_deep_link(DeepLink::new("reader://recent"))
            .with_startup_notification_response(NotificationResponse {
                notification_id: NotificationId::new("issue"),
                ..Default::default()
            })
            .on_deep_link(reduce_with!(link))
            .on_notification_response(reduce_with!(click));
        let boot = r#"{"type":"boot","location":{"pathname":"/articles/1","href":"https://example.test/articles/1"}}"#;
        island.handle(boot).unwrap();
        island.handle(r#"{"type":"route","location":{"pathname":"/articles/2","href":"https://example.test/articles/2"}}"#).unwrap();
        island.handle(boot).unwrap();
        assert_eq!(
            island.runtime.get_global_state::<Inbox>().unwrap().0,
            [
                "false:reader://recent",
                "true:https://example.test/articles/1",
                "issue"
            ]
        );
        for filter in [
            DeepLinkConfig::new().domain("another.test"),
            DeepLinkConfig::new()
                .domain("example.test")
                .path_prefix("/shop"),
        ] {
            let mut other = BrowserIslandApp::controller("other", "other", Inbox::default())
                .with_deep_link_config(filter)
                .on_deep_link(reduce_with!(link));
            other.handle(boot).unwrap();
            assert!(other
                .runtime
                .get_global_state::<Inbox>()
                .unwrap()
                .0
                .is_empty());
        }
    }
}
