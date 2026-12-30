use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use fission_core::{Hyperlink, LinkTarget};
use fission_ir::WidgetId;
use fission_test_driver::{Bounds, TestEvent};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{Document, HtmlCanvasElement, HtmlElement, MouseEvent};
use winit::event_loop::EventLoopProxy;

use crate::semantic_records::{
    web_grid_canvas_semantics, web_grid_semantics, web_text_semantic_children,
    web_text_semantic_role, WebCanvasAccessibilityAttributes, WebGridCanvasSemantics,
    WebGridSemanticNode, WebTextSemanticChild, WebTextSemanticNode,
};
use crate::SemanticRecord;

/// The rich-text and grid subtrees have their own reading order, fragments
/// and active-descendant rules. Keep them separate from ordinary controls.
pub(crate) struct WebLinkOverlay {
    canvas: HtmlCanvasElement,
    original_canvas_accessibility: WebCanvasAccessibilityAttributes,
    canvas_accessibility_overridden: bool,
    last_canvas_grid: Option<WebGridCanvasSemantics>,
    pub(crate) root: HtmlElement,
    rich_text: HtmlElement,
    last_text: Option<TextProjection>,
    text_elements: Vec<PositionedText>,
    accessibility_root: HtmlElement,
    last_grid_semantics: Vec<WebGridSemanticNode>,
    grid_click_handlers: Vec<Closure<dyn FnMut(MouseEvent)>>,
    click_handlers: Vec<Closure<dyn FnMut(MouseEvent)>>,
}

/// One layout read per frame, shared by ordinary controls and text ranges.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CanvasGeometry {
    left: f64,
    top: f64,
    sx: f64,
    sy: f64,
}

impl CanvasGeometry {
    pub fn measure(canvas: &HtmlCanvasElement, viewport: fission_render::LayoutSize) -> Self {
        let rect = canvas.get_bounding_client_rect();
        Self {
            left: rect.left(),
            top: rect.top(),
            sx: rect.width() / f64::from(viewport.width),
            sy: rect.height() / f64::from(viewport.height),
        }
    }

    pub fn visible(self) -> bool {
        self.sx.is_finite() && self.sy.is_finite() && self.sx > 0.0 && self.sy > 0.0
    }

    pub fn project(self, bounds: Bounds) -> [f64; 4] {
        [
            self.left + f64::from(bounds.x) * self.sx,
            self.top + f64::from(bounds.y) * self.sy,
            f64::from(bounds.width) * self.sx,
            f64::from(bounds.height) * self.sy,
        ]
    }
}

#[derive(PartialEq)]
struct TextProjection {
    geometry: CanvasGeometry,
    owners: Vec<(String, bool, Bounds, Vec<WebTextSemanticChild>)>,
}

// The DOM structure (including link destinations) must stay current, but
// scrolling changes the rectangles, not the identity of the nodes. Gather
// placements in mount order only when the structures still match.
impl TextProjection {
    fn moved_bounds(&self, previous: &Self) -> Option<Vec<Bounds>> {
        fn visit(
            children: &[WebTextSemanticChild],
            previous: &[WebTextSemanticChild],
            bounds: &mut Vec<Bounds>,
        ) -> Option<()> {
            if children.len() != previous.len() {
                return None;
            }
            for (next, old) in children.iter().zip(previous) {
                match (next, old) {
                    (WebTextSemanticChild::Text(a), WebTextSemanticChild::Text(b)) if a == b => {}
                    (WebTextSemanticChild::Span(a), WebTextSemanticChild::Span(b))
                        if a.target == b.target
                            && a.widget_id == b.widget_id
                            && a.role == b.role
                            && a.accessible_name == b.accessible_name
                            && a.heading_level == b.heading_level
                            && a.range == b.range
                            && a.hyperlink == b.hyperlink
                            && a.link_fragments.len() == b.link_fragments.len() =>
                    {
                        bounds.push(a.bounds);
                        visit(&a.children, &b.children, bounds)?;
                        if a.hyperlink.is_some() {
                            bounds.extend_from_slice(&a.link_fragments);
                        }
                    }
                    _ => return None,
                }
            }
            Some(())
        }

        if self.owners.len() != previous.owners.len() {
            return None;
        }
        let mut positions = Vec::new();
        for ((id, hidden, rect, children), (old_id, old_hidden, _, old_children)) in
            self.owners.iter().zip(&previous.owners)
        {
            if id != old_id || hidden != old_hidden {
                return None;
            }
            positions.push(*rect);
            visit(children, old_children, &mut positions)?;
        }
        Some(positions)
    }
}

struct PositionedText {
    element: HtmlElement,
    rect: [f64; 4],
    hit: bool,
}

impl PositionedText {
    fn place(&mut self, geometry: CanvasGeometry, bounds: Bounds) {
        let rect = geometry.project(bounds);
        if rect == self.rect {
            return;
        }
        let [left, top, width, height] = rect;
        let style = if self.hit {
            "display:block;pointer-events:auto;outline:0"
        } else {
            "pointer-events:none;outline-offset:2px"
        };
        self.element.style().set_css_text(&format!(
            "position:fixed;left:{left:.3}px;top:{top:.3}px;width:{width:.3}px;height:{height:.3}px;color:transparent;background:transparent;{style};"
        ));
        self.rect = rect;
    }
}

fn set_optional_attribute(
    element: &HtmlCanvasElement,
    name: &str,
    value: Option<&str>,
) -> Result<(), String> {
    match value {
        Some(value) => element.set_attribute(name, value),
        None => element.remove_attribute(name),
    }
    .map_err(crate::js_error_to_string)
}

fn canvas_accessibility_attributes(canvas: &HtmlCanvasElement) -> WebCanvasAccessibilityAttributes {
    WebCanvasAccessibilityAttributes {
        role: canvas.get_attribute("role"),
        label: canvas.get_attribute("aria-label"),
        labelled_by: canvas.get_attribute("aria-labelledby"),
        disabled: canvas.get_attribute("aria-disabled"),
        owns: canvas.get_attribute("aria-owns"),
        active_descendant: canvas.get_attribute("aria-activedescendant"),
    }
}

fn apply_canvas_accessibility_attributes(
    canvas: &HtmlCanvasElement,
    attributes: &WebCanvasAccessibilityAttributes,
) -> Result<(), String> {
    set_optional_attribute(canvas, "role", attributes.role.as_deref())?;
    set_optional_attribute(canvas, "aria-label", attributes.label.as_deref())?;
    set_optional_attribute(canvas, "aria-labelledby", attributes.labelled_by.as_deref())?;
    set_optional_attribute(canvas, "aria-disabled", attributes.disabled.as_deref())?;
    set_optional_attribute(canvas, "aria-owns", attributes.owns.as_deref())?;
    set_optional_attribute(
        canvas,
        "aria-activedescendant",
        attributes.active_descendant.as_deref(),
    )
}

impl WebLinkOverlay {
    pub(crate) fn new(canvas: HtmlCanvasElement) -> Result<Self, String> {
        let original_canvas_accessibility = canvas_accessibility_attributes(&canvas);
        let document = canvas
            .owner_document()
            .ok_or_else(|| "web canvas has no owner document".to_string())?;
        let root = document
            .create_element("div")
            .map_err(crate::js_error_to_string)?
            .dyn_into::<HtmlElement>()
            .map_err(|_| "browser created a non-HTML link overlay".to_string())?;
        root.set_attribute("data-fission-link-overlay", "")
            .map_err(crate::js_error_to_string)?;
        root.style().set_css_text(
            "position:fixed;inset:0;overflow:hidden;pointer-events:none;opacity:0;z-index:2147483646;",
        );
        let rich_text = document
            .create_element("div")
            .map_err(crate::js_error_to_string)?
            .unchecked_into::<HtmlElement>();
        root.append_child(&rich_text)
            .map_err(crate::js_error_to_string)?;
        document
            .body()
            .ok_or_else(|| "browser document has no body".to_string())?
            .append_child(&root)
            .map_err(crate::js_error_to_string)?;
        let accessibility_root = document
            .create_element("div")
            .map_err(crate::js_error_to_string)?
            .dyn_into::<HtmlElement>()
            .map_err(|_| "browser created a non-HTML accessibility overlay".to_string())?;
        accessibility_root
            .set_attribute("data-fission-accessibility-overlay", "")
            .map_err(crate::js_error_to_string)?;
        accessibility_root.style().set_css_text(
            "position:fixed;left:0;top:0;width:1px;height:1px;margin:-1px;padding:0;overflow:hidden;clip:rect(0,0,0,0);clip-path:inset(50%);white-space:nowrap;border:0;pointer-events:none;",
        );
        document
            .body()
            .ok_or_else(|| "browser document has no body".to_string())?
            .append_child(&accessibility_root)
            .map_err(crate::js_error_to_string)?;
        Ok(Self {
            canvas,
            original_canvas_accessibility,
            canvas_accessibility_overridden: false,
            last_canvas_grid: None,
            root,
            rich_text,
            last_text: None,
            text_elements: Vec::new(),
            accessibility_root,
            last_grid_semantics: Vec::new(),
            grid_click_handlers: Vec::new(),
            click_handlers: Vec::new(),
        })
    }

    pub(crate) fn sync(
        &mut self,
        records: &[SemanticRecord],
        geometry: CanvasGeometry,
        activations: &Rc<RefCell<VecDeque<WidgetId>>>,
        proxy: &EventLoopProxy<TestEvent>,
        project_link: impl Fn(WidgetId, &mut Hyperlink, &mut Vec<fission_test_driver::Bounds>),
    ) -> Result<(), String> {
        let document = self
            .root
            .owner_document()
            .ok_or_else(|| "link overlay has no owner document".to_string())?;
        let active_element = document.active_element();
        let active_overlay_widget_id = active_element
            .as_ref()
            .and_then(|element| element.get_attribute("data-fission-widget-id"));
        let grid_semantics = if records
            .iter()
            .any(|r| r.semantics.role == fission_ir::Role::Table)
        {
            web_grid_semantics(records)
        } else {
            Vec::new()
        };
        let canvas_grid = web_grid_canvas_semantics(&grid_semantics);
        if self.last_grid_semantics != grid_semantics {
            self.accessibility_root.set_text_content(None);
            self.grid_click_handlers.clear();
            for grid in &grid_semantics {
                if let Some(active) = canvas_grid
                    .as_ref()
                    .filter(|active| active.grid_dom_id == grid.dom_id)
                {
                    for row in grid
                        .children
                        .iter()
                        .filter(|child| active.owned_rows.contains(&child.dom_id))
                    {
                        append_web_grid_semantic_node(
                            &document,
                            &self.accessibility_root,
                            row,
                            activations,
                            proxy,
                            &mut self.grid_click_handlers,
                        )?;
                    }
                } else {
                    append_web_grid_semantic_node(
                        &document,
                        &self.accessibility_root,
                        grid,
                        activations,
                        proxy,
                        &mut self.grid_click_handlers,
                    )?;
                }
            }
            self.last_grid_semantics = grid_semantics;
        }
        if self.last_canvas_grid != canvas_grid
            || (canvas_grid.is_none() && self.canvas_accessibility_overridden)
        {
            if canvas_grid.is_some() {
                self.canvas_accessibility_overridden = true;
                let canvas_accessibility = self
                    .original_canvas_accessibility
                    .for_grid(canvas_grid.as_ref());
                apply_canvas_accessibility_attributes(&self.canvas, &canvas_accessibility)?;
            } else if self.canvas_accessibility_overridden {
                apply_canvas_accessibility_attributes(
                    &self.canvas,
                    &self.original_canvas_accessibility,
                )?;
                self.canvas_accessibility_overridden = false;
            }
            self.last_canvas_grid = canvas_grid;
        }
        if !geometry.visible() {
            self.rich_text.set_text_content(None);
            self.text_elements.clear();
            self.click_handlers.clear();
            self.last_text = None;
            return Ok(());
        }

        let text_editor_active = active_element
            .as_ref()
            .is_some_and(|element| crate::web_ime::owns_editor(&self.canvas, element));
        let active_text_owner = active_element
            .as_ref()
            .and_then(|element| element.get_attribute("data-fission-text-owner"));
        let mut projected = TextProjection {
            geometry,
            owners: Vec::new(),
        };

        for owner in records.iter().filter(|record| {
            record.node.text_editable && !record.node.masked && record.node.value.is_some()
        }) {
            let has_structured_children = owner.node.children.iter().any(|child_id| {
                records.iter().any(|child| {
                    child.node.widget_id == *child_id && child.node.text_range.is_some()
                })
            });
            if !has_structured_children {
                continue;
            }
            let Some(text) = owner.node.value.as_deref() else {
                continue;
            };
            let mut children = web_text_semantic_children(records, owner.id, text);
            if children.is_empty() {
                continue;
            }
            let Some(bounds) = owner.node.visible_bounds else {
                // A clipped editor must not leave interactive fragments over
                // the unrelated content now occupying its old coordinates.
                continue;
            };
            // Resolve deployment URLs only in the DOM copy, never in the
            // runtime action. Include changes to link exposure in the cache key.
            let mut pending = children.iter_mut().collect::<Vec<_>>();
            while let Some(child) = pending.pop() {
                if let WebTextSemanticChild::Span(span) = child {
                    if let Some(link) = &mut span.hyperlink {
                        span.link_fragments
                            .retain(|b| b.width > 0.0 && b.height > 0.0);
                        project_link(owner.id, link, &mut span.link_fragments);
                    }
                    pending.extend(span.children.iter_mut());
                }
            }
            let hidden =
                text_editor_active && active_text_owner.as_deref() == Some(&owner.node.widget_id);
            projected
                .owners
                .push((owner.node.widget_id.clone(), hidden, bounds, children));
        }
        if let Some(previous) = &self.last_text {
            if previous == &projected {
                return Ok(());
            }
            if let Some(bounds) = projected
                .moved_bounds(previous)
                .filter(|bounds| bounds.len() == self.text_elements.len())
            {
                for (element, rect) in self.text_elements.iter_mut().zip(bounds) {
                    element.place(geometry, rect);
                }
                self.last_text = Some(projected);
                return Ok(());
            }
        }
        self.text_elements.clear();
        self.rich_text.set_text_content(None);
        self.click_handlers.clear();
        let mut mount = TextMount {
            document: &document,
            geometry,
            elements: &mut self.text_elements,
            active_overlay_widget_id: active_overlay_widget_id.as_deref(),
            restore_focus: None,
            activations,
            proxy,
            click_handlers: &mut self.click_handlers,
        };
        for (owner, hidden, bounds, children) in &projected.owners {
            let root = document
                .create_element("div")
                .map_err(crate::js_error_to_string)?
                .unchecked_into::<HtmlElement>();
            root.set_attribute("data-fission-text-owner", owner)
                .map_err(crate::js_error_to_string)?;
            if *hidden {
                root.set_attribute("aria-hidden", "true")
                    .map_err(crate::js_error_to_string)?;
                root.set_attribute("inert", "")
                    .map_err(crate::js_error_to_string)?;
            }
            mount.position(&root, *bounds, false);
            mount.append_children(&root, children)?;
            self.rich_text
                .append_child(&root)
                .map_err(crate::js_error_to_string)?;
        }

        self.last_text = Some(projected);
        if let Some(element) = mount.restore_focus {
            element.focus().map_err(crate::js_error_to_string)?;
        }
        Ok(())
    }
}

fn append_web_grid_semantic_node(
    document: &Document,
    parent: &HtmlElement,
    node: &WebGridSemanticNode,
    activations: &Rc<RefCell<VecDeque<WidgetId>>>,
    proxy: &EventLoopProxy<TestEvent>,
    click_handlers: &mut Vec<Closure<dyn FnMut(MouseEvent)>>,
) -> Result<(), String> {
    let element = document
        .create_element("div")
        .map_err(crate::js_error_to_string)?
        .dyn_into::<HtmlElement>()
        .map_err(|_| "browser created a non-HTML grid semantic node".to_string())?;
    element
        .set_attribute("id", &node.dom_id)
        .map_err(crate::js_error_to_string)?;
    element
        .set_attribute("role", node.role)
        .map_err(crate::js_error_to_string)?;
    if let Some(label) = &node.label {
        element
            .set_attribute("aria-label", label)
            .map_err(crate::js_error_to_string)?;
    }
    element.set_text_content(node.value.as_deref());
    if let Some(selected) = node.selected {
        element
            .set_attribute("aria-selected", if selected { "true" } else { "false" })
            .map_err(crate::js_error_to_string)?;
    }
    if node.disabled {
        element
            .set_attribute("aria-disabled", "true")
            .map_err(crate::js_error_to_string)?;
    }
    if !node.described_by.is_empty() {
        element
            .set_attribute("aria-describedby", &node.described_by.join(" "))
            .map_err(crate::js_error_to_string)?;
    }
    if let Some(active_descendant) = &node.active_descendant {
        element
            .set_attribute("aria-activedescendant", active_descendant)
            .map_err(crate::js_error_to_string)?;
    }
    if node.default_action && !node.disabled {
        let target = node.widget_id;
        let activations = activations.clone();
        let proxy = proxy.clone();
        let handler = Closure::wrap(Box::new(move |event: MouseEvent| {
            event.prevent_default();
            event.stop_propagation();
            activations.borrow_mut().push_back(target);
            crate::send_wake_event(&proxy);
        }) as Box<dyn FnMut(_)>);
        element
            .add_event_listener_with_callback("click", handler.as_ref().unchecked_ref())
            .map_err(crate::js_error_to_string)?;
        click_handlers.push(handler);
    }
    parent
        .append_child(&element)
        .map_err(crate::js_error_to_string)?;
    for child in &node.children {
        append_web_grid_semantic_node(
            document,
            &element,
            child,
            activations,
            proxy,
            click_handlers,
        )?;
    }
    Ok(())
}

struct TextMount<'a> {
    document: &'a Document,
    geometry: CanvasGeometry,
    elements: &'a mut Vec<PositionedText>,
    active_overlay_widget_id: Option<&'a str>,
    restore_focus: Option<HtmlElement>,
    activations: &'a Rc<RefCell<VecDeque<WidgetId>>>,
    proxy: &'a EventLoopProxy<TestEvent>,
    click_handlers: &'a mut Vec<Closure<dyn FnMut(MouseEvent)>>,
}

impl TextMount<'_> {
    fn position(&mut self, element: &HtmlElement, bounds: Bounds, hit: bool) {
        let mut node = PositionedText {
            element: element.clone(),
            rect: [f64::NAN; 4],
            hit,
        };
        node.place(self.geometry, bounds);
        self.elements.push(node);
    }

    fn append_children(
        &mut self,
        parent: &HtmlElement,
        children: &[WebTextSemanticChild],
    ) -> Result<(), String> {
        for child in children {
            match child {
                WebTextSemanticChild::Text(text) => {
                    let text_node = self.document.create_text_node(text);
                    parent
                        .append_child(&text_node)
                        .map_err(crate::js_error_to_string)?;
                }
                WebTextSemanticChild::Span(span) => self.append_node(parent, span)?,
            }
        }
        Ok(())
    }

    fn append_node(
        &mut self,
        parent: &HtmlElement,
        span: &WebTextSemanticNode,
    ) -> Result<(), String> {
        let is_link = span.role == "Link";
        let element = self
            .document
            .create_element(if is_link { "a" } else { "div" })
            .map_err(crate::js_error_to_string)?
            .dyn_into::<HtmlElement>()
            .map_err(|_| "browser created a non-HTML text semantics node".to_string())?;
        if !is_link {
            let role = web_text_semantic_role(&span.role);
            element
                .set_attribute("role", role)
                .map_err(crate::js_error_to_string)?;
        }
        if let Some(name) = &span.accessible_name {
            element
                .set_attribute("aria-label", name)
                .map_err(crate::js_error_to_string)?;
        }
        if let Some(level) = span.heading_level {
            element
                .set_attribute("aria-level", &level.to_string())
                .map_err(crate::js_error_to_string)?;
        }
        element
            .set_attribute(
                "data-fission-text-range",
                &format!("{}:{}", span.range.start, span.range.end),
            )
            .map_err(crate::js_error_to_string)?;
        element
            .set_attribute("data-fission-widget-id", &span.widget_id)
            .map_err(crate::js_error_to_string)?;
        if let Some(link) = &span.hyperlink {
            set_link_attributes(&element, link)?;
        }
        self.position(&element, span.bounds, false);
        self.append_children(&element, &span.children)?;
        parent
            .append_child(&element)
            .map_err(crate::js_error_to_string)?;
        if let Some(link) = &span.hyperlink {
            if self.active_overlay_widget_id == Some(span.widget_id.as_str()) {
                self.restore_focus = Some(element.clone());
            }
            attach_link_activation(
                &element,
                span.target,
                link,
                self.activations,
                self.proxy,
                self.click_handlers,
            )?;
            for (index, bounds) in span.link_fragments.iter().copied().enumerate() {
                let hit = self
                    .document
                    .create_element("a")
                    .map_err(crate::js_error_to_string)?
                    .dyn_into::<HtmlElement>()
                    .map_err(|_| "browser created a non-HTML text link hit region".to_string())?;
                set_link_attributes(&hit, link)?;
                hit.set_attribute("aria-hidden", "true")
                    .map_err(crate::js_error_to_string)?;
                hit.set_attribute("tabindex", "-1")
                    .map_err(crate::js_error_to_string)?;
                hit.set_attribute("data-fission-text-hit-fragment", &index.to_string())
                    .map_err(crate::js_error_to_string)?;
                hit.set_attribute(
                    "data-fission-text-range",
                    &format!("{}:{}", span.range.start, span.range.end),
                )
                .map_err(crate::js_error_to_string)?;
                hit.set_attribute("data-fission-widget-id", &span.widget_id)
                    .map_err(crate::js_error_to_string)?;
                self.position(&hit, bounds, true);
                attach_link_activation(
                    &hit,
                    span.target,
                    link,
                    self.activations,
                    self.proxy,
                    self.click_handlers,
                )?;
                parent
                    .append_child(&hit)
                    .map_err(crate::js_error_to_string)?;
            }
        }
        Ok(())
    }
}

fn set_link_attributes(element: &HtmlElement, link: &Hyperlink) -> Result<(), String> {
    element
        .set_attribute("href", &link.href)
        .map_err(crate::js_error_to_string)?;
    element
        .set_attribute("target", link.target.as_html_target())
        .map_err(crate::js_error_to_string)?;
    if let Some(rel) = &link.rel {
        element
            .set_attribute("rel", rel)
            .map_err(crate::js_error_to_string)?;
    } else if matches!(link.target, LinkTarget::NewWindow) {
        element
            .set_attribute("rel", "noopener noreferrer")
            .map_err(crate::js_error_to_string)?;
    }
    if let Some(download) = &link.download {
        element
            .set_attribute("download", download)
            .map_err(crate::js_error_to_string)?;
    }
    Ok(())
}

fn attach_link_activation(
    element: &HtmlElement,
    target: WidgetId,
    link: &Hyperlink,
    activations: &Rc<RefCell<VecDeque<WidgetId>>>,
    proxy: &EventLoopProxy<TestEvent>,
    click_handlers: &mut Vec<Closure<dyn FnMut(MouseEvent)>>,
) -> Result<(), String> {
    let intercept = matches!(link.target, LinkTarget::Current) && link.download.is_none();
    let activations = activations.clone();
    let proxy = proxy.clone();
    let handler = Closure::wrap(Box::new(move |event: MouseEvent| {
        if !intercept
            || event.meta_key()
            || event.ctrl_key()
            || event.shift_key()
            || event.alt_key()
        {
            return;
        }
        event.prevent_default();
        activations.borrow_mut().push_back(target);
        crate::send_wake_event(&proxy);
    }) as Box<dyn FnMut(_)>);
    element
        .add_event_listener_with_callback("click", handler.as_ref().unchecked_ref())
        .map_err(crate::js_error_to_string)?;
    click_handlers.push(handler);
    Ok(())
}

impl Drop for WebLinkOverlay {
    fn drop(&mut self) {
        if self.canvas_accessibility_overridden {
            let _ = apply_canvas_accessibility_attributes(
                &self.canvas,
                &self.original_canvas_accessibility,
            );
        }
        if let Some(parent) = self.root.parent_node() {
            let _ = parent.remove_child(&self.root);
        }
        if let Some(parent) = self.accessibility_root.parent_node() {
            let _ = parent.remove_child(&self.accessibility_root);
        }
    }
}
