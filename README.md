<p align="center">
  <img src="website/site/assets/img/fission-mark.svg" alt="Fission" width="72" />
</p>

<h1 align="center">Fission</h1>

<p align="center">
  <strong>Build, test and ship native cross-platform apps in Rust.</strong><br />
  One Rust codebase for Android, iOS, macOS, Windows, Linux and the web.<br />
  One CLI to take your app from its first run to the app store.
</p>

<p align="center">
  <a href="https://crates.io/crates/fission"><img src="https://img.shields.io/crates/v/fission.svg" alt="Crates.io" /></a>
  <a href="https://fission.rs"><img src="https://img.shields.io/badge/docs-fission.rs-0f766e.svg" alt="Documentation" /></a>
  <a href="https://github.com/fission-ui/fission/actions/workflows/platform-checks.yml"><img src="https://github.com/fission-ui/fission/actions/workflows/platform-checks.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue.svg" alt="License: Apache 2.0" /></a>
</p>

<p align="center">
  <a href="https://fission.rs/docs/learn/quickstart/">Quickstart</a> ·
  <a href="https://fission.rs/compose/">Compose</a> ·
  <a href="https://fission.rs/docs/">Documentation</a> ·
  <a href="https://fission.rs/docs/release-and-distribute/app-stores/">App stores</a> ·
  <a href="#examples">Examples</a> ·
  <a href="https://fission.rs/crates/">Crates</a>
</p>

<p align="center">
  <a href="https://fission.rs/showcase/interactive-canvas/"><img src="website/site/assets/img/examples/interactive-canvas.png" alt="Pipeline: edit and preview a connected flow in Fission" width="100%" /></a>
</p>

---

## Why Rust teams choose Fission

Fission is an open-source Rust GUI framework. Write your interface and application logic in Rust.
Share the action that archives a message, for example, whether someone swipes on a phone or
presses a keyboard shortcut on a laptop.

- **Native mobile and desktop apps.** Build for Android, iOS, macOS, Windows and Linux without
  an embedded browser. Reuse your Rust components, state and routes in a WebAssembly app.
- **Test the running app.** Use [LiveTest](https://fission.rs/blog/test-a-mobile-app-with-fission-livetest/)
  to find controls by name, enter text, tap buttons and check the visible result. Capture
  [store screenshots](https://fission.rs/docs/build-and-package/store-screenshots/) from the same flows.
- **Ship with the Fission CLI.** Check toolchains and build numbers, sign packages, validate
  release notes and publish to [Google Play, App Store Connect or Microsoft Store](https://fission.rs/docs/release-and-distribute/app-stores/).
  Work through a guided release locally or [automate it in CI](https://fission.rs/docs/release-and-distribute/ci-publishing/).
- **Concise composition, ordinary Rust underneath.** Compose removes UI wiring while using the
  same imported widget structs, typed state, reducers and effects as the lower-level API. There is
  no second widget catalogue or runtime.
- **Retained UI and GPU rendering.** Use built-in widgets, charts, animation and design systems
  with support for accessibility, keyboard navigation, text editing and right-to-left layouts.
- **Native capabilities.** Use the camera, biometrics, NFC and notifications on
  [supported targets](https://fission.rs/docs/capabilities/matrix/) or integrate a
  [native module](https://fission.rs/docs/build-and-package/native-modules/).
- **Nine targets.** Fission also supports Terminal apps, Static site generation and
  [server-rendered HTML with interactive Rust islands](https://fission.rs/docs/guides/server-site-workers-islands/).

## Get started in a minute

If you have Rust installed ([rustup.rs](https://rustup.rs) if not), this is all it takes:

```sh
cargo install cargo-fission
fission init my-app
cd my-app
fission run
```

A window opens with a working counter. Here’s the complete [Counter example](examples/counter/):

```rust
use fission::prelude::*;

fission_component! {
    pub CounterApp<()> {
        state {
            count: u64 = 0,
        }
    }

    view(counter, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typeface = &tokens.typography;
    } => Center(
        Column(
            align_items: ir_op::AlignItems::Center,
            gap: tokens.spacing.l,
            children: [
                Text("Counter").size(typeface.display_sm_size).weight(typeface.font_weight_bold),
                Text(counter.count.to_string())
                    .size(typeface.display_md_size * 2.0)
                    .weight(typeface.font_weight_bold),
                Button(
                    child: Text("Increment"),
                    width: 194.0,
                    height: 56.0,
                    background_fill: Fill::Solid(Color {
                        r: 39,
                        g: 89,
                        b: 230,
                        a: 255,
                    }),
                    size: ComponentSize::Xl,
                    key: "increment",
                    on_press: reduce { counter.count += 1; },
                )
                    .semantics_identifier("counter.increment"),
            ],
        ),
    )
}

fn main() -> anyhow::Result<()> {
    DesktopApp::<(), _>::new(CounterApp::new()).run()
}
```

The count is retained local state owned by this component. The inline handler is lowered to the same
typed reducer machinery used by reusable actions; application state, jobs and effects remain normal
Rust. Imported built-in, application and third-party widgets all use the same Compose syntax.

Read [Compose](https://fission.rs/compose/) for global and scoped state, bindings, reusable reducers,
routes, repeated children, internationalisation and the lower-level escape hatch.

The same app runs on other targets once you add them:

```sh
fission add-target web android ios
fission run --target web
fission devices
fission run --target android --device <device-id>
```

New to Rust? The [Quickstart](https://fission.rs/docs/learn/quickstart/) walks through installing
the toolchain, the project layout and your first changes step by step.

## Targets

| Target | Run it with |
| --- | --- |
| macOS, Windows, Linux | `fission run` (or `cargo run`) |
| Web (WebAssembly) | `fission run --target web` |
| Android | `fission run --target android --device <id>` |
| iOS | `fission run --target ios --device <simulator-id>` |
| Terminal | Terminal widgets in any app, or a terminal-only app |
| Static site | `fission site serve --project-dir <site>` |
| Server-rendered site | `fission server serve --project-dir <app>` |

Some platform capabilities depend on what the host supports; the
[capability matrix](https://fission.rs/docs/capabilities/matrix/) lists each one per target.

## Examples

[Open the showcase](https://fission.rs/showcase/), choose an app and try it. Open **Details**
when you want the source or the command to run it locally.

| Source | What to try | Browser |
| --- | --- | --- |
| [Counter](examples/counter/) | Press Increment. Resize the window and see where a component keeps its count. | [Try it](https://fission.rs/showcase/counter/) |
| [My tasks](examples/todo-design-system/) | Add, complete and clear tasks. Change the theme without losing an edit. | [Try it](https://fission.rs/showcase/todo-design-system/) |
| [Market](examples/product-browser/) | Search a live catalogue, filter by category and open a product. Needs internet access. | [Try it](https://fission.rs/showcase/product-browser/) |
| [Pipeline](examples/interactive-canvas/) | Move and resize connected nodes, then pan and zoom the result. | [Try it](https://fission.rs/showcase/interactive-canvas/) |
| [Projects](examples/store-sqlite/) | Create a project, close the app and reopen it. The data is in SQLite. | [Try it](https://fission.rs/showcase/store-sqlite/) |
| [Scratchpad](examples/custom-title-bar/) | Edit a note in a window with its own title bar and native window controls. | [Try it](https://fission.rs/showcase/custom-title-bar/) |
| [Field Inspector](examples/field-inspector/) | Choose a work order and work through the inspection one step at a time. | [Try it](https://fission.rs/showcase/field-inspector/) |

```sh
git clone https://github.com/fission-ui/fission
cd fission
cargo run -p counter
cargo run -p todo-design-system
cargo run -p interactive-canvas-example
```

All seven use Compose. The [regression fixtures](tests/README.md) exercise the
framework itself, including galleries, platform hosts and embedded surfaces.

The documentation site at [fission.rs](https://fission.rs) is itself a Fission static site; its
source is in [`website`](website).

## Learn more

- [Quickstart](https://fission.rs/docs/learn/quickstart/)
- [Compose](https://fission.rs/compose/)
- [App structure](https://fission.rs/docs/guides/app-structure/)
- [Widgets and layout](https://fission.rs/docs/guides/layout-and-widgets/)
- [Design systems](https://fission.rs/docs/guides/design-system/)
- [Charts](https://fission.rs/docs/charts/overview/)
- [Testing](https://fission.rs/docs/test-and-debug/overview/)
- [Build and package](https://fission.rs/docs/build-and-package/overview/)
- [Release and distribute](https://fission.rs/docs/release-and-distribute/overview/)
- [Fission guide for coding assistants (llms.txt)](https://fission.rs/llms.txt)

## Contributing

Fission is open to practical contributions: bug fixes, tests, documentation, examples and platform
work. Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening larger changes.

## License

Apache 2.0. See [LICENSE](LICENSE).
