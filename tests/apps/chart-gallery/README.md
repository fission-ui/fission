# Chart Gallery

A title and some axes do not prove a chart works. We check the data pixels separately from the chrome, then switch plots and resize the running gallery to catch stale frames. For 3D we also exercise the render packets and read back pixels from the actual shader. See [the chart checks](../../README.md) for the distinction between headless and hardware coverage.

From the repository root: `cargo test --locked -p chart-gallery`. See [the regression suite](../../README.md) for checks that need a separate host.

## Run it

```bash
cargo run -p chart-gallery
```

## What to look at

- [`src/app.rs`](src/app.rs) owns the top-level application shell and route-style composition.
- [`src/charts/catalog.rs`](src/charts/catalog.rs) defines the chart families and variants shown in the gallery.
- [`src/charts/gallery.rs`](src/charts/gallery.rs) renders the interactive gallery surface.
- [`src/charts/docs.rs`](src/charts/docs.rs) contains explanatory copy and chart-family descriptions used inside the app.
- [`src/data.rs`](src/data.rs) provides deterministic sample datasets for chart rendering.
- [`src/state.rs`](src/state.rs) contains the gallery state and reducer-facing model.
- [`src/style.rs`](src/style.rs) centralizes chart-gallery colors, spacing, and shared visual helpers.

## Features exercised

- `fission-charts` series, datasets, chart families, and variants.
- Large catalogue organization across Rust modules instead of a single oversized file.
- Gallery state, selected families, selected variants, and chart configuration controls.
- Desktop shell rendering with chart and 3D features enabled through [`Cargo.toml`](Cargo.toml).

## Learning path

Start in [`src/charts/catalog.rs`](src/charts/catalog.rs) to understand the data model, then open [`src/charts/gallery.rs`](src/charts/gallery.rs) to see how catalogue entries become UI. The separation is intentional: real apps should keep domain/catalogue data separate from rendering code once an example grows beyond a single screen.
