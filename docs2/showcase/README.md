# Running the examples on fission.rs

Each entry opens one of the projects in [examples](../../examples) as a Web app.
The [page](../src/screens/showcase.rs) owns navigation and the Details panel.
The [Web host](src/web.rs) only chooses the app and attaches its services.
It doesn't keep a second copy of the example's state or its widgets.

On a phone you first choose the app. **Examples** takes you back. On a
larger display you can pick another app from the list alongside the preview.
**Details** shows how to run it and where to find the source.

## Run locally

From the repository root, with the [WebAssembly target and matching wasm-bindgen CLI](../README.md) installed:

```sh
FISSION_WEB_TEST_CONTROL=1 FISSION_WEB_PROFILE=dev ./scripts/build_docs2_showcase_app.sh
python3 scripts/serve_docs2_qa.py --directory docs2/generated-assets --port 6467
```

Open <http://127.0.0.1:6467/showcase-app/?example=counter>. This serves the
app only. For the surrounding page follow the [site build](../README.md).
The QA server supplies the cross-origin isolation headers required by
Projects. Market loads remote product data. Native window controls and device
hardware aren't simulated by the page.

```sh
cargo test --locked -p example-showcase --test catalog
FISSION_SHOWCASE_WEB_URL=http://127.0.0.1:6467/showcase-app/ cargo test --locked -p example-showcase --test web_live -- --ignored --test-threads=1
```

To add another app, include its project as a Web-only dependency, add an entry
to [the shared list](src/catalog.rs), supply the name and description in the
site translations, mount it and test an interaction. The catalogue test
compares that list with the actual example directories.

## Check the website

For the picker, Details panel and site navigation, build the full site after
staging the showcase above. This also resolves the pages that link to tutorial
previews. The first run may take a while; use the app-only check above for
quick changes. Do not publish a test-control build.

```sh
fission site build --project-dir docs2
./scripts/check_docs2_showcase_page.sh docs2/dist/site
python3 scripts/serve_docs2_qa.py --directory docs2/dist/site --port 6467
```

In another terminal, with Chromium available:

```sh
FISSION_SHOWCASE_PAGE_URL=http://127.0.0.1:6467/showcase/ cargo test --locked -p fission-docs2 --test showcase_layout -- --ignored --test-threads=1
FISSION_SHOWCASE_WEB_URL=http://127.0.0.1:6467/showcase-app/ cargo test --locked -p example-showcase --test web_live -- --ignored --test-threads=1
```

To keep screenshots, set `FISSION_DOCS2_QA_OUTPUT` to an absolute directory
inside your build output. The first test checks navigation, resizing and the
Details disclosure. The second interacts with each app, including checking
that a saved project survives a reload.
