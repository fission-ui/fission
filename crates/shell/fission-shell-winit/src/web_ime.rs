//! Ownership boundary with winit's Web IME. It creates one textarea and
//! one password control per window. Never treat a host page input as ours.
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{CompositionEvent, Element, Event, EventTarget, FocusEvent, HtmlElement};
use winit::{event::Ime, platform::web::WindowExtWebSys, window::Window};

use crate::js_error_to_string;

pub(crate) const OWNER: &str = "data-fission-text-owner";
const EDITOR: &str = "data-fission-ime";
const COMPOSING: &str = "data-fission-composing";

pub(crate) struct Listener {
    target: EventTarget,
    event: &'static str,
    callback: Closure<dyn FnMut(Event)>,
}

impl Listener {
    pub fn capture(
        target: &EventTarget,
        event: &'static str,
        f: impl FnMut(Event) + 'static,
    ) -> Result<Self, String> {
        let callback = Closure::wrap(Box::new(f) as Box<dyn FnMut(Event)>);
        target
            .add_event_listener_with_callback_and_bool(
                event,
                callback.as_ref().unchecked_ref(),
                true,
            )
            .map_err(js_error_to_string)?;
        Ok(Self {
            target: target.clone(),
            event,
            callback,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.event,
            self.callback.as_ref().unchecked_ref(),
            true,
        );
    }
}

#[derive(Default)]
pub(crate) struct WebIme {
    controls: Vec<HtmlElement>,
    listeners: Vec<Listener>,
    // winit emits an empty Preedit for compositionend, even for commits.
    // Pair each such event with the payload captured on the original control.
    ended: Rc<RefCell<VecDeque<(Option<String>, String)>>>,
}

impl WebIme {
    pub fn install(window: &Window, projection: &HtmlElement) -> Result<Self, String> {
        let canvas = window.canvas().ok_or("Web window has no canvas")?;
        let document = canvas
            .owner_document()
            .ok_or("Web canvas has no document")?;

        // winit doesn't expose the controls. Tag just this window's pair
        // synchronously via its configuration, then restore the initial state.
        let mut config = crate::ime::web_ime_configuration(&Default::default());
        let marker = format!("fission-ime-{:x}", js_sys::Math::random().to_bits());
        canvas
            .set_attribute("data-fission-ime-window", &marker)
            .map_err(js_error_to_string)?;
        config.name = marker.clone();
        let mut ime = WebIme::default();
        // Configuration applies only to the active editor and clears the
        // inactive one's name. Discover both before the first editing session.
        for secure in [false, true] {
            config.secure = secure;
            window.set_web_ime_configuration(config.clone());
            let control = document.query_selector(&format!(
                "textarea[name='{marker}'],input[type=password][name='{marker}']"
            ));
            window
                .set_web_ime_configuration(crate::ime::web_ime_configuration(&Default::default()));
            if let Some(editor) = control
                .map_err(js_error_to_string)?
                .and_then(|el| el.dyn_into::<HtmlElement>().ok())
            {
                ime.install_editor(editor, &marker)?;
            }
        }
        // A transfer from the canvas or its editor to this window's proxy
        // is not a window blur. winit would refocus the canvas synchronously,
        // detaching the editor before the new field can receive focus.
        for source in ime
            .controls
            .iter()
            .map(|el| el.as_ref())
            .chain(std::iter::once(canvas.as_ref()))
        {
            let root = projection.clone();
            ime.listeners
                .push(Listener::capture(source, "blur", move |event| {
                    let target = event
                        .dyn_ref::<FocusEvent>()
                        .and_then(FocusEvent::related_target);
                    if target
                        .and_then(|el| el.dyn_into::<web_sys::Node>().ok())
                        .is_some_and(|node| root.contains(Some(&node)))
                    {
                        event.stop_immediate_propagation();
                    }
                })?);
        }
        Ok(ime)
    }

    fn install_editor(&mut self, editor: HtmlElement, marker: &str) -> Result<(), String> {
        editor
            .set_attribute(EDITOR, marker)
            .map_err(js_error_to_string)?;
        editor
            .set_attribute("aria-hidden", "true")
            .map_err(js_error_to_string)?;
        for name in ["focus", "blur", "compositionstart", "compositionend"] {
            let control = editor.clone();
            let ended = self.ended.clone();
            self.listeners
                .push(Listener::capture(&editor, name, move |event| match name {
                    "focus" => {
                        let _ = control.remove_attribute("aria-hidden");
                    }
                    "blur" => {
                        let _ = control.remove_attribute(OWNER);
                        let _ = control.remove_attribute("data-fission-ime-owner");
                        let _ = control.remove_attribute(COMPOSING);
                        let _ = control.set_attribute("aria-hidden", "true");
                    }
                    "compositionstart" => {
                        let _ = control.set_attribute(COMPOSING, "");
                    }
                    _ => {
                        let _ = control.remove_attribute(COMPOSING);
                        let data = event
                            .dyn_ref::<CompositionEvent>()
                            .and_then(CompositionEvent::data)
                            .unwrap_or_default();
                        ended
                            .borrow_mut()
                            .push_back((control.get_attribute("data-fission-ime-owner"), data));
                    }
                })?);
        }
        self.controls.push(editor);
        Ok(())
    }

    pub fn reconcile(&self, event: Ime, focused: Option<fission_ir::WidgetId>) -> Ime {
        if matches!(&event, Ime::Preedit(text, None) if text.is_empty()) {
            if let Some((Some(owner), text)) = self.ended.borrow_mut().pop_front() {
                if !text.is_empty() && focused.is_some_and(|id| id.to_string() == owner) {
                    return Ime::Commit(text);
                }
            }
        }
        event
    }

    pub fn focus(&self, masked: bool) {
        if let Some(editor) = self
            .controls
            .iter()
            .find(|el| (el.tag_name() == "INPUT") == masked)
        {
            let _ = editor.focus();
        }
    }
}

pub(crate) fn owns_editor(canvas: &web_sys::HtmlCanvasElement, node: &Element) -> bool {
    node.get_attribute(EDITOR)
        .is_some_and(|id| canvas.get_attribute("data-fission-ime-window").as_ref() == Some(&id))
}

pub(crate) fn set_ime_allowed(window: &Window, allowed: bool) {
    // winit synchronously focuses the canvas when disabling IME. This is
    // correct when leaving an active editor for the canvas, but an editor
    // blur can also be the first half of a focus transfer to the host page.
    // Focusing anything during that blur cancels the browser's transfer.
    if !allowed {
        if let Some(canvas) = window.canvas() {
            let active = canvas.owner_document().and_then(|d| d.active_element());
            let owns_focus = active
                .as_ref()
                .is_some_and(|el| el.is_same_node(Some(&canvas)) || owns_editor(&canvas, el));
            if !owns_focus && !canvas.inert() {
                // Still reset winit's keyboard routing. Suppress only the
                // synchronous focus() call, without stealing focus back later.
                canvas.set_inert(true);
                window.set_ime_allowed(false);
                canvas.set_inert(false);
                return;
            }
        }
    }
    window.set_ime_allowed(allowed);
}

pub(crate) fn active_editor(window: &Window) -> Option<Element> {
    let canvas = window.canvas()?;
    canvas
        .owner_document()?
        .active_element()
        .filter(|el| owns_editor(&canvas, el))
}

pub(crate) fn is_composing(window: &Window) -> bool {
    active_editor(window).is_some_and(|el| el.has_attribute(COMPOSING))
}
