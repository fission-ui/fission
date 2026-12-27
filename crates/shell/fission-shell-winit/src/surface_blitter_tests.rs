#[cfg(feature = "three-d")]
#[path = "scene3d_composition_tests.rs"]
mod scene3d;
#[path = "scroll_compositor_tests.rs"]
mod scroll_compositor;

use super::SurfaceBlitter;
use wgpu::{Device, Extent3d, Queue, Texture, TextureFormat};

fn headless_device() -> (Device, Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .expect("headless graphics adapter (Mesa software Vulkan is sufficient)");
    pollster::block_on(adapter.request_device(&Default::default()))
        .expect("headless graphics device")
}

fn texture(device: &Device, width: u32, height: u32, format: TextureFormat) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("surface blitter regression target"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn upload(queue: &Queue, texture: &Texture, bytes: &[u8]) {
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: Some(texture.height()),
        },
        texture.size(),
    );
}

fn mapped_readback(device: &Device, queue: &Queue, texture: &Texture) -> (wgpu::Buffer, u32) {
    let row = (texture.width() * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("blitter regression readback"),
        size: u64::from(row) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(texture.height()),
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .expect("poll readback");
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .expect("readback callback")
        .expect("map readback");
    (staging, row)
}

fn read_rgba(device: &Device, queue: &Queue, texture: &Texture) -> Vec<u8> {
    let (staging, row) = mapped_readback(device, queue, texture);
    let mapped = staging.get_mapped_range(..).expect("read mapped pixels");
    let mut result = Vec::new();
    for y in 0..texture.height() {
        let start = (y * row) as usize;
        result.extend_from_slice(&mapped[start..start + texture.width() as usize * 4]);
    }
    drop(mapped);
    staging.unmap();
    if texture.format() == TextureFormat::Bgra8Unorm {
        for pixel in result.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    result
}

fn copy(device: &Device, queue: &Queue, blitter: &SurfaceBlitter, target: &Texture) {
    let mut encoder = device.create_command_encoder(&Default::default());
    blitter.copy(&mut encoder, &target.create_view(&Default::default()));
    queue.submit([encoder.finish()]);
}

#[test]
fn software_upload_blits_and_resizes_without_compute_or_storage() {
    use crate::gpu_context::SurfaceProfile;

    let mut context = crate::RenderContext::new(crate::RendererRequest::Auto);
    let id = pollster::block_on(context.device_result(None)).expect("headless presentation device");
    let handle = &context.devices[id];
    let adapter = handle.adapter();
    eprintln!(
        "Upload test: {:?}, max compute workgroups per dimension: {}",
        adapter.get_info().backend,
        adapter.limits().max_compute_workgroups_per_dimension
    );
    if adapter.limits().max_compute_workgroups_per_dimension == 0 {
        assert_eq!(handle.profile, SurfaceProfile::SoftwareUpload);
        let (renderer, report) =
            crate::create_native_main_renderer(handle, context.request, 2, 1, 1.0).unwrap();
        assert!(matches!(renderer, crate::MainRenderer::Software { .. }));
        assert_eq!(
            report.fallback_reason.as_deref(),
            Some("downlevel_gl_adapter")
        );
    }
    // Exercise the same upload-only textures even on a full WebGPU device.
    let device = handle.device.clone();
    let queue = handle.queue.clone();
    let profile = SurfaceProfile::SoftwareUpload;
    let (source, view) = profile.frame_target(&device, 2, 1);
    assert!(!source
        .usage()
        .contains(wgpu::TextureUsages::STORAGE_BINDING));
    let mut blitter = SurfaceBlitter::new(&device, source.format(), &view, None);
    let first = [255, 0, 0, 255, 0, 255, 0, 255];
    upload(&queue, &source, &first);
    let target = texture(&device, 2, 1, source.format());
    copy(&device, &queue, &blitter, &target);
    assert_eq!(read_rgba(&device, &queue, &target), first);

    let (resized, view) = profile.frame_target(&device, 1, 2);
    assert_eq!(resized.usage(), source.usage());
    let second = [0, 0, 255, 255, 255, 255, 0, 255];
    upload(&queue, &resized, &second);
    blitter.update_source(&device, &view);
    let target = texture(&device, 1, 2, resized.format());
    copy(&device, &queue, &blitter, &target);
    assert_eq!(read_rgba(&device, &queue, &target), second);
}

#[test]
fn screenshot_preserves_padded_rows_and_reports_an_expired_mapping() {
    use base64::Engine;
    use fission_test_driver::TestResponse;

    let (device, queue) = headless_device();
    let source = texture(&device, 2, 2, TextureFormat::Rgba8Unorm);
    let pixels = [255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 0, 0, 0, 0, 255, 255];
    upload(&queue, &source, &pixels);
    let (staging, row) = mapped_readback(&device, &queue, &source);
    let capture =
        || crate::capture::mapped_screenshot_response(&staging, row, (2, 2), (2, 2), None);
    let TestResponse::Screenshot { png_base64, .. } = capture() else {
        panic!("expected screenshot from a mapped buffer");
    };
    let png = base64::engine::general_purpose::STANDARD
        .decode(png_base64)
        .unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(image.dimensions(), (2, 2));
    assert_eq!(image.as_raw().as_slice(), pixels);

    // The first capture released the mapping. A stale read must report a failure,
    // not panic or return an empty replacement image.
    assert!(matches!(
        capture(),
        TestResponse::Error { message }
            if message.starts_with("renderer_screenshot_unavailable:") && message.contains("2x2")
    ));
}

#[test]
fn full_width_decoded_pixmap_fits_the_gpu_atlas_and_survives_reuse() {
    use fission_ir::op::{ImageAlignment, ImageRequest, ImageSource};
    use fission_render::{Color, DisplayList, DisplayOp, ImageFit, LayoutRect, RenderScene};
    use fission_render_vello::{gpu::GpuSceneRenderer, parley::FontContext, VelloTextMeasurer};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let (device, queue) = headless_device();
    let mut gpu = GpuSceneRenderer::new(&device, &queue, TextureFormat::Rgba8Unorm);
    let measurer = Arc::new(VelloTextMeasurer::new(Arc::new(Mutex::new(
        FontContext::new(),
    ))));
    let target = texture(&device, 16, 8, TextureFormat::Rgba8Unorm);
    let view = target.create_view(&Default::default());
    let cyan = [0, 255, 255, 255];
    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(5000, 8, image::Rgba(cyan))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    // Exercise the decoder's maximum retained width, not a viewport-sized thumbnail.
    let request = ImageRequest {
        source: ImageSource::Memory {
            bytes: png.into_inner(),
            mime_type: Some("image/png".into()),
        },
        cache_width: Some(5000),
        cache_height: Some(8),
        ..Default::default()
    };
    let rect = LayoutRect::new(0.0, 0.0, 16.0, 8.0);
    let mut list = DisplayList::new(rect);
    list.push(DisplayOp::DrawImage {
        request,
        rect,
        fit: ImageFit::Fill,
        alignment: ImageAlignment::Center,
        bounds: rect,
        node_id: None,
    });
    let scene = RenderScene::from_display_list(list);
    let mut render = || {
        gpu.render(
            &device,
            &queue,
            &scene,
            measurer.clone(),
            1.0,
            &view,
            16,
            8,
            Some(Color {
                r: 255,
                g: 0,
                b: 0,
                a: 255,
            }),
        )
        .unwrap();
        let pixels = read_rgba(&device, &queue, &target);
        let offset = (4 * 16 + 8) * 4;
        <[u8; 4]>::try_from(&pixels[offset..offset + 4]).unwrap()
    };
    // Decoding is asynchronous. Once ready, the same pixmap must render on
    // both the initial upload and a second frame reusing its cached atlas slot.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let pixel = render();
        if pixel == cyan {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "image never reached GPU: {pixel:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(render(), cyan);
}

#[test]
fn resized_gpu_frames_filter_only_the_current_backdrop_and_match_cpu() {
    use fission_ir::op::BackdropFilter;
    use fission_render::{Color, DisplayList, DisplayOp, LayoutRect, RenderScene};
    use fission_render_vello::{
        cpu, gpu::GpuSceneRenderer, parley::FontContext, VelloTextMeasurer,
    };
    use std::sync::{Arc, Mutex};

    let (device, queue) = headless_device();
    let mut gpu = GpuSceneRenderer::new(&device, &queue, TextureFormat::Rgba8Unorm);
    let measurer = Arc::new(VelloTextMeasurer::new(Arc::new(Mutex::new(
        FontContext::new(),
    ))));
    let background = Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    };
    for (width, height, filtered) in [(48, 24, true), (32, 16, false), (64, 32, true)] {
        let bounds = LayoutRect::new(0.0, 0.0, width as f32, height as f32);
        let mut list = DisplayList::new(bounds);
        if filtered {
            let rect = LayoutRect::new(0.0, 0.0, width as f32 / 2.0, height as f32);
            list.push(DisplayOp::BackdropFilter {
                rect,
                filter: BackdropFilter::Chain(vec![
                    BackdropFilter::Saturate(0.0),
                    BackdropFilter::Brightness(0.5),
                ]),
                corner_radius: 0.0,
                bounds: rect,
                node_id: None,
                corner_radii: None,
            });
        }
        let scene = RenderScene::from_display_list(list);
        let target = texture(&device, width, height, TextureFormat::Rgba8Unorm);
        gpu.render(
            &device,
            &queue,
            &scene,
            measurer.clone(),
            1.0,
            &target.create_view(&Default::default()),
            width,
            height,
            Some(background),
        )
        .unwrap();
        let actual = read_rgba(&device, &queue, &target);
        let reference =
            cpu::render_to_rgba8(&scene, width, height, background, 1.0, measurer.clone()).unwrap();
        assert_eq!(actual.len(), reference.len());
        assert!(
            actual
                .iter()
                .zip(reference)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "CPU/GPU backdrop mismatch at {width}x{height}"
        );
        let row = &actual[(width * height * 2) as usize..];
        if filtered {
            // Half the luminance of an opaque red pixel, not the original background.
            assert!(
                row[..3].iter().all(|v| v.abs_diff(27) <= 1),
                "{:?}",
                &row[..4]
            );
            assert_eq!(row[3], 255);
        } else {
            assert_eq!(&row[..4], &[255, 0, 0, 255]);
        }
        let right = (width as usize - 1) * 4;
        assert_eq!(&row[right..right + 4], &[255, 0, 0, 255]);
    }
}

#[test]
fn surface_copy_preserves_orientation_alpha_and_reconfigured_sources() {
    let (device, queue) = headless_device();
    let source = texture(&device, 2, 2, TextureFormat::Rgba8Unorm);
    upload(
        &queue,
        &source,
        &[
            255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 0, 0, 255, 255, 255, 255,
        ],
    );
    let target = texture(&device, 2, 2, TextureFormat::Rgba8Unorm);
    upload(&queue, &target, &[64, 32, 0, 255].repeat(4));
    let mut blitter = SurfaceBlitter::new(
        &device,
        target.format(),
        &source.create_view(&Default::default()),
        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
    );
    copy(&device, &queue, &blitter, &target);
    let actual = read_rgba(&device, &queue, &target);
    let expected = [
        255_u8, 0, 0, 255, 32, 144, 0, 255, 64, 32, 0, 255, 255, 255, 255, 255,
    ];
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 1),
        "premultiplied pixels must keep row orientation and blend correctly: {actual:?}"
    );

    let resized = texture(&device, 3, 1, TextureFormat::Rgba8Unorm);
    let colors = [255_u8, 0, 255, 255, 0, 255, 255, 255, 255, 255, 0, 255];
    upload(&queue, &resized, &colors);
    blitter.update_source(&device, &resized.create_view(&Default::default()));
    let new_target = texture(&device, 3, 1, TextureFormat::Rgba8Unorm);
    copy(&device, &queue, &blitter, &new_target);
    assert_eq!(read_rgba(&device, &queue, &new_target), colors);

    let reconfigured = texture(&device, 3, 1, TextureFormat::Bgra8Unorm);
    let blitter = SurfaceBlitter::new(
        &device,
        reconfigured.format(),
        &resized.create_view(&Default::default()),
        None,
    );
    copy(&device, &queue, &blitter, &reconfigured);
    assert_eq!(read_rgba(&device, &queue, &reconfigured), colors);
}
