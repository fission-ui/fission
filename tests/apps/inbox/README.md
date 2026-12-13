# Inbox

Open a message, reply to it and change folders. Check that the selected message, draft and action targets still refer to the same conversation. A blank recipient must never silently become a real address.

From the repository root: `cargo test --locked -p inbox`. See [the regression suite](../../README.md) for checks that need a separate host.

## Run it

```bash
cargo run -p inbox
```

## Fission Developer

Inbox keeps its normal desktop entrypoint and exposes a separate development
worker through the optional `devtools` feature. Fission Developer selects this
worker automatically when the Inbox project is opened:

```bash
cargo run -p fission-developer -- \
  --project ../fission/tests/apps/inbox
```

The development host retains rendering and interaction state while candidate
Inbox generations build, restore application state, and emit fresh Core IR.

## What to look at

- [`src/main.rs`](src/main.rs) wires the app shell and top-level layout.
- [`src/model/app_state.rs`](src/model/app_state.rs), [`src/model/actions.rs`](src/model/actions.rs), and [`src/model/email.rs`](src/model/email.rs) define the domain model and reducer-facing actions.
- [`src/components/sidebar.rs`](src/components/sidebar.rs), [`src/components/email_list/mod.rs`](src/components/email_list/mod.rs), [`src/components/email_detail/mod.rs`](src/components/email_detail/mod.rs), and [`src/components/right_sidebar/mod.rs`](src/components/right_sidebar/mod.rs) define reusable UI components.
- [`src/features/compose/mod.rs`](src/features/compose/mod.rs), [`src/features/contacts.rs`](src/features/contacts.rs), [`src/features/settings/mod.rs`](src/features/settings/mod.rs), and [`src/features/browser.rs`](src/features/browser.rs) show feature-level modules layered on top of shared state.
- [`src/tests/mod.rs`](src/tests/mod.rs) contains example-specific test helpers and assertions.

## Features exercised

- Multi-pane app layout with sidebar, list, detail, and right rail.
- Compose modal and feature overlays.
- App-level state organization across model, components, and features.
- Fission action/reducer patterns in a non-trivial app.
- Desktop screenshot and driver test dependencies in [`Cargo.toml`](Cargo.toml).

## Tracing a failure

Start with [`src/model/app_state.rs`](src/model/app_state.rs) to understand the domain state. Then trace one visible part of the UI: for example, follow the selected email from the model into [`src/components/email_list/mod.rs`](src/components/email_list/mod.rs) and [`src/components/email_detail/mod.rs`](src/components/email_detail/mod.rs). Check the list selection and the message body after the same action. It is possible for the model to change and only one of those two regions to repaint.
