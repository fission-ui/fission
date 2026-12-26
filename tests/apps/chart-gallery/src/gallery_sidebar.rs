use crate::charts::{CATEGORIES, DEEP_CATEGORIES, DEEP_CATEGORY_OFFSET};
use crate::gallery_sidebar_button::GallerySidebarButton;
use crate::layout::{GalleryLayout, COMPACT_CATEGORY_SELECT_WIDTH};
use crate::state::{browse_category, BrowseCategory, GalleryState, SelectChart, SHOWCASE_CATEGORY};
use fission::op::{AlignItems, FlexWrap};
use fission::prelude::*;
use fission::widgets::{Select, SelectItem, Spacer};

const SHOWCASE_LABEL: &str = "Showcase overview";

#[derive(Clone)]
struct SidebarCategory {
    index: usize,
    name: &'static str,
}

fn sidebar_categories() -> Vec<SidebarCategory> {
    CATEGORIES
        .iter()
        .enumerate()
        .map(|(index, category)| SidebarCategory {
            index,
            name: category.name,
        })
        .chain(
            DEEP_CATEGORIES
                .iter()
                .enumerate()
                .map(|(index, category)| SidebarCategory {
                    index: DEEP_CATEGORY_OFFSET + index,
                    name: category.name,
                }),
        )
        .collect()
}

/// Chart names are materialized only for the open category. The catalog has
/// grown to hundreds of entries; building every navigation button on every
/// state update made ordinary sidebar scrolling rebuild hundreds of
/// unnecessary widgets.
fn category_charts(index: usize) -> Vec<&'static str> {
    if let Some(category) = CATEGORIES.get(index) {
        return category.charts.to_vec();
    }

    DEEP_CATEGORIES
        .get(index.saturating_sub(DEEP_CATEGORY_OFFSET))
        .map(|category| category.charts.iter().map(|chart| chart.title).collect())
        .unwrap_or_default()
}

#[derive(Clone, Copy)]
pub enum GallerySidebarLayout {
    Compact,
    Expanded,
}

fission_component! {
    pub GallerySidebar<GalleryState> {
        select_chart_id: ActionId,
        toggle_category_picker: ActionEnvelope,
        layout: GallerySidebarLayout,
        instance: &'static str,
    }

    view(sidebar, state, cx) {
        let categories = sidebar_categories();
    } => if matches!(sidebar.layout, GallerySidebarLayout::Expanded) {
        ExpandedSidebar(sidebar.select_chart_id, sidebar.instance, categories)
    } else {
        CompactSidebar(
            sidebar.select_chart_id,
            sidebar.toggle_category_picker.clone(),
            sidebar.instance,
            categories,
        )
    }
}

fission_component! {
    ExpandedSidebar<GalleryState> {
        select_chart_id: ActionId,
        instance: &'static str,
        categories: Vec<SidebarCategory>,
    }

    view(sidebar, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Container(
        Scroll(
            id: WidgetId::explicit(&format!(
                "chart-gallery.sidebar-scroll.{}",
                sidebar.instance
            )),
            direction: FlexDirection::Column,
            child: Column(
                gap: tokens.spacing.xs,
                children: [
                    if !state.embedded {
                        Text("Chart Gallery")
                            .size(tokens.typography.heading_size)
                            .color(tokens.colors.heading)
                    }
                    GallerySidebarButton(
                        sidebar.select_chart_id,
                        crate::state::SelectChart(SHOWCASE_CATEGORY, 0),
                        SHOWCASE_LABEL,
                        state.selected_category == SHOWCASE_CATEGORY,
                        sidebar.instance,
                    ),
                    Spacer(height: tokens.spacing.m),
                    for category in &sidebar.categories {
                        ExpandedCategory(
                            sidebar.select_chart_id,
                            sidebar.instance,
                            category.clone(),
                            key: category.index,
                        )
                    },
                ],
            ),
            show_scrollbar: true,
            flex_grow: 1.0_f32,
        ),
    )
        .padding_all(tokens.spacing.m)
        .bg(tokens.colors.surface_sunken)
        .flex_shrink(0.0_f32)
        .width(GalleryLayout::from_view(cx.view).sidebar)
}

fission_component! {
    ExpandedCategory<GalleryState> {
        select_chart_id: ActionId,
        instance: &'static str,
        category: SidebarCategory,
    }

    view(category, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let charts = if state.current_group() == category.category.index {
            category_charts(category.category.index)
        } else {
            Vec::new()
        };
    } => Column(
        gap: tokens.spacing.xs,
        children: [
            GalleryCategoryButton(category.category.index, category.category.name,),
            for (chart_index, chart_name) in charts.iter().enumerate() {
                GallerySidebarButton(
                    category.select_chart_id,
                    crate::state::SelectChart(category.category.index, chart_index),
                    *chart_name,
                    state.selected_category == category.category.index && state.selected_chart == chart_index,
                    category.instance,
                    key: chart_index,
                )
            }
            Spacer(height: tokens.spacing.s),
        ],
    )
}

fission_component! {
    GalleryCategoryButton<GalleryState> {
        category: usize,
        label: &'static str,
    }

    view(button, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Button(
        variant: ButtonVariant::Ghost,
        on_press: cx
            .build
            .bind(BrowseCategory(button.category), reduce!(browse_category)),
        child: Text(button.label)
            .size(tokens.typography.label_large_size)
            .color(tokens.colors.text_secondary),
    )
        .semantics_identifier(format!("chart-gallery.category.{}", button.category))
}

fission_component! {
    CompactSidebar<GalleryState> {
        select_chart_id: ActionId,
        toggle: ActionEnvelope,
        instance: &'static str,
        categories: Vec<SidebarCategory>,
    }

    view(sidebar, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let mut options = vec![(SHOWCASE_CATEGORY, SHOWCASE_LABEL)];
        options.extend(
            sidebar
                .categories
                .iter()
                .map(|category| (category.index, category.name)),
        );
        let group = state.current_group();
        let selected_label = options
            .iter()
            .find(|(index, _)| *index == group)
            .map(|(_, name)| (*name).to_string());
        let items: Vec<SelectItem> = options
            .iter()
            .map(|(index, name)| SelectItem {
                label: (*name).to_string(),
                icon: None,
                on_select: if *index == SHOWCASE_CATEGORY {
                    ActionEnvelope {
                        id: sidebar.select_chart_id,
                        payload: serde_json::to_vec(&SelectChart(*index, 0))
                            .expect("serialize overview action"),
                    }
                } else {
                    cx.build
                        .bind(BrowseCategory(*index), reduce!(browse_category))
                },
                semantics_identifier: Some(if *index == SHOWCASE_CATEGORY {
                    "chart-gallery.category.overview".to_string()
                } else {
                    format!("chart-gallery.category.{index}")
                }),
                form_value: None,
            })
            .collect();
        let charts = category_charts(group);
    } => Container(
        Column(
            gap: tokens.spacing.s,
            children: [
                if !state.embedded {
                    Text("Chart Gallery")
                        .size(tokens.typography.heading_size)
                        .color(tokens.colors.heading)
                }
                Row(
                    gap: tokens.spacing.s,
                    align_items: AlignItems::Center,
                    wrap: FlexWrap::Wrap,
                    children: [
                        Text("Category")
                            .size(tokens.typography.label_large_size)
                            .color(tokens.colors.text_secondary),
                        Select(
                            id: WidgetId::explicit(&format!("chart-gallery.category.{}", sidebar.instance)),
                            selected_label: selected_label,
                            items: items,
                            is_open: state.category_picker_open,
                            on_toggle: sidebar.toggle.clone(),
                            trigger_semantics_identifier: Some("chart-gallery.category".into()),
                            placeholder: "Choose a category",
                            width: Some(
                                COMPACT_CATEGORY_SELECT_WIDTH.min(GalleryLayout::from_view(cx.view).plot_width),
                            ),
                        ),
                    ],
                ),
                if !charts.is_empty() {
                    Row(
                        id: WidgetId::explicit(&format!("chart-gallery.charts.{}", sidebar.instance)),
                        gap: tokens.spacing.xs,
                        align_items: AlignItems::Center,
                        wrap: FlexWrap::Wrap,
                        children: [
                            for (chart_index, chart_name) in charts.iter().enumerate() {
                                GallerySidebarButton(
                                    sidebar.select_chart_id,
                                    crate::state::SelectChart(group, chart_index),
                                    *chart_name,
                                    state.selected_category == group && state.selected_chart == chart_index,
                                    sidebar.instance,
                                    key: chart_index,
                                )
                            },
                        ],
                    )
                },
            ],
        ),
    )
        .width_length(Length::percent(100.0))
        .padding_all(tokens.spacing.m)
        .bg(tokens.colors.surface_sunken)
        .flex_shrink(0.0_f32)
}
