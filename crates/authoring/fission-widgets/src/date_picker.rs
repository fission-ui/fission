use crate::calendar::Calendar;
use crate::popover::Popover;
use chrono::{Datelike, NaiveDate};
use fission_core::ui::{Button, ButtonContentAlign, ButtonVariant, Text, Widget};
use fission_core::{ActionEnvelope, WidgetId};
use fission_ir::{PopupKind, Role, Semantics};
use std::sync::Arc;

/// Controlled date field with an anchored calendar popup.
pub struct DatePicker {
    /// Stable identity used for the field and popup anchor.
    pub id: WidgetId,
    /// Current selected date, or `None` for an empty field.
    pub value: Option<NaiveDate>,
    /// Whether the controlled calendar popup is open.
    pub is_open: bool,
    /// Optional preferred logical field and popup width.
    pub width: Option<f32>,
    /// Optional year displayed by the popup, independent of the selected date.
    pub view_year: Option<i32>,
    /// Optional one-based month displayed by the popup.
    pub view_month: Option<u32>,
    /// Factory producing an action for calendar month navigation.
    pub on_navigate: Option<Arc<dyn Fn(i32, u32) -> ActionEnvelope + Send + Sync>>,
    /// Factory producing an action for a newly selected date.
    pub on_change: Option<Arc<dyn Fn(NaiveDate) -> ActionEnvelope + Send + Sync>>,
    /// Action dispatched when the field requests an open-state toggle.
    pub on_toggle: Option<ActionEnvelope>,
    /// Action dispatched when popup behavior requests dismissal.
    pub on_close: Option<ActionEnvelope>,
}

impl Default for DatePicker {
    fn default() -> Self {
        Self {
            id: WidgetId::from_u128(0),
            value: None,
            is_open: false,
            width: None,
            view_year: None,
            view_month: None,
            on_navigate: None,
            on_change: None,
            on_toggle: None,
            on_close: None,
        }
    }
}

impl std::fmt::Debug for DatePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatePicker")
            .field("id", &self.id)
            .field("value", &self.value)
            .field("is_open", &self.is_open)
            .finish()
    }
}

impl From<DatePicker> for Widget {
    fn from(mut component: DatePicker) -> Self {
        let (_, view) = fission_core::build::current::<()>();
        if component.id.as_u128() == 0 {
            if let Some(id) = fission_core::build::converting_widget_id::<DatePicker>() {
                component.id = id;
            }
        }
        let this = &component;

        let text = this
            .value
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let viewport = view.viewport_size();
        let tokens = &view.env().theme.tokens;
        let trigger_recipe = view
            .env()
            .theme
            .recipe(fission_theme::recipes::DatePicker)
            .try_part_named("trigger")
            .cloned()
            .unwrap_or_default();
        let trigger_height = trigger_recipe.height.unwrap_or(tokens.sizing.control_md);
        let trigger_padding_x = trigger_recipe.padding_x.unwrap_or(tokens.spacing.ms);
        let preferred_width = this.width.unwrap_or(164.0);
        let clamped_width = if viewport.width.is_finite() && viewport.width > 0.0 {
            preferred_width.min((viewport.width - tokens.spacing.xxl).max(120.0))
        } else {
            preferred_width
        };

        let label_text = if text.is_empty() {
            "Select Date".to_string()
        } else {
            text
        };
        let trigger_btn = Button {
            variant: ButtonVariant::Outline,
            child: Some(Text::new(label_text.clone()).into()),
            on_press: this.on_toggle.clone(),
            width: Some(clamped_width),
            height: Some(trigger_height),
            padding: Some([trigger_padding_x, trigger_padding_x, 0.0, 0.0]),
            content_align: ButtonContentAlign::Start,
            // A trigger that opens a calendar has to say so, and whether it is
            // currently open, or pressing it appears to do nothing.
            semantics: Some(Semantics {
                role: Role::ComboBox,
                label: Some("Select date".into()),
                value: Some(label_text.clone()),
                has_popup: Some(PopupKind::Dialog),
                expanded: Some(this.is_open),
                focusable: true,
                ..Default::default()
            }),
            ..Default::default()
        }
        .into();

        let content = if this.is_open {
            let display_date = this
                .value
                .unwrap_or_else(|| chrono::Local::now().date_naive());

            Calendar {
                year: this.view_year.unwrap_or(display_date.year()),
                month: this.view_month.unwrap_or(display_date.month()),
                selected_date: this.value,
                on_select: this.on_change.clone(),
                on_navigate: this.on_navigate.clone(),
                cell_size: None,
                padding: None,
            }
            .into()
        } else {
            fission_core::ui::widgets::spacer::Spacer::default().into()
        };

        Popover {
            id: this.id,
            is_open: this.is_open,
            on_close: this.on_close.clone(),
            trigger: trigger_btn,
            content,
            motion: None,
        }
        .into()
    }
}
