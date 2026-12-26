<!-- fission-cli-generated-agents:v1 -->

# Fission App Guidelines

These instructions apply when building or reviewing a Fission-based app in this
tree.

## Browser Project Setup and Testing

- Immediately after `fission init`, read generated `AGENTS.md` and any referenced
  `AGENTS.fission.md`. Preserve generated `fission.toml`; use `add-target` to add
  the requested target.
- Use `fission run --target web --project-dir . --port 0 --no-open` or
  `fission site serve --project-dir . --port 0 --no-open`. An optional
  `--mount /repository-name/` serves under that prefix without changing config.
- Wrappers can use `--json --stdin-control`, retain the attached process/stdin,
  and consume the ready event's actual URL. Send `stop` and a newline, close
  stdin, or signal Ctrl+C/SIGTERM; wait for stopped and process exit. Never kill
  listeners by port or trust saved PIDs.
- Serving readiness verifies required local assets. Verify browser rendering and
  development test control with `fission test --target web`; use
  `fission test --target static-site` for static browser smoke tests. Ordinary
  run/serve does not enable a test bridge.
- Failures include bounded build diagnostics and retry arguments. Correct the
  reported prerequisite before retrying. `--startup-timeout-seconds` (1–3600)
  bounds build/readiness. Cleanup affects only the session's owned resources.

## Source-Grounded Work

- Immediately after `fission init`, locate and read this file and its linked
  guidance before editing. It is generated at the nearest enclosing Git root,
  or the app root outside Git. If `AGENTS.md` contains user-authored instructions,
  read those and the generated `AGENTS.fission.md` beside it; preserve both.
- Keep generated `fission.toml` and the scaffold's target/feature organisation.
  Use `fission add-target` for target changes. Edit Rust source and source assets,
  never generated HTML or WASM host output.
- For a website starter, read the app's `WEBSITE.md`. Build and preview the chosen
  target, exercise navigation, direct routes and refresh, and inspect narrow
  (about 390px) and wide (about 1280px) screenshots. Verify links/assets at `/`
  and a GitHub Pages `/repository-name/` mount, including Web WASM loading.
  Pages hosts static files, not a backend. Web starters use hash routes for
  refreshable secondary pages on Pages; local pathname fallbacks are not a
  promise of support by a static host.

- Start from the real app entrypoint, then trace into screens, reusable widgets,
  and lower-level render behaviour before changing UI code.
- For UI reviews, group findings by visible region. Do not stop at a screenshot
  description; trace the component and widget code that creates each issue.
- When a visual problem looks small, keep looking for related spacing,
  alignment, overflow, typography, state, and target-specific issues before
  reporting completion.
- Keep edits scoped to the component, widget, route, shell, or target behaviour
  being changed. Avoid broad cleanup unless it is required for the task.

## Product and UX Principles

- Design for users with limited attention, uncertainty, effort, and motivation.
  Strong product UX is about reducing friction and helping users complete their
  own goals, not only visual polish.
- Use smart defaults when the likely answer is predictable. Defaults should be
  editable, visible, and chosen for the user's benefit rather than to quietly
  advantage the business.
- Give users a truthful sense of progress. Credit real completed work, show what
  remains, and avoid fake progress percentages.
- Demonstrate useful value before asking for account creation, payment, or other
  commitment. The ask should preserve, extend, or personalize something the user
  already understands.
- Move creation before administration where possible: choose, create, see a
  result, then save. Do not manufacture busywork or tedious sunk costs.
- Make genuine consequences of inaction visible without inventing urgency,
  scarcity, guilt, or risk. Prefer neutral labels such as "Continue without
  backup" over shaming labels.
- Provide pricing and plan context with fair comparisons: total cost, cost per
  active user, included usage, time saved, or risk covered. Do not hide the true
  total behind a smaller unit.

## Product-Led Growth and Shareability

- Prefer features that can demonstrate themselves quickly. A good product moment
  should be understandable in a few seconds without a long explanation.
- Build at least one memorable, repeatable product action that can appear inside
  natural user stories, screenshots, short demos, or creator content.
- Let the product itself be the creative: show the problem, the action, and the
  satisfying result directly in the UI.
- Create curiosity ethically. It is fine for a feature to invite "what app is
  that?" moments; it is not fine to mislead users or hide essential information.
- Design shareable outputs, saved states, exports, or previews when they serve
  the user's goal. Do not add viral mechanics that interrupt the core task.

## Visual Design and Progressive Disclosure

- Use a modern, calm visual design with clear hierarchy, strong typography, and
  purposeful spacing.
- Use progressive disclosure. Show the next meaningful action first, then reveal
  advanced options when the user needs them.
- Build responsive UIs by default. At minimum, design and verify mobile and
  desktop layouts rather than assuming one fixed window size.
- Boxes are for grouping related things. If everything is inside a box, boxes
  stop communicating structure and make the interface feel noisy.
- Prefer specific, outcome-oriented actions over generic labels. For example,
  "View 12 results" is usually better than "Search" once the result count is
  known.
- Empty states should explain what is missing, why it matters, and the smallest
  next step the user can take.

## Widget Structure

- Keep Rust source files below 2,000 lines. Refactor into focused modules before
  a file grows past that limit.
- Organize Rust code using production module boundaries: entrypoints, app state,
  routes, screens, reusable widgets, effects/jobs/services, design-system code,
  and test helpers should not collapse into one large file.
- Prefer the Fission CLI for project, target, packaging, and shell scaffolding
  instead of hand-rolling platform boilerplate.
- For multi-platform apps, put the app state, reducers, routes, widgets,
  services, design system, and i18n setup in a shared core. Keep each
  feature-gated shell entrypoint thin: it should configure the shell and run the
  shared core rather than duplicating app behaviour per target.
- Prefer one reusable component per file when introducing app UI.
- Use `fission_component!` as the default authoring API. Its `props` block
  declares parent inputs, its `state` block declares retained component state,
  and its `view` expression composes imported core or third-party widgets.
- Keep app-level user interface inside named `fission_component!` components.
  When a feature needs low-level rendering infrastructure, encapsulate the
  infrastructure in a reusable component and keep product state and actions
  visible in that component's `view` and state scope.
- Add semantics to every interactive widget and to semantic regions where they
  improve navigation, testing, or accessibility.
- In handwritten widget structs, use `#[with_local_state]` for retained local
  widget state. Compose components declare the same state in their `state`
  block. Do not model retained UI state as ordinary mutable struct fields.
- Keep screen modules focused on app state, routing, effects, and composition.
  Move reusable presentation pieces into widget modules.
- Avoid screen-level helper functions that build large `Widget` trees. If a UI
  fragment is meaningful or reused, make it a named widget struct instead.
- Small private helper functions are acceptable for narrow formatting,
  conversion, or leaf construction, but they should not hide reusable component
  boundaries. Avoid functions that return `Widget` when a named widget struct
  would represent the boundary better. Fission is a retained UI; building
  meaningful UI fragments through anonymous functions can hide identity and
  weaken optimizations.

Compose component shape:

```rust
use fission::prelude::*;

fission_component! {
    pub DisclosureSection<()> {
        props { title: String }
        state { open: bool = false }
    }
    view(section, _state, _cx) =>
        Column(
            gap: 8.0,
            children: [
                Button(
                    child: Text(section.title.clone()),
                    key: "toggle",
                    on_press: reduce { section.open = !section.open; },
                ),
                if section.open {
                    Text("The details are visible.")
                } else {
                    Text("The details are hidden.")
                },
            ],
        )
}
```

Use a Compose component's `state` block for retained interface memory and
`GlobalState` for durable product data. In `view(component, state, cx)`, use the
concrete app state type when the component reads product data or binds app
reducers; use `()` only for state-independent components.

## State, Reducers, Routing and Runtime Data

- Choose the smallest state bucket that matches the lifetime and ownership of
  the data.
- Use `GlobalState` for durable app truth: product data, routing, sync,
  persistence, user preferences, shared filters, and values read by distant
  screens.
- Use a Compose component's `state` block for retained UI memory owned by one
  widget identity: open/closed flags, isolated draft text, local selected tabs,
  hoverless interaction state, or a counter-like local value. In handwritten
  widget structs, use `#[local_state]` for the same lifetime.
- Use reducers on `GlobalState` when an action updates app data. Use
  `reduce { ... }` for component-specific transitions; handwritten widgets can
  bind local fields with `ctx.bind_local(...)`.
- Use reducers for explicit state transitions. Match the dispatched action to the
  reducer registration used by the widget.
- Do not store `BuildCtxHandle` or `ViewHandle` in structs, reducers, services,
  async tasks, statics, or other long-lived places. They are build-scope handles.
- Do not mutate `GlobalState` during component conversion. Dispatch actions and
  update state in reducers.
- Do not start network requests, file writes, or host operations during component
  conversion. Request work through effects, jobs, services, capabilities, or
  resources.
- Never block the UI thread while a job, service call, persistence operation,
  network request, export, or other host operation is running. Dispatch the work
  through an asynchronous effect, job, service, capability, or resource; retain
  an explicit loading state; and render either a product-specific loader or
  Fission's built-in spinner until the operation completes or fails.
- For local-state components rendered from dynamic, reorderable, insertable, or
  filterable data, assign stable widget identities with
  `.id(WidgetId::explicit(...))`. Use a durable data id, not the list index.
- In Compose child collections, use `for item in items { Component(item, key:
  item.id) }`; the `key` is required and scopes retained component state. Do not
  call Compose identity helpers manually for ordinary repeated children.
- When responsive branches construct retained-state components, use
  `Responsive::new_with_id(id, || fallback)` and the matching
  `case_min_width_with`, `case_max_width_with`, or `case_between_with` methods.
  These construct every branch beneath a stable semantic identity without an
  application dependency on `fission-compose`.
- Do not pad production UI with fixture, mock, or demo data. Production paths
  should render persisted data, an explicit empty state, or a clear error state.
- Keep fixture parsing, fixture environment variables, and test-only data inside
  test infrastructure.
- When adding routed screens, verify the frontend route shape and any backend or
  deep-link route shape intentionally match.
- Use Fission's native Router and RouterParams (https://fission.rs/reference/widgets/router/). This ensures routing behaves consistently across ios, android, windows, linux, mac, terminal, static and server rendered sites

## Design System

Fission supports Adobe's Design System Package (DSP). Use DSP JSON as the design
source, generate the Rust design-system type at build time, and read generated
tokens from the active Fission environment at runtime.

- Prefer a generated Fission design system and its tokens over hard-coded sizes,
  colors, typography, spacing, radii, shadows, or component properties.
- Hard-coded visual values are acceptable only for narrow one-off geometry that
  is not part of the app's design language.

Use these Fission defaults as the starting point for a custom design system:

- Copy `dsp.json` from
  <https://github.com/fission-ui/fission/blob/main/crates/core/fission-theme/design/default/dsp.json>
  into the app, for example at `design/dsp.json`.
- Copy `tokens.json` from
  <https://github.com/fission-ui/fission/blob/main/crates/core/fission-theme/design/default/tokens.json>
  into the app, for example at `design/tokens.json`.
- Customise the checked-in copies. Do not parse the upstream default files at
  runtime.
- Follow the official design-system example:
  <https://github.com/fission-ui/fission/tree/main/examples/todo-design-system>.

Add the code generator as a build dependency. Use the dependency source that
matches this repository, and keep it version-aligned with the Fission runtime.
Do not leave a path dependency in place unless that path exists in this checkout.

Outside the Fission source workspace, prefer the published crate pinned to the same Fission revision used by the app:

```toml
[build-dependencies]
fission-design-system-codegen = { version = "0.16.0" }
```

Generate a typed design system from the copied DSP file in `build.rs`:

```rust
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=design/dsp.json");
    println!("cargo:rerun-if-changed=design/tokens.json");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dsp_path = manifest_dir.join("design/dsp.json");

    // An application design system customizes the components it cares about;
    // any recipe it leaves out is inherited from Fission's default system.
    fission_design_system_codegen::generate(
        fission_design_system_codegen::Config::new(dsp_path)
            .out_file("app_design_system.rs")
            .type_name("AppDesignSystem")
            .crate_path("fission::theme"),
    )
    .expect("failed to generate AppDesignSystem from design/dsp.json");
}
```

Include the generated type and install it on app startup:

```rust
use fission::prelude::*;

include!(concat!(env!("OUT_DIR"), "/app_design_system.rs"));

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppState {
    theme_mode: DesignMode,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            theme_mode: DesignMode::Light,
        }
    }
}

impl GlobalState for AppState {}

fn main() -> anyhow::Result<()> {
    DesktopApp::<AppState, _>::new(App)
        .with_design_system::<AppDesignSystem>(DesignMode::Light)
        .with_sync_env(|state: &AppState, env: &mut Env| {
            env.theme = AppDesignSystem::theme(state.theme_mode);
        })
        .run()
}
```

Inside components, read colors, spacing, typography, radii, and component
styling from `cx.view.env().theme`:

```rust
fission_component! {
    pub Dashboard<AppState> {}
    view(_dashboard, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } =>
    Container(Text("Dashboard"))
        .bg(tokens.colors.background)
        .padding_all(tokens.spacing.xl)
}
```

Do not guess token names. Inspect the generated Rust output or the copied DSP
and tokens files before wiring new design values.

## Theme and Locale Synchronisation

Theme and locale are app-wide presentation inputs. Keep user-controlled choices
in `GlobalState`, then mirror them into `Env` with `.with_sync_env(...)`.

```rust
DesktopApp::<AppState, _>::new(App)
    .with_env(create_env()?)
    .with_design_system::<AppDesignSystem>(DesignMode::Light)
    .with_sync_env(|state: &AppState, env: &mut Env| {
        env.locale = state.locale.clone();
        env.theme = AppDesignSystem::theme(state.theme_mode);
    })
    .run()
```

Use `.with_sync_env(...)` only for app-wide presentation inputs such as theme,
locale, and similar environment values. Do not use it for network loading, file
writes, job startup, or ordinary domain data.

## Internationalisation

Follow the Fission theming and i18n guide:
<https://github.com/fission-ui/fission/blob/main/website/content/legacy/docs/guides/theming-and-i18n.mdx>.

- Include an i18n setup from the start with at least two languages. Always
  include English. If the system default language is not English, add that
  language too; if it is English, add Spanish as the second language.
- Do not hard-code user-facing text inside reusable widgets.
- Use stable translation keys based on meaning, not on the current layout.
- Keep translations in checked-in files and embed them with `include_str!` unless
  the app has a stronger reason to load translations dynamically.
- Parse translation files into `HashMap<String, String>`, wrap each map in a
  `TranslationBundle`, and add it to `env.i18n`.
- If the user can change language, store the current locale in `GlobalState` and
  mirror it to `env.locale` in `.with_sync_env(...)`.
- Test long translated strings, not only short English labels.

Example translation files:

```yaml
# i18n/en-US.yaml
settings.title: "Settings"
settings.theme.light: "Light"
settings.theme.dark: "Dark"
settings.language.english: "English"
settings.language.spanish: "Spanish"
```

```yaml
# i18n/es-ES.yaml
settings.title: "Configuracion"
settings.theme.light: "Claro"
settings.theme.dark: "Oscuro"
settings.language.english: "Ingles"
settings.language.spanish: "Espanol"
```

Add a YAML parser if the app uses YAML translation files:

```toml
[dependencies]
serde_yaml = "0.9"
```

Load bundles into `Env`:

```rust
use std::collections::HashMap;

use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

fn load_bundle(locale: &str, raw_yaml: &str) -> anyhow::Result<TranslationBundle> {
    let messages: HashMap<String, String> = serde_yaml::from_str(raw_yaml)?;

    Ok(TranslationBundle {
        locale: Locale::from(locale),
        messages,
    })
}

fn create_env() -> anyhow::Result<Env> {
    let mut env = Env::default();

    env.i18n
        .add_bundle(load_bundle("en-US", include_str!("../i18n/en-US.yaml"))?);
    env.i18n
        .add_bundle(load_bundle("es-ES", include_str!("../i18n/es-ES.yaml"))?);

    Ok(env)
}
```

Render translated text with keys instead of literals:

```rust
Text::new(TextContent::Key("settings.title".into()))
```

For SSR and Static site targets, seed `Env` with the same bundles. Resolve the
locale from request or build context in the shell instead of making individual
widgets guess.

## Source References

- Design-system example directory:
  <https://github.com/fission-ui/fission/tree/main/examples/todo-design-system>
- Design-system example `build.rs`:
  <https://github.com/fission-ui/fission/blob/main/examples/todo-design-system/build.rs>
- Design-system example `main.rs`:
  <https://github.com/fission-ui/fission/blob/main/examples/todo-design-system/src/main.rs>
- Design-system guide:
  <https://github.com/fission-ui/fission/blob/main/website/content/legacy/docs/guides/design-system.mdx>
- Theming and i18n guide:
  <https://github.com/fission-ui/fission/blob/main/website/content/legacy/docs/guides/theming-and-i18n.mdx>
- State, handles, and providers guide:
  <https://github.com/fission-ui/fission/blob/main/website/content/legacy/docs/guides/state-handles-and-providers.mdx>
- Default DSP package:
  <https://github.com/fission-ui/fission/blob/main/crates/core/fission-theme/design/default/dsp.json>
- Default token file:
  <https://github.com/fission-ui/fission/blob/main/crates/core/fission-theme/design/default/tokens.json>

## Validation

- Run `fission fmt` before handing off code changes. It formats Rust and the
  widget trees in `fission_component!`. Use `fission fmt --check` in CI.
- Run the narrowest compile or test command that exercises the changed app,
  widget crate, route, or target shell.
- Use the Fission LiveTest API for end-to-end UI tests:
  <https://fission.rs/docs/cookbook/write-a-live-ui-test/>.
- For visual UI work, use a client such as `curl` to send `/cmd` requests to the
  LiveTest API when needed, drive the app like a user, take screenshots, and
  inspect those screenshots before calling the UI production-ready.
- For UI changes, verify a real rendered target when possible, and check mobile
  and desktop layouts when the screen is responsive.
- For same-session Web viewport tests, compile with `FISSION_WEB_TEST_CONTROL=1`
  on the Web build command, serve the bundle through the existing Web server,
  and retain `LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())`.
  Use `client.simulate_resize(width, height)` for owned Chromium CSS viewport
  changes and `client.capture_screenshot_png()` after acknowledgement/paint.
  The opt-in `__FISSION_TEST__.frame` getter describes a successful submitted
  layout frame; production builds omit test control. Raw Web bridge resize has
  no host authority and returns `unsupported_host`. Static DOM browser sessions
  need no bridge; native resize retains logical viewport semantics.
- If docs or configuration target names are changed, keep terminology consistent
  with Fission's public target names: `macOS`, `Windows`, `Linux`, `Web`,
  `Android`, `iOS`, `Terminal`, `Static site`, and `SSR`.

## Browser website review loop

After initialisation, read this generated `AGENTS.md` and referenced
`AGENTS.fission.md` before editing. Retain generated `fission.toml` and use
`fission add-target` for browser targets. Build/review the Rust/Fission website:

```sh
fission test --visual-review --target static-site --project-dir . --output-dir review --json
fission test --visual-review --target web --project-dir . --route / --route /details/ --output-dir review --json
```

Inspect `review/review.json` and the real PNGs at 390, 800 and 1280 CSS pixels.
Fix the responsible Rust/Fission widget/route or intended site CSS, then rerun.
Select Web/custom-site routes explicitly; undiscovered routes are not reviewed.
Use `--mount /repository-name/` when testing a matching app navigation base.
Treat incomplete/unsupported cases and partial geometry limitations truthfully;
geometry warnings do not prove visual failure and only cause failure with
explicit `--strict`. Runtime/required-resource and incomplete capture failures
remain blocking. Nonuniform pixels only prove capture content; even exit 0
requires human/agent image inspection. Do not switch UI
frameworks or reauthor configuration to bypass a review failure.
