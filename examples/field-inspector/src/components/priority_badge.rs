use crate::data::Priority;
use crate::model::FieldInspectorState;
use fission::prelude::*;

fission_component! {
    pub(super) PriorityBadge<FieldInspectorState> {
        priority: Priority,
    }

    view(badge, _state, cx) {
        let (key, tone) = match badge.priority {
            Priority::Medium => ("priority.medium", BadgeTone::Gray),
            Priority::High => ("priority.high", BadgeTone::Warning),
            Priority::Critical => ("priority.critical", BadgeTone::Error),
        };
    } => Badge(text: cx.view.tr(key), tone: tone, size: ComponentSize::Sm)
}
