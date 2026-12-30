//! Canvas accessibility is part of the production Web shell, independent of LiveTest.
//! DOM callbacks enqueue intent; only the event loop touches retained app state.
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

use fission_core::event::{KeyEvent, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
use fission_core::{ActionInput, InputEvent, Runtime, TextEditSource};
use fission_ir::{ActionTrigger, CoreIR, Op, Role, WidgetId};
use fission_layout::LayoutSnapshot;
use fission_test_driver::TestEvent;
use wasm_bindgen::JsCast;
use web_sys::{
    Element, Event, FocusEvent, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent,
};
use winit::{
    event::{Ime, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoopProxy},
    platform::web::{BrowserDefaults, WindowExtWebSys},
    window::Window,
};

use crate::{
    navigation::{ResolvedWebRouteStrategy, WebNavigationConfig},
    semantic_records::{
        collect_semantic_records_with_runtime, parse_widget_selector, refresh_web_semantic_records,
        SemanticRecord,
    },
    web_ime::{Listener, WebIme},
    web_links::WebLinkOverlay,
};

#[path = "web_accessibility/projection.rs"]
mod projection;
use projection::Projection;

enum Intent {
    Focus,
    Blur,
    Activate,
    Change(f32),
    Key(KeyEvent),
}

// In an embedded app, Tab at either end of the app's traversal order must
// be allowed to move into the host page. A modal keeps traversal in Fission.
#[derive(Clone, Copy, Default)]
struct TabEdges {
    first: Option<WidgetId>,
    last: Option<WidgetId>,
}

pub struct AccessibilityBridge {
    proxy: EventLoopProxy<TestEvent>,
    projection: Option<Projection>,
    tab_edges: Option<Rc<Cell<TabEdges>>>,
    records: Option<Vec<SemanticRecord>>,
    listeners: Vec<Listener>,
    events: Rc<RefCell<VecDeque<(WidgetId, Intent)>>>,
    // Rich text and grid action targets may differ from their DOM node ids.
    activations: Rc<RefCell<VecDeque<WidgetId>>>,
    ime: WebIme,
}

pub fn window_must_start_hidden() -> bool {
    false
}

impl AccessibilityBridge {
    pub fn new(proxy: EventLoopProxy<TestEvent>) -> Self {
        Self {
            proxy,
            projection: None,
            tab_edges: None,
            records: None,
            listeners: Vec::new(),
            events: Default::default(),
            activations: Default::default(),
            ime: Default::default(),
        }
    }

    pub fn attach_window(
        &mut self,
        window: &Window,
        config: WebNavigationConfig,
        strategy: Rc<Cell<ResolvedWebRouteStrategy>>,
    ) -> Result<(), String> {
        let Some(canvas) = window.canvas() else {
            return Ok(());
        };
        let overlay = WebLinkOverlay::new(canvas.clone())?;
        let root = &overlay.root;
        let defaults = window.browser_defaults();
        self.tab_edges = defaults
            .contains(BrowserDefaults::KEYBOARD)
            .then(Default::default);
        self.ime = WebIme::install(window, root)?;
        // One delegated listener per event, not per button. The target must
        // belong to this canvas, not the surrounding document or a second app.
        for kind in ["focus", "blur", "click", "input", "keydown", "keyup"] {
            let queue = self.events.clone();
            let tab_edges = self.tab_edges.clone();
            let proxy = self.proxy.clone();
            let owner = root.clone();
            let canvas = canvas.clone();
            self.listeners
                .push(Listener::capture(root, kind, move |event| {
                    let Some(target) = event.target().and_then(|el| el.dyn_into::<Element>().ok())
                    else {
                        return;
                    };
                    let Ok(Some(node)) = target.closest("[data-fission-proxy]") else {
                        return;
                    };
                    let Some(widget_id) = node.get_attribute("data-fission-widget-id") else {
                        return;
                    };
                    let id = parse_widget_selector(&widget_id);
                    if node.get_attribute("aria-disabled").as_deref() == Some("true") {
                        return;
                    }
                    let intent = match kind {
                        "click" => {
                            if !node.has_attribute("data-fission-activate") {
                                return;
                            }
                            if node.tag_name() == "A"
                                && event.dyn_ref::<MouseEvent>().is_some_and(|e| {
                                    e.ctrl_key()
                                        || e.meta_key()
                                        || e.alt_key()
                                        || e.shift_key()
                                        || e.button() != 0
                                })
                            {
                                return;
                            }
                            event.prevent_default();
                            Intent::Activate
                        }
                        "focus" => Intent::Focus,
                        "blur" => {
                            let to = event
                                .dyn_ref::<FocusEvent>()
                                .and_then(FocusEvent::related_target)
                                .and_then(|t| t.dyn_into::<Element>().ok());
                            if to.is_some_and(|el| {
                                owner.contains(Some(&el))
                                    || el.is_same_node(Some(&canvas))
                                    || crate::web_ime::owns_editor(&canvas, &el)
                            }) {
                                return;
                            }
                            Intent::Blur
                        }
                        "input" => {
                            let Some(input) = node.dyn_ref::<HtmlInputElement>() else {
                                return;
                            };
                            Intent::Change(input.value_as_number() as f32)
                        }
                        _ => {
                            let Some(key) =
                                keyboard_intent(&event, &node, id, defaults, tab_edges.as_deref())
                            else {
                                return;
                            };
                            Intent::Key(key)
                        }
                    };
                    queue.borrow_mut().push_back((id, intent));
                    crate::send_wake_event(&proxy);
                })?);
        }
        self.projection = Some(Projection::new(overlay, canvas, config, strategy)?);
        Ok(())
    }

    pub fn reconcile_ime(&self, event: Ime, focused: Option<WidgetId>) -> Ime {
        self.ime.reconcile(event, focused)
    }

    pub fn ensure_adapter(&mut self, _event_loop: &ActiveEventLoop, _window: &Window) {}
    pub fn process_window_event(&mut self, _window: &Window, _event: &WindowEvent) {}

    pub fn invalidate_semantics(&mut self) {
        self.records = None;
    }

    pub fn update_tree(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        runtime: &Runtime,
        _scale_factor: f64,
    ) {
        let Some(projection) = &mut self.projection else {
            return;
        };
        let records_changed = self.records.is_none();
        let records = match &mut self.records {
            Some(records) => {
                refresh_web_semantic_records(ir, layout, runtime, records);
                records
            }
            slot @ None => {
                let mut records = collect_semantic_records_with_runtime(ir, layout, runtime);
                let barrier = fission_core::hit_test::topmost_focus_barrier(ir);
                if let Some(edges) = &self.tab_edges {
                    edges.set(if barrier.is_some() {
                        TabEdges::default()
                    } else {
                        use fission_core::hit_test::{
                            get_all_focusable_nodes, is_in_active_responsive_branch,
                        };
                        let nodes = get_all_focusable_nodes(ir);
                        let mut active = nodes
                            .into_iter()
                            .filter(|id| is_in_active_responsive_branch(ir, layout, *id));
                        let first = active.next();
                        TabEdges {
                            first,
                            last: active.next_back().or(first),
                        }
                    });
                }
                if let Some(barrier) = barrier {
                    records.retain(|record| {
                        fission_core::hit_test::is_descendant_or_self(ir, record.id, barrier)
                            || record.node.text_range.is_some()
                    });
                }
                slot.insert(records)
            }
        };
        if let Err(error) = projection.sync(
            ir,
            layout,
            runtime,
            records,
            records_changed,
            &self.activations,
            &self.proxy,
            &self.ime,
        ) {
            eprintln!("fission-shell-winit: Web accessibility update failed: {error}");
        }
    }

    pub fn drain_events(
        &mut self,
        runtime: &mut Runtime,
        ir: Option<&CoreIR>,
        layout: Option<&LayoutSnapshot>,
    ) -> bool {
        let mut events = std::mem::take(&mut *self.events.borrow_mut());
        events.extend(
            self.activations
                .borrow_mut()
                .drain(..)
                .map(|id| (id, Intent::Activate)),
        );
        let (Some(ir), Some(layout)) = (ir, layout) else {
            return false;
        };
        if events.is_empty() {
            return false;
        }
        let mut changed = false;
        let barrier = fission_core::hit_test::topmost_focus_barrier(ir);
        for (target, intent) in events {
            // Callbacks can arrive after a route change, responsive switch,
            // dialog or unmount. Validate against the live tree, not the DOM.
            let (target, sem) = match ir.nodes.get(&target).map(|node| &node.op) {
                Some(Op::Semantics(sem)) => (target, sem),
                None if matches!(intent, Intent::Activate) => {
                    let Some(link) = self.records.as_deref().and_then(|records| {
                        crate::semantic_records::web_text_link_action(records, target)
                    }) else {
                        continue;
                    };
                    if !matches!(ir.nodes.get(&link.0).map(|n| &n.op), Some(Op::Semantics(s)) if !s.disabled)
                    {
                        continue;
                    }
                    link
                }
                _ => continue,
            };
            if sem.disabled
                || fission_core::hit_test::is_interaction_inert(ir, target)
                || !fission_core::hit_test::is_in_active_responsive_branch(ir, layout, target)
                || barrier.is_some_and(|id| {
                    !fission_core::hit_test::is_descendant_or_self(ir, target, id)
                })
            {
                continue;
            }
            let focused = runtime.runtime_state.interaction.focused;
            match intent {
                Intent::Focus
                    if focused != Some(target)
                        && (sem.focusable || sem.supports_text_editing()) =>
                {
                    changed |= runtime
                        .set_focused_widget(ir, Some(target), TextEditSource::Accessibility)
                        .unwrap_or(false);
                }
                Intent::Blur if focused == Some(target) => {
                    changed |= runtime
                        .set_focused_widget(ir, None, TextEditSource::Accessibility)
                        .unwrap_or(false);
                }
                Intent::Activate if sem.supports_text_editing() => {
                    changed |= runtime
                        .set_focused_widget(ir, Some(target), TextEditSource::Accessibility)
                        .unwrap_or(false);
                }
                Intent::Activate => {
                    changed |= crate::dispatch_semantics_action(
                        ir,
                        runtime,
                        target,
                        sem,
                        ActionTrigger::Default,
                        ActionInput::None,
                    );
                }
                Intent::Change(value)
                    if sem.role == Role::Slider && !sem.read_only && value.is_finite() =>
                {
                    changed |=
                        crate::accessibility::set_numeric_value(runtime, ir, target, sem, value);
                }
                Intent::Key(key) if focused == Some(target) => {
                    changed |= runtime
                        .handle_input(InputEvent::Keyboard(key), ir, layout)
                        .is_ok();
                }
                _ => {}
            }
        }
        changed
    }
}

fn keyboard_intent(
    event: &Event,
    node: &Element,
    id: WidgetId,
    defaults: BrowserDefaults,
    tab_edges: Option<&Cell<TabEdges>>,
) -> Option<KeyEvent> {
    let key = event.dyn_ref::<KeyboardEvent>()?;
    let raw = key.key();
    if raw == "Tab"
        && tab_edges.is_some_and(|edges| {
            let edges = edges.get();
            let boundary = if key.shift_key() {
                edges.first
            } else {
                edges.last
            };
            boundary == Some(id)
        })
    {
        return None;
    }
    // Match winit's browser shortcut policy even while a proxy has focus.
    if (defaults.contains(BrowserDefaults::KEYBOARD)
        || defaults.contains(BrowserDefaults::KEYBOARD_SHORTCUTS))
        && (raw == "F5"
            || (!key.alt_key()
                && (key.ctrl_key() || key.meta_key())
                && matches!(raw.as_str(), "f" | "F" | "l" | "L" | "r" | "R")))
    {
        return None;
    }
    // Enter/Space on real buttons and Enter on anchors generate a native click;
    // also dispatching the key through the runtime would activate them twice.
    if key.is_composing()
        || (matches!(raw.as_str(), "Enter" | " ") && node.tag_name() == "BUTTON")
        || (raw == "Enter" && node.tag_name() == "A")
        || (node.tag_name() == "INPUT" && raw != "Tab")
    {
        return None;
    }
    let code = match raw.as_str() {
        " " => "Space",
        _ => raw.strip_prefix("Arrow").unwrap_or(&raw),
    };
    let key_code = crate::input_events::parse_key_code(code)?;
    let modifiers = u8::from(key.shift_key()) * MOD_SHIFT
        | u8::from(key.alt_key()) * MOD_ALT
        | u8::from(key.ctrl_key()) * MOD_CTRL
        | u8::from(key.meta_key()) * MOD_SUPER;
    event.prevent_default();
    Some(if event.type_() == "keydown" {
        KeyEvent::Down {
            key_code,
            modifiers,
        }
    } else {
        KeyEvent::Up {
            key_code,
            modifiers,
        }
    })
}
