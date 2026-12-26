use crate::state::TodoState;
use fission::prelude::*;

fission_component! {
    pub(super) TodoHeader<TodoState>
    view(_header, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
        let completed = state.completed_count();
        let total = state.items.len();
        let progress = completed as f32 / total.max(1) as f32;
        let summary = cx
            .view
            .tr("todo.progress")
            .replace("{done}", &completed.to_string())
            .replace("{total}", &total.to_string());
    } => Column(
        gap: tokens.spacing.s,
        children: [
            Text(cx.view.tr("todo.title"))
                .family(typography.font_family_serif.clone())
                .size(typography.display_sm_size)
                .weight(typography.font_weight_bold)
                .color(tokens.colors.heading),
            if total > 0 {
                ProgressBar(value: progress, label: summary.clone())
            }
            if total > 0 {
                Text(summary)
                    .family(typography.font_family_serif.clone())
                    .color(tokens.colors.text_secondary)
            },
        ],
    )
}
