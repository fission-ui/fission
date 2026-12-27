use super::*;

impl HtmlRenderer<'_> {
    pub(super) fn render_static_form(
        &mut self,
        node: &CoreNode,
        identifier: &str,
        semantics: &fission_ir::Semantics,
    ) -> Result<String> {
        let Some(value) = semantics.value.as_deref() else {
            return self.render_site_semantic_wrapper(node, identifier, semantics.label.as_deref());
        };
        let spec: StaticFormSpec = serde_json::from_str(value)
            .map_err(|error| anyhow!("invalid static form spec on node {}: {error}", node.id))?;
        let method = spec.method.to_ascii_lowercase();
        let action = self.resolve_link_href(&spec.action);
        let mut attrs = format!(
            " method=\"{}\" action=\"{}\" data-fission-semantics=\"{}\"",
            escape_attr(&method),
            escape_attr(&action),
            escape_attr(identifier)
        );
        if let Some(label) = semantics.label.as_deref() {
            attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(label)));
        }
        let mut fields = String::new();
        for field in &spec.fields {
            fields.push_str(&self.render_static_form_field(field));
        }
        let submit = spec
            .submit_label
            .as_deref()
            .unwrap_or_else(|| semantics.label.as_deref().unwrap_or("Submit"));
        let extra = self.site_class(node.id);
        Ok(format!(
            "<form class=\"fission-site-node fission-site-form {}{extra}\"{attrs} data-fission-node=\"{}\">{fields}<button class=\"fission-site-form-submit\" type=\"submit\">{}</button></form>",
            site_semantic_class(identifier),
            node.id,
            escape_text(submit),
        ))
    }

    fn render_static_form_field(&self, field: &StaticFormField) -> String {
        match field.kind {
            StaticFormFieldKind::Hidden => format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                escape_attr(&field.name),
                escape_attr(field.value.as_deref().unwrap_or(""))
            ),
            StaticFormFieldKind::Textarea => {
                let mut attrs = static_form_input_attrs(field);
                let rows = field.rows.unwrap_or(5).max(2);
                attrs.push_str(&format!(" rows=\"{}\"", rows));
                let control = format!(
                    "<textarea class=\"fission-site-form-input fission-site-form-textarea\"{attrs}>{}</textarea>",
                    escape_text(field.value.as_deref().unwrap_or(""))
                );
                static_form_label(field, control)
            }
            StaticFormFieldKind::Checkbox => {
                let mut attrs = static_form_input_attrs(field);
                attrs.push_str(" type=\"checkbox\"");
                // Legacy boolean fields used value for the initial checked
                // state and always submitted "true". An explicit checked flag
                // separates that state from the value sent by the browser.
                let (checked, value) = match field.checked {
                    Some(checked) => (checked, field.value.as_deref().unwrap_or("true")),
                    None => (field.value.as_deref() == Some("true"), "true"),
                };
                if checked {
                    attrs.push_str(" checked");
                }
                let control = format!(
                    "<input class=\"fission-site-form-checkbox\"{attrs} value=\"{}\">",
                    escape_attr(value)
                );
                static_form_label(field, control)
            }
            StaticFormFieldKind::Text
            | StaticFormFieldKind::Email
            | StaticFormFieldKind::Tel
            | StaticFormFieldKind::Url => {
                let input_type = match field.kind {
                    StaticFormFieldKind::Email => "email",
                    StaticFormFieldKind::Tel => "tel",
                    StaticFormFieldKind::Url => "url",
                    _ => "text",
                };
                let mut attrs = static_form_input_attrs(field);
                attrs.push_str(&format!(" type=\"{}\"", input_type));
                let control = format!("<input class=\"fission-site-form-input\"{attrs}>");
                static_form_label(field, control)
            }
        }
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StaticFormSpec {
    action: String,
    #[serde(default = "default_form_method")]
    method: String,
    #[serde(default)]
    fields: Vec<StaticFormField>,
    #[serde(default)]
    submit_label: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StaticFormField {
    name: String,
    #[serde(default = "default_form_field_kind")]
    kind: StaticFormFieldKind,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    placeholder: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    checked: Option<bool>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    max_length: Option<usize>,
    #[serde(default)]
    rows: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum StaticFormFieldKind {
    #[default]
    Text,
    Email,
    Tel,
    Url,
    Hidden,
    Textarea,
    Checkbox,
}

fn default_form_method() -> String {
    "post".to_string()
}

fn default_form_field_kind() -> StaticFormFieldKind {
    StaticFormFieldKind::Text
}

fn static_form_label(field: &StaticFormField, control: String) -> String {
    let label = field.label.as_deref().unwrap_or(field.name.as_str());
    format!(
        "<label class=\"fission-site-form-field\"><span class=\"fission-site-form-label\">{}</span>{control}</label>",
        escape_text(label)
    )
}

fn static_form_input_attrs(field: &StaticFormField) -> String {
    let mut attrs = format!(" name=\"{}\"", escape_attr(&field.name));
    if let Some(placeholder) = field.placeholder.as_deref() {
        attrs.push_str(&format!(" placeholder=\"{}\"", escape_attr(placeholder)));
    }
    if let Some(value) = field.value.as_deref() {
        if !matches!(
            field.kind,
            StaticFormFieldKind::Textarea | StaticFormFieldKind::Checkbox
        ) {
            attrs.push_str(&format!(" value=\"{}\"", escape_attr(value)));
        }
    }
    if field.required {
        attrs.push_str(" required");
    }
    if let Some(max_length) = field.max_length {
        attrs.push_str(&format!(" maxlength=\"{}\"", max_length));
    }
    attrs
}
