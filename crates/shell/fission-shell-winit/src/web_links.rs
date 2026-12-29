use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use fission_core::{Hyperlink, LinkTarget};
use fission_ir::WidgetId;
use fission_render::LayoutSize;
use fission_test_driver::TestEvent;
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
    accessibility_root: HtmlElement,
    last_grid_semantics: Vec<WebGridSemanticNode>,
    grid_click_handlers: Vec<Closure<dyn FnMut(MouseEvent)>>,
    click_handlers: Vec<Closure<dyn FnMut(MouseEvent)>>,
}

#[derive(PartialEq)]
struct TextProjection {
    geometry: [f64; 4],
    owners: Vec<(
        String,
        bool,
        fission_test_driver::Bounds,
        Vec<WebTextSemanticChild>,
    )>,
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
            accessibility_root,
            last_grid_semantics: Vec::new(),
            grid_click_handlers: Vec::new(),
            click_handlers: Vec::new(),
        })
    }

    pub(crate) fn sync(
        &mut self,
        records: &[SemanticRecord],
        viewport: LayoutSize,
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
        if viewport.width <= 0.0 || viewport.height <= 0.0 {
            return Ok(());
        }

        let text_editor_active = active_element
            .as_ref()
            .is_some_and(|element| crate::web_ime::owns_editor(&self.canvas, element));
        let active_text_owner = active_element
            .as_ref()
            .and_then(|element| element.get_attribute("data-fission-text-owner"));
        let canvas_rect = self.canvas.get_bounding_client_rect();
        let scale_x = canvas_rect.width() / f64::from(viewport.width);
        let scale_y = canvas_rect.height() / f64::from(viewport.height);
        let mut restore_focus: Option<HtmlElement> = None;
        let mut projected = TextProjection {
            geometry: [canvas_rect.left(), canvas_rect.top(), scale_x, scale_y],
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
        if self.last_text.as_ref() == Some(&projected) {
            return Ok(());
        }
        self.rich_text.set_text_content(None);
        self.click_handlers.clear();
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
            root.style().set_css_text(&format!(
                    "position:fixed;left:{:.3}px;top:{:.3}px;width:{:.3}px;height:{:.3}px;pointer-events:none;color:transparent;background:transparent;",
                    canvas_rect.left() + f64::from(bounds.x) * scale_x,
                    canvas_rect.top() + f64::from(bounds.y) * scale_y,
                    f64::from(bounds.width) * scale_x,
                    f64::from(bounds.height) * scale_y,
                ));
            append_text_semantic_children(
                &document,
                &root,
                &children,
                canvas_rect.left(),
                canvas_rect.top(),
                scale_x,
                scale_y,
                active_overlay_widget_id.as_deref(),
                &mut restore_focus,
                activations,
                proxy,
                &mut self.click_handlers,
            )?;
            self.rich_text
                .append_child(&root)
                .map_err(crate::js_error_to_string)?;
        }

        self.last_text = Some(projected);
        if let Some(element) = restore_focus {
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

fn append_text_semantic_children(
    document: &Document,
    parent: &HtmlElement,
    children: &[WebTextSemanticChild],
    canvas_left: f64,
    canvas_top: f64,
    scale_x: f64,
    scale_y: f64,
    active_overlay_widget_id: Option<&str>,
    restore_focus: &mut Option<HtmlElement>,
    activations: &Rc<RefCell<VecDeque<WidgetId>>>,
    proxy: &EventLoopProxy<TestEvent>,
    click_handlers: &mut Vec<Closure<dyn FnMut(MouseEvent)>>,
) -> Result<(), String> {
    for child in children {
        match child {
            WebTextSemanticChild::Text(text) => {
                let text_node = document.create_text_node(text);
                parent
                    .append_child(&text_node)
                    .map_err(crate::js_error_to_string)?;
            }
            WebTextSemanticChild::Span(span) => {
                append_text_semantic_node(
                    document,
                    parent,
                    span,
                    canvas_left,
                    canvas_top,
                    scale_x,
                    scale_y,
                    active_overlay_widget_id,
                    restore_focus,
                    activations,
                    proxy,
                    click_handlers,
                )?;
            }
        }
    }
    Ok(())
}

fn append_text_semantic_node(
    document: &Document,
    parent: &HtmlElement,
    span: &WebTextSemanticNode,
    canvas_left: f64,
    canvas_top: f64,
    scale_x: f64,
    scale_y: f64,
    active_overlay_widget_id: Option<&str>,
    restore_focus: &mut Option<HtmlElement>,
    activations: &Rc<RefCell<VecDeque<WidgetId>>>,
    proxy: &EventLoopProxy<TestEvent>,
    click_handlers: &mut Vec<Closure<dyn FnMut(MouseEvent)>>,
) -> Result<(), String> {
    let is_link = span.role == "Link";
    let element = document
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
    element.style().set_css_text(&format!(
                "position:fixed;left:{:.3}px;top:{:.3}px;width:{:.3}px;height:{:.3}px;pointer-events:none;color:transparent;background:transparent;outline-offset:2px;",
                canvas_left + f64::from(span.bounds.x) * scale_x,
                canvas_top + f64::from(span.bounds.y) * scale_y,
                f64::from(span.bounds.width) * scale_x,
                f64::from(span.bounds.height) * scale_y,
            ));
    append_text_semantic_children(
        document,
        &element,
        &span.children,
        canvas_left,
        canvas_top,
        scale_x,
        scale_y,
        active_overlay_widget_id,
        restore_focus,
        activations,
        proxy,
        click_handlers,
    )?;
    parent
        .append_child(&element)
        .map_err(crate::js_error_to_string)?;
    if let Some(link) = &span.hyperlink {
        if active_overlay_widget_id == Some(span.widget_id.as_str()) {
            *restore_focus = Some(element.clone());
        }
        attach_link_activation(
            &element,
            span.target,
            link,
            activations,
            proxy,
            click_handlers,
        )?;
        for (index, bounds) in span
            .link_fragments
            .iter()
            .copied()
            .filter(|bounds| bounds.width > 0.0 && bounds.height > 0.0)
            .enumerate()
        {
            let hit = document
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
            hit.style().set_css_text(&format!(
                    "position:fixed;left:{:.3}px;top:{:.3}px;width:{:.3}px;height:{:.3}px;display:block;pointer-events:auto;color:transparent;background:transparent;outline:0;",
                    canvas_left + f64::from(bounds.x) * scale_x,
                    canvas_top + f64::from(bounds.y) * scale_y,
                    f64::from(bounds.width) * scale_x,
                    f64::from(bounds.height) * scale_y,
                ));
            attach_link_activation(&hit, span.target, link, activations, proxy, click_handlers)?;
            parent
                .append_child(&hit)
                .map_err(crate::js_error_to_string)?;
        }
    }
    Ok(())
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
