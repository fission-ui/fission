//! Platform-independent DOM descriptions. The browser IME is the only editor;
//! inactive text fields are labelled semantic proxies, never additional inputs.
use std::collections::{BTreeMap, HashSet};

use fission_core::LinkTarget;
use fission_ir::{
    ActionTrigger, CoreIR, Op, PaintOp, Role, Semantics, TextFieldValidationState, WidgetId,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NodeDescription {
    pub tag: &'static str,
    pub attributes: BTreeMap<String, String>,
    pub text_content: Option<String>,
    pub intercept_click: bool,
}

pub(crate) fn describe_semantics(
    widget_id: WidgetId,
    semantics: &Semantics,
    fallback_name: Option<&str>,
    active_ids: &HashSet<WidgetId>,
) -> NodeDescription {
    let is_link = semantics.hyperlink.is_some();
    let default_action = semantics
        .actions
        .entries
        .iter()
        .any(|entry| entry.trigger == ActionTrigger::Default);
    let heading = site_heading_level(semantics.identifier.as_deref());
    let landmark = site_landmark(semantics.identifier.as_deref());
    let tag = if is_link {
        "a"
    } else if let Some(level) = heading {
        heading_tag(level)
    } else if let Some(landmark) = landmark {
        landmark.tag
    } else {
        match semantics.role {
            Role::Button | Role::Tab | Role::Link | Role::MenuItem => "button",
            Role::Generic if default_action => "button",
            Role::Text => "span",
            Role::Slider => "input",
            Role::List => "ul",
            Role::ListItem => "li",
            _ => "div",
        }
    };
    let mut attributes = BTreeMap::new();
    attributes.insert("data-fission-node".to_owned(), widget_id.to_string());
    attributes.insert("id".to_owned(), dom_id(widget_id));
    attributes.insert("data-fission-widget-id".to_owned(), widget_id.to_string());
    if let Some(identifier) = semantics.identifier.as_deref() {
        attributes.insert("data-fission-semantics".to_owned(), identifier.to_owned());
    }
    if let Some(landmark) = landmark {
        attributes.insert("role".to_owned(), landmark.role.to_owned());
    } else if let Some(role) = semantic_role_attribute(semantics, is_link && !semantics.disabled) {
        attributes.insert("role".to_owned(), role.to_owned());
    }
    if tag == "button" {
        attributes.insert("type".to_owned(), "button".to_owned());
    }

    let name = nonempty(semantics.label.as_deref()).or(fallback_name);
    let labelled_by = live_widget_ids(&semantics.labelled_by, active_ids);
    if labelled_by.is_empty() {
        match semantics.role {
            Role::Text if heading.is_none() => {}
            _ => {
                if let Some(name) = name {
                    attributes.insert("aria-label".to_owned(), name.to_owned());
                }
            }
        }
    } else {
        attributes.insert(
            "aria-labelledby".to_owned(),
            widget_ids_attribute(&labelled_by),
        );
    }

    insert_widget_relation(
        &mut attributes,
        "aria-describedby",
        &live_widget_ids(&semantics.described_by, active_ids),
    );
    insert_widget_relation(
        &mut attributes,
        "aria-controls",
        &live_widget_ids(&semantics.controls, active_ids),
    );
    if let Some(active) = semantics
        .active_descendant
        .filter(|active| active_ids.contains(active))
    {
        attributes.insert("aria-activedescendant".to_owned(), dom_id(active));
    }
    // Radio provides checked directly. SegmentedControl and custom radio
    // regions use selected, as in the Static site and SSR radio renderer.
    let (checked, selected) = match semantics.role {
        Role::Radio => (semantics.checked.or(semantics.selected), None),
        _ => (semantics.checked, semantics.selected),
    };
    if let Some(checked) = checked {
        attributes.insert("aria-checked".to_owned(), checked.to_string());
    }
    if let Some(selected) = selected {
        attributes.insert("aria-selected".to_owned(), selected.to_string());
    }
    if let Some(expanded) = semantics.expanded {
        attributes.insert("aria-expanded".to_owned(), expanded.to_string());
    }
    if let Some(current) = semantics.current_item {
        attributes.insert(
            "aria-current".to_owned(),
            current.as_aria_value().to_owned(),
        );
    }
    if semantics.disabled {
        attributes.insert("aria-disabled".to_owned(), "true".to_owned());
    }
    if semantics.disabled && matches!(tag, "button" | "input") {
        attributes.insert("disabled".to_owned(), String::new());
    }
    if semantics.read_only {
        attributes.insert("aria-readonly".to_owned(), "true".to_owned());
    }
    if semantics.required {
        attributes.insert("aria-required".to_owned(), "true".to_owned());
    }
    if semantics.validation_state == TextFieldValidationState::Invalid {
        attributes.insert("aria-invalid".to_owned(), "true".to_owned());
    }
    if let Some(message) = nonempty(semantics.validation_message.as_deref()) {
        attributes.insert("aria-description".to_owned(), message.to_owned());
    }
    if semantics.busy {
        attributes.insert("aria-busy".to_owned(), "true".to_owned());
    }
    if semantics.modal {
        attributes.insert("aria-modal".to_owned(), "true".to_owned());
    }
    if let Some(popup) = semantics.has_popup {
        attributes.insert("aria-haspopup".to_owned(), popup_name(popup).to_owned());
    }
    if let Some(orientation) = semantics.orientation {
        attributes.insert(
            "aria-orientation".to_owned(),
            match orientation {
                fission_ir::SemanticOrientation::Horizontal => "horizontal",
                fission_ir::SemanticOrientation::Vertical => "vertical",
            }
            .to_owned(),
        );
    }
    if let Some(minimum) = semantics.min_value.filter(|value| value.is_finite()) {
        attributes.insert("aria-valuemin".to_owned(), minimum.to_string());
        if tag == "input" {
            attributes.insert("min".to_owned(), minimum.to_string());
        }
    }
    if let Some(maximum) = semantics.max_value.filter(|value| value.is_finite()) {
        attributes.insert("aria-valuemax".to_owned(), maximum.to_string());
        if tag == "input" {
            attributes.insert("max".to_owned(), maximum.to_string());
        }
    }
    if let Some(current) = semantics.current_value.filter(|value| value.is_finite()) {
        attributes.insert("aria-valuenow".to_owned(), current.to_string());
        if tag == "input" {
            attributes.insert("value".to_owned(), current.to_string());
        }
    }
    if tag == "input" {
        attributes.insert("type".to_owned(), "range".to_owned());
        let step = semantics
            .step_value
            .filter(|value| value.is_finite() && *value > 0.0);
        attributes.insert(
            "step".to_owned(),
            step.map_or_else(|| "any".into(), |v| v.to_string()),
        );
    }
    if semantics.multiline && semantics.supports_text_editing() {
        attributes.insert("aria-multiline".to_owned(), "true".to_owned());
    }
    if semantics.is_sequentially_focusable() && !semantics.disabled {
        attributes.insert("tabindex".to_owned(), "0".to_owned());
    } else if semantics.focusable || matches!(tag, "button" | "a" | "input") {
        attributes.insert("tabindex".to_owned(), "-1".to_owned());
    }
    if let Some(focus_index) = semantics.focus_index {
        attributes.insert(
            "data-fission-focus-index".to_owned(),
            focus_index.to_string(),
        );
    }
    if semantics.is_focus_barrier {
        attributes.insert("data-fission-focus-barrier".to_owned(), "true".to_owned());
    }
    if semantics.role == Role::Status {
        attributes.insert("aria-live".to_owned(), "polite".to_owned());
        attributes.insert("aria-atomic".to_owned(), "true".to_owned());
    } else if semantics.role == Role::Alert {
        attributes.insert("aria-live".to_owned(), "assertive".to_owned());
        attributes.insert("aria-atomic".to_owned(), "true".to_owned());
    }
    if is_link && !semantics.disabled {
        add_link_attributes(&mut attributes, semantics);
    }

    let text_content = if semantics.masked {
        None
    } else if semantics.role == Role::Text {
        nonempty(semantics.label.as_deref())
            .or_else(|| nonempty(semantics.value.as_deref()))
            .or(fallback_name)
            .map(str::to_owned)
    } else if semantics.supports_text_editing() {
        semantics.value.clone()
    } else {
        None
    };
    let intercept_click = !semantics.disabled
        && match semantics.hyperlink.as_ref() {
            Some(link) => {
                matches!(link.target, LinkTarget::Current)
                    && link.download.is_none()
                    && semantics.popover_target.is_none()
            }
            None => default_action,
        };
    NodeDescription {
        tag,
        attributes,
        text_content,
        intercept_click,
    }
}

fn semantic_role_attribute(semantics: &Semantics, has_hyperlink: bool) -> Option<&'static str> {
    match semantics.role {
        Role::TextInput | Role::Input => Some("textbox"),
        Role::SpinButton => Some("spinbutton"),
        Role::Checkbox => Some("checkbox"),
        Role::Radio => Some("radio"),
        Role::Image => Some("img"),
        Role::RowHeader => Some("rowheader"),
        Role::Video => Some("group"),
        Role::Link if !has_hyperlink => Some("link"),
        Role::MenuItem => Some("menuitem"),
        Role::Switch => Some("switch"),
        Role::Dialog => Some("dialog"),
        Role::Menu => Some("menu"),
        Role::ListBox => Some("listbox"),
        Role::Option => Some("option"),
        Role::ComboBox => Some("combobox"),
        Role::TabList => Some("tablist"),
        Role::Tab => Some("tab"),
        Role::TabPanel => Some("tabpanel"),
        Role::Alert => Some("alert"),
        Role::Group => Some("group"),
        Role::Separator => Some("separator"),
        Role::Tree => Some("tree"),
        Role::TreeItem => Some("treeitem"),
        Role::Toolbar => Some("toolbar"),
        Role::RadioGroup => Some("radiogroup"),
        Role::Table => Some("table"),
        Role::TableRow => Some("row"),
        Role::TableCell => Some("cell"),
        Role::ColumnHeader => Some("columnheader"),
        Role::ProgressBar => Some("progressbar"),
        Role::Tooltip => Some("tooltip"),
        Role::Status => Some("status"),
        _ => None,
    }
}

fn site_heading_level(identifier: Option<&str>) -> Option<u8> {
    let value = identifier?.strip_prefix("site-heading-")?;
    let (level, suffix) = value.split_once(':')?;
    if suffix.is_empty() {
        return None;
    }
    match level.parse::<u8>().ok()? {
        level @ 1..=6 => Some(level),
        _ => None,
    }
}

fn heading_tag(level: u8) -> &'static str {
    match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        6 => "h6",
        _ => "div",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Landmark {
    tag: &'static str,
    role: &'static str,
}

fn site_landmark(identifier: Option<&str>) -> Option<Landmark> {
    let suffix = identifier?.strip_prefix("site-landmark-")?;
    let suffix = suffix.split(':').next()?;
    let landmark = match suffix {
        "banner" => Landmark {
            tag: "header",
            role: "banner",
        },
        "main" => Landmark {
            tag: "main",
            role: "main",
        },
        "navigation" => Landmark {
            tag: "nav",
            role: "navigation",
        },
        "complementary" => Landmark {
            tag: "aside",
            role: "complementary",
        },
        "contentinfo" => Landmark {
            tag: "footer",
            role: "contentinfo",
        },
        "search" => Landmark {
            tag: "div",
            role: "search",
        },
        "form" => Landmark {
            tag: "div",
            role: "form",
        },
        "region" => Landmark {
            tag: "section",
            role: "region",
        },
        _ => return None,
    };
    Some(landmark)
}

fn popup_name(popup: fission_ir::PopupKind) -> &'static str {
    match popup {
        fission_ir::PopupKind::Menu => "menu",
        fission_ir::PopupKind::ListBox => "listbox",
        fission_ir::PopupKind::Tree => "tree",
        fission_ir::PopupKind::Grid => "grid",
        fission_ir::PopupKind::Dialog => "dialog",
    }
}

pub(crate) fn dom_id(widget_id: WidgetId) -> String {
    format!("fission-sem-{:032x}", widget_id.as_u128())
}

fn widget_ids_attribute(ids: &[WidgetId]) -> String {
    ids.iter()
        .map(|widget_id| dom_id(*widget_id))
        .collect::<Vec<_>>()
        .join(" ")
}

fn live_widget_ids(ids: &[WidgetId], active_ids: &HashSet<WidgetId>) -> Vec<WidgetId> {
    ids.iter()
        .copied()
        .filter(|widget_id| active_ids.contains(widget_id))
        .collect()
}

fn insert_widget_relation(attributes: &mut BTreeMap<String, String>, name: &str, ids: &[WidgetId]) {
    if !ids.is_empty() {
        attributes.insert(name.to_owned(), widget_ids_attribute(ids));
    }
}

fn add_link_attributes(attributes: &mut BTreeMap<String, String>, semantics: &Semantics) {
    if semantics.disabled {
        return;
    }
    let Some(link) = semantics.hyperlink.as_ref() else {
        return;
    };
    attributes.insert("href".to_owned(), link.href.clone());
    attributes.insert("target".to_owned(), link.target.as_html_target().to_owned());
    if let Some(rel) = link.rel.as_deref() {
        attributes.insert("rel".to_owned(), rel.to_owned());
    } else if matches!(link.target, LinkTarget::NewWindow) {
        attributes.insert("rel".to_owned(), "noopener noreferrer".to_owned());
    }
    if let Some(download) = link.download.as_deref() {
        attributes.insert("download".to_owned(), download.to_owned());
    }
    if let Some(popover) = semantics.popover_target.as_ref() {
        attributes.insert("popovertarget".to_owned(), popover.id.clone());
        attributes.insert(
            "popovertargetaction".to_owned(),
            popover.action.as_html_action().to_owned(),
        );
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.trim().is_empty())
}

pub(crate) fn should_expose_semantics(semantics: &Semantics) -> bool {
    semantics.role != Role::Generic
        || semantics.label.is_some()
        || semantics.identifier.is_some()
        || semantics.value.is_some()
        || semantics.focusable
        || semantics.text_editable
        || semantics.checked.is_some()
        || semantics.selected.is_some()
        || semantics.expanded.is_some()
        || semantics.has_popup.is_some()
        || semantics.orientation.is_some()
        || semantics.modal
        || semantics.busy
        || semantics.required
        || semantics.validation_state == TextFieldValidationState::Invalid
        || semantics.validation_message.is_some()
        || semantics.current_value.is_some()
        || semantics.scrollable_x
        || semantics.scrollable_y
        || !semantics.controls.is_empty()
        || !semantics.labelled_by.is_empty()
        || !semantics.described_by.is_empty()
        || semantics.active_descendant.is_some()
        || semantics.hyperlink.is_some()
        || !semantics.actions.entries.is_empty()
}

pub(crate) fn fallback_accessible_name(
    ir: &CoreIR,
    widget_id: WidgetId,
    semantics: &Semantics,
) -> Option<String> {
    let role_has_content_name = matches!(
        semantics.role,
        Role::Button
            | Role::Link
            | Role::MenuItem
            | Role::Image
            | Role::Video
            | Role::Checkbox
            | Role::Radio
            | Role::Switch
            | Role::Slider
            | Role::Option
            | Role::ComboBox
            | Role::Tab
            | Role::Text
    );
    let identified_section = semantics.identifier.as_deref().is_some_and(|identifier| {
        site_heading_level(Some(identifier)).is_some() || site_landmark(Some(identifier)).is_some()
    });
    if semantics.masked
        || semantics.supports_text_editing()
        || (!role_has_content_name && !identified_section)
    {
        return None;
    }
    let mut text = String::new();
    collect_descendant_text(ir, widget_id, &mut text);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn collect_descendant_text(ir: &CoreIR, widget_id: WidgetId, out: &mut String) {
    let mut pending = vec![widget_id];
    while let Some(id) = pending.pop() {
        let Some(node) = ir.nodes.get(&id) else {
            continue;
        };
        match &node.op {
            Op::Semantics(sem) if sem.masked || sem.supports_text_editing() => {}
            Op::Structural(fission_ir::StructuralOp::InteractionInert { .. }) => {}
            Op::Paint(PaintOp::DrawText { text, .. }) => append_text(out, text),
            Op::Paint(PaintOp::DrawRichText { runs, .. }) => {
                let text = runs.iter().map(|run| run.text.as_str()).collect::<String>();
                append_text(out, &text);
            }
            _ => pending.extend(node.children.iter().rev().copied()),
        }
    }
}

fn append_text(out: &mut String, text: &str) {
    if !text.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use super::{describe_semantics, live_widget_ids, semantic_role_attribute};
    use fission_ir::{
        ActionEntry, ActionSet, ActionTrigger, Role, Semantics, TextInputType, WidgetId,
    };
    use std::collections::HashSet;

    #[test]
    fn only_meaningful_nodes_get_names_from_painted_content() {
        use fission_core::authoring::{lower_widget, LoweringContext};
        let env = fission_core::Env::default();
        let state = fission_core::RuntimeState::default();
        let mut cx = LoweringContext::new(&env, &state, None, None);
        let id = lower_widget(&fission_core::ui::Text::new("Continue").into(), &mut cx);
        cx.set_root(id);
        let ir = cx.into_ir();
        let mut semantics = Semantics::default();
        assert!(!super::should_expose_semantics(&semantics));
        semantics.role = Role::Button;
        assert!(super::should_expose_semantics(&semantics));
        assert_eq!(
            super::fallback_accessible_name(&ir, id, &semantics).as_deref(),
            Some("Continue")
        );
        semantics.masked = true;
        assert_eq!(super::fallback_accessible_name(&ir, id, &semantics), None);
    }

    #[test]
    fn radio_selection_exposes_checked_without_changing_tab_selection() {
        let project = |role, checked, selected| {
            let semantics = Semantics {
                role,
                checked,
                selected,
                ..Semantics::default()
            };
            describe_semantics(WidgetId::from_u128(1), &semantics, None, &HashSet::new()).attributes
        };
        for selected in [true, false] {
            let radio = project(Role::Radio, None, Some(selected));
            assert_eq!(radio["role"], "radio");
            assert_eq!(radio["aria-checked"], selected.to_string());
            assert!(!radio.contains_key("aria-selected"));
        }
        let explicit = project(Role::Radio, Some(false), Some(true));
        assert_eq!(explicit["aria-checked"], "false");
        let tab = project(Role::Tab, None, Some(true));
        assert_eq!(tab["aria-selected"], "true");
        assert!(!tab.contains_key("aria-checked"));
    }

    #[test]
    fn role_link_without_href_uses_keyboard_activatable_button() {
        let semantics = Semantics {
            role: Role::Link,
            ..Semantics::default()
        };

        assert_eq!(
            describe_semantics(WidgetId::from_u128(1), &semantics, None, &HashSet::new()).tag,
            "button"
        );
        assert_eq!(semantic_role_attribute(&semantics, false), Some("link"));
    }

    #[test]
    fn action_button_is_non_submitting_and_dispatches_default() {
        let widget_id = WidgetId::from_u128(5);
        let semantics = Semantics {
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::Default,
                    action_id: 9,
                    payload_data: None,
                }],
            },
            ..Semantics::default()
        };
        let description = describe_semantics(
            widget_id,
            &semantics,
            Some("Open details"),
            &HashSet::from([widget_id]),
        );

        assert_eq!(description.tag, "button");
        assert_eq!(
            description.attributes.get("type").map(String::as_str),
            Some("button")
        );
        assert!(description.intercept_click);
        assert_eq!(description.attributes["aria-label"], "Open details");
    }

    #[test]
    fn masked_field_does_not_create_a_second_editor_or_copy_secrets() {
        let semantics = Semantics {
            role: Role::TextInput,
            text_input_type: TextInputType::Multiline,
            multiline: true,
            masked: true,
            value: Some("private value".into()),
            ..Semantics::default()
        };

        let description =
            describe_semantics(WidgetId::from_u128(1), &semantics, None, &HashSet::new());
        assert_eq!(description.tag, "div");
        assert_eq!(description.attributes["role"], "textbox");
        assert!(!description.attributes.contains_key("value"));
        assert!(description.text_content.is_none());
    }

    #[test]
    fn relationships_include_only_active_semantic_nodes() {
        let active = WidgetId::from_u128(2);
        let stale = WidgetId::from_u128(3);
        let active_ids = HashSet::from([active]);

        assert_eq!(live_widget_ids(&[active, stale], &active_ids), vec![active]);
    }
}
