use super::{LoweringContext, LoweringError, Marker};
use crate::authoring::{IrBuilder, Lower};
use crate::ui::{Container, Icon, SemanticsRegion, Text, TextContent};
use fission_ir::{
    op::{BoxAlignment, Fill},
    FlyoutOptions, LayoutOp, Op, Role, StructuralOp, WidgetId,
};

// A circular exclamation mark, independent of installed symbol fonts.
const ALERT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
<path d="M12 1a11 11 0 1 1 0 22a11 11 0 1 1 0-22ZM10.5 5.5l.4 9h2.2l.4-9ZM12 16a1.5 1.5 0 1 0 0 3a1.5 1.5 0 1 0 0-3Z"/>
</svg>"#;

impl LoweringContext<'_> {
    // Generate the framework-owned nodes in isolation. Retry only the
    // marker's private namespace if an authored node already occupies it.
    fn diagnostic_tree(
        &mut self,
        seed: WidgetId,
        build: impl Fn(&mut LoweringContext<'_>, WidgetId) -> WidgetId,
    ) -> WidgetId {
        // Count per conflict, not per frame: fixing an unrelated duplicate
        // must not move keyboard focus to a different error. Repeated keys
        // in a list should not retry every previously occupied slot either.
        let next = self.recovery.diagnostic_slots.entry(seed).or_default();
        loop {
            let id = WidgetId::derived(seed.as_u128(), &[0xF155_E770, *next]);
            *next += 1;
            let mut cx =
                LoweringContext::new(self.env, self.runtime_state, self.measurer, self.layout);
            let root = cx.with_scope(id, |cx| build(cx, id));
            if cx.ir.nodes.keys().all(|key| {
                !self.ir.nodes.contains_key(key) && !self.recovery.owners.contains(&Some(*key))
            }) {
                self.recovery.inserted.extend(cx.ir.nodes.keys().copied());
                self.ir.nodes.extend(cx.ir.nodes);
                return root;
            }
        }
    }

    pub(super) fn insert_marker(&mut self, error: LoweringError) -> WidgetId {
        let text_only = self.recovery.text_only;
        let seed = WidgetId::scoped(
            error.node_id.as_u128(),
            &format!("diagnostic:{:?}", self.current_identity_scope()),
        );
        let marker = self.diagnostic_tree(seed, |cx, id| {
            let tokens = &cx.env.theme.tokens;
            let child: crate::Widget = if text_only {
                Text::new("[!]").color(tokens.colors.error).into()
            } else {
                Icon::svg(ALERT)
                    .color(tokens.colors.error)
                    .size(tokens.sizing.icon_lg)
                    .into()
            };
            let title = TextContent::KeyWithFallback {
                key: "fission.error.widget_identity.title".into(),
                fallback: "Duplicate widget ID".into(),
            }
            .resolve(cx.env);
            SemanticsRegion::new(child)
                .id(id)
                .role(Role::Alert)
                .identifier("fission.lowering-error")
                .label(title)
                .value(error.node_id.to_string())
                .focusable(!text_only)
                .lower(cx)
        });
        self.recovery.markers.push(Marker {
            id: marker,
            error,
            captions: Vec::new(),
        });
        marker
    }

    fn diagnostic_flyout(&mut self) -> Option<WidgetId> {
        if self.recovery.text_only || self.recovery.markers.is_empty() {
            return None;
        }
        let interaction = &self.runtime_state.interaction;
        let markers = &self.recovery.markers;
        let marker = markers
            .iter()
            .find(|marker| interaction.is_hovered(marker.id))
            .or_else(|| {
                markers
                    .iter()
                    .find(|marker| interaction.is_focus_visible(marker.id))
            })?;
        let anchor = marker.id;
        let Op::Semantics(alert) = &self.ir.nodes.get(&anchor)?.op else {
            return None;
        };
        let title = alert.label.as_deref().unwrap_or_default();
        let message = format!(
            "{title}\n{}\n{}",
            marker.error.node_id,
            marker.captions.join("\n")
        );
        Some(self.diagnostic_tree(anchor, |cx, id| {
            let theme = &cx.env.theme.components.tooltip;
            let style = &theme.style;
            let card = Container::new(
                Text::new(message.clone())
                    .size(style.font_size.unwrap_or(theme.font_size))
                    .color(style.text_color.unwrap_or(theme.text_color))
                    .max_width(style.max_width.unwrap_or(theme.max_width))
                    .wrap(true),
            )
            .bg_fill(
                style
                    .background
                    .clone()
                    .unwrap_or(Fill::Solid(theme.bg_color)),
            )
            .padding(style.padding_box(theme.padding_x, theme.padding_y))
            .align_child(BoxAlignment::Start)
            .border_radius(style.radius.unwrap_or(theme.radius))
            .shadows(style.outer_shadows());
            let tooltip = SemanticsRegion::new(card)
                .role(Role::Tooltip)
                .label(message.clone())
                .lower(cx);
            let mut transparent = IrBuilder::new(
                cx.next_node_id(),
                Op::Structural(StructuralOp::PointerTransparent { stable_hash: 0 }),
            );
            transparent.add_child(tooltip);
            let content = transparent.build(cx);
            let mut flyout = IrBuilder::new(
                id,
                Op::Layout(LayoutOp::Flyout {
                    anchor,
                    content,
                    options: FlyoutOptions::default().with_gap(cx.env.theme.tokens.spacing.xs),
                }),
            );
            flyout.add_child(content);
            flyout.build(cx)
        }))
    }

    /// Use the shell's existing overlay. Never change the root identity or
    /// constraints of the app when the pointer enters or leaves an alert.
    pub(crate) fn add_root_diagnostic(&mut self, stack: &mut IrBuilder) {
        if self.recovery.owners.len() == 1 && !self.widget_failed() {
            if let Some(flyout) = self.diagnostic_flyout() {
                stack.add_child(flyout);
                self.recovery.diagnostic_attached = true;
            }
        }
    }

    pub(super) fn show_hovered_diagnostic(&mut self) {
        // Custom hosts may lower a tree without a shell Overlay.
        if self.recovery.diagnostic_attached {
            return;
        }
        let Some(root) = self.ir.root else { return };
        let Some(flyout) = self.diagnostic_flyout() else {
            return;
        };

        // Keep the diagnostic outside scroll clips. The flyout does not
        // participate in the size of the underlying authored tree.
        let mut stack_id = WidgetId::scoped(flyout.as_u128(), "diagnostic-overlay");
        while self.ir.nodes.contains_key(&stack_id) {
            stack_id = WidgetId::scoped(stack_id.as_u128(), "diagnostic-overlay");
        }
        let mut stack = IrBuilder::new(stack_id, Op::Layout(LayoutOp::ZStack));
        stack.add_child(root);
        stack.add_child(flyout);
        let overlay = stack.build(self);
        self.ir.set_root(overlay);
    }
}
