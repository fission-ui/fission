use crate::web_backend::WebSurfaceFrame;
mod animation;
mod scroll_textures;
mod transform_matrix;
use anyhow::Result;
use fission_core::diff::diff_ir;
use fission_core::env::{Env, VideoStateMap, WebStateMap};
use fission_core::internal::downcast_render_object;
use fission_core::internal::{build_layout_tree, update_layout_tree};
use fission_core::scrollbar::{scrollbar_geometry_for_node, ScrollbarPalette, ScrollbarStyle};
use fission_core::{LayoutPoint, ScrollStateMap, ViewportStateMap};
use fission_core::{MotionPropertyId, MotionStateMap};
use fission_diagnostics::prelude as diag;
use fission_diagnostics::{SnapshotBlob, SnapshotKind, SnapshotProvider};
use fission_ir::{CompositeScalar, CoreIR, EmbedKind, FlexDirection, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutEngine, LayoutInputNode, LayoutRect, LayoutSize, LayoutSnapshot};
use fission_render::{
    embed_surface_id, BoxShadow, Color as RenderColor, DisplayList, DisplayOp, Fill, LayerClip,
    RenderLayer, RenderNode, RenderScene, Renderer, Stroke,
};
use fission_shell::{NativeSurfaceFrame, VideoSurfaceFrame};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use transform_matrix::*;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

fn render_trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("FISSION_RENDER_TRACE").is_ok())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InvalidationSet {
    pub build: bool,
    pub layout: bool,
    pub paint: bool,
    pub composite: bool,
}

impl InvalidationSet {
    pub fn mark_build(&mut self) {
        self.build = true;
        self.layout = true;
        self.paint = true;
        self.composite = true;
    }

    pub fn mark_layout(&mut self) {
        self.layout = true;
        self.paint = true;
        self.composite = true;
    }

    pub fn mark_paint(&mut self) {
        self.paint = true;
        self.composite = true;
    }

    pub fn mark_composite(&mut self) {
        self.composite = true;
    }

    pub fn merge(&mut self, other: Self) {
        self.build |= other.build;
        self.layout |= other.layout;
        self.paint |= other.paint;
        self.composite |= other.composite;
    }

    pub fn any(self) -> bool {
        self.build || self.layout || self.paint || self.composite
    }

    pub fn highest_class(self) -> &'static str {
        if self.build {
            "build"
        } else if self.layout {
            "layout"
        } else if self.paint {
            "paint"
        } else if self.composite {
            "composite"
        } else {
            "none"
        }
    }

    pub fn labels(self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        if self.build {
            labels.push("build");
        }
        if self.layout {
            labels.push("layout");
        }
        if self.paint {
            labels.push("paint");
        }
        if self.composite {
            labels.push("composite");
        }
        if labels.is_empty() {
            labels.push("none");
        }
        labels
    }
}

pub(crate) fn software_frame_needs_raster(
    frame_valid: bool,
    invalidations: InvalidationSet,
    paint_misses: usize,
    has_dynamic_surfaces: bool,
) -> bool {
    !frame_valid || invalidations.any() || paint_misses > 0 || has_dynamic_surfaces
}

#[derive(Debug, Clone)]
struct BoundaryCacheEntry {
    hash: u64,
    layer: RenderLayer,
}

#[derive(Debug, Clone)]
struct OpacityBinding {
    layer_path: Vec<usize>,
    scalar: CompositeScalar,
}

#[derive(Debug, Clone)]
struct TransformBinding {
    layer_path: Vec<usize>,
    rect: LayoutRect,
    layout_transform: Option<[f32; 16]>,
    scroll: Option<ScrollTransform>,
    viewport: Option<WidgetId>,
    translate_x: Option<CompositeScalar>,
    translate_y: Option<CompositeScalar>,
    scale: Option<CompositeScalar>,
    rotation: Option<CompositeScalar>,
    path_offset: Option<fission_ir::op::PathOffset>,
}

#[derive(Debug, Clone)]
struct ScrollbarBinding {
    node_path: Vec<usize>,
    node_id: WidgetId,
}

#[derive(Debug, Clone)]
struct ScrollTransform {
    node_id: WidgetId,
    direction: FlexDirection,
}

#[derive(Debug, Clone, Default)]
struct RetainedDynamicOps {
    opacity: Vec<OpacityBinding>,
    transform: Vec<TransformBinding>,
    scrollbar: Vec<ScrollbarBinding>,
}

#[derive(Debug, Clone)]
pub struct CompositorTexturePlan {
    pub key: u64,
    pub bounds: LayoutRect,
    pub scene: Option<RenderScene>,
    pub scene_cache_key: Option<u64>,
    pub content_key: u64,
    pub local_dynamic: bool,
    pub composite_dynamic: bool,
    pub opacity: f32,
    pub transform: Option<[f32; 16]>,
    pub transform_clip: bool,
    pub clip: Option<LayerClip>,
    pub children: Vec<CompositorTexturePlan>,
    pub(super) source: Option<TextureSource>,
}

#[derive(Debug, Clone)]
pub(super) enum TextureSource {
    Layer(Vec<usize>),
    ScrollContent(Vec<usize>, f32),
    Scrollbar(Vec<usize>),
}

impl TextureSource {
    fn path(&self) -> &[usize] {
        match self {
            Self::Layer(path) | Self::ScrollContent(path, _) | Self::Scrollbar(path) => path,
        }
    }

    fn transform(&self, layer: &RenderLayer) -> Option<[f32; 16]> {
        let mut matrix = layer.style.transform?;
        if let Self::ScrollContent(_, scale) = self {
            // Sampling cached glyphs between texels blurs even a stationary
            // list at a fractional scroll limit. Snap presentation only.
            for value in &mut matrix[12..14] {
                *value = (*value * scale).round() / scale;
            }
        }
        Some(matrix)
    }
}

pub struct Pipeline {
    pub prev_ir: Option<CoreIR>,
    pub last_snapshot: Option<LayoutSnapshot>,
    pub paint_cache: HashMap<WidgetId, (u64, DisplayList)>,
    boundary_cache: HashMap<WidgetId, BoundaryCacheEntry>,
    pub last_scroll_offsets: HashMap<WidgetId, u32>,
    pub video_surfaces: Vec<VideoSurfaceFrame>,
    pub web_surfaces: Vec<WebSurfaceFrame>,
    /// Opaque custom embeds available to registered native-surface handlers.
    pub native_surfaces: Vec<NativeSurfaceFrame>,
    pub last_viewport: Option<LayoutRect>,
    pub layout_invariant_violation_count: u32,
    pub layout_full_rebuild_count: u32,
    retained_scene: Option<RenderScene>,
    retained_paint_op_count: usize,
    has_surface_embeds: bool,
    // A rebuild can produce identical output, and a scroll can change pixels
    // without a rebuild. Track changes to the prepared scene, not build ticks.
    pub(crate) scene_revision: u64,
    retained_dynamic_ops: RetainedDynamicOps,
    pending_paint_nodes: HashSet<WidgetId>,
    layout_input_nodes: Vec<LayoutInputNode>,
    pending_layout_dirty_nodes: HashSet<WidgetId>,
    pending_layout_invalidated: bool,
    pending_layout_full: bool,
    compositor_animation_keys: HashSet<(WidgetId, MotionPropertyId)>,
    runtime_dynamic_nodes: HashSet<WidgetId>,
    runtime_dynamic_subtrees: HashMap<WidgetId, bool>,
    retained_texture_plans: OnceLock<Vec<CompositorTexturePlan>>,
    texture_plan_scale: f64,
    retained_texture_root_transform: Option<[f32; 16]>,
    viewport_state: ViewportStateMap,
    scrollbar_paint: ScrollbarPalette,
}

pub struct PipelineStats {
    pub dirty_nodes: usize,
    pub layout_updates: usize,
    pub paint_misses: usize,
    pub paint_hits: usize,
    pub video_surfaces: usize,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            prev_ir: None,
            last_snapshot: None,
            paint_cache: HashMap::new(),
            boundary_cache: HashMap::new(),
            last_scroll_offsets: HashMap::new(),
            video_surfaces: Vec::new(),
            web_surfaces: Vec::new(),
            native_surfaces: Vec::new(),
            last_viewport: None,
            layout_invariant_violation_count: 0,
            layout_full_rebuild_count: 0,
            retained_scene: None,
            retained_paint_op_count: 0,
            has_surface_embeds: false,
            scene_revision: 0,
            retained_dynamic_ops: RetainedDynamicOps::default(),
            pending_paint_nodes: HashSet::new(),
            layout_input_nodes: Vec::new(),
            pending_layout_dirty_nodes: HashSet::new(),
            pending_layout_invalidated: false,
            pending_layout_full: true,
            compositor_animation_keys: HashSet::new(),
            runtime_dynamic_nodes: HashSet::new(),
            runtime_dynamic_subtrees: HashMap::new(),
            retained_texture_plans: OnceLock::new(),
            texture_plan_scale: 1.0,
            retained_texture_root_transform: None,
            viewport_state: ViewportStateMap::default(),
            scrollbar_paint: ScrollbarPalette::default(),
        }
    }

    pub fn set_viewport_state(&mut self, viewport_state: &ViewportStateMap) {
        self.viewport_state = viewport_state.clone();
    }

    pub fn scroll_offsets_changed(&self, scroll_map: &ScrollStateMap) -> bool {
        scroll_offsets_changed(&self.last_scroll_offsets, scroll_map)
    }

    /// Names the scroll views whose bar should be drawn forward.
    pub fn set_active_scrollbars(&mut self, active: HashSet<WidgetId>) {
        self.scrollbar_paint.set_active_nodes(active);
    }

    pub fn take_video_surfaces(&mut self) -> Vec<VideoSurfaceFrame> {
        std::mem::take(&mut self.video_surfaces)
    }

    pub fn take_web_surfaces(&mut self) -> Vec<WebSurfaceFrame> {
        std::mem::take(&mut self.web_surfaces)
    }

    pub fn invalidate_layout_all(&mut self) {
        self.pending_layout_full = true;
        self.pending_layout_dirty_nodes.clear();
    }

    pub fn replace_ir(&mut self, next_ir: CoreIR, env: &Env) -> InvalidationSet {
        let mut invalidation = InvalidationSet::default();
        let mut changed_nodes = HashSet::new();
        let mut changed_layout_nodes = HashSet::new();
        let mut changed_paint_nodes = HashSet::new();
        let mut paint_only_change = false;
        self.scrollbar_paint.set_theme(&env.theme.tokens);
        let mut rebuild_layout_tree = self.prev_ir.is_none();

        if let Some(prev_ir) = &self.prev_ir {
            let diff = diff_ir(prev_ir, &next_ir);
            changed_nodes.extend(diff.dirty_layout.iter().copied());
            changed_nodes.extend(diff.dirty_paint.iter().copied());
            changed_nodes.extend(diff.dirty_composite.iter().copied());
            changed_paint_nodes.extend(diff.dirty_paint.iter().copied());
            paint_only_change = !diff.dirty_paint.is_empty()
                && diff.dirty_layout.is_empty()
                && diff.dirty_composite.is_empty();
            if !diff.dirty_layout.is_empty() {
                invalidation.mark_layout();
                self.pending_layout_invalidated = true;
                changed_layout_nodes.extend(diff.dirty_layout.iter().copied());
                self.pending_layout_dirty_nodes
                    .extend(diff.dirty_layout.iter().copied());
            }
            if !diff.dirty_paint.is_empty() {
                invalidation.mark_paint();
            }
            if !diff.dirty_composite.is_empty() {
                invalidation.mark_composite();
            }
            rebuild_layout_tree = rebuild_layout_tree || invalidation.layout;
        } else {
            invalidation.mark_build();
            self.pending_layout_full = true;
            self.pending_layout_dirty_nodes.clear();
        }

        if rebuild_layout_tree {
            if let Some(prev_ir) = self.prev_ir.as_ref() {
                let updated_nodes = update_layout_tree(
                    prev_ir,
                    &next_ir,
                    &mut self.layout_input_nodes,
                    &changed_layout_nodes,
                    env,
                );
                self.pending_layout_dirty_nodes.extend(updated_nodes);
            } else {
                self.layout_input_nodes = build_layout_tree(&next_ir, env);
            }
        }

        if invalidation.layout {
            self.pending_layout_full |= self.prev_ir.is_none();
        }

        self.prev_ir = Some(next_ir);
        self.invalidate_boundary_cache_for_nodes(&changed_nodes);
        let dynamic_metadata_changed = self.refresh_retained_metadata();
        if dynamic_metadata_changed {
            invalidation.mark_paint();
        }
        if dynamic_metadata_changed {
            self.invalidate_retained_scene();
        } else if paint_only_change && self.retained_scene.is_some() {
            // Paint updates do not change layer geometry or composite bindings.
            // Keep the retained scene and replace only the changed nodes' local
            // display lists during prepare_current. Invalidated ancestor cache
            // entries are already removed above, so a later full rebuild cannot
            // reuse stale descendants.
            self.pending_paint_nodes.extend(changed_paint_nodes);
            self.retained_texture_plans.take();
        } else if invalidation.any() {
            self.invalidate_retained_scene();
        }
        invalidation
    }

    pub fn ensure_layout(
        &mut self,
        viewport: LayoutRect,
        layout_engine: &mut LayoutEngine,
        scroll_map: &ScrollStateMap,
    ) -> Result<usize> {
        let viewport_changed = self.last_viewport.map(|v| v != viewport).unwrap_or(true);
        let needs_full =
            self.pending_layout_full || self.last_snapshot.is_none() || viewport_changed;

        if !needs_full && !self.pending_layout_invalidated {
            self.last_viewport = Some(viewport);
            return Ok(0);
        }

        let start_layout = Instant::now();
        if let Some(ir) = &self.prev_ir {
            layout_engine.set_layout_direction(ir.layout_direction);
        }
        let dirty_layout_nodes = if needs_full {
            self.layout_input_nodes.len()
        } else {
            self.pending_layout_dirty_nodes.len()
        };
        let (snapshot, full_rebuild) = if needs_full {
            self.layout_full_rebuild_count = self.layout_full_rebuild_count.saturating_add(1);
            let root_id = self
                .prev_ir
                .as_ref()
                .and_then(|ir| ir.root)
                .expect("no root in IR");
            (
                layout_engine.compute_layout(
                    &self.layout_input_nodes,
                    root_id,
                    viewport.size,
                    &|id| scroll_map.get_offset(id),
                )?,
                true,
            )
        } else {
            let root_id = self
                .prev_ir
                .as_ref()
                .and_then(|ir| ir.root)
                .expect("no root in IR");
            (
                layout_engine.compute_layout_incremental(
                    &self.layout_input_nodes,
                    root_id,
                    viewport.size,
                    &|id| scroll_map.get_offset(id),
                    self.last_snapshot
                        .as_ref()
                        .expect("incremental layout requires a prior snapshot"),
                    &self.pending_layout_dirty_nodes,
                )?,
                false,
            )
        };
        self.last_snapshot = Some(snapshot);
        self.last_viewport = Some(viewport);
        self.pending_layout_dirty_nodes.clear();
        self.pending_layout_invalidated = false;
        self.pending_layout_full = false;
        if needs_full {
            // A full layout can change resolved paragraph geometry without a
            // corresponding IR or node-bounds change (for example after a
            // viewport or font-metric change). Incremental layout updates are
            // protected by the node hash and bounds in each cache key.
            self.paint_cache.clear();
            self.boundary_cache.clear();
        }
        self.invalidate_retained_scene();

        let duration = start_layout.elapsed().as_nanos() as u64;
        diag::emit(
            diag::DiagCategory::Layout,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::LayoutSummary {
                nodes: self.layout_input_nodes.len() as u32,
                dirty_count: dirty_layout_nodes as u32,
                full_rebuild,
                duration_ns: duration,
            },
        );

        Ok(dirty_layout_nodes)
    }

    pub fn prepare_current(
        &mut self,
        render_viewport_size: LayoutSize,
        layout_viewport_size: LayoutSize,
        resize_preview: bool,
        scroll_map: &ScrollStateMap,
        animation_map: &MotionStateMap,
        video_map: &VideoStateMap,
        web_map: &WebStateMap,
    ) -> Result<PipelineStats> {
        let render_viewport = LayoutRect::new(
            0.0,
            0.0,
            render_viewport_size.width,
            render_viewport_size.height,
        );
        let mut stats = PipelineStats {
            dirty_nodes: if self.pending_layout_full || self.pending_layout_invalidated {
                if self.pending_layout_full {
                    self.layout_input_nodes.len()
                } else {
                    self.pending_layout_dirty_nodes.len()
                }
            } else {
                0
            },
            layout_updates: 0,
            paint_misses: 0,
            paint_hits: 0,
            video_surfaces: 0,
        };

        let ir = self.prev_ir.as_ref().expect("ir missing before render");
        let snapshot = self
            .last_snapshot
            .as_ref()
            .expect("snapshot missing before render");

        self.video_surfaces.clear();
        self.web_surfaces.clear();
        self.native_surfaces.clear();
        // Most scroll frames have no host surfaces to reposition. Avoid walking
        // the entire tree and allocating a visited set to discover that.
        if let Some(root) = ir.root.filter(|_| self.has_surface_embeds) {
            let mut paint_order = 0;
            collect_video_surfaces(
                root,
                ir,
                snapshot,
                video_map,
                web_map,
                scroll_map,
                &self.viewport_state,
                animation_map,
                LayoutPoint::ZERO,
                render_viewport,
                None,
                1.0,
                &mut paint_order,
                &mut self.video_surfaces,
                &mut self.web_surfaces,
                &mut self.native_surfaces,
            );
        }
        stats.video_surfaces = self.video_surfaces.len();

        let scene_replaced = self.retained_scene.is_none() || !self.pending_paint_nodes.is_empty();
        if self.retained_scene.is_some() && !self.pending_paint_nodes.is_empty() {
            let dirty_nodes = std::mem::take(&mut self.pending_paint_nodes);
            let mut paint_updates = HashMap::with_capacity(dirty_nodes.len());
            let mut paint_patch_failed = false;
            for node_id in dirty_nodes {
                let Some(node) = ir.nodes.get(&node_id) else {
                    paint_patch_failed = true;
                    break;
                };
                let Some(geom) = snapshot.nodes.get(&node_id) else {
                    paint_patch_failed = true;
                    break;
                };
                let local_hash = local_paint_hash(ir, node, geom.rect);
                let paint = build_local_paint_list(
                    ir,
                    node_id,
                    node,
                    geom.rect,
                    snapshot.get_resolved_paragraph(node_id),
                );
                if let Some(list) = &paint {
                    self.paint_cache.insert(node_id, (local_hash, list.clone()));
                } else {
                    self.paint_cache.remove(&node_id);
                }
                paint_updates.insert(node_id, paint);
            }

            if paint_patch_failed {
                self.retained_scene = None;
                self.retained_dynamic_ops = RetainedDynamicOps::default();
                self.pending_paint_nodes.clear();
                self.retained_texture_plans.take();
                self.retained_texture_root_transform = None;
            } else if self.retained_scene.is_some() {
                let patched_node_count = paint_updates.len();
                let patched = self
                    .retained_scene
                    .as_mut()
                    .is_some_and(|scene| patch_render_scene_paints(scene, &mut paint_updates));
                if patched {
                    stats.paint_misses += patched_node_count;
                    stats.paint_hits += self.paint_cache.len().saturating_sub(patched_node_count);
                } else {
                    // A missing retained layer means this IR change cannot be
                    // patched safely. Fall back to the normal full scene build.
                    self.retained_scene = None;
                    self.retained_dynamic_ops = RetainedDynamicOps::default();
                    self.pending_paint_nodes.clear();
                    self.retained_texture_plans.take();
                    self.retained_texture_root_transform = None;
                }
            }
        }

        if self.retained_scene.is_none() {
            if render_trace_enabled() {
                eprintln!("[pipeline] rebuilding retained render scene");
            }
            if let Some(root) = ir.root {
                let mut visited = HashSet::new();
                let mut bindings = RetainedDynamicOps::default();
                let caret_hashes = caret_subtree_hashes(ir);
                let content_root = generate_render_layer_recursive(
                    root,
                    ir,
                    snapshot,
                    scroll_map,
                    &self.viewport_state,
                    animation_map,
                    &mut self.paint_cache,
                    &mut self.boundary_cache,
                    &caret_hashes,
                    &self.runtime_dynamic_subtrees,
                    &self.scrollbar_paint,
                    &mut stats.paint_misses,
                    &mut stats.paint_hits,
                    true,
                    &mut visited,
                    &mut bindings,
                    vec![0, 0],
                );
                if let Some(content_root) = content_root {
                    let mut presentation_root = RenderLayer::new(render_viewport);
                    presentation_root.style.clip = Some(LayerClip::Rect(render_viewport));
                    presentation_root
                        .children
                        .push(RenderNode::Layer(content_root));

                    let mut scene = RenderScene::new(render_viewport);
                    scene.roots.push(RenderNode::Layer(presentation_root));
                    self.retained_scene = Some(scene);
                    self.retained_dynamic_ops = bindings;
                }
            }
        }

        let dynamic_change = self.patch_retained_scene(
            render_viewport_size,
            layout_viewport_size,
            resize_preview,
            scroll_map,
            animation_map,
        );
        if scene_replaced || dynamic_change {
            self.scene_revision = self.scene_revision.wrapping_add(1);
        }
        let scene = self
            .retained_scene
            .as_ref()
            .expect("retained render scene missing before render");
        if scene_replaced {
            self.retained_paint_op_count = count_render_paint_ops(scene);
            self.retained_texture_plans.take();
        } else if dynamic_change {
            // Only patch plans if a consumer requested them for this scene.
            if let Some(plans) = self.retained_texture_plans.get_mut() {
                patch_texture_compositor_plans(plans, scene);
            }
        }
        self.retained_texture_root_transform = scene.roots.first().and_then(|root| match root {
            RenderNode::Layer(layer) => layer.style.transform,
            RenderNode::Paint(_) => None,
        });
        diag::emit(
            diag::DiagCategory::Layout,
            diag::DiagLevel::Debug,
            diag::DiagEventKind::PaintSummary {
                segments_reused: stats.paint_hits as u32,
                segments_regenerated: stats.paint_misses as u32,
                paint_ops_total: self.retained_paint_op_count as u32,
            },
        );

        self.last_scroll_offsets.clear();
        self.last_scroll_offsets.extend(
            scroll_map
                .offsets
                .iter()
                .map(|(id, offset)| (*id, offset.to_bits())),
        );

        Ok(stats)
    }

    pub fn render_current(
        &mut self,
        render_viewport_size: LayoutSize,
        layout_viewport_size: LayoutSize,
        resize_preview: bool,
        renderer: &mut dyn Renderer,
        scroll_map: &ScrollStateMap,
        animation_map: &MotionStateMap,
        video_map: &VideoStateMap,
        web_map: &WebStateMap,
    ) -> Result<PipelineStats> {
        let stats = self.prepare_current(
            render_viewport_size,
            layout_viewport_size,
            resize_preview,
            scroll_map,
            animation_map,
            video_map,
            web_map,
        )?;
        let scene = self
            .retained_scene
            .as_ref()
            .expect("retained render scene missing before render");
        renderer.render_scene(scene)?;
        Ok(stats)
    }

    pub fn render(
        &mut self,
        next_ir: CoreIR,
        viewport_size: LayoutSize,
        layout_engine: &mut LayoutEngine,
        scroll_map: &ScrollStateMap,
        renderer: &mut dyn Renderer,
        video_map: &VideoStateMap,
        web_map: &WebStateMap,
        env: &Env,
    ) -> Result<PipelineStats> {
        self.replace_ir(next_ir, env);
        let viewport = LayoutRect::new(0.0, 0.0, viewport_size.width, viewport_size.height);
        let layout_updates = self.ensure_layout(viewport, layout_engine, scroll_map)?;
        let mut stats = self.render_current(
            viewport_size,
            viewport_size,
            false,
            renderer,
            scroll_map,
            &MotionStateMap::default(),
            video_map,
            web_map,
        )?;
        stats.layout_updates = layout_updates;
        Ok(stats)
    }

    fn refresh_retained_metadata(&mut self) -> bool {
        self.compositor_animation_keys.clear();
        self.has_surface_embeds = false;

        let Some(ir) = self.prev_ir.as_ref() else {
            let changed = !self.runtime_dynamic_nodes.is_empty()
                || self
                    .runtime_dynamic_subtrees
                    .values()
                    .any(|dynamic| *dynamic);
            self.runtime_dynamic_nodes.clear();
            self.runtime_dynamic_subtrees.clear();
            if changed {
                self.boundary_cache.clear();
            }
            self.paint_cache.clear();
            self.boundary_cache.clear();
            return changed;
        };

        self.paint_cache.retain(|node_id, _| {
            ir.nodes
                .get(node_id)
                .is_some_and(|node| matches!(node.op, Op::Paint(_)))
        });
        self.boundary_cache
            .retain(|node_id, _| ir.nodes.contains_key(node_id));

        let mut dynamic_nodes_changed = false;

        for node in ir.nodes.values() {
            self.has_surface_embeds |= matches!(node.op, Op::Layout(LayoutOp::Embed { .. }));
            let mut node_is_runtime_dynamic = matches!(
                node.op,
                Op::Layout(LayoutOp::Scroll { .. })
                    | Op::Layout(LayoutOp::InteractiveViewport { .. })
            );
            if ir
                .custom_render_objects
                .get(&node.id)
                .and_then(downcast_render_object)
                .is_some_and(|render_object| render_object.is_runtime_dynamic())
            {
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .opacity
                .as_ref()
                .and_then(|value| value.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::Opacity));
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .translate_x
                .as_ref()
                .and_then(|value| value.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::TranslateX));
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .translate_y
                .as_ref()
                .and_then(|value| value.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::TranslateY));
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .scale
                .as_ref()
                .and_then(|value| value.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::Scale));
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .rotation
                .as_ref()
                .and_then(|value| value.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::Rotation));
                node_is_runtime_dynamic = true;
            }
            if let Some(target) = node
                .composite
                .path_offset
                .as_ref()
                .and_then(|offset| offset.distance.motion_target)
            {
                self.compositor_animation_keys
                    .insert((target, MotionPropertyId::PathDistance));
                node_is_runtime_dynamic = true;
            }
            if node_is_runtime_dynamic {
                dynamic_nodes_changed |= self.runtime_dynamic_nodes.insert(node.id);
            } else {
                dynamic_nodes_changed |= self.runtime_dynamic_nodes.remove(&node.id);
            }
        }
        let dynamic_nodes_before_prune = self.runtime_dynamic_nodes.len();
        self.runtime_dynamic_nodes
            .retain(|node_id| ir.nodes.contains_key(node_id));
        dynamic_nodes_changed |= dynamic_nodes_before_prune != self.runtime_dynamic_nodes.len();

        let previous_dynamic_subtrees = &self.runtime_dynamic_subtrees;
        if let Some(root) = ir.root {
            let mut memo = HashMap::with_capacity(ir.nodes.len());
            let _ = self.compute_runtime_dynamic_subtree(root, ir, &mut memo);
            let dynamic_subtrees_changed = previous_dynamic_subtrees
                .iter()
                .any(|(node_id, dynamic)| *dynamic && memo.get(node_id).copied() != Some(true))
                || memo.iter().any(|(node_id, dynamic)| {
                    *dynamic && previous_dynamic_subtrees.get(node_id).copied() != Some(true)
                });
            self.runtime_dynamic_subtrees = memo;
            if dynamic_nodes_changed || dynamic_subtrees_changed {
                self.boundary_cache.clear();
                return true;
            }
        } else {
            let dynamic_subtrees_changed =
                previous_dynamic_subtrees.values().any(|dynamic| *dynamic);
            self.runtime_dynamic_subtrees.clear();
            if dynamic_nodes_changed || dynamic_subtrees_changed {
                self.boundary_cache.clear();
                return true;
            }
        }

        dynamic_nodes_changed
    }

    fn invalidate_boundary_cache_for_nodes(&mut self, changed_nodes: &HashSet<WidgetId>) {
        let Some(ir) = self.prev_ir.as_ref() else {
            return;
        };

        let mut invalidated = HashSet::new();
        for node_id in changed_nodes {
            let mut current = Some(*node_id);
            while let Some(current_id) = current {
                if !invalidated.insert(current_id) {
                    break;
                }
                current = ir.nodes.get(&current_id).and_then(|node| node.parent);
            }
        }

        for node_id in invalidated {
            self.boundary_cache.remove(&node_id);
        }
    }

    fn compute_runtime_dynamic_subtree(
        &self,
        node_id: WidgetId,
        ir: &CoreIR,
        memo: &mut HashMap<WidgetId, bool>,
    ) -> bool {
        if let Some(cached) = memo.get(&node_id) {
            return *cached;
        }

        let Some(node) = ir.nodes.get(&node_id) else {
            memo.insert(node_id, false);
            return false;
        };

        let mut dynamic = matches!(
            node.op,
            Op::Layout(LayoutOp::Scroll { .. }) | Op::Layout(LayoutOp::InteractiveViewport { .. })
        );
        dynamic |= node
            .composite
            .opacity
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some();
        dynamic |= node
            .composite
            .translate_x
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some();
        dynamic |= node
            .composite
            .translate_y
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some();
        dynamic |= node
            .composite
            .scale
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some();
        dynamic |= node
            .composite
            .rotation
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some();

        for child in &node.children {
            dynamic |= self.compute_runtime_dynamic_subtree(*child, ir, memo);
        }

        memo.insert(node_id, dynamic);
        dynamic
    }

    #[cfg(test)]
    fn clear_render_caches(&mut self) {
        if render_trace_enabled() {
            eprintln!(
                "[pipeline] clear_render_caches layout_full={} layout_invalidated={} retained_was_present={}",
                self.pending_layout_full,
                self.pending_layout_invalidated,
                self.retained_scene.is_some()
            );
        }
        self.paint_cache.clear();
        self.boundary_cache.clear();
        self.invalidate_retained_scene();
    }

    fn invalidate_retained_scene(&mut self) {
        self.retained_scene = None;
        self.retained_dynamic_ops = RetainedDynamicOps::default();
        self.pending_paint_nodes.clear();
        self.retained_texture_plans.take();
        self.retained_texture_root_transform = None;
    }

    fn patch_retained_scene(
        &mut self,
        render_viewport_size: LayoutSize,
        layout_viewport_size: LayoutSize,
        resize_preview: bool,
        scroll_map: &ScrollStateMap,
        animation_map: &MotionStateMap,
    ) -> bool {
        let Some(scene) = self.retained_scene.as_mut() else {
            return false;
        };

        let scene_bounds = LayoutRect::new(
            0.0,
            0.0,
            render_viewport_size.width,
            render_viewport_size.height,
        );
        let mut changed = scene.bounds != scene_bounds;
        scene.bounds = scene_bounds;
        if let Some(presentation_layer) = layer_mut_at_path(scene, &[0]) {
            presentation_layer.bounds = scene_bounds;
            presentation_layer.style.clip = Some(LayerClip::Rect(scene_bounds));
            let transform = presentation_transform_matrix(
                render_viewport_size,
                layout_viewport_size,
                resize_preview,
            );
            changed |= presentation_layer.style.transform != transform;
            presentation_layer.style.transform = transform;
        }

        for binding in &self.retained_dynamic_ops.opacity {
            let alpha =
                resolve_scalar_value(&binding.scalar, animation_map, MotionPropertyId::Opacity);
            if let Some(layer) = layer_mut_at_path(scene, &binding.layer_path) {
                changed |= layer.style.opacity != alpha;
                layer.style.opacity = alpha;
            }
        }

        for binding in &self.retained_dynamic_ops.transform {
            if let Some(layer) = layer_mut_at_path(scene, &binding.layer_path) {
                let transform = compose_dynamic_layer_transform(
                    binding,
                    scroll_map,
                    &self.viewport_state,
                    animation_map,
                );
                changed |= layer.style.transform != transform;
                layer.style.transform = transform;
            }
        }

        let Some(ir) = self.prev_ir.as_ref() else {
            return changed;
        };
        let Some(snapshot) = self.last_snapshot.as_ref() else {
            return changed;
        };
        for binding in &self.retained_dynamic_ops.scrollbar {
            let Some(scrollbar) = build_scrollbar_paint(
                ir,
                binding.node_id,
                snapshot,
                scroll_map,
                self.scrollbar_paint.style_for(binding.node_id),
            ) else {
                continue;
            };
            if let Some(RenderNode::Paint(list)) =
                render_node_mut_at_path(scene, &binding.node_path)
            {
                changed |= *list != scrollbar;
                // Active rails add one paint op without replacing the scene.
                self.retained_paint_op_count =
                    self.retained_paint_op_count.saturating_sub(list.ops.len())
                        + scrollbar.ops.len();
                *list = scrollbar;
            }
        }
        changed
    }

    pub fn retained_scene(&self) -> Option<&RenderScene> {
        self.retained_scene.as_ref()
    }

    /// Returns plans for the prepared scene at the current display scale (1× by
    /// default). Direct renderers never have to build these localized scenes.
    pub fn texture_compositor_plans(&self) -> &[CompositorTexturePlan] {
        let Some(scene) = self.retained_scene.as_ref() else {
            return &[];
        };
        self.retained_texture_plans
            .get_or_init(|| self.build_texture_compositor_plans(scene))
    }

    pub(crate) fn texture_compositor_plans_at_scale(
        &mut self,
        scale: f64,
    ) -> &[CompositorTexturePlan] {
        if self.texture_plan_scale != scale {
            self.texture_plan_scale = scale;
            self.retained_texture_plans.take();
        }
        self.texture_compositor_plans()
    }

    pub fn texture_compositor_root_transform(&self) -> Option<[f32; 16]> {
        self.retained_texture_root_transform
    }

    fn build_texture_compositor_plans(&self, scene: &RenderScene) -> Vec<CompositorTexturePlan> {
        if self
            .retained_dynamic_ops
            .transform
            .iter()
            .any(|binding| binding.scroll.is_some())
        {
            return self.build_scroll_texture_plans(scene);
        }
        let Some(split_layer_path) = find_texture_compositor_split_layer_path(scene) else {
            return Vec::new();
        };
        let Some(split_layer) = layer_ref_at_path(scene, &split_layer_path) else {
            return Vec::new();
        };
        let mut plans = Vec::new();
        for (child_index, child) in split_layer.children.iter().enumerate() {
            let mut child_path = split_layer_path.clone();
            child_path.push(child_index);
            if let Some(plan) = build_texture_plan_for_node(
                child,
                &child_path,
                true,
                &self.runtime_dynamic_nodes,
                &self.runtime_dynamic_subtrees,
            ) {
                plans.push(plan);
            }
        }
        if render_trace_enabled() {
            for plan in &plans {
                log_texture_plan(plan, 0);
            }
        }
        plans
    }
}

fn log_texture_plan(plan: &CompositorTexturePlan, depth: usize) {
    let indent = "  ".repeat(depth);
    eprintln!(
        "[pipeline] {}plan key={} bounds=({}, {}, {}x{}) scene={} clip={} transform=({:.1},{:.1}) transform_clip={} children={}",
        indent,
        plan.key,
        plan.bounds.origin.x,
        plan.bounds.origin.y,
        plan.bounds.size.width,
        plan.bounds.size.height,
        plan.scene.is_some(),
        plan.clip.is_some(),
        plan.transform.map(|m| m[12]).unwrap_or(0.0),
        plan.transform.map(|m| m[13]).unwrap_or(0.0),
        plan.transform_clip,
        plan.children.len()
    );
    for child in &plan.children {
        log_texture_plan(child, depth + 1);
    }
}

fn layer_mut_at_path<'a>(
    scene: &'a mut RenderScene,
    path: &[usize],
) -> Option<&'a mut RenderLayer> {
    let (root_index, tail) = path.split_first()?;
    let node = scene.roots.get_mut(*root_index)?;
    layer_mut_in_node(node, tail)
}

fn render_node_mut_at_path<'a>(
    scene: &'a mut RenderScene,
    path: &[usize],
) -> Option<&'a mut RenderNode> {
    let (root_index, tail) = path.split_first()?;
    let node = scene.roots.get_mut(*root_index)?;
    render_node_mut_in_node(node, tail)
}

fn render_node_mut_in_node<'a>(
    node: &'a mut RenderNode,
    path: &[usize],
) -> Option<&'a mut RenderNode> {
    if path.is_empty() {
        return Some(node);
    }
    match node {
        RenderNode::Layer(layer) => {
            let (child_index, tail) = path.split_first()?;
            let child = layer.children.get_mut(*child_index)?;
            render_node_mut_in_node(child, tail)
        }
        RenderNode::Paint(_) => None,
    }
}

fn layer_mut_in_node<'a>(node: &'a mut RenderNode, path: &[usize]) -> Option<&'a mut RenderLayer> {
    match node {
        RenderNode::Layer(layer) => {
            if path.is_empty() {
                return Some(layer);
            }
            let (child_index, tail) = path.split_first()?;
            let child = layer.children.get_mut(*child_index)?;
            layer_mut_in_node(child, tail)
        }
        RenderNode::Paint(_) => None,
    }
}

fn layer_ref_at_path<'a>(scene: &'a RenderScene, path: &[usize]) -> Option<&'a RenderLayer> {
    match node_at_path(scene, path)? {
        RenderNode::Layer(layer) => Some(layer),
        RenderNode::Paint(_) => None,
    }
}

fn node_at_path<'a>(scene: &'a RenderScene, path: &[usize]) -> Option<&'a RenderNode> {
    let (root, tail) = path.split_first()?;
    let mut node = scene.roots.get(*root)?;
    for index in tail {
        let RenderNode::Layer(layer) = node else {
            return None;
        };
        node = layer.children.get(*index)?;
    }
    Some(node)
}

fn count_render_paint_ops(scene: &RenderScene) -> usize {
    scene.roots.iter().map(count_render_node_paint_ops).sum()
}

fn count_render_node_paint_ops(node: &RenderNode) -> usize {
    match node {
        RenderNode::Paint(list) => list.ops.len(),
        RenderNode::Layer(layer) => layer.children.iter().map(count_render_node_paint_ops).sum(),
    }
}

fn render_node_bounds(node: &RenderNode) -> LayoutRect {
    match node {
        RenderNode::Paint(list) => list.bounds,
        RenderNode::Layer(layer) => layer.bounds,
    }
}

fn find_texture_compositor_split_layer_path(scene: &RenderScene) -> Option<Vec<usize>> {
    let Some(RenderNode::Layer(presentation_root)) = scene.roots.first() else {
        return None;
    };
    if presentation_root.children.len() != 1 {
        return None;
    }
    let Some(RenderNode::Layer(layer)) = presentation_root.children.first() else {
        return None;
    };
    let mut layer = layer;
    let mut path = vec![0, 0];
    loop {
        let only_child = match layer.children.as_slice() {
            [RenderNode::Layer(child)] => Some(child),
            _ => None,
        };
        let is_plain_wrapper = layer.style.clip.is_none()
            && (layer.style.opacity - 1.0).abs() <= 0.001
            && layer.style.transform.is_none();
        if let (true, Some(child)) = (is_plain_wrapper, only_child) {
            layer = child;
            path.push(0);
        } else {
            return Some(path);
        }
    }
}

#[derive(Debug)]
struct TexturePlanCandidate<'a> {
    node: &'a RenderNode,
    path: Vec<usize>,
}

fn build_texture_plan_for_node(
    node: &RenderNode,
    node_path: &[usize],
    force: bool,
    runtime_dynamic_nodes: &HashSet<WidgetId>,
    runtime_dynamic_subtrees: &HashMap<WidgetId, bool>,
) -> Option<CompositorTexturePlan> {
    let candidate = find_nested_texture_plan_candidate(
        node,
        node_path,
        force,
        runtime_dynamic_nodes,
        runtime_dynamic_subtrees,
    )?;
    let bounds = render_node_bounds(candidate.node);
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return None;
    }

    match candidate.node {
        RenderNode::Paint(list) => {
            let scene = localized_scene_for_compositor_children(
                vec![RenderNode::Paint(list.clone())],
                bounds,
            );
            let scene_cache_key = scene_cache_key(&scene);
            let content_key = plan_content_key(Some(scene_cache_key), &[]);
            Some(CompositorTexturePlan {
                key: texture_plan_key_for_paint(list),
                bounds,
                scene: Some(scene),
                scene_cache_key: Some(scene_cache_key),
                content_key,
                local_dynamic: false,
                composite_dynamic: false,
                opacity: 1.0,
                transform: None,
                transform_clip: true,
                clip: None,
                children: Vec::new(),
                source: None,
            })
        }
        RenderNode::Layer(layer) => {
            let wrapper_only_scroll_plan = !layer.style.transform_clip;
            let mut child_plans = Vec::new();
            let mut local_children = Vec::new();
            for (child_index, child) in layer.children.iter().enumerate() {
                let mut child_path = candidate.path.clone();
                child_path.push(child_index);
                if wrapper_only_scroll_plan {
                    child_plans.extend(build_descending_wrapper_plans(
                        child,
                        &child_path,
                        runtime_dynamic_nodes,
                        runtime_dynamic_subtrees,
                    ));
                } else {
                    if let Some(child_plan) = build_texture_plan_for_node(
                        child,
                        &child_path,
                        false,
                        runtime_dynamic_nodes,
                        runtime_dynamic_subtrees,
                    ) {
                        child_plans.push(child_plan);
                    } else {
                        local_children.push(child.clone());
                    }
                }
            }

            let local_dynamic = local_children
                .iter()
                .any(|child| render_node_or_subtree_is_dynamic(child, runtime_dynamic_subtrees));
            let scene = if local_children.is_empty() {
                None
            } else {
                Some(localized_scene_for_compositor_children(
                    local_children,
                    bounds,
                ))
            };
            let scene_cache_key = if scene.is_none() {
                None
            } else {
                layer
                    .style
                    .content_cache_key
                    .or(layer.style.cache_key)
                    .or_else(|| scene.as_ref().map(scene_cache_key))
            };
            let content_key = plan_content_key(scene_cache_key, &child_plans);
            let composite_dynamic = layer
                .node_id
                .map(|id| runtime_dynamic_nodes.contains(&id))
                .unwrap_or(false);
            Some(CompositorTexturePlan {
                key: texture_plan_key_for_layer(layer),
                bounds,
                scene,
                scene_cache_key,
                content_key,
                local_dynamic,
                composite_dynamic,
                opacity: layer.style.opacity,
                transform: layer.style.transform,
                transform_clip: layer.style.transform_clip,
                clip: layer.style.clip.clone(),
                children: child_plans,
                source: Some(TextureSource::Layer(candidate.path)),
            })
        }
    }
}

fn build_descending_wrapper_plans(
    node: &RenderNode,
    node_path: &[usize],
    runtime_dynamic_nodes: &HashSet<WidgetId>,
    runtime_dynamic_subtrees: &HashMap<WidgetId, bool>,
) -> Vec<CompositorTexturePlan> {
    match node {
        RenderNode::Paint(_) => build_texture_plan_for_node(
            node,
            node_path,
            true,
            runtime_dynamic_nodes,
            runtime_dynamic_subtrees,
        )
        .into_iter()
        .collect(),
        RenderNode::Layer(layer) => {
            let mut children = Vec::new();
            for (child_index, child) in layer.children.iter().enumerate() {
                let mut child_path = node_path.to_vec();
                child_path.push(child_index);
                children.extend(build_descending_wrapper_plans(
                    child,
                    &child_path,
                    runtime_dynamic_nodes,
                    runtime_dynamic_subtrees,
                ));
            }

            if children.is_empty() {
                return build_texture_plan_for_node(
                    node,
                    node_path,
                    true,
                    runtime_dynamic_nodes,
                    runtime_dynamic_subtrees,
                )
                .into_iter()
                .collect();
            }

            let composite_dynamic = layer
                .node_id
                .map(|id| runtime_dynamic_nodes.contains(&id))
                .unwrap_or(false);
            vec![CompositorTexturePlan {
                key: texture_plan_key_for_layer(layer),
                bounds: layer.bounds,
                scene: None,
                scene_cache_key: None,
                content_key: plan_content_key(None, &children),
                local_dynamic: false,
                composite_dynamic,
                opacity: layer.style.opacity,
                transform: layer.style.transform,
                transform_clip: layer.style.transform_clip,
                clip: layer.style.clip.clone(),
                children,
                source: Some(TextureSource::Layer(node_path.to_vec())),
            }]
        }
    }
}

fn find_nested_texture_plan_candidate<'a>(
    node: &'a RenderNode,
    node_path: &[usize],
    force: bool,
    runtime_dynamic_nodes: &HashSet<WidgetId>,
    runtime_dynamic_subtrees: &HashMap<WidgetId, bool>,
) -> Option<TexturePlanCandidate<'a>> {
    match node {
        RenderNode::Paint(_) => force.then_some(TexturePlanCandidate {
            node,
            path: node_path.to_vec(),
        }),
        RenderNode::Layer(layer) => {
            let own_dynamic = layer
                .node_id
                .map(|id| runtime_dynamic_nodes.contains(&id))
                .unwrap_or(false);
            if !force && !own_dynamic {
                if let Some(child) = descend_through_plain_wrapper(layer) {
                    let mut child_path = node_path.to_vec();
                    child_path.push(0);
                    return find_nested_texture_plan_candidate(
                        child,
                        &child_path,
                        false,
                        runtime_dynamic_nodes,
                        runtime_dynamic_subtrees,
                    );
                }
            }

            let subtree_dynamic = render_node_or_subtree_is_dynamic(node, runtime_dynamic_subtrees);
            if force || layer_should_extract_as_plan(layer, subtree_dynamic, own_dynamic) {
                Some(TexturePlanCandidate {
                    node,
                    path: node_path.to_vec(),
                })
            } else {
                for (child_index, child) in layer.children.iter().enumerate() {
                    let mut child_path = node_path.to_vec();
                    child_path.push(child_index);
                    if let Some(candidate) = find_nested_texture_plan_candidate(
                        child,
                        &child_path,
                        false,
                        runtime_dynamic_nodes,
                        runtime_dynamic_subtrees,
                    ) {
                        return Some(candidate);
                    }
                }
                None
            }
        }
    }
}

fn descend_through_plain_wrapper<'a>(layer: &'a RenderLayer) -> Option<&'a RenderNode> {
    let only_child = match layer.children.as_slice() {
        [child] => Some(child),
        _ => None,
    }?;
    if layer.style.clip.is_none()
        && (layer.style.opacity - 1.0).abs() <= 0.001
        && layer.style.transform.is_none()
    {
        match only_child {
            RenderNode::Layer(_) => Some(only_child),
            RenderNode::Paint(_) => None,
        }
    } else {
        None
    }
}

fn layer_should_extract_as_plan(
    layer: &RenderLayer,
    subtree_dynamic: bool,
    own_dynamic: bool,
) -> bool {
    const MIN_PLAN_AREA: f32 = 64.0 * 64.0;
    if layer.children.is_empty() {
        return false;
    }
    if own_dynamic {
        return true;
    }
    if !subtree_dynamic {
        return false;
    }
    let has_style = layer.style.clip.is_some()
        || (layer.style.opacity - 1.0).abs() > 0.001
        || layer.style.transform.is_some();
    let has_local_paint = layer
        .children
        .iter()
        .any(|child| matches!(child, RenderNode::Paint(_)));
    let has_multiple_children = layer.children.len() > 1;
    (has_style || has_local_paint || has_multiple_children)
        && layer.bounds.size.width * layer.bounds.size.height >= MIN_PLAN_AREA
}

fn localized_scene_for_compositor_children(
    children: Vec<RenderNode>,
    bounds: LayoutRect,
) -> RenderScene {
    let local_bounds = LayoutRect::new(0.0, 0.0, bounds.size.width, bounds.size.height);
    let mut root = RenderLayer::new(local_bounds);
    root.style.transform = Some(translation_matrix(-bounds.origin.x, -bounds.origin.y));
    root.children.extend(children);

    let mut scene = RenderScene::new(local_bounds);
    scene.roots.push(RenderNode::Layer(root));
    scene
}

fn render_node_or_subtree_is_dynamic(
    node: &RenderNode,
    runtime_dynamic_subtrees: &HashMap<WidgetId, bool>,
) -> bool {
    match node {
        RenderNode::Paint(_) => false,
        RenderNode::Layer(layer) => {
            layer
                .node_id
                .and_then(|id| runtime_dynamic_subtrees.get(&id).copied())
                .unwrap_or(false)
                || layer
                    .children
                    .iter()
                    .any(|child| render_node_or_subtree_is_dynamic(child, runtime_dynamic_subtrees))
        }
    }
}

fn texture_plan_key_for_layer(layer: &RenderLayer) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    layer.node_id.hash(&mut hasher);
    layer.bounds.size.width.to_bits().hash(&mut hasher);
    layer.bounds.size.height.to_bits().hash(&mut hasher);
    hash_serde_value(&layer.style.clip, &mut hasher);
    hasher.finish()
}

fn texture_plan_key_for_paint(list: &DisplayList) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    list.bounds.size.width.to_bits().hash(&mut hasher);
    list.bounds.size.height.to_bits().hash(&mut hasher);
    hash_serde_value(list, &mut hasher);
    hasher.finish()
}

fn scene_cache_key(scene: &RenderScene) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash_serde_value(scene, &mut hasher);
    hasher.finish()
}

fn plan_content_key(scene_cache_key: Option<u64>, children: &[CompositorTexturePlan]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    scene_cache_key.hash(&mut hasher);
    for child in children {
        child.key.hash(&mut hasher);
        child.content_key.hash(&mut hasher);
        child.bounds.origin.x.to_bits().hash(&mut hasher);
        child.bounds.origin.y.to_bits().hash(&mut hasher);
        child.bounds.size.width.to_bits().hash(&mut hasher);
        child.bounds.size.height.to_bits().hash(&mut hasher);
        child.opacity.to_bits().hash(&mut hasher);
        hash_serde_value(&child.transform, &mut hasher);
        hash_serde_value(&child.clip, &mut hasher);
    }
    hasher.finish()
}

fn patch_texture_compositor_plans(plans: &mut [CompositorTexturePlan], scene: &RenderScene) {
    for plan in plans {
        patch_texture_compositor_plan(plan, scene);
    }
}

fn patch_texture_compositor_plan(plan: &mut CompositorTexturePlan, scene: &RenderScene) {
    for child in &mut plan.children {
        patch_texture_compositor_plan(child, scene);
    }

    let Some(source) = plan.source.as_ref() else {
        return;
    };
    match node_at_path(scene, source.path()) {
        Some(RenderNode::Layer(layer)) => {
            plan.bounds = layer.bounds;
            plan.opacity = layer.style.opacity;
            plan.transform = source.transform(layer);
            plan.transform_clip = layer.style.transform_clip;
            plan.clip = layer.style.clip.clone();
        }
        Some(RenderNode::Paint(bar)) => {
            let key = texture_plan_key_for_paint(bar);
            if plan.scene_cache_key != Some(key) {
                // The rail is fixed for the lifetime of the layout. Keep its
                // pixel-aligned surface when updating the moving thumb.
                plan.scene = Some(localized_scene_for_compositor_children(
                    vec![RenderNode::Paint(bar.clone())],
                    plan.bounds,
                ));
                plan.scene_cache_key = Some(key);
            }
        }
        None => {}
    }

    plan.content_key = plan_content_key(plan.scene_cache_key, &plan.children);
}

fn hash_serde_value<T: Serialize, H: Hasher>(value: &T, hasher: &mut H) {
    if let Ok(bytes) = bincode::serialize(value) {
        bytes.hash(hasher);
    }
}

fn presentation_transform_matrix(
    render_viewport_size: LayoutSize,
    layout_viewport_size: LayoutSize,
    resize_preview: bool,
) -> Option<[f32; 16]> {
    if !resize_preview
        || render_viewport_size.width <= 0.0
        || render_viewport_size.height <= 0.0
        || layout_viewport_size.width <= 0.0
        || layout_viewport_size.height <= 0.0
    {
        return None;
    }

    // Do not non-uniformly scale the retained UI during live resize.
    // Text-heavy surfaces look visibly distorted; we keep the last committed
    // layout anchored in place and rely on throttled relayouts instead.
    None
}

fn compose_dynamic_layer_transform(
    binding: &TransformBinding,
    scroll_map: &ScrollStateMap,
    viewport_map: &ViewportStateMap,
    animation_map: &MotionStateMap,
) -> Option<[f32; 16]> {
    let mut matrix: Option<[f32; 16]> = None;

    if let Some(scroll) = &binding.scroll {
        let offset = scroll_map.get_offset(scroll.node_id);
        let scroll_matrix = match scroll.direction {
            FlexDirection::Row => translation_matrix(-offset, 0.0),
            FlexDirection::Column => translation_matrix(0.0, -offset),
        };
        matrix = append_transform(matrix, scroll_matrix);
    }

    if let Some(viewport) = binding.viewport {
        if let Some(transform) = viewport_map.transform(viewport) {
            matrix = append_transform(
                matrix,
                viewport_transform_matrix(transform, binding.rect.origin),
            );
        }
    }

    if let Some(layout_transform) = binding.layout_transform {
        matrix = append_transform(matrix, layout_transform);
    }

    let translate_x = binding
        .translate_x
        .as_ref()
        .map(|scalar| resolve_scalar_value(scalar, animation_map, MotionPropertyId::TranslateX))
        .unwrap_or(0.0);
    let translate_y = binding
        .translate_y
        .as_ref()
        .map(|scalar| resolve_scalar_value(scalar, animation_map, MotionPropertyId::TranslateY))
        .unwrap_or(0.0);
    let scale = binding
        .scale
        .as_ref()
        .map(|scalar| resolve_scalar_value(scalar, animation_map, MotionPropertyId::Scale))
        .unwrap_or(1.0);
    let rotation = binding
        .rotation
        .as_ref()
        .map(|scalar| resolve_scalar_value(scalar, animation_map, MotionPropertyId::Rotation))
        .unwrap_or(0.0);
    let (path_dx, path_dy, path_rotation) =
        path_offset_delta(binding.path_offset.as_ref(), binding.rect, animation_map);
    let (translate_x, translate_y, rotation) = (
        translate_x + path_dx,
        translate_y + path_dy,
        rotation + path_rotation,
    );

    let has_composite_transform = translate_x.abs() > 0.001
        || translate_y.abs() > 0.001
        || (scale - 1.0).abs() > 0.001
        || rotation.abs() > 0.001;
    if has_composite_transform {
        matrix = append_transform(
            matrix,
            composite_transform_matrix(binding.rect, translate_x, translate_y, scale, rotation),
        );
    }

    matrix.filter(|value| !is_identity_matrix(value))
}

fn viewport_transform_matrix(
    transform: fission_ir::ViewportTransform,
    origin: LayoutPoint,
) -> [f32; 16] {
    [
        transform.scale,
        0.0,
        0.0,
        0.0,
        0.0,
        transform.scale,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        origin.x - origin.x * transform.scale + transform.translation[0],
        origin.y - origin.y * transform.scale + transform.translation[1],
        0.0,
        1.0,
    ]
}

fn append_transform(current: Option<[f32; 16]>, next: [f32; 16]) -> Option<[f32; 16]> {
    Some(match current {
        Some(existing) => multiply_matrix(existing, next),
        None => next,
    })
}

fn generate_render_layer_recursive(
    node_id: WidgetId,
    ir: &CoreIR,
    snapshot: &LayoutSnapshot,
    scroll_map: &ScrollStateMap,
    viewport_map: &ViewportStateMap,
    animation_map: &MotionStateMap,
    paint_cache: &mut HashMap<WidgetId, (u64, DisplayList)>,
    boundary_cache: &mut HashMap<WidgetId, BoundaryCacheEntry>,
    caret_hashes: &HashMap<WidgetId, u64>,
    runtime_dynamic_subtrees: &HashMap<WidgetId, bool>,
    scrollbar_paint: &ScrollbarPalette,
    miss_count: &mut usize,
    hit_count: &mut usize,
    scene_cache_allowed: bool,
    visited: &mut HashSet<WidgetId>,
    bindings: &mut RetainedDynamicOps,
    layer_path: Vec<usize>,
) -> Option<RenderLayer> {
    if !visited.insert(node_id) {
        return None;
    }

    let (Some(node), Some(geom)) = (ir.nodes.get(&node_id), snapshot.nodes.get(&node_id)) else {
        return None;
    };

    let rect = geom.rect;
    let can_use_boundary_cache = !runtime_dynamic_subtrees
        .get(&node_id)
        .copied()
        .unwrap_or(false);

    let scene_cache_key = boundary_hash(caret_hashes, node, rect);
    let can_cache_scene = scene_cache_allowed && can_use_boundary_cache && node.parent.is_some();
    if can_cache_scene {
        if let Some(entry) = boundary_cache.get(&node_id) {
            if entry.hash == scene_cache_key {
                *hit_count += 1;
                return Some(entry.layer.clone());
            }
        }
    } else if can_use_boundary_cache {
        if let Some(entry) = boundary_cache.get(&node_id) {
            if entry.hash == scene_cache_key {
                *hit_count += 1;
                return Some(entry.layer.clone());
            }
        }
    }

    let composite_opacity = resolve_composite_scalar(
        node.composite.opacity.as_ref(),
        animation_map,
        MotionPropertyId::Opacity,
    );
    let composite_tx = resolve_composite_scalar(
        node.composite.translate_x.as_ref(),
        animation_map,
        MotionPropertyId::TranslateX,
    );
    let composite_ty = resolve_composite_scalar(
        node.composite.translate_y.as_ref(),
        animation_map,
        MotionPropertyId::TranslateY,
    );
    let composite_scale = resolve_composite_scalar(
        node.composite.scale.as_ref(),
        animation_map,
        MotionPropertyId::Scale,
    )
    .unwrap_or(1.0);
    let composite_rotation = resolve_composite_scalar(
        node.composite.rotation.as_ref(),
        animation_map,
        MotionPropertyId::Rotation,
    )
    .unwrap_or(0.0);

    let _has_composite_transform = composite_tx.unwrap_or(0.0).abs() > 0.001
        || composite_ty.unwrap_or(0.0).abs() > 0.001
        || (composite_scale - 1.0).abs() > 0.001
        || composite_rotation.abs() > 0.001;
    let has_opacity_layer = composite_opacity
        .map(|value| (value - 1.0).abs() > 0.001)
        .unwrap_or(false);
    let needs_dynamic_opacity = node
        .composite
        .opacity
        .as_ref()
        .and_then(|value| value.motion_target)
        .is_some();
    let needs_dynamic_transform = node
        .composite
        .translate_x
        .as_ref()
        .and_then(|value| value.motion_target)
        .is_some()
        || node
            .composite
            .translate_y
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some()
        || node
            .composite
            .scale
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some()
        || node
            .composite
            .rotation
            .as_ref()
            .and_then(|value| value.motion_target)
            .is_some()
        || node.composite.path_offset.is_some();
    let emit_opacity_layer = has_opacity_layer || needs_dynamic_opacity;
    let has_runtime_clip = node.composite.clip_to_bounds;
    let scroll = match &node.op {
        Op::Layout(LayoutOp::Scroll { direction, .. }) => Some(ScrollTransform {
            node_id,
            direction: *direction,
        }),
        _ => None,
    };
    let viewport =
        matches!(node.op, Op::Layout(LayoutOp::InteractiveViewport { .. })).then_some(node_id);
    let layout_transform = match &node.op {
        Op::Layout(LayoutOp::Transform { transform }) => Some(*transform),
        _ => None,
    };
    let has_own_transform = needs_dynamic_transform || layout_transform.is_some();
    let has_dynamic_transform = has_own_transform || scroll.is_some() || viewport.is_some();
    let has_dynamic_style = emit_opacity_layer || has_dynamic_transform || has_runtime_clip;
    let has_dynamic_children = node.children.iter().any(|child| {
        runtime_dynamic_subtrees
            .get(child)
            .copied()
            .unwrap_or(false)
    });
    let mut layer = RenderLayer::new(rect);
    layer.node_id = Some(node_id);
    if can_cache_scene {
        layer.style.cache_key = Some(scene_cache_key);
    } else if has_dynamic_style && !has_dynamic_children {
        layer.style.content_cache_key = Some(scene_cache_key ^ 0x9E37_79B9_7F4A_7C15);
    }

    layer.style.clip = match &node.op {
        Op::Layout(LayoutOp::Scroll { .. }) | Op::Layout(LayoutOp::Clip { .. }) => {
            Some(LayerClip::Rect(rect))
        }
        Op::Layout(LayoutOp::InteractiveViewport { clip, .. })
            if !matches!(clip, fission_ir::ViewportClip::None) =>
        {
            Some(LayerClip::Rect(rect))
        }
        _ if has_runtime_clip => Some(LayerClip::Rect(rect)),
        _ => None,
    };
    if emit_opacity_layer {
        layer.style.opacity = composite_opacity.unwrap_or(1.0);
    }
    // Carried down unconditionally. A blend mode is meaningful even on a layer
    // that is fully opaque and unclipped, which is exactly the case the opacity
    // and clip checks above skip.
    layer.style.blend_mode = node.composite.blend_mode;

    if let Some(transform) = compose_dynamic_layer_transform(
        &TransformBinding {
            layer_path: layer_path.clone(),
            rect,
            layout_transform,
            scroll: None,
            viewport: None,
            translate_x: node.composite.translate_x.clone(),
            translate_y: node.composite.translate_y.clone(),
            scale: node.composite.scale.clone(),
            rotation: node.composite.rotation.clone(),
            path_offset: node.composite.path_offset.clone(),
        },
        scroll_map,
        viewport_map,
        animation_map,
    ) {
        layer.style.transform = Some(transform);
    }

    let local_hash = local_paint_hash(ir, node, rect);
    let local_paint = if let Some((cached_hash, cached_ops)) = paint_cache.get(&node_id) {
        if *cached_hash == local_hash {
            *hit_count += 1;
            Some(cached_ops.clone())
        } else {
            *miss_count += 1;
            let ops = build_local_paint_list(
                ir,
                node_id,
                node,
                rect,
                snapshot.get_resolved_paragraph(node_id),
            );
            if let Some(ops) = ops.clone() {
                paint_cache.insert(node_id, (local_hash, ops));
            } else {
                paint_cache.remove(&node_id);
            }
            ops
        }
    } else {
        *miss_count += 1;
        let ops = build_local_paint_list(
            ir,
            node_id,
            node,
            rect,
            snapshot.get_resolved_paragraph(node_id),
        );
        if let Some(ops) = ops.clone() {
            paint_cache.insert(node_id, (local_hash, ops));
        }
        ops
    };

    if let Some(local_paint) = local_paint {
        layer.children.push(RenderNode::Paint(local_paint));
    }

    if needs_dynamic_opacity {
        if let Some(scalar) = node.composite.opacity.as_ref() {
            bindings.opacity.push(OpacityBinding {
                layer_path: layer_path.clone(),
                scalar: scalar.clone(),
            });
        }
    }
    if has_own_transform {
        bindings.transform.push(TransformBinding {
            layer_path: layer_path.clone(),
            rect,
            layout_transform,
            scroll: None,
            viewport: None,
            translate_x: node.composite.translate_x.clone(),
            translate_y: node.composite.translate_y.clone(),
            scale: node.composite.scale.clone(),
            rotation: node.composite.rotation.clone(),
            path_offset: node.composite.path_offset.clone(),
        });
    }

    if let Some(scroll) = scroll {
        let content_index = layer.children.len();
        let mut content_path = layer_path.clone();
        content_path.push(content_index);
        let mut content_layer = RenderLayer::new(rect);
        content_layer.style.transform = compose_dynamic_layer_transform(
            &TransformBinding {
                layer_path: content_path.clone(),
                rect,
                layout_transform: None,
                scroll: Some(scroll.clone()),
                viewport: None,
                translate_x: None,
                translate_y: None,
                scale: None,
                rotation: None,
                path_offset: None,
            },
            scroll_map,
            viewport_map,
            animation_map,
        );
        content_layer.style.transform_clip = false;
        bindings.transform.push(TransformBinding {
            layer_path: content_path.clone(),
            rect,
            layout_transform: None,
            scroll: Some(scroll),
            viewport: None,
            translate_x: None,
            translate_y: None,
            scale: None,
            rotation: None,
            path_offset: None,
        });

        for child in &node.children {
            let child_index = content_layer.children.len();
            let mut child_path = content_path.clone();
            child_path.push(child_index);
            if let Some(child_layer) = generate_render_layer_recursive(
                *child,
                ir,
                snapshot,
                scroll_map,
                viewport_map,
                animation_map,
                paint_cache,
                boundary_cache,
                caret_hashes,
                runtime_dynamic_subtrees,
                scrollbar_paint,
                miss_count,
                hit_count,
                scene_cache_allowed,
                visited,
                bindings,
                child_path,
            ) {
                content_layer.children.push(RenderNode::Layer(child_layer));
            }
        }

        if !content_layer.children.is_empty() {
            layer.children.push(RenderNode::Layer(content_layer));
        }
    } else if let Some(viewport) = viewport {
        let content_index = layer.children.len();
        let mut content_path = layer_path.clone();
        content_path.push(content_index);
        let mut content_layer = RenderLayer::new(rect);
        let binding = TransformBinding {
            layer_path: content_path.clone(),
            rect,
            layout_transform: None,
            scroll: None,
            viewport: Some(viewport),
            translate_x: None,
            translate_y: None,
            scale: None,
            rotation: None,
            path_offset: None,
        };
        content_layer.style.transform =
            compose_dynamic_layer_transform(&binding, scroll_map, viewport_map, animation_map);
        content_layer.style.transform_clip = false;
        bindings.transform.push(binding);

        for child in &node.children {
            let child_index = content_layer.children.len();
            let mut child_path = content_path.clone();
            child_path.push(child_index);
            if let Some(child_layer) = generate_render_layer_recursive(
                *child,
                ir,
                snapshot,
                scroll_map,
                viewport_map,
                animation_map,
                paint_cache,
                boundary_cache,
                caret_hashes,
                runtime_dynamic_subtrees,
                scrollbar_paint,
                miss_count,
                hit_count,
                scene_cache_allowed,
                visited,
                bindings,
                child_path,
            ) {
                content_layer.children.push(RenderNode::Layer(child_layer));
            }
        }
        if !content_layer.children.is_empty() {
            layer.children.push(RenderNode::Layer(content_layer));
        }
    } else {
        for child in &node.children {
            let child_index = layer.children.len();
            let mut child_path = layer_path.clone();
            child_path.push(child_index);
            if let Some(child_layer) = generate_render_layer_recursive(
                *child,
                ir,
                snapshot,
                scroll_map,
                viewport_map,
                animation_map,
                paint_cache,
                boundary_cache,
                caret_hashes,
                runtime_dynamic_subtrees,
                scrollbar_paint,
                miss_count,
                hit_count,
                scene_cache_allowed,
                visited,
                bindings,
                child_path,
            ) {
                layer.children.push(RenderNode::Layer(child_layer));
            }
        }
    }

    if let Some(scrollbar) = build_scrollbar_paint(
        ir,
        node_id,
        snapshot,
        scroll_map,
        scrollbar_paint.style_for(node_id),
    ) {
        let mut scrollbar_path = layer_path.clone();
        scrollbar_path.push(layer.children.len());
        layer.children.push(RenderNode::Paint(scrollbar));
        bindings.scrollbar.push(ScrollbarBinding {
            node_path: scrollbar_path,
            node_id,
        });
    }

    if can_use_boundary_cache {
        boundary_cache.insert(
            node_id,
            BoundaryCacheEntry {
                hash: scene_cache_key,
                layer: layer.clone(),
            },
        );
    }

    Some(layer)
}

fn patch_render_scene_paints(
    scene: &mut RenderScene,
    paint_updates: &mut HashMap<WidgetId, Option<DisplayList>>,
) -> bool {
    fn patch_nodes(
        nodes: &mut [RenderNode],
        paint_updates: &mut HashMap<WidgetId, Option<DisplayList>>,
    ) -> std::result::Result<bool, ()> {
        let mut subtree_changed = false;
        for node in nodes {
            let RenderNode::Layer(layer) = node else {
                continue;
            };

            let mut layer_changed = false;
            if let Some(node_id) = layer.node_id {
                if let Some(paint) = paint_updates.remove(&node_id) {
                    let paint_index = layer
                        .children
                        .iter()
                        .position(|child| matches!(child, RenderNode::Paint(_)));
                    match (paint_index, paint) {
                        (Some(index), Some(paint)) => {
                            layer.children[index] = RenderNode::Paint(paint);
                            layer_changed = true;
                        }
                        (None, None) => {}
                        // Dynamic layer and scrollbar bindings refer to child
                        // paths; insertion/removal requires re-recording them.
                        _ => return Err(()),
                    }
                }
            }

            if !paint_updates.is_empty() {
                layer_changed |= patch_nodes(&mut layer.children, paint_updates)?;
            }
            if layer_changed {
                // Both the scene renderer and compositor may have cached
                // this layer's old pixels. Unchanged siblings keep their keys;
                // the affected textures are keyed by the new plan contents.
                layer.style.cache_key = None;
                layer.style.content_cache_key = None;
                subtree_changed = true;
            }
            if paint_updates.is_empty() {
                break;
            }
        }
        Ok(subtree_changed)
    }

    patch_nodes(&mut scene.roots, paint_updates).is_ok() && paint_updates.is_empty()
}

fn push_video_surface(
    video_surfaces: &mut Vec<VideoSurfaceFrame>,
    widget_id: WidgetId,
    rect: LayoutRect,
    visible_rect: LayoutRect,
    transform: Option<[f32; 16]>,
    opacity: f32,
    paint_order: u32,
    video_map: &VideoStateMap,
) {
    if let Some(state) = video_map.states.get(&widget_id) {
        let surface_id = state.surface_id.unwrap_or(0);
        video_surfaces.push(VideoSurfaceFrame {
            widget_id,
            surface_id,
            rect,
            visible_rect,
            transform,
            opacity,
            paint_order,
        });
    }
}

fn push_web_surface(
    web_surfaces: &mut Vec<WebSurfaceFrame>,
    widget_id: WidgetId,
    rect: LayoutRect,
    visible_rect: LayoutRect,
    transform: Option<[f32; 16]>,
    opacity: f32,
    paint_order: u32,
    web_map: &WebStateMap,
) {
    if let Some(state) = web_map.states.get(&widget_id) {
        if !state.url.trim().is_empty() {
            web_surfaces.push(WebSurfaceFrame {
                widget_id,
                url: state.url.clone(),
                user_agent: state.user_agent.clone(),
                rect,
                visible_rect,
                transform,
                opacity,
                paint_order,
            });
        }
    }
}

/// Computes the intersection of two rectangles, returning `None` when they do
/// not overlap at all.
fn intersect_rects(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let x = a.x().max(b.x());
    let y = a.y().max(b.y());
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    if right > x && bottom > y {
        Some(LayoutRect::new(x, y, right - x, bottom - y))
    } else {
        None
    }
}

fn transform_rect_bounds(rect: LayoutRect, transform: Option<[f32; 16]>) -> LayoutRect {
    let Some(matrix) = transform else {
        return rect;
    };
    let points = [
        (rect.x(), rect.y()),
        (rect.right(), rect.y()),
        (rect.right(), rect.bottom()),
        (rect.x(), rect.bottom()),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in points {
        let transformed_x = matrix[0] * x + matrix[4] * y + matrix[12];
        let transformed_y = matrix[1] * x + matrix[5] * y + matrix[13];
        min_x = min_x.min(transformed_x);
        min_y = min_y.min(transformed_y);
        max_x = max_x.max(transformed_x);
        max_y = max_y.max(transformed_y);
    }
    LayoutRect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn collect_video_surfaces(
    node_id: WidgetId,
    ir: &CoreIR,
    snapshot: &LayoutSnapshot,
    video_map: &VideoStateMap,
    web_map: &WebStateMap,
    scroll_map: &ScrollStateMap,
    viewport_map: &ViewportStateMap,
    animation_map: &MotionStateMap,
    accumulated_offset: LayoutPoint,
    accumulated_clip: LayoutRect,
    accumulated_transform: Option<[f32; 16]>,
    accumulated_opacity: f32,
    paint_order: &mut u32,
    video_surfaces: &mut Vec<VideoSurfaceFrame>,
    web_surfaces: &mut Vec<WebSurfaceFrame>,
    native_surfaces: &mut Vec<NativeSurfaceFrame>,
) {
    let mut visited = HashSet::new();
    collect_video_surfaces_with_visited(
        node_id,
        ir,
        snapshot,
        video_map,
        web_map,
        scroll_map,
        viewport_map,
        animation_map,
        accumulated_offset,
        accumulated_clip,
        accumulated_transform,
        accumulated_opacity,
        paint_order,
        video_surfaces,
        web_surfaces,
        native_surfaces,
        &mut visited,
    );
}

fn collect_video_surfaces_with_visited(
    node_id: WidgetId,
    ir: &CoreIR,
    snapshot: &LayoutSnapshot,
    video_map: &VideoStateMap,
    web_map: &WebStateMap,
    scroll_map: &ScrollStateMap,
    viewport_map: &ViewportStateMap,
    animation_map: &MotionStateMap,
    accumulated_offset: LayoutPoint,
    accumulated_clip: LayoutRect,
    accumulated_transform: Option<[f32; 16]>,
    accumulated_opacity: f32,
    paint_order: &mut u32,
    video_surfaces: &mut Vec<VideoSurfaceFrame>,
    web_surfaces: &mut Vec<WebSurfaceFrame>,
    native_surfaces: &mut Vec<NativeSurfaceFrame>,
    visited: &mut HashSet<WidgetId>,
) {
    if !visited.insert(node_id) {
        return;
    }
    if let (Some(node), Some(geom)) = (ir.nodes.get(&node_id), snapshot.nodes.get(&node_id)) {
        let mut child_offset = accumulated_offset;
        let mut child_clip = accumulated_clip;
        let translated_node_rect = translate_rect(geom.rect, accumulated_offset);
        let node_transform = compose_dynamic_layer_transform(
            &TransformBinding {
                layer_path: Vec::new(),
                rect: translated_node_rect,
                layout_transform: match &node.op {
                    Op::Layout(LayoutOp::Transform { transform }) => Some(*transform),
                    _ => None,
                },
                scroll: None,
                viewport: matches!(node.op, Op::Layout(LayoutOp::InteractiveViewport { .. }))
                    .then_some(node_id),
                translate_x: node.composite.translate_x.clone(),
                translate_y: node.composite.translate_y.clone(),
                scale: node.composite.scale.clone(),
                rotation: node.composite.rotation.clone(),
                path_offset: node.composite.path_offset.clone(),
            },
            scroll_map,
            viewport_map,
            animation_map,
        );
        let effective_transform = match node_transform {
            Some(transform) => append_transform(accumulated_transform, transform),
            None => accumulated_transform,
        };
        let node_opacity = node
            .composite
            .opacity
            .as_ref()
            .map(|opacity| resolve_scalar_value(opacity, animation_map, MotionPropertyId::Opacity))
            .unwrap_or(1.0);
        let effective_opacity = (accumulated_opacity * node_opacity).clamp(0.0, 1.0);

        // Scroll nodes shift children and clip to the scroll viewport.
        if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &node.op {
            let offset = scroll_map.get_offset(node_id);
            child_offset = match direction {
                fission_ir::FlexDirection::Row => {
                    LayoutPoint::new(accumulated_offset.x - offset, accumulated_offset.y)
                }
                fission_ir::FlexDirection::Column => {
                    LayoutPoint::new(accumulated_offset.x, accumulated_offset.y - offset)
                }
            };
            let viewport_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            child_clip = intersect_rects(child_clip, viewport_rect).unwrap_or(LayoutRect::new(
                viewport_rect.x(),
                viewport_rect.y(),
                0.0,
                0.0,
            ));
        }

        // Clip nodes restrict children to their bounds.
        if matches!(&node.op, Op::Layout(LayoutOp::Clip { .. })) {
            let clip_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            child_clip = intersect_rects(child_clip, clip_rect).unwrap_or(LayoutRect::new(
                clip_rect.x(),
                clip_rect.y(),
                0.0,
                0.0,
            ));
        }

        if matches!(
            &node.op,
            Op::Layout(LayoutOp::InteractiveViewport { clip, .. })
                if !matches!(clip, fission_ir::ViewportClip::None)
        ) {
            let clip_rect = transform_rect_bounds(translated_node_rect, accumulated_transform);
            child_clip = intersect_rects(child_clip, clip_rect).unwrap_or(LayoutRect::new(
                clip_rect.x(),
                clip_rect.y(),
                0.0,
                0.0,
            ));
        }

        // clip_to_bounds restricts children to this node's bounds.
        if node.composite.clip_to_bounds {
            let bounds_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            child_clip = intersect_rects(child_clip, bounds_rect).unwrap_or(LayoutRect::new(
                bounds_rect.x(),
                bounds_rect.y(),
                0.0,
                0.0,
            ));
        }

        if let Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Video,
            widget_id,
            ..
        }) = &node.op
        {
            let translated_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            if effective_opacity > 0.0 {
                if let Some(visible_rect) = intersect_rects(translated_rect, accumulated_clip) {
                    let order = *paint_order;
                    *paint_order += 1;
                    push_video_surface(
                        video_surfaces,
                        *widget_id,
                        translated_rect,
                        visible_rect,
                        effective_transform,
                        effective_opacity,
                        order,
                        video_map,
                    );
                }
            }
        } else if let Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Web,
            widget_id,
            ..
        }) = &node.op
        {
            let translated_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            if effective_opacity > 0.0 {
                if let Some(visible_rect) = intersect_rects(translated_rect, accumulated_clip) {
                    let order = *paint_order;
                    *paint_order += 1;
                    push_web_surface(
                        web_surfaces,
                        *widget_id,
                        translated_rect,
                        visible_rect,
                        effective_transform,
                        effective_opacity,
                        order,
                        web_map,
                    );
                }
            }
        } else if let Op::Layout(LayoutOp::Embed {
            kind: EmbedKind::Custom(payload),
            widget_id,
            ..
        }) = &node.op
        {
            let translated_rect = transform_rect_bounds(translated_node_rect, effective_transform);
            if effective_opacity > 0.0 {
                if let Some(visible) = intersect_rects(translated_rect, accumulated_clip) {
                    let order = *paint_order;
                    *paint_order += 1;
                    native_surfaces.push(NativeSurfaceFrame {
                        widget_id: *widget_id,
                        rect: translated_rect,
                        payload: payload.clone(),
                        visible_rect: visible,
                        transform: effective_transform,
                        opacity: effective_opacity,
                        paint_order: order,
                    });
                }
            }
            // Fully clipped — omit entirely. The handler will receive an
            // empty slice via `present_surfaces`, which already means "hide."
        }

        for child in &node.children {
            collect_video_surfaces_with_visited(
                *child,
                ir,
                snapshot,
                video_map,
                web_map,
                scroll_map,
                viewport_map,
                animation_map,
                child_offset,
                child_clip,
                effective_transform,
                effective_opacity,
                paint_order,
                video_surfaces,
                web_surfaces,
                native_surfaces,
                visited,
            );
        }
    }
}

fn local_paint_hash(ir: &CoreIR, node: &fission_ir::CoreNode, rect: LayoutRect) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    node.op.hash(&mut hasher);
    if let Some(carets) = ir.rich_text_caret_sets.get(&node.id) {
        carets.hash(&mut hasher);
    }
    rect.origin.x.to_bits().hash(&mut hasher);
    rect.origin.y.to_bits().hash(&mut hasher);
    rect.size.width.to_bits().hash(&mut hasher);
    rect.size.height.to_bits().hash(&mut hasher);
    hasher.finish()
}

// A cached layer can own a descendant's caret pixels. Keep these keys
// renderer-local: the sidecar is deliberately absent from serialized IR.
fn caret_subtree_hashes(ir: &CoreIR) -> HashMap<WidgetId, u64> {
    let mut hashes = HashMap::new();
    for (&id, carets) in &ir.rich_text_caret_sets {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut hasher);
        carets.hash(&mut hasher);
        let hash = hasher.finish();
        // Include each node identity before combining, so identical carets in
        // different editors stay distinct regardless of map iteration order.
        let path = std::iter::successors(Some(id), |id| ir.nodes.get(id)?.parent);
        for ancestor in path.take(ir.nodes.len()) {
            *hashes.entry(ancestor).or_insert(0) ^= hash;
        }
    }
    hashes
}

fn boundary_hash(
    caret_hashes: &HashMap<WidgetId, u64>,
    node: &fission_ir::CoreNode,
    rect: LayoutRect,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    node.hash.hash(&mut hasher);
    if let Some(hash) = caret_hashes.get(&node.id) {
        hash.hash(&mut hasher);
    }
    rect.origin.x.to_bits().hash(&mut hasher);
    rect.origin.y.to_bits().hash(&mut hasher);
    rect.size.width.to_bits().hash(&mut hasher);
    rect.size.height.to_bits().hash(&mut hasher);
    hasher.finish()
}

fn build_local_paint_list(
    ir: &CoreIR,
    node_id: WidgetId,
    node: &fission_ir::CoreNode,
    rect: LayoutRect,
    resolved_paragraph: Option<&fission_layout::ResolvedParagraphLayout>,
) -> Option<DisplayList> {
    let mut list = DisplayList::new(rect);
    match &node.op {
        Op::Paint(fission_ir::PaintOp::BackdropFilter {
            filter,
            corner_radius,
            corner_radii,
        }) => {
            list.push(DisplayOp::BackdropFilter {
                rect,
                filter: filter.clone(),
                corner_radius: *corner_radius,
                corner_radii: *corner_radii,
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawRect {
            fill,
            stroke,
            corner_radius,
            shadow,
            corner_radii,
            border_sides,
        }) => {
            let bounds = shadow
                .as_ref()
                .filter(|shadow| !shadow.inset)
                .map(|shadow| box_shadow_bounds(rect, shadow))
                .unwrap_or(rect);
            list.bounds = bounds;
            list.push(DisplayOp::DrawRect {
                rect,
                fill: fill.as_ref().map(map_fill),
                stroke: stroke.as_ref().map(map_stroke),
                corner_radius: *corner_radius,
                shadow: shadow.as_ref().map(|s| BoxShadow {
                    color: RenderColor {
                        r: s.color.r,
                        g: s.color.g,
                        b: s.color.b,
                        a: s.color.a,
                    },
                    blur_radius: s.blur_radius,
                    spread_radius: s.spread_radius,
                    offset: s.offset,
                    inset: s.inset,
                }),
                bounds,
                node_id: Some(node_id),
                corner_radii: *corner_radii,
                border_sides: border_sides.as_ref().map(map_border_sides),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawText {
            text,
            size,
            color,
            underline,
            wrap,
            caret_index,
            caret_color,
            caret_width,
            caret_height,
            caret_radius,
            paragraph_style,
            ..
        }) => {
            list.push(DisplayOp::DrawText {
                text: text.clone(),
                position: rect.origin,
                size: *size,
                color: RenderColor {
                    r: color.r,
                    g: color.g,
                    b: color.b,
                    a: color.a,
                },
                bounds: rect,
                node_id: Some(node_id),
                underline: *underline,
                wrap: *wrap,
                caret_index: *caret_index,
                caret_color: caret_color.map(|color| RenderColor {
                    r: color.r,
                    g: color.g,
                    b: color.b,
                    a: color.a,
                }),
                caret_width: *caret_width,
                caret_height: *caret_height,
                caret_radius: *caret_radius,
                paragraph_style: *paragraph_style,
                resolved_layout: resolved_paragraph.cloned(),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawRichText {
            runs,
            display_breaks,
            paragraph_styles,
            wrap,
            caret_index,
            caret_color,
            caret_width,
            caret_height,
            caret_radius,
            paragraph_style,
        }) => {
            let annotations = ir
                .custom_render_objects
                .get(&node_id)
                .and_then(|sidecar| {
                    sidecar.downcast_ref::<Vec<fission_ir::op::RichTextAnnotation>>()
                })
                .cloned()
                .unwrap_or_default();
            let render_runs = runs
                .iter()
                .map(|r| fission_render::TextRun {
                    text: r.text.clone(),
                    style: fission_render::TextStyle {
                        font_size: r.style.font_size,
                        color: RenderColor {
                            r: r.style.color.r,
                            g: r.style.color.g,
                            b: r.style.color.b,
                            a: r.style.color.a,
                        },
                        underline: r.style.underline,
                        font_family: r.style.font_family.clone(),
                        locale: r.style.locale.clone(),
                        font_weight: r.style.font_weight,
                        font_style: r.style.font_style,
                        line_height: r.style.line_height,
                        letter_spacing: r.style.letter_spacing,
                        background_color: r.style.background_color.map(|c| RenderColor {
                            r: c.r,
                            g: c.g,
                            b: c.b,
                            a: c.a,
                        }),
                        typography: r.style.typography.clone(),
                    },
                })
                .collect();

            list.push(DisplayOp::DrawRichText {
                runs: render_runs,
                display_breaks: display_breaks.clone(),
                paragraph_styles: paragraph_styles.clone(),
                position: rect.origin,
                bounds: rect,
                node_id: Some(node_id),
                wrap: *wrap,
                caret_index: *caret_index,
                caret_color: caret_color.map(|color| RenderColor {
                    r: color.r,
                    g: color.g,
                    b: color.b,
                    a: color.a,
                }),
                caret_width: *caret_width,
                caret_height: *caret_height,
                caret_radius: *caret_radius,
                paragraph_style: *paragraph_style,
                annotations,
                resolved_layout: resolved_paragraph.cloned(),
            });
            if let Some(carets) = ir
                .rich_text_caret_sets
                .get(&node_id)
                .filter(|carets| !carets.indices.is_empty())
            {
                list.push(DisplayOp::DrawCaretSet {
                    carets: carets.clone(),
                    position: rect.origin,
                    bounds: rect,
                    node_id: Some(node_id),
                    resolved_layout: resolved_paragraph.cloned(),
                });
            }
        }
        Op::Paint(fission_ir::PaintOp::DrawImage {
            request,
            fit,
            alignment,
        }) => {
            list.push(DisplayOp::DrawImage {
                rect,
                request: request.clone(),
                fit: match fit {
                    fission_ir::op::ImageFit::Contain => fission_render::ImageFit::Contain,
                    fission_ir::op::ImageFit::Cover => fission_render::ImageFit::Cover,
                    fission_ir::op::ImageFit::Fill => fission_render::ImageFit::Fill,
                    fission_ir::op::ImageFit::None => fission_render::ImageFit::None,
                },
                alignment: *alignment,
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawImageBatch {
            request,
            sampling,
            instances,
        }) => {
            list.push(DisplayOp::DrawImageBatch {
                rect,
                request: request.clone(),
                sampling: *sampling,
                instances: instances.clone(),
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawPath {
            path,
            fill,
            stroke,
            view_box,
        }) => {
            list.push(DisplayOp::DrawPath {
                path: path.clone(),
                view_box: *view_box,
                fill: fill.as_ref().map(map_fill),
                stroke: stroke.as_ref().map(map_stroke),
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        Op::Paint(fission_ir::PaintOp::DrawSvg {
            content,
            fill,
            stroke,
        }) => {
            list.push(DisplayOp::DrawSvg {
                content: content.clone(),
                fill: fill.as_ref().map(map_fill),
                stroke: stroke.as_ref().map(map_stroke),
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        Op::Layout(LayoutOp::Embed {
            kind, widget_id, ..
        }) => {
            list.push(DisplayOp::DrawSurface {
                rect,
                surface_id: embed_surface_id(kind, *widget_id),
                position: 0,
                bounds: rect,
                node_id: Some(node_id),
            });
        }
        _ => {}
    }
    if list.ops.is_empty() {
        None
    } else {
        Some(list)
    }
}

fn box_shadow_bounds(rect: LayoutRect, shadow: &fission_ir::op::BoxShadow) -> LayoutRect {
    let extent = (shadow.blur_radius.max(0.0) + shadow.spread_radius).max(0.0);
    let shadow_left = rect.x() + shadow.offset.0 - extent;
    let shadow_top = rect.y() + shadow.offset.1 - extent;
    let shadow_right = rect.right() + shadow.offset.0 + extent;
    let shadow_bottom = rect.bottom() + shadow.offset.1 + extent;
    let left = rect.x().min(shadow_left);
    let top = rect.y().min(shadow_top);
    let right = rect.right().max(shadow_right);
    let bottom = rect.bottom().max(shadow_bottom);
    LayoutRect::new(left, top, right - left, bottom - top)
}

fn build_scrollbar_paint(
    ir: &CoreIR,
    node_id: WidgetId,
    snapshot: &LayoutSnapshot,
    scroll_map: &ScrollStateMap,
    style: ScrollbarStyle,
) -> Option<DisplayList> {
    let geometry = scrollbar_geometry_for_node(ir, snapshot, scroll_map, node_id)?;
    let mut list = DisplayList::new(geometry.rail_rect);
    let corner_radius = fission_core::scrollbar::SCROLLBAR_THICKNESS / 2.0;

    // The rail is what made a resting scrollbar read as a rule between two
    // panes, so it only appears once the bar is active; at rest the thumb
    // floats alone over the content.
    if style.rail.a > 0 {
        list.push(DisplayOp::DrawRect {
            rect: geometry.rail_rect,
            fill: Some(Fill::Solid(render_color(style.rail))),
            stroke: None,
            corner_radius,
            shadow: None,
            bounds: geometry.rail_rect,
            node_id: Some(node_id),
            corner_radii: None,
            border_sides: None,
        });
    }
    list.push(DisplayOp::DrawRect {
        rect: geometry.thumb_rect,
        fill: Some(Fill::Solid(render_color(style.thumb))),
        stroke: None,
        corner_radius,
        shadow: None,
        bounds: geometry.thumb_rect,
        node_id: Some(node_id),
        corner_radii: None,
        border_sides: None,
    });

    Some(list)
}

fn render_color(color: fission_ir::op::Color) -> RenderColor {
    RenderColor {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

fn resolve_composite_scalar(
    scalar: Option<&fission_ir::CompositeScalar>,
    animation_map: &MotionStateMap,
    property: MotionPropertyId,
) -> Option<f32> {
    let scalar = scalar?;
    Some(resolve_scalar_value(scalar, animation_map, property))
}

/// Translation and rotation that place a node's centre on its path offset, if it has one.
fn path_offset_delta(
    offset: Option<&fission_ir::op::PathOffset>,
    rect: LayoutRect,
    animation_map: &MotionStateMap,
) -> (f32, f32, f32) {
    offset.map_or((0.0, 0.0, 0.0), |offset| {
        let distance = resolve_scalar_value(
            &offset.distance,
            animation_map,
            MotionPropertyId::PathDistance,
        );
        offset.delta(distance, rect.size.width, rect.size.height)
    })
}

fn resolve_scalar_value(
    scalar: &fission_ir::CompositeScalar,
    animation_map: &MotionStateMap,
    property: MotionPropertyId,
) -> f32 {
    scalar
        .motion_target
        // Until the first motion sample (or with motion disabled), the
        // widget's declared opacity/transform is authoritative.
        .and_then(|target| animation_map.values.get(&(target, property)))
        .and_then(|value| value.as_scalar_like())
        .unwrap_or(scalar.base)
}

fn scroll_offsets_changed(prev: &HashMap<WidgetId, u32>, scroll_map: &ScrollStateMap) -> bool {
    if prev.len() != scroll_map.offsets.len() {
        return true;
    }

    scroll_map
        .offsets
        .iter()
        .any(|(id, offset)| prev.get(id).copied() != Some(offset.to_bits()))
}

impl SnapshotProvider for Pipeline {
    fn snapshot(&self, kind: SnapshotKind) -> Option<SnapshotBlob> {
        match kind {
            SnapshotKind::Layout => self.last_snapshot.as_ref().and_then(|snap| {
                serde_json::to_string_pretty(snap)
                    .ok()
                    .map(|json| SnapshotBlob { kind, json })
            }),
        }
    }
}

fn map_border_sides(sides: &fission_ir::BorderSides) -> fission_render::BorderSides {
    fission_render::BorderSides {
        top: sides.top.as_ref().map(map_stroke),
        right: sides.right.as_ref().map(map_stroke),
        bottom: sides.bottom.as_ref().map(map_stroke),
        left: sides.left.as_ref().map(map_stroke),
    }
}

fn map_fill(f: &fission_ir::op::Fill) -> Fill {
    fn color(c: &fission_ir::op::Color) -> RenderColor {
        RenderColor {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }
    fn stops(src: &[(f32, fission_ir::op::Color)]) -> Vec<(f32, RenderColor)> {
        src.iter().map(|(o, c)| (*o, color(c))).collect()
    }

    match f {
        fission_ir::op::Fill::Solid(c) => Fill::Solid(color(c)),
        fission_ir::op::Fill::LinearGradient {
            start,
            end,
            stops: s,
            extend,
        } => Fill::LinearGradient {
            start: *start,
            end: *end,
            stops: stops(s),
            extend: *extend,
        },
        fission_ir::op::Fill::RadialGradient {
            center,
            radius,
            stops: s,
            extend,
        } => Fill::RadialGradient {
            center: *center,
            radius: *radius,
            stops: stops(s),
            extend: *extend,
        },
        fission_ir::op::Fill::SweepGradient {
            center,
            start_angle,
            end_angle,
            stops: s,
            extend,
        } => Fill::SweepGradient {
            center: *center,
            start_angle: *start_angle,
            end_angle: *end_angle,
            stops: stops(s),
            extend: *extend,
        },
    }
}

fn map_stroke(s: &fission_ir::op::Stroke) -> Stroke {
    Stroke {
        fill: map_fill(&s.fill),
        width: s.width,
        dash_array: s.dash_array.clone(),
        dash_offset: s.dash_offset,
        trim: s.trim,
        line_cap: match s.line_cap {
            fission_ir::op::LineCap::Butt => fission_render::LineCap::Butt,
            fission_ir::op::LineCap::Round => fission_render::LineCap::Round,
            fission_ir::op::LineCap::Square => fission_render::LineCap::Square,
        },
        line_join: match s.line_join {
            fission_ir::op::LineJoin::Miter => fission_render::LineJoin::Miter,
            fission_ir::op::LineJoin::Round => fission_render::LineJoin::Round,
            fission_ir::op::LineJoin::Bevel => fission_render::LineJoin::Bevel,
        },
    }
}

fn translate_rect(rect: LayoutRect, offset: LayoutPoint) -> LayoutRect {
    LayoutRect {
        origin: LayoutPoint::new(rect.origin.x + offset.x, rect.origin.y + offset.y),
        size: rect.size,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cache_tests;
