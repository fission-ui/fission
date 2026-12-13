//! Window commands cross back to the owned event loop before touching native UI.

use crate::Pipeline;
use fission_core::{
    hit_test::hit_test_with_min_target, LayoutSnapshot, PointerKind, Runtime, WindowCommand,
    WindowControlError, WINDOW_CONTROL,
};
use fission_ir::{CoreIR, Op, WidgetId};
use fission_render::LayoutPoint;
use fission_shell::async_host::AsyncRegistry;
use fission_test_driver::TestEvent;
use futures_channel::oneshot;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::{
    event::{Event, WindowEvent},
    event_loop::ActiveEventLoop,
    event_loop::EventLoopProxy,
    window::{ResizeDirection, Window, WindowId},
};

mod close;
use close::CloseRequests;
pub(crate) use close::{CloseEffect, CloseGroup};

struct PendingCommand {
    command: WindowCommand,
    completion: oneshot::Sender<Result<(), WindowControlError>>,
}

pub(crate) struct WindowControls {
    pending: Arc<Mutex<Vec<PendingCommand>>>,
    create_requests: Arc<Mutex<Vec<CreateWindowRequest>>>,
    pub(crate) close_requests: CloseRequests,
}

#[derive(Default)]
pub(crate) struct CommandOutcome {
    pub changed: bool,
    pub close: CloseEffect,
    pub create_windows: Vec<CreateWindowRequest>,
}

/// A create request stays pending until the event loop creates the new context.
pub(crate) struct CreateWindowRequest {
    completion: oneshot::Sender<Result<(), WindowControlError>>,
}

pub(crate) type CreateWindowQueue = Arc<Mutex<Vec<CreateWindowRequest>>>;

impl CreateWindowRequest {
    pub(crate) fn complete(self, result: Result<(), WindowControlError>) {
        let _ = self.completion.send(result);
    }
}

impl WindowControls {
    pub(crate) fn new(
        registry: &mut AsyncRegistry,
        proxy: EventLoopProxy<TestEvent>,
        create_requests: Arc<Mutex<Vec<CreateWindowRequest>>>,
        close_requests: CloseRequests,
    ) -> Self {
        let pending = Arc::new(Mutex::new(Vec::new()));
        let weak = Arc::downgrade(&pending);
        registry.register_operation_capability(WINDOW_CONTROL, move |command, _| {
            let pending = weak.upgrade();
            let proxy = proxy.clone();
            async move {
                let (completion, response) = oneshot::channel();
                let queue = pending.ok_or(WindowControlError::Unavailable)?;
                queue
                    .lock()
                    .map_err(|_| WindowControlError::Unavailable)?
                    .push(PendingCommand {
                        command,
                        completion,
                    });
                // A waiting operation must not keep the host queue alive after shutdown.
                drop(queue);
                proxy
                    .send_event(TestEvent::Wake)
                    .map_err(|_| WindowControlError::Unavailable)?;
                response
                    .await
                    .unwrap_or(Err(WindowControlError::Unavailable))
            }
        });
        Self {
            pending,
            create_requests,
            close_requests,
        }
    }

    /// Called only by the native event loop. No background worker invokes winit UI.
    pub(crate) fn apply_pending(&self, window: &Window) -> CommandOutcome {
        let commands = self
            .pending
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        let mut outcome = apply_pending_commands(commands, Some(window), &self.close_requests);
        if !outcome.create_windows.is_empty() {
            if let Ok(mut requests) = self.create_requests.lock() {
                requests.append(&mut outcome.create_windows);
            }
        }
        outcome
    }
}

fn apply_pending_commands(
    commands: Vec<PendingCommand>,
    window: Option<&Window>,
    requests: &CloseRequests,
) -> CommandOutcome {
    let mut resolved = false;
    let mut outcome = CommandOutcome::default();
    for pending in commands {
        if matches!(
            outcome.close,
            CloseEffect::Normal | CloseEffect::Confirmed | CloseEffect::ExitApplication
        ) {
            let _ = pending
                .completion
                .send(Err(WindowControlError::Unavailable));
            continue;
        }
        match pending.command {
            WindowCommand::Create => {
                outcome.create_windows.push(CreateWindowRequest {
                    completion: pending.completion,
                });
                outcome.changed = true;
            }
            WindowCommand::Minimize | WindowCommand::Maximize | WindowCommand::Restore => {
                let Some(window) = window else {
                    let _ = pending
                        .completion
                        .send(Err(WindowControlError::Unsupported));
                    continue;
                };
                match pending.command {
                    WindowCommand::Minimize => window.set_minimized(true),
                    WindowCommand::Maximize => window.set_maximized(true),
                    WindowCommand::Restore => window.set_maximized(false),
                    WindowCommand::Create
                    | WindowCommand::Close
                    | WindowCommand::ResolveCloseRequest { .. } => {}
                }
                outcome.changed = true;
                let _ = pending.completion.send(Ok(()));
            }
            WindowCommand::Close | WindowCommand::ResolveCloseRequest { .. } => {
                let decision = match pending.command {
                    _ if resolved => Err(WindowControlError::UnknownCloseRequest),
                    WindowCommand::ResolveCloseRequest {
                        request_id,
                        decision,
                    } => requests.resolve(request_id, decision),
                    WindowCommand::Close => requests.explicit_close(),
                    _ => unreachable!(),
                };
                let result = decision.map(|effect| {
                    outcome.close = effect;
                    outcome.changed = true;
                    resolved = true;
                });
                let _ = pending.completion.send(result);
            }
        }
    }
    outcome
}

/// A complete per-window event handler and its native surface.
pub(crate) struct WinitWindowContext {
    pub(crate) window: Arc<Window>,
    pub(crate) handler: Box<dyn FnMut(Event<TestEvent>, &ActiveEventLoop)>,
    pub(crate) close_requested: Arc<std::sync::atomic::AtomicBool>,
}

/// Routes window events to the independent state captured by each context handler.
pub(crate) struct WindowContextMap<C> {
    contexts: HashMap<WindowId, C>,
    order: Vec<WindowId>,
    active: Option<WindowId>,
}

impl<C> Default for WindowContextMap<C> {
    fn default() -> Self {
        Self {
            contexts: HashMap::new(),
            order: Vec::new(),
            active: None,
        }
    }
}

impl<C> WindowContextMap<C> {
    pub(crate) fn insert(&mut self, window_id: WindowId, context: C) -> Option<C> {
        if !self.contexts.contains_key(&window_id) {
            self.order.push(window_id);
            self.active = Some(window_id);
        }
        self.contexts.insert(window_id, context)
    }

    pub(crate) fn active_id(&self) -> Option<WindowId> {
        self.active
    }

    pub(crate) fn len(&self) -> usize {
        self.contexts.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.contexts.is_empty()
    }

    pub(crate) fn with_window_mut<R>(
        &mut self,
        window_id: WindowId,
        use_context: impl FnOnce(&mut C) -> R,
    ) -> Option<R> {
        let context = self.contexts.get_mut(&window_id)?;
        self.active = Some(window_id);
        self.order.retain(|candidate| *candidate != window_id);
        self.order.push(window_id);
        Some(use_context(context))
    }

    pub(crate) fn with_active_mut<R>(
        &mut self,
        use_context: impl FnOnce(&mut C) -> R,
    ) -> Option<R> {
        let window_id = self.active?;
        self.with_window_mut(window_id, use_context)
    }

    pub(crate) fn for_each_mut(&mut self, mut use_context: impl FnMut(WindowId, &mut C)) {
        for window_id in &self.order {
            if let Some(context) = self.contexts.get_mut(window_id) {
                use_context(*window_id, context);
            }
        }
    }

    pub(crate) fn for_each_inactive_mut(&mut self, mut use_context: impl FnMut(WindowId, &mut C)) {
        let active = self.active;
        for window_id in &self.order {
            if Some(*window_id) != active {
                if let Some(context) = self.contexts.get_mut(window_id) {
                    use_context(*window_id, context);
                }
            }
        }
    }

    /// Tears down the removed context while it still owns its window. Reports
    /// whether there are no remaining windows.
    fn close_with(&mut self, window_id: WindowId, teardown: impl FnOnce(&mut C)) -> Option<bool> {
        let mut context = self.contexts.remove(&window_id)?;
        self.order.retain(|candidate| *candidate != window_id);
        if self.active == Some(window_id) {
            self.active = self.order.last().copied();
        }
        teardown(&mut context);
        Some(self.contexts.is_empty())
    }
}

impl WindowContextMap<WinitWindowContext> {
    pub(crate) fn close_window(
        &mut self,
        window_id: WindowId,
        event_loop: &ActiveEventLoop,
    ) -> Option<bool> {
        self.close_with(window_id, |context| {
            // This handler will not see the event loop's final exit after
            // removal. Run its teardown now, before the native window drops.
            (context.handler)(Event::LoopExiting, event_loop);
        })
    }

    pub(crate) fn is_close_requested(&self, window_id: WindowId) -> bool {
        self.contexts.get(&window_id).is_some_and(|context| {
            context
                .close_requested
                .load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    pub(crate) fn dispatch_window_event(
        &mut self,
        event: Event<TestEvent>,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        let Event::WindowEvent {
            window_id,
            event: window_event,
        } = &event
        else {
            return false;
        };
        let window_id = *window_id;
        let activates = matches!(window_event, WindowEvent::Focused(true));
        let Some(context) = self.contexts.get_mut(&window_id) else {
            return false;
        };
        if context.window.id() != window_id {
            return false;
        }
        if activates {
            self.active = Some(window_id);
            self.order.retain(|candidate| *candidate != window_id);
            self.order.push(window_id);
        }
        (context.handler)(event, event_loop);
        true
    }

    pub(crate) fn dispatch_active_event(
        &mut self,
        event: Event<TestEvent>,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        self.with_active_mut(|context| (context.handler)(event, event_loop))
            .is_some()
    }
}

/// Finds a drag surface using the same retained hit-test path as ordinary input.
/// Paint/layout children may hit first; interactive semantics stop the ancestor walk.
fn is_drag_target(ir: &CoreIR, mut target: WidgetId) -> bool {
    loop {
        let Some(node) = ir.nodes.get(&target) else {
            return false;
        };
        if let Op::Semantics(semantics) = &node.op {
            if semantics.window_drag_region {
                return !semantics.disabled;
            }
            if semantics.focusable
                || !semantics.actions.entries.is_empty()
                || !semantics.key_actions.is_empty()
                || semantics.hyperlink.is_some()
                || semantics.text_editable
                || semantics.selectable_text
                || semantics.draggable
                || semantics.scrollable_x
                || semantics.scrollable_y
                || semantics.context_menu
            {
                return false;
            }
        }
        let Some(parent) = node.parent else {
            return false;
        };
        target = parent;
    }
}

fn is_drag_surface_at(
    runtime: &Runtime,
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    point: LayoutPoint,
) -> bool {
    // Native dragging must not consume the expanded target of a child control
    // that ordinary mouse input would activate.
    hit_test_with_min_target(
        ir,
        layout,
        &runtime.runtime_state.scroll,
        &runtime.runtime_state.viewport,
        point,
        runtime.hit_target_policy().min_size(PointerKind::Mouse),
    )
    .is_some_and(|target| is_drag_target(ir, target))
}

fn resize_direction(point: LayoutPoint, width: f32, height: f32) -> Option<ResizeDirection> {
    // Reserve a narrow native resize border; title-bar controls belong inside it.
    let edge = 5.0;
    if point.x < 0.0 || point.y < 0.0 || point.x >= width || point.y >= height {
        return None;
    }
    let horizontal = if point.x < edge {
        -1
    } else if point.x >= width - edge {
        1
    } else {
        0
    };
    let vertical = if point.y < edge {
        -1
    } else if point.y >= height - edge {
        1
    } else {
        0
    };
    match (horizontal, vertical) {
        (-1, -1) => Some(ResizeDirection::NorthWest),
        (0, -1) => Some(ResizeDirection::North),
        (1, -1) => Some(ResizeDirection::NorthEast),
        (-1, 0) => Some(ResizeDirection::West),
        (1, 0) => Some(ResizeDirection::East),
        (-1, 1) => Some(ResizeDirection::SouthWest),
        (0, 1) => Some(ResizeDirection::South),
        (1, 1) => Some(ResizeDirection::SouthEast),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct WindowDragState {
    last_press: Option<(Instant, LayoutPoint)>,
}

impl WindowDragState {
    fn double_press(&mut self, now: Instant, point: LayoutPoint) -> bool {
        let previous = self.last_press.replace((now, point));
        let double = previous.is_some_and(|(at, position)| {
            now.saturating_duration_since(at) <= Duration::from_millis(400)
                && (point.x - position.x).powi(2) + (point.y - position.y).powi(2) <= 16.0
        });
        if double {
            self.last_press = None;
        }
        double
    }

    pub(crate) fn handle_press(
        &mut self,
        window: &Window,
        runtime: &Runtime,
        pipeline: &Pipeline,
        point: LayoutPoint,
    ) -> bool {
        if window.is_decorated() {
            self.last_press = None;
            return false;
        }
        if window.is_resizable() && !window.is_maximized() {
            let size = window.inner_size().to_logical::<f32>(window.scale_factor());
            if let Some(direction) = resize_direction(point, size.width, size.height) {
                self.last_press = None;
                if window.drag_resize_window(direction).is_ok() {
                    return true;
                }
            }
        }
        let target = pipeline
            .prev_ir
            .as_ref()
            .zip(pipeline.last_snapshot.as_ref())
            .is_some_and(|(ir, layout)| is_drag_surface_at(runtime, ir, layout, point));
        if !target {
            self.last_press = None;
            return false;
        }
        if self.double_press(Instant::now(), point) {
            window.set_maximized(!window.is_maximized());
            true
        } else {
            match window.drag_window() {
                Ok(()) => true,
                Err(error) => {
                    self.last_press = None;
                    log::debug!("native window drag unavailable: {error}");
                    false
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
