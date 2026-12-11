//! Drawing backends for the scene encoder.
//!
//! Fission renders the same display list on the GPU and on the CPU. Both renderers are built on
//! the same sparse-strips core, so the encoder is written once against [`Painter`] and each
//! backend only translates calls. That is what makes the CPU and GPU output agree: there is no
//! second implementation of text, gradients, borders or filters for them to disagree about.

use std::collections::HashMap;
use std::sync::Arc;

use vello_cpu::filter_effects::{Filter, FilterFunction};
use vello_cpu::kurbo::{Affine, BezPath, Rect, Stroke};
use vello_cpu::peniko::{BlendMode, Color, Compose, FontData, Mix};
use vello_cpu::{Glyph, ImageSource, PaintType, Pixmap, Tint};
use vello_gpu::TextureId;

use crate::gpu::ExternalTextureBindings;

/// The drawing operations the scene encoder needs.
///
/// Every call carries its transform rather than relying on ambient state, so a backend never
/// has to track which transform was last set.
pub trait Painter {
    /// Fill `path` with `paint`.
    fn fill_path(&mut self, transform: Affine, paint: PaintType, path: &BezPath);

    /// Fill `rect` with `paint`.
    fn fill_rect(&mut self, transform: Affine, paint: PaintType, rect: &Rect);

    /// Fill an image rectangle with an optional component-multiply tint.
    ///
    /// Tint belongs to this call rather than ambient renderer state so one
    /// batch instance cannot leak its tint into following display-list ops.
    fn fill_image_rect(
        &mut self,
        transform: Affine,
        paint: PaintType,
        tint: Option<Tint>,
        rect: &Rect,
    );

    /// Stroke `path` with `paint`.
    fn stroke_path(&mut self, transform: Affine, stroke: &Stroke, paint: PaintType, path: &BezPath);

    /// Fill a Gaussian-blurred rounded rectangle, or its inverse when `invert` is set.
    ///
    /// The inverse is what an inset box shadow is: opaque outside the rectangle and fading to
    /// transparent inside it.
    #[allow(clippy::too_many_arguments)]
    fn fill_blurred_rounded_rect(
        &mut self,
        transform: Affine,
        color: Color,
        rect: &Rect,
        radius: f32,
        std_dev: f32,
        invert: bool,
    );

    /// Push a layer composited with `blend` and `opacity`, optionally clipped to `clip`.
    fn push_layer(
        &mut self,
        transform: Affine,
        clip: Option<&BezPath>,
        blend: BlendMode,
        opacity: f32,
    );

    /// Pop the most recently pushed layer.
    fn pop_layer(&mut self);

    /// Filter what is already drawn in the current layer beneath `clip`, in place.
    fn apply_backdrop_filter(&mut self, transform: Affine, clip: &BezPath, filter: Filter);

    /// Fill a run of glyphs that share a font and size.
    fn fill_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        glyphs: &[Glyph],
    );

    /// Fill a shaped run at its normalized OpenType axis coordinates (F2Dot14).
    /// The default retains compatibility with painters that only support the
    /// font's default instance.
    fn fill_variable_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        _normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        self.fill_glyphs(transform, paint, font, font_size, glyphs);
    }

    /// An image source this backend can paint `image` with.
    ///
    /// The CPU paints pixmaps directly; the GPU has to upload them into its atlas first.
    fn image_source(&mut self, image: &Arc<Pixmap>) -> ImageSource;

    /// Resolve an externally-owned GPU texture used by an embedded surface.
    ///
    /// CPU painters return `None`, allowing the caller to draw its deliberate
    /// compatibility placeholder. GPU painters return a renderer-neutral
    /// image handle; the matching texture view is supplied at render time.
    fn external_image_source(
        &mut self,
        _texture_id: u64,
        _width: u16,
        _height: u16,
    ) -> Option<ImageSource> {
        None
    }
}

/// Paints into a [`vello_cpu::RenderContext`].
pub struct CpuPainter<'a> {
    pub ctx: &'a mut vello_cpu::RenderContext,
    pub resources: &'a mut vello_cpu::Resources,
}

impl Painter for CpuPainter<'_> {
    fn fill_path(&mut self, transform: Affine, paint: PaintType, path: &BezPath) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(paint);
        self.ctx.fill_path(path);
    }

    fn fill_rect(&mut self, transform: Affine, paint: PaintType, rect: &Rect) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(paint);
        self.ctx.fill_rect(rect);
    }

    fn fill_image_rect(
        &mut self,
        transform: Affine,
        paint: PaintType,
        tint: Option<Tint>,
        rect: &Rect,
    ) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(paint);
        self.ctx.set_tint(tint);
        self.ctx.fill_rect(rect);
        self.ctx.reset_tint();
    }

    fn stroke_path(
        &mut self,
        transform: Affine,
        stroke: &Stroke,
        paint: PaintType,
        path: &BezPath,
    ) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(paint);
        self.ctx.set_stroke(stroke.clone());
        self.ctx.stroke_path(path);
    }

    fn fill_blurred_rounded_rect(
        &mut self,
        transform: Affine,
        color: Color,
        rect: &Rect,
        radius: f32,
        std_dev: f32,
        invert: bool,
    ) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(color);
        self.ctx
            .fill_blurred_rounded_rect(rect, radius, std_dev, invert);
    }

    fn push_layer(
        &mut self,
        transform: Affine,
        clip: Option<&BezPath>,
        blend: BlendMode,
        opacity: f32,
    ) {
        self.ctx.set_transform(transform);
        self.ctx
            .push_layer(clip, Some(blend), Some(opacity), None, None);
    }

    fn pop_layer(&mut self) {
        self.ctx.pop_layer();
    }

    fn apply_backdrop_filter(&mut self, transform: Affine, clip: &BezPath, filter: Filter) {
        self.ctx.set_transform(transform);
        self.ctx.apply_backdrop_filter(clip, filter);
    }

    fn fill_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        glyphs: &[Glyph],
    ) {
        self.fill_variable_glyphs(transform, paint, font, font_size, &[], glyphs);
    }

    fn fill_variable_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        self.ctx.set_transform(transform);
        self.ctx.set_paint(paint);
        self.ctx
            .glyph_run(self.resources, font)
            .font_size(font_size)
            .normalized_coords(normalized_coords)
            .fill_glyphs(glyphs.iter().copied());
    }

    fn image_source(&mut self, image: &Arc<Pixmap>) -> ImageSource {
        ImageSource::Pixmap(Arc::clone(image))
    }
}

/// What the GPU painter needs to upload images while it encodes.
pub struct GpuUploader<'a> {
    pub renderer: &'a mut vello_gpu::Renderer,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
}

/// Paints into a [`vello_gpu::Scene`].
pub struct GpuPainter<'a> {
    pub scene: &'a mut vello_gpu::Scene,
    pub resources: &'a mut vello_gpu::Resources,
    pub images: &'a mut GpuImageCache,
    pub external_textures: &'a ExternalTextureBindings,
    pub uploader: GpuUploader<'a>,
}

impl Painter for GpuPainter<'_> {
    fn fill_path(&mut self, transform: Affine, paint: PaintType, path: &BezPath) {
        self.scene.set_transform(transform);
        self.scene.set_paint(paint);
        self.scene.fill_path(path);
    }

    fn fill_rect(&mut self, transform: Affine, paint: PaintType, rect: &Rect) {
        self.scene.set_transform(transform);
        self.scene.set_paint(paint);
        self.scene.fill_rect(rect);
    }

    fn fill_image_rect(
        &mut self,
        transform: Affine,
        paint: PaintType,
        tint: Option<Tint>,
        rect: &Rect,
    ) {
        self.scene.set_transform(transform);
        self.scene.set_paint(paint);
        self.scene.set_tint(tint);
        self.scene.fill_rect(rect);
        self.scene.reset_tint();
    }

    fn stroke_path(
        &mut self,
        transform: Affine,
        stroke: &Stroke,
        paint: PaintType,
        path: &BezPath,
    ) {
        self.scene.set_transform(transform);
        self.scene.set_paint(paint);
        self.scene.set_stroke(stroke.clone());
        self.scene.stroke_path(path);
    }

    fn fill_blurred_rounded_rect(
        &mut self,
        transform: Affine,
        color: Color,
        rect: &Rect,
        radius: f32,
        std_dev: f32,
        invert: bool,
    ) {
        self.scene.set_transform(transform);
        self.scene.set_paint(color);
        self.scene
            .fill_blurred_rounded_rect(rect, radius, std_dev, invert);
    }

    fn push_layer(
        &mut self,
        transform: Affine,
        clip: Option<&BezPath>,
        blend: BlendMode,
        opacity: f32,
    ) {
        self.scene.set_transform(transform);
        self.scene
            .push_layer(clip, Some(blend), Some(opacity), None, None);
    }

    fn pop_layer(&mut self) {
        self.scene.pop_layer();
    }

    fn apply_backdrop_filter(&mut self, transform: Affine, clip: &BezPath, filter: Filter) {
        self.scene.set_transform(transform);
        self.scene.apply_backdrop_filter(clip, filter);
    }

    fn fill_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        glyphs: &[Glyph],
    ) {
        self.fill_variable_glyphs(transform, paint, font, font_size, &[], glyphs);
    }

    fn fill_variable_glyphs(
        &mut self,
        transform: Affine,
        paint: PaintType,
        font: &FontData,
        font_size: f32,
        normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        self.scene.set_transform(transform);
        self.scene.set_paint(paint);
        self.scene
            .glyph_run(self.resources, font)
            .font_size(font_size)
            .normalized_coords(normalized_coords)
            .fill_glyphs(glyphs.iter().copied());
    }

    fn image_source(&mut self, image: &Arc<Pixmap>) -> ImageSource {
        self.images
            .source_for(image, self.resources, &mut self.uploader)
    }

    fn external_image_source(
        &mut self,
        texture_id: u64,
        width: u16,
        height: u16,
    ) -> Option<ImageSource> {
        bound_external_image_source(self.external_textures, texture_id, width, height)
    }
}

fn bound_external_image_source(
    bindings: &ExternalTextureBindings,
    texture_id: u64,
    width: u16,
    height: u16,
) -> Option<ImageSource> {
    let texture_id = TextureId(texture_id);
    (width > 0 && height > 0 && bindings.contains(texture_id)).then(|| {
        ImageSource::external_texture(
            texture_id,
            vello_cpu::geometry::RectU16::new(0, 0, width, height),
            true,
        )
    })
}

#[cfg(test)]
mod external_texture_tests {
    use super::bound_external_image_source;

    #[test]
    fn unbound_external_texture_uses_the_surface_placeholder() {
        let bindings = crate::gpu::ExternalTextureBindings::new();

        assert!(bound_external_image_source(&bindings, 42, 320, 180).is_none());
    }
}

/// Images uploaded to a GPU renderer's atlas, keyed by the decoded pixmap they came from.
///
/// Decoded images live in Fission's shared image cache as `Arc<Pixmap>`. Holding the `Arc`
/// here keeps the pointer used as the key from being reused by a different image while the
/// upload is still live.
#[derive(Default)]
pub struct GpuImageCache {
    entries: HashMap<usize, GpuImageEntry>,
    /// Images the atlas could not hold, so each is reported once rather than every frame.
    failed: std::collections::HashSet<usize>,
    frame: u64,
}

struct GpuImageEntry {
    id: vello_cpu::ImageId,
    may_have_transparency: bool,
    _image: Arc<Pixmap>,
    last_used: u64,
}

/// Distinct failed uploads remembered before the reporting set is reset.
const MAX_REPORTED_IMAGE_FAILURES: usize = 1024;

/// Frames an uploaded image may go unused before its atlas space is reclaimed.
const GPU_IMAGE_IDLE_FRAMES: u64 = 120;

impl GpuImageCache {
    fn source_for(
        &mut self,
        image: &Arc<Pixmap>,
        resources: &mut vello_gpu::Resources,
        uploader: &mut GpuUploader<'_>,
    ) -> ImageSource {
        let key = Arc::as_ptr(image) as usize;
        let frame = self.frame;
        if let std::collections::hash_map::Entry::Vacant(slot) = self.entries.entry(key) {
            match uploader.renderer.try_upload_image(
                resources,
                uploader.device,
                uploader.queue,
                uploader.encoder,
                image,
            ) {
                Ok(id) => {
                    slot.insert(GpuImageEntry {
                        id,
                        may_have_transparency: image.may_have_transparency(),
                        _image: Arc::clone(image),
                        last_used: frame,
                    });
                }
                Err(error) => {
                    // An image the atlas cannot hold is skipped rather than ending the app. The
                    // GPU renderer paints a pixmap source as transparent.
                    if self.failed.insert(key) {
                        eprintln!(
                            "fission-render-vello: skipping a {}x{} image the GPU atlas cannot hold: {error}",
                            image.width(),
                            image.height()
                        );
                    }
                    return ImageSource::Pixmap(Arc::clone(image));
                }
            }
        }
        let Some(entry) = self.entries.get_mut(&key) else {
            return ImageSource::Pixmap(Arc::clone(image));
        };
        entry.last_used = frame;
        ImageSource::OpaqueId {
            id: entry.id,
            may_have_transparency: entry.may_have_transparency,
        }
    }

    /// Advance to the next frame and release uploads that have gone unused for a while.
    pub fn end_frame(
        &mut self,
        renderer: &mut vello_gpu::Renderer,
        resources: &mut vello_gpu::Resources,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let frame = self.frame;
        self.entries.retain(|_, entry| {
            let keep = frame.saturating_sub(entry.last_used) <= GPU_IMAGE_IDLE_FRAMES;
            if !keep {
                renderer.destroy_image(resources, encoder, entry.id);
            }
            keep
        });
        if self.failed.len() > MAX_REPORTED_IMAGE_FAILURES {
            self.failed.clear();
        }
        self.frame += 1;
    }
}

/// Lower an IR backdrop filter to the renderer's filter vocabulary.
///
/// Returns `None` when the filter does nothing, so the encoder can skip the backdrop entirely
/// instead of paying for a layer that leaves the pixels unchanged.
pub fn backdrop_filter(filter: &fission_ir::op::BackdropFilter) -> Option<Filter> {
    use fission_ir::op::BackdropFilter as IrFilter;
    let functions: Vec<FilterFunction> = filter
        .flatten()
        .into_iter()
        .filter_map(|leaf| match leaf {
            IrFilter::Blur(sigma) if *sigma > 0.0 => Some(FilterFunction::Blur { radius: *sigma }),
            IrFilter::Blur(_) => None,
            IrFilter::Saturate(amount) => Some(FilterFunction::Saturate { amount: *amount }),
            IrFilter::Brightness(amount) => Some(FilterFunction::Brightness { amount: *amount }),
            IrFilter::Chain(_) => None,
        })
        .collect();
    (!functions.is_empty()).then(|| Filter::from_functions(functions))
}

/// Map an IR blend mode onto the renderer's.
///
/// Every mode maps across, including additive `Plus`, which the sparse strips renderers
/// implement as a Porter-Duff compose mode.
pub fn blend_mode(mode: fission_ir::BlendMode) -> BlendMode {
    use fission_ir::BlendMode as B;
    let mix = |mix: Mix| BlendMode::new(mix, Compose::SrcOver);
    match mode {
        B::Normal => mix(Mix::Normal),
        B::Multiply => mix(Mix::Multiply),
        B::Screen => mix(Mix::Screen),
        B::Overlay => mix(Mix::Overlay),
        B::Darken => mix(Mix::Darken),
        B::Lighten => mix(Mix::Lighten),
        B::ColorDodge => mix(Mix::ColorDodge),
        B::ColorBurn => mix(Mix::ColorBurn),
        B::HardLight => mix(Mix::HardLight),
        B::SoftLight => mix(Mix::SoftLight),
        B::Difference => mix(Mix::Difference),
        B::Exclusion => mix(Mix::Exclusion),
        B::Hue => mix(Mix::Hue),
        B::Saturation => mix(Mix::Saturation),
        B::Color => mix(Mix::Color),
        B::Luminosity => mix(Mix::Luminosity),
        B::Plus => BlendMode::new(Mix::Normal, Compose::Plus),
    }
}
