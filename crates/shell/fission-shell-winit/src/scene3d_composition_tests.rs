//! Check the 3D shader, depth target and presentation copy with a real device.
//! A headless adapter can run this test. It does not qualify hardware selection
//! or substitute for the native window tests.
use super::{copy, read_rgba, texture, SurfaceBlitter};
use crate::{scene3d_renderer::Scene3DRenderer, Scene3DExternalSurface};
use fission_3d::{decode_legacy_render_packet, Point3D, Primitive3D};
use fission_render::{DisplayList, DisplayOp, LayoutRect, RenderScene};
use fission_render_vello::{
    gpu::{ExternalTextureBindings, ExternalTextureId, GpuSceneRenderer},
    parley::FontContext,
    VelloTextMeasurer,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use wgpu::{Device, Queue, TextureFormat};

struct SceneProbe {
    device: Device,
    queue: Queue,
    renderer: Scene3DRenderer,
    compositor: GpuSceneRenderer,
    measurer: Arc<VelloTextMeasurer>,
    surfaces: std::collections::HashMap<u64, Scene3DExternalSurface>,
}

impl SceneProbe {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("headless WGPU adapter");
        eprintln!("3D readback: {:?}", adapter.get_info());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let renderer = Scene3DRenderer::new(&device, &queue, 32, 32, TextureFormat::Rgba8Unorm);
        let compositor = GpuSceneRenderer::new(&device, &queue, TextureFormat::Rgba8Unorm);
        let measurer = Arc::new(VelloTextMeasurer::new(Arc::new(Mutex::new(
            FontContext::new(),
        ))));
        Self {
            compositor,
            measurer,
            device,
            queue,
            renderer,
            surfaces: Default::default(),
        }
    }

    fn draw(&mut self, label: &str, data: &[u8], width: u32, height: u32) -> Vec<u8> {
        let packet = decode_legacy_render_packet(data, width as f32, height as f32).unwrap();
        let Self {
            compositor,
            measurer,
            device,
            queue,
            renderer,
            surfaces,
        } = self;
        // Switching plots must also work when the mounting widget is reused.
        let (view, viewport) =
            Scene3DExternalSurface::prepare(surfaces, renderer, device, 1, width, height);
        let report = renderer.render_prepared(device, queue, &view, &packet.prepared, viewport);
        assert!(
            report.ready && report.meaningful_content && report.diagnostics.is_empty(),
            "{label}: {:?}",
            report.diagnostics
        );
        assert!(
            report.draw_calls > 0 && report.triangles > 0,
            "empty draw: {label}"
        );
        // Exercise the same external-texture resolve as a normal frame. A
        // successful draw to the offscreen surface alone can still leave the
        // window blank. Also keep a HiDPI case in each resize sequence.
        let scale = if height > width { 2.0 } else { 1.0 };
        let rect = LayoutRect::new(0.0, 0.0, width as f32 / scale, height as f32 / scale);
        let mut list = DisplayList::new(rect);
        list.push(DisplayOp::DrawSurface {
            rect,
            surface_id: 1,
            position: 0,
            bounds: rect,
            node_id: None,
        });
        let mut bindings = ExternalTextureBindings::new();
        bindings.insert(ExternalTextureId(1), view);
        let composed = texture(device, width, height, TextureFormat::Rgba8Unorm);
        let view = composed.create_view(&Default::default());
        compositor
            .render_with_external_textures(
                device,
                queue,
                &RenderScene::from_display_list(list),
                measurer.clone(),
                f64::from(scale),
                &view,
                width,
                height,
                None,
                &bindings,
            )
            .expect("composite the embedded 3D texture");
        let target = texture(device, width, height, TextureFormat::Bgra8Unorm);
        let blitter = SurfaceBlitter::new(device, target.format(), &view, None);
        copy(device, queue, &blitter, &target);
        let pixels = read_rgba(device, queue, &target);
        // Reject an all-black frame, a flat clear colour and a few bright edge pixels.
        let mut lit = 0;
        for pixel in pixels.chunks_exact(4) {
            let contrast: u16 = pixel[..3]
                .iter()
                .zip(&pixels[..3])
                .map(|(a, b)| u16::from(a.abs_diff(*b)))
                .sum();
            if pixel[3] > 200 && contrast > 60 && pixel[..3].iter().any(|c| *c > 64) {
                lit += 1;
            }
        }
        assert!(
            lit > width * height / 500,
            "{label}: only {lit} foreground pixels at {width}x{height}"
        );
        if matches!(
            label,
            "globe-basic" | "globe-markers" | "scene3d-globe-status"
        ) {
            // Foreground against the background is not sufficient here: a
            // blue globe with every marker on its reverse would pass.
            let mut yellow = 0;
            let mut red = 0;
            let mut green = 0;
            for pixel in pixels.chunks_exact(4) {
                let [r, g, b] = [pixel[0], pixel[1], pixel[2]];
                if r > 100 && g > 92 && b < 80 {
                    yellow += 1;
                }
                if r > 100 && g < r / 2 && b < r / 2 {
                    red += 1;
                }
                if g > 84 && b > 65 && g > b && r < g / 2 {
                    green += 1;
                }
            }
            assert!(
                red > 8 && yellow > 8 && green > 8,
                "{label} {width}x{height}: visible marker pixels {red}/{yellow}/{green}"
            );
        }
        pixels
    }
}

#[test]
fn an_opaque_sphere_hides_geometry_inside_it_in_either_draw_order() {
    let mut probe = SceneProbe::new();
    let mut objects = vec![
        Primitive3D::Sphere {
            center: Point3D::new(0., 0., 0.),
            radius: 1.5,
            color: fission_core::op::Color::BLUE,
        },
        Primitive3D::Cube {
            center: Point3D::new(0., 0., 0.),
            size: 1.,
            color: fission_core::op::Color::RED,
        },
    ];
    for _ in 0..2 {
        let pixels = probe.draw("sphere", &bincode::serialize(&objects).unwrap(), 400, 300);
        let centre = &pixels[(150 * 400 + 200) * 4..][..3];
        assert!(
            centre[2] > 80 && centre[2] > centre[0],
            "expected blue sphere, got {centre:?}"
        );
        assert!(
            !pixels
                .chunks_exact(4)
                .any(|p| p[0].saturating_sub(p[2]) > 50),
            "inner cube leaked through sphere"
        );
        objects.reverse();
    }
}

#[test]
fn legacy_geometry_remains_visible_and_changes_colour_after_resize() {
    let mut probe = SceneProbe::new();
    for (width, height, color, channel) in [
        (480, 270, fission_core::op::Color::RED, 0),
        (480, 270, fission_core::op::Color::BLUE, 2),
        (240, 360, fission_core::op::Color::BLUE, 2),
        (480, 270, fission_core::op::Color::RED, 0),
    ] {
        let bytes = bincode::serialize(&vec![Primitive3D::Cube {
            center: Point3D::new(0., 0., 0.),
            size: 2.,
            color,
        }])
        .unwrap();
        let pixels = probe.draw("cube", &bytes, width, height);
        let passed = pixels
            .chunks_exact(4)
            .filter(|pixel| {
                pixel[channel] > 80 && pixel[channel].saturating_sub(pixel[2 - channel]) > 50
            })
            .count();
        assert!(passed > 100, "missing {color:?} cube: {passed} pixels");
    }
}

#[test]
#[ignore = "reads the actual chart fixture payloads exported by scripts/run_gallery_qa.sh"]
fn chart_packets_paint_visible_geometry() -> anyhow::Result<()> {
    let dir = PathBuf::from(std::env::var("FISSION_CHART_PACKETS")?);
    let mut probe = SceneProbe::new();
    let mut count = 0;
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("scene") {
            continue;
        }
        let label = path.file_stem().unwrap().to_string_lossy();
        let data = std::fs::read(&path)?;
        // The wide readback doubles as the 800×600 documentation image.
        let pixels = probe.draw(&label, &data, 800, 600);
        image::save_buffer(
            path.with_extension("png"),
            &pixels,
            800,
            600,
            image::ColorType::Rgba8,
        )?;
        probe.draw(&label, &data, 320, 460);
        count += 1;
    }
    anyhow::ensure!(count > 0, "no scene packets to test");
    eprintln!("Read back {count} 3D plots at wide and narrow sizes");
    Ok(())
}
