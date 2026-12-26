use crate::date_picker::DatePicker;
use chrono::NaiveDate;
use fission_core::ui::SemanticsRegion;
use fission_core::ui::{Text, Widget};
use fission_core::{ActionEnvelope, WidgetId};
use fission_ir::Role;
use std::sync::Arc;

/// Controlled inclusive start/end date range composed from two date pickers.
pub struct DateRangePicker {
    /// Stable identity of the start-date field and popup.
    pub id_start: WidgetId,
    /// Stable identity of the end-date field and popup.
    pub id_end: WidgetId,
    /// Optional inclusive start date.
    pub start: Option<NaiveDate>,
    /// Optional inclusive end date.
    pub end: Option<NaiveDate>,
    /// Whether the controlled start-date popup is open.
    pub is_start_open: bool,
    /// Whether the controlled end-date popup is open.
    pub is_end_open: bool,
    /// Factory producing an action for the proposed complete range.
    pub on_change:
        Option<Arc<dyn Fn(Option<NaiveDate>, Option<NaiveDate>) -> ActionEnvelope + Send + Sync>>,
    /// Action requesting a start-popup state toggle.
    pub on_toggle_start: Option<ActionEnvelope>,
    /// Action requesting an end-popup state toggle.
    pub on_toggle_end: Option<ActionEnvelope>,
    /// Action dispatched when the start popup requests dismissal.
    pub on_close_start: Option<ActionEnvelope>,
    /// Action dispatched when the end popup requests dismissal.
    pub on_close_end: Option<ActionEnvelope>,
}

impl Default for DateRangePicker {
    fn default() -> Self {
        Self {
            id_start: WidgetId::from_u128(0),
            id_end: WidgetId::from_u128(0),
            start: None,
            end: None,
            is_start_open: false,
            is_end_open: false,
            on_change: None,
            on_toggle_start: None,
            on_toggle_end: None,
            on_close_start: None,
            on_close_end: None,
        }
    }
}

impl std::fmt::Debug for DateRangePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DateRangePicker")
            .field("start", &self.start)
            .field("end", &self.end)
            .finish()
    }
}

impl From<DateRangePicker> for Widget {
    fn from(mut component: DateRangePicker) -> Self {
        // A keyed range only supplies defaults for unnamed endpoints.
        if let Some(id) = fission_core::build::converting_widget_id::<DateRangePicker>() {
            if component.id_start.as_u128() == 0 {
                component.id_start = WidgetId::derived(id.as_u128(), &[0]);
            }
            if component.id_end.as_u128() == 0 {
                component.id_end = WidgetId::derived(id.as_u128(), &[1]);
            }
        }
        let (_, view) = fission_core::build::current::<()>();
        let this = &component;
        let gap = view.env().theme.tokens.spacing.s;

        let cb = this.on_change.clone();
        let s = this.start;
        let e = this.end;

        // The two fields wrap onto a second line when the range is given less width than they
        // need side by side, instead of running past the edge of a popover or card.
        SemanticsRegion::new(crate::Wrap {
            direction: fission_core::op::FlexDirection::Row,
            spacing: Some(gap),
            run_spacing: Some(gap),
            children: vec![
                DatePicker {
                    id: this.id_start,
                    value: this.start,
                    is_open: this.is_start_open,
                    width: None,
                    view_year: None,
                    view_month: None,
                    on_navigate: None,
                    on_change: cb.clone().map(|f| {
                        Arc::new(move |d| f(Some(d), e))
                            as Arc<dyn Fn(NaiveDate) -> ActionEnvelope + Send + Sync>
                    }),
                    on_toggle: this.on_toggle_start.clone(),
                    on_close: this.on_close_start.clone(),
                }
                .into(),
                Text::new("-").into(),
                DatePicker {
                    id: this.id_end,
                    value: this.end,
                    is_open: this.is_end_open,
                    width: None,
                    view_year: None,
                    view_month: None,
                    on_navigate: None,
                    on_change: cb.map(|f| {
                        Arc::new(move |d| f(s, Some(d)))
                            as Arc<dyn Fn(NaiveDate) -> ActionEnvelope + Send + Sync>
                    }),
                    on_toggle: this.on_toggle_end.clone(),
                    on_close: this.on_close_end.clone(),
                }
                .into(),
            ],
        })
        // The start and end fields are one range, not two unrelated pickers.
        .role(Role::Group)
        .label("Date range")
        .into()
    }
}
