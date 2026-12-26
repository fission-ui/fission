use crate::motion_support::{
    dedupe, exit_for, fade_in, presence_active, push_enter_with_exit, resolve_motion, scale_in,
    slide_y_in, slot_id, SLOT_CONTENT, SLOT_SURFACE,
};
use fission_core::motion::{MotionTrack, Presence};
use fission_core::ui::{Container, IgnorePointer, SemanticsRegion, Text, Widget};
use fission_core::{WidgetId, WidgetIdExt};
use serde::{Deserialize, Serialize};
use std::ops::Add;

const IMPLICIT_TOOLTIP_ID_SALT: u32 = 0x5454_4950;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Optional motion presets owned by [`Tooltip`].
///
/// Tooltips render statically unless [`Tooltip::motion`] is set. Presets lower
/// to presence tracks for the stable `surface` slot.
///
/// ```rust,ignore
/// let motion = Some(TooltipMotion::FadeAndSlide);
/// ```
pub enum TooltipMotion {
    /// No tooltip-owned motion.
    None,
    /// Curated default tooltip motion.
    Default,
    /// Fade the tooltip surface.
    Fade,
    /// Scale the tooltip surface.
    Scale,
    /// Compound fade plus placement-aware slide preset.
    FadeAndSlide,
    /// Ordered composition of tooltip motion atoms.
    Composition(Vec<TooltipMotion>),
    /// Caller-provided surface tracks.
    Custom {
        /// Surface enter tracks.
        surface_enter: Vec<MotionTrack>,
        /// Surface exit tracks.
        surface_exit: Vec<MotionTrack>,
        /// Whether the tooltip remains rendered after exit completes.
        keep_rendered: bool,
    },
}

impl TooltipMotion {
    /// Flattens and normalizes an ordered tooltip-motion composition.
    pub fn compose(items: impl IntoIterator<Item = Self>) -> Self {
        let mut out = Vec::new();
        for item in items {
            item.flatten_into(&mut out);
        }
        match out.len() {
            0 => Self::Composition(Vec::new()),
            1 => out.remove(0),
            _ => Self::Composition(out),
        }
    }

    fn flatten_into(self, out: &mut Vec<Self>) {
        match self {
            Self::Composition(items) => {
                for item in items {
                    item.flatten_into(out);
                }
            }
            item => out.push(item),
        }
    }

    fn plan(&self, tokens: &fission_theme::Tokens) -> TooltipMotionPlan {
        let mut plan = TooltipMotionPlan::default();
        self.append_plan(&mut plan, tokens);
        plan.normalize()
    }

    /// A tooltip is small and frequent, so it moves the shortest distance on the
    /// quickest motion token.
    fn append_plan(&self, plan: &mut TooltipMotionPlan, tokens: &fission_theme::Tokens) {
        let travel = tokens.spacing.xs;
        let duration = tokens.motion.duration_micro_ms;
        match self {
            Self::Default | Self::FadeAndSlide => {
                Self::Fade.append_plan(plan, tokens);
                push_enter_with_exit(
                    &mut plan.enter,
                    &mut plan.exit,
                    slide_y_in(-travel, duration),
                );
            }
            Self::Fade => push_enter_with_exit(&mut plan.enter, &mut plan.exit, fade_in(duration)),
            Self::Scale => {
                push_enter_with_exit(&mut plan.enter, &mut plan.exit, scale_in(0.96, duration));
            }
            Self::Composition(items) => {
                for item in items {
                    item.append_plan(plan, tokens);
                }
            }
            Self::None => {}
            Self::Custom {
                surface_enter,
                surface_exit,
                keep_rendered,
            } => {
                plan.enter.extend(surface_enter.clone());
                plan.exit.extend(surface_exit.clone());
                plan.keep_rendered |= *keep_rendered;
            }
        }
    }
}

impl Add for TooltipMotion {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::compose([self, rhs])
    }
}

#[derive(Default)]
struct TooltipMotionPlan {
    enter: Vec<MotionTrack>,
    exit: Vec<MotionTrack>,
    keep_rendered: bool,
}

impl TooltipMotionPlan {
    fn normalize(mut self) -> Self {
        if self.exit.is_empty() {
            self.exit = exit_for(&self.enter);
        }
        self.enter = dedupe(self.enter);
        self.exit = dedupe(self.exit);
        self
    }
}

/// A hover-activated text tooltip displayed near a trigger widget.
///
/// The tooltip appears when the trigger widget is hovered (detected via
/// `view.runtime().interaction.is_hovered`) or when `is_visible` is explicitly
/// set to `true`. The tooltip card is styled using `TooltipTheme` and rendered
/// in the flyout portal layer. It describes the trigger without intercepting
/// pointer input meant for controls beneath the card.
///
/// # Fields
///
/// * `id` - Stable widget identity.
/// * `child` - The trigger widget that the tooltip is attached to.
/// * `text` - The tooltip message text (max width 220px).
/// * `is_visible` - Force the tooltip visible regardless of hover state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tooltip {
    /// Stable identity used for hover state and overlay anchoring. The default
    /// zero value requests an automatic identity in the active build scope.
    pub id: WidgetId,
    /// Trigger content over which the tooltip is anchored.
    pub child: Widget,
    /// Explanatory text displayed in the overlay.
    pub text: String,
    /// Controlled visibility override in addition to framework hover state.
    pub is_visible: bool,
    /// Tooltip motion. `None` plays the default motion unless the app turns widget motion off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<TooltipMotion>,
}

impl Default for Tooltip {
    fn default() -> Self {
        Self {
            id: WidgetId::from_u128(0),
            child: fission_core::ui::widgets::Spacer::default().into(),
            text: String::new(),
            is_visible: false,
            motion: None,
        }
    }
}

impl From<Tooltip> for Widget {
    fn from(mut component: Tooltip) -> Self {
        let (ctx, view) = fission_core::build::current::<()>();
        // An enclosing ID scopes the tooltip; it doesn't identify every
        // tooltip built in that scope. Only allocate for the default sentinel.
        if component.id.as_u128() == 0 {
            if let Some(id) = fission_core::build::next_implicit_widget_id(IMPLICIT_TOOLTIP_ID_SALT)
            {
                component.id = id;
            }
        }
        let this = &component;

        let theme = &view.env().theme.components.tooltip;

        let trigger_id = fission_ir::WidgetId::derived(this.id.as_u128(), &[]);
        let is_hovered = view.runtime().interaction.is_hovered(trigger_id);
        let show_tooltip = this.is_visible || is_hovered;

        // The tooltip's whole purpose is to describe its trigger, so the
        // trigger has to point at it. Without described_by the text is visible
        // to a sighted user and absent for everyone else.
        let tooltip_id = slot_id(this.id, SLOT_CONTENT);
        let trigger: Widget =
            SemanticsRegion::new(Container::new(this.child.clone()).id(trigger_id))
                .described_by(vec![tooltip_id])
                .into();

        let motion = resolve_motion(
            &this.motion,
            TooltipMotion::Default,
            TooltipMotion::None,
            view.env(),
        );
        if show_tooltip || (motion.is_some() && presence_active(slot_id(this.id, SLOT_SURFACE))) {
            let style = &theme.style;
            let mut tooltip_card: Widget = Container::new(
                Text::new(this.text.clone())
                    .size(style.font_size.unwrap_or(theme.font_size))
                    .color(style.text_color.unwrap_or(theme.text_color))
                    .max_width(style.max_width.unwrap_or(theme.max_width)),
            )
            .bg_fill(
                style
                    .background
                    .clone()
                    .unwrap_or(fission_core::op::Fill::Solid(theme.bg_color)),
            )
            .padding(style.padding_box(theme.padding_x, theme.padding_y))
            .align_child(fission_ir::op::BoxAlignment::Start)
            .border_radius(style.radius.unwrap_or(theme.radius))
            .shadows(style.outer_shadows())
            .into();
            if let Some(motion) = &motion {
                let plan = motion.plan(&view.env().theme.tokens);
                tooltip_card = Presence {
                    id: slot_id(this.id, SLOT_SURFACE),
                    visible: show_tooltip,
                    enter: plan.enter,
                    exit: plan.exit,
                    keep_rendered: plan.keep_rendered,
                    child: tooltip_card,
                    ..Default::default()
                }
                .into();
            }

            let tooltip_card: Widget = SemanticsRegion::new(tooltip_card)
                .id(tooltip_id)
                .role(fission_ir::Role::Tooltip)
                .label(this.text.clone())
                .into();
            // A tooltip can still cover the next control when the pointer
            // moves or a click arrives. Keep its description in the semantics
            // tree, but never let the card or its text steal that control's hit.
            let flyout_node = crate::flyout(trigger_id, IgnorePointer::new(tooltip_card).into());
            ctx.register_portal_with_layer(
                fission_core::PortalLayer::Flyout,
                Some(this.id),
                flyout_node,
            );
        }

        trigger
    }
}
