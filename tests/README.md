# Framework regressions

Looking for an app to build on? Start in [examples](../README.md#examples).
These fixtures deliberately put the framework in awkward situations. They are
workspace members, not extra entries in the website showcase.

On Debian or Ubuntu, install `libgstreamer1.0-dev` and
`libgstreamer-plugins-base1.0-dev` for the Inbox video fixture in addition to
the usual desktop dependencies. The chart readback tests use a Vulkan adapter
(`mesa-vulkan-drivers` works on a headless Linux machine).
For desktop tests on a headless Debian or Ubuntu host, install `xvfb`, `xauth`,
`libx11-xcb1`, `libxcursor1`, `libxi6` and `libxkbcommon-x11-0`. Xvfb provides
the display, but Winit also loads the X11 keyboard library when it opens a window.

From the repository root, `cargo test --workspace --locked` discovers ordinary
tests, including the ones below. For quicker feedback:

```sh
cargo test --locked -p fission-regressions
cargo test --locked -p chart-gallery -p fission-charts
cargo test --locked -p animation-gallery -p icons_gallery -p widget-gallery
```

The Linux job also runs eight desktop interactions under Xvfb: scrolling the
chart sidebar, reselecting a chart after resize, scrolling the icon list,
painting the first animation cards, clicking across a slider track,
resizing a pending prompt and closing Scratchpad with and without unsaved changes. Those
tests drive the running apps, so a valid semantic tree alone isn't a pass.

[regressions/tests](regressions/tests) contains tests that need no standalone
app: Compose effects and keyed state, responsive branches, progress fills,
3D scene identity, and the video and WebView host contracts. Mounting a surface
in a test is not evidence that a device decoded a video or loaded a website.

## When a complete app is necessary

| Fixture under [apps](apps) | What to exercise |
| --- | --- |
| [chart-gallery](apps/chart-gallery) | Select and reselect plots, scroll the navigation independently, resize across the compact breakpoint. Inspect actual data marks, not the title. |
| [animation-gallery](apps/animation-gallery) | Sample the running tracks, settle, resize, and check disabled motion. |
| [icons_gallery](apps/icons_gallery) | Filter reflected assets; paint the glyphs at different sizes and display scales. |
| [widget-gallery](apps/widget-gallery) | Type, drag, open overlays and expose layout regressions at narrow widths. |
| [editor](apps/editor), [text-lab](apps/text-lab) | Exercise document loading, selection, editing and text layout. |
| [inbox](apps/inbox) | Navigate, compose and send with validation and a constrained toolbar. |
| [terminal](apps/terminal) | Preserve a real shell session and its output across resize. |
| [motion-memory-repro](apps/motion-memory-repro) | Stress repeated motion on visible rows. |
| [scene2d-qualification](apps/scene2d-qualification), [scene3d-qualification](apps/scene3d-qualification) | Check scene packets and native/Web presentation. |
| [pokemon-card-store](apps/pokemon-card-store) | SSR session isolation, worker messages, island controls and server actions. |
| [mobile-smoke](apps/mobile-smoke), [web-smoke](apps/web-smoke) | Device entry points, host capabilities, Web input, printing and accessibility. |

## Real display checks

The chart test renders 2D reference pages to pixels offscreen and checks the
draw packets for 3D pages. The script below passes those packets to the shell
renderer and composites them through Vello, then reads back the presented
pixels at both 1× and 2× scale. A headless Vulkan adapter is enough for that step. The
script then runs desktop LiveTests for input, resizing and screenshots:

```sh
./scripts/run_gallery_qa.sh
# On a headless Linux machine with Xvfb:
xvfb-run -a -s '-screen 0 1600x1080x24' ./scripts/run_gallery_qa.sh
# On a machine with a supported hardware adapter:
FISSION_QA_HARDWARE_3D=1 ./scripts/run_gallery_qa.sh
```

Screenshots go to the test target directory unless you set
`FISSION_SCREENSHOT_DIR`. The documentation refresh is a separate, explicit
write. For instance, to update two references:

```sh
FISSION_UPDATE_CHART_DOCS=1 FISSION_CHART_DOC_SLUG=treemap-budget,bar3d-capacity ./scripts/run_gallery_qa.sh
```

Omit the slug filter to refresh all charts. The 2D images are LiveTest
screenshots. For 3D we use the 800×600 shader and compositor readbacks from
the fresh packet directory. The hardware test still checks the native window:
a software compatibility surface is not a pass and is never published.

Other tests marked `#[ignore]` need the stated host, service or hardware.
Select those tests by name; running every ignored test also includes capture
and fixture-generation tools. [Showcase](../website/showcase/README.md) has its
own browser checks against the actual site.
