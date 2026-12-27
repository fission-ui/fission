//! Native form widgets for server-rendered and pre-rendered documents.
//!
//! The renderer still accepts the original `site-form:` semantic payload.
//! The builder shares that wire type, so an application never has to write
//! JSON, HTML or selectors to provide a working no-script form.

use crate::SiteStyle;
use fission_core::ui::{SemanticsRegion, Text, Widget};
use serde::{Deserialize, Serialize};

/// A form submitted by the browser, including when JavaScript is unavailable.
#[derive(Clone, Debug)]
pub struct SiteForm {
    name: String,
    spec: SiteFormSpec,
}

impl SiteForm {
    /// Submit successful controls in the destination URL.
    pub fn get(
        name: impl Into<String>,
        action: impl Into<String>,
        submit_label: impl Into<String>,
    ) -> Self {
        Self::new("get", name.into(), action.into(), submit_label.into())
    }

    /// Submit successful controls in the body of a POST request.
    pub fn post(
        name: impl Into<String>,
        action: impl Into<String>,
        submit_label: impl Into<String>,
    ) -> Self {
        Self::new("post", name.into(), action.into(), submit_label.into())
    }

    fn new(method: &str, name: String, action: String, submit_label: String) -> Self {
        Self {
            name,
            spec: SiteFormSpec {
                method: method.into(),
                action,
                fields: Vec::new(),
                submit_label: Some(submit_label),
                submit_style: None,
            },
        }
    }

    /// Append a control in document order.
    pub fn field(mut self, field: SiteFormField) -> Self {
        self.spec.fields.push(field);
        self
    }

    /// Style the native submit button, not the surrounding form.
    pub fn submit_style(mut self, style: SiteStyle) -> Self {
        self.spec.submit_style = Some(style);
        self
    }
}

impl From<SiteForm> for Widget {
    fn from(form: SiteForm) -> Self {
        // Only scalar properties, typed lengths and lists; never application
        // objects, markup, custom serializers or user-supplied map keys.
        let payload = serde_json::to_string(&form.spec).expect("serializable site form");
        SemanticsRegion::new(Text::new(form.spec.submit_label.unwrap_or_default()))
            .identifier(format!("site-form:{}", form.name))
            .value(payload)
            .into()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SiteFormSpec {
    pub action: String,
    #[serde(default = "default_form_method")]
    pub method: String,
    #[serde(default)]
    pub fields: Vec<SiteFormField>,
    pub submit_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submit_style: Option<SiteStyle>,
}

fn default_form_method() -> String {
    "post".to_string()
}

/// A named native control. Labels, values and placeholders are plain text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteFormField {
    pub name: String,
    #[serde(default)]
    pub kind: SiteFormFieldKind,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub value: Option<String>,
    /// Checked state is independent of the value submitted when checked.
    pub checked: Option<bool>,
    #[serde(default)]
    pub required: bool,
    pub max_length: Option<usize>,
    pub rows: Option<usize>,
    pub style: Option<SiteStyle>,
}

impl SiteFormField {
    /// A successful control which is never presented to the user.
    pub fn hidden(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: SiteFormFieldKind::Hidden,
            value: Some(value.into()),
            ..Default::default()
        }
    }

    /// A labelled, single-line text input.
    pub fn text(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: Some(label.into()),
            ..Default::default()
        }
    }

    /// A checkbox whose value is submitted only if selected.
    pub fn checkbox(
        name: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        checked: bool,
    ) -> Self {
        Self {
            kind: SiteFormFieldKind::Checkbox,
            value: Some(value.into()),
            checked: Some(checked),
            ..Self::text(name, label)
        }
    }
}

/// Native controls supported in site forms.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteFormFieldKind {
    #[default]
    Text,
    Email,
    Tel,
    Url,
    Hidden,
    Textarea,
    Checkbox,
}
