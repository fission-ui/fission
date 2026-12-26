use crate::state::{set_preview, CanvasExampleState, SetPreview};
use fission::op::{AlignItems, FlexWrap};
use fission::prelude::*;
use std::sync::Arc;

fission_component! {
    pub(crate) ExampleHeader<CanvasExampleState>
    view(_header, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let edit = cx.build.bind(SetPreview(false), reduce!(set_preview));
        let preview = cx.build.bind(SetPreview(true), reduce!(set_preview));
    } => Container(
        Row(
            gap: tokens.spacing.s,
            wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            children: [
                Icon::svg(material::communication::hub::outlined()).color(tokens.colors.primary),
                Text(cx.view.tr("flow.title"))
                    .size(tokens.typography.heading2_size)
                    .weight(tokens.typography.font_weight_bold),
                Spacer(flex_grow: 1.0),
                SegmentedControl(
                    options: vec![cx.view.tr("flow.edit"), cx.view.tr("flow.preview")],
                    selected_index: usize::from(state.preview),
                    on_change: Arc::new(move |i| {
                        if i == 0 {
                            edit.clone()
                        } else {
                            preview.clone()
                        }
                    }),
                ),
            ],
        ),
    )
        .padding_all(tokens.spacing.m)
        .bg(tokens.colors.surface)
        .border_bottom(tokens.colors.border, 1.0)
}
