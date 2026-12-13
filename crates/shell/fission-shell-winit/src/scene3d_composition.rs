//! GPU surfaces for embedded 3D content. One widget keeps one render target
//! until its physical dimensions change. The incoming scene can change on
//! every frame, independently of target allocation.
use super::{scene3d_renderer, RenderState};
use fission_render_vello::gpu::{ExternalTextureBindings, ExternalTextureId};
use std::collections::{HashMap, HashSet};

pub(super) struct Scene3DExternalSurface {
    texture: wgpu::Texture,
    width: u32,
    height: u32,
    renderable: bool,
}

impl Scene3DExternalSurface {
    pub(super) fn prepare(
        surfaces: &mut HashMap<u64, Self>,
        renderer: &mut scene3d_renderer::Scene3DRenderer,
        device: &wgpu::Device,
        surface_id: u64,
        width: u32,
        height: u32,
    ) -> (wgpu::TextureView, scene3d_renderer::Scene3DViewport) {
        let cached = surfaces
            .entry(surface_id)
            .or_insert_with(|| Scene3DExternalSurface::new(device, width, height));
        if cached.width != width || cached.height != height || !cached.renderable {
            *cached = Scene3DExternalSurface::new(device, width, height);
        }
        let view = cached
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        renderer.resize(device, width, height);
        let viewport = scene3d_renderer::Scene3DViewport {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
        };
        (view, viewport)
    }

    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fission scene3d composited surface"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            texture,
            width,
            height,
            renderable: true,
        }
    }

    fn compatibility(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fission scene3d compatibility surface"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[196, 36, 48, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        Self {
            texture,
            width,
            height,
            renderable: false,
        }
    }
}

fn bind_scene3d_compatibility_surface(
    surfaces: &mut HashMap<u64, Scene3DExternalSurface>,
    bindings: &mut ExternalTextureBindings,
    live: &mut HashSet<u64>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    surface_id: u64,
    width: u32,
    height: u32,
    reason: &str,
) {
    live.insert(surface_id);
    let cached = surfaces.entry(surface_id).or_insert_with(|| {
        log::warn!("Fission 3D compatibility surface: {reason}");
        Scene3DExternalSurface::compatibility(device, queue, width, height)
    });
    if cached.width != width || cached.height != height || cached.renderable {
        log::warn!("Fission 3D compatibility surface: {reason}");
        *cached = Scene3DExternalSurface::compatibility(device, queue, width, height);
    }
    bindings.insert(
        ExternalTextureId(surface_id),
        cached
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default()),
    );
}

pub(super) fn scene3d_hardware_adapter_supported(device_type: wgpu::DeviceType) -> bool {
    device_type != wgpu::DeviceType::Cpu
}

pub(super) fn render_scene3d_external_surfaces(
    render_state: &mut RenderState<'_>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    surfaces: &[fission_shell::NativeSurfaceFrame],
    scale_factor: f64,
) -> (ExternalTextureBindings, bool) {
    let mut bindings = ExternalTextureBindings::new();
    let mut live = HashSet::new();
    let mut all_ready = true;
    let max_dimension = device
        .limits()
        .max_texture_dimension_2d
        .min(u16::MAX as u32);

    for surface in surfaces {
        let modern = surface
            .payload
            .starts_with(fission_scene3d::SCENE3D_EMBED_MAGIC);
        #[cfg(feature = "three-d")]
        let legacy = if modern {
            None
        } else {
            fission_3d::decode_legacy_render_packet(
                &surface.payload,
                surface.rect.size.width,
                surface.rect.size.height,
            )
            .ok()
        };
        #[cfg(not(feature = "three-d"))]
        let legacy: Option<()> = None;
        if !modern && legacy.is_none() {
            continue;
        }
        let surface_id = fission_render::embed_surface_id(
            &fission_ir::EmbedKind::Custom(Vec::new()),
            surface.widget_id,
        );

        let width = (f64::from(surface.rect.size.width) * scale_factor)
            .round()
            .max(1.0) as u32;
        let height = (f64::from(surface.rect.size.height) * scale_factor)
            .round()
            .max(1.0) as u32;
        if !render_state.scene3d_hardware_supported {
            bind_scene3d_compatibility_surface(
                &mut render_state.scene3d_surfaces,
                &mut bindings,
                &mut live,
                device,
                queue,
                surface_id,
                width,
                height,
                "the selected adapter is software; Fission 3D requires a hardware GPU",
            );
            continue;
        }
        if width > max_dimension || height > max_dimension {
            bind_scene3d_compatibility_surface(
                &mut render_state.scene3d_surfaces,
                &mut bindings,
                &mut live,
                device,
                queue,
                surface_id,
                width,
                height,
                &format!("surface {width}x{height} exceeds the adapter limit {max_dimension}"),
            );
            continue;
        }

        live.insert(surface_id);
        let (view, viewport) = Scene3DExternalSurface::prepare(
            &mut render_state.scene3d_surfaces,
            &mut render_state.scene3d_renderer,
            device,
            surface_id,
            width,
            height,
        );
        let report = if modern {
            render_state.scene3d_renderer.render_packet(
                surface_id,
                device,
                queue,
                &view,
                &surface.payload,
                viewport,
            )
        } else {
            #[cfg(feature = "three-d")]
            {
                render_state.scene3d_renderer.render_prepared(
                    device,
                    queue,
                    &view,
                    &legacy.expect("legacy packet was decoded").prepared,
                    viewport,
                )
            }
            #[cfg(not(feature = "three-d"))]
            {
                unreachable!("legacy surfaces are unavailable without the three-d feature")
            }
        };
        bindings.insert(ExternalTextureId(surface_id), view);
        all_ready &= report.ready;
        if report.first_meaningful_content {
            log::info!(
                "Fission 3D first meaningful content: draws={}, triangles={}, mesh_uploads={}, texture_uploads={}",
                report.draw_calls,
                report.triangles,
                report.uploaded_meshes,
                report.uploaded_textures,
            );
        }
        for diagnostic in report.diagnostics {
            log::warn!("Fission 3D {:?}: {}", diagnostic.kind, diagnostic.message);
        }
    }
    render_state
        .scene3d_surfaces
        .retain(|surface_id, _| live.contains(surface_id));
    render_state.scene3d_renderer.retain_packet_cache(&live);
    (bindings, all_ready)
}
