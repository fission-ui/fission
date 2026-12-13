//! Drawing backends for the scene encoder.
//!
//! Fission renders the same display list on the GPU and on the CPU. Both renderers are built on
//! the same sparse-strips core, so the encoder is written once against [`Painter`] and each
//! backend only translates calls. That is what makes the CPU and GPU output agree: there is no
//! second implementation of text, gradients, borders or filters for them to disagree about.

use std::sync::Arc;

use vello_cpu::filter_effects::{Filter, FilterFunction};
use vello_cpu::kurbo::{Affine, BezPath, Rect, Stroke};
use vello_cpu::peniko::{BlendMode, Color, Compose, FontData, Mix};
use vello_cpu::{
    BlurredRoundedRect, BlurredRoundedRectDraw, Brush, Clip, FillDraw, Glyph, ImageSource, Layer,
    Paint, Pixmap, StrokeDraw, TextureRegion, Tint,
};
use vello_gpu::TextureId;

use crate::gpu::ExternalTextureBindings;

/// The drawing operations the scene encoder needs.
///
/// Every call carries its transform rather than relying on ambient state, so a backend never
/// has to track which transform was last set.
pub trait Painter {
    /// Fill `path` with `paint`.
    fn fill_path(&mut self, transform: Affine, paint: Paint, path: &BezPath);

    /// Fill `rect` with `paint`.
    fn fill_rect(&mut self, transform: Affine, paint: Paint, rect: &Rect);

    /// Fill an image rectangle with an optional component-multiply tint.
    ///
    /// Tint belongs to this call rather than ambient renderer state so one
    /// batch instance cannot leak its tint into following display-list ops.
    fn fill_image_rect(&mut self, transform: Affine, paint: Paint, tint: Option<Tint>, rect: &Rect);

    /// Stroke `path` with `paint`.
    fn stroke_path(&mut self, transform: Affine, stroke: &Stroke, paint: Paint, path: &BezPath);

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
        paint: Paint,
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
        paint: Paint,
        font: &FontData,
        font_size: f32,
        _normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        self.fill_glyphs(transform, paint, font, font_size, glyphs);
    }

    /// An image source this backend can paint `image` with.
    ///
    /// Both sparse backends take the same pixmap. Vello GPU caches uploads by pixmap identity.
    fn image_source(&mut self, image: &Arc<Pixmap>) -> ImageSource {
        ImageSource::Pixmap(Arc::clone(image))
    }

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

fn tint_image(mut paint: Paint, tint: Option<Tint>) -> Paint {
    if let Brush::Image(image) = &mut paint.brush {
        image.tint = tint;
    }
    paint
}

fn blurred_rect(
    transform: Affine,
    color: Color,
    rect: Rect,
    radius: f32,
    std_dev: f32,
    invert: bool,
) -> BlurredRoundedRectDraw<'static> {
    BlurredRoundedRectDraw::new(BlurredRoundedRect {
        rect,
        radius,
        std_dev,
        color,
    })
    .with_inverted(invert)
    .with_transform(transform)
}

fn layer(clip: Option<&BezPath>, blend_mode: BlendMode, opacity: f32) -> Layer<'_> {
    Layer {
        clip: clip.map(Clip::new),
        blend_mode,
        opacity,
        ..Layer::default()
    }
}

/// Paints into a [`vello_cpu::RenderContext`].
pub struct CpuPainter<'a> {
    pub ctx: &'a mut vello_cpu::RenderContext,
    pub resources: &'a mut vello_cpu::Resources,
}

impl Painter for CpuPainter<'_> {
    fn fill_path(&mut self, transform: Affine, paint: Paint, path: &BezPath) {
        self.ctx
            .fill(FillDraw::new(path, &paint).with_transform(transform));
    }

    fn fill_rect(&mut self, transform: Affine, paint: Paint, rect: &Rect) {
        self.ctx
            .fill(FillDraw::new(rect, &paint).with_transform(transform));
    }

    fn fill_image_rect(
        &mut self,
        transform: Affine,
        paint: Paint,
        tint: Option<Tint>,
        rect: &Rect,
    ) {
        self.fill_rect(transform, tint_image(paint, tint), rect);
    }

    fn stroke_path(&mut self, transform: Affine, stroke: &Stroke, paint: Paint, path: &BezPath) {
        self.ctx
            .stroke(StrokeDraw::new(path, stroke, &paint).with_transform(transform));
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
        self.ctx.fill_blurred_rounded_rect(blurred_rect(
            transform, color, *rect, radius, std_dev, invert,
        ));
    }

    fn push_layer(
        &mut self,
        transform: Affine,
        clip: Option<&BezPath>,
        blend: BlendMode,
        opacity: f32,
    ) {
        self.ctx.push_layer(layer(clip, blend, opacity), transform);
    }

    fn pop_layer(&mut self) {
        self.ctx.pop_layer();
    }

    fn apply_backdrop_filter(&mut self, transform: Affine, clip: &BezPath, filter: Filter) {
        self.ctx.apply_backdrop_filter(clip, filter, transform);
    }

    fn fill_glyphs(
        &mut self,
        transform: Affine,
        paint: Paint,
        font: &FontData,
        font_size: f32,
        glyphs: &[Glyph],
    ) {
        self.fill_variable_glyphs(transform, paint, font, font_size, &[], glyphs);
    }

    fn fill_variable_glyphs(
        &mut self,
        transform: Affine,
        paint: Paint,
        font: &FontData,
        font_size: f32,
        normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        if let Err(error) = self
            .ctx
            .glyph_run(self.resources, font, &paint, transform, None)
            .font_size(font_size)
            .normalized_coords(normalized_coords)
            .fill_glyphs(glyphs.iter().copied())
        {
            // Vello has already drawn the unaffected glyphs in this run.
            eprintln!("fission-render-vello: some glyphs could not be drawn: {error:?}");
        }
    }
}

/// Paints into a [`vello_gpu::Scene`].
pub struct GpuPainter<'a> {
    pub scene: &'a mut vello_gpu::Scene,
    pub resources: &'a mut vello_gpu::Resources,
    pub external_textures: &'a ExternalTextureBindings,
}

impl Painter for GpuPainter<'_> {
    fn fill_path(&mut self, transform: Affine, paint: Paint, path: &BezPath) {
        self.scene
            .fill(FillDraw::new(path, &paint).with_transform(transform));
    }

    fn fill_rect(&mut self, transform: Affine, paint: Paint, rect: &Rect) {
        self.scene
            .fill(FillDraw::new(rect, &paint).with_transform(transform));
    }

    fn fill_image_rect(
        &mut self,
        transform: Affine,
        paint: Paint,
        tint: Option<Tint>,
        rect: &Rect,
    ) {
        self.fill_rect(transform, tint_image(paint, tint), rect);
    }

    fn stroke_path(&mut self, transform: Affine, stroke: &Stroke, paint: Paint, path: &BezPath) {
        self.scene
            .stroke(StrokeDraw::new(path, stroke, &paint).with_transform(transform));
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
        self.scene.fill_blurred_rounded_rect(blurred_rect(
            transform, color, *rect, radius, std_dev, invert,
        ));
    }

    fn push_layer(
        &mut self,
        transform: Affine,
        clip: Option<&BezPath>,
        blend: BlendMode,
        opacity: f32,
    ) {
        self.scene
            .push_layer(layer(clip, blend, opacity), transform);
    }

    fn pop_layer(&mut self) {
        self.scene.pop_layer();
    }

    fn apply_backdrop_filter(&mut self, transform: Affine, clip: &BezPath, filter: Filter) {
        self.scene.apply_backdrop_filter(clip, filter, transform);
    }

    fn fill_glyphs(
        &mut self,
        transform: Affine,
        paint: Paint,
        font: &FontData,
        font_size: f32,
        glyphs: &[Glyph],
    ) {
        self.fill_variable_glyphs(transform, paint, font, font_size, &[], glyphs);
    }

    fn fill_variable_glyphs(
        &mut self,
        transform: Affine,
        paint: Paint,
        font: &FontData,
        font_size: f32,
        normalized_coords: &[i16],
        glyphs: &[Glyph],
    ) {
        if let Err(error) = self
            .scene
            .glyph_run(self.resources, font, &paint, transform)
            .font_size(font_size)
            .normalized_coords(normalized_coords)
            .fill_glyphs(glyphs.iter().copied())
        {
            // Vello has already drawn the unaffected glyphs in this run.
            eprintln!("fission-render-vello: some glyphs could not be drawn: {error:?}");
        }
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
            TextureRegion::Rect(vello_cpu::geometry::RectU16::new(0, 0, width, height)),
            true,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reusing_a_pixmap_does_not_leak_a_batch_tint_into_the_next_draw() {
        use vello_cpu::peniko::ImageSampler;
        use vello_cpu::{Image, PixelMetadata, RenderContext, Resources, TintMode};

        let mut ctx = RenderContext::new(4, 2);
        let mut resources = Resources::new();
        let image = Arc::new(Pixmap::from_parts(
            vec![255; 16],
            2,
            2,
            PixelMetadata::default(),
        ));
        let mut painter = CpuPainter {
            ctx: &mut ctx,
            resources: &mut resources,
        };
        let paint = Paint::from(Image {
            image: painter.image_source(&image),
            sampler: ImageSampler::default(),
        });
        let rect = Rect::new(0.0, 0.0, 2.0, 2.0);
        let tint = Tint {
            color: Color::from_rgba8(255, 0, 0, 255),
            mode: TintMode::Multiply,
        };
        painter.fill_image_rect(Affine::IDENTITY, paint.clone(), Some(tint), &rect);
        painter.fill_rect(Affine::translate((2.0, 0.0)), paint, &rect);

        let mut output = Pixmap::new(4, 2);
        ctx.flush();
        ctx.render(&mut output, &mut resources);
        let pixels = output.data_as_u8_slice();
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[8..12], &[255, 255, 255, 255]);
    }

    #[test]
    fn unbound_external_texture_uses_the_surface_placeholder() {
        let bindings = crate::gpu::ExternalTextureBindings::new();

        assert!(bound_external_image_source(&bindings, 42, 320, 180).is_none());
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
