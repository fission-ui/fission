# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.17.0] - 2027-01-01

Fission 0.17 lets you keep the HTML your server rendered and give individual
parts of it their own Rust jobs, state and event handlers. It also brings
Compose formatting to the CLI, richer tables, custom desktop title bars and
improvements to text input, scrolling and accessibility.

[Walk through the product gallery](https://fission.rs/blog/fission-0-17-0-browser-islands/)
· [Storefront source](https://github.com/fission-ui/fission/tree/v0.17.0/examples/storefront-islands)
· [Changelog](https://github.com/fission-ui/fission/blob/v0.17.0/CHANGELOG.md)
· [All changes since 0.16.0](https://github.com/fission-ui/fission/compare/v0.16.0...v0.17.0)

### Added

- **Interactive SSR pages** - Run async jobs, handle their results and
  cancel work from Rust browser islands. Keep a server-rendered form or
  gallery usable before the module loads. Islands can share one WebAssembly
  download, opt into shared page state or scoped routing, and defer startup
  until the control approaches the viewport.

- **Browser controls** - Subscribe to size, visibility, scroll and network
  changes, receive file drops and control native video. Use the same Web
  providers for capabilities such as clipboard, file picking and camera
  access. Build responsive grids and style native HTML controls with typed
  widget properties. [Islands and site layout](https://github.com/fission-ui/fission/pull/331).

- **Compose formatting** - Run `fission fmt` to format Rust files and the
  widget trees inside `fission_component!`. Use `fission fmt --all --check`
  in CI or `fission fmt --stdin --stdin-filepath src/lib.rs` in an editor.

- **Web accessibility** - Buttons, labelled inputs and other visible controls
  in a canvas app are available to assistive technology before the first
  click. Focus and actions go through Fission. Text entry still uses the
  browser editor. This works without [enabling LiveTest](https://github.com/fission-ui/fission/blob/v0.17.0/docs/browser-test-control.md).

- **Original SSR query** - Use `ServerRequest::raw_query()` to read repeated
  parameters in their original order and encoding. The `query` map keeps the
  last value for each name. If you construct a request with a struct literal,
  add `raw_query: None` or supply the query without its leading `?`.
  `ServerRequest::get` and `ServerRequest::post` need no changes.

- **Web LiveTest** - Use `LiveTestClient::long_press_selector` to hold a
  touch on a control, for example to open the paste menu on an empty field.

- **Rich data table cells** - Use `DataTable::with_rich_rows` to mix text and
  Fission widgets in aligned, semantic table cells. Rich rows keep cell
  actions separate from checkbox selection. Localise the checkbox labels,
  give the controls stable identifiers and align different cell heights.
  Existing text rows still work without changes.

- **Text to speech** - `fission_shell_winit::speech` speaks text with the
  configured platform voice and reports word timing where supported
  (`SpeechEvent::Word`, UTF-16 ranges). Portable messages live in
  `fission_core::platform_speech`. Android uses `TextToSpeech` through the
  generated `FissionSpeech.java` helper (word events require Android 8 or
  later and engine support). It can run from the
  app (`AndroidSpeechHost::new`) or from another component such as an
  accessibility service (`AndroidSpeechHost::from_context`). iOS uses
  `AVSpeechSynthesizer` (`AppleSpeechHost`), on the main thread and through
  the app's audio session. Other platforms report `unsupported` for now.

- **Custom desktop title bars** - Opt out of native decorations with
  `DesktopApp::with_decorations(false)`, compose a native `WindowDragRegion`,
  and request minimize, maximize, restore or close through `WINDOW_CONTROL`.
  Read the observed maximization state from `Env.window.maximized`. Interactive
  descendants retain their configured minimum pointer targets.

### Changed

- **Scrolling and timers** - Reuse the widget tree when only the scroll
  offset changes. The optional GPU compositor can reuse retained layers
  during scrolling. Use `TimerResource::coalesce_missed_ticks()` to request
  a single update after a delay instead of replaying every missed interval.
  Existing timers still catch up by default.

- **Rendering** - The CPU and GPU renderers use Fission's Vello 0.5
  packages. GPU rendering, the compositor and 3D now use wgpu 30. WebGPU
  screenshot capture waits for its own copy to finish.

### Fixed

- **Mobile** - Keep Android text input tied to the live GameActivity
  editor, respect system bars and cutouts and handle accessibility service
  disconnects. On iOS, keep redrawing after launch and handle optional
  keyboard traits when a field gains focus.

- **Generated projects** - Compose accepts the unnamed binding in the
  counter generated by the 0.16.0 CLI. You can upgrade the framework
  without replacing your generated app.

- **Text editing** - Commit Web IME text once, distinguish a touch drag
  from a long press and use the Android system clipboard for text actions.
  Island updates preserve in-progress number and range input.

- **Pointer input** - Keep button captions and hover-only press targets
  stable across frames. Scrolling moves unchanged Web text links without
  replacing their browser elements.

- **Web calendar** - Opening a `DatePicker` or rendering a `Calendar` no
  longer panics when an app builds without the charts feature.

- **CLI** - Preserve edits to generated `AGENTS.md` files when re-running
  `fission init`. Keep mapped Windows project paths usable in `fission run`.

- **Compose and tooltip identities** - Give controls their own Compose node ID
  while they convert to widgets, so sibling controls don't register anchors
  or motion under their parent's ID. Preserve both `id:` and `.id(...)`.
  Tooltips honour explicit IDs and allocate separate, stable trigger and
  portal identities when no ID is supplied. A repeated Compose key now shows
  the same local diagnostic as a duplicate widget ID, before the rejected
  component can register actions or overlays.

- **Icon identity scopes** - Allocate an icon's private paint nodes from its
  own stable identity, avoiding collisions between independently identified
  icons when their caller's lowering scope is re-entered.

- **Duplicate widget identities** - Keep the original widget, its parent and
  siblings working. Only the conflicting widget is replaced with a red error
  icon, including in release builds. Hover or keyboard-focus the icon to see
  the duplicate ID and nearby control labels. Terminal renders `[!]` in the
  same slot. The log includes the widget path without reading text-input
  values. Static site and SSR rendering still return a lowering error, and
  browser islands report it through their error bridge. Custom hosts can use
  `LoweringContext::try_into_ir()` to reject invalid trees explicitly.

- **Desktop title-bar input** - Preserve native navigation keys and literal
  Space activation, keep button capture stable when the focus ring changes,
  and avoid starting a window drag from a child control's expanded hit area.

- **Writable file handle lifecycle** - Applications can explicitly release a
  picked or restored save-file handle after the last write, dropping retained
  host handles without deleting the file or its persisted browser grant.

### Migration notes

- Install the CLI with `cargo install cargo-fission --version 0.17.0 --locked`.
  Update your Fission dependencies, including test and design-system tools,
  to `0.17.0` together. Keep the feature flags for your targets. Install
  `rustfmt` with `rustup component add rustfmt` for `fission fmt`.
- If you construct `ServerRequest` or `TimerResource` with a struct literal,
  supply `raw_query: None` or `missed_tick_policy: TimerMissedTickPolicy::CatchUp`,
  respectively, to retain the previous behaviour. The constructors already
  supply these defaults.
- If you depend directly on the scene2d, scene3d, game, physics or Rapier
  crates, pin them to `=0.1.0-alpha.2`. The unchanged `fission-assets` and
  `fission-scene` remain at `=0.1.0-alpha.1`. Apps enabling these features
  through `fission` get the matching dependencies automatically.
- If your renderer passes wgpu types to Fission, use wgpu 30. Applications
  that only use Fission widgets don't need a direct GPU dependency.
- If you construct `Text`, `RichText`, `TextInput`, `LayoutInputNode` or
  `DrawRichText` directly and specify every field, add `display_breaks: vec![]`
  for the previous wrapping behaviour. These breaks affect layout without
  changing the underlying string.

### Platform limits

- Browser permissions, secure contexts and the available device APIs still
  govern island capabilities. Keep a fallback where a provider is unavailable.
  Web SQLite requires cross-origin isolation and persistent browser storage.
- Speech is available on Android and iOS. Word timing depends on the system
  voice. Native window dragging and window controls depend on the desktop
  environment.

## [0.16.0] - 2026-11-13

### Added

- **Compose authoring** - `fission_component!` provides explicit `props` and
  retained `state`, named `view` scopes, synchronous `reduce` handlers and
  asynchronous `effect` requests. Effects require `on_ok` and `on_err` handlers;
  `on_start` is optional. Effect arguments are owned snapshots rather than live
  component, global-state or reducer-context handles.
- **Goal-oriented documentation** - The Compose-first documentation site teaches
  complete applications with interactive checkpoints extracted from each
  tutorial's source. Static site examples build actual HTML sites, and legacy
  documentation URLs remain available.
- **Alpha 2D and 3D scenes** - Opt-in retained `scene2d` and `scene3d`
  capabilities provide closed scene IR, validation, culling, picking, typed
  interaction, batching, static glTF/GLB import, and GPU-composited 3D
  viewports. The intended import paths are `fission::scene2d` and
  `fission::scene3d`.
- **Deterministic game runtime** - The opt-in `game` capability adds one
  fixed-step state and clock authority, device-independent input, explicit
  random streams, versioned snapshots, replay, and headless test control.
- **Optional physics providers** - `physics-rapier2d` and
  `physics-rapier3d` independently enable Rapier behind Fission-owned physics
  contracts; applications that enable neither do not compile Rapier.

### Changed

- **Documentation builds** - Compile each uncached checkpoint once, package the
  exact compiled artifact and reuse integrity-checked complete preview packages.
  Stable generated projects, inherited Cargo profiles and bounded independent
  compilation/packaging concurrency avoid unnecessary rebuilds. `wasm-opt` is
  optional; Rust release optimisation remains enabled.
- **Published dependencies** - Use distinct registry releases containing the
  required winit browser-command API and Vello WebGPU upload corrections rather
  than relying on unpublished changes under existing package versions.

### Fixed

- **Retained state and editing** - Keyed lazy rows establish identity before
  component construction and preserve state/actions when reordered. Text editing
  resets stale sessions and keeps the end caret visible after whole-value
  replacement and responsive viewport changes.
- **Web storage and LiveTest** - Abandoned SQLite transactions roll back without
  cancelling healthy background tabs. Read permissions no longer implicitly
  authorise state-changing PRAGMAs. LiveTest memory adapters work without dynamic
  JavaScript code generation.
- **Rendering and native capabilities** - Preserve styled text fallback and
  software backdrop effects, respect constrained Metal varying limits, correct
  provider-backed document ownership and keep Android PDF copying off the UI
  thread. Android notification scheduling preserves its receipt identity.
- **Fresh documentation builds** - Generated Static site tutorials respect
  Cargo's network policy instead of forcing uncached CI builds offline.

### Migration notes

- Update the CLI and stable Fission dependencies to `0.16.0`. See
  [`docs/release-0.16.0-readiness.md`](docs/release-0.16.0-readiness.md) for the
  keyed lazy-row builder signature, explicit Web SQLite provider construction,
  intentional PRAGMA permissions and Android generated-bridge migration.
- The new scene, game, and physics APIs are alpha and opt-in. Existing
  applications require no changes. Alpha crates use exact prerelease versions
  such as `=0.1.0-alpha.1`; breaking alpha updates will be recorded here with
  their required source changes.
- The legacy `three-d` feature remains an alias during this alpha. New code
  should enable `scene3d` and use `fission::scene3d`.

## [0.15.1] - 2026-10-05

### Added

- **Cross-platform file system** - The opt-in `filesystem` capability gives reducers direct native paths and provider-backed directory locations for listing, metadata, streamed reads, byte or stream writes, directory creation, removal, permission checks, and release. Native paths use the process's operating-system permissions without a Fission sandbox. Desktop and mobile shells can use platform folder pickers; Web uses the modern File System Access API and can persist granted handles—not file contents—in IndexedDB for later restoration.
- **Production-ready design foundations** - Tidewater is the new default design system, joined by Graphite and Ember presets, compact/comfortable/spacious density, paired colour roles, minimum hit-target policy, loading and busy states, responsive breakpoints, layer tokens, and an opt-in native platform look.
- **Richer rendering and motion** - The Vello backend moves to the sparse-strips renderer and WGPU 29. The retained render model adds per-corner radii, per-edge borders, sweep gradients, blend modes, backdrop colour filters, path placement, stroke trim, and animated dash offsets.
- **Interactive charts** - Charts add tooltips, axis pointers, hover emphasis, legend selection, wheel and slider data zoom, brushing, keyboard navigation, assistive descriptions, and animated line and bar updates.
- **Complete component catalogue** - The widget gallery now gives every supported component its own navigable page, working examples, responsive coverage, theme and density controls, and maintained visual baselines.

### Changed

- **Default visual language** - Fission applications now start with the Tidewater look at compact density. Controls, cards, overlays, status surfaces, selection controls, pickers, timelines, progress indicators, and navigation widgets derive their presentation from design-system tokens and component recipes.
- **Safer advanced widget authoring** - Direct IR authoring uses the public `LoweringContext` surface and lexical `with_scope(...)` identity scoping, keeping custom and first-party widgets on the same closed IR contract.
- **Filesystem transfer model** - Desktop transfers stream incrementally, Web file reads are lazy and chunked, synchronous picker failures reach reducers, and applications can tune the stream chunk size instead of accepting a fixed buffer policy.
- **Documentation and examples** - The product site, crate directory, guides, component reference, examples, and Spanish pages have been refreshed around real application outcomes and the current framework APIs.

### Fixed

- **Widget interaction completeness** - Split view dividers dispatch drag resize updates; editable fields submit on Enter and cancel on Escape; file upload exposes visible and semantic errors; calendar navigation uses labelled icon buttons; combobox placeholders render; date-range spacing follows the active theme; and data-table headers span the table width.
- **Text and layout fidelity** - Wrapped text paints at the measured wrap points, aligned text uses its own box, single-line text no longer double-counts leading, controls centre content consistently, stacks retain natural size, and nested percentage constraints settle correctly.
- **Overlay and input reliability** - Popovers, context menus, selection menus, drawers, and nested portals preserve correct stacking and dismissal. Focus, hover, drag-and-drop, touch handles, scrollbars, and implicit widget identities remain stable as retained trees change.
- **Web and platform reliability** - WebGPU rendering sizes work dynamically, LiveTest browser builds are fingerprinted, native text scale is preserved on Windows, and Android/iOS folder grants retain platform lifecycle semantics.

### Migration notes

- Update Fission dependencies and the CLI to `0.15.1`:

  ```toml
  fission = { version = "0.15.1", default-features = false, features = ["desktop"] }
  ```

  ```sh
  cargo install cargo-fission --version 0.15.1 --locked
  ```
- The default design system is now Tidewater at compact density. Install an explicit design system, density, or platform look when an application must preserve different visual defaults.
- `CircularProgress::size` and `thickness`, `RefreshIndicator::stroke_width` and `indicator_size`, and the `TimelineLayout` sizing fields are now `Option<f32>`; `None` uses the active design system.
- Public structs gained optional design, semantics, environment, slider, combobox, and file-upload fields. Struct literals should use `..Default::default()` unless they intentionally initialize every field.
- The filesystem capability is opt-in. Add it with `fission add-capability filesystem --project-dir .`; applications only pay its compile and package cost when enabled.

## [0.15.0] - 2026-10-05

### Fixed in 0.15.1

- **Incomplete registry publication** - The initial crates.io publication stopped before the user-facing framework and CLI crates were uploaded because the `fission-theme` package build expected a source-only test fixture. Use `0.15.1`, which makes test-fixture generation conditional in packaged builds and publishes the complete dependency graph.

## [0.14.1] - 2026-08-26

### Fixed

- **Installable crates.io dependency graph** - Published Fission crates now require `fission-winit 0.30.13-fission.3` and `fission-vello 0.6.0-fission.3`, which contain the IME, WebGPU diagnostics, workload sizing, and buffer-sizing APIs used by Fission. `cargo install cargo-fission --version 0.14.1 --locked` no longer resolves older fork packages that cannot compile the released shell.
- **Registry-equivalent release CI** - The workspace no longer replaces Winit, Android Activity, or Vello with Git or vendored path sources. Web, Android, iOS, and CLI checks therefore compile the same external crates that downstream users receive.

### Changed

- **Published dependency boundary** - CI rejects workspace `[patch]`/`[replace]` sections and external Git or `third_party` path dependencies in publishable Fission manifests, preventing local dependency overrides from masking an unusable release.

### Migration notes

- Update Fission dependencies and `cargo-fission` to `0.14.1`. No application source changes are required from 0.14.0.
- Fission 0.14.0 should not be used: crates.io consumers can resolve fork versions that lack APIs required by its published shell crates.

## [0.14.0] - 2026-08-25

### Added

- **Coherent cross-shell navigation** - Applications can read one `RouteLocation` and push, replace, traverse, or reload history without adopting the built-in `Router`. Web applications support path and hash routes, deployment base paths, initial deep links, and browser back/forward navigation.
- **Semantic links** - `Link`, `Pressable`, `SemanticsRegion`, and custom widgets can expose a complete `Hyperlink`. Web canvas output projects it to a real DOM anchor, while Static site and SSR emit ordinary `<a>` elements with targets, relationship metadata, downloads, and popover targets.
- **Opt-in SQLite storage** - The portable Store API provides typed scoped values, prefix listing, and atomic batches. A separate SQL API exposes parameterized statements, typed rows, migrations, and passable multi-step transactions across native, Web/OPFS, Terminal, and SSR targets without adding SQLite to applications that do not enable storage.
- **Complete text editing model** - `TextEditingValue`, validated positions and ranges, directional selections, composition, commands, formatters, editing and scrolling controllers, forms, validation, autofill metadata, and payload-preserving typed actions now share one cross-platform transaction pipeline.
- **Coordinated text selection** - `SelectionRegion` selects across retained `Text` and `RichText` nodes with word and paragraph selection, keyboard extension, exclusions, copy, desktop context menus, and adaptive touch handles, magnifier, toolbar, and edge scrolling.
- **Expanded typography** - Text styles now include fallback families, locale, word spacing, decoration variants, shadows and paints, OpenType features and variable axes, baseline and leading policy, line breaking, hyphenation, and nonlinear accessibility scaling.

### Changed

- **One retained paragraph authority** - Measurement retains final lines, glyph clusters, caret stops, selection rectangles, inline placements, constraints, and size. Painting, hit testing, editing geometry, scrolling, IME placement, and accessibility consume that shared result.
- **Adaptive multiline input defaults** - Multiline input begins at the top, fills the available field height, shows scrollbar chrome by default, and hides the collapsed touch caret handle unless an application explicitly enables it.
- **Platform-native text sessions** - Web synchronizes a hidden native control, Android uses GameActivity text input, iOS uses a native text view, and desktop IME and accessibility entry points all feed the same editing pipeline.

### Fixed

- **Scroll lifecycle isolation** - Runtime scroll offsets are reset before layout when a retained scroll identity is reused by content whose declared scroll state has changed, preventing one screen's offset from leaking into the next screen.
- **Deep-link and history consistency** - Initial Web locations, hash changes, history traversal, external deep links, and custom route handlers now enter the same shell-neutral route contract.
- **First-frame text layout** - Nested percentage and maximum-width constraints no longer require a viewport resize before text wraps and paints correctly.
- **Composition and controlled-value fidelity** - Composition commit and cancellation, complete-value correction/autofill, selection, undo/redo, focus changes, secure entry, and multiline caret visibility retain the correct value and context.
- **Multiline newline visibility** - Pressing Enter no longer scrolls a short multiline editor enough to hide its preceding line before the next character is typed.
- **Scrollbar interaction** - Scrollbar thumbs use bounded proportional geometry, retain compact visuals with a wider interaction target, and support clicking above or below the thumb to jump and begin dragging.

### Migration notes

- Update Fission dependencies and `cargo-fission` to `0.14.0`.
- Storage remains opt-in. CLI-managed applications can run `fission add-capability storage`; Cargo-managed applications enable `store-sqlite-native` or `store-sqlite-web` for the intended targets.
- Existing `with_route_handler` integrations remain supported. Applications may use Fission's `Router`, a custom router, or a third-party router over the shared route and navigation contracts.
- Existing string-controlled `TextInput::value` fields remain supported. Use `editing_value` when an application must control text, directional selection, and composition atomically.

## [0.13.0] - 2026-08-24

### Added

- **Automatic stable widget identity** - Every authored widget now receives a deterministic identity derived from the application root, structural child path, child slot, and widget kind. Applications no longer need to assign IDs throughout an ordinary static interface.
- **Configurable application roots** - Desktop, Web, mobile, Winit, and Terminal shells expose `with_root_id(...)` for multiple independent mounts or applications that require an explicit identity namespace.

### Changed

- **Collection identity contract** - Unidentified collection items retain identity and local state by position. An explicitly identified item and its automatically identified descendants follow that logical item through insertion, removal, filtering, and reordering. Mixed collections preserve both rules.
- **Sole Apache 2.0 license** - Fission is now licensed exclusively under Apache License 2.0. This replaces the previous MIT license; it is not a dual-license declaration. Third-party dependencies and bundled font assets retain their respective upstream licenses.

### Fixed

- **Local-state identity gaps** - `#[local_state]` now shares the application-root identity namespace, remains isolated across roots and mixed keyed/unkeyed collections, and is pruned when its widget disappears.
- **Stable wrapper internals** - Action scopes, custom wrappers, shell overlays, inline widgets, input prefix/suffix widgets, responsive fallbacks, and other internally composed nodes derive stable identities without renumbering unrelated authored widgets.

### Migration notes

- Update Fission dependencies and `cargo-fission` to `0.13.0`.
- Remove most manually assigned IDs that exist only to make ordinary static widgets stable. Keep explicit IDs on logical items in reorderable or filterable collections and on widgets addressed directly by application code.
- Consumers redistributing Fission must comply with Apache License 2.0 and include the license as required by its redistribution terms.

## [0.12.0] - 2026-08-23

### Added

- **InteractiveViewer** - Graphical applications can pan, pinch, magnify, wheel, and inertially move an arbitrary retained widget subtree through a backend-neutral camera with controlled or runtime-owned transforms, boundaries, clipping, axis policy, and typed interaction callbacks.
- **InfiniteCanvas** - A declarative node-and-edge editor built on `InteractiveViewer` adds stable node and edge identities, grids, straight and cubic edges, selection, marquee, snapping, movement, resizing, precise edge hits, transformed accessibility bounds, and an example for desktop, mobile, and Web.
- **Complete pointer contact data** - Pointer events now retain pointer identity and kind, cancellation, scroll phase and delta mode, and multiplicative magnification. The shared test driver can inject the same detailed input on native and Web targets.
- **Widget traversal and scoped action resolution** - `Widget::kind()` and depth-first `Widget::visit()` expose read-only authoring-tree inspection. Scoped handlers can explicitly handle an action or forward a replacement envelope while preserving target and runtime input.
- **Selective browser defaults** - Web applications continue to own browser input by default and can opt specific categories into native browser handling with `BrowserDefaults`.

### Changed

- **Breaking pointer event shape** - `PointerEvent::Down`, `Move`, and `Up` include `pointer_id` and `kind`; `Scroll` includes `delta_mode` and `phase`; and the enum adds `Cancel` and `Magnify`. Downstream constructors and exhaustive matches must adopt the new fields and variants.
- **Breaking scoped-handler result** - `ScopedActionHandler` callbacks return `ScopedActionResolution::Handled` or `ScopedActionResolution::Forward(...)` instead of `Result<()>`.
- **Graphical capability gating** - `InteractiveViewer` and `InfiniteCanvas` are exposed by `desktop`, `android`, `ios`, `mobile`, and `web`. Static site, SSR, and Terminal-only builds do not expose them.
- **Web editing ownership** - Fission implements platform-correct selection, copy, cut, paste, context-menu, and keyboard editing behavior while browser defaults remain deny-by-default unless explicitly enabled.

### Fixed

- **WebGPU startup and large-frame rendering** - Browser rendering reports diagnostics to the console, validates WebGPU before presentation, uses opaque surface presentation correctly, sizes Vello buffers from actual frame work, and avoids blank output at larger window sizes.
- **Web pointer semantics** - Secondary clicks remain secondary clicks, all touch contacts retain their identities, cancellations clean up active interactions, and mouse/touch hover and drag state no longer become stuck.
- **Centered press feedback** - Composite scale and rotation effects preserve the visual center instead of shifting controls toward the top-left.
- **Deterministic scoped forwarding** - Forwarded actions bypass the scoped handler that forwarded them, and ambiguous multiple forwards are rejected instead of recursing or silently selecting one.
- **Intrinsic flyout sizing** - Dropdown and flyout content keeps its intrinsic height instead of stretching to the full Web viewport.

### Migration notes

- Update Fission dependencies and `cargo-fission` to `0.12.0`.
- Update direct `PointerEvent` constructors and exhaustive matches for `pointer_id`, `PointerKind`, `PointerEvent::Cancel`, scroll `PointerPhase`/`ScrollDeltaMode`, and `PointerEvent::Magnify`.
- Update scoped action handlers to return `ScopedActionResolution::Handled`, or `Forward(envelope)` when the action should continue through normal dispatch.
- Graphical applications receive the `interactive-canvas` capability through their normal target feature. Mixed graphical and document-target packages may resolve the feature through Cargo feature unification, while Static site, SSR, or Terminal-only packages cannot import the widgets.
- Web applications that intentionally want a browser-owned behavior can pass a composed `BrowserDefaults` policy to `WebApp::with_browser_defaults(...)`. The default remains `BrowserDefaults::NONE`.

## [0.11.1] - 2026-08-17

### Added

- **Web LiveTest transport** - `LiveTestClient::launch_browser` drives a test-built Fission Web application in Chromium through the same commands, semantic selectors, deterministic clock, text queries, and semantic-tree responses used by native live tests.
- **Browser screenshots and waits** - Web LiveTests can use bounded selector, text, and motion waits plus browser-page PNG capture without adding Playwright, Selenium, or another test vocabulary.

### Changed

- **Stronger Web target testing** - `fission test --target web` now builds a test-control-enabled WASM application, launches isolated headless Chromium, pumps the real Web event loop, and queries the running Fission semantic tree.

### Fixed

- **Reliable Web test serving** - The temporary browser server serves JavaScript modules with the correct MIME type, accepts renderer diagnostics, keeps accepting after individual request failures, and uses blocking accepted sockets on platforms where listener flags are inherited.

### Migration notes

- Update Fission dependencies and `cargo-fission` to `0.11.1`. Existing native LiveTest code remains source-compatible. Web suites use `LiveTestClient::launch_browser(BrowserTestOptions::new(url).fission_canvas())` against output built by `fission test --target web` or another build with Web test control enabled.
- The first release targets Chromium. It injects deterministic Fission input events rather than claiming browser-trusted input, exposes the Fission semantic tree rather than DOM selectors, and captures the browser page rather than reading back a WebGPU texture.

## [0.11.0] - 2026-08-13

### Added

- **Universal text-input event data** - Every `TextInput` edit now preserves the bound action and delivers an `UpdateTextInput` through `ReducerContext::input.text_change()`. The event contains the complete text, target widget ID, caret, and selection anchor.
- **Cross-shell text-edit contract** - Native keyboard and IME edits, desktop accessibility edits, Web edits, and interactive SSR browser-island edits now use `ActionInput::TextChanged` and `ActionTrigger::TextChanged`.

### Changed

- **Breaking `TextInput` API** - `TextInput::on_change` is replaced by `TextInput::on_input`. The runtime no longer overwrites an action payload with a string or number. Reducers must read text-edit data from `ctx.input.text_change()`.
- **Text edits are event data, not actions** - `UpdateTextInput` no longer implements `Action`; it is available only as the structured runtime value returned by `ctx.input.text_change()`.
- **Text-based authoring widgets** - `Combobox`, `Editable`, and `NumberInput` expose `on_input` for typed edits and use the same preserved-action contract.
- **Numeric parsing belongs to reducers** - `NumberInput` forwards the user's text edit instead of asking the generic text runtime to synthesize an `f32` action payload. Applications decide how to handle empty, partial, invalid, clamped, or formatted numeric input.
- **Declarative bindings are single-handler** - Repeated `ctx.bind(...)` or `ctx.bind_local(...)` calls for the same effective action ID retain each envelope's payload but install one reducer handler per build. Put per-widget context in the action payload; use explicit `register(...)` only when intentional multicast handling is required.
- **Public event enums** - `ActionInput::TextChanged`, `ActionTrigger::TextChanged`, and `DiagEventKind::ActionDispatchFailed` are public variants. Downstream exhaustive matches over these enums must add an arm.

### Fixed

- **Dynamic and repeated form fields** - Editing no longer destroys application context stored in the bound action. Aggregate drafts, schema-generated forms, property inspectors, and repeated rows can bind a stable field identifier and read the new value separately.
- **Action failure diagnostics** - Reducer deserialization failures now emit a structured diagnostic without recording the action payload or raw error text, and a failed reducer remains registered for later valid actions.
- **App Store-safe window dependency** - Fission now resolves the published `fission-winit` build that keeps private macOS blur APIs disabled unless an application explicitly enables the fork's opt-in feature, so crates.io consumers match the source qualified by the workspace.

### Migration notes

- Update Fission dependencies to `0.11.0`:

```toml
fission = { version = "0.11.0", default-features = false, features = ["desktop"] }
```

- Rename `TextInput::on_change` to `on_input`, preserve only stable application context in the bound action, and read the live edit with `ctx.input.text_change()` inside the reducer. This migration is required even for a reducer that only needs the new string.
- Replace any direct dispatch of `UpdateTextInput` with an application action bound to `on_input`; read the `UpdateTextInput` event from the reducer context.
- Rename `Combobox::on_change`, `Editable::on_change`, and `NumberInput::on_change` to `on_input`. Parse `NumberInput` text in the reducer.
- If several widgets bind the same action type, keep their differing context in the action value rather than in distinct reducer closures. Explicit `register(...)` remains multicast.
- Code that exhaustively matches `ActionInput` or `ActionTrigger` must handle `TextChanged`. Diagnostics consumers that exhaustively match `DiagEventKind` must handle `ActionDispatchFailed`. These public API changes are why this release is `0.11.0`.
- Static site output and ordinary SSR HTML remain inert. Per-keystroke reducers run on native and Web targets and in explicitly mounted SSR browser islands.

## [0.10.1] - 2026-08-10

### Added

- **Shared Static site and SSR document configuration** - Both HTML shells now use one `DocumentShellConfig` for themes, environments, generated design systems, packaged fonts, favicons, syntax highlighting, custom CSS, and route-filtered document elements.
- **Aligned shell APIs** - SSR gains design-system fonts, favicon links, conditional code highlighting, and retained footers. Static site gains i18n bundles, generic locale resolution, localized metadata, build-time route state, custom JSON-LD, portals, and browser surface registrations.

### Fixed

- **Static locale selection** - Markdown and MDX `locale` front matter now controls translation and document metadata. Static generation no longer contains a documentation-site-specific `/es` path rule.
- **SSR document assets** - Packaged design-system fonts are emitted into SSR route stylesheets and configured favicons are linked explicitly from rendered documents.

### Migration notes

- Update Fission dependencies to `0.10.1`. Existing Static site and SSR builders remain source-compatible; the new APIs are additive.

```toml
fission = { version = "0.10.1", default-features = false, features = ["site", "server"] }
```

## [0.10.0] - 2026-08-02

### Added

- **Generic native-surface extensions** - Desktop and mobile applications can register handlers for opaque custom embed payloads. The shell supplies a lifetime-bound native host, stable widget identity, transformed geometry, effective clipping, opacity, and paint order while keeping extension-specific types out of the shared runtime.
- **Native Windows notifications** - Windows applications can configure App User Model identity and deliver native toast notifications with stable tags, escaped content, sound policy, and honest capability reporting.
- **Unified crate and example directory** - The documentation site now includes a generated Fission crate index backed by validated crates.io metadata, an interactive example showcase, redesigned documentation and blog layouts, and one responsive visual language across the public site.
- **System appearance and initial window policy** - Desktop applications can follow the host light/dark preference, configure initial maximization, and use the shell's public URL-opening path.
- **Localized server document integrations** - Static and server-rendered document shells can provide localized integrations and theme-aware site chrome without duplicating page composition.

### Changed

- **Native presentation carries complete frame context** - Video, web, 3D, and custom native surfaces now share scroll visibility, ancestor clipping, accumulated transforms and opacity, and stable paint order. Fully clipped native surfaces are omitted rather than bleeding over surrounding Fission content.
- **Desktop feature resolution is consistent** - Development, packaging, and release builds resolve desktop variant features through the same locked Cargo configuration.
- **Documentation is a representative Fission product site** - The home, docs, blog, crate directory, and example pages were rebuilt as retained Fission widgets with responsive layouts, reusable branding, syntax highlighting, sequential documentation navigation, and accessible theme controls.
- **Custom host lifetimes are explicit** - Native-surface handlers receive a lifetime-bound `WindowHandle` and a complete attach, present, detach lifecycle, including Android suspend/resume and normal event-loop exit.

### Fixed

- **Linux Wayland presentation stalls** - Wayland defers the eager startup clear, uses `Mailbox` only when the surface advertises it, and avoids installing the frame callback that could indefinitely suppress later redraws on affected software/composited WSI paths.
- **Surface loss and software-render fidelity** - Native rendering recovers from transient acquisition errors, refreshes stale surface configuration, preserves supported alpha modes, repaints complete captures, and aligns software output with display layout.
- **Modal and Markdown sizing** - Modal surfaces retain intrinsic height and Markdown composition no longer introduces an unwanted nested scrolling region.
- **Desktop and Store packaging** - Variant feature locks, macOS private-API checks, package artifact discovery, release paths, and screenshot validation now agree across development and release workflows.
- **Native surface lifecycle and clipping** - Handlers are detached before a host is destroyed, built-in and extension surfaces remain synchronized while scrolling, and partially visible surfaces receive their effective visible bounds.

### Migration notes

- Update Fission dependencies to `0.10.0`:

```toml
fission = { version = "0.10.0", default-features = false, features = ["desktop"] }
```

- Implementations that construct `VideoSurfaceFrame` values directly must also provide `visible_rect`, `transform`, `opacity`, and `paint_order`. Most applications only consume the built-in video widget and require no source change.
- Native extensions should implement `NativeSurfaceHandler`, release host-owned platform resources in `detach_host`, and use `visible_rect` when clipping native child views.
- The release is versioned as `0.10.0` because the `VideoSurfaceFrame` shape is a public API compatibility change under Fission's pre-1.0 SemVer policy.

## [0.9.2] - 2026-07-24

### Added

- **Anchored spotlight layout** - Added a first-class `Spotlight` widget for product tours and guided onboarding. Native, Web, Static site, and SSR output share the same five-region geometry contract, including browser-side repositioning after resize and scroll.
- **Mac App Store delivery** - Added signed PKG packaging, App Store Connect upload and processing checks, macOS build lookup, review submission, App Store screenshot preparation, and cookbook tutorials for Apple signing, notarized direct distribution, and Mac App Store releases.

### Changed

- **Responsive examples are retained and production-shaped** - Reworked the animation gallery, chart gallery, editor, field inspector, inbox, product examples, text lab, widget gallery, and smoke examples around concrete responsive widget components, stable identities, design tokens, semantic LiveTest selectors, and compact layouts that keep controls reachable.
- **Desktop variants use one effective Cargo configuration** - `fission run` and desktop builds now honor variant `cargo_features` and `cargo_no_default_features` with the same overlay semantics used by packaging.
- **Release capture uses the public LiveTest protocol** - Screenshot scenarios now serialize public selector types, honor scenario timeouts, stop failed capture applications, flatten App Store PNG alpha, and validate explicit screenshot display-type directories.
- **Responsive and visual-fidelity documentation is broader** - Expanded Learn, Develop, Cookbook, Test and Debug, Release and Distribute, and Reference coverage for responsive layout, typed lengths, grid, containers, pressables, fonts, golden tests, package metadata, and release screenshots.

### Fixed

- **GPU renderer memory scales with visible work** - Vello caller buffers are sized from encoded visible content instead of retained offscreen document text, rich text is culled against active scroll clips before glyph encoding, packaged software fonts load lazily, and native/WASM image caches share a bounded 50 MB policy.
- **Layout and slider geometry** - Wrapped and aligned controls preserve intrinsic dimensions, stretch retains explicit cross-axis sizing, flyouts clamp using rendered descendant bounds, and slider visuals, hit testing, and semantic values agree at both fixed and typed widths.
- **Retained custom input identity** - Custom render widgets preserve stable identities across rebuilds, and timer/startup state changes schedule the rebuilds needed by editor, terminal, chart, and other interactive examples.
- **App Store Connect mutations** - Existing localization updates omit immutable locale fields, generated artifact paths resolve without duplicated project roots, IPA and PKG flows select the correct Apple platform, and readiness checks use the matching iOS or macOS build number.
- **Desktop package output discovery** - Desktop packaging honors Cargo target overrides, generated browser artifacts are discovered from Cargo compiler output, and macOS notifications avoid native notification APIs when an app is not running from a valid bundle.
- **Responsive LiveTest selection** - Selector resolution prefers the responsive branch that participates in layout when hidden duplicate branches share one semantic identifier.

### Migration notes

- Update Fission dependencies to `0.9.2`:

```toml
fission = { version = "0.9.2", default-features = false, features = ["desktop"] }
```

- Desktop package variants should declare their complete effective `cargo_features` list. A variant list replaces the base list, matching existing package-overlay behavior, and `cargo_no_default_features` can be overridden per variant.
- Mac App Store releases use a macOS package variant, PKG format, and `distribution.app_store.platform = "macos"`. Follow the Apple signing and Mac App Store cookbook pages for the complete setup.
- `Spotlight` is additive and requires no application migration. Terminal applications should use a terminal-specific guided-attention treatment because cell-grid output intentionally rejects spotlight overlays.

## [0.9.1] - 2026-07-23

### Added

- **Design fidelity primitives** - Added typed style and layout values for design-system-driven boxes, responsive variants, grid tracks, packaged fonts, shadows, backdrop filters, and interaction-aware pressable styling.
- **Golden image verification** - Added deterministic golden comparison helpers and documentation so rendered output can be checked against image baselines as part of LiveTest and CI workflows.
- **Runtime inspection API coverage** - Documented the public design-fidelity and golden-testing API surface, including examples for the new style, responsive, and snapshot comparison types.

### Changed

- **Tray app switcher behavior is configurable** - Desktop shells now expose app switcher and Dock/taskbar visibility policy consistently so tray-style apps can opt into or out of switcher presence explicitly.
- **Release checklist smoke command** - The maintainer release checklist now uses the current `fission add-target` smoke-test command.
- **Rust GUI article and author metadata** - Published the Rust GUI lifecycle essay and normalized the public blog author profile URL.

### Fixed

- **Windows ARM64 CLI stack reservation** - The CLI command dispatcher now reserves a larger stack before running nested command flows, avoiding stack exhaustion in deep packaging and release paths.
- **Layout inspection viewport resolution** - `LayoutEngine::inspect_node` resolves styled lengths against the snapshot viewport instead of stale engine state, so inspection results match the captured frame.
- **Design-fidelity docs and tests** - Added regression coverage for snapshot-based inspection and tightened public Rustdoc on newly exposed design-fidelity types.

### Migration notes

- Update Fission dependencies to `0.9.1`:

```toml
fission = { version = "0.9.1", default-features = false, features = ["desktop"] }
```

- Tray apps that need Dock, taskbar, or app-switcher visibility should set the tray switcher policy explicitly. The defaults remain tray-oriented where the shell can hide the app from those switchers.

## [0.9.0] - 2026-07-19

### Added

- **Native packaging variants** - Android, iOS, macOS, Windows, and Linux packaging can now describe package variants, native module Cargo products, target-specific assets, and release-signing overlays from the project manifest.
- **macOS release signing and notarization flow** - macOS package builds can resolve app-owned signing identities, provisioning profiles, entitlements, notarization credentials, and package-artifact decisions without hard-coding shell-specific scripts.
- **Desktop drag and drop** - Fission now tracks drag sessions, external file drops, dropzone state, drag previews, copy/move effects, cancellation, and gallery demonstrations for app-internal and OS-originated drag flows.
- **Selectable text and context menus** - `Text` and `RichText` can opt into selection, expose standard text actions, and use widget-backed context menus so applications can localize and customize menu contents.
- **Tray app switcher policy** - Desktop tray applications can control Dock/taskbar/app-switcher visibility, with tray-style apps hidden from switchers by default where the platform supports it.
- **Accessibility documentation set** - Added Learn, Cookbook, and Reference pages that explain semantics, assistive technology support, platform coverage, and screen-reader-compatible authoring practices.
- **Release maintainer checklist** - Added a framework release checklist covering scope, version bumps, validation, crates.io publishing, tags, GitHub releases, website verification, and post-release smoke testing.

### Changed

- **Native package resolution is metadata-driven** - Package scripts resolve native Cargo products from Cargo metadata targets and use project-relative paths consistently, avoiding stale absolute path assumptions in generated scripts.
- **Desktop package assets are included consistently** - Desktop packages now carry project assets and artifact manifests across the supported package formats instead of relying on shell-specific incidental behavior.
- **Flyouts size to their content** - Tooltip and other flyout surfaces preserve intrinsic sizing instead of expanding to fill the host window.
- **Scroll and widget state are isolated more aggressively** - Route/tab changes prune stale scroll state and avoid carrying slider/scroll positions into unrelated pages.
- **Generated app guidance is identifiable** - Generated `AGENTS.md` content carries Fission-specific guidance markers so future CLI runs can recognize files produced by Fission instead of blindly creating duplicates.
- **Build and platform documentation is broader** - Platform pages, package lifecycle docs, testing docs, selector command references, and framework-transition guides now describe the current CLI and shell behavior in more detail.

### Fixed

- **Reducer-bound effect callback lifetime** - Reducer-bound callbacks stay retained long enough for delayed effects and shell callbacks instead of being dropped while still referenced.
- **Text input pending edits** - Controlled text inputs reconcile pending edits against transformed model values so rendered text, semantics, and reducer state remain aligned.
- **Modal and barrier focus lifecycle** - Focus is captured and restored around modal/barrier lifecycles so closing a flyout or dialog does not lose the previous interaction target unnecessarily.
- **Oversized `ScrollIntoView` targets** - Nearest-alignment scrolling keeps oversized targets anchored at the leading edge instead of choosing unstable offsets.
- **Colour picker and slider QA issues** - Slider thumbs align with their tracks, click positions dispatch the expected values, colour picker swatches are labeled, and route/tab state no longer leaks into unrelated picker pages.
- **Native packaging edge cases** - macOS native output paths, Windows native handles/tool paths/NuGet preflight, Linux native products, nested desktop package selection, and static-site scaffold path detection were hardened.
- **Native notification responses** - macOS notification response callbacks now reach the Fission application layer.

### Migration notes

- Tray-style applications are hidden from the Dock/taskbar/app switcher by default where supported. Set the tray app switcher policy explicitly if an application should remain visible while minimized or closed to the tray.
- Native package configurations should prefer the manifest-driven package variant, asset, signing, and native module fields over ad hoc script paths.
- Update Fission dependencies to `0.9.0`:

```toml
fission = { version = "0.9.0", default-features = false, features = ["desktop"] }
```

## [0.8.0] - 2026-07-14

### Added

- **Shared release workflow** - Direct CLI, guided prompts, Terminal TUI, windowed publish UI, and CI JSON mode now consume the same release plan, requirement model, workflow events, and publish receipts.
- **Provider-aware publish receipts** - Publish flows retain provider request/response summaries, upload plans, per-asset events, uploaded byte totals, provider status, manual follow-up, omitted requirements, and non-overwriting receipt files.
- **Release workflow recipes** - `release-workflow run` supports declarative Fission command recipes with readiness gates, declared inputs/outputs, normalized argv, exit codes, dry-run, confirmation, and timestamped receipts.
- **Selector-driven LiveTest automation** - LiveTest commands and release screenshot scenarios can wait for and act on semantic/test/accessibility/widget-id/role/label selectors without fragile coordinate math.
- **Native video backends and typed sources** - Video sources are now explicit typed values, native backends are available per supported shell, and Linux native video is gated behind the `video` feature.
- **Publish configuration editor** - The publish UI can now open targeted `fission.toml` actions for missing metadata, release assets, package IDs, and related readiness warnings.

### Changed

- **Release readiness is stricter and clearer** - Store-bound flows classify release notes, screenshots, localized metadata, privacy/review information, signing, provider auth, version/build state, and package validation as provider-required, Fission-recommended, optional, or not applicable.
- **Package and artifact validation is more deterministic** - Artifact manifests carry source config facts, icon manifest details, package validation state, signing/notarization state, and secondary artifact coverage so publishing can reject stale or failed release assets before provider mutation.
- **Provider publishing is more complete** - Google Play, App Store Connect, Microsoft Store, GitHub Releases, S3/object storage, Docker registries, and static hosts expose more precise publish/status behavior, idempotency policy, and provider follow-up.
- **Secure release configuration is enforced** - Secret-bearing paths/material stay out of `fission.toml`; local interactive flows use `~/.fission/<app-name>/`, while CI uses env/base64 env/provider-owned credential sources.
- **Generated app guidance is stricter** - `fission init` now emits guidance for responsive mobile/desktop UI, design-system tokens, i18n setup, semantic widgets/regions, shared multi-platform cores, and LiveTest screenshot QA.
- **Generated dependency snippets** - Current examples, documentation snippets, README fragments, and `fission init` templates now point at `0.8.0`.

### Fixed

- **Google Play edit validation** - Empty-body validate calls now send the required content length instead of failing with `411 Length Required`.
- **Duplicate/stale provider mutations** - Play version-code reuse, GitHub duplicate assets, S3 overwrite policy, stale artifact manifests, and provider metadata locks produce explicit diagnostics before mutation where the provider exposes enough state.
- **Guided subprocess visibility** - Guided publishing keeps bounded live subprocess output visible during long-running operations while preserving full logs/events for receipts.
- **Release UI false readiness** - Local UI gates remain `not checked` until backed by deterministic checks or completed workflow events.
- **Interactive semantics** - Interactive widgets expose clearer semantic identifiers and radio controls use first-class radio semantics instead of generic toggle behavior.
- **Text input consistency** - Controlled text inputs keep rendered text, selection state, and editing affordances aligned, including disabled/read-only selection controls.

## [0.7.0] - 2026-07-03

### Added

- **Framework-wide data streams** - Added `FissionDataStream`, `DataStreamId`, `DataStreamRegistry`, `BoxFissionDataStream`, and stream error types so large user-owned payloads move through runtime handles instead of reducer byte buffers.
- **Stream-aware capability and async contexts** - `CapabilityCtx`, `JobCtx`, `ServiceCtx`, and `ServerJobCtx` can register, open, and release runtime-owned streams, making streamed file, media, clipboard, and barcode flows available to native, web, and server-side async hosts.
- **Desktop file picker provider** - macOS, Windows, and Linux now have a default `PICK_OPEN_FILES` provider that opens the native file picker and returns `PickedFile` metadata plus chunked file streams.
- **Upload and async architecture docs** - Added guides for file uploads and for why reducers are synchronous, with explicit guidance on jobs, services, capabilities, resources, and stream handles.

### Changed

- **Large binary capability payloads** - File picker results, camera captures, microphone captures, rich clipboard content, and barcode image decode requests now use `DataStreamId` handles rather than exposing large `Vec<u8>` payloads through reducer-facing data.
- **Server and SSR async parity** - Server job registries now carry the same stream registry contract as native async hosts so server-rendered and SSR workflows can consume large runtime streams without special casing.
- **Generated dependency snippets** - Current examples, documentation snippets, README fragments, and `fission init` templates now point at `0.7.0`.

### Fixed

- **Reducer memory pressure for uploads** - File uploads no longer require reducers or action payloads to hold whole selected files in memory. Reducers store metadata and stream handles, while jobs or services consume chunks asynchronously.
- **Unsupported file-picker behavior** - Hosts without a picker provider report explicit unsupported capability errors instead of pretending a file was selected.

## [0.6.3] - 2026-07-03

### Added

- **ScrollIntoView runtime effect** - Reducers can now call `ctx.effects.scroll_into_view(...)` or `ctx.effects.ensure_visible(...)` to reveal a target widget inside an explicit scroll container or nearest matching scroll ancestor after layout.
- **Programmatic scroll API types** - Added `ScrollIntoViewRequest`, `ScrollAxis`, `ScrollAlignment`, and `ScrollBehavior` to the public API and prelude so document canvases, editors, outlines, tabs, and validation errors can request deterministic runtime scrolling without mutating scroll state during widget conversion.

### Changed

- **Post-layout runtime work** - The winit shell now keeps post-layout hooks active even when the widget tree is unchanged, allowing layout-dependent runtime effects to resolve against the current snapshot and schedule a follow-up layout frame when scroll offsets change.
- **Scroll documentation** - The `Scroll` reference now documents stable IDs and reducer-driven reveal requests for cases such as selecting a page in a document editor.

### Fixed

- **Side-effect-free scroll control** - App code no longer needs to reorder content or reach into runtime scroll maps to reveal a selected child. Scroll offsets are updated by the runtime after layout and clamped to the container's content bounds.

## [0.6.2] - 2026-07-03

### Added

- **Native accessibility bridge** - The winit shell now publishes Fission semantics through AccessKit and platform accessibility APIs so assistive tools can inspect roles, labels, values, editable text, selections, and supported actions.
- **First-class IME composition model** - Text input now models preedit, cancel, and commit separately, tracks the preedit cursor range, and exposes selection/preedit state through semantics.
- **Pointer focus preservation policy** - Interactive widgets can opt into `FocusPolicy::PreserveCurrentOnPointer`, allowing editor ribbons and toolbars to run commands without stealing focus from the active text editor.
- **Static-site tabs** - The static-site documentation renderer now lowers Fission/Docusaurus-style `Tabs` and `TabItem` blocks into native static markup with progressive JavaScript enhancement.
- **Generated AGENTS guidance** - `fission init` now writes Fission app guidelines to the repository root as `AGENTS.md`, or `AGENTS.fission.md` when a repo-level agent file already exists.
- **Framework-transition docs** - Added a new "Fission for framework developers" documentation section, starting with a React guide built around paired React/Fission examples.

### Changed

- **Text input synchronization** - Focus, scroll, text edits, and custom editor events now refresh the shell IME cursor rectangle so candidate windows and mobile keyboard sessions follow the active caret.
- **Editor dogfooding tests** - The editor LiveTest path now exercises a human-like todo-app editing workflow with typing, typo correction, undo/redo, shortcuts, selection, drag, copy/paste, find/replace, save, and file-tree navigation.
- **Controlled widget coverage** - Widget-state tests now cover controlled interactions more directly, including buttons, toggles, sliders, and text-related state surfaces.
- **Native shell resilience** - Native video and web overlay backends now degrade gracefully when a target cannot support them, and AppKit IME configuration avoids panic-prone paths.

### Fixed

- **Remote Android keyboard input on macOS** - Fission now depends on the published `fission-winit 0.30.13-fission.1` fork, fixing the path where remote Android keyboard input could arrive as spaces instead of the typed characters.
- **Text selection precision** - Single-character and partial-range selections now render as the selected text range instead of visually expanding to the entire line.
- **Selection affordance safety** - Text input selection handles no longer advertise drag behavior that Fission cannot yet complete reliably.
- **Rich text fallback** - Rich text preserves font fallback through layout/lowering so mixed font content remains stable.
- **Layout panics** - Layout edge cases that could panic in widget-state and review scenarios have been hardened.

## [0.6.1] - 2026-06-30

### Added

- **Native capability project shells** - `fission add-target` now generates Android Gradle and iOS SwiftPM project shells that can host app-owned native SDK integrations.
- **Generic native module config** - `fission.toml` can describe Android/iOS native sources, dependencies, repositories, permissions, manifest entries, Swift package products, and linked frameworks without making Fission core SDK-specific.

### Changed

- **Fission Vello fork version** - Renderer crates now depend on `fission-vello 0.6.0-fission.2`, which contains the indirect-dispatch fallback API required by the iOS GPU fix.
- **iOS native renderer path** - iOS now stays on the Vello GPU renderer instead of falling back to the software upload renderer when the adapter lacks indirect execution support.
- **Mobile generated targets** - Regenerated `field-inspector`, `mobile-smoke`, and `web-smoke` Android/iOS targets so examples carry the new Gradle, SwiftPM, native-module, and capability-registry structure.
- **i18n documentation** - Standardized the recommended translation workflow on YAML files embedded with `include_str!` and parsed into `TranslationBundle` values at startup.

### Fixed

- **iOS Vello black screen** - Passed adapter indirect-dispatch capability into the Fission Vello fork and direct-dispatched the affected stages when indirect execution is unavailable, keeping iOS GPU rendering usable for image content and interactions.
- **Mobile integration ceiling** - Generated mobile projects no longer force applications that need native SDKs to hand-maintain unsupported Android/iOS project shells outside Fission.
- **Android raw APK packaging** - Legacy/raw Android package scripts now stage generated launch-theme resources before `aapt`, fixing `@style/FissionLaunchTheme` resolution.

## [0.5.1] - 2026-06-30

### Added

- **Fission Vello fork packages** - Prepared `fission-vello-encoding`, `fission-vello-shaders`, and `fission-vello` so the native renderer can use Fission's profiled dynamic-buffer fork through normal crates.io dependencies.
- **Vello memory profile evidence** - Added `docs/rendering/vello-memory-profile.md` with the baseline, fork experiments, final measurements, WGPU memory-hint results, and the parked direct-WGPU prototype comparison.

### Changed

- **Native renderer memory behavior** - `fission-render-vello` and the winit shell now depend on the Fission-owned Vello fork, keeping `vello::...` imports through Cargo package renaming while avoiding Vello's fixed dynamic-buffer memory floor.
- **Android shell stack** - Upgraded the winit shell crates to `winit 0.30.13`, which moves Android startup onto `android-activity 0.6.1`.
- **Documentation and target wording** - Refreshed README and documentation pages to present macOS, Windows, Linux, Web, Android, iOS, Terminal, Static site, and SSR consistently.

### Fixed

- **High native GPU memory floor** - Reduced simple release-build Vello footprints from about 214 MiB for `examples/inbox` and 247 MiB for `examples/counter` to about 50 MiB and 42 MiB respectively on the measured macOS/Metal harness. See issue #81.
- **Android startup crash path** - Avoided the `android-activity 0.5.2` native-activity panic seen by generated/mobile apps by moving the published Fission dependency graph to `winit 0.30.13`.
- **Clipped image memory pressure** - Kept the bounded decoded-image cache work from issue #79 in the release line so clipped scroll content cannot grow the image cache without bound.

## [0.5.0] - 2026-06-27

### Added

- **Widget-owned motion enums** — Built-in widgets that support motion expose local opt-in motion enums such as `ModalMotion`, `AccordionMotion`, `TabsMotion`, and `ButtonMotion`.
- **Composable motion atoms** — Widget motion enums support ordered `+` composition for common built-in motion combinations.
- **Motion workbench gallery** — Replaced the old animation gallery with a router-backed motion workbench covering widgets, properties, composition, policy, diagnostics, and deterministic LiveTests.
- **Per-widget composition builder** — Every widget gallery page has a scoped `Compose...` dialog for building and previewing widget-specific motion compositions.
- **LiveTest motion coverage** — Added live shell tests for widget demos, property demos, composition/policy/diagnostics routes, and duplicate-dispatch prevention in the composition dialog.

### Changed

- **Animation model** — Common widget motion now lowers through widget-owned enums into the native `Motion`, `Presence`, `RippleLayer`, `MotionTrack`, and `MotionExpr` runtime model.
- **Gallery structure** — `examples/animation-gallery` is split into app, chrome, routes, state, page modules, and one module per widget page.
- **Release examples** — Current Fission dependency snippets and generated project templates now reference `0.5.0`.

### Fixed

- **Motion wrapper identity** — Motion wrappers now derive distinct stable motion slot IDs instead of reusing the wrapped widget's `WidgetId`, preventing self-child lowered trees and stack overflows.
- **Composition builder dispatch** — Composer buttons submit full composition vectors so one click adds exactly one atom and one undo removes exactly one atom.
- **Gallery route behavior** — Policy and diagnostics routes now render route-specific content, and route scroll state is isolated per page.


## [0.1.0] - 2026-04-23

### Added

- **Core framework** — Widget-based UI architecture with build/layout/paint pipeline
- **GPU rendering** — Vello + wgpu backend for hardware-accelerated 2D rendering
- **Widget library** — Buttons, text inputs, modals, popovers, menus, tooltips, tabs, accordions, drawers, select, combobox, split view, and more
- **State management** — Deterministic action/reducer architecture with bound-continuation effects system
- **Layout engine** — Constraint-based layout with Box, Flex, Grid, Scroll, ZStack, Positioned, AbsoluteFill
- **Text engine** — Rope-backed text buffer with line index, undo/redo transactions, UTF-8/UTF-16 coordinate mapping
- **Syntax highlighting** — Tree-sitter integration for Rust with cached incremental parsing
- **LSP support** — rust-analyzer integration with diagnostics, completions, and frame-based polling
- **Custom render objects** — Framework escape hatch for complex widgets (editors, charts, 3D) with custom hit-test and event handling
- **Desktop shell** — macOS/Linux/Windows via winit + Vello with GPU screenshot capture
- **Charts** — fission-charts crate with 22 chart types (line, bar, pie, scatter, heatmap, treemap, etc.)
- **3D** — fission-3d crate with basic 3D scene primitives
- **Icon system** — Material Design icons via fission-icons
- **Theming** — Dark/light theme support with design tokens
- **Diagnostics** — Category-based diagnostic system with configurable sinks and sampling
- **Testing** — Headless TestDriver, LiveTestClient with winit event injection, GPU screenshot verification
- **Editor example** — VS Code-style code editor dogfooding the framework: file tree, tabs, terminal, search, git, find/replace, menu bar, command palette, minimap, LSP diagnostics
- **Effects system** — Background thread executor for FileRead, HttpGet with bound continuations
