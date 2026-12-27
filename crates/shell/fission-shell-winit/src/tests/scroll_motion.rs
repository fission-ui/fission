use crate::input_events::pointer_motion_invalidation;
use crate::pipeline::InvalidationSet;
use fission_core::event::{InputEvent, PointerButton, PointerEvent, PointerId, PointerKind};
use fission_core::scrollbar::scrollbar_geometry_for_node;
use fission_core::Runtime;
use fission_ir::{CoreIR, FlexDirection, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};

const SCROLL: WidgetId = WidgetId::from_u128(80_001);

struct Pane {
    runtime: Runtime,
    ir: CoreIR,
    layout: LayoutSnapshot,
}

impl Pane {
    fn new() -> Self {
        let mut ir = CoreIR::new();
        ir.add_node(
            SCROLL,
            Op::Layout(LayoutOp::Scroll {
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
            vec![],
        );
        ir.set_root(SCROLL);
        let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 200.0));
        layout.nodes.insert(
            SCROLL,
            LayoutNodeGeometry {
                rect: LayoutRect::new(0.0, 0.0, 100.0, 200.0),
                content_size: LayoutSize::new(100.0, 600.0),
            },
        );
        Self {
            runtime: Runtime::default(),
            ir,
            layout,
        }
    }

    fn touch_down(&mut self, point: LayoutPoint) {
        self.runtime
            .handle_input(
                InputEvent::Pointer(PointerEvent::Down {
                    pointer_id: PointerId::contact(1),
                    kind: PointerKind::Touch,
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                &self.ir,
                &self.layout,
            )
            .unwrap();
    }

    fn touch_move(&mut self, point: LayoutPoint) -> InvalidationSet {
        self.motion(PointerEvent::Move {
            pointer_id: PointerId::contact(1),
            kind: PointerKind::Touch,
            point,
            modifiers: 0,
        })
    }

    fn motion(&mut self, event: PointerEvent) -> InvalidationSet {
        pointer_motion_invalidation(&mut self.runtime, &self.ir, &self.layout, event)
    }

    fn offset(&self) -> f32 {
        self.runtime.runtime_state.scroll.get_offset(SCROLL)
    }
}

#[test]
fn ordinary_touch_pans_only_composite_and_clamping_schedules_nothing() {
    let mut pane = Pane::new();
    pane.ir
        .scroll_build_dependencies
        .insert(WidgetId::from_u128(80_002));
    pane.touch_down(LayoutPoint::new(30.0, 110.0));
    for (y, offset) in [(90.0, 20.0), (40.0, 70.0), (110.0, 0.0)] {
        let dirty = pane.touch_move(LayoutPoint::new(30.0, y));
        assert_eq!(dirty.highest_class(), "composite");
        assert_eq!(pane.offset(), offset);
    }
    assert!(!pane.touch_move(LayoutPoint::new(30.0, 150.0)).any());
    assert_eq!(pane.offset(), 0.0);
    assert_eq!(
        pane.touch_move(LayoutPoint::new(30.0, 140.0))
            .highest_class(),
        "composite"
    );
    assert_eq!(
        pane.offset(),
        10.0,
        "clamping must still advance the gesture"
    );
}

#[test]
fn observed_touch_pans_build_only_when_the_offset_changes() {
    let mut pane = Pane::new();
    pane.ir.scroll_build_dependencies.insert(SCROLL);
    pane.touch_down(LayoutPoint::new(30.0, 110.0));
    assert!(!pane.touch_move(LayoutPoint::new(30.0, 125.0)).any());
    assert!(pane.touch_move(LayoutPoint::new(30.0, 80.0)).build);
    assert_eq!(pane.offset(), 45.0);
}

#[test]
fn scrollbar_thumb_uses_the_same_dependency_policy_as_the_content() {
    for observed in [false, true] {
        let mut pane = Pane::new();
        if observed {
            pane.ir.scroll_build_dependencies.insert(SCROLL);
        }
        let bar = scrollbar_geometry_for_node(
            &pane.ir,
            &pane.layout,
            &pane.runtime.runtime_state.scroll,
            SCROLL,
        )
        .unwrap();
        let start = LayoutPoint::new(bar.thumb_rect.origin.x + 1.0, bar.thumb_rect.origin.y + 4.0);
        pane.touch_down(start);
        assert!(pane.runtime.runtime_state.gesture.scrollbar_drag.is_some());
        let dirty = pane.touch_move(LayoutPoint::new(start.x, start.y + 30.0));
        assert_eq!(dirty.build, observed);
        assert!(dirty.composite);
        assert!(pane.offset() > 0.0);
    }
}

#[test]
fn wheel_honours_hover_and_build_dependencies_and_skips_empty_frames() {
    let mut pane = Pane::new();
    let point = LayoutPoint::new(30.0, 100.0);
    let hover = || PointerEvent::Move {
        pointer_id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        point,
        modifiers: 0,
    };
    let wheel = |dy| PointerEvent::Scroll {
        point,
        delta: LayoutPoint::new(0.0, dy),
        delta_mode: Default::default(),
        phase: Default::default(),
        modifiers: 0,
    };
    assert!(pane.motion(hover()).build, "hover changed");
    assert!(!pane.motion(hover()).any(), "stationary pointer");
    assert!(!pane.motion(wheel(-10.0)).any(), "already at the top");
    assert_eq!(pane.motion(wheel(20.0)).highest_class(), "composite");
    assert_eq!(pane.offset(), 20.0);
    pane.ir.scroll_build_dependencies.insert(SCROLL);
    assert!(pane.motion(wheel(15.0)).build);
    assert_eq!(pane.offset(), 35.0);
}

#[test]
fn a_pressed_pointer_is_not_itself_a_scroll() {
    let mut pane = Pane::new();
    pane.touch_down(LayoutPoint::new(30.0, 110.0));
    assert!(pane.touch_move(LayoutPoint::new(30.0, 108.0)).build);
    assert_eq!(pane.offset(), 0.0);
}
