use crate::render::{ServerRequest, ServerResponse, ServerSession};
use crate::{
    ProgressiveWorker, ServerFormSchema, ServerJobRegistry, ServerRenderPolicy,
    VerifiedServerAction, WasmIsland, WebRoute, WebRouteMode,
};
use anyhow::Result;
use fission_core::authoring::BuildCtx;
use fission_core::registry::{VideoRegistration, WebRegistration};
use fission_core::{
    Action, ActionEnvelope, ActionId, ActionInput, Effect, Env, GlobalState, MotionDeclaration,
    NavigationCommand, NavigationRequested, RuntimeEffect, RuntimeResourceDeclaration,
    RuntimeResourceKind, RuntimeState, View, Widget, WidgetId,
};
use fission_i18n::{I18nRegistry, Locale, TranslationBundle};
use fission_layout::LayoutSize;
use fission_shell_site::{
    CodeHighlightingOptions, DocumentMetadata, DocumentShellConfig, SitePageElement,
};
use fission_theme::{DesignMode, DesignSystem, PackagedFont, Theme};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;

/// Named values captured from dynamic route segments such as `:project_id`.
pub type ServerRouteParams = BTreeMap<String, String>;

pub(crate) type RouteRenderer =
    dyn for<'a> Fn(&ServerRenderContext<'a>) -> Result<ServerRenderedNode> + Send + Sync + 'static;
type RequestEnvSync =
    dyn for<'a> Fn(&ServerEnvContext<'a>, &mut Env) -> Result<()> + Send + Sync + 'static;
type RequestLocaleResolver =
    dyn for<'a> Fn(&ServerEnvContext<'a>) -> Result<Locale> + Send + Sync + 'static;
type RequestDocumentMetadataResolver = dyn for<'a> Fn(&ServerRenderContext<'a>, &WebRoute) -> Result<ServerDocumentMetadata>
    + Send
    + Sync
    + 'static;
type InitialStateLoader<S> =
    dyn for<'a> Fn(&ServerRenderContext<'a>) -> Result<S> + Send + Sync + 'static;
type HttpHandler =
    dyn for<'a> Fn(&ServerHttpContext<'a>) -> Result<ServerResponse> + Send + Sync + 'static;
type BrowserPropsResolver = dyn for<'a> Fn(&ServerRenderContext<'a>) -> Result<BTreeMap<String, Value>>
    + Send
    + Sync
    + 'static;
type ServerFormDecoder =
    dyn Fn(&ActionEnvelope, &[(String, String)]) -> Result<ActionEnvelope> + Send + Sync + 'static;

#[derive(Clone)]
pub(crate) struct ServerFormActionBinding {
    schema: ServerFormSchema,
    decode: Arc<ServerFormDecoder>,
}

impl ServerFormActionBinding {
    pub(crate) fn decode(
        &self,
        signed_action: &ActionEnvelope,
        submitted: &[(String, String)],
    ) -> Result<ActionEnvelope> {
        let normalized = self.schema.normalize(submitted)?;
        (self.decode)(signed_action, &normalized)
    }
}

#[derive(Debug)]
pub(crate) struct ServerRenderedNode {
    pub node: Widget,
    pub resources: Vec<RuntimeResourceDeclaration>,
    pub motion_declarations: Vec<MotionDeclaration>,
    pub video_registrations: Vec<VideoRegistration>,
    pub web_registrations: Vec<WebRegistration>,
    pub portals: Vec<(Option<WidgetId>, Widget)>,
    pub navigation: Option<NavigationCommand>,
}

#[derive(Clone)]
/// Request information available while selecting locale and constructing `Env`.
pub struct ServerEnvContext<'a> {
    /// Root directory of the server application.
    pub project_dir: &'a Path,
    /// Concrete normalized request path.
    pub route_path: &'a str,
    /// Base document theme before request-specific synchronization.
    pub theme: &'a Theme,
    /// Logical viewport used for server layout.
    pub viewport_size: LayoutSize,
    /// Registry of jobs executable during server rendering.
    pub jobs: &'a ServerJobRegistry,
    /// Current normalized HTTP request.
    pub request: &'a ServerRequest,
    /// Session resolved for the request.
    pub session: &'a ServerSession,
    /// Verified action being handled, when this is an action submission.
    pub action: Option<&'a VerifiedServerAction>,
    /// Maximum reducer/resource rebuild passes allowed for this request.
    pub render_pass_limit: usize,
    /// Configured fallback locale identifier.
    pub default_locale: &'a str,
    /// Values captured from dynamic route segments.
    pub route_params: ServerRouteParams,
}

#[derive(Clone)]
/// Complete request context supplied to route state factories and renderers.
pub struct ServerRenderContext<'a> {
    /// Root directory of the server application.
    pub project_dir: &'a Path,
    /// Concrete normalized request path.
    pub route_path: &'a str,
    /// Theme selected for this request.
    pub theme: &'a Theme,
    /// Logical viewport used for server layout.
    pub viewport_size: LayoutSize,
    /// Registry of server-executable jobs.
    pub jobs: &'a ServerJobRegistry,
    /// Current normalized HTTP request.
    pub request: &'a ServerRequest,
    /// Session resolved for the request.
    pub session: &'a ServerSession,
    /// Verified action being handled, when present.
    pub action: Option<&'a VerifiedServerAction>,
    /// Maximum reducer/resource rebuild passes allowed for this request.
    pub render_pass_limit: usize,
    /// Configured fallback locale identifier.
    pub default_locale: &'a str,
    /// Values captured from dynamic route segments.
    pub route_params: ServerRouteParams,
    #[cfg(feature = "store")]
    pub(crate) store: Option<&'a (dyn fission_store::StoreProvider + Send + Sync)>,
    #[cfg(feature = "store-sql")]
    pub(crate) sql_store: Option<&'a (dyn fission_store::SqlStoreProvider + Send + Sync)>,
    pub(crate) env: &'a Env,
    pub(crate) response_status: &'a AtomicU16,
}

impl<'a> ServerRenderContext<'a> {
    /// Returns the request-specific environment used to build widgets.
    pub fn env(&self) -> &'a Env {
        self.env
    }

    /// Selects the HTTP status returned with the rendered route.
    ///
    /// This can be used by a route to render a Fission error page while still
    /// returning an appropriate status such as 404 or 403.
    pub fn set_response_status(&self, status: u16) {
        self.response_status.store(status, Ordering::Relaxed);
    }
}

#[derive(Clone)]
/// Minimal request context supplied to custom HTTP and form handlers.
pub struct ServerHttpContext<'a> {
    /// Root directory of the server application.
    pub project_dir: &'a Path,
    /// Current normalized HTTP request.
    pub request: &'a ServerRequest,
    /// Session resolved for the request.
    pub session: &'a ServerSession,
    /// Parameters captured from a dynamic handler path such as `/api/items/:id`.
    pub route_params: ServerRouteParams,
}

/// Request-specific browser and social metadata for one rendered route.
pub type ServerDocumentMetadata = DocumentMetadata;

#[derive(Clone)]
pub(crate) struct ServerRouteEntry {
    pub route: WebRoute,
    pub matcher: ServerRouteMatcher,
    pub render: Arc<RouteRenderer>,
    worker_props: BTreeMap<String, Arc<BrowserPropsResolver>>,
    island_props: BTreeMap<String, Arc<BrowserPropsResolver>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ServerRouteMatcher {
    Exact,
    Dynamic { pattern: String },
    Prefix { prefix: String },
}

impl ServerRouteMatcher {
    pub(crate) fn match_request(
        &self,
        route_path: &str,
        request_path: &str,
    ) -> Option<ServerRouteParams> {
        match self {
            Self::Exact => (route_path == request_path).then(ServerRouteParams::new),
            Self::Dynamic { pattern } => match_dynamic_route(pattern, request_path),
            Self::Prefix { prefix } => (request_path.starts_with(prefix)
                && request_path.len() > prefix.len())
            .then(ServerRouteParams::new),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ServerRouteMatch {
    pub path: String,
    pub params: ServerRouteParams,
}

impl ServerRouteEntry {
    pub(crate) fn has_request_scoped_browser_props(&self) -> bool {
        !self.worker_props.is_empty() || !self.island_props.is_empty()
    }

    pub(crate) fn match_request(&self, request_path: &str) -> Option<ServerRouteMatch> {
        self.matcher
            .match_request(&self.route.path, request_path)
            .map(|params| ServerRouteMatch {
                path: request_path.to_string(),
                params,
            })
    }

    pub(crate) fn browser_artifacts(
        &self,
        ctx: &ServerRenderContext<'_>,
    ) -> Result<(Vec<ProgressiveWorker>, Vec<WasmIsland>)> {
        let mut workers = self.route.workers.clone();
        for worker in &mut workers {
            if let Some(resolve) = self.worker_props.get(&worker.id) {
                worker.props = resolve(ctx)?;
            }
        }
        let mut islands = self.route.islands.clone();
        for island in &mut islands {
            if let Some(resolve) = self.island_props.get(&island.id) {
                island.props = resolve(ctx)?;
            }
        }
        Ok((workers, islands))
    }
}

#[derive(Clone)]
pub(crate) struct ServerHttpHandlerEntry {
    pub method: String,
    pub path: String,
    pub matcher: ServerRouteMatcher,
    pub handler: Arc<HttpHandler>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CacheInvalidationEndpoint {
    pub path: String,
    pub bearer_token: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// Directory mounted below a public URL prefix.
pub struct StaticMount {
    /// Normalized public path prefix.
    pub url_prefix: String,
    /// Filesystem directory from which files are served.
    pub directory: PathBuf,
    /// Optional index filename for application-style mounts.
    pub index_file: Option<String>,
    /// Whether unresolved paths fall back to the index file for SPA routing.
    pub fallback_to_index: bool,
}

#[derive(Clone)]
/// Builder describing an SSR application, its document environment, and routes.
pub struct FissionServerApp {
    pub(crate) project_name: String,
    pub(crate) project_dir: std::path::PathBuf,
    pub(crate) document: DocumentShellConfig,
    pub(crate) request_env_sync: Option<Arc<RequestEnvSync>>,
    pub(crate) locale_resolver: Option<Arc<RequestLocaleResolver>>,
    pub(crate) document_metadata_resolver: Option<Arc<RequestDocumentMetadataResolver>>,
    pub(crate) footer: Option<Arc<RouteRenderer>>,
    pub(crate) default_locale: Locale,
    pub(crate) jobs: ServerJobRegistry,
    pub(crate) routes: Vec<ServerRouteEntry>,
    pub(crate) http_handlers: Vec<ServerHttpHandlerEntry>,
    pub(crate) form_actions: BTreeMap<(String, ActionId), ServerFormActionBinding>,
    pub(crate) cache_invalidation_endpoints: Vec<CacheInvalidationEndpoint>,
    pub(crate) static_mounts: Vec<StaticMount>,
    #[cfg(feature = "store-sqlite-web")]
    pub(crate) browser_sqlite_app_id: Option<String>,
    #[cfg(feature = "store")]
    pub(crate) store: Option<Arc<dyn fission_store::StoreProvider + Send + Sync>>,
    #[cfg(feature = "store-sql")]
    pub(crate) sql_store: Option<Arc<dyn fission_store::SqlStoreProvider + Send + Sync>>,
    #[cfg(feature = "store")]
    pub(crate) store_initialization_error: Option<String>,
}

impl FissionServerApp {
    /// Creates an SSR app with default environment, jobs, and route inventory.
    ///
    /// When native SQLite storage is enabled, the default provider is prepared
    /// here and any initialization failure is retained for explicit reporting.
    pub fn new(project_name: impl Into<String>) -> Self {
        let project_name = project_name.into();
        #[cfg(feature = "store-sqlite-native")]
        let (store, sql_store, store_initialization_error) =
            match fission_shell::store_host::default_native_store(&project_name) {
                Ok(provider) => {
                    let provider = Arc::new(provider);
                    (
                        Some(
                            provider.clone() as Arc<dyn fission_store::StoreProvider + Send + Sync>
                        ),
                        Some(provider as Arc<dyn fission_store::SqlStoreProvider + Send + Sync>),
                        None,
                    )
                }
                Err(error) => (None, None, Some(error.to_string())),
            };
        Self {
            project_name,
            project_dir: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
            document: DocumentShellConfig::new(),
            request_env_sync: None,
            locale_resolver: None,
            document_metadata_resolver: None,
            footer: None,
            default_locale: Locale::from("en"),
            jobs: ServerJobRegistry::new(),
            routes: Vec::new(),
            http_handlers: Vec::new(),
            form_actions: BTreeMap::new(),
            cache_invalidation_endpoints: Vec::new(),
            static_mounts: Vec::new(),
            #[cfg(feature = "store-sqlite-web")]
            browser_sqlite_app_id: None,
            #[cfg(all(feature = "store", not(feature = "store-sqlite-native")))]
            store: None,
            #[cfg(all(feature = "store-sql", not(feature = "store-sqlite-native")))]
            sql_store: None,
            #[cfg(all(feature = "store", not(feature = "store-sqlite-native")))]
            store_initialization_error: None,
            #[cfg(feature = "store-sqlite-native")]
            store,
            #[cfg(feature = "store-sqlite-native")]
            sql_store,
            #[cfg(feature = "store-sqlite-native")]
            store_initialization_error,
        }
    }

    #[cfg(feature = "store")]
    /// Replaces the request-visible key/value storage provider.
    pub fn with_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::StoreProvider + Send + Sync,
    {
        self.store = Some(Arc::new(provider));
        self.store_initialization_error = None;
        self
    }

    #[cfg(feature = "store-sql")]
    /// Replaces both key/value and SQL storage with one SQL-capable provider.
    pub fn with_sql_store_provider<P>(mut self, provider: P) -> Self
    where
        P: fission_store::SqlStoreProvider + Send + Sync,
    {
        let provider = Arc::new(provider);
        self.store = Some(provider.clone());
        self.sql_store = Some(provider);
        self.store_initialization_error = None;
        self
    }

    /// Sets the project root used for configuration, content, and static files.
    pub fn project_dir(mut self, project_dir: impl Into<std::path::PathBuf>) -> Self {
        self.project_dir = project_dir.into();
        self
    }

    /// Sets the base theme used for every request.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.document = self.document.with_theme(theme);
        self
    }

    /// Uses a generated design system's theme and packaged font faces.
    pub fn with_design_system<D: DesignSystem>(mut self, mode: DesignMode) -> Self {
        self.document = self.document.with_design_system::<D>(mode);
        self
    }

    /// Registers packaged font faces for every server-rendered route.
    pub fn with_fonts(mut self, fonts: &'static [PackagedFont]) -> Self {
        self.document = self.document.with_fonts(fonts);
        self
    }

    /// Selects how SSR HTML output delivers packaged fonts.
    pub fn with_font_delivery(mut self, delivery: fission_shell_site::WebFontDelivery) -> Self {
        self.document = self.document.with_font_delivery(delivery);
        self
    }

    /// Replaces the complete base environment cloned for each request.
    ///
    /// This is the SSR equivalent of `WebApp::with_env` and is the normal way to
    /// install translation bundles or other immutable environment services.
    pub fn with_env(mut self, env: Env) -> Self {
        self.document = self.document.with_env(env);
        self
    }

    /// Configures light and dark themes for browser-side theme switching.
    ///
    /// SSR renders the selected default mode initially, emits both theme
    /// variable sets in `/site.css`, and lets the standard Fission site
    /// enhancement script persist user changes in local storage.
    pub fn light_dark_themes(
        mut self,
        light: Theme,
        dark: Theme,
        default_mode: DesignMode,
    ) -> Self {
        self.document = self
            .document
            .with_light_dark_themes(light, dark, default_mode);
        self
    }

    /// Replaces the internationalization registry in the base environment.
    pub fn i18n(mut self, i18n: I18nRegistry) -> Self {
        self.document = self.document.with_i18n(i18n);
        self
    }

    /// Adds or replaces one locale's translation bundle.
    pub fn translation_bundle(mut self, bundle: TranslationBundle) -> Self {
        self.document = self.document.with_translation_bundle(bundle);
        self
    }

    /// Selects the fallback locale used when a request resolver does not override it.
    pub fn default_locale(mut self, locale: impl Into<Locale>) -> Self {
        let locale = locale.into();
        let mut env = self.document.env().clone();
        env.locale = locale.clone();
        self.document = self.document.with_env(env);
        self.default_locale = locale;
        self
    }

    /// Selects a locale from request, session, route, or other server context.
    pub fn locale_resolver<F>(mut self, resolver: F) -> Self
    where
        F: for<'a> Fn(&ServerEnvContext<'a>) -> Result<Locale> + Send + Sync + 'static,
    {
        self.locale_resolver = Some(Arc::new(resolver));
        self
    }

    /// Resolves request-specific document metadata after locale and environment
    /// selection.
    ///
    /// Use this for localized browser titles and descriptions. It does not
    /// change route matching or the route inventory's canonical default title.
    pub fn document_metadata<F>(mut self, resolver: F) -> Self
    where
        F: for<'a> Fn(&ServerRenderContext<'a>, &WebRoute) -> Result<ServerDocumentMetadata>
            + Send
            + Sync
            + 'static,
    {
        self.document_metadata_resolver = Some(Arc::new(resolver));
        self
    }

    /// Mutates a fresh request environment after locale selection.
    ///
    /// Use this for request-scoped presentation values. It runs once per request
    /// rather than once per client frame, which is the intentional SSR lifetime.
    pub fn with_request_env<F>(mut self, sync: F) -> Self
    where
        F: for<'a> Fn(&ServerEnvContext<'a>, &mut Env) -> Result<()> + Send + Sync + 'static,
    {
        self.request_env_sync = Some(Arc::new(sync));
        self
    }

    /// Replaces the registry of jobs available during server rendering.
    pub fn jobs(mut self, jobs: ServerJobRegistry) -> Self {
        self.jobs = jobs;
        self
    }

    /// Appends trusted application CSS to every rendered document.
    pub fn user_css(mut self, css: impl Into<String>) -> Self {
        self.document = self.document.with_user_css(css);
        self
    }

    /// Adds trusted document-level markup to matching server-rendered routes.
    ///
    /// This is the SSR counterpart to `FissionSite::page_element` and is
    /// intended for host-owned concerns such as consent managers, verification
    /// tags, preloads, and deferred scripts that do not have widget semantics.
    pub fn page_element(mut self, element: SitePageElement) -> Self {
        self.document = self.document.with_page_element(element);
        self
    }

    /// Configures the favicon links emitted into every rendered document.
    pub fn favicon(mut self, href: impl Into<String>) -> Self {
        self.document = self.document.with_favicon(href);
        self
    }

    /// Configures conditional syntax-highlighting assets for rendered pages.
    pub fn code_highlighting(mut self, options: CodeHighlightingOptions) -> Self {
        self.document = self.document.with_code_highlighting(options);
        self
    }

    /// Adds trusted markup near the end of `<head>` on every rendered route.
    pub fn head_html(self, html: impl Into<String>) -> Self {
        self.page_element(SitePageElement::head(html))
    }

    /// Adds trusted markup near the end of `<body>` on every rendered route.
    pub fn body_end_html(self, html: impl Into<String>) -> Self {
        self.page_element(SitePageElement::body_end(html))
    }

    /// Serves Fission's browser SQLite worker and installs it before module
    /// islands hydrate. Use a stable application ID; changing it changes the
    /// browser storage namespace. Configure cross-origin isolation on the host
    /// for routes using SQLite.
    #[cfg(feature = "store-sqlite-web")]
    pub fn with_browser_sqlite(mut self, application_id: impl Into<String>) -> Self {
        self.browser_sqlite_app_id = Some(application_id.into());
        self
    }

    pub(crate) fn browser_sqlite_app_id(&self) -> Option<&str> {
        #[cfg(feature = "store-sqlite-web")]
        return self.browser_sqlite_app_id.as_deref();
        #[cfg(not(feature = "store-sqlite-web"))]
        None
    }

    /// Appends a retained Fission footer to every server-rendered route.
    pub fn footer_widget<S, W>(mut self, widget: W) -> Self
    where
        S: GlobalState + Default + 'static,
        W: Clone + Into<Widget> + Send + Sync + 'static,
    {
        let widget = Arc::new(widget);
        self.footer = Some(Arc::new(move |ctx| {
            render_widget_node::<S, W>(widget.as_ref(), ctx, S::default())
        }));
        self
    }

    /// Registers a synchronous custom HTTP handler for a method and path.
    ///
    /// Segments prefixed with `:` capture dynamic route parameters. Exact
    /// handlers take precedence over dynamic handlers for the same request.
    pub fn http_handler<F>(
        mut self,
        method: impl Into<String>,
        path: impl Into<String>,
        handler: F,
    ) -> Self
    where
        F: for<'a> Fn(&ServerHttpContext<'a>) -> Result<ServerResponse> + Send + Sync + 'static,
    {
        let path = normalize_server_path(&path.into());
        self.http_handlers.push(ServerHttpHandlerEntry {
            method: method.into().to_ascii_uppercase(),
            matcher: matcher_for_route_path(&path),
            path,
            handler: Arc::new(handler),
        });
        self
    }

    /// Registers a convenience POST handler for an HTML form endpoint.
    pub fn form_post<F>(self, path: impl Into<String>, handler: F) -> Self
    where
        F: for<'a> Fn(&ServerHttpContext<'a>) -> Result<ServerResponse> + Send + Sync + 'static,
    {
        self.http_handler("POST", path, handler)
    }

    /// Registers a typed decoder for one signed server action form.
    ///
    /// Assign the same logical id to each [`fission_core::ui::TextInput`]'s
    /// `form_id` and to the submit button with `Button::form_id`. The schema
    /// rejects controls that were not declared
    /// and enforces scalar, boolean, and repeated-value cardinality before the
    /// typed form value is deserialized.
    pub fn form_action<P, A, F>(mut self, schema: ServerFormSchema, create_action: F) -> Self
    where
        P: DeserializeOwned + 'static,
        A: Action,
        F: Fn(P) -> A + Send + Sync + 'static,
    {
        let key = (schema.id.clone(), A::static_id());
        let form_id = schema.id.clone();
        let binding = ServerFormActionBinding {
            schema,
            decode: Arc::new(move |_signed_action, submitted| {
                let encoded = form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(submitted.iter().map(|(name, value)| (name, value)))
                    .finish();
                let form = serde_html_form::from_str::<P>(&encoded)
                    .map_err(|error| anyhow::anyhow!("invalid typed server form: {error}"))?;
                Ok(create_action(form).into())
            }),
        };
        assert!(
            self.form_actions.insert(key, binding).is_none(),
            "server form action `{form_id}` was registered more than once for this action type"
        );
        self
    }

    /// Registers a typed signed form decoder that retains the action payload
    /// created while rendering the original request.
    ///
    /// Use this when the submit action already contains trusted context such
    /// as an OAuth request, return destination, or entity identifier. The
    /// callback receives that verified action together with the validated
    /// browser-editable form fields and returns the final action to dispatch.
    /// The action type and identity cannot change.
    pub fn form_action_with_context<P, A, F>(
        mut self,
        schema: ServerFormSchema,
        create_action: F,
    ) -> Self
    where
        P: DeserializeOwned + 'static,
        A: Action,
        F: Fn(A, P) -> A + Send + Sync + 'static,
    {
        let key = (schema.id.clone(), A::static_id());
        let form_id = schema.id.clone();
        let binding = ServerFormActionBinding {
            schema,
            decode: Arc::new(move |signed_action, submitted| {
                if signed_action.id != A::static_id() {
                    anyhow::bail!("signed server form action type changed");
                }
                let context =
                    serde_json::from_slice::<A>(&signed_action.payload).map_err(|error| {
                        anyhow::anyhow!("invalid signed server form action: {error}")
                    })?;
                let encoded = form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(submitted.iter().map(|(name, value)| (name, value)))
                    .finish();
                let form = serde_html_form::from_str::<P>(&encoded)
                    .map_err(|error| anyhow::anyhow!("invalid typed server form: {error}"))?;
                Ok(create_action(context, form).into())
            }),
        };
        assert!(
            self.form_actions.insert(key, binding).is_none(),
            "server form action `{form_id}` was registered more than once for this action type"
        );
        self
    }

    /// Adds a bearer-protected endpoint that invalidates configured cache entries.
    pub fn cache_invalidation_endpoint(
        mut self,
        path: impl Into<String>,
        bearer_token: impl Into<String>,
    ) -> Self {
        self.cache_invalidation_endpoints
            .push(CacheInvalidationEndpoint {
                path: normalize_server_path(&path.into()),
                bearer_token: bearer_token.into(),
            });
        self
    }

    /// Mounts a directory of files below a URL prefix without index fallback.
    pub fn static_dir(
        mut self,
        url_prefix: impl Into<String>,
        directory: impl Into<PathBuf>,
    ) -> Self {
        self.static_mounts.push(StaticMount {
            url_prefix: normalize_mount_prefix(&url_prefix.into()),
            directory: directory.into(),
            index_file: None,
            fallback_to_index: false,
        });
        self
    }

    /// Mounts a browser SPA and falls back to its index file for deep links.
    pub fn static_app(
        mut self,
        url_prefix: impl Into<String>,
        directory: impl Into<PathBuf>,
        index_file: impl Into<String>,
    ) -> Self {
        self.static_mounts.push(StaticMount {
            url_prefix: normalize_mount_prefix(&url_prefix.into()),
            directory: directory.into(),
            index_file: Some(index_file.into()),
            fallback_to_index: true,
        });
        self
    }

    /// Registers an exact or parameterized widget route with default state.
    pub fn route_widget<S, W>(
        self,
        path: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<Option<String>>,
        mode: WebRouteMode,
        widget: W,
    ) -> Self
    where
        S: GlobalState + Default + 'static,
        W: Clone + Into<Widget> + Send + Sync + 'static,
    {
        self.route_widget_with_state(path, title, description, mode, widget, |_| Ok(S::default()))
    }

    /// Registers a widget route whose initial state is loaded per request.
    ///
    /// Dynamic `:segments` are exposed through `ServerRenderContext::route_params`.
    pub fn route_widget_with_state<S, W, F>(
        mut self,
        path: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<Option<String>>,
        mode: WebRouteMode,
        widget: W,
        initial_state: F,
    ) -> Self
    where
        S: GlobalState + 'static,
        W: Clone + Into<Widget> + Send + Sync + 'static,
        F: for<'a> Fn(&ServerRenderContext<'a>) -> Result<S> + Send + Sync + 'static,
    {
        let widget = Arc::new(widget);
        let initial_state: Arc<InitialStateLoader<S>> = Arc::new(initial_state);
        let route_path = normalize_server_path(&path.into());
        self.routes.push(ServerRouteEntry {
            route: WebRoute {
                path: route_path.clone(),
                title: title.into(),
                description: description.into(),
                mode,
                workers: Vec::new(),
                islands: Vec::new(),
                structured_data: Vec::new(),
            },
            matcher: matcher_for_route_path(&route_path),
            render: Arc::new(move |ctx| {
                let state = initial_state(ctx)?;
                render_widget_node::<S, W>(widget.as_ref(), ctx, state)
            }),
            worker_props: BTreeMap::new(),
            island_props: BTreeMap::new(),
        });
        self
    }

    /// Registers a prefix route whose initial state is loaded per request.
    pub fn route_prefix_widget_with_state<S, W, F>(
        mut self,
        path_prefix: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<Option<String>>,
        mode: WebRouteMode,
        widget: W,
        initial_state: F,
    ) -> Self
    where
        S: GlobalState + 'static,
        W: Clone + Into<Widget> + Send + Sync + 'static,
        F: for<'a> Fn(&ServerRenderContext<'a>) -> Result<S> + Send + Sync + 'static,
    {
        let prefix = normalize_server_path(&path_prefix.into());
        let widget = Arc::new(widget);
        let initial_state: Arc<InitialStateLoader<S>> = Arc::new(initial_state);
        self.routes.push(ServerRouteEntry {
            route: WebRoute {
                path: prefix.clone(),
                title: title.into(),
                description: description.into(),
                mode,
                workers: Vec::new(),
                islands: Vec::new(),
                structured_data: Vec::new(),
            },
            matcher: ServerRouteMatcher::Prefix { prefix },
            render: Arc::new(move |ctx| {
                let state = initial_state(ctx)?;
                render_widget_node::<S, W>(widget.as_ref(), ctx, state)
            }),
            worker_props: BTreeMap::new(),
            island_props: BTreeMap::new(),
        });
        self
    }

    /// Attaches a progressive browser worker to an existing route.
    pub fn worker(mut self, path: &str, worker: ProgressiveWorker) -> Self {
        let path = normalize_server_path(path);
        if let Some(route) = self
            .routes
            .iter_mut()
            .find(|entry| entry.route.path == path)
        {
            route.route.workers.push(worker);
        }
        self
    }

    /// Attaches a worker whose public initialization properties are resolved
    /// independently for every rendered request.
    pub fn worker_with_props<P, F>(
        mut self,
        path: &str,
        worker: ProgressiveWorker,
        resolve: F,
    ) -> Self
    where
        P: Serialize,
        F: for<'a> Fn(&ServerRenderContext<'a>) -> Result<P> + Send + Sync + 'static,
    {
        let path = normalize_server_path(path);
        if let Some(route) = self
            .routes
            .iter_mut()
            .find(|entry| entry.route.path == path)
        {
            let id = worker.id.clone();
            route.route.workers.push(worker);
            route.worker_props.insert(
                id,
                Arc::new(move |ctx| serialize_browser_props(resolve(ctx)?)),
            );
        }
        self
    }

    /// Attaches a WebAssembly island to an existing route.
    pub fn island(mut self, path: &str, island: WasmIsland) -> Self {
        let path = normalize_server_path(path);
        if let Some(route) = self
            .routes
            .iter_mut()
            .find(|entry| entry.route.path == path)
        {
            route.route.islands.push(island);
        }
        self
    }

    /// Attaches an island whose public initialization properties are resolved
    /// independently for every rendered request.
    pub fn island_with_props<P, F>(mut self, path: &str, island: WasmIsland, resolve: F) -> Self
    where
        P: Serialize,
        F: for<'a> Fn(&ServerRenderContext<'a>) -> Result<P> + Send + Sync + 'static,
    {
        let path = normalize_server_path(path);
        if let Some(route) = self
            .routes
            .iter_mut()
            .find(|entry| entry.route.path == path)
        {
            let id = island.id.clone();
            route.route.islands.push(island);
            route.island_props.insert(
                id,
                Arc::new(move |ctx| serialize_browser_props(resolve(ctx)?)),
            );
        }
        self
    }

    /// Registers a conventional uncached server-rendered widget route.
    pub fn server_route_widget<S, W>(
        self,
        path: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<Option<String>>,
        widget: W,
    ) -> Self
    where
        S: GlobalState + Default + 'static,
        W: Clone + Into<Widget> + Send + Sync + 'static,
    {
        self.route_widget::<S, W>(
            path,
            title,
            description,
            WebRouteMode::Server(ServerRenderPolicy::default()),
            widget,
        )
    }

    /// Returns a cloned inventory of registered public route metadata.
    pub fn routes(&self) -> Vec<WebRoute> {
        self.routes
            .iter()
            .map(|entry| entry.route.clone())
            .collect()
    }

    /// Attaches serialized JSON-LD documents to an existing route.
    pub fn with_route_structured_data<I, S>(mut self, path: impl Into<String>, data: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let path = normalize_server_path(&path.into());
        let serialized = data.into_iter().map(Into::into).collect::<Vec<String>>();
        for entry in &mut self.routes {
            if entry.route.path == path {
                entry.route.structured_data = serialized.clone();
            }
        }
        self
    }

    pub(crate) fn find_route(&self, path: &str) -> Option<&ServerRouteEntry> {
        let path = normalize_server_path(path);
        self.routes
            .iter()
            .find(|entry| {
                matches!(entry.matcher, ServerRouteMatcher::Exact) && entry.route.path == path
            })
            .or_else(|| {
                self.routes.iter().find(|entry| {
                    matches!(entry.matcher, ServerRouteMatcher::Dynamic { .. })
                        && entry.match_request(&path).is_some()
                })
            })
            .or_else(|| {
                self.routes.iter().find(|entry| {
                    matches!(entry.matcher, ServerRouteMatcher::Prefix { .. })
                        && entry.match_request(&path).is_some()
                })
            })
    }

    pub(crate) fn find_http_handler(
        &self,
        method: &str,
        path: &str,
    ) -> Option<(&ServerHttpHandlerEntry, ServerRouteParams)> {
        let method = method.to_ascii_uppercase();
        let path = normalize_server_path(path);
        self.http_handlers
            .iter()
            .filter(|entry| entry.method == method)
            .find_map(|entry| {
                matches!(entry.matcher, ServerRouteMatcher::Exact)
                    .then(|| entry.matcher.match_request(&entry.path, &path))
                    .flatten()
                    .map(|params| (entry, params))
            })
            .or_else(|| {
                self.http_handlers
                    .iter()
                    .filter(|entry| entry.method == method)
                    .find_map(|entry| {
                        matches!(entry.matcher, ServerRouteMatcher::Dynamic { .. })
                            .then(|| entry.matcher.match_request(&entry.path, &path))
                            .flatten()
                            .map(|params| (entry, params))
                    })
            })
    }

    pub(crate) fn find_cache_invalidation_endpoint(
        &self,
        path: &str,
    ) -> Option<&CacheInvalidationEndpoint> {
        let path = normalize_server_path(path);
        self.cache_invalidation_endpoints
            .iter()
            .find(|entry| entry.path == path)
    }

    pub(crate) fn find_form_action(
        &self,
        form_id: &str,
        action_id: ActionId,
    ) -> Option<&ServerFormActionBinding> {
        self.form_actions.get(&(form_id.to_string(), action_id))
    }

    pub(crate) fn apply_default_route_mode(&mut self, mode: WebRouteMode) {
        for entry in &mut self.routes {
            if matches!(
                entry.route.mode,
                WebRouteMode::Server(ServerRenderPolicy { cache_scope: None })
            ) {
                entry.route.mode = mode.clone();
            }
        }
    }

    pub(crate) fn env_for_context(&self, ctx: &ServerEnvContext<'_>) -> Result<Env> {
        let mut env = self.document.env().clone();
        env.theme = ctx.theme.clone();
        env.viewport_size = ctx.viewport_size;
        env.locale = ctx.default_locale.into();
        env.current_route.pathname = ctx.route_path.to_string();
        if let Some(resolve_locale) = &self.locale_resolver {
            env.locale = resolve_locale(ctx)?;
        }
        if let Some(sync) = &self.request_env_sync {
            sync(ctx, &mut env)?;
        }
        Ok(env)
    }
}

fn matcher_for_route_path(path: &str) -> ServerRouteMatcher {
    if path
        .trim_matches('/')
        .split('/')
        .any(|segment| segment.starts_with(':') && segment.len() > 1)
    {
        ServerRouteMatcher::Dynamic {
            pattern: path.to_string(),
        }
    } else {
        ServerRouteMatcher::Exact
    }
}

fn serialize_browser_props<P: Serialize>(props: P) -> Result<BTreeMap<String, Value>> {
    match serde_json::to_value(props)? {
        Value::Object(props) => Ok(props.into_iter().collect()),
        _ => anyhow::bail!("browser initialization properties must serialize as a JSON object"),
    }
}

fn match_dynamic_route(pattern: &str, path: &str) -> Option<ServerRouteParams> {
    let pattern = pattern.trim_matches('/');
    let path = path.trim_matches('/');
    if pattern.is_empty() || path.is_empty() {
        return (pattern == path).then(ServerRouteParams::new);
    }
    let pattern_segments = pattern.split('/').collect::<Vec<_>>();
    let path_segments = path.split('/').collect::<Vec<_>>();
    if pattern_segments.len() != path_segments.len() {
        return None;
    }
    let mut params = ServerRouteParams::new();
    for (pattern_segment, path_segment) in pattern_segments.into_iter().zip(path_segments) {
        if let Some(name) = pattern_segment.strip_prefix(':') {
            if name.is_empty() {
                return None;
            }
            params.insert(name.to_string(), path_segment.to_string());
        } else if pattern_segment != path_segment {
            return None;
        }
    }
    Some(params)
}

fn render_widget_node<S, W>(
    widget: &W,
    ctx: &ServerRenderContext<'_>,
    mut state: S,
) -> Result<ServerRenderedNode>
where
    S: GlobalState + 'static,
    W: Clone + Into<Widget>,
{
    let runtime = RuntimeState::default();
    let env = ctx.env();
    let mut executed_jobs = BTreeSet::new();
    let mut pending_action = ctx.action.cloned();
    let mut final_node = None;
    let mut final_resources = Vec::new();
    let mut final_motion_declarations = Vec::new();
    let mut final_video_registrations = Vec::new();
    let mut final_web_registrations = Vec::new();
    let mut final_portals = Vec::new();
    let mut navigation = None;

    for pass in 0..=ctx.render_pass_limit {
        let view = View::new(&state, &runtime, env, None);
        let mut build_ctx = BuildCtx::<S>::new();
        let node = fission_core::build::enter(&mut build_ctx, &view, || (*widget).clone().into());

        if let Some(route_outcome) = build_ctx.take_route_outcome() {
            final_node = Some(node);
            final_resources = build_ctx.take_resources();
            final_motion_declarations = build_ctx.take_motion_declarations();
            final_video_registrations = build_ctx.take_video_registrations();
            final_web_registrations = build_ctx.take_web_registrations();
            final_portals = build_ctx.take_portals();
            match route_outcome {
                fission_core::RouteBuildOutcome::Denied => ctx.set_response_status(403),
                fission_core::RouteBuildOutcome::Redirect(redirect) => {
                    navigation = Some(redirect.navigation_command());
                }
            }
            break;
        }

        if let Some(action) = pending_action.take() {
            if action.action.id == NavigationRequested::static_id() {
                let request: NavigationRequested = serde_json::from_slice(&action.action.payload)?;
                navigation = Some(request.command);
                final_node = Some(node);
                break;
            }
            let effects = build_ctx.registry.dispatch(
                &mut state,
                &action.action,
                WidgetId::from_u128(action.target_node),
            )?;
            navigation = effects.iter().find_map(|effect| match &effect.effect {
                Effect::Runtime(RuntimeEffect::Navigate(command)) => Some(command.clone()),
                _ => None,
            });
            drain_action_effects(&effects, &mut build_ctx, &mut state, ctx)?;
            if navigation.is_some() {
                final_node = Some(node);
                break;
            }
            continue;
        }

        let resources = build_ctx.resources.take();
        let dispatched = drain_server_jobs(
            &resources,
            &mut build_ctx,
            &mut state,
            ctx,
            &mut executed_jobs,
        )?;
        final_node = Some(node);
        final_resources = resources;
        final_motion_declarations = build_ctx.take_motion_declarations();
        final_video_registrations = build_ctx.take_video_registrations();
        final_web_registrations = build_ctx.take_web_registrations();
        final_portals = build_ctx.take_portals();
        if !dispatched {
            break;
        }
        if pass == ctx.render_pass_limit {
            anyhow::bail!(
                "server route `{}` exceeded render pass limit {} while draining jobs",
                ctx.route_path,
                ctx.render_pass_limit
            );
        }
    }

    Ok(ServerRenderedNode {
        node: final_node.unwrap_or_else(|| {
            let view = View::new(&state, &runtime, env, None);
            let mut build_ctx = BuildCtx::<S>::new();
            fission_core::build::enter(&mut build_ctx, &view, || (*widget).clone().into())
        }),
        resources: final_resources,
        motion_declarations: final_motion_declarations,
        video_registrations: final_video_registrations,
        web_registrations: final_web_registrations,
        portals: final_portals,
        navigation,
    })
}

fn drain_action_effects<S: GlobalState>(
    effects: &[fission_core::EffectEnvelope],
    build_ctx: &mut BuildCtx<S>,
    state: &mut S,
    ctx: &ServerRenderContext<'_>,
) -> Result<bool> {
    let mut dispatched = false;
    for effect in effects {
        if let Effect::Capability(fission_core::CapabilityInvocationPayload::Operation(operation)) =
            &effect.effect
        {
            #[cfg(feature = "store")]
            {
                if let Some(result) = execute_store_capability(ctx, operation)? {
                    dispatched |=
                        dispatch_capability_result(effect, operation, result, build_ctx, state)?;
                    continue;
                }
            }
            #[cfg(not(feature = "store"))]
            {
                if operation.capability_name == fission_core::DOWNLOAD_FILE.name {
                    let request: fission_core::DownloadFileRequest =
                        serde_json::from_slice(&operation.request)?;
                    if let fission_core::FileWriteSource::Stream(id) = request.source {
                        ctx.jobs.release_data_stream(id);
                    }
                    anyhow::bail!("file downloads are unsupported by the server host");
                }
                anyhow::bail!(
                    "server capability `{}` is unavailable in this build",
                    operation.capability_name
                );
            }
        }
        let Effect::Job(payload) = &effect.effect else {
            continue;
        };
        let result = if let Some(inline) = payload.inline.clone() {
            run_inline_job(
                inline,
                payload.payload.clone(),
                effect.req_id,
                ctx.jobs.data_streams(),
            )
        } else {
            ctx.jobs.require_job(&payload.job_name)?;
            ctx.jobs.run(
                &payload.job_name,
                payload.payload.clone(),
                crate::ServerJobCtx::new_runtime(
                    effect.req_id,
                    format!("action-effect:{}", payload.job_name),
                    ctx.jobs.data_streams(),
                )
                .with_session(ctx.session.clone()),
            )
        };
        match result {
            Ok(result_payload) => {
                if let Some(action) = &effect.on_ok {
                    build_ctx.registry.dispatch_with_input(
                        state,
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobOk {
                            job_name: payload.job_name.clone(),
                            req_id: effect.req_id,
                            payload: result_payload,
                        },
                    )?;
                    dispatched = true;
                }
            }
            Err(error) => {
                if let Some(action) = &effect.on_err {
                    build_ctx.registry.dispatch_with_input(
                        state,
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobErr {
                            job_name: payload.job_name.clone(),
                            req_id: effect.req_id,
                            payload: error.payload,
                            message: error.message,
                        },
                    )?;
                    dispatched = true;
                }
            }
        }
    }
    Ok(dispatched)
}

#[cfg(feature = "store")]
type ServerCapabilityResult = std::result::Result<Vec<u8>, (Option<Vec<u8>>, Option<String>)>;

#[cfg(feature = "store")]
fn execute_store_capability(
    ctx: &ServerRenderContext<'_>,
    operation: &fission_core::capability::OperationCapabilityInvocation,
) -> Result<Option<ServerCapabilityResult>> {
    fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
        serde_json::from_slice(bytes).map_err(Into::into)
    }
    fn encode<T: serde::Serialize, E: serde::Serialize>(
        result: std::result::Result<T, E>,
    ) -> ServerCapabilityResult {
        match result {
            Ok(value) => {
                serde_json::to_vec(&value).map_err(|error| (None, Some(error.to_string())))
            }
            Err(error) => serde_json::to_vec(&error)
                .map_err(|serialization| (None, Some(serialization.to_string())))
                .and_then(|payload| Err((Some(payload), None))),
        }
    }
    fn unavailable() -> fission_store::StoreError {
        fission_store::StoreError::new(
            fission_store::StoreErrorKind::Unavailable,
            "no server store provider is configured",
        )
    }

    let store = ctx.store;
    let result = match operation.capability_name.as_str() {
        name if name == fission_core::STORE_GET.name => encode(match store {
            Some(store) => futures_lite::future::block_on(store.get(decode(&operation.request)?)),
            None => Err(unavailable()),
        }),
        name if name == fission_core::STORE_CONTAINS.name => encode(match store {
            Some(store) => {
                futures_lite::future::block_on(store.contains(decode(&operation.request)?))
            }
            None => Err(unavailable()),
        }),
        name if name == fission_core::STORE_SET.name => encode(match store {
            Some(store) => futures_lite::future::block_on(store.set(decode(&operation.request)?)),
            None => Err(unavailable()),
        }),
        name if name == fission_core::STORE_REMOVE.name => encode(match store {
            Some(store) => {
                futures_lite::future::block_on(store.remove(decode(&operation.request)?))
            }
            None => Err(unavailable()),
        }),
        name if name == fission_core::STORE_BATCH.name => encode(match store {
            Some(store) => futures_lite::future::block_on(store.batch(decode(&operation.request)?)),
            None => Err(unavailable()),
        }),
        name if name == fission_core::STORE_LIST_PREFIX.name => encode(match store {
            Some(store) => {
                futures_lite::future::block_on(store.list_prefix(decode(&operation.request)?))
            }
            None => Err(unavailable()),
        }),
        #[cfg(feature = "store-sql")]
        name if name == fission_core::SQL_EXECUTE.name => {
            let result = match ctx.sql_store {
                Some(store) => {
                    futures_lite::future::block_on(store.execute(decode(&operation.request)?))
                }
                None => Err(fission_store::SqlError::new(
                    fission_store::SqlErrorKind::Unavailable,
                    "the configured server store does not implement SQL",
                )),
            };
            encode(result)
        }
        #[cfg(feature = "store-sql")]
        name if name == fission_core::SQL_QUERY.name => {
            let result = match ctx.sql_store {
                Some(store) => {
                    futures_lite::future::block_on(store.query(decode(&operation.request)?))
                }
                None => Err(fission_store::SqlError::new(
                    fission_store::SqlErrorKind::Unavailable,
                    "the configured server store does not implement SQL",
                )),
            };
            encode(result)
        }
        #[cfg(feature = "store-sql")]
        name if name == fission_core::SQL_TRANSACTION.name => {
            let result = match ctx.sql_store {
                Some(store) => {
                    futures_lite::future::block_on(store.transaction(decode(&operation.request)?))
                }
                None => Err(fission_store::SqlError::new(
                    fission_store::SqlErrorKind::Unavailable,
                    "the configured server store does not implement SQL",
                )),
            };
            encode(result)
        }
        #[cfg(feature = "store-sql")]
        name if name == fission_core::SQL_MIGRATE.name => {
            let result = match ctx.sql_store {
                Some(store) => {
                    futures_lite::future::block_on(store.migrate(decode(&operation.request)?))
                }
                None => Err(fission_store::SqlError::new(
                    fission_store::SqlErrorKind::Unavailable,
                    "the configured server store does not implement SQL",
                )),
            };
            encode(result)
        }
        name if name == fission_core::DOWNLOAD_FILE.name => {
            let request: fission_core::DownloadFileRequest = decode(&operation.request)?;
            if let fission_core::FileWriteSource::Stream(id) = request.source {
                ctx.jobs.release_data_stream(id);
            }
            encode::<fission_core::DownloadFileResult, fission_core::FileSystemError>(Err(
                fission_core::FileSystemError::unsupported("download_file"),
            ))
        }
        _ => return Ok(None),
    };
    Ok(Some(result))
}

#[cfg(feature = "store")]
fn dispatch_capability_result<S: GlobalState>(
    effect: &fission_core::EffectEnvelope,
    operation: &fission_core::capability::OperationCapabilityInvocation,
    result: ServerCapabilityResult,
    build_ctx: &mut BuildCtx<S>,
    state: &mut S,
) -> Result<bool> {
    match result {
        Ok(payload) => {
            let Some(action) = &effect.on_ok else {
                return Ok(false);
            };
            build_ctx.registry.dispatch_with_input(
                state,
                action,
                WidgetId::from_u128(0),
                &ActionInput::CapabilityOk {
                    capability: operation.capability_name.clone(),
                    req_id: effect.req_id,
                    payload,
                },
            )?;
        }
        Err((payload, message)) => {
            let Some(action) = &effect.on_err else {
                return Ok(false);
            };
            build_ctx.registry.dispatch_with_input(
                state,
                action,
                WidgetId::from_u128(0),
                &ActionInput::CapabilityErr {
                    capability: operation.capability_name.clone(),
                    req_id: effect.req_id,
                    payload,
                    message,
                },
            )?;
        }
    }
    Ok(true)
}

fn drain_server_jobs<S: GlobalState>(
    resources: &[RuntimeResourceDeclaration],
    build_ctx: &mut BuildCtx<S>,
    state: &mut S,
    ctx: &ServerRenderContext<'_>,
    executed_jobs: &mut BTreeSet<String>,
) -> Result<bool> {
    let mut dispatched = false;
    for resource in resources {
        let RuntimeResourceKind::Job(job) = &resource.kind else {
            continue;
        };
        let Effect::Job(payload) = &job.effect.effect else {
            continue;
        };
        let execution_key = format!(
            "{}:{}:{}",
            resource.key,
            payload.job_name,
            resource
                .deps
                .as_ref()
                .map(|deps| blake3::hash(deps).to_hex().to_string())
                .unwrap_or_default()
        );
        if !executed_jobs.insert(execution_key) {
            continue;
        }
        ctx.jobs.require_job(&payload.job_name)?;
        let result = ctx.jobs.run(
            &payload.job_name,
            payload.payload.clone(),
            crate::ServerJobCtx::new_runtime(
                job.effect.req_id,
                resource.key.clone(),
                ctx.jobs.data_streams(),
            )
            .with_session(ctx.session.clone()),
        );
        match result {
            Ok(result_payload) => {
                if let Some(action) = &job.effect.on_ok {
                    build_ctx.registry.dispatch_with_input(
                        state,
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobOk {
                            job_name: payload.job_name.clone(),
                            req_id: job.effect.req_id,
                            payload: result_payload,
                        },
                    )?;
                    dispatched = true;
                }
            }
            Err(error) => {
                if let Some(action) = &job.effect.on_err {
                    build_ctx.registry.dispatch_with_input(
                        state,
                        action,
                        WidgetId::from_u128(0),
                        &ActionInput::JobErr {
                            job_name: payload.job_name.clone(),
                            req_id: job.effect.req_id,
                            payload: error.payload,
                            message: error.message,
                        },
                    )?;
                    dispatched = true;
                }
            }
        }
    }
    Ok(dispatched)
}

fn run_inline_job(
    inline: fission_core::InlineJob,
    payload: Vec<u8>,
    req_id: u64,
    data_streams: fission_core::DataStreamRegistry,
) -> std::result::Result<Vec<u8>, crate::ServerJobError> {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| crate::ServerJobError::message(error.to_string()))?;
        runtime
            .block_on(inline.run(
                payload,
                fission_core::JobCtx::new_runtime(req_id, data_streams),
            ))
            .map_err(|error| crate::ServerJobError {
                payload: error.payload,
                message: error.message,
            })
    })
    .join()
    .map_err(|_| crate::ServerJobError::message("app effect worker panicked"))?
}

pub(crate) fn normalize_server_path(path: &str) -> String {
    let mut out = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    if out.len() > 1 && !out.ends_with('/') {
        out.push('/');
    }
    out
}

fn normalize_mount_prefix(path: &str) -> String {
    let mut out = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    if out.len() > 1 {
        out = out.trim_end_matches('/').to_string();
    }
    out
}
