#[path = "runtime_hover.rs"]
mod runtime_hover;
#[path = "runtime_scroll.rs"]
mod scroll;
#[path = "runtime_text_focus.rs"]
mod text_focus;

use crate::action::{Action, ActionEnvelope, ActionId, GlobalState};
use crate::async_runtime::ServiceStopPayload;
use crate::effect::{
    ActionInput, Effect, EffectEnvelope, KeyPressInput, RuntimeEffect, ScrollAlignment, ScrollAxis,
    ScrollBehavior, ScrollIntoViewRequest,
};
use crate::env::{RuntimeState, VideoStatus};
use crate::registry::{
    ActionRegistry, ResourcePolicy, RuntimeResourceDeclaration, RuntimeResourceKind,
    TimerMissedTickPolicy, TimerResource, VideoRegistration,
};
use crate::{BoxedReducer, EffectCallbackRegistry};
use crate::{
    Clipboard, Clock, CurrentTime, ImeHandler, InputEvent, KeyCode, KeyEvent, PointerButton,
    PointerEvent, PointerId, ResourceExecutionContext,
};
use anyhow::{anyhow, Context, Result};
use fission_diagnostics::prelude as diag;
use fission_ir::{CoreIR, FlexDirection, FocusPolicy, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot, TextMeasurer};
use glam::{Mat4, Vec4};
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
enum ActiveResourceKind {
    Job,
    Service {
        service_name: String,
        slot_key: String,
    },
    Timer {
        interval_ms: u64,
        payload: Vec<u8>,
        on_tick: Option<ActionEnvelope>,
        next_fire_at: CurrentTime,
        missed_tick_policy: TimerMissedTickPolicy,
    },
}

#[derive(Debug, Clone)]
struct ActiveResource {
    generation: u64,
    deps: Option<Vec<u8>>,
    policy: ResourcePolicy,
    kind: ActiveResourceKind,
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

fn intersect_layout_rect(first: LayoutRect, second: LayoutRect) -> Option<LayoutRect> {
    let left = first.x().max(second.x());
    let top = first.y().max(second.y());
    let right = first.right().min(second.right());
    let bottom = first.bottom().min(second.bottom());
    (right > left && bottom > top)
        .then(|| LayoutRect::new(left, top, right - left, bottom - top))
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
            focus_barriers_in_tree_order, get_all_focusable_nodes, is_descendant_or_self,
            is_enabled_focus_node, preferred_focus_node_in_scope,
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

        let focusable_nodes = get_all_focusable_nodes(ir);
        let newly_mounted_autofocus = focusable_nodes.iter().copied().find(|id| {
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
        self.autofocus_nodes = focusable_nodes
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

    fn tick_resource_timers(&mut self) -> Result<usize> {
        let now = self.clock().current_time();
        let mut ticks = Vec::new();

        for resource in self.active_resources.values_mut() {
            if let ActiveResourceKind::Timer {
                interval_ms,
                payload,
                on_tick,
                next_fire_at,
                missed_tick_policy,
            } = &mut resource.kind
            {
                let Some(action) = on_tick.clone() else {
                    continue;
                };

                let interval_ms = (*interval_ms).max(1);
                if now >= *next_fire_at {
                    match missed_tick_policy {
                        TimerMissedTickPolicy::CatchUp => {
                            while now >= *next_fire_at {
                                ticks.push((action.clone(), payload.clone()));
                                *next_fire_at = next_fire_at.saturating_add(interval_ms);
                            }
                        }
                        TimerMissedTickPolicy::Coalesce => {
                            ticks.push((action.clone(), payload.clone()));
                            // Deadline-style UI timers carry no value for old
                            // intervals. Skip elapsed deadlines before the
                            // current reducer can reconcile its next state.
                            let elapsed = now.saturating_sub(*next_fire_at);
                            let elapsed_intervals = (elapsed / interval_ms).saturating_add(1);
                            *next_fire_at = next_fire_at
                                .saturating_add(interval_ms.saturating_mul(elapsed_intervals));
                        }
                    }
                }
            }
        }

        let dispatched = ticks.len();
        for (action, payload) in ticks {
            self.dispatch_node_with_input(
                action,
                WidgetId::derived(0, &[0]),
                &ActionInput::TimerTick { payload },
            )?;
        }

        Ok(dispatched)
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
        if let Some(ancestor_scroll_id) = crate::text_control::text_input_ancestor_scroll_node_id(
            ir,
            input_id,
            FlexDirection::Column,
        ) {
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
        for (input_id, command) in pending {
            changed |= crate::TextScrollController::new(input_id)
                .apply(&mut self.runtime_state, ir, layout, command)
                .is_ok();
        }
        changed
    }

    /// Monotonic clock deadline for the active long press, when one is pending.
    pub fn next_long_press_deadline(&self) -> Option<crate::time::CurrentTime> {
        let gesture = &self.runtime_state.gesture;
        if gesture.long_press_dispatched
            || gesture.is_panning
            || gesture.target_node.is_none()
            || !matches!(
                gesture.pressed_button,
                Some(crate::event::PointerButton::Primary)
            )
        {
            return None;
        }
        gesture
            .press_started_at
            .map(|started| started.saturating_add(500))
    }

    /// Dispatch a due long press without waiting for another pointer event.
    ///
    /// Shells call this after advancing the shared runtime clock. Returning
    /// `true` means the semantic action was dispatched and the retained tree
    /// may need rebuilding.
    pub fn dispatch_due_long_press(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<bool> {
        let Some(deadline) = self.next_long_press_deadline() else {
            return Ok(false);
        };
        if self.clock().current_time() < deadline {
            return Ok(false);
        }
        let Some(point) = self.runtime_state.gesture.last_point else {
            return Ok(false);
        };
        self.handle_input(
            InputEvent::Gesture(crate::event::GestureEvent::LongPress { point }),
            ir,
            layout,
        )?;
        Ok(self.runtime_state.gesture.long_press_dispatched)
    }

    pub fn handle_input(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<()> {
        self.handle_input_with_outcome(event, ir, layout)
            .map(|_| ())
    }

    /// Handles input and reports whether a custom render object consumed it.
    ///
    /// Shells can use this to avoid rebuilding the retained widget tree for
    /// pointer movement that did not change hover state, while still
    /// invalidating when an app-owned render object handles the raw event.
    pub fn handle_input_with_outcome(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<InputOutcome> {
        use crate::hit_test::{
            find_neighbor_focus_node, find_next_focus_node, hit_test_with_viewports, FocusDirection,
        };
        use crate::input::gesture::GestureController;
        use crate::input::hover::HoverController;
        use crate::input::selectable_text::SelectableTextController;
        use crate::input::slider::SliderController;
        use crate::input::text::TextInputController;
        use crate::input::{ControllerContext, InputController};
        use crate::scrollbar::scrollbar_hit_test;
        use crate::ui::custom_render::downcast_render_object;

        self.reconcile_focus_with_layout(ir, layout)?;
        self.custom_pointer_captures
            .retain(|_, capture| ir.custom_render_objects.contains_key(&capture.node_id));
        crate::input::update_focus_modality(&mut self.runtime_state.interaction, &event);
        let cancelled_pointer_sequence = crate::input::gesture::cancel_unavailable_pointer_sequence(
            ir,
            &mut self.runtime_state.gesture,
            &mut self.runtime_state.interaction,
        );
        if cancelled_pointer_sequence && matches!(&event, InputEvent::Pointer(_)) {
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome::default());
        }
        let input_time = self.clock().current_time();

        if self.runtime_state.interaction.focused.is_none() {
            if let Some(autofocus_id) = Self::find_autofocus_node(ir) {
                self.set_focused_widget(
                    ir,
                    Some(autofocus_id),
                    crate::TextEditSource::Programmatic,
                )?;
            }
        }

        // Declared shortcuts belong to the semantic focus chain, so resolve
        // them before custom render objects and input controllers get a chance
        // to consume the event. This lets an editor handle its own text keys
        // while application shortcuts such as Ctrl+F still reach an ancestor.
        // Tab remains reserved for tree-wide focus traversal, except when the
        // focused text editor explicitly opts into handling it (for example,
        // to commit a spreadsheet cell and move to its neighbour).
        let declared_key = match &event {
            InputEvent::Keyboard(KeyEvent::Down {
                key_code,
                modifiers,
            }) => Some((key_code, *modifiers, None)),
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code,
                modifiers,
                text,
            }) => Some((key_code, *modifiers, Some(text.as_str()))),
            _ => None,
        };
        if let Some((key_code, modifiers, text)) = declared_key {
            let action = if matches!(key_code, KeyCode::Tab) {
                crate::hit_test::declared_text_input_tab_action(
                    ir,
                    self.runtime_state.interaction.focused,
                    modifiers,
                )
            } else {
                crate::hit_test::declared_key_action(
                    ir,
                    self.runtime_state.interaction.focused,
                    key_code,
                    modifiers,
                )
            };
            if let Some((node_id, action)) = action {
                let input = crate::input::scoped_action_input(
                    ir,
                    node_id,
                    ActionInput::KeyPress(KeyPressInput {
                        key_code: key_code.clone(),
                        modifiers,
                        text: text.map(str::to_owned),
                    }),
                );
                self.dispatch_node_with_input(
                    ActionEnvelope {
                        id: ActionId::from_u128(action.action_id),
                        payload: action.payload_data.unwrap_or_default(),
                    },
                    node_id,
                    &input,
                )?;
                self.update_focused_ime_state(ir, layout);
                return Ok(InputOutcome::default());
            }
        }

        if matches!(event, InputEvent::Pointer(_)) {
            let dispatched_actions = {
                let mut ctx = ControllerContext {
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
                let mut hover_controller = HoverController;
                let _ = hover_controller.handle_event(&mut ctx, &event);
                ctx.dispatched_actions
            };
            self.dispatch_input_actions(dispatched_actions)?;
        }

        // --- Custom render object event handling (runs first) ----------------
        // For pointer events we hit-test, then walk up from the hit node to
        // check whether any ancestor carries a custom render object.  The
        // first one that returns `handled = true` short-circuits the entire
        // standard controller chain.
        let pointer_has_custom_capture = match &event {
            InputEvent::Pointer(pointer_event) => Self::pointer_event_id(pointer_event)
                .is_some_and(|pointer_id| self.custom_pointer_captures.contains_key(&pointer_id)),
            _ => false,
        };
        let pointer_targets_scrollbar = !pointer_has_custom_capture
            && match &event {
                InputEvent::Pointer(PointerEvent::Down { point, button, .. })
                    if matches!(button, PointerButton::Primary) =>
                {
                    scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, *point).is_some()
                }
                InputEvent::Pointer(PointerEvent::Move { pointer_id, .. })
                | InputEvent::Pointer(PointerEvent::Up { pointer_id, .. }) => self
                    .runtime_state
                    .gesture
                    .scrollbar_drag
                    .is_some_and(|drag| drag.pointer_id == *pointer_id),
                InputEvent::Pointer(PointerEvent::Scroll { point, .. }) => {
                    scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, *point).is_some()
                }
                _ => false,
            };

        if !pointer_targets_scrollbar {
            if let (Some(point), InputEvent::Pointer(pointer_event)) =
                (Self::event_point(&event), &event)
            {
                let pointer_id = Self::pointer_event_id(pointer_event);
                let captured_node_id = pointer_id.and_then(|id| {
                    self.custom_pointer_captures
                        .get(&id)
                        .map(|capture| capture.node_id)
                });
                let mut hit_node_id = None;
                let mut target_ro: Option<(WidgetId, &fission_ir::AnyRenderObject)> =
                    captured_node_id.and_then(|id| {
                        ir.custom_render_objects.get(&id).map(|object| (id, object))
                    });

                if target_ro.is_none() {
                    hit_node_id = hit_test_with_viewports(
                        ir,
                        layout,
                        &self.runtime_state.scroll,
                        &self.runtime_state.viewport,
                        point,
                    );
                    if let Some(hit_node) = hit_node_id {
                        let mut walk = Some(hit_node);
                        while let Some(node_id) = walk {
                            if let Some(object) = ir.custom_render_objects.get(&node_id) {
                                target_ro = Some((node_id, object));
                                break;
                            }
                            walk = ir.nodes.get(&node_id).and_then(|node| node.parent);
                        }
                    }

                    if target_ro.is_none() {
                        for (node_id, object) in &ir.custom_render_objects {
                            if Self::visual_node_rect(
                                ir,
                                layout,
                                &self.runtime_state.scroll,
                                &self.runtime_state.viewport,
                                *node_id,
                            )
                            .is_some_and(|rect| rect.contains(point))
                            {
                                target_ro = Some((*node_id, object));
                                break;
                            }
                        }
                    }
                }

                if let Some((node_id, any_object)) = target_ro {
                    if let Some(render_object) = downcast_render_object(any_object) {
                        let node_layout_rect = layout
                            .get_node_rect(node_id)
                            .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                        let node_rect = Self::visual_node_rect(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            node_id,
                        )
                        .unwrap_or(node_layout_rect);
                        let node_space_point = crate::hit_test::point_to_node_space(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            node_id,
                            point,
                        );
                        let local_point = LayoutPoint::new(
                            node_space_point.x - node_layout_rect.origin.x,
                            node_space_point.y - node_layout_rect.origin.y,
                        );
                        let hit_result = render_object.hit_test(local_point, node_layout_rect);
                        let captured = pointer_id.is_some_and(|id| {
                            self.custom_pointer_captures
                                .get(&id)
                                .is_some_and(|capture| capture.node_id == node_id)
                        });

                        if hit_result.hit || captured {
                            let existing_capture = pointer_id.and_then(|id| {
                                self.custom_pointer_captures.get(&id).cloned()
                            });
                            let is_touch_event = matches!(
                                pointer_event,
                                PointerEvent::Down {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Move {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Up {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Cancel {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                }
                            );
                            if let (Some(pointer_id), Some(capture)) =
                                (pointer_id, existing_capture.as_ref())
                            {
                                if capture.forward_touch_to_viewport && is_touch_event {
                                    if let Some(active) =
                                        self.custom_pointer_captures.get_mut(&pointer_id)
                                    {
                                        match pointer_event {
                                            PointerEvent::Down {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Move {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Up {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Cancel {
                                                point, modifiers, ..
                                            } => {
                                                active.last_point = *point;
                                                active.modifiers = *modifiers;
                                            }
                                            _ => {}
                                        }
                                    }
                                    let viewport_handled =
                                        self.handle_viewport_input(ir, layout, &event)?;
                                    if viewport_handled {
                                        if let Some(viewport_id) = capture.viewport_node_id {
                                            self.cancel_viewport_custom_pointer_captures(
                                                ir,
                                                layout,
                                                viewport_id,
                                            )?;
                                        }
                                    }
                                    let claimed = self
                                        .custom_pointer_captures
                                        .get(&pointer_id)
                                        .is_some_and(|active| active.viewport_claimed);
                                    if claimed {
                                        if matches!(
                                            pointer_event,
                                            PointerEvent::Up { .. } | PointerEvent::Cancel { .. }
                                        ) {
                                            self.custom_pointer_captures.remove(&pointer_id);
                                            self.runtime_state.interaction.pressed.clear();
                                            self.runtime_state.interaction.last_down_point = None;
                                        }
                                        self.update_focused_ime_state(ir, layout);
                                        return Ok(InputOutcome {
                                            custom_render_object_handled: true,
                                        });
                                    }
                                }
                            }

                            let pointer = crate::ui::custom_render::CustomPointerEvent {
                                event: pointer_event.clone(),
                                local_point,
                                hit_result,
                                captured,
                            };
                            let crate::ui::custom_render::CustomPointerEventResult {
                                result,
                                capture_pointer,
                                forward_touch_to_viewport,
                                focus_target,
                            } = render_object.handle_pointer_event(node_id, &pointer, node_rect);
                            let handled = result.handled || captured;
                            let is_down = matches!(pointer_event, PointerEvent::Down { .. });
                            let mut forward_viewport_down = None;
                            if let Some(pointer_id) = pointer_id {
                                if is_down
                                    && result.handled
                                    && capture_pointer
                                    && !self.custom_pointer_captures.contains_key(&pointer_id)
                                {
                                    if let PointerEvent::Down {
                                        button,
                                        kind,
                                        point,
                                        modifiers,
                                        ..
                                    } = pointer_event
                                    {
                                        let viewport_node_id =
                                            (forward_touch_to_viewport
                                                && matches!(
                                                    kind,
                                                    crate::event::PointerKind::Touch
                                                ))
                                            .then(|| Self::interactive_viewport_ancestor(ir, node_id))
                                            .flatten();
                                        let forward_touch_to_viewport =
                                            viewport_node_id.is_some();
                                        self.custom_pointer_captures.insert(
                                            pointer_id,
                                            CustomPointerCapture {
                                                node_id,
                                                button: (*button).clone(),
                                                forward_touch_to_viewport,
                                                viewport_node_id,
                                                viewport_claimed: false,
                                                kind: *kind,
                                                last_point: *point,
                                                modifiers: *modifiers,
                                            },
                                        );
                                        if forward_touch_to_viewport {
                                            forward_viewport_down =
                                                viewport_node_id.map(|id| (pointer_id, id));
                                        }
                                    }
                                }
                                let release_capture = match pointer_event {
                                    PointerEvent::Up { button, .. } => self
                                        .custom_pointer_captures
                                        .get(&pointer_id)
                                        .is_some_and(|capture| capture.button == (*button).clone()),
                                    PointerEvent::Cancel { .. } => true,
                                    _ => false,
                                };
                                if release_capture {
                                    self.custom_pointer_captures.remove(&pointer_id);
                                }
                            }

                            if handled {
                                if matches!(
                                    pointer_event,
                                    PointerEvent::Down {
                                        button: PointerButton::Primary,
                                        ..
                                    }
                                ) {
                                    let focus_source = hit_node_id.unwrap_or(node_id);
                                    let requested_focus_target = focus_target.filter(|target| {
                                        crate::hit_test::is_enabled_focus_node(ir, *target)
                                    });
                                    self.set_focused_widget(
                                        ir,
                                        Some(requested_focus_target.unwrap_or_else(|| {
                                            Self::custom_render_focus_target(
                                                ir,
                                                focus_source,
                                                node_id,
                                            )
                                        })),
                                        crate::TextEditSource::Pointer,
                                    )?;
                                    if requested_focus_target.is_none() {
                                        if let Some(ime_handler) = &self.ime_handler {
                                            let accepts_text = render_object.accepts_text_input();
                                            ime_handler.set_ime_allowed(accepts_text);
                                            if accepts_text {
                                                if let Some(local_rect) = render_object
                                                    .ime_cursor_area(node_layout_rect)
                                                {
                                                    if let Some(rect) = self
                                                        .map_custom_render_local_rect(
                                                            ir,
                                                            layout,
                                                            node_id,
                                                            local_rect,
                                                        )
                                                    {
                                                        ime_handler.set_ime_cursor_area(rect);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                self.dispatch_custom_event_result(ir, result)?;
                                if let Some((pointer_id, viewport_node_id)) = forward_viewport_down
                                {
                                    let viewport_handled =
                                        self.handle_viewport_input(ir, layout, &event)?;
                                    self.runtime_state
                                        .viewport
                                        .allow_pan_for_pointer(pointer_id);
                                    if viewport_handled {
                                        self.cancel_viewport_custom_pointer_captures(
                                            ir,
                                            layout,
                                            viewport_node_id,
                                        )?;
                                    }
                                }
                                self.update_focused_ime_state(ir, layout);
                                return Ok(InputOutcome {
                                    custom_render_object_handled: true,
                                });
                            }
                        }
                    }
                }
            }
        }

        // --- Keyboard events → focused node's custom render object -----------
        // Keyboard events have no point, so we route them to the focused node
        // (if any) and walk up its ancestor chain looking for a custom render
        // object.  This allows custom editor nodes to handle arrow keys,
        // typing, etc. before the framework's default focus-navigation logic.
        if matches!(
            event,
            InputEvent::Keyboard(_)
                | InputEvent::Ime(_)
                | InputEvent::Editing(_)
                | InputEvent::TextEdit(_)
        ) {
            if let Some(focused_id) = self.runtime_state.interaction.focused {
                let mut walk_id = Some(focused_id);
                while let Some(nid) = walk_id {
                    if let Some(any_ro) = ir.custom_render_objects.get(&nid) {
                        if let Some(render_obj) = downcast_render_object(any_ro) {
                            if render_obj.uses_text_edit_pipeline() {
                                break;
                            }
                            let node_rect = layout
                                .get_node_rect(nid)
                                .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                            let result = render_obj.handle_event(nid, &event, node_rect);
                            if result.handled {
                                for (target, envelope) in result.actions {
                                    self.dispatch_node(envelope, target)?;
                                }
                                self.dispatch_input_actions(
                                    result
                                        .input_actions
                                        .into_iter()
                                        .map(|(target, envelope, input)| {
                                            let input = crate::input::scoped_action_input(
                                                ir, target, input,
                                            );
                                            (target, envelope, input)
                                        })
                                        .collect(),
                                )?;
                                self.update_focused_ime_state(ir, layout);
                                return Ok(InputOutcome {
                                    custom_render_object_handled: true,
                                });
                            }
                        }
                    }
                    walk_id = ir.nodes.get(&nid).and_then(|n| n.parent);
                }
            }
        }

        // An editable combobox owns platform focus while its runtime-active
        // option receives virtual focus. Accept that option before the text
        // controller can reinterpret Enter as an input submission.
        if matches!(
            &event,
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Enter,
                ..
            })
        ) {
            if let Some((controller, target)) = self
                .runtime_state
                .interaction
                .focused
                .and_then(|controller| {
                    let runtime_active =
                        self.runtime_state.interaction.active_descendant(controller);
                    let semantic_active = ir.nodes.get(&controller).and_then(|node| {
                        if let Op::Semantics(semantics) = &node.op {
                            semantics.active_descendant
                        } else {
                            None
                        }
                    });
                    runtime_active
                        .or(semantic_active)
                        .map(|target| (controller, target))
                })
                .filter(|(controller, target)| {
                    crate::hit_test::is_valid_editable_combobox_active_descendant(
                        ir,
                        *controller,
                        *target,
                    )
                })
            {
                let action = ir.nodes.get(&target).and_then(|node| match &node.op {
                    Op::Semantics(semantics) => semantics
                        .actions
                        .entries
                        .iter()
                        .find(|entry| {
                            entry.trigger == fission_ir::semantics::ActionTrigger::Default
                        })
                        .map(|entry| ActionEnvelope {
                            id: ActionId::from_u128(entry.action_id),
                            payload: entry.payload_data.clone().unwrap_or_default(),
                        }),
                    _ => None,
                });
                if let Some(action) = action {
                    let input = crate::input::scoped_action_input(ir, target, ActionInput::None);
                    self.dispatch_node_with_input(action, target, &input)?;
                }
                self.update_focused_ime_state(ir, layout);
                debug_assert_eq!(
                    self.runtime_state.interaction.focused,
                    Some(controller),
                    "editable combobox activation must retain controller focus"
                );
                return Ok(InputOutcome::default());
            }
        }

        let (range_slider_handled, range_slider_actions) = {
            let mut ctx = crate::input::range_slider::RangeSliderControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &self.runtime_state.viewport,
                interaction: &mut self.runtime_state.interaction,
                state: &mut self.runtime_state.range_slider,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::range_slider::RangeSliderController;
            let handled = controller.handle_event(&mut ctx, &event);
            (handled, ctx.dispatched_actions)
        };
        self.dispatch_input_actions(range_slider_actions)?;
        if range_slider_handled {
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome::default());
        }

        let (viewport_handled, viewport_actions) = {
            let current_time = self.clock().current_time();
            let mut ctx = crate::input::viewport::ViewportControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &mut self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                current_time,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::viewport::ViewportController;
            let handled = controller.handle_event(&mut ctx, &event);
            (handled, ctx.dispatched_actions)
        };
        self.dispatch_input_actions(viewport_actions)?;
        if viewport_handled {
            let captured_viewport = match &event {
                InputEvent::Pointer(pointer_event) => Self::pointer_event_id(pointer_event)
                    .and_then(|pointer_id| {
                        self.runtime_state.viewport.captured_viewport(pointer_id)
                    }),
                _ => None,
            };
            if let Some(viewport_id) = captured_viewport {
                self.cancel_viewport_custom_pointer_captures(ir, layout, viewport_id)?;
            }
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome::default());
        }

        let mut pointer_select_all_target = None;

        // Establish pointer focus before the standard controllers run. Text
        // editing, selection, and gesture controllers can then observe one
        // authoritative focus transition instead of each partially recreating
        // focus/blur behavior.
        if let InputEvent::Pointer(PointerEvent::Down {
            point,
            kind,
            button: PointerButton::Primary,
            ..
        }) = &event
        {
            let mut candidate = crate::hit_test::hit_test_with_min_target(
                ir,
                layout,
                &self.runtime_state.scroll,
                &self.runtime_state.viewport,
                *point,
                self.hit_targets.min_size(*kind),
            );
            let mut preserve_current = false;
            let mut next = None;
            let editable_combobox_option = candidate
                .and_then(|hit| crate::hit_test::editable_combobox_option_for_descendant(ir, hit));
            if let Some((controller, option)) = editable_combobox_option {
                self.runtime_state
                    .interaction
                    .set_active_descendant(controller, Some(option));
                self.set_focused_widget(ir, Some(controller), crate::TextEditSource::Pointer)?;
                preserve_current = true;
            } else {
                while let Some(node_id) = candidate {
                    let Some(node) = ir.nodes.get(&node_id) else {
                        break;
                    };
                    if let Op::Semantics(semantics) = &node.op {
                        if semantics.focusable {
                            if semantics.focus_policy == FocusPolicy::PreserveCurrentOnPointer {
                                preserve_current = true;
                            } else {
                                next = Some(node_id);
                            }
                            break;
                        }
                    }
                    if ir
                        .custom_render_objects
                        .get(&node_id)
                        .and_then(crate::ui::custom_render::downcast_render_object)
                        .is_some_and(|render_object| render_object.uses_text_edit_pipeline())
                    {
                        next = Some(node_id);
                        break;
                    }
                    candidate = node.parent;
                }
            }
            if !preserve_current {
                let changed = self.set_focused_widget(ir, next, crate::TextEditSource::Pointer)?;
                if changed
                    && next.is_some_and(|id| {
                        ir.custom_render_objects
                            .get(&id)
                            .and_then(
                                crate::ui::widgets::text_input::downcast_text_input_runtime_config,
                            )
                            .is_some_and(|config| config.select_all_on_focus)
                    })
                {
                    pointer_select_all_target = next;
                }
            }
        }

        let (handled, dispatched_actions) = {
            let mut ctx = ControllerContext {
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

            let mut selectable_text_controller = SelectableTextController;
            let handled = if selectable_text_controller.handle_event(&mut ctx, &event) {
                true
            } else {
                let mut gesture_controller = GestureController;
                if gesture_controller.handle_event(&mut ctx, &event) {
                    true
                } else {
                    let text_handled = if pointer_select_all_target.is_some() {
                        true
                    } else {
                        let mut text_controller = TextInputController;
                        text_controller.handle_event(&mut ctx, &event)
                    };
                    if text_handled {
                        true
                    } else {
                        let mut slider_controller = SliderController;
                        slider_controller.handle_event(&mut ctx, &event)
                    }
                }
            };
            (handled, ctx.dispatched_actions)
        };

        self.dispatch_input_actions(dispatched_actions)?;

        if handled {
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome::default());
        }

        match event {
            InputEvent::Pointer(PointerEvent::Scroll { point, delta, .. }) => {
                let trace_scroll =
                    std::env::var("FISSION_SCROLL_TRACE").ok().as_deref() == Some("1");
                if trace_scroll {
                    eprintln!(
                        "[scroll-trace] event point=({:.1},{:.1}) delta=({:.1},{:.1})",
                        point.x, point.y, delta.x, delta.y
                    );
                }
                let hit_node_id = scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, point)
                    .map(|hit| hit.geometry.node_id)
                    .or_else(|| {
                        hit_test_with_viewports(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            point,
                        )
                    });
                if let Some(hit_node_id) = hit_node_id {
                    if trace_scroll {
                        eprintln!("[scroll-trace] hit_node={}", hit_node_id.as_u128());
                    }
                    let mut current_id = Some(hit_node_id);
                    while let Some(node_id) = current_id {
                        if let Some(node) = ir.nodes.get(&node_id) {
                            if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &node.op {
                                if crate::ui::widgets::text_input::text_input_scroll_physics_for_node(
                                    ir, node_id,
                                ) == Some(crate::ui::widgets::text_input::TextScrollPhysics::NeverScrollable)
                                {
                                    current_id = node.parent;
                                    continue;
                                }
                                let current_offset = self.runtime_state.scroll.get_offset(node_id);
                                let delta_val = match direction {
                                    FlexDirection::Row => delta.x,
                                    FlexDirection::Column => delta.y,
                                };
                                let mut new_offset = current_offset + delta_val;

                                let mut max_offset = 0.0f32;
                                let mut viewport_w = 0.0f32;
                                let mut viewport_h = 0.0f32;
                                let mut content_w = 0.0f32;
                                let mut content_h = 0.0f32;
                                if let Some(geom) = layout.get_node_geometry(node_id) {
                                    viewport_w = geom.rect.width();
                                    viewport_h = geom.rect.height();
                                    content_w = geom.content_size.width;
                                    content_h = geom.content_size.height;
                                    max_offset = if matches!(direction, FlexDirection::Row) {
                                        (geom.content_size.width - geom.rect.width()).max(0.0)
                                    } else {
                                        (geom.content_size.height - geom.rect.height()).max(0.0)
                                    };
                                    new_offset = new_offset.clamp(0.0, max_offset);
                                }

                                if trace_scroll {
                                    eprintln!(
                                        "[scroll-trace] scroll_node={} axis={} offset={:.1}->{:.1} max={:.1} viewport=({:.1},{:.1}) content=({:.1},{:.1})",
                                        node_id.as_u128(),
                                        match direction {
                                            FlexDirection::Row => "x",
                                            FlexDirection::Column => "y",
                                        },
                                        current_offset,
                                        new_offset,
                                        max_offset,
                                        viewport_w,
                                        viewport_h,
                                        content_w,
                                        content_h
                                    );
                                }

                                {
                                    use fission_diagnostics::prelude as diag;
                                    diag::emit(
                                        diag::DiagCategory::Input,
                                        diag::DiagLevel::Debug,
                                        diag::DiagEventKind::ScrollUpdate {
                                            node: node_id.as_u128(),
                                            axis: match direction {
                                                FlexDirection::Row => "x".into(),
                                                FlexDirection::Column => "y".into(),
                                            },
                                            point_x: point.x,
                                            point_y: point.y,
                                            delta: delta_val,
                                            old_offset: current_offset,
                                            new_offset,
                                            max_offset,
                                            viewport_w,
                                            viewport_h,
                                            content_w,
                                            content_h,
                                        },
                                    );
                                }

                                self.runtime_state.scroll.set_offset(node_id, new_offset);
                                // If scroll actually changed, consume the event.
                                // If it didn't (clamped to same value, e.g. max_offset==0),
                                // propagate to parent scroll nodes.
                                if (new_offset - current_offset).abs() > 0.001 {
                                    break;
                                }
                                // Fall through to parent
                            }
                            current_id = node.parent;
                        } else {
                            break;
                        }
                    }
                } else if trace_scroll {
                    eprintln!("[scroll-trace] hit_test: no node");
                }
            }
            InputEvent::Keyboard(KeyEvent::Down {
                key_code,
                modifiers,
            }) => {
                match key_code {
                    KeyCode::Tab => {
                        let reverse = (modifiers & 1) != 0;
                        let old_focus = self.runtime_state.interaction.focused;
                        if let Some((controller, popup, dismiss)) = old_focus.and_then(|focused| {
                            crate::hit_test::controlled_popup_dismissal_for_descendant(ir, focused)
                        }) {
                            self.runtime_state
                                .interaction
                                .clear_active_descendant(controller);
                            let next = crate::hit_test::next_focus_outside_controlled_popup(
                                ir, controller, popup, reverse,
                            );
                            if let Some(frame) = self
                                .focus_barriers
                                .iter_mut()
                                .rev()
                                .find(|frame| frame.id == popup)
                            {
                                // Tab is an explicit traversal out of a transient
                                // popup. Preserve that destination when the next
                                // rebuild removes the popup's focus barrier instead
                                // of restoring the control that originally opened it.
                                frame.restore_target = next;
                            }
                            let input =
                                crate::input::scoped_action_input(ir, popup, ActionInput::None);
                            self.dispatch_node_with_input(
                                ActionEnvelope {
                                    id: ActionId::from_u128(dismiss.action_id),
                                    payload: dismiss.payload_data.unwrap_or_default(),
                                },
                                popup,
                                &input,
                            )?;
                            if next != old_focus {
                                self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                            }
                        } else {
                            let next = find_next_focus_node(
                                ir,
                                self.runtime_state.interaction.focused,
                                reverse,
                            );
                            if next != old_focus {
                                self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                            }
                        }
                    }
                    KeyCode::Escape => {
                        // An open context menu is the topmost surface, so Escape closes it first.
                        if self.runtime_state.context_menu.owner.is_some() {
                            self.runtime_state.context_menu.close();
                            return Ok(InputOutcome::default());
                        }
                        if let Some((node_id, action)) = crate::hit_test::topmost_semantics_action(
                            ir,
                            fission_ir::ActionTrigger::Dismiss,
                        ) {
                            if let Some(focused) = self.runtime_state.interaction.focused {
                                if let Some((controller, popup, _)) =
                                    crate::hit_test::controlled_popup_dismissal_for_descendant(
                                        ir, focused,
                                    )
                                {
                                    if node_id == popup {
                                        self.runtime_state
                                            .interaction
                                            .clear_active_descendant(controller);
                                        self.set_focused_widget(
                                            ir,
                                            Some(controller),
                                            crate::TextEditSource::Keyboard,
                                        )?;
                                    }
                                }
                            }
                            let envelope = ActionEnvelope {
                                id: ActionId::from_u128(action.action_id),
                                payload: action.payload_data.unwrap_or_default(),
                            };
                            let input =
                                crate::input::scoped_action_input(ir, node_id, ActionInput::None);
                            self.dispatch_node_with_input(envelope, node_id, &input)?;
                            return Ok(InputOutcome::default());
                        }
                    }
                    KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right => {
                        let reverse = matches!(key_code, KeyCode::Up | KeyCode::Left);
                        let old_focus = self.runtime_state.interaction.focused;
                        if matches!(key_code, KeyCode::Up | KeyCode::Down) {
                            if let Some((controller, action)) = old_focus.and_then(|focused| {
                                crate::hit_test::collapsed_popup_open_action(ir, focused)
                            }) {
                                let input = crate::input::scoped_action_input(
                                    ir,
                                    controller,
                                    ActionInput::None,
                                );
                                self.dispatch_node_with_input(
                                    ActionEnvelope {
                                        id: ActionId::from_u128(action.action_id),
                                        payload: action.payload_data.unwrap_or_default(),
                                    },
                                    controller,
                                    &input,
                                )?;
                                return Ok(InputOutcome::default());
                            }
                            if let Some(focused) = old_focus {
                                let runtime_active =
                                    self.runtime_state.interaction.active_descendant(focused);
                                if let Some((controller, target)) =
                                    crate::hit_test::editable_combobox_popup_navigation_target(
                                        ir,
                                        focused,
                                        runtime_active,
                                        reverse,
                                    )
                                {
                                    self.runtime_state
                                        .interaction
                                        .set_active_descendant(controller, target);
                                    if old_focus != Some(controller) {
                                        self.set_focused_widget(
                                            ir,
                                            Some(controller),
                                            crate::TextEditSource::Keyboard,
                                        )?;
                                    }
                                    self.update_focused_ime_state(ir, layout);
                                    return Ok(InputOutcome::default());
                                }
                            }
                        }
                        let semantic_navigation = if let Some(focused) = old_focus {
                            let dir = match key_code {
                                KeyCode::Up => FocusDirection::Up,
                                KeyCode::Down => FocusDirection::Down,
                                KeyCode::Left => FocusDirection::Left,
                                KeyCode::Right => FocusDirection::Right,
                                _ => unreachable!(),
                            };
                            let popup_entry = if matches!(key_code, KeyCode::Up | KeyCode::Down) {
                                crate::hit_test::controlled_popup_entry_target(ir, focused, reverse)
                            } else {
                                crate::hit_test::SemanticFocusNavigation::NotApplicable
                            };
                            match popup_entry {
                                crate::hit_test::SemanticFocusNavigation::NotApplicable => {
                                    crate::hit_test::composite_focus_target(
                                        ir,
                                        focused,
                                        Some(dir),
                                        None,
                                    )
                                }
                                result => result,
                            }
                        } else {
                            crate::hit_test::SemanticFocusNavigation::NotApplicable
                        };
                        let next = match semantic_navigation {
                            crate::hit_test::SemanticFocusNavigation::Handled(Some(target)) => {
                                Some(target)
                            }
                            crate::hit_test::SemanticFocusNavigation::Handled(None) => old_focus,
                            crate::hit_test::SemanticFocusNavigation::NotApplicable => {
                                if let Some(focused) = old_focus {
                                    let dir = match key_code {
                                        KeyCode::Up => FocusDirection::Up,
                                        KeyCode::Down => FocusDirection::Down,
                                        KeyCode::Left => FocusDirection::Left,
                                        KeyCode::Right => FocusDirection::Right,
                                        _ => unreachable!(),
                                    };
                                    find_neighbor_focus_node(ir, layout, focused, dir).or_else(
                                        || find_next_focus_node(ir, Some(focused), reverse),
                                    )
                                } else {
                                    find_next_focus_node(ir, None, reverse)
                                }
                            }
                        };
                        if next != old_focus {
                            self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                        }
                    }
                    KeyCode::Home | KeyCode::End => {
                        if let Some(focused) = self.runtime_state.interaction.focused {
                            let boundary = if key_code == KeyCode::Home {
                                crate::hit_test::CompositeMove::First
                            } else {
                                crate::hit_test::CompositeMove::Last
                            };
                            if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                                crate::hit_test::composite_focus_target(
                                    ir,
                                    focused,
                                    None,
                                    Some(boundary),
                                )
                            {
                                if next != focused {
                                    self.set_focused_widget(
                                        ir,
                                        Some(next),
                                        crate::TextEditSource::Keyboard,
                                    )?;
                                }
                            }
                        }
                    }
                    KeyCode::Char(character)
                        if modifiers
                            & (crate::event::MOD_ALT
                                | crate::event::MOD_CTRL
                                | crate::event::MOD_SUPER)
                            == 0 =>
                    {
                        if let Some(focused) = self.runtime_state.interaction.focused {
                            if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                                crate::hit_test::composite_typeahead_target(ir, focused, character)
                            {
                                if next != focused {
                                    self.set_focused_widget(
                                        ir,
                                        Some(next),
                                        crate::TextEditSource::Keyboard,
                                    )?;
                                }
                            }
                        }
                    }
                    KeyCode::Enter | KeyCode::Space => {
                        if let Some(focused_id) = self.runtime_state.interaction.focused {
                            // A text field takes Enter and Space as input: Space is typed and Enter
                            // submits through the field's own actions. Activating a surrounding
                            // control would act on it and move focus out of the field.
                            let edits_text = ir.nodes.get(&focused_id).is_some_and(|node| {
                                matches!(&node.op, Op::Semantics(semantics) if semantics.supports_text_editing())
                            });
                            let mut current_id = (!edits_text).then_some(focused_id);
                            while let Some(node_id) = current_id {
                                if let Some(node) = ir.nodes.get(&node_id) {
                                    if let Op::Semantics(semantics) = &node.op {
                                        let action_entry = semantics
                                            .actions
                                            .entries
                                            .iter()
                                            .find(|entry| {
                                                entry.trigger
                                                    == fission_ir::semantics::ActionTrigger::Default
                                            })
                                            // An action without a payload is
                                            // still an action. Requiring one
                                            // here made Enter and Space do
                                            // nothing on every control whose
                                            // handler takes no data, which is
                                            // most of them.
                                            .map(|entry| ActionEnvelope {
                                                id: ActionId::from_u128(entry.action_id),
                                                payload: entry
                                                    .payload_data
                                                    .clone()
                                                    .unwrap_or_default(),
                                            });
                                        let hyperlink = semantics.hyperlink.clone();
                                        if action_entry.is_some() || hyperlink.is_some() {
                                            let input = crate::input::scoped_action_input(
                                                ir,
                                                node_id,
                                                ActionInput::None,
                                            );
                                            let navigation_already_bound =
                                                action_entry.as_ref().is_some_and(|entry| {
                                                    entry.id
                                                        == crate::NavigationRequested::static_id()
                                                });
                                            if let Some(envelope) = action_entry {
                                                self.dispatch_node_with_input(
                                                    envelope, node_id, &input,
                                                )?;
                                            }
                                            if let Some(hyperlink) =
                                                hyperlink.filter(|_| !navigation_already_bound)
                                            {
                                                self.dispatch_node_with_input(
                                                    crate::NavigationRequested::new(
                                                        crate::NavigationCommand::Open(hyperlink),
                                                    )
                                                    .into(),
                                                    node_id,
                                                    &input,
                                                )?;
                                            }
                                            return Ok(InputOutcome::default());
                                        }
                                    }
                                    current_id = node.parent;
                                } else {
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: _,
                modifiers,
                text,
            }) => {
                let mut characters = text.chars();
                let character = characters.next().filter(|_| characters.next().is_none());
                if modifiers
                    & (crate::event::MOD_ALT | crate::event::MOD_CTRL | crate::event::MOD_SUPER)
                    == 0
                {
                    if let (Some(focused), Some(character)) =
                        (self.runtime_state.interaction.focused, character)
                    {
                        if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                            crate::hit_test::composite_typeahead_target(ir, focused, character)
                        {
                            if next != focused {
                                self.set_focused_widget(
                                    ir,
                                    Some(next),
                                    crate::TextEditSource::Keyboard,
                                )?;
                            }
                        }
                    }
                }
            }
            InputEvent::Pointer(PointerEvent::Down {
                point,
                kind,
                button: PointerButton::Primary,
                ..
            }) => {
                if let Some(hit_node_id) = crate::hit_test::hit_test_with_min_target(
                    ir,
                    layout,
                    &self.runtime_state.scroll,
                    &self.runtime_state.viewport,
                    point,
                    self.hit_targets.min_size(kind),
                ) {
                    diag::emit(
                        diag::DiagCategory::Input,
                        diag::DiagLevel::Debug,
                        diag::DiagEventKind::InputEvent {
                            kind: "pointer_down_hit".into(),
                            target: Some(hit_node_id.as_u128()),
                            position: Some((point.x, point.y)),
                        },
                    );
                    let mut focus_candidate = Some(hit_node_id);
                    while let Some(node_id) = focus_candidate {
                        if let Some(node) = ir.nodes.get(&node_id) {
                            if let Op::Semantics(s) = &node.op {
                                if s.focusable {
                                    if s.focus_policy == FocusPolicy::PreserveCurrentOnPointer {
                                        break;
                                    }
                                    self.set_focused_widget(
                                        ir,
                                        Some(node_id),
                                        crate::TextEditSource::Pointer,
                                    )?;
                                    break;
                                }
                            }
                            focus_candidate = node.parent;
                        } else {
                            break;
                        }
                    }
                    if focus_candidate.is_none() {
                        self.set_focused_widget(ir, None, crate::TextEditSource::Pointer)?;
                    }

                    let mut current_pressed_id = Some(hit_node_id);
                    while let Some(node_id) = current_pressed_id {
                        self.runtime_state.interaction.set_pressed(node_id, true);
                        if let Some(node) = ir.nodes.get(&node_id) {
                            current_pressed_id = node.parent;
                        } else {
                            break;
                        }
                    }
                    self.runtime_state.interaction.last_down_point = Some(point);

                    if let Some(focused_id) = self.runtime_state.interaction.focused {
                        if let Some(node) = ir.nodes.get(&focused_id) {
                            if let Op::Semantics(s) = &node.op {
                                if s.supports_text_editing() {
                                    if let Some(ime_handler) = &self.ime_handler {
                                        ime_handler.set_ime_cursor_area(LayoutRect::new(
                                            point.x, point.y, 2.0, 16.0,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                } else {
                    self.set_focused_widget(ir, None, crate::TextEditSource::Pointer)?;
                }
            }
            InputEvent::Pointer(PointerEvent::Up {
                point,
                kind,
                button: PointerButton::Primary,
                ..
            }) => {
                self.runtime_state.interaction.pressed.clear();
                let had_primary_down = self
                    .runtime_state
                    .interaction
                    .last_down_point
                    .take()
                    .is_some();
                if had_primary_down {
                    if let Some(hit_node_id) = crate::hit_test::hit_test_with_min_target(
                        ir,
                        layout,
                        &self.runtime_state.scroll,
                        &self.runtime_state.viewport,
                        point,
                        self.hit_targets.min_size(kind),
                    ) {
                        let mut current_id = Some(hit_node_id);
                        while let Some(node_id) = current_id {
                            if let Some(node) = ir.nodes.get(&node_id) {
                                if let Op::Semantics(semantics) = &node.op {
                                    if semantics.supports_text_editing() {
                                        // No action
                                    } else if let Some(action_entry) =
                                        semantics.actions.entries.iter().find(|entry| {
                                            entry.trigger
                                                == fission_ir::semantics::ActionTrigger::Default
                                        })
                                    {
                                        if let Some(payload) = &action_entry.payload_data {
                                            let envelope = ActionEnvelope {
                                                id: ActionId::from_u128(action_entry.action_id),
                                                payload: payload.clone(),
                                            };
                                            diag::emit(
                                                diag::DiagCategory::Input,
                                                diag::DiagLevel::Debug,
                                                diag::DiagEventKind::InputEvent {
                                                    kind: "pointer_up_dispatch".into(),
                                                    target: Some(node_id.as_u128()),
                                                    position: Some((point.x, point.y)),
                                                },
                                            );
                                            let input = crate::input::scoped_action_input(
                                                ir,
                                                node_id,
                                                ActionInput::None,
                                            );
                                            self.dispatch_node_with_input(
                                                envelope, node_id, &input,
                                            )?;
                                            return Ok(InputOutcome::default());
                                        }
                                    }
                                }
                                current_id = node.parent;
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        self.update_focused_ime_state(ir, layout);
        Ok(InputOutcome::default())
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

    fn interactive_viewport_ancestor(ir: &CoreIR, node_id: WidgetId) -> Option<WidgetId> {
        let mut current = Some(node_id);
        while let Some(id) = current {
            let node = ir.nodes.get(&id)?;
            if matches!(node.op, Op::Layout(LayoutOp::InteractiveViewport { .. })) {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }

    fn handle_viewport_input(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        event: &InputEvent,
    ) -> Result<bool> {
        let current_time = self.clock().current_time();
        let (handled, actions) = {
            let mut context = crate::input::viewport::ViewportControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &mut self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                current_time,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::viewport::ViewportController;
            let handled = controller.handle_event(&mut context, event);
            (handled, context.dispatched_actions)
        };
        self.dispatch_input_actions(actions)?;
        Ok(handled)
    }

    fn dispatch_custom_event_result(
        &mut self,
        ir: &CoreIR,
        result: crate::ui::custom_render::CustomEventResult,
    ) -> Result<()> {
        for (target, envelope) in result.actions {
            self.dispatch_node(envelope, target)?;
        }
        self.dispatch_input_actions(
            result
                .input_actions
                .into_iter()
                .map(|(target, envelope, input)| {
                    let input = crate::input::scoped_action_input(ir, target, input);
                    (target, envelope, input)
                })
                .collect(),
        )
    }

    fn dispatch_custom_pointer_cancel(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        pointer_id: PointerId,
        capture: &CustomPointerCapture,
    ) -> Result<()> {
        let Some(any_object) = ir.custom_render_objects.get(&capture.node_id) else {
            return Ok(());
        };
        let Some(render_object) = crate::ui::custom_render::downcast_render_object(any_object)
        else {
            return Ok(());
        };
        let node_layout_rect = layout
            .get_node_rect(capture.node_id)
            .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
        let node_rect = Self::visual_node_rect(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            capture.node_id,
        )
        .unwrap_or(node_layout_rect);
        let node_space_point = crate::hit_test::point_to_node_space(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            capture.node_id,
            capture.last_point,
        );
        let local_point = LayoutPoint::new(
            node_space_point.x - node_layout_rect.origin.x,
            node_space_point.y - node_layout_rect.origin.y,
        );
        let pointer = crate::ui::custom_render::CustomPointerEvent {
            event: PointerEvent::Cancel {
                pointer_id,
                kind: capture.kind,
                point: capture.last_point,
                modifiers: capture.modifiers,
            },
            local_point,
            hit_result: render_object.hit_test(local_point, node_layout_rect),
            captured: true,
        };
        let result = render_object.handle_pointer_event(capture.node_id, &pointer, node_rect);
        self.dispatch_custom_event_result(ir, result.result)
    }

    fn cancel_viewport_custom_pointer_captures(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        viewport_id: WidgetId,
    ) -> Result<()> {
        let captures: Vec<_> = self
            .custom_pointer_captures
            .iter()
            .filter_map(|(pointer_id, capture)| {
                (capture.forward_touch_to_viewport
                    && capture.viewport_node_id == Some(viewport_id)
                    && !capture.viewport_claimed)
                    .then_some((*pointer_id, capture.clone()))
            })
            .collect();
        for (pointer_id, capture) in captures {
            if let Some(active) = self.custom_pointer_captures.get_mut(&pointer_id) {
                active.viewport_claimed = true;
            }
            self.dispatch_custom_pointer_cancel(ir, layout, pointer_id, &capture)?;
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

    fn visual_node_rect(
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        scroll: &crate::env::ScrollStateMap,
        viewport: &crate::input::viewport::ViewportStateMap,
        node_id: WidgetId,
    ) -> Option<LayoutRect> {
        Self::map_layout_rect_through_ancestors(
            ir,
            layout,
            scroll,
            viewport,
            node_id,
            layout.get_node_rect(node_id)?,
        )
    }

    fn map_layout_rect_through_ancestors(
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        scroll: &crate::env::ScrollStateMap,
        viewport: &crate::input::viewport::ViewportStateMap,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let mut corners = [
            rect.origin,
            LayoutPoint::new(rect.right(), rect.y()),
            LayoutPoint::new(rect.right(), rect.bottom()),
            LayoutPoint::new(rect.x(), rect.bottom()),
        ];
        let mut walk = ir.nodes.get(&node_id).and_then(|node| node.parent);
        while let Some(parent_id) = walk {
            let Some(parent) = ir.nodes.get(&parent_id) else {
                break;
            };
            walk = parent.parent;
            let Some(geometry) = layout.get_node_geometry(parent_id) else {
                continue;
            };
            match &parent.op {
                Op::Layout(LayoutOp::Scroll { direction, .. }) => {
                    let offset = scroll.get_offset(parent_id);
                    for point in &mut corners {
                        match direction {
                            FlexDirection::Row => point.x -= offset,
                            FlexDirection::Column => point.y -= offset,
                        }
                    }
                }
                Op::Layout(LayoutOp::Transform { transform }) => {
                    let matrix = Mat4::from_cols_array(transform);
                    for point in &mut corners {
                        let local = Vec4::new(
                            point.x - geometry.rect.origin.x,
                            point.y - geometry.rect.origin.y,
                            0.0,
                            1.0,
                        );
                        let transformed = matrix * local;
                        *point = LayoutPoint::new(
                            transformed.x + geometry.rect.origin.x,
                            transformed.y + geometry.rect.origin.y,
                        );
                    }
                }
                Op::Layout(LayoutOp::InteractiveViewport { .. }) => {
                    if let Some(transform) = viewport.transform(parent_id) {
                        for point in &mut corners {
                            let local = [
                                point.x - geometry.rect.origin.x,
                                point.y - geometry.rect.origin.y,
                            ];
                            let screen = transform.world_to_screen(local);
                            *point = LayoutPoint::new(
                                screen[0] + geometry.rect.origin.x,
                                screen[1] + geometry.rect.origin.y,
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        let left = corners
            .iter()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        let top = corners
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        let right = corners
            .iter()
            .map(|point| point.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let bottom = corners
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        Some(LayoutRect::new(left, top, right - left, bottom - top))
    }

    /// Maps a custom render object's owner-local geometry to runtime window
    /// layout coordinates. The local rectangle origin is relative to the
    /// owner's top-left before ancestor scroll, transform, or viewport mapping.
    #[doc(hidden)]
    pub fn map_custom_render_local_rect(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        local_rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let owner_rect = layout.get_node_rect(node_id)?;
        let rect = LayoutRect::new(
            owner_rect.x() + local_rect.x(),
            owner_rect.y() + local_rect.y(),
            local_rect.width(),
            local_rect.height(),
        );
        Self::map_layout_rect_through_ancestors(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            node_id,
            rect,
        )
    }

    /// Clips window-layout geometry to the window and every clipping ancestor
    /// of a custom render object. IME caret geometry uses the mapping helper
    /// directly so a caret at a clipped edge remains available to the platform.
    #[doc(hidden)]
    pub fn clip_custom_render_geometry_rect(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        intersect_layout_rect(
            rect,
            self.custom_render_geometry_clip_bounds(ir, layout, node_id)?,
        )
    }

    /// Clips custom text character geometry and collapses a fully clipped
    /// character to the nearest point on its effective clip boundary.
    #[doc(hidden)]
    pub fn clip_custom_render_geometry_rect_or_caret(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let clip = self.custom_render_geometry_clip_bounds(ir, layout, node_id)?;
        if let Some(visible) = intersect_layout_rect(rect, clip) {
            return Some(visible);
        }
        let x = rect.x().clamp(clip.x(), clip.right());
        let y = rect.y().clamp(clip.y(), clip.bottom());
        Some(LayoutRect::new(x, y, 0.0, 0.0))
    }

    fn custom_render_geometry_clip_bounds(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
    ) -> Option<LayoutRect> {
        let window = LayoutRect::new(0.0, 0.0, layout.viewport_size.width, layout.viewport_size.height);
        let mut clip_bounds = window;
        let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        while let Some(parent_id) = current {
            let parent = ir.nodes.get(&parent_id)?;
            let clips = match &parent.op {
                Op::Layout(LayoutOp::Scroll { .. } | LayoutOp::Clip { .. }) => true,
                Op::Layout(LayoutOp::InteractiveViewport { clip, .. }) => {
                    !matches!(clip, fission_ir::ViewportClip::None)
                }
                _ => false,
            };
            if clips {
                let clip_rect = Self::visual_node_rect(
                    ir,
                    layout,
                    &self.runtime_state.scroll,
                    &self.runtime_state.viewport,
                    parent_id,
                )?;
                clip_bounds = intersect_layout_rect(clip_bounds, clip_rect)?;
            }
            current = parent.parent;
        }
        Some(clip_bounds)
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

    /// Extract the pointer position from an input event, if applicable.
    ///
    /// Used by the custom-render-object event dispatch to perform a hit-test
    /// before delegating to render objects.  Returns `None` for keyboard and
    /// other non-positional events.
    fn event_point(event: &InputEvent) -> Option<LayoutPoint> {
        match event {
            InputEvent::Pointer(PointerEvent::Down { point, .. })
            | InputEvent::Pointer(PointerEvent::Up { point, .. })
            | InputEvent::Pointer(PointerEvent::Move { point, .. })
            | InputEvent::Pointer(PointerEvent::Cancel { point, .. })
            | InputEvent::Pointer(PointerEvent::Scroll { point, .. })
            | InputEvent::Pointer(PointerEvent::Magnify { point, .. }) => Some(*point),
            _ => None,
        }
    }

    fn pointer_event_id(event: &PointerEvent) -> Option<PointerId> {
        match event {
            PointerEvent::Down { pointer_id, .. }
            | PointerEvent::Move { pointer_id, .. }
            | PointerEvent::Up { pointer_id, .. }
            | PointerEvent::Cancel { pointer_id, .. } => Some(*pointer_id),
            PointerEvent::Scroll { .. } | PointerEvent::Magnify { .. } => None,
        }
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

    fn custom_render_focus_target(
        ir: &CoreIR,
        hit_node_id: WidgetId,
        render_object_id: WidgetId,
    ) -> WidgetId {
        let mut current = Some(hit_node_id);
        while let Some(node_id) = current {
            if node_id == render_object_id {
                break;
            }
            if matches!(
                ir.nodes.get(&node_id).map(|node| &node.op),
                Some(Op::Semantics(semantics)) if semantics.focusable && !semantics.disabled
            ) {
                return node_id;
            }
            current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        }
        render_object_id
    }

    pub fn reconcile_resources(
        &mut self,
        declarations: Vec<RuntimeResourceDeclaration>,
    ) -> Result<()> {
        let now = self.clock().current_time();
        let mut existing = std::mem::take(&mut self.active_resources);
        let mut next = HashMap::new();

        for declaration in declarations {
            let key = declaration.key.clone();
            match existing.remove(&key) {
                Some(current)
                    if current.policy == declaration.policy
                        && current.deps == declaration.deps
                        && current.matches_kind(&declaration.kind) =>
                {
                    next.insert(key, current);
                }
                Some(current) if declaration.policy == ResourcePolicy::PreserveOnChange => {
                    next.insert(key, current);
                }
                Some(current) => {
                    self.stop_resource(&key, &current);
                    let replacement = self.start_resource(declaration, now);
                    next.insert(key, replacement);
                }
                None => {
                    let resource = self.start_resource(declaration, now);
                    next.insert(key, resource);
                }
            }
        }

        for (key, resource) in existing {
            self.stop_resource(&key, &resource);
        }

        self.active_resources = next;
        Ok(())
    }

    pub fn resource_generation(&self, key: &str) -> Option<u64> {
        self.active_resources
            .get(key)
            .map(|resource| resource.generation)
    }

    /// Monotonic runtime-clock deadline for the earliest active timer action.
    ///
    /// Shells use this to wake when a timer is due, even when the app has no
    /// animations or other work that would otherwise request another frame.
    pub fn next_timer_deadline(&self) -> Option<CurrentTime> {
        self.active_resources
            .values()
            .filter_map(|resource| match &resource.kind {
                ActiveResourceKind::Timer {
                    on_tick: Some(_),
                    next_fire_at,
                    ..
                } => Some(*next_fire_at),
                _ => None,
            })
            .min()
    }

    pub fn is_resource_current(&self, resource: &ResourceExecutionContext) -> bool {
        self.resource_generation(&resource.key) == Some(resource.generation)
    }

    fn start_resource(
        &mut self,
        declaration: RuntimeResourceDeclaration,
        now: CurrentTime,
    ) -> ActiveResource {
        let generation = self.next_resource_generation;
        self.next_resource_generation += 1;

        let context = ResourceExecutionContext {
            key: declaration.key.clone(),
            generation,
        };

        let kind = match declaration.kind {
            RuntimeResourceKind::Job(mut job) => {
                job.effect.resource = Some(context);
                self.enqueue_effect(job.effect);
                ActiveResourceKind::Job
            }
            RuntimeResourceKind::Service(mut service) => {
                service.effect.resource = Some(context);
                let (service_name, slot_key) = match &service.effect.effect {
                    crate::Effect::StartService(payload) => {
                        (payload.service_name.clone(), payload.slot_key.clone())
                    }
                    _ => unreachable!("service resource must lower to StartService"),
                };
                self.enqueue_effect(service.effect);
                ActiveResourceKind::Service {
                    service_name,
                    slot_key,
                }
            }
            RuntimeResourceKind::Timer(timer) => self.start_timer_resource(timer, now),
        };

        ActiveResource {
            generation,
            deps: declaration.deps,
            policy: declaration.policy,
            kind,
        }
    }

    fn start_timer_resource(&self, timer: TimerResource, now: CurrentTime) -> ActiveResourceKind {
        let interval_ms = timer.interval_ms.max(1);
        ActiveResourceKind::Timer {
            interval_ms,
            payload: timer.payload,
            on_tick: timer.on_tick,
            next_fire_at: if timer.immediate {
                now
            } else {
                now.saturating_add(interval_ms)
            },
            missed_tick_policy: timer.missed_tick_policy,
        }
    }

    fn stop_resource(&mut self, key: &str, resource: &ActiveResource) {
        if let ActiveResourceKind::Service {
            service_name,
            slot_key,
        } = &resource.kind
        {
            self.enqueue_effect(EffectEnvelope {
                req_id: 0,
                effect: crate::Effect::StopService(ServiceStopPayload {
                    service_name: service_name.clone(),
                    slot_key: slot_key.clone(),
                }),
                on_ok: None,
                on_err: None,
                service_bindings: None,
                resource: Some(ResourceExecutionContext {
                    key: key.to_string(),
                    generation: resource.generation,
                }),
            });
        }
    }
}

impl ActiveResource {
    fn matches_kind(&self, kind: &RuntimeResourceKind) -> bool {
        match (&self.kind, kind) {
            (ActiveResourceKind::Job, RuntimeResourceKind::Job(_)) => true,
            (
                ActiveResourceKind::Timer {
                    missed_tick_policy: active_policy,
                    ..
                },
                RuntimeResourceKind::Timer(timer),
            ) => active_policy == &timer.missed_tick_policy,
            (ActiveResourceKind::Service { .. }, RuntimeResourceKind::Service(_)) => true,
            _ => false,
        }
    }
}
