use fission_core::op::{BoxAlignment, Fill, Length};
use fission_core::ui::{Container, SemanticsRegion, Widget};
use fission_ir::Role;
use serde::{Deserialize, Serialize};

/// A determinate progress bar showing completion from 0% to 100%.
///
/// The fill takes a percentage of the available track width. Both read
/// their colours and height from `ProgressTheme`.
///
/// # Fields
///
/// * `value` - Progress fraction from 0.0 (empty) to 1.0 (full).
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct ProgressBar {
    /// Completion fraction; values outside `0.0..=1.0` are clamped for paint.
    pub value: f32,
    /// Accessible name describing what is progressing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl From<ProgressBar> for Widget {
    fn from(component: ProgressBar) -> Self {
        let (_, view) = fission_core::build::current::<()>();
        let this = &component;

        let theme = &view.env().theme.components.progress;

        let height = theme.track_style.height.unwrap_or(theme.height);
        let radius = theme.track_style.radius.unwrap_or(theme.radius);
        let progress_pct = (this.value * 100.0).clamp(0.0, 100.0);
        let bar = Container::new(fission_core::ui::widgets::spacer::Spacer::default())
            .width_length(Length::percent(progress_pct))
            .height(theme.fill_style.height.unwrap_or(height))
            .bg_fill(
                theme
                    .fill_style
                    .background
                    .clone()
                    .unwrap_or(Fill::Solid(theme.bar_color)),
            )
            .border_radius(theme.fill_style.radius.unwrap_or(radius));

        let track = Container::new(bar)
            .align_child(BoxAlignment::Start)
            .width_length(Length::percent(100.0))
            .height(height)
            .bg_fill(
                theme
                    .track_style
                    .background
                    .clone()
                    .unwrap_or(Fill::Solid(theme.track_color)),
            )
            .border_radius(radius);
        let mut semantics = SemanticsRegion::new(track)
            .role(Role::ProgressBar)
            .value(format!("{}%", progress_pct.round() as i32))
            .range(0.0, 100.0, progress_pct);
        if let Some(label) = this.label.clone() {
            semantics = semantics.label(label);
        }
        semantics.into()
    }
}
