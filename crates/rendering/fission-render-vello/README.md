# fission-render-vello

Vello rendering backend for the Fission UI framework.

The desktop and Web shells use this crate to draw Fission scenes. Both the CPU and GPU
paths use `VelloRenderer` to translate a `RenderScene` into sparse Vello draws. They share
the same text layout, image decoding, path handling and filter logic. Parley shapes text;
`VelloTextMeasurer` provides the layout engine with measurements, hit tests and caret positions.

## Rendering a frame

If you're using a Fission shell, it owns the renderer. If you're embedding Fission in your
own wgpu application, create one `GpuSceneRenderer` for the target format and reuse it
across frames. Use the same device and queue that own the target view.

```rust
use fission_render::{Color, RenderScene};
use fission_render_vello::{gpu::GpuSceneRenderer, VelloTextMeasurer};
use std::sync::Arc;

// At setup: let mut renderer = GpuSceneRenderer::new(&device, &queue, format);
fn draw_frame(
    renderer: &mut GpuSceneRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &RenderScene,
    measurer: Arc<VelloTextMeasurer>,
    scale_factor: f64,
    view: &wgpu::TextureView,
    size: (u32, u32),
    background: Color,
) -> anyhow::Result<()> {
    renderer.render(device, queue, scene, measurer, scale_factor, view,
                    size.0, size.1, Some(background))
}
```

Dimensions are physical pixels. Pass `None` instead of `Some(background)` when
compositing over an existing target. For software rendering, reuse a
`cpu::CpuRenderer` and call `render_to_rgba8` to get premultiplied RGBA bytes.

## Migrating a custom renderer to Vello 0.5

The following changes affect direct backend consumers, not Fission widgets:

- Upgrade your device, queue and texture types to **wgpu 30.0.1 or a later
  30.x release**. The GPU constructor needs the queue as well as the device and
  target format. Present surface textures through the queue after rendering.
- Keep the decoded `Arc<Pixmap>` alive for reuse. Both painters use
  `ImageSource::Pixmap`; Vello owns the GPU atlas and uploads. Remove the old
  `GpuUploader` and `GpuImageCache` fields from your integration. Bind externally
  owned views via `gpu::ExternalTextureBindings` and `render_with_external_textures`.
- Custom `Painter` implementations take `Paint` rather than `PaintType`. Inspect
  `paint.brush` when matching a solid, gradient or image. Pass paint and transform
  with each draw; tint belongs to the individual image draw.
- If you depend on the fork directly, use the `fission-integration-0.5` branch
  for both sparse backends. The old `fission-integration` branch stays on the
  previous API for existing consumers.

## Supported display ops

- `DrawRect` with fill, stroke, rounded corners, and box shadow
- `DrawText` with font size, color, underline, and optional caret rendering
- `DrawRichText` with per-run font size, color, underline, and background highlight
- `DrawCaretSet` for secondary carets, using the preceding rich text's resolved
  paragraph and UTF-8 byte offsets. The primary caret stays on `DrawRichText`.
- `DrawImage` with Fill, Contain, Cover, and None fit modes (image cache)
- `DrawPath` from SVG path data
- `DrawSvg` with viewBox-aware scaling and fill/stroke (SVG parse cache)
- `DrawSurface` (externally owned textures on GPU, fallback on CPU)
- `Save` / `Restore` / `ClipRect` / `ClipRoundedRect` / `Translate` / `Transform`

## Web font fallback

The Web renderer uses Parley for layout and shaping. Browser builds cannot enumerate fonts
installed on the user's device, so a missing glyph would otherwise become a tofu box. When a
Web text run contains a missing glyph, Fission rasterizes that run with Canvas 2D and the
browser's own font fallback stack, then paints the resulting image in the Vello scene. This
lets installed CJK and emoji fonts work without embedding large fallback files in every app.
The fallback image uses the width and vertical metrics already assigned by Parley and is cached
for reuse across frames.

## License

Apache-2.0 -- see the [Fission repository](https://github.com/fission-ui/fission) for full documentation at https://fission.rs.
