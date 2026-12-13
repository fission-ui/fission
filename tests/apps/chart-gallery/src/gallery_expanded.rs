use crate::state::GalleryState;
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub(crate) GalleryExpanded<GalleryState> { sidebar: Widget, content: Widget }
    view(gallery, _state, cx) {
        let layout = crate::layout::GalleryLayout::from_view(cx.view);
    } =>
        Row(
            id: WidgetId::explicit("chart-gallery.layout.expanded"),
            align_items: AlignItems::Stretch,
            flex_grow: 1.0,
            children: [
                gallery.sidebar.clone(),
                Scroll(
                    id: WidgetId::explicit("chart-gallery.content-scroll.expanded"),
                    direction: FlexDirection::Column,
                    child: Some(gallery.content.clone()),
                    show_scrollbar: true, overlay_scrollbar: true,
                    // Give the scroll viewport the same space the plots use.
                    // The overview grid must not push the sidebar out of view.
                    width: Some(layout.plot_width + 2.0 * layout.inset),
                ),
            ],
        )
}
