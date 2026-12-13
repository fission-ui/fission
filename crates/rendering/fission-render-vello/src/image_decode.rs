//! Decoding images into pixmaps sized for the renderers.

use image::GenericImageView;
use std::sync::Arc;
use vello_cpu::peniko::ImageAlphaType;
use vello_cpu::{PixelMetadata, Pixmap};

/// The largest side a decoded image keeps.
///
/// Vello's default atlas pages measure 4096 pixels per side. Its pixmap cache
/// reserves a one-pixel transparent border on *each* edge for bilinear sampling.
/// A 4096-pixel image therefore fails to upload even into an empty page.
pub(crate) const MAX_DECODED_IMAGE_DIMENSION: u32 = 4096 - 2;

pub(crate) fn decode_dynamic_image(
    mut img: image::DynamicImage,
    cache_width: Option<u32>,
    cache_height: Option<u32>,
) -> Option<Arc<Pixmap>> {
    // Cap the requested cache size before allocating an intermediate scaled image.
    let limit = MAX_DECODED_IMAGE_DIMENSION;
    let (width, height) = match (cache_width, cache_height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w.min(limit), h.min(limit)),
        _ if img.width() > limit || img.height() > limit => (limit, limit),
        _ => img.dimensions(),
    };
    if (width, height) != img.dimensions() {
        img = img.resize(width, height, image::imageops::FilterType::Triangle);
    }
    let img = img.to_rgba8();
    let (width, height) = img.dimensions();
    // The renderers address pixmaps with 16-bit dimensions.
    let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
        return None;
    };
    Some(Arc::new(Pixmap::from_parts(
        img.into_raw(),
        width,
        height,
        PixelMetadata::new(ImageAlphaType::Alpha, true),
    )))
}
