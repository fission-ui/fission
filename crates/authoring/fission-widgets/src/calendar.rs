use crate::stack::{HStack, VStack};
use crate::Icon;
use chrono::{Datelike, Local, NaiveDate};
use fission_core::ui::{
    Button, ButtonIconContent, ButtonVariant, Container, SemanticsRegion, Text, Widget,
};
use fission_core::ActionEnvelope;
use fission_icons::material;
use fission_ir::Role;
use std::sync::Arc;

/// Controlled month calendar with navigation and day-selection actions.
#[derive(Default)]
pub struct Calendar {
    /// Four-digit year currently displayed.
    pub year: i32,
    /// One-based month currently displayed (`1..=12`).
    pub month: u32,
    /// Optional selected date highlighted in the grid.
    pub selected_date: Option<NaiveDate>,
    /// Factory producing an action for a selected day.
    pub on_select: Option<Arc<dyn Fn(NaiveDate) -> ActionEnvelope + Send + Sync>>,
    /// Factory producing an action for a requested `(year, month)` view change.
    pub on_navigate: Option<Arc<dyn Fn(i32, u32) -> ActionEnvelope + Send + Sync>>,
    /// Optional logical square size for each day cell.
    pub cell_size: Option<f32>,
    /// Optional logical padding around the calendar surface.
    pub padding: Option<f32>,
}

// Manual Debug
impl std::fmt::Debug for Calendar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Calendar")
            .field("year", &self.year)
            .field("month", &self.month)
            .field("selected", &self.selected_date)
            .finish()
    }
}

impl From<Calendar> for Widget {
    fn from(component: Calendar) -> Self {
        let (_, view) = fission_core::build::current::<()>();
        let this = &component;

        let theme = &view.env().theme.components.calendar;
        let tokens = &view.env().theme.tokens;
        // Day cells are as tall as a medium control, so the calendar follows density.
        let cell_size = this.cell_size.unwrap_or(tokens.sizing.control_md);
        let padding = this.padding.unwrap_or(tokens.spacing.m);
        let small_cells = cell_size <= tokens.sizing.control_md.min(32.0);
        let weekday_text_size = if small_cells {
            tokens.typography.font_size_xs
        } else {
            tokens.typography.font_size_sm
        };
        let day_text_size = if small_cells {
            tokens.typography.font_size_sm
        } else {
            tokens.typography.font_size_base
        };

        let first_day = NaiveDate::from_ymd_opt(this.year, this.month, 1).unwrap();
        let days_in_month = if this.month == 12 {
            NaiveDate::from_ymd_opt(this.year + 1, 1, 1).unwrap()
        } else {
            NaiveDate::from_ymd_opt(this.year, this.month + 1, 1).unwrap()
        }
        .signed_duration_since(first_day)
        .num_days() as u32;

        let start_weekday = first_day.weekday().num_days_from_sunday(); // 0 = Sun

        // Header
        let prev_cb = this.on_navigate.clone();
        let next_cb = this.on_navigate.clone();
        let (prev_y, prev_m) = if this.month == 1 {
            (this.year - 1, 12)
        } else {
            (this.year, this.month - 1)
        };
        let (next_y, next_m) = if this.month == 12 {
            (this.year + 1, 1)
        } else {
            (this.year, this.month + 1)
        };

        // The flexible spacers around the title separate it from the arrows; fixed gaps on top of
        // them made the header wider than a calendar with small cells, pushing the next arrow out.
        let header = HStack {
            spacing: Some(0.0),
            children: vec![
                Button {
                    variant: ButtonVariant::Ghost,
                    icon_content: Some(ButtonIconContent::new(
                        Icon::svg(material::navigation::chevron_left::regular()),
                        "Previous month",
                    )),
                    on_press: prev_cb.map(|f| f(prev_y, prev_m)),
                    disabled: this.on_navigate.is_none(),
                    width: Some(cell_size),
                    height: Some(cell_size),
                    ..Default::default()
                }
                .into(),
                fission_core::ui::widgets::Spacer {
                    flex_grow: 1.0,
                    ..Default::default()
                }
                .into(),
                Text::new(first_day.format("%B %Y").to_string())
                    .size(tokens.typography.body_large_size)
                    .into(),
                fission_core::ui::widgets::Spacer {
                    flex_grow: 1.0,
                    ..Default::default()
                }
                .into(),
                Button {
                    variant: ButtonVariant::Ghost,
                    icon_content: Some(ButtonIconContent::new(
                        Icon::svg(material::navigation::chevron_right::regular()),
                        "Next month",
                    )),
                    on_press: next_cb.map(|f| f(next_y, next_m)),
                    disabled: this.on_navigate.is_none(),
                    width: Some(cell_size),
                    height: Some(cell_size),
                    ..Default::default()
                }
                .into(),
            ],
        }
        .into();

        // Weekday labels
        let weekdays = ["S", "M", "T", "W", "T", "F", "S"];
        let labels = HStack {
            spacing: Some(0.0),
            children: weekdays
                .iter()
                .map(|d| {
                    Container::new(
                        Text::new(d.to_string())
                            .size(weekday_text_size)
                            .color(tokens.colors.text_secondary),
                    )
                    .width(cell_size)
                    .height(cell_size)
                    .into()
                })
                .collect(),
        }
        .into();

        // Days
        let mut days = Vec::new();
        // Padding for start
        for _ in 0..start_weekday {
            days.push(fission_core::ui::widgets::spacer::Spacer::default().into());
        }

        let today = Local::now().date_naive();
        for d in 1..=days_in_month {
            let date = NaiveDate::from_ymd_opt(this.year, this.month, d).unwrap();
            let is_selected = this.selected_date == Some(date);
            let is_today = date == today;
            let cb = this.on_select.clone();

            let day_button = Button {
                variant: if is_selected {
                    ButtonVariant::Filled
                } else {
                    ButtonVariant::Ghost
                },
                child: Some(
                    Text::new(d.to_string())
                        .size(day_text_size)
                        .color(if is_selected {
                            theme.selected_text
                        } else {
                            tokens.colors.text_primary
                        })
                        .into(),
                ),
                on_press: cb.map(|f| f(date)),
                width: Some(cell_size),
                height: Some(cell_size),
                padding: Some([0.0; 4]),
                ..Default::default()
            }
            .into();

            let day_node = if is_today && !is_selected {
                Container::new(day_button)
                    .border(theme.today_outline, 1.0)
                    .border_radius(cell_size / 2.0)
                    .into()
            } else {
                day_button
            };

            days.push(day_node);
        }

        // Grid with 7 columns
        let day_grid = fission_core::ui::Grid {
            columns: vec![fission_ir::op::GridTrack::Points(cell_size); 7],
            rows: vec![],
            children: days,
            column_gap: Some(0.0),
            row_gap: Some(0.0),
            padding: [0.0; 4],
            ..Default::default()
        }
        .into();

        // The header spreads its navigation apart with growing spacers, so without a width the
        // calendar grows to whatever is offered, such as a whole window inside a popover. It is as
        // wide as its seven day columns.
        let mut c = Container::new(VStack {
            spacing: Some(tokens.spacing.s),
            children: vec![header, labels, day_grid],
        })
        .width(cell_size * 7.0 + padding * 2.0)
        .padding_all(padding)
        .bg(theme.bg_color)
        .border(theme.border_color, 1.0)
        .border_radius(theme.radius);

        if let Some(s) = tokens.elevations.level2 {
            c = c.shadow(s);
        }

        // A month view is a grid of dates. Without the role a reader meets an
        // undifferentiated run of numbers with no way to tell rows from columns.
        SemanticsRegion::new(c)
            .role(Role::Table)
            .label("Calendar")
            .into()
    }
}
