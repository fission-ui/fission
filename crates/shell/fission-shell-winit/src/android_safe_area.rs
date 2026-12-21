use super::{normalize_scale_factor, InvalidationSet, WindowInsets};

/// Android reports distances in physical pixels, not the coordinates of a
/// content rectangle. Keep them unscaled until the frame's density is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SafeEdges {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl SafeEdges {
    #[cfg(target_os = "android")]
    pub(super) fn read(event_loop: &winit::event_loop::ActiveEventLoop) -> Self {
        use android_activity::InsetType::{DisplayCutout, SystemBars, Waterfall};
        use winit::platform::android::ActiveEventLoopExtAndroid;

        let app = event_loop.android_app();
        // The soft keyboard is transient, not part of the window's safe area.
        Self::union(
            [SystemBars, DisplayCutout, Waterfall]
                .into_iter()
                .filter_map(|kind| app.window_insets(kind))
                .map(|rect| Self {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                }),
        )
    }

    fn union(edges: impl IntoIterator<Item = Self>) -> Self {
        edges.into_iter().fold(Self::default(), |safe, edge| Self {
            left: safe.left.max(edge.left),
            top: safe.top.max(edge.top),
            right: safe.right.max(edge.right),
            bottom: safe.bottom.max(edge.bottom),
        })
    }

    pub(super) fn update(&mut self, next: Self, invalidations: &mut InvalidationSet) {
        if *self != next {
            *self = next;
            // SafeArea reads Env while lowering. A repaint alone reuses old padding.
            invalidations.mark_build();
        }
    }

    pub(super) fn logical(self, scale_factor: f64) -> WindowInsets {
        let scale = normalize_scale_factor(scale_factor) as f32;
        WindowInsets {
            left: self.left as f32 / scale,
            top: self.top as f32 / scale,
            right: self.right as f32 / scale,
            bottom: self.bottom as f32 / scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_bars_cutout_and_waterfall_use_the_largest_distance_per_edge() {
        let bars = SafeEdges {
            top: 60,
            bottom: 120,
            ..Default::default()
        };
        let cutout = SafeEdges {
            left: 80,
            top: 95,
            ..Default::default()
        };
        let waterfall = SafeEdges {
            left: 5,
            right: 10,
            bottom: -1,
            ..Default::default()
        };
        let safe = SafeEdges::union([bars, cutout, waterfall]);
        assert_eq!(
            safe.logical(2.5),
            WindowInsets {
                left: 32.0,
                top: 38.0,
                right: 4.0,
                bottom: 48.0
            }
        );
        assert_eq!(safe.logical(1.0).top, 95.0);
        assert_eq!(SafeEdges::union([]).logical(2.0), WindowInsets::default());
    }

    #[test]
    fn safe_area_keeps_a_full_screen_scroll_view_clear_of_both_system_bars() {
        use fission_core::authoring::lower_widget_to_ir_in;
        use fission_core::internal::build_layout_tree;
        use fission_core::ui::{Container, SafeArea, Scroll};
        use fission_layout::{LayoutEngine, LayoutSize};

        let viewport = LayoutSize::new(360.0, 640.0);
        let edges = SafeEdges {
            top: 72,
            bottom: 96,
            left: 16,
            right: 8,
        };
        let mut env = fission_core::Env::default();
        env.viewport_size = viewport;
        env.window_insets = edges.logical(2.0);
        let scroll_id = fission_ir::WidgetId::explicit("safe-screen-scroll");
        let screen = SafeArea {
            child: Scroll {
                id: Some(scroll_id),
                child: Some(Container::default().height(1000.0).into()),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let ir = lower_widget_to_ir_in(&env, &screen.into());
        let nodes = build_layout_tree(&ir, &env);
        let mut engine = LayoutEngine::new();
        engine.rebuild(&nodes).unwrap();
        let snapshot = engine
            .compute_layout(&nodes, ir.root.unwrap(), viewport, &|_| 0.0)
            .unwrap();
        let bounds = snapshot.get_node_geometry(scroll_id).unwrap().rect;
        assert_eq!((bounds.origin.x, bounds.origin.y), (8.0, 36.0));
        assert_eq!((bounds.width(), bounds.height()), (348.0, 556.0));
    }

    #[test]
    fn edge_changes_rebuild_without_resize_but_repeated_wakes_do_not() {
        let mut cached = SafeEdges::default();
        let mut invalidations = InvalidationSet::default();
        let visible = SafeEdges {
            top: 72,
            ..Default::default()
        };
        cached.update(visible, &mut invalidations);
        assert_eq!(cached.logical(3.0).top, 24.0);
        assert!(invalidations.build && invalidations.layout && invalidations.paint);

        invalidations = InvalidationSet::default();
        cached.update(visible, &mut invalidations);
        assert!(!invalidations.any());
        cached.update(SafeEdges::default(), &mut invalidations);
        assert!(invalidations.build);
        assert_eq!(cached.logical(3.0), WindowInsets::default());
    }
}
