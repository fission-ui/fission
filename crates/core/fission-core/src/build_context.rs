use crate::{
    motion::MotionDeclaration,
    registry::{
        ActionRegistry, IntoHandler, PortalEntry, PortalLayer, ResourceRegistry,
        RuntimeResourceDeclaration, VideoControlCtx, VideoRegistration, WebRegistration,
    },
    ui::Widget,
    Action, ActionEnvelope, ActionId, BoxedReducer, GlobalState,
};
use fission_ir::WidgetId;
use std::collections::HashSet;

/// `BuildCtx` is where widgets register side-effects that must survive beyond
/// the build phase:
///
/// - **Action binding** -- [`bind`](BuildCtx::bind) registers a handler and
///   returns an [`ActionEnvelope`] that can be stored in widget fields like
///   `on_press`.
/// - **Portals** -- [`register_portal`](BuildCtx::register_portal) places a
///   node in the global overlay stack (modals, toasts, flyouts).
/// - **Motion** -- [`register_motion`](BuildCtx::register_motion) registers
///   declarative motion declarations.
/// - **Scroll dependencies** -- `mark_scroll_build_dependency` declares when a
///   custom composed tree reads an offset to virtualize or change its children.
///   The Winit shell rebuilds the tree when a declared offset changes.
/// - **TextInput scroll dependencies** --
///   `mark_text_input_scroll_dependency` opts a stable TextInput ID into a public
///   scroll snapshot and rebuilds the tree when that input's scroll position
///   changes.
/// - **Video / WebView registration** -- [`register_video`](BuildCtx::register_video),
///   [`register_web_view`](BuildCtx::register_web_view).
///
/// # Example
///
/// ```rust,ignore
/// impl From<MyButton> for Widget {
///     fn from(_: MyButton) -> Widget {
///         let (ctx, _) = fission_core::build::current::<S>();
///         let on_press = ctx.bind(MyAction { .. }, reduce_with!(handler));
///         Button { on_press: Some(on_press), ..Default::default() }.into()
///     }
/// }
/// ```
pub struct BuildCtx<S: GlobalState> {
    /// The action registry that accumulates handlers during the build phase.
    pub registry: ActionRegistry<S>,
    /// Declarative runtime resources collected during the build phase.
    pub resources: ResourceRegistry,
    /// Declarative motion collected during the build phase.
    pub motion_declarations: Vec<MotionDeclaration>,
    /// Scroll nodes whose offsets affect the authored widget tree.
    scroll_build_dependencies: HashSet<WidgetId>,
    /// TextInput IDs whose internal scroll offsets affect the authored tree.
    text_input_scroll_dependencies: HashSet<WidgetId>,
    /// Registered video nodes.
    pub video_nodes: Vec<VideoRegistration>,
    /// Registered web view nodes.
    pub web_nodes: Vec<WebRegistration>,
    /// Portal entries (overlays, modals, toasts).
    pub portals: Vec<PortalEntry>,
    /// Declarative result from the active protected route, when any.
    pub route_outcome: Option<crate::RouteBuildOutcome>,
    portal_seq: u64,
}

impl<S: GlobalState> BuildCtx<S> {
    pub fn new() -> Self {
        Self {
            registry: ActionRegistry::new(),
            resources: ResourceRegistry::new(),
            motion_declarations: Vec::new(),
            scroll_build_dependencies: HashSet::new(),
            text_input_scroll_dependencies: HashSet::new(),
            video_nodes: Vec::new(),
            web_nodes: Vec::new(),
            portals: Vec::new(),
            route_outcome: None,
            portal_seq: 0,
        }
    }

    /// Binds an action payload to the handler for its action type.
    ///
    /// A build pass installs one bound handler per [`ActionId`]. Repeated
    /// bindings of the same action type share that handler while retaining
    /// their distinct payloads. Use [`Self::register`] when intentional
    /// multicast handling is required.
    pub fn bind<A: Action, H>(&mut self, action: A, handler: H) -> ActionEnvelope
    where
        H: IntoHandler<S, A> + Send + Sync + 'static,
    {
        self.registry.register_bound(handler);

        ActionEnvelope {
            id: A::static_id(),
            payload: action.encode(),
        }
    }

    /// Binds an action to one semantic control instance.
    ///
    /// The effective action identity includes the action type, owning widget,
    /// and caller-supplied semantic name. This permits independently retained
    /// component instances to bind different handlers for the same action
    /// payload type without exposing a raw [`ActionId`] override.
    pub fn bind_scoped<A: Action, H>(
        &mut self,
        owner: WidgetId,
        name: &str,
        action: A,
        handler: H,
    ) -> ActionEnvelope
    where
        H: IntoHandler<S, A> + Send + Sync + 'static,
    {
        let action_id = scoped_action_id::<A>(owner, name);
        self.registry
            .register_bound_scoped::<A, H>(action_id, handler);

        ActionEnvelope {
            id: action_id,
            payload: action.encode(),
        }
    }

    pub fn register<A: Action, H>(&mut self, handler: H)
    where
        H: IntoHandler<S, A> + Send + Sync + 'static,
    {
        self.registry.register::<A, H>(handler);
    }

    pub(crate) fn register_runtime_reducer(&mut self, action_id: ActionId, reducer: BoxedReducer) {
        self.registry.register_runtime_reducer(action_id, reducer);
    }

    pub fn register_motion(&mut self, declaration: MotionDeclaration) {
        self.motion_declarations.push(declaration);
    }

    /// Declares that the authored widget tree depends on `scroll_id`'s offset.
    ///
    /// The Winit shell uses this declaration to rebuild the authored tree when
    /// that scroll node moves. Ordinary scroll views remain compositor-only. Prefer the
    /// corresponding [`crate::build::BuildCtxHandle::mark_scroll_build_dependency`]
    /// method from a composed widget.
    pub(crate) fn mark_scroll_build_dependency(&mut self, scroll_id: WidgetId) {
        self.scroll_build_dependencies.insert(scroll_id);
    }

    /// Declares that a composed tree reads the scroll snapshot for a TextInput.
    ///
    /// The public input ID is resolved to the TextInput's internal scroll node
    /// during lowering. That scroll position is exposed in
    /// `view.runtime().text_input_scroll` and causes the authored tree to be
    /// rebuilt only when the opted-in input scrolls. TextInputs that are not
    /// declared here continue to scroll through compositor translation alone.
    pub(crate) fn mark_text_input_scroll_dependency(&mut self, input_id: WidgetId) {
        self.text_input_scroll_dependencies.insert(input_id);
    }

    pub fn register_video(&mut self, registration: VideoRegistration) {
        self.video_nodes.push(registration);
    }

    pub fn register_web_view(&mut self, registration: WebRegistration) {
        self.web_nodes.push(registration);
    }

    pub fn take_motion_declarations(&mut self) -> Vec<MotionDeclaration> {
        std::mem::take(&mut self.motion_declarations)
    }

    /// Takes the scroll offsets read by the active widget build.
    pub fn take_scroll_build_dependencies(&mut self) -> HashSet<WidgetId> {
        std::mem::take(&mut self.scroll_build_dependencies)
    }

    /// Takes the TextInput IDs whose scroll snapshots affect the authored tree.
    pub fn take_text_input_scroll_dependencies(&mut self) -> HashSet<WidgetId> {
        std::mem::take(&mut self.text_input_scroll_dependencies)
    }

    pub fn take_video_registrations(&mut self) -> Vec<VideoRegistration> {
        std::mem::take(&mut self.video_nodes)
    }

    pub fn take_web_registrations(&mut self) -> Vec<WebRegistration> {
        std::mem::take(&mut self.web_nodes)
    }

    pub fn take_resources(&mut self) -> Vec<RuntimeResourceDeclaration> {
        self.resources.take()
    }

    pub fn register_portal(&mut self, node: Widget) {
        self.register_portal_with_layer(PortalLayer::Default, None, node);
    }

    pub fn register_portal_with_id(&mut self, id: WidgetId, node: Widget) {
        self.register_portal_with_layer(PortalLayer::Default, Some(id), node);
    }

    pub fn register_portal_with_layer(
        &mut self,
        layer: PortalLayer,
        id: Option<WidgetId>,
        node: Widget,
    ) {
        let seq = self.portal_seq_for_scoped_build();
        self.portals.push(PortalEntry {
            layer,
            seq,
            id,
            anchor: None,
            node,
        });
    }

    pub(crate) fn portal_seq_for_scoped_build(&mut self) -> u64 {
        let seq = self.portal_seq;
        self.portal_seq = self.portal_seq.wrapping_add(1);
        seq
    }

    pub fn take_portals(&mut self) -> Vec<(Option<WidgetId>, Widget)> {
        let mut entries = std::mem::take(&mut self.portals);
        entries.sort_by(|a, b| (a.layer, a.seq).cmp(&(b.layer, b.seq)));
        order_nested_portals(&mut entries);
        entries.into_iter().map(|e| (e.id, e.node)).collect()
    }

    pub fn declare_route_outcome(&mut self, outcome: crate::RouteBuildOutcome) {
        match &self.route_outcome {
            None => self.route_outcome = Some(outcome),
            Some(current) if current == &outcome => {}
            Some(current) => panic!(
                "conflicting protected-route outcomes in one build: {current:?} and {outcome:?}"
            ),
        }
    }

    pub fn take_route_outcome(&mut self) -> Option<crate::RouteBuildOutcome> {
        self.route_outcome.take()
    }

    pub fn video_controls(&self, target: WidgetId) -> VideoControlCtx {
        VideoControlCtx { target }
    }
}

fn scoped_action_id<A: Action>(owner: WidgetId, name: &str) -> ActionId {
    ActionId::from_name(&format!(
        "fission.scoped_action.v1:{}:{}:{}:{}",
        A::static_id().as_u128(),
        owner.as_u128(),
        name.len(),
        name,
    ))
}

/// Moves each anchored portal after the portal whose tree contains its anchor.
///
/// A popup's content is built, and any popup inside it registered, before the popup itself
/// registers, so registration order puts a nested popup first. Portals later in the list draw
/// above earlier ones and are dismissed first, so a nested popup has to follow its host.
fn order_nested_portals(entries: &mut Vec<PortalEntry>) {
    let contains = |tree: &Widget, target: WidgetId| {
        tree.visit(&mut |widget| {
            if widget.declared_id() == Some(target) {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        })
        .is_break()
    };
    // Each move places a portal after its host, so no pair moves twice; the bound guards cycles.
    for _ in 0..entries.len() * entries.len() {
        let misplaced = entries.iter().enumerate().find_map(|(index, entry)| {
            let anchor = entry.anchor?;
            entries
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, host)| contains(&host.node, anchor))
                .map(|(host_index, _)| (index, host_index))
        });
        let Some((index, host_index)) = misplaced else {
            return;
        };
        let entry = entries.remove(index);
        entries.insert(host_index, entry);
    }
}

#[cfg(test)]
mod scoped_binding_tests {
    use super::BuildCtx;
    use crate::{Action, ActionId, ActionInput, GlobalState, WidgetId};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Default)]
    struct State(Vec<&'static str>);

    impl GlobalState for State {}

    #[derive(Debug, Serialize, Deserialize)]
    struct First;

    impl Action for First {
        fn static_id() -> ActionId {
            ActionId::from_name("scoped_binding_tests::First")
        }
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct Second;

    impl Action for Second {
        fn static_id() -> ActionId {
            ActionId::from_name("scoped_binding_tests::Second")
        }
    }

    fn first(state: &mut State, _: First) {
        state.0.push("first");
    }

    fn second(state: &mut State, _: Second) {
        state.0.push("second");
    }

    #[test]
    fn scoped_bindings_include_owner_name_and_action_type() {
        let owner = WidgetId::explicit("owner");
        let mut build = BuildCtx::<State>::new();
        let first_a = build.bind_scoped(owner, "submit", First, first as fn(&mut State, First));
        let first_b = build.bind_scoped(owner, "cancel", First, first as fn(&mut State, First));
        let second_a = build.bind_scoped(owner, "submit", Second, second as fn(&mut State, Second));

        assert_ne!(first_a.id, first_b.id);
        assert_ne!(first_a.id, second_a.id);

        let mut state = State::default();
        build
            .registry
            .dispatch_with_input(&mut state, &first_a, owner, &ActionInput::None)
            .unwrap();
        build
            .registry
            .dispatch_with_input(&mut state, &second_a, owner, &ActionInput::None)
            .unwrap();
        assert_eq!(state.0, ["first", "second"]);
    }
}
