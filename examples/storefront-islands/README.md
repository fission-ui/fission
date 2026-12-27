# Storefront islands

The page still works as a server-rendered product page. The gallery links and
quote form work before hydration and when scripts are disabled. Once the two
islands load, you can browse the gallery or request delivery quotes without
reloading the document.

| Desktop | Phone |
| --- | --- |
| [![The photo gallery alongside the delivery quote form](screenshots/desktop.png)](screenshots/desktop.png) | [![The same gallery above the delivery quote form on a narrow screen](screenshots/phone.png)](screenshots/phone.png) |

The gallery and purchase panel use the same `/assets/islands/storefront.mjs`
URL with separate Rust entrypoints. This gives the page one Wasm download and
two independent controllers. Set `[server.islands].separate_artifacts` to
`true` and use different URLs if a later page should load only one of them.

The example follows two common storefront interactions:

- The gallery begins with three photos. Rust owns the selected photo, keyboard
  and touch navigation, modal zoom, and the next page of photos. The browser
  does the image loading, native dialog focus, and scrolling. **Copy photo link**
  uses the same clipboard capability as a Fission Web app.
- The purchase panel owns the input, invoice-field disclosure, delivery choice,
  loading and error states. It asks a same-origin endpoint for a quote. Back
  and Forward restore the step; a cancelled quote cannot overwrite the next
  one. The server calculates the same price for the no-script form.

The products and responses are local fixtures. There are no supplier requests,
payments, external images, or real orders. A production integration would keep
the payment provider's browser element behind its own adapter, independent of
these two island reducers.

To migrate an existing storefront, start with the gallery and purchase-panel
mounts. Move gallery handlers into a reducer and replace checkout HTML fetching
and swapping with a typed quote or step job against the existing server logic.
Keep the POST/redirect fallback and preserve the payment provider's region with
`preserve_browser_host`. Invoice and delivery display rules belong in the
purchase reducer, but stock, shipping prices, and order transitions still
belong on the server.

## Run it

Install the `wasm32-unknown-unknown` Rust target and the version of
`wasm-bindgen-cli` matching the workspace lockfile. Then, from this example:

```sh
fission server serve --port 8124
```

Open [the product page](http://127.0.0.1:8124/products/travel-tripod).

Use the **Load more photos** button, then open a photo and press Escape to
close it. Pick Courier in the purchase panel and review the quote. The gallery's
selected photo stays where you left it. Use the browser's Back and Forward
buttons to verify that the purchase panel restores its step independently.

Now turn off JavaScript and try two tripods with courier delivery. You should
get the same **195.97 PLN** as before: two at 89.99 plus 15.99 for delivery.
The native form sets `checked` separately from `value: "courier"`, so the
browser sends the same delivery choice the quote endpoint expects. The
gallery has its own HTML anchor, `#product-gallery`, to bring links back to
the photo you picked. The title, price and explanation aren't part of either
island. Updating a photo or the quantity never has to rebuild them.

## Where does the styling come from?

Resize the page with the second photo selected. At 56rem the title moves
alongside the photo and the quote sits below the title. The photo doesn't
change. [ProductPage](src/server.rs) uses one `Grid` and a `GridBreakpoint`
to rearrange its three children. The server sends the layout rules with
the first HTML response. You don't need a resize handler or a second set
of controls for a phone.

Use the ordinary widget properties for layout and paint. When you need
to style the **browser element itself**, call `.site_style(...)`. For
example, the [photo dialog](src/gallery/photo_dialog.rs) gives the pane
a maximum height and lets the browser scroll in both directions:

```rust
let pane = SemanticsRegion::new(image).site_style(SiteStyle {
    layout: BoxStyle::default().max_height(Length::dvh(62.0)),
    scroll: Some(SiteScroll::Both),
    ..Default::default()
});
```

The [thumbnails](src/gallery/thumbnails.rs) apply their border and padding
to real links before boot and buttons afterwards. The quote uses
`SiteForm::get` and `.submit_style(...)` to size the native submit button.
These settings use the same lengths and theme colors as other widgets.
Fission generates and shares the rules; the app has no stylesheet to load
or selectors to keep in sync with generated markup.

## Check the storefront

To run the Chromium check against that local server (Node 20):

```sh
mkdir -p target/browser-tests
STOREFRONT_TEST_DIR="$PWD/target/browser-tests" \
  node --experimental-websocket tests/browser.mjs
```

## Where to start reading

- [server.rs](src/server.rs) owns the SSR page, the initial island props, and the
  JSON routes.
- [gallery.rs](src/gallery.rs) connects gallery state and actions to the
  [stage](src/gallery/stage.rs), thumbnails and photo dialog.
- [purchase.rs](src/purchase.rs) handles quote lifecycle and browser history.
- [model.rs](src/model.rs) defines the typed job requests and responses.

## Check providers in a browser

The [test app](tests/fixture/mod.rs) uses a separate, opt-in feature. It has
no shop, camera request or database in common with the normal product page.
Run these commands from this example to build the test islands and serve them:

```sh
cargo run --features browser-qa -- artifacts --package-name storefront-islands \
  --package-no-default-features --package-feature browser --package-feature browser-qa
cargo run --features browser-qa -- serve --host 127.0.0.1 --port 44187
```

In another terminal, with Node and FFmpeg (including the libvpx encoder)
on your path, install the test browsers and run the checks:

```sh
npm install --no-save --package-lock=false playwright-core
npx playwright-core install chromium firefox webkit
node tests/providers.mjs
```

Set `BROWSERS=firefox,webkit` to run a subset or `CHROMIUM=/path/to/chromium`
to use an existing Chromium binary. Run `NARROW=1 node tests/providers.mjs`
to repeat the suite in a 390 × 844 viewport with touch enabled. This emulates
the viewport, not a physical phone. Each engine gets a temporary profile.
The test starts a local proxy for the SQLite isolation headers, then checks
the same page without them. It verifies navigation, lazy mounting, shared
state, resize and visibility events, file selection, cancellation, drag and
drop, and reading back a SQLite write after reloading. It holds a write in
the queue during startup, replaces the controller, then checks that only
the new controller's write reaches the database worker.

Before the first click, a [widget](tests/fixture/resources.rs) loads three
photos and declares a second `JobResource` for the next three. The browser
must request offsets 0 and 3 exactly once and display a count of six without
waiting for a pointer move, refresh or timer.

The test generates a small, silent WebM clip locally. It checks play, pause, seek and stop from
Rust, native playback updates back into Rust, and playback cleanup when the
mount is replaced. No external video or media server is involved.

Camera checks use synthetic tracks (a canvas stream in WebKit). The test
also replaces a controller with a file picker and a camera request pending.
It checks that the old picker is removed, a late media grant is stopped and
the replacement is still interactive. A substitute for the system notification
endpoint lets the browser deliver a click after Rust has already received the
delivery receipt. The test verifies both the notification ID and deep link.

The print check opens a real PDF popup and intercepts the call to the system
print dialog.
If WebKitGTK interrupts PDF loading, the check reports that fact and verifies
error handling and popup cleanup instead. Neither path sends a job to a printer.
