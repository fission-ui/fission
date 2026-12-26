use crate::Pipeline;

/// Inputs to the native renderer that must match the pixels in its persistent
/// target texture. The swapchain surface is still acquired, blitted and presented.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RasterKey {
    scene_revision: u64,
    image_generation: u64,
    scale_factor: f64,
    background: fission_render::Color,
}

impl RasterKey {
    pub(super) fn for_frame(
        pipeline: &Pipeline,
        scale_factor: f64,
        background: fission_render::Color,
    ) -> Option<Self> {
        // External surfaces can change independently of the retained scene.
        if !pipeline.native_surfaces.is_empty()
            || !pipeline.web_surfaces.is_empty()
            || !pipeline.video_surfaces.is_empty()
        {
            return None;
        }
        Some(Self {
            scene_revision: pipeline.scene_revision,
            image_generation: fission_render_vello::image_cache_generation(),
            scale_factor,
            background,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_scene_still_depends_on_scale_images_and_window_background() {
        let pipeline = Pipeline::new();
        let background = crate::theme_background_render_color(&fission_core::Env::default());
        let initial = RasterKey::for_frame(&pipeline, 1.0, background).unwrap();
        assert_ne!(
            Some(initial),
            RasterKey::for_frame(&pipeline, 2.0, background)
        );
        let different = fission_render::Color {
            r: !background.r,
            ..background
        };
        assert_ne!(
            Some(initial),
            RasterKey::for_frame(&pipeline, 1.0, different)
        );
        let next_image = RasterKey {
            image_generation: initial.image_generation.wrapping_add(1),
            ..initial
        };
        assert_ne!(initial, next_image);
    }
}
