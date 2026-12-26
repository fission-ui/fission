use crate::components::{Navigation, ProductRow};
use crate::state::{AppState, Product};
use fission::prelude::*;

fission_component! {
    pub ProductList<AppState> {
        state {
            query: String = String::new(),
        }
    }

    view(list, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.ml,
        children: [
            Text(cx.tr("products.title")).size(tokens.typography.heading1_size),
            Navigation(),
            TextInput(
                label: Some(cx.tr("products.filter").into()),
                bind: list.query,
                placeholder: Some(cx.tr("products.filter_placeholder").into()),
                semantics_identifier: "compose.products.filter".to_string(),
            ),
            if state.products.values().any(|product| {
                list.query.is_empty()
                    || product
                        .name
                        .to_lowercase()
                        .contains(&list.query.to_lowercase())
            }) {
                Column(
                    gap: tokens.spacing.s,
                    children: [
                        for product in state.products.values().filter(|product| {
                            list.query.is_empty()
                                || product
                                    .name
                                    .to_lowercase()
                                    .contains(&list.query.to_lowercase())
                        }) {
                            ProductRow(product.id, key: product.id)
                        },
                    ],
                )
            } else {
                Text(cx.tr("products.empty"))
            },
            Row(
                gap: tokens.spacing.s,
                children: [
                    Button(
                        child: Text(cx.tr("products.add")),
                        key: "add-product",
                        on_press: reduce {
                            let id = state.products.keys().next_back().copied().unwrap_or(0) + 1;
                            state.products.insert(
                                id,
                                Product {
                                    id,
                                    name: format!("Product {id}"),
                                    price: String::new(),
                                    active: false,
                                    notes: String::new(),
                                    saves: 0,
                                },
                            );
                            state.current_path = format!("/products/{id}");
                            cx.effects.navigate(state.current_path.clone());
                        },
                    ),
                ],
            ),
        ],
    )
}
