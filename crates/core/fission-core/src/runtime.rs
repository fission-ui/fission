#[path = "runtime_custom_geometry.rs"]
mod custom_geometry;
#[path = "runtime_input.rs"]
mod input;
#[path = "runtime_resources.rs"]
mod resources;
#[path = "runtime_hover.rs"]
mod runtime_hover;
#[path = "runtime_scroll.rs"]
mod scroll;
#[path = "runtime_text_focus.rs"]
mod text_focus;

use crate::action::{Action, ActionEnvelope, ActionId, GlobalState};
use crate::effect::{
    ActionInput, Effect, EffectEnvelope, RuntimeEffect, ScrollAlignment, ScrollAxis,
    ScrollBehavior, ScrollIntoViewRequest,
};
use crate::env::{RuntimeState, VideoStatus};
use crate::registry::{ActionRegistry, VideoRegistration};
use crate::{BoxedReducer, EffectCallbackRegistry};
use crate::{Clipboard, Clock, CurrentTime, ImeHandler, InputEvent, PointerButton, PointerId};
use anyhow::{anyhow, Context, Result};
use fission_diagnostics::prelude as diag;
use fission_ir::{CoreIR, FlexDirection, FocusPolicy, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot, TextMeasurer};
use resources::ActiveResource;
use serde_json;
use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Default, Clone)]
pub struct TickResult {
    pub changed_motions: Vec<(WidgetId, crate::MotionPropertyId)>,
    /// Number of timer resource actions dispatched during this tick.
    ///
    /// Shells use this to rebuild after timer reducers mutate application state.
    pub resource_actions_dispatched: usize,
}

#[derive(Debug, Clone)]
struct PendingScrollIntoView {
    request: ScrollIntoViewRequest,
    retries_remaining: u8,
}

#[derive(Debug, Clone, Copy)]
struct FocusBarrierFrame {
    id: WidgetId,
    restore_target: Option<WidgetId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FocusSemanticAnchor {
    role: fission_ir::Role,
    identifier: String,
}

fn focus_semantic_anchor(ir: &CoreIR, node_id: WidgetId) -> Option<FocusSemanticAnchor> {
    let Some(Op::Semantics(semantics)) = ir.nodes.get(&node_id).map(|node| &node.op) else {
        return None;
    };
    (semantics.focusable && !semantics.disabled).then(|| {
        semantics
            .identifier
            .as_ref()
            .map(|identifier| FocusSemanticAnchor {
                role: semantics.role,
                identifier: identifier.clone(),
            })
    })?
}

fn focus_candidates(
    ir: &CoreIR,
    anchor: &FocusSemanticAnchor,
    layout: Option<&LayoutSnapshot>,
) -> Vec<WidgetId> {
    crate::hit_test::get_all_focusable_nodes(ir)
        .into_iter()
        .filter(|id| {
            layout.is_none_or(|layout| {
                layout.get_node_geometry(*id).is_some()
                    || crate::ui::widgets::text::rich_text_link_rects(ir, layout, *id).is_some()
            })
        })
        .filter(|id| {
            matches!(
                ir.nodes.get(id).map(|node| &node.op),
                Some(Op::Semantics(semantics))
                    if semantics.focusable
                        && !semantics.disabled
                        && semantics.role == anchor.role
                        && semantics.identifier.as_deref() == Some(anchor.identifier.as_str())
            )
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollIntoViewOutcome {
    Applied { changed: bool },
    Retry,
    Ignored,
}

/// Outcome metadata from processing one input event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputOutcome {
    /// A custom render object consumed the event.
    ///
    /// Native shells should rebuild after a consumed pointer move because the
    /// render object may have changed state outside the ordinary widget tree.
    pub custom_render_object_handled: bool,
    /// The built-in text editor handled a primary mouse caret placement or its release.
    ///
    /// Shells may use this exact owner to check an opted-in retained caret update.
    /// This does not imply the event had no side effects; see `dispatched_actions`.
    pub handled_text_input: Option<WidgetId>,
    /// Input requested an action, which can run reducers even without producing an effect.
    pub dispatched_actions: bool,
    /// Input may have changed the authored tree or widget presentation state.
    ///
    /// Hosts without a more specific retained update should rebuild. A plain scroll
    /// offset change is compositor-only unless the scrolled subtree depends on it.
    pub requires_build: bool,
}

/// The core runtime that owns application state, reducers, and the effect queue.
///
/// `Runtime` is the single entry point for the action/reducer pipeline. Platform
/// shells create one `Runtime`, register their `GlobalState`, build the widget tree
/// each frame, absorb the resulting [`ActionRegistry`], and call
/// [`Runtime::handle_input`] to process user events.
///
/// # Lifecycle
///
/// ```text
/// 1. runtime = Runtime::default()
///        .with_measurer(measurer)
///        .with_clipboard(clipboard);
/// 2. runtime.add_global_state(Box::new(MyState::default()))?;
/// 3. loop {
///        let mut ctx = BuildCtx::new();
///        let tree = fission_core::build::enter(&mut ctx, &view, || MyRoot.into());
///        runtime.clear_reducers();
///        runtime.absorb_registry(ctx.registry);
///        // lower tree -> IR -> layout -> render
///        runtime.handle_input(event, &ir, &layout)?;
///        runtime.tick(dt)?;
///    }
/// ```
///
/// # Example
///
/// ```rust,ignore
/// let mut runtime = Runtime::default();
/// runtime.add_global_state(Box::new(Counter { count: 0 }))?;
/// runtime.tick(16)?;
/// ```
pub struct Runtime {
    /// Per-frame reducers, cleared and re-populated every frame via
    /// [`absorb_registry`](Runtime::absorb_registry).
    pub(crate) reducers: HashMap<ActionId, Vec<BoxedReducer>>,
    /// Persistent reducers that survive [`clear_reducers`](Runtime::clear_reducers)
    /// calls, installed once at app startup.
    pub(crate) persistent_reducers: HashMap<ActionId, Vec<BoxedReducer>>,
    /// Smallest hit areas for pointer and touch input. Shells copy these from
    /// the active design system; see [`Runtime::set_hit_target_policy`].
    pub(crate) hit_targets: crate::hit_test::HitTargetPolicy,
    /// One-shot reducers bound by reducers to async effect completions.
    effect_callbacks: Arc<EffectCallbackRegistry>,
    /// Type-indexed application state store.
    pub app_states: HashMap<TypeId, Box<dyn GlobalState>>,
    /// Mutable runtime state (interaction, scroll, text editing, motions).
    pub runtime_state: RuntimeState,
    /// Platform-provided text measurer for layout.
    pub measurer: Option<Arc<dyn TextMeasurer>>,
    /// Platform-provided clipboard backend.
    pub clipboard_backend: Option<Arc<dyn Clipboard>>,
    /// Platform-provided IME (Input Method Editor) handler.
    pub ime_handler: Option<Arc<dyn ImeHandler>>,
    /// Text-editing conventions for the host that owns this runtime.
    pub editing_convention: crate::input::TextEditingConvention,
    /// Effects emitted by reducers, awaiting platform execution.
    pub pending_effects: Vec<EffectEnvelope>,
    /// App job requests cancelled by queued runtime effects, awaiting the shell.
    pending_job_cancellations: Vec<u64>,
    /// Post-layout scroll requests that need computed geometry before applying.
    pending_scroll_into_view: Vec<PendingScrollIntoView>,
    /// Active-descendant relationships already revealed for the current mount.
    ///
    /// Composite controls expose their keyboard-active or selected option via
    /// semantics. Revealing a newly mounted relationship once keeps the option
    /// visible without continuously overriding deliberate user scrolling.
    revealed_active_descendants: HashMap<WidgetId, WidgetId>,
    /// Shell navigation commands waiting for the host adapter.
    pending_navigation: Vec<crate::NavigationCommand>,
    /// Selection commands waiting for a lowered tree to resolve their members.
    pending_selection_regions: Vec<(WidgetId, crate::SelectionRegionCommand)>,
    pending_text_editing: Vec<(WidgetId, crate::TextEditingCommand)>,
    pending_text_scroll: Vec<(WidgetId, crate::TextScrollCommand)>,
    pending_text_form_validation: Vec<String>,
    /// Last completed viewport for the currently focused text input. A resize
    /// can hide its retained caret without generating a new text-edit event.
    last_focused_text_input_viewport: Option<(WidgetId, Vec<(WidgetId, LayoutSize)>)>,
    /// Active focus barriers and the targets restored as each barrier closes.
    focus_barriers: Vec<FocusBarrierFrame>,
    /// Semantic identity used to restore focus when a responsive rebuild
    /// replaces the focused widget with another widget serving the same role.
    focus_semantic_anchor: Option<FocusSemanticAnchor>,
    /// Autofocus controls currently present in the last reconciled tree.
    /// Newly mounted controls may request focus once without stealing it on
    /// every later rebuild after the user deliberately moves elsewhere.
    autofocus_nodes: HashSet<WidgetId>,
    /// Custom render objects that own active pointer sequences.
    custom_pointer_captures: HashMap<PointerId, CustomPointerCapture>,
    /// Distinguishes cursor-only input from input that dispatches application actions.
    action_dispatch_epoch: u64,
    /// Monotonically increasing counter for deterministic request id generation.
    pub next_req_id: u64,
    /// Declarative runtime resources that currently exist.
    active_resources: HashMap<String, ActiveResource>,
    /// Monotonically increasing generation counter for runtime resources.
    next_resource_generation: u64,
}

#[derive(Clone, Debug)]
struct CustomPointerCapture {
    node_id: WidgetId,
    button: PointerButton,
    forward_touch_to_viewport: bool,
    viewport_node_id: Option<WidgetId>,
    viewport_claimed: bool,
    kind: crate::event::PointerKind,
    last_point: LayoutPoint,
    modifiers: u8,
}

impl Default for Runtime {
    fn default() -> Self {
        let mut runtime = Self {
            reducers: HashMap::new(),
            persistent_reducers: HashMap::new(),
            hit_targets: crate::hit_test::HitTargetPolicy::default(),
            effect_callbacks: Arc::new(EffectCallbackRegistry::new()),
            app_states: HashMap::new(),
            runtime_state: RuntimeState::default(),
            measurer: None,
            clipboard_backend: None,
            ime_handler: None,
            editing_convention: crate::input::TextEditingConvention::default(),
            pending_effects: Vec::new(),
            pending_job_cancellations: Vec::new(),
            pending_scroll_into_view: Vec::new(),
            revealed_active_descendants: HashMap::new(),
            pending_navigation: Vec::new(),
            pending_selection_regions: Vec::new(),
            pending_text_editing: Vec::new(),
            pending_text_scroll: Vec::new(),
            pending_text_form_validation: Vec::new(),
            last_focused_text_input_viewport: None,
            focus_barriers: Vec::new(),
            focus_semantic_anchor: None,
            autofocus_nodes: HashSet::new(),
            custom_pointer_captures: HashMap::new(),
            action_dispatch_epoch: 0,
            next_req_id: 0,
            active_resources: HashMap::new(),
            next_resource_generation: 1,
        };

        runtime
            .add_global_state(Box::new(runtime.runtime_state.local_widget_state.clone()))
            .expect("Failed to add local widget state store");

        runtime
            .add_global_state(Box::new(Clock::default()))
            .expect("Failed to add Clock state");

        runtime.register_base_reducers();

        runtime
    }
}

impl Runtime {
    pub fn with_measurer(mut self, measurer: Arc<dyn TextMeasurer>) -> Self {
        self.measurer = Some(measurer);
        self
    }

    pub fn with_clipboard(mut self, backend: Arc<dyn Clipboard>) -> Self {
        self.clipboard_backend = Some(backend);
        self
    }

    pub fn with_ime_handler(mut self, handler: Arc<dyn ImeHandler>) -> Self {
        self.ime_handler = Some(handler);
        self
    }

    /// Reconciles keyboard focus with the focus barriers in a newly lowered IR.
    ///
    /// New barriers capture focus, nested barriers retain a restoration chain,
    /// and closing barriers restores the most recent valid target.
    pub fn reconcile_focus(&mut self, ir: &CoreIR) -> Result<bool> {
        use crate::hit_test::{
            focus_barriers_in_tree_order, get_all_focusable_nodes,
            get_all_focusable_semantics_nodes, is_descendant_or_self, is_enabled_focus_node,
            preferred_focus_node_in_scope,
        };

        let mut focus_changed = false;
        if let Some(focused) = self.runtime_state.interaction.focused {
            if let Some(anchor) = focus_semantic_anchor(ir, focused) {
                self.focus_semantic_anchor = Some(anchor);
            } else if !ir.nodes.contains_key(&focused) {
                if let Some(anchor) = self.focus_semantic_anchor.clone() {
                    let candidates = focus_candidates(ir, &anchor, None);
                    let replacement = (candidates.len() == 1)
                        .then(|| candidates.first().copied())
                        .flatten();
                    let pending_anchor = (candidates.len() > 1).then_some(anchor);
                    focus_changed |= self.set_focused_widget(
                        ir,
                        replacement,
                        crate::TextEditSource::Programmatic,
                    )?;
                    self.focus_semantic_anchor = pending_anchor.or_else(|| {
                        replacement.and_then(|replacement| focus_semantic_anchor(ir, replacement))
                    });
                }
            }
        }

        let focused = self.runtime_state.interaction.focused;
        self.runtime_state
            .interaction
            .retain_active_descendants(|owner, target| {
                focused == Some(owner)
                    && crate::hit_test::is_valid_editable_combobox_active_descendant(
                        ir, owner, target,
                    )
            });

        let active_barriers = focus_barriers_in_tree_order(ir);
        let common_prefix = self
            .focus_barriers
            .iter()
            .map(|frame| frame.id)
            .zip(active_barriers.iter().copied())
            .take_while(|(tracked, active)| tracked == active)
            .count();
        let popped_any = self.focus_barriers.len() > common_prefix;
        let mut restore_target = None;
        while self.focus_barriers.len() > common_prefix {
            restore_target = self
                .focus_barriers
                .pop()
                .and_then(|frame| frame.restore_target);
        }

        for (index, barrier_id) in active_barriers
            .iter()
            .copied()
            .enumerate()
            .skip(common_prefix)
        {
            let restore = if index == 0 {
                restore_target
                    .filter(|id| is_enabled_focus_node(ir, *id))
                    .or_else(|| {
                        self.runtime_state
                            .interaction
                            .focused
                            .filter(|id| is_enabled_focus_node(ir, *id))
                    })
            } else {
                let parent_barrier_id = active_barriers[index - 1];
                self.runtime_state
                    .interaction
                    .focused
                    .filter(|id| {
                        is_enabled_focus_node(ir, *id)
                            && is_descendant_or_self(ir, *id, parent_barrier_id)
                            && !is_descendant_or_self(ir, *id, barrier_id)
                    })
                    .or_else(|| preferred_focus_node_in_scope(ir, parent_barrier_id))
            };
            self.focus_barriers.push(FocusBarrierFrame {
                id: barrier_id,
                restore_target: restore,
            });
        }

        let current = self.runtime_state.interaction.focused;
        let mut next = if let Some(barrier_id) = active_barriers.last().copied() {
            current
                .filter(|id| {
                    is_enabled_focus_node(ir, *id) && is_descendant_or_self(ir, *id, barrier_id)
                })
                .or_else(|| {
                    restore_target.filter(|id| {
                        is_enabled_focus_node(ir, *id) && is_descendant_or_self(ir, *id, barrier_id)
                    })
                })
                .or_else(|| preferred_focus_node_in_scope(ir, barrier_id))
        } else if popped_any {
            restore_target
                .filter(|id| is_enabled_focus_node(ir, *id))
                .or_else(|| {
                    let nodes = get_all_focusable_nodes(ir);
                    nodes
                        .iter()
                        .copied()
                        .find(|id| {
                            matches!(
                                ir.nodes.get(id).map(|node| &node.op),
                                Some(Op::Semantics(semantics)) if semantics.autofocus
                            )
                        })
                        .or_else(|| nodes.first().copied())
                })
        } else {
            current.filter(|id| is_enabled_focus_node(ir, *id))
        };

        let focusable_semantics_nodes = get_all_focusable_semantics_nodes(ir);
        let newly_mounted_autofocus = focusable_semantics_nodes.iter().copied().find(|id| {
            let is_autofocus = matches!(
                ir.nodes.get(id).map(|node| &node.op),
                Some(Op::Semantics(semantics))
                    if semantics.autofocus && !semantics.disabled
            );
            is_autofocus
                && !self.autofocus_nodes.contains(id)
                && active_barriers
                    .last()
                    .is_none_or(|barrier| is_descendant_or_self(ir, *id, *barrier))
        });
        self.autofocus_nodes = focusable_semantics_nodes
            .into_iter()
            .filter(|id| {
                matches!(
                    ir.nodes.get(id).map(|node| &node.op),
                    Some(Op::Semantics(semantics))
                        if semantics.autofocus && !semantics.disabled
                )
            })
            .collect();
        if let Some(autofocus_id) = newly_mounted_autofocus {
            next = Some(autofocus_id);
        }

        if current == next {
            return Ok(focus_changed);
        }

        focus_changed |= self.set_focused_widget(ir, next, crate::TextEditSource::Programmatic)?;
        Ok(focus_changed)
    }

    /// Reconciles focus after layout so only focus targets in the active
    /// responsive branches can retain keyboard focus.
    pub fn reconcile_focus_with_layout(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<bool> {
        let current = self.runtime_state.interaction.focused;
        if let Some(current) = current {
            if let Some(anchor) = focus_semantic_anchor(ir, current) {
                self.focus_semantic_anchor = Some(anchor);
            }
        }

        let current_is_active = current.is_some_and(|id| {
            layout.get_node_geometry(id).is_some()
                || crate::ui::widgets::text::rich_text_link_rects(ir, layout, id).is_some()
        });
        let mut changed = false;
        if !current_is_active {
            if let Some(anchor) = self.focus_semantic_anchor.clone() {
                let candidates = focus_candidates(ir, &anchor, Some(layout));
                let replacement = (candidates.len() == 1)
                    .then(|| candidates.first().copied())
                    .flatten();
                let next_anchor = match replacement {
                    Some(replacement) => focus_semantic_anchor(ir, replacement),
                    // Responsive alternatives may not expose a matching focus
                    // target at this width. Keep the semantic identity so a
                    // later layout can restore it when its branch is active.
                    None => Some(anchor),
                };
                changed |=
                    self.set_focused_widget(ir, replacement, crate::TextEditSource::Programmatic)?;
                self.focus_semantic_anchor = next_anchor;
            }
        }

        changed |= self.reconcile_focus(ir)?;
        Ok(changed)
    }

    pub fn caret_from_point_in_text(
        &self,
        value: &str,
        font_size: f32,
        viewport_x: f32,
        viewport_w: f32,
        content_w: f32,
        scroll_offset: f32,
        point_x: f32,
    ) -> usize {
        crate::input::text::caret_from_point_in_text(
            self.measurer.as_ref(),
            value,
            font_size,
            viewport_x,
            viewport_w,
            content_w,
            scroll_offset,
            point_x,
        )
    }

    // Helper for manual reducer registration (internal use)
    pub fn register_reducer<S: GlobalState + 'static>(
        &mut self,
        action_id: ActionId,
        reducer_fn: crate::action::Reducer<S>,
    ) -> Result<()> {
        let state_type_id = TypeId::of::<S>();

        // Wrap legacy 3-arg reducer into 5-arg BoxedReducer
        let boxed_reducer: BoxedReducer = Box::new(
            move |app_states: &mut HashMap<TypeId, Box<dyn GlobalState>>,
                  action: &ActionEnvelope,
                  target: WidgetId,
                  _effects: &mut Vec<EffectEnvelope>,
                  _input: &ActionInput,
                  _callback_registry,
                  _next_req_id|
                  -> Result<()> {
                if let Some(state_box) = app_states.get_mut(&state_type_id) {
                    let concrete_state = state_box.downcast_mut::<S>().ok_or_else(|| {
                        anyhow!("Failed to downcast GlobalState to concrete type for reducer")
                    })?;
                    reducer_fn(concrete_state, action, target.into())
                } else {
                    anyhow::bail!("Target GlobalState for reducer not found in runtime.");
                }
            },
        );

        self.reducers
            .entry(action_id)
            .or_default()
            .push(boxed_reducer);
        Ok(())
    }

    pub fn register_base_reducers(&mut self) {
        use crate::{AdvanceTo, Tick, ADVANCE_TO_ACTION_ID, TICK_ACTION_ID};

        self.register_reducer::<Clock>(
            *TICK_ACTION_ID,
            |state: &mut Clock, action: &ActionEnvelope, _target| {
                let tick_action: Tick = serde_json::from_slice(&action.payload)
                    .map_err(|e| anyhow!("Failed to deserialize Tick: {}", e))?;
                state.advance_by(tick_action.dt)
            },
        )
        .expect("Failed to register Tick reducer");

        self.register_reducer::<Clock>(
            *ADVANCE_TO_ACTION_ID,
            |state: &mut Clock, action: &ActionEnvelope, _target| {
                let advance_action: AdvanceTo = serde_json::from_slice(&action.payload)
                    .map_err(|e| anyhow!("Failed to deserialize AdvanceTo: {}", e))?;
                state.set_to(advance_action.time)
            },
        )
        .expect("Failed to register AdvanceTo reducer");
    }

    pub fn clear_reducers(&mut self) {
        self.reducers.clear();
        self.register_base_reducers();
    }

    pub fn absorb_registry<S: GlobalState>(&mut self, registry: ActionRegistry<S>) {
        let new_reducers = registry.into_runtime_reducers();
        for (id, mut list) in new_reducers {
            self.reducers.entry(id).or_default().append(&mut list);
        }
    }

    /// Registers reducers that should survive `clear_reducers()` calls.
    ///
    /// This is intended for app-level "global" handlers (e.g. system effects) that
    /// are installed once at app startup, while per-frame widget handlers are
    /// regenerated every frame via `BuildCtx` and `absorb_registry`.
    pub fn absorb_persistent_registry<S: GlobalState>(&mut self, registry: ActionRegistry<S>) {
        let new_reducers = registry.into_runtime_reducers();
        for (id, mut list) in new_reducers {
            self.persistent_reducers
                .entry(id)
                .or_default()
                .append(&mut list);
        }
    }

    pub fn clock(&self) -> &Clock {
        self.get_global_state::<Clock>()
            .expect("Clock state must always be present")
    }

    pub fn get_global_state<S: GlobalState + 'static>(&self) -> Option<&S> {
        self.app_states
            .get(&TypeId::of::<S>())
            .and_then(|s_box| s_box.downcast_ref::<S>())
    }

    pub fn get_global_state_mut<S: GlobalState + 'static>(&mut self) -> Option<&mut S> {
        self.app_states
            .get_mut(&TypeId::of::<S>())
            .and_then(|s_box| s_box.downcast_mut::<S>())
    }

    pub fn add_global_state<S: GlobalState + 'static>(&mut self, state: Box<S>) -> Result<()> {
        let type_id = TypeId::of::<S>();
        if self.app_states.insert(type_id, state).is_some() {
            anyhow::bail!("Global state of this type already registered.");
        }
        Ok(())
    }

    pub fn with_global_state<S: GlobalState + 'static>(mut self, state: S) -> Self {
        self.app_states.insert(TypeId::of::<S>(), Box::new(state));
        self
    }

    #[doc(hidden)]
    pub fn get_app_state<S: GlobalState + 'static>(&self) -> Option<&S> {
        self.get_global_state::<S>()
    }

    #[doc(hidden)]
    pub fn get_app_state_mut<S: GlobalState + 'static>(&mut self) -> Option<&mut S> {
        self.get_global_state_mut::<S>()
    }

    #[doc(hidden)]
    pub fn add_app_state<S: GlobalState + 'static>(&mut self, state: Box<S>) -> Result<()> {
        self.add_global_state(state)
    }

    pub fn dispatch(&mut self, action: ActionEnvelope, target: WidgetId) -> Result<()> {
        self.dispatch_with_input(action, target, &ActionInput::None)
    }

    fn enqueue_effect(&mut self, mut envelope: EffectEnvelope) {
        envelope.req_id = self.next_req_id;
        self.next_req_id = self
            .next_req_id
            .checked_add(1)
            .expect("Fission effect request IDs exhausted");
        self.effect_callbacks.associate_effect(&envelope);
        self.pending_effects.push(envelope);
    }

    /// Rejects every queued host effect and its one-shot completion callbacks.
    ///
    /// This is only for shells that intentionally do not execute any effects
    /// produced by a dispatch. Executing or retaining an effect after calling
    /// this method would make its completion callback unavailable.
    ///
    /// Returns the total number of discarded effect envelopes and callbacks.
    #[doc(hidden)]
    pub fn discard_pending_effects(&mut self) -> usize {
        let discarded = self.pending_effects.len() + self.effect_callbacks.clear();
        self.pending_effects.clear();
        self.pending_job_cancellations.clear();
        discarded
    }

    pub fn dispatch_with_input(
        &mut self,
        action: ActionEnvelope,
        target: WidgetId,
        input: &ActionInput,
    ) -> Result<()> {
        self.dispatch_node_with_input(action, target.into(), input)
    }

    fn dispatch_node(&mut self, action: ActionEnvelope, target: WidgetId) -> Result<()> {
        self.dispatch_node_with_input(action, target, &ActionInput::None)
    }

    fn dispatch_node_with_input(
        &mut self,
        action: ActionEnvelope,
        target: WidgetId,
        input: &ActionInput,
    ) -> Result<()> {
        // All activation paths (including accessibility and keyboard) dispatch
        // the same semantic entry. Resolve its event before routing so raw
        // scopes and reducers see the original bound action, not the carrier.
        let component_input;
        let (action, input) = match action.component_activation(target, input)? {
            Some((bound, event)) => {
                component_input = event;
                (bound, &component_input)
            }
            None => (action, input),
        };
        self.action_dispatch_epoch = self.action_dispatch_epoch.wrapping_add(1);
        let action_id = action.id;

        if let ActionInput::JobOk { req_id, .. } | ActionInput::JobErr { req_id, .. } =
            input.unscoped()
        {
            self.effect_callbacks.finish_job(*req_id, Some(action_id));
        }
        let result = self.try_dispatch_node_with_input(action, target, input);
        if let Err(error) = &result {
            crate::registry::emit_action_dispatch_failure(action_id, target, error);
        }
        result
    }

    fn try_dispatch_node_with_input(
        &mut self,
        action: ActionEnvelope,
        target: WidgetId,
        input: &ActionInput,
    ) -> Result<()> {
        diag::emit(
            diag::DiagCategory::Input,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::InputEvent {
                kind: "dispatch_start".into(),
                target: Some(target.as_u128()),
                position: None,
            },
        );

        if action.id == crate::NavigationRequested::static_id() {
            let request: crate::NavigationRequested = serde_json::from_slice(&action.payload)
                .context("failed to decode built-in navigation request")?;
            self.pending_navigation.push(request.command);
            return Ok(());
        }

        // Delegate video actions to media module
        if crate::media::handle_video_action(&mut self.runtime_state.video, &action)? {
            return Ok(());
        }

        let action = if let Some(resolution) =
            crate::scoped_action_handlers::dispatch_scoped_action_handler(&action, target, input)?
        {
            match resolution {
                crate::scoped_action_handlers::ScopedActionResolution::Handled => return Ok(()),
                crate::scoped_action_handlers::ScopedActionResolution::Forward(forwarded) => {
                    if crate::media::handle_video_action(&mut self.runtime_state.video, &forwarded)?
                    {
                        return Ok(());
                    }
                    forwarded
                }
            }
        } else {
            action
        };

        let action_id = action.id;

        // Collect effects from this dispatch (both persistent and per-frame reducers).
        let mut effects = Vec::new();
        let callback_registry = self.effect_callbacks.clone();

        let mut callback_reducers = callback_registry.take(action_id);
        for reducer_wrapper in callback_reducers.iter_mut() {
            reducer_wrapper(
                &mut self.app_states,
                &action,
                target,
                &mut effects,
                input,
                &callback_registry,
                &mut self.next_req_id,
            )?;
        }

        if let Some(reducers) = self.persistent_reducers.get_mut(&action_id) {
            diag::emit(
                diag::DiagCategory::Input,
                diag::DiagLevel::Debug,
                diag::DiagEventKind::InputEvent {
                    kind: format!("persistent_reducers:{}", reducers.len()),
                    target: Some(target.as_u128()),
                    position: None,
                },
            );

            let mut temp_reducers: Vec<BoxedReducer> = reducers.drain(..).collect();
            let dispatch_result = temp_reducers.iter_mut().try_for_each(|reducer_wrapper| {
                reducer_wrapper(
                    &mut self.app_states,
                    &action,
                    target,
                    &mut effects,
                    input,
                    &callback_registry,
                    &mut self.next_req_id,
                )
            });
            reducers.extend(temp_reducers);
            dispatch_result?;
        }

        if let Some(reducers) = self.reducers.get_mut(&action_id) {
            diag::emit(
                diag::DiagCategory::Input,
                diag::DiagLevel::Debug,
                diag::DiagEventKind::InputEvent {
                    kind: format!("reducers:{}", reducers.len()),
                    target: Some(target.as_u128()),
                    position: None,
                },
            );

            let mut temp_reducers: Vec<BoxedReducer> = reducers.drain(..).collect();
            let dispatch_result = temp_reducers.iter_mut().try_for_each(|reducer_wrapper| {
                reducer_wrapper(
                    &mut self.app_states,
                    &action,
                    target,
                    &mut effects,
                    input,
                    &callback_registry,
                    &mut self.next_req_id,
                )
            });
            reducers.extend(temp_reducers);
            dispatch_result?;
        }

        // Reducer builders already reserved these IDs from this runtime's counter.
        // Renumbering here would invalidate IDs returned to reducers for cancellation.
        for effect in &effects {
            self.effect_callbacks.associate_effect(effect);
        }
        self.pending_effects.extend(effects);

        diag::emit(
            diag::DiagCategory::Input,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::InputEvent {
                kind: "dispatch_end".into(),
                target: Some(target.as_u128()),
                position: None,
            },
        );
        Ok(())
    }

    pub fn tick(&mut self, dt: CurrentTime) -> Result<TickResult> {
        use crate::Tick;
        let action = Tick { dt };
        let envelope: ActionEnvelope = action.into();
        self.dispatch_node(envelope, WidgetId::derived(0, &[0]))?;

        let resource_actions_dispatched = self.tick_resource_timers()?;

        let current_time = self.clock().current_time();
        let changed_motions =
            crate::motion::tick_motion(&mut self.runtime_state.motion, current_time);
        Ok(TickResult {
            changed_motions,
            resource_actions_dispatched,
        })
    }

    pub fn sync_motion_declarations(
        &mut self,
        declarations: &[crate::MotionDeclaration],
        layout: Option<&LayoutSnapshot>,
    ) -> Vec<(WidgetId, crate::MotionPropertyId)> {
        let current_time = self.clock().current_time();
        let snapshot = self.runtime_state.clone();
        let result = crate::motion::sync_motion_declarations(
            &mut self.runtime_state.motion,
            declarations,
            &snapshot,
            layout,
            current_time,
        );
        result.changed
    }

    pub fn sync_video_nodes(&mut self, registrations: &[VideoRegistration]) {
        let mut seen: HashSet<WidgetId> = HashSet::new();

        for reg in registrations {
            seen.insert(reg.node_id);
            let entry = self
                .runtime_state
                .video
                .states
                .entry(reg.node_id)
                .or_insert_with(crate::env::VideoState::default);
            entry.asset_source = reg.source.clone();
            entry.looped = reg.loop_playback;
            entry.audio = reg.audio.clone();
            if reg.autoplay && entry.status == VideoStatus::Stopped {
                entry.status = VideoStatus::Playing;
            }
        }

        self.runtime_state
            .video
            .states
            .retain(|node_id, _| seen.contains(node_id));
    }

    pub fn sync_web_nodes(&mut self, registrations: &[crate::registry::WebRegistration]) {
        let mut seen: HashSet<WidgetId> = HashSet::new();

        for reg in registrations {
            seen.insert(reg.node_id);
            let entry = self
                .runtime_state
                .web
                .states
                .entry(reg.node_id)
                .or_insert_with(crate::env::WebState::default);

            // Only update URL if it changes to avoid reload loops
            if entry.url != reg.url {
                entry.url = reg.url.clone();
                entry.loading = true; // Assume loading starts
            }
            entry.user_agent = reg.user_agent.clone();
        }

        self.runtime_state
            .web
            .states
            .retain(|node_id, _| seen.contains(node_id));
    }

    /// Queues a runtime effect that must be resolved by the core runtime.
    ///
    /// Shells call this for effects that require runtime-owned state or a
    /// post-layout pass instead of a host capability executor.
    pub fn queue_runtime_effect(&mut self, effect: RuntimeEffect) -> bool {
        match effect {
            RuntimeEffect::ScrollIntoView(request) => {
                self.queue_scroll_into_view(request);
                true
            }
            RuntimeEffect::Navigate(command) => {
                self.pending_navigation.push(command);
                true
            }
            RuntimeEffect::SelectionRegion { region_id, command } => {
                self.pending_selection_regions.push((region_id, command));
                true
            }
            RuntimeEffect::TextEditing { input_id, command } => {
                self.pending_text_editing.push((input_id, command));
                true
            }
            RuntimeEffect::TextScroll { input_id, command } => {
                self.pending_text_scroll.push((input_id, command));
                true
            }
            RuntimeEffect::TextFormValidation { form_id } => {
                self.pending_text_form_validation.push(form_id);
                true
            }
            RuntimeEffect::Cancel { req_id } => {
                self.effect_callbacks.finish_job(req_id, None);
                self.pending_job_cancellations.push(req_id);
                true
            }
            RuntimeEffect::ReleaseResource { .. } => false,
        }
    }

    /// Takes cancellation requests queued by app reducers.
    #[doc(hidden)]
    pub fn take_pending_job_cancellations(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.pending_job_cancellations)
    }

    /// Takes navigation commands queued since the previous shell turn.
    #[doc(hidden)]
    pub fn take_pending_navigation(&mut self) -> Vec<crate::NavigationCommand> {
        std::mem::take(&mut self.pending_navigation)
    }

    /// Reconciles runtime-owned widget state against the current lowered tree.
    ///
    /// Shells must call this after replacing the IR and before computing layout
    /// so an unmounted widget's state cannot affect the replacement tree's
    /// first frame.
    pub fn reconcile_ir(&mut self, ir: &CoreIR) {
        // A text field that has left the tree, or whose ID now belongs to a different kind of
        // widget, drops its editing session. When that ID becomes a text field again it starts
        // from the controlled model value rather than reviving a stale edit buffer. Text meant to
        // survive removal is kept by its restoration id, not its session.
        self.runtime_state.text_edit.states.retain(|id, _| {
            let semantic_input = ir.nodes.get(id).is_some_and(|node| {
                matches!(
                    &node.op,
                    Op::Semantics(semantics) if semantics.supports_text_editing()
                )
            });
            let mut current_id = Some(*id);
            let mut custom_input = false;
            while let Some(node_id) = current_id {
                if ir
                    .custom_render_objects
                    .get(&node_id)
                    .and_then(crate::ui::custom_render::downcast_render_object)
                    .is_some_and(|render_object| render_object.uses_text_edit_pipeline())
                {
                    custom_input = true;
                    break;
                }
                current_id = ir.nodes.get(&node_id).and_then(|node| node.parent);
            }
            semantic_input || custom_input
        });
        self.runtime_state.text_input_scroll.retain(|input_id| {
            crate::text_control::text_input_scroll_node_id(ir, input_id)
                .is_some_and(|scroll_id| ir.scroll_build_dependencies.contains(&scroll_id))
        });
        for (id, node) in &ir.nodes {
            let Op::Semantics(semantics) = &node.op else {
                continue;
            };
            if !semantics.supports_text_editing()
                || !ir
                    .custom_render_objects
                    .get(id)
                    .and_then(crate::ui::widgets::text_input::downcast_text_input_runtime_config)
                    .is_some_and(|config| config.controlled_selection)
            {
                continue;
            }
            let Some((anchor, caret)) = semantics.text_selection else {
                continue;
            };
            let selection_changed = self.runtime_state.text_edit.sync_controlled_selection(
                *id,
                semantics.value.as_deref().unwrap_or_default(),
                anchor,
                caret,
            );
            if selection_changed && self.runtime_state.interaction.is_focused(*id) {
                self.pending_text_scroll
                    .push((*id, crate::TextScrollCommand::Caret));
            }
        }
        self.runtime_state.viewport.reconcile(ir);
        self.runtime_state.range_slider.reconcile(ir);
        crate::selection::reconcile_selection_state(&mut self.runtime_state.selectable_text, ir);
        // A retained exit frame may keep the captured node in the IR after its
        // subtree becomes visual-only. Cancel that capture as part of tree
        // reconciliation so the next pointer event is free to reach the active
        // tree instead of first being consumed by the stale sequence.
        crate::input::gesture::cancel_unavailable_pointer_sequence(
            ir,
            &mut self.runtime_state.gesture,
            &mut self.runtime_state.interaction,
        );
        let active_scroll_nodes: HashSet<WidgetId> = ir
            .nodes
            .iter()
            .filter_map(|(id, node)| match node.op {
                Op::Layout(LayoutOp::Scroll { .. }) => Some(*id),
                _ => None,
            })
            .collect();
        self.runtime_state
            .scroll
            .retain_active(&active_scroll_nodes);
        if self
            .runtime_state
            .gesture
            .scrollbar_drag
            .is_some_and(|drag| !active_scroll_nodes.contains(&drag.node_id))
        {
            self.runtime_state.gesture.scrollbar_drag = None;
        }
    }

    /// Runs runtime work that depends on a freshly computed layout snapshot.
    ///
    /// Returns `true` when the hook changed runtime state and the shell should
    /// schedule another frame.
    pub fn post_layout_hook(&mut self, ir: &CoreIR, layout: &LayoutSnapshot) -> bool {
        self.post_layout_hook_after_frame(ir, layout, true)
    }

    /// Runs post-layout runtime work for a shell frame.
    ///
    /// Shells should refresh hover only after rebuilding the retained tree or
    /// recomputing layout. Other post-layout work, including viewport inertia,
    /// still advances on compositor-only frames.
    #[doc(hidden)]
    pub fn post_layout_hook_after_frame(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        refresh_hover: bool,
    ) -> bool {
        // Preserve correct behavior for direct Runtime embedders that have not
        // yet adopted the pre-layout reconciliation hook. Production shells
        // call `reconcile_ir` before layout, making this pass idempotent.
        self.reconcile_ir(ir);
        // Scroll offsets can outlive the content and viewport sizes they were
        // created for. Clamp them against this completed layout before using
        // them for scroll-into-view or rendering. A changed offset needs a
        // follow-up frame so layout and paint use the reconciled value.
        let mut needs_follow_up_frame = self.clamp_scroll_offsets_to_layout(ir, layout);
        needs_follow_up_frame |= refresh_hover && self.refresh_hover_state(ir, layout);
        needs_follow_up_frame |= self.apply_pending_scroll_into_view(ir, layout);
        needs_follow_up_frame |= self.reveal_new_active_descendants(ir, layout);
        needs_follow_up_frame |= self.apply_pending_selection_regions(ir);
        needs_follow_up_frame |= self.apply_pending_text_editing(ir, layout);
        let focused_text_edit_before_layout = self
            .runtime_state
            .interaction
            .focused
            .filter(|input_id| {
                crate::text_control::text_input_scroll_node_id(ir, *input_id).is_some()
            })
            .filter(|input_id| {
                self.runtime_state
                    .text_edit
                    .get(*input_id)
                    .is_some_and(|state| state.pending_model_sync)
            });
        needs_follow_up_frame |= self.auto_scroll_focused_text_input_after_layout(ir, layout);
        if focused_text_edit_before_layout.is_some_and(|input_id| {
            self.runtime_state
                .text_edit
                .get(input_id)
                .is_some_and(|state| !state.pending_model_sync)
        }) {
            self.update_focused_ime_state(ir, layout);
        }
        needs_follow_up_frame |= self.apply_pending_text_scroll(ir, layout);
        needs_follow_up_frame |= self.apply_pending_text_form_validation(ir);
        let current_time = self.clock().current_time();
        needs_follow_up_frame |=
            self.runtime_state
                .viewport
                .advance_inertia(ir, layout, current_time);

        let mut current_heroes = HashMap::new();

        for (id, node) in &ir.nodes {
            if let Op::Semantics(s) = &node.op {
                if let Some(tag) = &s.hero_tag {
                    if let Some(geom) = layout.get_node_geometry(*id) {
                        current_heroes.insert(tag.clone(), (*id, geom.rect));
                    }
                }
            }
        }

        // Detection logic for future flight motions
        for (tag, (_new_id, new_rect)) in &current_heroes {
            if let Some((_old_id, old_rect)) = self.runtime_state.hero.positions.get(tag) {
                if *new_rect != *old_rect {
                    // Logic to spawn overlay flight ghost would go here
                    diag::emit(
                        diag::DiagCategory::Layout,
                        diag::DiagLevel::Debug,
                        diag::DiagEventKind::AnchorPlacement {
                            widget: 0,
                            node: 0,
                            rect_x: old_rect.origin.x,
                            rect_y: old_rect.origin.y,
                            rect_w: old_rect.size.width,
                            rect_h: old_rect.size.height,
                            place_left: new_rect.origin.x,
                            place_top: new_rect.origin.y,
                            note: Some(format!("Hero flight: {}", tag)),
                        },
                    );
                }
            }
        }

        self.runtime_state.hero.positions = current_heroes;
        needs_follow_up_frame |= crate::text_control::update_text_input_scroll_snapshots(
            &mut self.runtime_state,
            ir,
            layout,
        );
        needs_follow_up_frame
    }

    fn clamp_scroll_offsets_to_layout(&mut self, ir: &CoreIR, layout: &LayoutSnapshot) -> bool {
        let mut changed = false;
        for (id, node) in &ir.nodes {
            let Op::Layout(LayoutOp::Scroll { direction, .. }) = &node.op else {
                continue;
            };
            let Some(current_offset) = self.runtime_state.scroll.offsets.get(id).copied() else {
                continue;
            };
            let Some(geometry) = layout.get_node_geometry(*id) else {
                continue;
            };
            let (content_extent, viewport_extent) = match direction {
                FlexDirection::Row => (geometry.content_size.width, geometry.rect.width()),
                FlexDirection::Column => (geometry.content_size.height, geometry.rect.height()),
            };
            if !(content_extent.is_finite() && viewport_extent.is_finite()) {
                continue;
            }

            let max_offset = (content_extent - viewport_extent).max(0.0);
            let next_offset = if current_offset.is_finite() {
                current_offset.clamp(0.0, max_offset)
            } else {
                0.0
            };
            if current_offset != next_offset {
                self.runtime_state.scroll.set_offset(*id, next_offset);
                changed = true;
            }
        }
        changed
    }

    fn auto_scroll_focused_text_input_after_layout(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> bool {
        let Some(input_id) = self.runtime_state.interaction.focused else {
            self.last_focused_text_input_viewport = None;
            return false;
        };
        let Some(scroll_id) = crate::text_control::text_input_scroll_node_id(ir, input_id) else {
            self.last_focused_text_input_viewport = None;
            return false;
        };
        let Some(inner_viewport_size) = layout
            .get_node_geometry(scroll_id)
            .map(|geometry| geometry.rect.size)
        else {
            self.last_focused_text_input_viewport = None;
            return false;
        };

        let mut viewport_sizes = vec![(scroll_id, inner_viewport_size)];
        for ancestor_scroll_id in
            crate::text_control::scroll_ancestors(ir, input_id, FlexDirection::Column)
        {
            if let Some(size) = layout
                .get_node_geometry(ancestor_scroll_id)
                .map(|geometry| geometry.rect.size)
            {
                viewport_sizes.push((ancestor_scroll_id, size));
            }
        }

        let viewport_changed =
            self.last_focused_text_input_viewport != Some((input_id, viewport_sizes.clone()));
        self.last_focused_text_input_viewport = Some((input_id, viewport_sizes));
        let current_text_layout = self
            .runtime_state
            .text_edit
            .get(input_id)
            .map(|state| {
                if !state.pending_model_sync {
                    return (true, false);
                }
                let model_value_changed = ir
                    .nodes
                    .get(&input_id)
                    .and_then(|node| match &node.op {
                        Op::Semantics(semantics) => semantics.value.as_deref(),
                        _ => None,
                    })
                    .is_some_and(|value| value != state.last_model_text);
                let has_current_composition =
                    state.preedit.is_some() || state.platform_composing.is_some();
                let layout_matches_edit = model_value_changed || has_current_composition;
                (layout_matches_edit, layout_matches_edit)
            })
            // A text field without a retained editing session still has a
            // current declarative value. Preserve viewport-change scrolling
            // for that initial/unfocused-session case.
            .unwrap_or((true, false));
        if !current_text_layout.0 || (!viewport_changed && !current_text_layout.1) {
            return false;
        }

        let current_time = self.clock().current_time();
        let mut context = crate::input::ControllerContext {
            ir,
            layout,
            text_edit: &mut self.runtime_state.text_edit,
            selectable_text: &mut self.runtime_state.selectable_text,
            context_menu: &mut self.runtime_state.context_menu,
            interaction: &mut self.runtime_state.interaction,
            scroll: &mut self.runtime_state.scroll,
            viewport: &self.runtime_state.viewport,
            gesture: &mut self.runtime_state.gesture,
            editing_convention: self.editing_convention,
            current_time,
            clipboard: self.clipboard_backend.as_ref(),
            measurer: self.measurer.as_ref(),
            dispatched_actions: Vec::new(),
        };
        crate::input::text::TextInputController::auto_scroll_textinput_after_layout(
            &mut context,
            input_id,
        )
    }

    fn apply_pending_selection_regions(&mut self, ir: &CoreIR) -> bool {
        let pending = std::mem::take(&mut self.pending_selection_regions);
        let mut changed = false;
        for (region_id, command) in pending {
            changed |= crate::selection::apply_region_command(
                &mut self.runtime_state.selectable_text,
                ir,
                region_id,
                command,
            )
            .is_ok();
        }
        changed
    }

    fn apply_pending_text_form_validation(&mut self, ir: &CoreIR) -> bool {
        let pending = std::mem::take(&mut self.pending_text_form_validation);
        let mut dispatched = false;
        for form_id in pending {
            let fields = ir
                .nodes
                .iter()
                .filter_map(|(id, node)| match &node.op {
                    Op::Semantics(semantics)
                        if semantics.supports_text_editing()
                            && semantics.text_form_id.as_deref() == Some(form_id.as_str()) =>
                    {
                        Some((*id, semantics.clone()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            for (id, semantics) in fields {
                let Some(entry) = semantics
                    .actions
                    .entries
                    .iter()
                    .find(|entry| entry.trigger == fission_ir::ActionTrigger::Validation)
                else {
                    continue;
                };
                let value = self.text_input_value(ir, id);
                let mut update = crate::UpdateTextInput::from_values(
                    id,
                    value.clone(),
                    value,
                    crate::TextEditSource::Programmatic,
                    crate::TextEditPhase::Validated,
                );
                update.validation_state = Some(semantics.validation_state);
                update.validation_message = semantics.validation_message.clone();
                let input = crate::input::scoped_action_input(
                    ir,
                    id,
                    crate::ActionInput::TextChanged(update),
                );
                let envelope = crate::ActionEnvelope {
                    id: crate::ActionId::from_u128(entry.action_id),
                    payload: entry.payload_data.clone().unwrap_or_else(|| {
                        serde_json::to_vec(&()).expect("unit action payload must serialize")
                    }),
                };
                if let Err(error) = self.dispatch_with_input(envelope, id, &input) {
                    diag::emit(
                        diag::DiagCategory::Input,
                        diag::DiagLevel::Warn,
                        diag::DiagEventKind::InputEvent {
                            kind: format!("text_form_validation:{error}"),
                            target: Some(id.as_u128()),
                            position: None,
                        },
                    );
                } else {
                    dispatched = true;
                }
            }
        }
        dispatched
    }

    fn apply_pending_text_editing(&mut self, ir: &CoreIR, layout: &LayoutSnapshot) -> bool {
        let pending = std::mem::take(&mut self.pending_text_editing);
        let mut changed = false;
        for (input_id, command) in pending {
            let result = match command {
                crate::TextEditingCommand::Focus => {
                    self.set_focused_widget(ir, Some(input_id), crate::TextEditSource::Programmatic)
                }
                crate::TextEditingCommand::Unfocus => {
                    if self.runtime_state.interaction.focused == Some(input_id) {
                        self.set_focused_widget(ir, None, crate::TextEditSource::Programmatic)
                    } else {
                        Ok(false)
                    }
                }
                crate::TextEditingCommand::SelectAll => {
                    let value = self.text_input_value(ir, input_id);
                    let end = crate::TextPosition::at_end(&value.text);
                    self.apply_text_edit_command_to(
                        ir,
                        layout,
                        input_id,
                        crate::TextEditCommand::SetSelection {
                            selection: crate::TextSelection {
                                base: crate::TextPosition::START,
                                extent: end,
                                affinity: crate::TextAffinity::Downstream,
                            },
                            source: crate::TextEditSource::Programmatic,
                        },
                    )
                }
                crate::TextEditingCommand::SetSelection(selection) => self
                    .apply_text_edit_command_to(
                        ir,
                        layout,
                        input_id,
                        crate::TextEditCommand::SetSelection {
                            selection,
                            source: crate::TextEditSource::Programmatic,
                        },
                    ),
                crate::TextEditingCommand::SetValue(value) => self.apply_text_edit_command_to(
                    ir,
                    layout,
                    input_id,
                    crate::TextEditCommand::SetValue {
                        value,
                        source: crate::TextEditSource::Programmatic,
                        phase: crate::TextValuePhase::Committed,
                    },
                ),
            };
            match result {
                Ok(applied) => changed |= applied,
                Err(error) => diag::emit(
                    diag::DiagCategory::Input,
                    diag::DiagLevel::Warn,
                    diag::DiagEventKind::InputEvent {
                        kind: format!("text_editing_controller:{error}"),
                        target: Some(input_id.as_u128()),
                        position: None,
                    },
                ),
            }
        }
        changed
    }

    /// Applies a complete edit to a specific text input through the same
    /// transaction, formatter, action, scrolling, and IME path as user input.
    #[doc(hidden)]
    pub fn apply_text_edit_command_to(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        input_id: WidgetId,
        command: crate::TextEditCommand,
    ) -> Result<bool> {
        use crate::input::text::TextInputController;
        use crate::input::ControllerContext;

        let previous_text_state = self.runtime_state.text_edit.get(input_id).cloned();
        let current_time = self.clock().current_time();
        let (handled, dispatched_actions) = {
            let mut context = ControllerContext {
                ir,
                layout,
                text_edit: &mut self.runtime_state.text_edit,
                selectable_text: &mut self.runtime_state.selectable_text,
                context_menu: &mut self.runtime_state.context_menu,
                interaction: &mut self.runtime_state.interaction,
                scroll: &mut self.runtime_state.scroll,
                viewport: &self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                editing_convention: self.editing_convention,
                current_time,
                clipboard: self.clipboard_backend.as_ref(),
                measurer: self.measurer.as_ref(),
                dispatched_actions: Vec::new(),
            };
            let handled =
                TextInputController.handle_text_edit_command_for(&mut context, input_id, command);
            (handled, context.dispatched_actions)
        };
        if let Err(error) = self.dispatch_input_actions(dispatched_actions) {
            if let Some(previous) = previous_text_state {
                self.runtime_state
                    .text_edit
                    .states
                    .insert(input_id, previous);
            } else {
                self.runtime_state.text_edit.states.remove(&input_id);
            }
            return Err(error);
        }
        if self.runtime_state.interaction.focused == Some(input_id) {
            self.update_focused_ime_state(ir, layout);
        }
        Ok(handled)
    }

    /// Patches the current live text value into an opted-in TextInput's IR.
    ///
    /// Native shells use this between full component rebuilds while a large
    /// editor is being typed into. Unsupported TextInput projections return
    /// `false`, requiring the shell to use its normal rebuild path.
    #[doc(hidden)]
    pub fn patch_coalesced_text_input(&self, ir: &mut CoreIR, input_id: WidgetId) -> bool {
        let Some(state) = self.runtime_state.text_edit.get(input_id) else {
            return false;
        };
        crate::ui::widgets::text_input::patch_live_text_input(ir, input_id, state)
    }

    fn apply_pending_text_scroll(&mut self, ir: &CoreIR, layout: &LayoutSnapshot) -> bool {
        let pending = std::mem::take(&mut self.pending_text_scroll);
        let mut changed = false;
        let mut sync_focused_ime = false;
        for (input_id, command) in pending {
            if let Ok(applied) = crate::TextScrollController::new(input_id).apply_changed(
                &mut self.runtime_state,
                ir,
                layout,
                command,
            ) {
                changed |= applied;
                sync_focused_ime |= self.runtime_state.interaction.focused == Some(input_id);
            }
        }
        if sync_focused_ime {
            self.update_focused_ime_state(ir, layout);
        }
        changed
    }

    fn dispatch_input_actions(
        &mut self,
        dispatched_actions: Vec<(WidgetId, ActionEnvelope, ActionInput)>,
    ) -> Result<()> {
        for (target, action, input) in dispatched_actions {
            self.dispatch_node_with_input(action, target, &input)?;
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn update_focused_ime_state(&mut self, ir: &CoreIR, layout: &LayoutSnapshot) {
        let Some(ime_handler) = self.ime_handler.clone() else {
            return;
        };
        let Some(focused_id) = self.runtime_state.interaction.focused else {
            ime_handler.set_ime_allowed(false);
            return;
        };

        let mut walk = Some(focused_id);
        while let Some(node_id) = walk {
            if let Some(any_ro) = ir.custom_render_objects.get(&node_id) {
                if let Some(render_obj) = crate::ui::custom_render::downcast_render_object(any_ro) {
                    let accepts_text = render_obj.accepts_text_input();
                    ime_handler.set_ime_allowed(accepts_text);
                    if accepts_text {
                        if let Some(value) = render_obj.editing_value() {
                            ime_handler.set_editing_value(&value);
                        }
                        let node_rect = layout
                            .get_node_rect(node_id)
                            .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                        if let Some(local_cursor_area) = render_obj.ime_cursor_area(node_rect) {
                            if let Some(cursor_area) = self.map_custom_render_local_rect(
                                ir,
                                layout,
                                node_id,
                                local_cursor_area,
                            ) {
                                ime_handler.set_ime_cursor_area(cursor_area);
                            }
                        }
                    }
                    return;
                }
            }
            walk = ir.nodes.get(&node_id).and_then(|node| node.parent);
        }

        let accepts_text = ir
            .nodes
            .get(&focused_id)
            .and_then(|node| match &node.op {
                Op::Semantics(semantics) => Some(semantics.supports_text_editing()),
                _ => None,
            })
            .unwrap_or(false);
        ime_handler.set_ime_allowed(accepts_text);

        if accepts_text {
            let editing_value = self
                .runtime_state
                .text_edit
                .get(focused_id)
                .map(crate::env::TextEditState::editing_value)
                .or_else(|| {
                    let semantics = ir.nodes.get(&focused_id).and_then(|node| match &node.op {
                        Op::Semantics(semantics) => Some(semantics),
                        _ => None,
                    })?;
                    let text = semantics.value.clone().unwrap_or_default();
                    let (anchor, caret) =
                        semantics.text_selection.unwrap_or((text.len(), text.len()));
                    let selection = crate::TextSelection::new(
                        &text,
                        anchor,
                        caret,
                        crate::TextAffinity::Downstream,
                    )
                    .unwrap_or_else(|_| {
                        crate::TextSelection::collapsed(crate::TextPosition::at_end(&text))
                    });
                    Some(crate::TextEditingValue {
                        text,
                        selection,
                        composing: None,
                    })
                });
            if let Some(editing_value) = editing_value.as_ref() {
                ime_handler.set_editing_value(editing_value);
            }

            let input_time = self.clock().current_time();
            let cursor_area = {
                let mut ctx = crate::input::ControllerContext {
                    ir,
                    layout,
                    text_edit: &mut self.runtime_state.text_edit,
                    selectable_text: &mut self.runtime_state.selectable_text,
                    context_menu: &mut self.runtime_state.context_menu,
                    interaction: &mut self.runtime_state.interaction,
                    scroll: &mut self.runtime_state.scroll,
                    viewport: &self.runtime_state.viewport,
                    gesture: &mut self.runtime_state.gesture,
                    editing_convention: self.editing_convention,
                    current_time: input_time,
                    clipboard: self.clipboard_backend.as_ref(),
                    measurer: self.measurer.as_ref(),
                    dispatched_actions: Vec::new(),
                };
                crate::input::text::TextInputController::ime_cursor_area(&mut ctx, focused_id)
            };
            if let Some(cursor_area) = cursor_area {
                ime_handler.set_ime_cursor_area(cursor_area);
            }
        }
    }

    fn dispatch_text_session_action(
        &mut self,
        ir: &CoreIR,
        id: WidgetId,
        trigger: fission_ir::semantics::ActionTrigger,
        source: crate::TextEditSource,
        phase: crate::TextEditPhase,
    ) -> Result<()> {
        let Some(semantics) = ir.nodes.get(&id).and_then(|node| match &node.op {
            Op::Semantics(semantics) if semantics.supports_text_editing() => Some(semantics),
            _ => None,
        }) else {
            return Ok(());
        };
        let value = self.text_input_value(ir, id);
        if let Some((envelope, input)) = crate::input::prepare_scoped_text_session_action(
            ir, semantics, id, trigger, value, source, phase,
        ) {
            self.dispatch_node_with_input(envelope, id, &input)?;
        }
        Ok(())
    }

    /// Applies one focus transition and all of its text-session side effects.
    ///
    /// Shell accessibility adapters and runtime focus navigation use this
    /// boundary so focus/blur actions, select-all-on-focus, and IME lifetime do
    /// not diverge by input source.
    #[doc(hidden)]
    pub fn set_focused_widget(
        &mut self,
        ir: &CoreIR,
        next: Option<WidgetId>,
        source: crate::TextEditSource,
    ) -> Result<bool> {
        let current = self.runtime_state.interaction.focused;
        if current == next {
            return Ok(false);
        }

        self.clear_text_pending_on_blur(current, next);
        self.dispatch_custom_blur_actions(ir, current, next)?;
        if let Some(old_id) = current {
            if source == crate::TextEditSource::Pointer {
                self.dispatch_text_session_action(
                    ir,
                    old_id,
                    fission_ir::semantics::ActionTrigger::TapOutside,
                    source,
                    crate::TextEditPhase::TapOutside,
                )?;
            }
            self.dispatch_text_session_action(
                ir,
                old_id,
                fission_ir::semantics::ActionTrigger::Blur,
                source,
                crate::TextEditPhase::Blurred,
            )?;
        }

        self.runtime_state.interaction.set_focused(next);
        self.focus_semantic_anchor = next.and_then(|node_id| focus_semantic_anchor(ir, node_id));
        // Focus rings follow the way focus moved: keyboard navigation shows them, a click hides
        // them, and programmatic focus keeps whichever the user was last using.
        match source {
            crate::TextEditSource::Keyboard => self.runtime_state.interaction.focus_visible = true,
            crate::TextEditSource::Pointer => self.runtime_state.interaction.focus_visible = false,
            _ => {}
        }
        if let Some(new_id) = next {
            let select_all = ir
                .custom_render_objects
                .get(&new_id)
                .and_then(crate::ui::widgets::text_input::downcast_text_input_runtime_config)
                .is_some_and(|config| config.select_all_on_focus);
            if select_all {
                self.pending_text_editing
                    .push((new_id, crate::TextEditingCommand::SelectAll));
            }
        }

        if let Some(ime_handler) = &self.ime_handler {
            let accepts_text = next.is_some_and(|id| {
                if let Some(Op::Semantics(semantics)) = ir.nodes.get(&id).map(|node| &node.op) {
                    if semantics.supports_text_editing() {
                        return !semantics.disabled && !semantics.read_only;
                    }
                }

                let mut current = Some(id);
                while let Some(node_id) = current {
                    if ir
                        .custom_render_objects
                        .get(&node_id)
                        .and_then(crate::ui::custom_render::downcast_render_object)
                        .is_some_and(|render_object| render_object.accepts_text_input())
                    {
                        return true;
                    }
                    current = ir.nodes.get(&node_id).and_then(|node| node.parent);
                }
                false
            });
            ime_handler.set_ime_allowed(accepts_text);
        }

        if let Some(new_id) = next {
            self.dispatch_text_session_action(
                ir,
                new_id,
                fission_ir::semantics::ActionTrigger::Focus,
                source,
                crate::TextEditPhase::Focused,
            )?;
        }
        Ok(true)
    }

    fn dispatch_custom_blur_actions(
        &mut self,
        ir: &CoreIR,
        old_focus: Option<WidgetId>,
        new_focus: Option<WidgetId>,
    ) -> Result<()> {
        let mut retained_ancestors = std::collections::BTreeSet::new();
        let mut current = new_focus;
        while let Some(node_id) = current {
            retained_ancestors.insert(node_id);
            current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        }

        let mut current = old_focus;
        while let Some(old_id) = current {
            if !retained_ancestors.contains(&old_id) {
                if let Some(any_ro) = ir.custom_render_objects.get(&old_id) {
                    if let Some(render_obj) =
                        crate::ui::custom_render::downcast_render_object(any_ro)
                    {
                        if render_obj.accepts_text_input() {
                            if let Some(ime_handler) = &self.ime_handler {
                                ime_handler.set_ime_allowed(false);
                            }
                        }
                        for (target, envelope) in render_obj.blur_actions(old_id) {
                            self.dispatch_node(envelope, target)?;
                        }
                    }
                }
            }
            current = ir.nodes.get(&old_id).and_then(|node| node.parent);
        }
        Ok(())
    }

    /// Sets the smallest area a control answers to for pointer and touch
    /// input. Pass [`HitTargetPolicy::EXACT`](crate::hit_test::HitTargetPolicy::EXACT)
    /// to hit test drawn bounds only.
    pub fn set_hit_target_policy(&mut self, policy: crate::hit_test::HitTargetPolicy) {
        self.hit_targets = policy;
    }

    pub fn hit_target_policy(&self) -> crate::hit_test::HitTargetPolicy {
        self.hit_targets
    }

    pub fn hit_test(
        &self,
        point: LayoutPoint,
        ir: &CoreIR,
        snapshot: &LayoutSnapshot,
    ) -> Option<WidgetId> {
        crate::hit_test::hit_test_with_viewports(
            ir,
            snapshot,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            point,
        )
    }

    fn find_autofocus_node(ir: &CoreIR) -> Option<WidgetId> {
        fn walk(ir: &CoreIR, node_id: WidgetId) -> Option<WidgetId> {
            let node = ir.nodes.get(&node_id)?;
            if let Op::Semantics(semantics) = &node.op {
                if semantics.autofocus && semantics.focusable && !semantics.disabled {
                    return Some(node_id);
                }
            }
            for child_id in &node.children {
                if let Some(found) = walk(ir, *child_id) {
                    return Some(found);
                }
            }
            None
        }

        ir.root.and_then(|root| walk(ir, root))
    }
}
