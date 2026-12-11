//! A scroll view's bar is a thin overlay, not a rule between two panes.
//!
//! The bar used to paint a fixed grey rail behind an opaque thumb at every
//! moment, six points wide, which beside a split pane read as a divider. It is
//! now thin, takes its colours from the theme, and only brings the rail
//! forward for the scroll view the pointer is in or the thumb being dragged.

use fission_core::authoring::LoweringContext;
use fission_core::env::ScrollStateMap;
use fission_core::event::PointerId;
use fission_core::internal::{build_layout_tree, lower_widget};
use fission_core::scrollbar::{
    active_scrollbar_nodes, scrollbar_geometry_for_node, scrollbar_hit_test, ScrollbarDragState,
    ScrollbarHitKind, ScrollbarPalette, ScrollbarStyle, SCROLLBAR_HIT_SLOP, SCROLLBAR_INSET,
    SCROLLBAR_THICKNESS,
};
use fission_core::ui::{Container, Scroll, Widget};
use fission_core::{Env, Length, RuntimeState};
use fission_ir::{CompositeStyle, CoreIR, CoreNode, FlexDirection, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutSize};
use fission_theme::{DesignMode, DesignSystem, FissionDefaultDesignSystem, Tokens};

#[test]
fn the_bar_is_thin_but_still_grabbable() {
    assert!(
        SCROLLBAR_THICKNESS <= 4.0,
        "an overlay bar reads as a thumb, not a rule: {SCROLLBAR_THICKNESS}pt"
    );
    assert!(
        SCROLLBAR_THICKNESS + SCROLLBAR_HIT_SLOP >= 10.0,
        "the pointer target stays wider than the paint"
    );
}

#[test]
fn a_resting_bar_has_no_rail_and_a_quiet_thumb() {
    let tokens = Tokens::default();
    let resting = ScrollbarStyle::from_tokens(&tokens, false);
    let active = ScrollbarStyle::from_tokens(&tokens, true);

    assert_eq!(
        resting.rail.a, 0,
        "the rail is what read as a divider, so a resting bar draws none"
    );
    assert!(active.rail.a > 0, "an active bar shows its track");
    assert!(
        resting.thumb.a > 0 && resting.thumb.a < active.thumb.a,
        "the resting thumb stays visible but quieter than the active one: \
         {} vs {}",
        resting.thumb.a,
        active.thumb.a
    );
}

#[test]
fn the_bar_follows_the_theme_rather_than_a_fixed_grey() {
    let light = ScrollbarStyle::from_tokens(
        &FissionDefaultDesignSystem::theme(DesignMode::Light).tokens,
        true,
    );
    let dark = ScrollbarStyle::from_tokens(
        &FissionDefaultDesignSystem::theme(DesignMode::Dark).tokens,
        true,
    );
    assert_ne!(
        (light.thumb.r, light.thumb.g, light.thumb.b),
        (dark.thumb.r, dark.thumb.g, dark.thumb.b),
        "a dark design system gets a light bar"
    );
}

fn scroll_ir() -> (CoreIR, WidgetId, WidgetId) {
    let scroll = WidgetId::explicit("scroll");
    let child = WidgetId::explicit("child");
    let mut ir = CoreIR::default();
    ir.nodes.insert(
        scroll,
        CoreNode {
            id: scroll,
            parent: None,
            children: vec![child],
            op: Op::Layout(LayoutOp::Scroll {
                direction: FlexDirection::Column,
                show_scrollbar: true,
                width: Some(100.0),
                height: Some(200.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            }),
            composite: CompositeStyle::default(),
            hash: 0,
        },
    );
    ir.nodes.insert(
        child,
        CoreNode {
            id: child,
            parent: Some(scroll),
            children: Vec::new(),
            op: Op::Layout(LayoutOp::Box {
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            }),
            composite: CompositeStyle::default(),
            hash: 0,
        },
    );
    ir.set_root(scroll);
    (ir, scroll, child)
}

#[test]
fn pointing_into_a_scroll_view_brings_its_bar_forward() {
    let (ir, scroll, child) = scroll_ir();

    // A hover path names the node under the pointer and its ancestors, so a
    // pointer anywhere in the content counts as pointing at the scroll view.
    let active = active_scrollbar_nodes(&ir, &[child, scroll], None);
    assert!(active.contains(&scroll));
    assert!(
        !active.contains(&child),
        "only scroll views get a bar, not everything the pointer passes over"
    );
    assert!(active_scrollbar_nodes(&ir, &[], None).is_empty());

    let mut palette = ScrollbarPalette::default();
    palette.set_theme(&Tokens::default());
    palette.set_active_nodes(active);
    assert!(
        palette.style_for(scroll).rail.a > 0,
        "the scroll view under the pointer shows its rail"
    );
    assert_eq!(
        palette.style_for(WidgetId::explicit("elsewhere")).rail.a,
        0,
        "every other scroll view stays at rest"
    );
}

#[test]
fn dragging_a_thumb_keeps_its_own_bar_forward() {
    let (ir, scroll, _) = scroll_ir();
    // The pointer leaves the pane while the thumb is still held, which is
    // exactly when the bar must not fade back out.
    let active = active_scrollbar_nodes(
        &ir,
        &[],
        Some(ScrollbarDragState {
            pointer_id: PointerId::MOUSE,
            node_id: scroll,
            pointer_to_thumb_start: 4.0,
        }),
    );
    assert!(active.contains(&scroll));
}

#[test]
fn overlay_scrollbar_uses_the_full_scroll_cross_axis_and_keeps_its_thumb() {
    let scroll_id = WidgetId::explicit("scroll.overlay.viewport");
    let child_id = WidgetId::explicit("scroll.overlay.content");
    let runtime = RuntimeState::default();
    let env = Env::default();

    for direction in [FlexDirection::Column, FlexDirection::Row] {
        let vertical = direction == FlexDirection::Column;
        let mut reference_thumb = None;
        for (overlay, shown) in [(false, true), (true, true), (true, false)] {
            let child = Container {
                id: Some(child_id),
                ..if vertical {
                    Container::default()
                        .width_length(Length::percent(100.0))
                        .height(200.0)
                } else {
                    Container::default()
                        .height_length(Length::percent(100.0))
                        .width(200.0)
                }
            };
            let widget: Widget = Scroll {
                id: Some(scroll_id),
                child: Some(child.into()),
                direction,
                width: Some(100.0),
                height: Some(100.0),
                show_scrollbar: shown,
                ..Default::default()
            }
            .overlay_scrollbar(overlay)
            .into();

            let mut lowering = LoweringContext::new(&env, &runtime, None, None);
            let root = lower_widget(&widget, &mut lowering);
            lowering.set_root(root);
            let input = build_layout_tree(lowering.ir(), &env);
            let layout = LayoutEngine::new()
                .compute_layout(&input, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
                .expect("scroll layout");
            let child_rect = layout.get_node_rect(child_id).expect("scroll content");
            let cross_size = if vertical {
                child_rect.width()
            } else {
                child_rect.height()
            };
            let gutter = if shown && !overlay {
                SCROLLBAR_THICKNESS + 2.0 * SCROLLBAR_INSET
            } else {
                0.0
            };
            assert_eq!(cross_size, 100.0 - gutter);

            let ir = lowering.ir();
            let scroll_map = ScrollStateMap::default();
            let geometry = scrollbar_geometry_for_node(ir, &layout, &scroll_map, scroll_id);
            assert_eq!(geometry.is_some(), shown);
            if let Some(geometry) = geometry {
                if let Some(reference) = reference_thumb {
                    assert_eq!(geometry.thumb_rect, reference);
                } else {
                    reference_thumb = Some(geometry.thumb_rect);
                }
                let point = LayoutPoint::new(
                    geometry.thumb_rect.x() + geometry.thumb_rect.width() / 2.0,
                    geometry.thumb_rect.y() + geometry.thumb_rect.height() / 2.0,
                );
                let hit =
                    scrollbar_hit_test(ir, &layout, &scroll_map, point).expect("draggable thumb");
                assert_eq!(hit.kind, ScrollbarHitKind::Thumb);
                assert_eq!(hit.geometry.node_id, scroll_id);
            }
        }
    }
}
