use super::*;

impl HtmlRenderer<'_> {
    pub(super) fn render_semantics(&mut self, node: &CoreNode) -> Result<String> {
        let Op::Semantics(semantics) = &node.op else {
            unreachable!();
        };
        if let Some(hyperlink) = semantics.hyperlink.as_ref() {
            let (class, mut attrs) = self.hyperlink_attrs(
                hyperlink,
                semantics.identifier.as_deref(),
                semantics.current_item.is_none(),
            );
            if let Some(popover) = semantics.popover_target.as_ref() {
                attrs.push_str(&format!(
                    " popovertarget=\"{}\" popovertargetaction=\"{}\"",
                    escape_attr(&popover.id),
                    popover.action.as_html_action(),
                ));
            }
            attrs.push_str(&semantic_html_attrs(self.ir, node.id, semantics));
            let children = self.render_children(&node.children, &HashSet::new())?;
            let extra = self.site_class(node.id);
            return Ok(format!(
                "<a class=\"fission-site-node {class}{extra}\"{attrs} data-fission-node=\"{}\">{children}</a>",
                node.id
            ));
        }
        if let Some(identifier) = semantics.identifier.as_deref() {
            if identifier.starts_with("site-disclosure:") {
                let children = self.render_semantic_payload_children(node)?;
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<details class=\"fission-site-node fission-site-semantics fission-site-disclosure{extra}\" data-fission-semantics=\"{}\" data-fission-node=\"{}\">{children}</details>",
                    escape_attr(identifier),
                    node.id,
                ));
            }
            if let Some(name) = identifier.strip_prefix("site-disclosure-summary:") {
                let disclosure = format!("site-disclosure:{name}");
                if self.has_ancestor_semantic_identifier(node, &disclosure) {
                    let children = self.render_semantic_payload_children(node)?;
                    let extra = self.site_class(node.id);
                    return Ok(format!(
                        "<summary class=\"fission-site-node fission-site-semantics fission-site-disclosure-summary{extra}\" data-fission-semantics=\"{}\" data-fission-node=\"{}\">{children}</summary>",
                        escape_attr(identifier),
                        node.id,
                    ));
                }
            }
            if let Some(target) = identifier.strip_prefix("site-route:") {
                return self.render_semantic_link(
                    node,
                    target,
                    semantics.label.as_deref(),
                    "fission-site-route-link",
                );
            }
            if let Some(target) = identifier.strip_prefix("site-link:") {
                return self.render_semantic_link(
                    node,
                    target,
                    semantics.label.as_deref(),
                    "fission-site-general-link",
                );
            }
            if let Some(anchor) = identifier.strip_prefix("site-heading:") {
                return self.render_semantic_link(
                    node,
                    &format!("#{anchor}"),
                    semantics.label.as_deref(),
                    "fission-site-heading-link",
                );
            }
            if let Some(target) = identifier.strip_prefix("markdown-link:") {
                if self.subtree_has_rich_text_annotation(node, identifier) {
                    return self.render_children(&node.children, &HashSet::new());
                }
                return self.render_semantic_link(
                    node,
                    target,
                    semantics.label.as_deref(),
                    "fission-site-markdown-link",
                );
            }
            if identifier == "site-theme-toggle" {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let label = semantics.label.as_deref().unwrap_or("Toggle color theme");
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<button class=\"fission-site-node fission-site-theme-toggle{extra}\" type=\"button\" aria-label=\"{}\" data-fission-theme-toggle data-fission-node=\"{}\">{children}</button>",
                    escape_attr(label),
                    node.id,
                ));
            }
            if identifier == "site-locale-switcher" {
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<label class=\"fission-site-locale-switcher{extra}\" aria-label=\"Language\"><select data-fission-locale-switcher data-fission-node=\"{}\"><option value=\"en\">English</option><option value=\"es\">Español</option></select></label>",
                    node.id
                ));
            }
            if identifier == "site-search-trigger" {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<button class=\"fission-site-node fission-site-search-trigger{extra}\" type=\"button\" aria-label=\"Search this site\" data-fission-search-trigger data-fission-node=\"{}\">{children}</button>",
                    node.id
                ));
            }
            if identifier == "site-sidebar-toggle" {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let label = semantics
                    .label
                    .as_deref()
                    .unwrap_or("Open documentation navigation");
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<button class=\"fission-site-node fission-site-sidebar-toggle{extra}\" type=\"button\" aria-label=\"{}\" aria-expanded=\"false\" data-fission-sidebar-toggle data-fission-node=\"{}\">{children}</button>",
                    escape_attr(label),
                    node.id
                ));
            }
            if let Some(action) = identifier.strip_prefix("site-client-action:") {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let mut attrs = format!(
                    " data-fission-client-action=\"{}\" data-fission-semantics=\"{}\"",
                    escape_attr(action),
                    escape_attr(identifier)
                );
                if let Some(value) = semantics.label.as_deref() {
                    attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(value)));
                }
                if semantics.disabled {
                    attrs.push_str(" disabled");
                }
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<button class=\"fission-site-node fission-site-semantics fission-site-client-action{extra}\" type=\"button\"{attrs} data-fission-node=\"{}\">{children}</button>",
                    node.id
                ));
            }
            if identifier == "markdown-table" {
                return self.render_markdown_table(node);
            }
            if let Some(row_kind) = identifier.strip_prefix("markdown-table-row:") {
                return self.render_markdown_table_row(node, row_kind);
            }
            if let Some(cell_kind) = identifier.strip_prefix("markdown-table-cell:") {
                return self.render_markdown_table_cell(node, cell_kind);
            }
            if let Some(language) = identifier.strip_prefix("markdown-code-block:") {
                return self.render_markdown_code_block(node, language, semantics.value.as_deref());
            }
            if identifier == "site-form" || identifier.starts_with("site-form:") {
                return self.render_static_form(node, identifier, semantics);
            }
            if identifier.starts_with("site-") {
                return self.render_site_semantic_wrapper(
                    node,
                    identifier,
                    semantics.label.as_deref(),
                );
            }
        }
        if is_native_control_semantics(semantics) {
            return self.render_native_control_semantics(node, semantics);
        }
        if let Some(html) = self.render_server_action_semantics(node, semantics)? {
            return Ok(html);
        }
        if let Some(html) = self.render_browser_action_semantics(node, semantics)? {
            return Ok(html);
        }
        let tag = match semantics.role {
            Role::Button => "button",
            Role::Link => "a",
            Role::MenuItem => "button",
            Role::Option | Role::Tab => "button",
            Role::Image => "figure",
            Role::Video => "div",
            Role::List => "ul",
            Role::ListItem => "li",
            Role::Dialog if self.options.browser_action_bindings && semantics.modal => "dialog",
            Role::Dialog | Role::TabPanel => "section",
            Role::Text
            | Role::Generic
            | Role::Menu
            | Role::ListBox
            | Role::ComboBox
            | Role::TabList
            | Role::Alert
            | Role::Group
            | Role::Separator
            | Role::Tree
            | Role::TreeItem
            | Role::Toolbar
            | Role::RadioGroup
            | Role::Table
            | Role::TableRow
            | Role::TableCell
            | Role::ColumnHeader
            | Role::RowHeader
            | Role::ProgressBar
            | Role::Tooltip
            | Role::Status
            | Role::SpinButton => "div",
            Role::TextInput
            | Role::Checkbox
            | Role::Radio
            | Role::Switch
            | Role::Slider
            | Role::Input => {
                unreachable!("interactive controls are rendered before generic semantics")
            }
        };
        let tag = semantics
            .identifier
            .as_deref()
            .and_then(markdown_heading_tag)
            .unwrap_or(tag);
        let mut attrs = semantic_html_attrs(self.ir, node.id, semantics);
        if let Some(role) = semantic_html_role(semantics.role) {
            attrs.push_str(&format!(" role=\"{role}\""));
        }
        if tag == "button" {
            attrs.push_str(" type=\"button\" disabled");
        }
        if tag == "ul" {
            if let Some(html) = self.render_transparent_list_layout(node, &attrs)? {
                return Ok(html);
            }
        }
        if is_named_combobox_form_control(semantics) && !semantics.form_select_options.is_empty() {
            let mut native_semantics = semantics.clone();
            native_semantics.expanded = None;
            native_semantics.has_popup = None;
            native_semantics.controls.clear();
            native_semantics.active_descendant = None;
            let mut attrs = self.native_control_attrs(node, &native_semantics, None);
            if native_semantics.required {
                attrs.push_str(" required");
            }
            let mut options = String::new();
            let selected_value = semantics.form_value.as_deref();
            let selected_value_is_present = selected_value.is_some_and(|selected| {
                semantics
                    .form_select_options
                    .iter()
                    .any(|option| option.value == selected)
            });
            if !selected_value_is_present {
                options.push_str(&format!(
                    "<option value=\"\" selected disabled>{}</option>",
                    escape_text(semantics.value.as_deref().unwrap_or_default()),
                ));
            }
            for option in &semantics.form_select_options {
                let selected = (selected_value == Some(option.value.as_str()))
                    .then_some(" selected")
                    .unwrap_or_default();
                let disabled = option.disabled.then_some(" disabled").unwrap_or_default();
                options.push_str(&format!(
                    "<option value=\"{}\"{selected}{disabled}>{}</option>",
                    escape_attr(&option.value),
                    escape_text(&option.label),
                ));
            }
            let extra = self.site_class(node.id);
            return Ok(format!(
                "<select class=\"fission-site-node fission-site-input{extra}\"{attrs}>{options}</select>"
            ));
        }
        let mut children = self.render_children(&node.children, &HashSet::new())?;
        if is_named_combobox_form_control(semantics) && !semantics.disabled {
            if let (Some(name), Some(value)) = (
                semantics.text_field_name.as_deref(),
                semantics.form_value.as_deref(),
            ) {
                let form = semantics
                    .text_form_id
                    .as_deref()
                    .map(|form_id| format!(" form=\"{}\"", escape_attr(form_id)))
                    .unwrap_or_default();
                children.push_str(&format!(
                    "<input type=\"hidden\" name=\"{}\" value=\"{}\"{form}>",
                    escape_attr(name),
                    escape_attr(value),
                ));
            }
        }
        let extra = self.site_class(node.id);
        Ok(format!(
            "<{tag} class=\"fission-site-node fission-site-semantics{extra}\"{attrs} data-fission-node=\"{}\">{children}</{tag}>",
            node.id
        ))
    }

    fn render_transparent_list_layout(
        &mut self,
        node: &CoreNode,
        attrs: &str,
    ) -> Result<Option<String>> {
        let [layout_id] = node.children.as_slice() else {
            return Ok(None);
        };
        let Some(layout_node) = self.ir.nodes.get(layout_id) else {
            return Ok(None);
        };
        let Op::Layout(layout) = &layout_node.op else {
            return Ok(None);
        };
        let Some((layout_class, style)) = self.transparent_list_layout_style(layout_node, layout)
        else {
            return Ok(None);
        };

        // Flex and grid nodes only arrange the list payload here. Apply their
        // presentation to the semantic element so <li> nodes remain direct
        // children of <ul>; semantic descendants still render normally.
        let class_name = format!("fission-site-node fission-site-semantics {layout_class}");
        self.render_element_with_attrs("ul", layout_node, node.id, &class_name, style, attrs)
            .map(Some)
    }

    // Named checkboxes use a native indicator instead of the retained paint
    // tree. Only its text is visible; the accessible name may be longer.
    fn checkbox_caption(&self, node: &CoreNode) -> Option<&str> {
        node.children.iter().find_map(|id| {
            let child = self.ir.nodes.get(id)?;
            match &child.op {
                Op::Paint(PaintOp::DrawText { text, .. }) => Some(text.as_str()),
                Op::Layout(_) => self.checkbox_caption(child),
                _ => None,
            }
        })
    }

    fn render_native_control_semantics(
        &mut self,
        node: &CoreNode,
        semantics: &Semantics,
    ) -> Result<String> {
        let placeholder = semantics
            .supports_text_editing()
            .then(|| text_input_placeholder(self.ir, node.id))
            .flatten();
        let mut attrs =
            self.native_control_attrs(node, semantics, placeholder.map(|(hint, _)| hint));
        if matches!(semantics.role, Role::Checkbox | Role::Radio | Role::Switch)
            && !semantics.disabled
        {
            self.push_browser_default_action_attrs(node, semantics, &mut attrs);
        }
        if self.options.browser_action_bindings
            && semantics.supports_text_editing()
            && !semantics.disabled
            && !semantics.read_only
            && semantics
                .actions
                .entries
                .iter()
                .any(|entry| entry.trigger == ActionTrigger::TextChanged)
        {
            attrs.push_str(&format!(
                " data-fission-browser-text-action=\"true\" data-fission-action-target=\"{}\"",
                node.id.as_u128()
            ));
        }
        if self.options.browser_action_bindings
            && semantics.role == Role::Slider
            && !semantics.disabled
            && semantics
                .actions
                .entries
                .iter()
                .any(|entry| entry.trigger == ActionTrigger::Change)
        {
            attrs.push_str(&format!(
                " data-fission-browser-range-action=\"true\" data-fission-action-target=\"{}\"",
                node.id.as_u128()
            ));
        }
        let label_text = semantics.label.as_deref().unwrap_or_default();
        let native_control_layout = if semantics.supports_text_editing() {
            self.native_text_control_layout_style(node)
        } else {
            String::new()
        };
        let external_validation = self.external_validation_message_id(semantics);
        let validation = if external_validation.is_some() {
            String::new()
        } else {
            semantics
                .validation_message
                .as_deref()
                .map(|message| {
                    format!(
                        "<span class=\"fission-site-control-validation\" id=\"{}\">{}</span>",
                        text_validation_message_id(node.id),
                        escape_text(message)
                    )
                })
                .unwrap_or_default()
        };
        if semantics.supports_text_editing() {
            let visible_label = if placeholder.is_some_and(|(_, is_fallback_name)| is_fallback_name)
            {
                String::new()
            } else {
                format!(
                    "<span class=\"fission-site-control-label\">{}</span>",
                    escape_text(label_text),
                )
            };
            if semantics.multiline {
                if self
                    .ir
                    .custom_render_objects
                    .get(&node.id)
                    .and_then(downcast_text_input_runtime_config)
                    .is_some_and(|config| config.submit_on_enter)
                {
                    attrs.push_str(" data-fission-submit-on-enter=\"true\"");
                }
                let value = semantics.value.as_deref().unwrap_or_default();
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<label class=\"fission-site-node fission-site-control\"{native_control_layout} data-fission-node=\"{}\">{visible_label}<textarea class=\"fission-site-input{extra}\"{attrs}>{}</textarea>{validation}</label>",
                    node.id,
                    escape_text(value)
                ));
            } else {
                attrs.push_str(&format!(
                    " type=\"{}\" value=\"{}\"",
                    html_text_input_type(semantics),
                    escape_attr(semantics.value.as_deref().unwrap_or_default())
                ));
                let extra = self.site_class(node.id);
                return Ok(format!(
                    "<label class=\"fission-site-node fission-site-control\"{native_control_layout} data-fission-node=\"{}\">{visible_label}<input class=\"fission-site-input{extra}\"{attrs}>{validation}</label>",
                    node.id
                ));
            }
        }
        // Native successful controls must own their visible state. A named
        // checkbox or radio can change locally before its form is submitted;
        // retaining the separately painted indicator would leave that visual
        // frozen at the server-rendered value. As with range controls, render
        // only the native control and its caption in this case.
        let native_form_checkable = matches!(semantics.role, Role::Checkbox | Role::Radio)
            && semantics.text_field_name.is_some();
        let children = if semantics.role == Role::Slider || native_form_checkable {
            String::new()
        } else {
            self.render_children(&node.children, &HashSet::new())?
        };
        let retained_checkable =
            matches!(semantics.role, Role::Checkbox | Role::Radio | Role::Switch)
                && !node.children.is_empty()
                && !native_form_checkable;
        let control_class = if retained_checkable {
            "fission-site-node fission-site-control fission-site-retained-control"
        } else {
            "fission-site-node fission-site-control"
        };
        let caption = if retained_checkable {
            None
        } else if native_form_checkable
            && semantics.role == Role::Checkbox
            && !node.children.is_empty()
        {
            self.checkbox_caption(node)
        } else {
            Some(label_text)
        };
        let visible_label = caption
            .map(|text| {
                format!(
                    "<span class=\"fission-site-control-label\">{}</span>",
                    escape_text(text)
                )
            })
            .unwrap_or_default();
        let retained_input_class = if retained_checkable {
            " fission-site-retained-control-input"
        } else {
            ""
        };
        match semantics.role {
            Role::Checkbox | Role::Switch => {
                if semantics.role == Role::Switch {
                    attrs.push_str(" role=\"switch\"");
                }
                if let Some(value) = semantics.form_value.as_deref() {
                    attrs.push_str(&format!(" value=\"{}\"", escape_attr(value)));
                }
                if semantics.checked.unwrap_or(false) {
                    attrs.push_str(" checked");
                }
                let extra = self.site_class(node.id);
                Ok(format!(
                    "<label class=\"{control_class}\" data-fission-node=\"{}\"><input class=\"fission-site-checkbox{retained_input_class}{extra}\" type=\"checkbox\"{attrs}>{visible_label}{children}</label>",
                    node.id,
                ))
            }
            Role::Radio => {
                if semantics.checked.or(semantics.selected).unwrap_or(false) {
                    attrs.push_str(" checked");
                }

                let extra = self.site_class(node.id);
                Ok(format!(
                    "<label class=\"{control_class}\" data-fission-node=\"{}\"><input class=\"fission-site-radio{retained_input_class}{extra}\" type=\"radio\"{attrs}>{visible_label}{children}</label>",
                    node.id,
                ))
            }
            Role::Slider => {
                if let Some(value) = semantics.min_value {
                    attrs.push_str(&format!(" min=\"{}\"", px(value)));
                }
                if let Some(value) = semantics.max_value {
                    attrs.push_str(&format!(" max=\"{}\"", px(value)));
                }
                if let Some(value) = semantics.current_value {
                    attrs.push_str(&format!(" value=\"{}\"", px(value)));
                }
                if let Some(step) = semantics.step_value {
                    attrs.push_str(&format!(" step=\"{}\"", px(step)));
                } else {
                    attrs.push_str(" step=\"any\"");
                }
                let extra = self.site_class(node.id);
                Ok(format!(
                    "<label class=\"fission-site-node fission-site-control\" data-fission-node=\"{}\"><span class=\"fission-site-control-label\">{}</span><input class=\"fission-site-range{extra}\" type=\"range\"{attrs}>{children}</label>",
                    node.id,
                    escape_text(label_text)
                ))
            }
            _ => unreachable!("native control role checked by caller"),
        }
    }

    fn native_control_attrs(
        &self,
        node: &CoreNode,
        semantics: &Semantics,
        placeholder: Option<&str>,
    ) -> String {
        let mut attrs = semantic_html_attrs(self.ir, node.id, semantics);
        attrs.push_str(&format!(" data-fission-node=\"{}\"", node.id));
        if let Some(role) = semantic_html_role(semantics.role) {
            attrs.push_str(&format!(" role=\"{role}\""));
        }
        if let Some(name) = semantics
            .text_field_name
            .as_deref()
            .or(semantics.identifier.as_deref())
        {
            attrs.push_str(&format!(" name=\"{}\"", escape_attr(name)));
        }
        if semantics.disabled {
            attrs.push_str(" disabled");
        }
        if semantics.read_only {
            attrs.push_str(" readonly");
        }
        if semantics.autofocus {
            attrs.push_str(" autofocus");
        }
        if let Some(form_id) = semantics.text_form_id.as_deref() {
            attrs.push_str(&format!(" form=\"{}\"", escape_attr(form_id)));
        }
        if let Some(max_length) = semantics.max_length {
            attrs.push_str(&format!(" maxlength=\"{max_length}\""));
        }
        if semantics.supports_text_editing() {
            if let Some(placeholder) = placeholder {
                attrs.push_str(&format!(" placeholder=\"{}\"", escape_attr(placeholder)));
            }
            if semantics.required {
                attrs.push_str(" required");
            }
            if let Some(min_length) = semantics.min_length {
                attrs.push_str(&format!(" minlength=\"{min_length}\""));
            }
            if let Some(pattern) = semantics.validation_pattern.as_deref() {
                attrs.push_str(&format!(" pattern=\"{}\"", escape_attr(pattern)));
            }
            match semantics.validation_state {
                fission_ir::semantics::TextFieldValidationState::Unvalidated => {}
                fission_ir::semantics::TextFieldValidationState::Valid => {
                    attrs.push_str(" aria-invalid=\"false\"");
                }
                fission_ir::semantics::TextFieldValidationState::Invalid => {}
            }
            if semantics.validation_message.is_some() {
                let validation_id = self
                    .external_validation_message_id(semantics)
                    .unwrap_or_else(|| text_validation_message_id(node.id));
                attrs.push_str(&format!(" aria-errormessage=\"{}\"", validation_id));
            }
            attrs.push_str(&format!(
                " inputmode=\"{}\" enterkeyhint=\"{}\" autocapitalize=\"{}\" autocorrect=\"{}\" spellcheck=\"{}\"",
                html_text_input_mode(semantics),
                html_enter_key_hint(semantics.text_input_action),
                html_autocapitalize(semantics.text_capitalization),
                if semantics.autocorrect { "on" } else { "off" },
                if semantics.spell_check { "true" } else { "false" },
            ));
            if semantics.autofill_group.is_some() || !semantics.autofill_hints.is_empty() {
                attrs.push_str(&format!(
                    " autocomplete=\"{}\"",
                    escape_attr(&html_autocomplete(semantics))
                ));
            }
            if let Some(group) = semantics.autofill_group.as_deref() {
                attrs.push_str(&format!(
                    " data-fission-autofill-group=\"{}\"",
                    escape_attr(group)
                ));
            }
            if semantics.multiline {
                let wrap = match semantics.text_wrap_mode {
                    fission_ir::semantics::TextWrapMode::Soft => "soft",
                    fission_ir::semantics::TextWrapMode::Hard => "hard",
                    fission_ir::semantics::TextWrapMode::NoWrap => "off",
                };
                attrs.push_str(&format!(" wrap=\"{wrap}\""));
            }
        }
        attrs
    }

    fn native_text_control_layout_style(&self, node: &CoreNode) -> String {
        let mut pending = node.children.clone();
        let mut visited = HashSet::new();
        while let Some(node_id) = pending.pop() {
            if !visited.insert(node_id) {
                continue;
            }
            let Some(descendant) = self.ir.nodes.get(&node_id) else {
                continue;
            };
            if let Op::Layout(LayoutOp::Box {
                width,
                min_width,
                max_width,
                ..
            }) = &descendant.op
            {
                let mut style = Vec::new();
                push_optional_px(&mut style, "width", *width);
                push_optional_px(&mut style, "min-width", *min_width);
                push_optional_px(&mut style, "max-width", *max_width);
                if !style.is_empty() {
                    return format!(" style=\"{}\"", escape_attr(&style.join(";")));
                }
            }
            pending.extend(descendant.children.iter().copied().rev());
        }
        String::new()
    }

    fn external_validation_message_id(&self, semantics: &Semantics) -> Option<String> {
        let message = semantics.validation_message.as_deref()?;
        semantics.described_by.iter().rev().find_map(|id| {
            let node = self.ir.nodes.get(id)?;
            let Op::Semantics(description) = &node.op else {
                return None;
            };
            (description.label.as_deref() == Some(message)).then(|| semantic_dom_id(self.ir, *id))
        })
    }

    fn render_server_action_semantics(
        &mut self,
        node: &CoreNode,
        semantics: &fission_ir::Semantics,
    ) -> Result<Option<String>> {
        if semantics.text_form_id.is_some() && is_html_form_control(semantics) {
            return Ok(None);
        }
        let Some(action_path) = self.options.server_action_post_path.as_ref() else {
            return Ok(None);
        };
        let Some(action) = semantics
            .actions
            .entries
            .iter()
            .find(|entry| entry.trigger == ActionTrigger::Default)
        else {
            return Ok(None);
        };
        let Some(token) = self
            .options
            .server_action_tokens
            .get(&(node.id, action.action_id))
        else {
            return Ok(None);
        };
        let children = self.render_children(&node.children, &HashSet::new())?;
        let mut attrs = semantic_html_attrs(self.ir, node.id, semantics);
        attrs.push_str(&format!(" data-fission-node=\"{}\"", node.id));
        if let Some(role) = semantic_html_role(semantics.role) {
            attrs.push_str(&format!(" role=\"{role}\""));
        }
        let form_id = semantics
            .text_form_id
            .as_deref()
            .map(|form_id| format!(" id=\"{}\"", escape_attr(form_id)))
            .unwrap_or_default();
        let extra = self.site_class(node.id);
        Ok(Some(format!(
            "<form class=\"fission-site-node fission-server-action-form\" method=\"post\" action=\"{}\"{form_id} data-fission-node=\"{}\"><input type=\"hidden\" name=\"token\" value=\"{}\"><button class=\"fission-site-node fission-site-semantics fission-server-action{extra}\" type=\"submit\"{attrs}>{children}</button></form>",
            escape_attr(action_path),
            node.id,
            escape_attr(token),
        )))
    }

    fn render_browser_action_semantics(
        &mut self,
        node: &CoreNode,
        semantics: &fission_ir::Semantics,
    ) -> Result<Option<String>> {
        if !self.options.browser_action_bindings {
            return Ok(None);
        }
        let mut attrs = semantic_html_attrs(self.ir, node.id, semantics);
        attrs.push_str(&format!(" data-fission-node=\"{}\"", node.id));
        if let Some(role) = semantic_html_role(semantics.role) {
            attrs.push_str(&format!(" role=\"{role}\""));
        }
        if !self.push_browser_default_action_attrs(node, semantics, &mut attrs) {
            return Ok(None);
        }
        if semantics.role == Role::Button {
            if let Some(targets) = &mut self.text_targets {
                targets.insert(node.id);
            }
        }
        let children = self.render_children(&node.children, &HashSet::new())?;
        let extra = self.site_class(node.id);
        Ok(Some(format!(
            "<button class=\"fission-site-node fission-site-semantics fission-browser-action{extra}\" type=\"button\"{attrs}>{children}</button>"
        )))
    }

    fn push_browser_default_action_attrs(
        &self,
        node: &CoreNode,
        semantics: &Semantics,
        attrs: &mut String,
    ) -> bool {
        if !self.options.browser_action_bindings {
            return false;
        }
        let Some(action) = semantics
            .actions
            .entries
            .iter()
            .find(|entry| entry.trigger == ActionTrigger::Default)
        else {
            return false;
        };
        let Some(payload) = action.payload_data.as_ref() else {
            return false;
        };
        attrs.push_str(&format!(
            " data-fission-browser-action=\"true\" data-fission-action-id=\"{}\" data-fission-action-target=\"{}\" data-fission-action-payload=\"{}\"",
            action.action_id,
            node.id.as_u128(),
            hex_encode(payload)
        ));
        true
    }

    fn render_markdown_table(&mut self, node: &CoreNode) -> Result<String> {
        let mut header_rows = String::new();
        let mut body_rows = String::new();
        for child in self.semantic_payload_children(node) {
            let rendered = self.render_node(child)?;
            if self.semantic_identifier(child).is_some_and(|identifier| {
                identifier
                    .strip_prefix("markdown-table-row:")
                    .is_some_and(|kind| kind == "header")
            }) {
                header_rows.push_str(&rendered);
            } else {
                body_rows.push_str(&rendered);
            }
        }
        let header = (!header_rows.is_empty())
            .then(|| format!("<thead>{header_rows}</thead>"))
            .unwrap_or_default();
        let extra = self.site_class(node.id);
        Ok(format!(
            "<div class=\"fission-site-markdown-table-wrap{extra}\" data-fission-node=\"{}\"><table class=\"fission-site-markdown-table\">{header}<tbody>{body_rows}</tbody></table></div>",
            node.id
        ))
    }

    fn render_markdown_table_row(&mut self, node: &CoreNode, row_kind: &str) -> Result<String> {
        let children = self.render_semantic_payload_children(node)?;
        let class_name = if row_kind == "header" {
            "fission-site-markdown-table-row fission-site-markdown-table-head-row"
        } else {
            "fission-site-markdown-table-row"
        };
        let extra = self.site_class(node.id);
        Ok(format!(
            "<tr class=\"{class_name}{extra}\" data-fission-node=\"{}\">{children}</tr>",
            node.id
        ))
    }

    fn render_markdown_table_cell(&mut self, node: &CoreNode, cell_kind: &str) -> Result<String> {
        let mut parts = cell_kind.split(':');
        let kind = parts.next().unwrap_or("body");
        let align = parts.next().unwrap_or("none");
        let tag = if kind == "header" { "th" } else { "td" };
        let align_class = match align {
            "left" => " fission-site-markdown-align-left",
            "center" => " fission-site-markdown-align-center",
            "right" => " fission-site-markdown-align-right",
            _ => "",
        };
        let children = self.render_semantic_payload_children(node)?;
        let extra = self.site_class(node.id);
        Ok(format!(
            "<{tag} class=\"fission-site-markdown-table-cell{align_class}{extra}\" data-fission-node=\"{}\">{children}</{tag}>",
            node.id
        ))
    }

    fn render_markdown_code_block(
        &mut self,
        node: &CoreNode,
        language: &str,
        code: Option<&str>,
    ) -> Result<String> {
        self.has_code_blocks = true;
        let Some(code) = code else {
            return self.render_site_semantic_wrapper(node, "markdown-code-block", None);
        };
        let language = code_language_class(language);
        let class_attr = language
            .as_ref()
            .map(|language| format!(" class=\"language-{}\"", escape_attr(language)))
            .unwrap_or_default();
        let data_language = language
            .as_ref()
            .map(|language| format!(" data-fission-code-language=\"{}\"", escape_attr(language)))
            .unwrap_or_default();
        let extra = self.site_class(node.id);
        Ok(format!(
            "<pre class=\"fission-site-code-block{extra}\"{data_language} data-fission-node=\"{}\"><code{class_attr}>{}</code></pre>",
            node.id,
            escape_text(code)
        ))
    }

    pub(super) fn render_site_semantic_wrapper(
        &mut self,
        node: &CoreNode,
        identifier: &str,
        label: Option<&str>,
    ) -> Result<String> {
        let class_name = site_semantic_class(identifier);
        let mut attrs = format!(" data-fission-semantics=\"{}\"", escape_attr(identifier));
        if let Some(label) = label {
            attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(label)));
        }
        let (tag, anchor) = site_semantic_element(identifier);
        if let Some(anchor) = anchor {
            attrs.push_str(&format!(" id=\"{}\"", escape_attr(anchor)));
        }
        attrs.push_str(&site_semantic_data_attrs(identifier));
        // Heading content must remain phrasing content in HTML. Widget lowering commonly places a
        // transparent layout node between semantics and text; emitting that node would produce an
        // invalid `<h1><div>...</div></h1>` structure and hide the heading from some crawlers.
        let children = if is_site_heading_identifier(identifier) {
            self.render_semantic_payload_children(node)?
        } else {
            self.render_children(&node.children, &HashSet::new())?
        };
        let extra = self.site_class(node.id);
        Ok(format!(
            "<{tag} class=\"fission-site-node fission-site-semantics {class_name}{extra}\"{attrs} data-fission-node=\"{}\">{children}</{tag}>",
            node.id,
        ))
    }

    fn render_semantic_payload_children(&mut self, node: &CoreNode) -> Result<String> {
        if let [child_id] = node.children.as_slice() {
            if let Some(child) = self.ir.nodes.get(child_id) {
                if let Op::Layout(LayoutOp::Responsive { query, cases }) = &child.op {
                    return self.render_responsive(child, *query, cases, "span");
                }
            }
        }
        let children = self.semantic_payload_children(node);
        self.render_children(&children, &HashSet::new())
    }

    fn semantic_payload_children(&self, node: &CoreNode) -> Vec<WidgetId> {
        if node.children.len() == 1 {
            if let Some(child) = self.ir.nodes.get(&node.children[0]) {
                match child.op {
                    Op::Layout(LayoutOp::Responsive { .. }) => {}
                    Op::Layout(_) | Op::Structural(_) => return child.children.clone(),
                    _ => {}
                }
            }
        }
        node.children.clone()
    }

    fn semantic_identifier(&self, node_id: WidgetId) -> Option<&str> {
        let node = self.ir.nodes.get(&node_id)?;
        let Op::Semantics(semantics) = &node.op else {
            return None;
        };
        semantics.identifier.as_deref()
    }

    pub(super) fn rich_text_annotations(&self, node_id: WidgetId) -> Option<&[RichTextAnnotation]> {
        self.ir
            .custom_render_objects
            .get(&node_id)?
            .downcast_ref::<Vec<RichTextAnnotation>>()
            .map(Vec::as_slice)
    }

    fn subtree_has_rich_text_annotation(&self, node: &CoreNode, identifier: &str) -> bool {
        let mut pending = node.children.clone();
        while let Some(node_id) = pending.pop() {
            let Some(descendant) = self.ir.nodes.get(&node_id) else {
                continue;
            };
            if matches!(descendant.op, Op::Paint(PaintOp::DrawRichText { .. }))
                && self
                    .rich_text_annotations(node_id)
                    .is_some_and(|annotations| {
                        annotations.iter().any(|annotation| {
                            annotation.semantics_identifier.as_deref() == Some(identifier)
                        })
                    })
            {
                return true;
            }
            pending.extend(descendant.children.iter().copied());
        }
        false
    }

    fn render_semantic_link(
        &mut self,
        node: &CoreNode,
        target: &str,
        label: Option<&str>,
        link_class: &str,
    ) -> Result<String> {
        let mut attrs = self.link_destination_attrs(target);
        if let Some(label) = label {
            attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(label)));
        }
        let children = self.render_children(&node.children, &HashSet::new())?;
        let extra = self.site_class(node.id);
        Ok(format!(
            "<a class=\"fission-site-node fission-site-link {link_class}{extra}\"{attrs} data-fission-node=\"{}\">{children}</a>",
            node.id
        ))
    }

    pub(super) fn link_destination_attrs(&self, target: &str) -> String {
        let mut attrs = format!(" href=\"{}\"", escape_attr(&self.resolve_link_href(target)));
        if is_external_web_link(target) {
            attrs.push_str(" rel=\"noopener noreferrer\"");
        }
        self.push_route_attrs(&mut attrs, target, true);
        attrs
    }

    fn push_route_attrs(&self, attrs: &mut String, target: &str, infer_current: bool) {
        attrs.push_str(&format!(
            " data-fission-current-route=\"{}\"",
            escape_attr(&self.options.current_route_path)
        ));
        if infer_current && site_link_is_current_page(target, &self.options.current_route_path) {
            attrs.push_str(" aria-current=\"page\"");
        }
    }

    pub(super) fn hyperlink_attrs(
        &self,
        hyperlink: &fission_ir::Hyperlink,
        identifier: Option<&str>,
        infer_current: bool,
    ) -> (&'static str, String) {
        // Markdown links now carry native hyperlink metadata as well as a
        // semantic identifier. Only the hyperlink is the source of the href.
        let markdown = identifier.is_some_and(|id| id.starts_with("markdown-link:"));
        let mut attrs = format!(
            " href=\"{}\"",
            escape_attr(&self.resolve_link_href(&hyperlink.href))
        );
        if !matches!(hyperlink.target, fission_ir::LinkTarget::Current) {
            attrs.push_str(&format!(
                " target=\"{}\"",
                escape_attr(hyperlink.target.as_html_target())
            ));
        }
        if let Some(rel) = hyperlink.rel.as_deref() {
            attrs.push_str(&format!(" rel=\"{}\"", escape_attr(rel)));
        } else if matches!(hyperlink.target, fission_ir::LinkTarget::NewWindow)
            || (markdown && is_external_web_link(&hyperlink.href))
        {
            attrs.push_str(" rel=\"noopener noreferrer\"");
        }
        if let Some(filename) = hyperlink.download.as_deref() {
            attrs.push_str(&format!(" download=\"{}\"", escape_attr(filename)));
        }
        if markdown {
            self.push_route_attrs(&mut attrs, &hyperlink.href, infer_current);
            ("fission-site-link fission-site-markdown-link", attrs)
        } else {
            ("fission-site-link", attrs)
        }
    }

    pub(super) fn resolve_link_href(&self, target: &str) -> String {
        if target.starts_with('#')
            || is_external_web_link(target)
            || target.starts_with("mailto:")
            || target.starts_with("tel:")
        {
            target.to_string()
        } else if target.starts_with('/') {
            relative_href_for_route(&self.options.current_route_path, target)
        } else {
            target.to_string()
        }
    }
}

fn is_native_control_semantics(semantics: &Semantics) -> bool {
    semantics.supports_text_editing()
        || matches!(
            semantics.role,
            Role::Checkbox | Role::Radio | Role::Switch | Role::Slider
        )
}

fn is_named_combobox_form_control(semantics: &Semantics) -> bool {
    semantics.role == Role::ComboBox && semantics.text_field_name.is_some()
}

/// Whether HTML renders this as a form control rather than an action submitter.
#[doc(hidden)]
pub fn is_html_form_control(semantics: &Semantics) -> bool {
    is_native_control_semantics(semantics) || is_named_combobox_form_control(semantics)
}

fn semantic_html_role(role: Role) -> Option<&'static str> {
    match role {
        Role::MenuItem => Some("menuitem"),
        Role::Image => Some("img"),
        // ARIA has no video role; a labelled group is what screen readers
        // actually announce usefully for a media surface.
        Role::Video => Some("group"),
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
        Role::RowHeader => Some("rowheader"),
        Role::ProgressBar => Some("progressbar"),
        Role::Tooltip => Some("tooltip"),
        Role::Status => Some("status"),
        Role::SpinButton => Some("spinbutton"),
        Role::Button
        | Role::Link
        | Role::Text
        | Role::TextInput
        | Role::Checkbox
        | Role::Radio
        | Role::Switch
        | Role::Slider
        | Role::Input
        | Role::List
        | Role::ListItem
        | Role::Generic => None,
    }
}

fn semantic_dom_id(ir: &CoreIR, node_id: WidgetId) -> String {
    ir.nodes
        .get(&node_id)
        .and_then(|node| match &node.op {
            Op::Semantics(semantics) => semantics.identifier.as_deref(),
            _ => None,
        })
        .and_then(markdown_heading_anchor)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("fission-semantic-{}", node_id.as_u128()))
}

fn semantic_html_attrs(ir: &CoreIR, node_id: WidgetId, semantics: &Semantics) -> String {
    let mut attrs = format!(" id=\"{}\"", escape_attr(&semantic_dom_id(ir, node_id)));
    if let Some(label) = semantics.label.as_deref() {
        attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(label)));
    }
    if let Some(identifier) = semantics.identifier.as_deref() {
        attrs.push_str(&format!(
            " data-fission-semantics=\"{}\"",
            escape_attr(identifier)
        ));
    }
    if semantics.disabled {
        attrs.push_str(" aria-disabled=\"true\"");
    }
    if semantics.read_only {
        attrs.push_str(" aria-readonly=\"true\"");
    }
    if semantics.focusable && !semantics.disabled {
        attrs.push_str(if semantics.is_sequentially_focusable() {
            " tabindex=\"0\""
        } else {
            " tabindex=\"-1\""
        });
    }
    if let Some(checked) = semantics.checked {
        attrs.push_str(&format!(" aria-checked=\"{checked}\""));
    }
    if let Some(selected) = semantics.selected.filter(|_| {
        matches!(
            semantics.role,
            Role::Option
                | Role::Tab
                | Role::TreeItem
                | Role::TableRow
                | Role::ColumnHeader
                | Role::RowHeader
        )
    }) {
        attrs.push_str(&format!(" aria-selected=\"{selected}\""));
    }
    if let Some(current_item) = semantics.current_item {
        attrs.push_str(&format!(
            " aria-current=\"{}\"",
            current_item.as_aria_value()
        ));
    }
    if let Some(expanded) = semantics.expanded {
        attrs.push_str(&format!(" aria-expanded=\"{expanded}\""));
    }
    if let Some(popup) = semantics.has_popup {
        let popup = match popup {
            PopupKind::Menu => "menu",
            PopupKind::ListBox => "listbox",
            PopupKind::Tree => "tree",
            PopupKind::Grid => "grid",
            PopupKind::Dialog => "dialog",
        };
        attrs.push_str(&format!(" aria-haspopup=\"{popup}\""));
    }
    if let Some(orientation) = semantics.orientation {
        let orientation = match orientation {
            SemanticOrientation::Horizontal => "horizontal",
            SemanticOrientation::Vertical => "vertical",
        };
        attrs.push_str(&format!(" aria-orientation=\"{orientation}\""));
    }
    if semantics.modal {
        attrs.push_str(" aria-modal=\"true\"");
    }
    if semantics.required {
        attrs.push_str(" aria-required=\"true\"");
    }
    if matches!(
        semantics.validation_state,
        fission_ir::TextFieldValidationState::Invalid
    ) {
        attrs.push_str(" aria-invalid=\"true\"");
    }

    // A range is unreadable without its bounds, so report them wherever a role
    // carries one rather than only on a native range input.
    if let Some(value) = semantics.min_value {
        attrs.push_str(&format!(" aria-valuemin=\"{value}\""));
    }
    if let Some(value) = semantics.max_value {
        attrs.push_str(&format!(" aria-valuemax=\"{value}\""));
    }
    if let Some(value) = semantics.current_value {
        attrs.push_str(&format!(" aria-valuenow=\"{value}\""));
    }
    let mut relation = |name: &str, ids: &[WidgetId]| {
        if ids.is_empty() {
            return;
        }
        let value = ids
            .iter()
            .map(|id| semantic_dom_id(ir, *id))
            .collect::<Vec<_>>()
            .join(" ");
        attrs.push_str(&format!(" {name}=\"{}\"", escape_attr(&value)));
    };
    relation("aria-controls", &semantics.controls);
    relation("aria-labelledby", &semantics.labelled_by);
    relation("aria-describedby", &semantics.described_by);
    if let Some(active_descendant) = semantics.active_descendant {
        attrs.push_str(&format!(
            " aria-activedescendant=\"{}\"",
            escape_attr(&semantic_dom_id(ir, active_descendant))
        ));
    }
    attrs
}

fn html_text_input_type(semantics: &Semantics) -> &'static str {
    if semantics.masked {
        return "password";
    }
    match semantics.text_input_type {
        fission_ir::semantics::TextInputType::Number => "number",
        fission_ir::semantics::TextInputType::EmailAddress => "email",
        fission_ir::semantics::TextInputType::Url => "url",
        fission_ir::semantics::TextInputType::Phone => "tel",
        _ => "text",
    }
}

fn html_text_input_mode(semantics: &Semantics) -> &'static str {
    use fission_ir::semantics::TextInputType;

    match semantics.text_input_type {
        TextInputType::Number => "decimal",
        TextInputType::EmailAddress => "email",
        TextInputType::Url => "url",
        TextInputType::Phone => "tel",
        TextInputType::Text | TextInputType::Multiline | TextInputType::Name => "text",
    }
}

fn html_enter_key_hint(action: fission_ir::semantics::TextInputAction) -> &'static str {
    use fission_ir::semantics::TextInputAction;

    match action {
        TextInputAction::Done => "done",
        TextInputAction::Go | TextInputAction::Route => "go",
        TextInputAction::Search => "search",
        TextInputAction::Send | TextInputAction::EmergencyCall => "send",
        TextInputAction::Next => "next",
        TextInputAction::Previous => "previous",
        TextInputAction::Continue | TextInputAction::Join | TextInputAction::Newline => "enter",
    }
}

fn html_autocapitalize(capitalization: fission_ir::semantics::TextCapitalization) -> &'static str {
    use fission_ir::semantics::TextCapitalization;

    match capitalization {
        TextCapitalization::None => "none",
        TextCapitalization::Characters => "characters",
        TextCapitalization::Words => "words",
        TextCapitalization::Sentences => "sentences",
    }
}

fn text_validation_message_id(node_id: WidgetId) -> String {
    format!("fission-text-validation-{}", node_id.as_u128())
}
