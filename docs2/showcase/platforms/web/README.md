# Running the Showcase previews

From the repository root, run `./docs2/showcase/platforms/web/run-browser.sh`.
Open [My tasks](http://127.0.0.1:8123/showcase-app/) or add a public example
folder as a query, e.g. `?example=store-sqlite`. The server binds to loopback
and sends the isolation headers SQLite requires. Set `FISSION_WEB_PORT` to
choose a different port. Stop it with Ctrl+C.

Install `wasm32-unknown-unknown` with rustup and use the [same version of `wasm-bindgen-cli` as the tutorials](../../../README.md).
To run the interaction checks, use `./docs2/showcase/platforms/web/test-browser.sh`
with Chromium installed. Set `FISSION_CHROME` if it isn't on your PATH.
The script builds one package with test control enabled and opens the actual
app for each route. The docs2 tests cover the outer page and its navigation.

See [the Showcase guide](../../README.md) for staging the entire website.
