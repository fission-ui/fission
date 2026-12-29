use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

use fission_core::{hit_test, Runtime};
use fission_ir::{CoreIR, Role, WidgetId};
use fission_layout::LayoutSnapshot;
use fission_test_driver::{Bounds, TestEvent};
use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlCanvasElement, HtmlElement, HtmlInputElement};
use winit::event_loop::EventLoopProxy;

use crate::{
    js_error_to_string,
    navigation::{self, ResolvedWebRouteStrategy, WebNavigationConfig},
    semantic_records::{parse_widget_selector, SemanticRecord},
    web_ime::WebIme,
    web_links::WebLinkOverlay,
    web_semantics::{
        describe_semantics, fallback_accessible_name, should_expose_semantics, NodeDescription,
    },
};

type Key = (WidgetId, usize);

struct Mounted {
    element: HtmlElement,
    description: NodeDescription,
    rect: [f64; 4],
}

impl Mounted {
    fn sync(&mut self, next: NodeDescription, rect: [f64; 4]) -> Result<(), String> {
        let hit_changed = ["href", "data-fission-covered"].iter().any(|key| {
            self.description.attributes.contains_key(*key) != next.attributes.contains_key(*key)
        });
        if self.description != next {
            for attr in self.description.attributes.keys() {
                if !next.attributes.contains_key(attr) {
                    self.element
                        .remove_attribute(attr)
                        .map_err(js_error_to_string)?;
                }
            }
            for (name, value) in &next.attributes {
                if self.description.attributes.get(name) != Some(value) {
                    self.element
                        .set_attribute(name, value)
                        .map_err(js_error_to_string)?;
                }
            }
            if self.description.text_content != next.text_content {
                self.element.set_text_content(next.text_content.as_deref());
            }
            self.description = next;
        }
        // Native range controls have a dirty value property after AT edits.
        if let Some(input) = self.element.dyn_ref::<HtmlInputElement>() {
            if let Some(value) = self.description.attributes.get("value") {
                if input.value() != *value {
                    input.set_value(value);
                }
            }
        }
        self.sync_rect(rect, hit_changed);
        Ok(())
    }

    fn sync_rect(&mut self, rect: [f64; 4], hit_changed: bool) {
        if self.rect != rect || hit_changed {
            // Fixed positioning is canvas-relative even for nested groups.
            // Avoid adding a parent's origin again on mobile or after a scroll.
            let [x, y, w, h] = rect;
            let pointer = if self.description.tag == "a"
                && self.description.attributes.contains_key("href")
                && !self
                    .description
                    .attributes
                    .contains_key("data-fission-covered")
            {
                "auto"
            } else {
                "none"
            };
            self.element.style().set_css_text(&format!(
                "position:fixed;left:{x:.3}px;top:{y:.3}px;width:{w:.3}px;height:{h:.3}px;display:block;box-sizing:border-box;pointer-events:{pointer};margin:0;padding:0;border:0;overflow:hidden;"
            ));
            self.rect = rect;
        }
    }
}

pub(super) struct Projection {
    canvas: HtmlCanvasElement,
    document: Document,
    overlay: WebLinkOverlay,
    root: HtmlElement,
    mounted: HashMap<Key, Mounted>,
    order: Vec<(Key, Option<WidgetId>)>,
    visible: HashSet<WidgetId>,
    config: WebNavigationConfig,
    strategy: Rc<Cell<ResolvedWebRouteStrategy>>,
}

impl Projection {
    pub fn new(
        overlay: WebLinkOverlay,
        canvas: HtmlCanvasElement,
        config: WebNavigationConfig,
        strategy: Rc<Cell<ResolvedWebRouteStrategy>>,
    ) -> Result<Self, String> {
        let document = canvas.owner_document().ok_or("canvas has no document")?;
        let root = document
            .create_element("div")
            .map_err(js_error_to_string)?
            .unchecked_into::<HtmlElement>();
        root.set_attribute("data-fission-controls", "")
            .map_err(js_error_to_string)?;
        overlay
            .root
            .append_child(&root)
            .map_err(js_error_to_string)?;
        Ok(Self {
            canvas,
            document,
            overlay,
            root,
            mounted: HashMap::new(),
            order: Vec::new(),
            visible: HashSet::new(),
            config,
            strategy,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        runtime: &Runtime,
        records: &[SemanticRecord],
        records_changed: bool,
        activations: &Rc<RefCell<VecDeque<WidgetId>>>,
        proxy: &EventLoopProxy<TestEvent>,
        ime: &WebIme,
    ) -> Result<(), String> {
        let viewport = layout.viewport_size;
        let strategy = self.strategy.get();
        self.overlay.sync(
            records,
            viewport,
            activations,
            proxy,
            |owner, link, fragments| {
                navigation::project_browser_href(&mut link.href, &self.config, strategy);
                fragments.retain(|b| link_is_exposed(ir, layout, runtime, owner, *b));
            },
        )?;
        let canvas_rect = self.canvas.get_bounding_client_rect();
        let sx = canvas_rect.width() / f64::from(viewport.width);
        let sy = canvas_rect.height() / f64::from(viewport.height);
        let focused = runtime.runtime_state.interaction.focused;
        let active = self.document.active_element();
        let was_proxy = active
            .as_ref()
            .is_some_and(|el| self.root.contains(Some(el)));
        let canvas_focused = active
            .as_ref()
            .is_some_and(|el| el.is_same_node(Some(&self.canvas)));
        let mut editor_owner = None;
        if let Some(record) = records.iter().find(|r| {
            Some(r.id) == focused && r.node.text_editable && !r.node.read_only && !r.node.disabled
        }) {
            if was_proxy || canvas_focused {
                ime.focus(record.node.masked);
            }
            if let Some(el) = self
                .document
                .active_element()
                .filter(|el| crate::web_ime::owns_editor(&self.canvas, el))
            {
                if el.get_attribute("data-fission-ime-owner").as_deref()
                    != Some(&record.node.widget_id)
                {
                    el.set_attribute("data-fission-ime-owner", &record.node.widget_id)
                        .map_err(js_error_to_string)?;
                }
                editor_owner = Some(record.id);
            }
        }

        let mut visible = HashSet::new();
        let mut parents = HashMap::new();
        let mut children = HashSet::new();
        let mut entries = Vec::new();
        let structured = records
            .iter()
            .filter_map(|record| record.node.text_range.map(|_| &record.node.widget_id))
            .collect::<HashSet<_>>();
        for record in records {
            if record.node.text_range.is_some() {
                continue;
            }
            let sem = &record.semantics;
            let parent = record.node.parent.as_deref().map(parse_widget_selector);
            let projected_parent = parent.and_then(|id| parents.get(&id).copied().flatten());
            parents.insert(record.id, projected_parent);
            if parent.is_some_and(|id| children.contains(&id)) {
                children.insert(record.id);
                continue;
            }
            if matches!(
                sem.role,
                Role::Table
                    | Role::TableRow
                    | Role::TableCell
                    | Role::ColumnHeader
                    | Role::RowHeader
            ) || (record.node.text_editable
                && record
                    .node
                    .children
                    .iter()
                    .any(|id| structured.contains(id)))
                || !should_expose_semantics(sem)
            {
                continue;
            }
            let Some(bounds) = record
                .node
                .visible_bounds
                .and_then(|b| clip(b, viewport.width, viewport.height))
            else {
                continue;
            };
            if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
                continue;
            }
            if matches!(
                sem.role,
                Role::Button
                    | Role::Checkbox
                    | Role::Radio
                    | Role::Switch
                    | Role::Tab
                    | Role::Slider
                    | Role::Link
                    | Role::TextInput
                    | Role::Input
                    | Role::Image
            ) || sem.hyperlink.is_some()
            {
                // A control's painted caption belongs to its name, not a second announcement.
                children.insert(record.id);
            }
            visible.insert(record.id);
            parents.insert(record.id, Some(record.id));
            entries.push((record, bounds, projected_parent));
        }

        // Relationships depend on what is visible. On a plain scroll, retain
        // names, roles and actions until either the IR or that set changes.
        let refresh = records_changed || visible != self.visible;
        let mut order = Vec::with_capacity(entries.len());
        let mut remounted = false;
        for (r, bounds, parent) in entries {
            let sem = &r.semantics;
            let fragments = if r.link_fragments.is_empty() {
                std::slice::from_ref(&bounds)
            } else {
                &r.link_fragments[..]
            };
            for (index, b) in fragments
                .iter()
                .filter_map(|b| clip(*b, viewport.width, viewport.height))
                .enumerate()
            {
                let key = (r.id, index);
                let rect = [
                    canvas_rect.left() + f64::from(b.x) * sx,
                    canvas_rect.top() + f64::from(b.y) * sy,
                    f64::from(b.width) * sx,
                    f64::from(b.height) * sy,
                ];
                // Links need fresh hit testing against overlays; ranges also
                // have a mutable native value that may have diverged.
                if !refresh && sem.hyperlink.is_none() && sem.role != Role::Slider {
                    if let Some(node) = self.mounted.get_mut(&key) {
                        if node.description.attributes.contains_key("inert")
                            == (editor_owner == Some(r.id))
                        {
                            node.sync_rect(rect, false);
                            order.push((key, parent));
                            continue;
                        }
                    }
                }
                let name = r.accessible_name.clone().or_else(|| {
                    if sem.label.as_deref().is_none_or(|s| s.trim().is_empty()) {
                        fallback_accessible_name(ir, r.id, sem)
                    } else {
                        None
                    }
                });
                let mut next = describe_semantics(r.id, sem, name.as_deref(), &visible);
                next.attributes
                    .insert("data-fission-proxy".into(), String::new());
                if next.intercept_click || sem.supports_text_editing() {
                    next.attributes
                        .insert("data-fission-activate".into(), String::new());
                }
                if let Some(href) = next.attributes.get_mut("href") {
                    navigation::project_browser_href(href, &self.config, strategy);
                    // A canvas popup can cover a link without being modal.
                    // Do not install a native click target through the popup.
                    if !link_is_exposed(ir, layout, runtime, r.id, b) {
                        next.attributes
                            .insert("data-fission-covered".into(), String::new());
                    }
                }
                if index > 0 {
                    next.attributes.remove("id");
                    next.attributes.insert("aria-hidden".into(), "true".into());
                    next.attributes.insert("tabindex".into(), "-1".into());
                }
                if editor_owner == Some(r.id) {
                    next.attributes.insert("aria-hidden".into(), "true".into());
                    next.attributes.insert("inert".into(), String::new());
                }
                if let Some(existing) = self.mounted.get(&key) {
                    if existing.description.tag != next.tag {
                        existing.element.remove();
                        self.mounted.remove(&key);
                    }
                }
                if let std::collections::hash_map::Entry::Vacant(slot) = self.mounted.entry(key) {
                    let element = self
                        .document
                        .create_element(next.tag)
                        .map_err(js_error_to_string)?
                        .unchecked_into::<HtmlElement>();
                    slot.insert(Mounted {
                        element,
                        rect: [f64::NAN; 4],
                        description: NodeDescription {
                            tag: next.tag,
                            attributes: Default::default(),
                            text_content: None,
                            intercept_click: false,
                        },
                    });
                    remounted = true;
                }
                if let Some(node) = self.mounted.get_mut(&key) {
                    node.sync(next, rect)?;
                }
                order.push((key, parent));
            }
        }
        self.visible = visible;
        if remounted || order != self.order {
            self.reconcile(&order)?;
            self.order = order;
        }

        // Do not steal focus from an embedding page, a browser dialog or
        // an active winit editor. Only mirror in-app keyboard/AT traversal.
        if (was_proxy || (canvas_focused && runtime.runtime_state.interaction.focus_visible))
            && editor_owner.is_none()
        {
            if let Some(mounted) = focused.and_then(|id| self.mounted.get(&(id, 0))) {
                if !mounted
                    .element
                    .is_same_node(active.as_ref().map(AsRef::as_ref))
                {
                    let options = web_sys::FocusOptions::new();
                    options.set_prevent_scroll(true);
                    mounted
                        .element
                        .focus_with_options(&options)
                        .map_err(js_error_to_string)?;
                }
            } else if was_proxy {
                let _ = self.canvas.focus();
            }
        }
        Ok(())
    }

    fn reconcile(&mut self, order: &[(Key, Option<WidgetId>)]) -> Result<(), String> {
        let keys = order.iter().map(|(key, _)| *key).collect::<HashSet<_>>();
        self.mounted.retain(|key, mounted| {
            if !keys.contains(key) {
                mounted.element.remove();
                return false;
            }
            true
        });
        // Insert only when sibling order or parent actually changed. Re-appending
        // a focused node between pointerdown and pointerup loses native clicks.
        let mut previous: HashMap<Option<WidgetId>, &HtmlElement> = HashMap::new();
        for (key, parent) in order {
            let group = parent
                .and_then(|id| self.mounted.get(&(id, 0)))
                .map(|m| &m.element)
                .unwrap_or(&self.root);
            let element = &self.mounted[key].element;
            let expected = match previous.insert(*parent, element) {
                Some(prev) => prev.next_element_sibling(),
                None => group.first_element_child(),
            };
            if !element.is_same_node(expected.as_ref().map(AsRef::as_ref)) {
                group
                    .insert_before(element, expected.as_ref().map(AsRef::as_ref))
                    .map_err(js_error_to_string)?;
            }
        }
        Ok(())
    }
}

fn clip(bounds: Bounds, width: f32, height: f32) -> Option<Bounds> {
    let x = bounds.x.max(0.0);
    let y = bounds.y.max(0.0);
    let width = (bounds.x + bounds.width).min(width) - x;
    let height = (bounds.y + bounds.height).min(height) - y;
    (width > 0.0 && height > 0.0).then_some(Bounds {
        x,
        y,
        width,
        height,
    })
}

fn link_is_exposed(
    ir: &CoreIR,
    layout: &LayoutSnapshot,
    runtime: &Runtime,
    id: WidgetId,
    b: Bounds,
) -> bool {
    let point = fission_render::LayoutPoint {
        x: b.x + b.width * 0.5,
        y: b.y + b.height * 0.5,
    };
    let state = &runtime.runtime_state;
    let Some(hit) =
        hit_test::hit_test_with_viewports(ir, layout, &state.scroll, &state.viewport, point)
    else {
        return true;
    };
    hit_test::is_descendant_or_self(ir, hit, id) || hit_test::is_descendant_or_self(ir, id, hit)
}
