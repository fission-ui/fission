use crate::lowering::{IrBuilder, LoweringContext};
use crate::ui::{traits::Lower, Widget};
use fission_ir::{
    op::{FlexDirection, LayoutOp, Op},
    Role, Semantics, WidgetId,
};
use serde::{Deserialize, Serialize};

/// A scrollable container that clips its child and tracks scroll offset.
///
/// Scroll direction can be horizontal (`FlexDirection::Row`) or vertical
/// (`FlexDirection::Column`). The runtime manages scroll state automatically
/// in response to pointer scroll events.
///
/// # Example
///
/// ```rust,ignore
/// Scroll {
///     direction: FlexDirection::Column,
///     show_scrollbar: true,
///     flex_grow: 1.0,
///     child: Some(long_content),
///     ..Default::default()
/// }
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scroll {
    /// Explicit node identity (used for scroll-offset tracking).
    pub id: Option<WidgetId>,
    /// The scrollable content.
    pub child: Option<Widget>,
    /// Scroll axis: `Column` for vertical, `Row` for horizontal.
    pub direction: FlexDirection,
    /// Fixed width in layout points.
    pub width: Option<f32>,
    /// Fixed height in layout points.
    pub height: Option<f32>,
    /// Whether to render a scrollbar indicator.
    pub show_scrollbar: bool,
    /// Let the scrollbar overlap content instead of reserving an inset.
    ///
    /// Defaults to `false`. This does not control any additional gutter
    /// reserved by the browser's own scrollbar on Static site or SSR.
    #[serde(default)]
    pub overlay_scrollbar: bool,
    /// Flex grow factor.
    pub flex_grow: f32,
    /// Flex shrink factor.
    pub flex_shrink: f32,
    /// Accessible name for the scroll region.
    ///
    /// Optional. A scroll view is usually named by what it contains, but a page
    /// with several independent scroll regions needs them told apart.
    pub semantic_label: Option<String>,
}

impl Scroll {
    /// Sets whether the scrollbar overlaps content instead of reserving an inset.
    ///
    /// This does not hide the scrollbar. Use `show_scrollbar: false`
    /// to hide the Fission-drawn scrollbar altogether.
    pub fn overlay_scrollbar(mut self, overlay: bool) -> Self {
        self.overlay_scrollbar = overlay;
        self
    }

    /// Names this scroll region for assistive technology.
    pub fn semantic_label(mut self, label: impl Into<String>) -> Self {
        self.semantic_label = Some(label.into());
        self
    }
}

impl Default for Scroll {
    fn default() -> Self {
        Self {
            id: None,
            child: None,
            direction: FlexDirection::Column,
            width: None,
            height: None,
            show_scrollbar: true,
            overlay_scrollbar: false,
            flex_grow: 0.0,
            flex_shrink: 0.0,
            semantic_label: None,
        }
    }
}

impl Lower for Scroll {
    fn lower(&self, cx: &mut LoweringContext) -> WidgetId {
        let layout_id = self.id.map(Into::into).unwrap_or_else(|| cx.next_node_id());

        let builder = cx.with_scope(layout_id, |cx| {
            let mut builder = IrBuilder::new(
                layout_id,
                Op::Layout(LayoutOp::Scroll {
                    direction: self.direction,
                    show_scrollbar: self.show_scrollbar,
                    width: self.width,
                    height: self.height,
                    min_width: None,
                    max_width: None,
                    min_height: None,
                    max_height: None,
                    padding: [0.0; 4],
                    flex_grow: self.flex_grow,
                    flex_shrink: self.flex_shrink,
                }),
            );
            if let Some(child) = &self.child {
                // Wrap content in a non-shrinking Box to ensure it overflows the viewport
                // allowing scrolling to work. By default, keep the strip
                // beneath the painted scrollbar clear; overlay mode uses it.
                let gutter =
                    crate::scrollbar::SCROLLBAR_THICKNESS + crate::scrollbar::SCROLLBAR_INSET * 2.0;
                let reserve_gutter = self.show_scrollbar && !self.overlay_scrollbar;
                let content_padding = match (reserve_gutter, self.direction) {
                    (false, _) => [0.0; 4],
                    (true, FlexDirection::Row) => [0.0, 0.0, 0.0, gutter],
                    (true, FlexDirection::Column) => [0.0, gutter, 0.0, 0.0],
                };
                let content_id = cx.next_node_id();
                let mut content_box = IrBuilder::new(
                    content_id,
                    Op::Layout(LayoutOp::Box {
                        width: None,
                        height: None,
                        min_width: None,
                        max_width: None,
                        min_height: None,
                        max_height: None,
                        padding: content_padding,
                        flex_grow: 0.0,
                        flex_shrink: 0.0,
                        aspect_ratio: None,
                    }),
                );
                content_box.add_child(child.lower(cx));
                builder.add_child(content_box.build(cx));
            }

            builder
        });

        let scroll_id = builder.build(cx);
        scroll_semantics(
            cx.next_node_id(),
            scroll_id,
            self.direction,
            self.semantic_label.clone(),
            None,
        )
        .build(cx)
    }
}

/// Shells expose offsets and scroll actions on the semantic node and resolve
/// them against the matching layout viewport directly beneath it.
pub(super) fn scroll_semantics(
    id: WidgetId,
    scroll_id: WidgetId,
    direction: FlexDirection,
    label: Option<String>,
    identifier: Option<String>,
) -> IrBuilder {
    let horizontal = direction == FlexDirection::Row;
    let mut semantics = IrBuilder::new(
        id,
        Op::Semantics(Semantics {
            // A scroll viewport is not a logical group of its contents.
            // Shells retain this generic node because it declares an axis.
            role: Role::Generic,
            label,
            identifier,
            scrollable_x: horizontal,
            scrollable_y: !horizontal,
            ..Default::default()
        }),
    );
    semantics.add_child(scroll_id);
    semantics
}
