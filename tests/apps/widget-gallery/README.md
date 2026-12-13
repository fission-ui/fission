# Widget Gallery

Use this harness to test controls inside a complete screen. Resize a running window and check that the sidebar switches to a usable page picker, the theme controls stay on screen and the selected page can still be reached.

From the repository root: `cargo test --locked -p widget-gallery`. See [the regression suite](../../README.md) for checks that need a separate host.

## Run it

```bash
cargo run -p widget-gallery
```

## What to look at

- [`src/main.rs`](src/main.rs) contains the gallery state, actions, reducers, helpers, and widget sections.
- `GalleryState` lists the interactive state needed by controls such as sliders, switches, text input, tabs, accordion, select, menu, modal, drawer, tree view, and toast.
- The action definitions near the top show both `#[fission_action]` and manual payload-bearing actions.
- The section helpers show a simple way to organize many unrelated widget demos in one file.

## Features exercised

- Buttons, checkboxes, switches, sliders, text input, number input, select, combobox-style menus, and pagination.
- Accordion, tabs, segmented control, breadcrumbs, drawer, modal, tooltip, toast, timeline, tree view, card, badge, avatar, stat, skeleton, progress, spinner, and code display.
- State-driven visibility for overlays and feedback components.
- `fission_action`, `reduce_with`, and `ActionEnvelope` usage.

## Learning path

Search [`src/main.rs`](src/main.rs) for the widget you care about, then inspect the matching state field and reducer. The gallery intentionally keeps most demos close together, so it is easy to copy a small pattern into a focused app.
