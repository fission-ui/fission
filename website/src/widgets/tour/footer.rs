use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub TourFooter<DocsState> {}
    view(_footer, _state, cx) {} => SemanticsRegion(
        identifier: Some("site-footer".into()),
        child: Row(
            children: [
                Text(cx.view.tr("tour.footnote")),
                Link::to(cx.view.tr("tour.top"), "#start"),
                Link::to("Fission.rs ↗", "https://fission.rs/"),
            ],
        ),
    )
}
