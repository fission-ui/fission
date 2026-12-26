use crate::components::evidence_compact::EvidenceCompact;
use crate::components::evidence_expanded::EvidenceExpanded;
use crate::components::section_header::SectionHeader;
use crate::components::ui::PanelCard;
use crate::model::FieldInspectorState;
use fission::prelude::*;
const COMPACT_BREAKPOINT: f32 = 760.0;
fission_component! {
    pub EvidencePanel<FieldInspectorState> {}
    view(_panel, _state, cx) {} => PanelCard(
        Column(
            gap: cx.view.env().theme.tokens.spacing.m,
            children: [
                SectionHeader(
                    cx.view.tr("inspection.evidence.title"),
                    cx.view.tr("inspection.evidence.help"),
                ),
                Responsive::new(EvidenceExpanded::new())
                    .id(WidgetId::explicit("field-inspector.evidence.layout"))
                    .case(ResponsiveCase::max_width(
                        COMPACT_BREAKPOINT,
                        EvidenceCompact::new(),
                    )),
            ],
        ),
    )
}
