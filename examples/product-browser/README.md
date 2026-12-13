# Market

```sh
cargo run -p product-browser
```

Pick a category and open a product. Go back, narrow the window to the width
of a phone and try another category. The controls change shape, but you
haven't lost your place. Clear the filters or enter a search term to find
another product.

[The app](src/lib.rs) registers the two jobs that fetch products and
categories from DummyJSON. You need internet access to run it. Follow the
[requests](src/api.rs) into [the reducers](src/model.rs) to see how a
response becomes a list of products. The [results](src/components/product_results.rs)
show the loading, empty and error states as well as the grid. A
[card](src/components/product_card.rs) opens [the details](src/components/product_detail.rs)
only when you ask for them.

The ordinary tests use known products, so a change to the live catalogue
doesn't change the layout assertions. The desktop LiveTest needs both a
display and the network.

```sh
cargo test -p product-browser
cargo test -p product-browser --test live_e2e -- --ignored --nocapture
```
