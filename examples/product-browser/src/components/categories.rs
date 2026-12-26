use crate::model::*;
use fission::prelude::*;
use fission::theme::ComponentSize;

const QUICK_PICKS: usize = 3;

fission_component! {
    pub(super) Categories<ProductBrowserState> {
        compact: bool,
        width: f32,
    }

    view(bar, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let mut choices = vec![(None, cx.view.tr("product_browser.categories.all"))];
        if let Some(items) = state.categories.data() {
            choices.extend(
                items
                    .iter()
                    .map(|cat| (Some(cat.slug.clone()), cat.name.clone())),
            );
        }
        let split = if bar.compact {
            0
        } else {
            choices.len().min(1 + QUICK_PICKS)
        };
        let (picks, other) = choices.split_at(split);
        let selected = other
            .iter()
            .find(|(slug, _)| *slug == state.selected_category);
        let trigger = match selected {
            Some((_, name)) => SelectTrigger::new(name.clone()),
            None => SelectTrigger::placeholder(cx.view.tr("product_browser.categories.more")),
        }
        .size(if bar.compact {
            ComponentSize::Xl
        } else {
            ComponentSize::Md
        })
        .semantics_identifier("product-browser.category.open");
        let options = other
            .iter()
            .map(|(slug, label)| {
                SelectOption::option(label.clone(), state.selected_category == *slug)
                    .semantics_identifier(format!(
                        "product-browser.category.{}",
                        slug.as_deref().unwrap_or("all")
                    ))
                    .on_select(cx.build.bind(
                        CategorySelected(slug.clone()),
                        reduce!(on_category_selected),
                    ))
                    .into()
            })
            .collect();
    } => if state.categories.has_error() {
        Text(cx.view.tr("product_browser.categories.unavailable")).color(tokens.colors.error)
    } else if state.categories.data().is_none() {
        Text(cx.view.tr("product_browser.categories.loading")).color(tokens.colors.text_secondary)
    } else {
        Row(
            gap: tokens.spacing.s,
            wrap: ir_op::FlexWrap::Wrap,
            align_items: ir_op::AlignItems::Center,
            children: [
                for (slug, label) in picks {
                    Button(
                        size: ComponentSize::Lg,
                        key: slug.as_deref().unwrap_or("all").to_string(),
                        variant: if *slug == state.selected_category {
                            ButtonVariant::Filled
                        } else {
                            ButtonVariant::SecondaryGray
                        },
                        on_press: with_reducer!(
                            cx.build,
                            CategorySelected(slug.clone()),
                            on_category_selected
                        ),
                        child: Text(label.clone()).max_lines(1),
                    )
                        .semantics_identifier(format!(
                            "product-browser.category.{}",
                            slug.as_deref().unwrap_or("all")
                        ))
                }
                if !other.is_empty() {
                    SelectLayout::new(
                        WidgetId::explicit("product-browser.categories"),
                        trigger,
                        SelectContent::new(options),
                    )
                    .open(state.categories_open)
                    .on_toggle(with_reducer!(cx.build, ToggleCategories, toggle_categories))
                    .width(if bar.compact { bar.width } else { 200.0 })
                },
            ],
        )
    }
}
