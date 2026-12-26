use crate::icon_gallery_row::IconGalleryRow;
use crate::layout::ICON_ROW_HEIGHT;
use crate::model::{IconEntry, State};
use fission::prelude::*;
use std::sync::Arc;

fission_component! {
    pub IconGalleryList<State> {
        entries: Arc<[IconEntry]>,
    }

    view(list, _state, _cx) {
        // Reflection returns >10,000 variants. Only format and construct rows
        // inside the visible range, even when the query matches all of them.
        let keys = Arc::clone(&list.entries);
        let entries = Arc::clone(&list.entries);
    } => if list.entries.is_empty() {
        EmptyState(
            title: "No icons match".to_string(),
            description: "Try a shorter name, or pick a different category.".to_string(),
        )
    } else {
        Widget::from(
            LazyColumn::with_keyed_item_builder(
                entries.len(),
                ICON_ROW_HEIGHT,
                move |index| {
                    let (category, name, variant, _) = keys[index];
                    WidgetId::explicit(&format!("{category}/{name}/{variant}"))
                },
                move |index| {
                    let (category, name, variant, icon) = entries[index];
                    IconGalleryRow::new(index, format!("{category}/{name}/{variant}"), icon).into()
                },
            )
            .id(WidgetId::explicit("icons-gallery.rows")),
        )
    }
}
