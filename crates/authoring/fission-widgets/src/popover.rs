use crate::motion_support::{
    dedupe, exit_for, fade_in, presence_active, push_enter_with_exit, resolve_motion, scale_in,
    slot_id, SLOT_SURFACE,
};
use crate::FlyoutOptions;
use fission_core::motion::{MotionTrack, Presence};
use fission_core::op::Color;
use fission_core::ui::{Composite, Container, SemanticsRegion, Widget};
use fission_core::{ActionEnvelope, WidgetId, WidgetIdExt};
use serde::{Deserialize, Serialize};
use std::ops::Add;

const IMPLICIT_POPOVER_ID_SALT: u32 = 0x5070_6F76;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Optional motion presets owned by [`Popover`].
///
/// Popovers render statically unless [`Popover::motion`] is set. Presets lower
/// to presence tracks for the stable `surface` slot; placement remains normal
/// popover layout behavior.
///
/// ```rust,ignore
/// let motion = Some(PopoverMotion::Fade + PopoverMotion::Scale);
/// ```
pub enum PopoverMotion {
    /// No popover-owned motion.
    None,
    /// Curated default popover motion.
    Default,
    /// Fade the popover surface.
    Fade,
    /// Scale the popover surface.
    Scale,
    /// Scale from the resolved placement origin where shells support it.
    OriginAwareScale,
    /// Ordered composition of popover motion atoms.
    Composition(Vec<PopoverMotion>),
    /// Caller-provided surface tracks.
    Custom {
        /// Surface enter tracks.
        surface_enter: Vec<MotionTrack>,
        /// Surface exit tracks.
        surface_exit: Vec<MotionTrack>,
        /// Whether the popover remains rendered after exit completes.
        keep_rendered: bool,
    },
}

impl PopoverMotion {
    /// Flattens and normalizes an ordered popover-motion composition.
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

    fn plan(&self) -> PopoverMotionPlan {
        let mut plan = PopoverMotionPlan::default();
        self.append_plan(&mut plan);
        plan.normalize()
    }

    fn append_plan(&self, plan: &mut PopoverMotionPlan) {
        match self {
            Self::Default => {
                Self::Fade.append_plan(plan);
                Self::Scale.append_plan(plan);
            }
            Self::Fade => push_enter_with_exit(&mut plan.enter, &mut plan.exit, fade_in(110)),
            Self::Scale | Self::OriginAwareScale => {
                push_enter_with_exit(&mut plan.enter, &mut plan.exit, scale_in(0.96, 130));
            }
            Self::Composition(items) => {
                for item in items {
                    item.append_plan(plan);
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

impl Add for PopoverMotion {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::compose([self, rhs])
    }
}

#[derive(Default)]
struct PopoverMotionPlan {
    enter: Vec<MotionTrack>,
    exit: Vec<MotionTrack>,
    keep_rendered: bool,
}

impl PopoverMotionPlan {
    fn normalize(mut self) -> Self {
        if self.exit.is_empty() {
            self.exit = exit_for(&self.enter);
        }
        self.enter = dedupe(self.enter);
        self.exit = dedupe(self.exit);
        self
    }
}

/// An anchor-relative popup that renders content positioned next to a trigger widget.
///
/// The trigger widget is rendered inline in the normal layout tree. When `is_open`
/// is `true`, the `content` is placed into a flyout portal positioned relative to
/// the trigger's computed rect. An optional transparent backdrop handles dismiss
/// via `on_close` while the popover is open.
///
/// # Fields
///
/// * `id` - Stable widget identity for the portal system.
/// * `is_open` - Controls visibility of the popup content.
/// * `on_close` - Action dispatched when the open popover's dismissal backdrop is tapped.
/// * `trigger` - The actionable inline widget that owns opening and closing the popover.
/// * `content` - The popup content rendered in the flyout layer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Popover {
    /// Stable identity used to derive the anchor and portal motion slots.
    pub id: WidgetId,
    /// Controlled popup visibility.
    pub is_open: bool,
    /// Optional action dispatched by backdrop dismissal while open.
    pub on_close: Option<ActionEnvelope>,

    /// Inline anchor and sole activation owner.
    ///
    /// Supply a semantic control such as `Button` or `Pressable` with its own
    /// action. Popover does not inspect, wrap, replace, or duplicate trigger
    /// actions.
    pub trigger: Widget,
    /// Content rendered in the flyout layer while open or retained by motion.
    pub content: Widget,
    /// Popover motion. `None` plays the default motion unless the app turns widget motion off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<PopoverMotion>,
}

impl Default for Popover {
    fn default() -> Self {
        Self {
            id: WidgetId::from_u128(0),
            is_open: false,
            on_close: None,
            trigger: fission_core::ui::widgets::Spacer::default().into(),
            content: fission_core::ui::widgets::Spacer::default().into(),
            motion: None,
        }
    }
}

/// A popover whose dismissal backdrop lets pointer input reach extra anchors.
#[derive(Clone, Debug)]
pub struct PopoverWithAdditionalAnchors {
    popover: Popover,
    anchors: Vec<WidgetId>,
}

impl Popover {
    /// Keeps the listed sibling controls interactive while this popover is
    /// open. Give each sibling a stable `WidgetId` and keep its action on that
    /// control; a tap passes through the backdrop and does not also dismiss it.
    pub fn with_additional_anchors(
        self,
        anchors: impl IntoIterator<Item = WidgetId>,
    ) -> PopoverWithAdditionalAnchors {
        PopoverWithAdditionalAnchors {
            popover: self,
            anchors: anchors.into_iter().collect(),
        }
    }
}

impl From<Popover> for Widget {
    fn from(component: Popover) -> Self {
        popover_with_options(component, FlyoutOptions::default())
    }
}

impl From<PopoverWithAdditionalAnchors> for Widget {
    fn from(component: PopoverWithAdditionalAnchors) -> Self {
        popover_with_passthrough_anchors(
            component.popover,
            FlyoutOptions::default(),
            component.anchors,
        )
    }
}

pub(crate) fn popover_with_options(component: Popover, flyout_options: FlyoutOptions) -> Widget {
    popover_with_passthrough_anchors(component, flyout_options, Vec::new())
}

fn popover_with_passthrough_anchors(
    mut component: Popover,
    flyout_options: FlyoutOptions,
    additional_anchors: Vec<WidgetId>,
) -> Widget {
    let (ctx, view) = fission_core::build::current::<()>();
    if component.id.as_u128() == 0 {
        component.id = fission_core::build::converting_widget_id::<Popover>()
            .or_else(fission_core::build::converting_widget_id::<PopoverWithAdditionalAnchors>)
            .or_else(|| fission_core::build::next_implicit_widget_id(IMPLICIT_POPOVER_ID_SALT))
            .unwrap_or(component.id);
    }
    let this = &component;

    // Derive stable anchor ID
    let anchor_id = WidgetId::derived(this.id.as_u128(), &[0]);
    let mut passthrough_anchors = vec![anchor_id];
    for anchor in additional_anchors {
        if !passthrough_anchors.contains(&anchor) {
            passthrough_anchors.push(anchor);
        }
    }

    // The anchor may be stretched by its parent; the trigger keeps its own size at the start of
    // it instead of being stretched or centred.
    let trigger_wrapper = Container::new(this.trigger.clone())
        .align_child(fission_ir::op::BoxAlignment::Start)
        .flex_shrink(0.0)
        .id(anchor_id);

    let motion = resolve_motion(
        &this.motion,
        PopoverMotion::Default,
        PopoverMotion::None,
        view.env(),
    );
    if this.is_open || (motion.is_some() && presence_active(slot_id(this.id, SLOT_SURFACE))) {
        let mut content_node = this.content.clone();
        if let Some(motion) = &motion {
            let plan = motion.plan();
            content_node = Presence {
                id: slot_id(this.id, SLOT_SURFACE),
                visible: this.is_open,
                enter: plan.enter,
                exit: plan.exit,
                keep_rendered: plan.keep_rendered,
                child: content_node,
                ..Default::default()
            }
            .into();
        }
        let flyout_node = crate::flyout_with_options(anchor_id, content_node, flyout_options);
        // Presence may retain the flyout surface for its exit animation,
        // but dismissal belongs only to the open interaction state. An
        // exiting or otherwise hidden popover must not block content
        // beneath it or dispatch `on_close` again.
        if let (true, Some(on_close)) = (this.is_open, this.on_close.clone()) {
            let backdrop: Widget = SemanticsRegion {
                actions: fission_ir::ActionSet {
                    entries: [
                        fission_ir::ActionTrigger::Default,
                        fission_ir::ActionTrigger::Dismiss,
                    ]
                    .into_iter()
                    .map(|trigger| fission_ir::ActionEntry {
                        trigger,
                        action_id: on_close.id.as_u128(),
                        payload_data: Some(on_close.payload.clone()),
                    })
                    .collect(),
                },
                focusable: Some(false),
                sequential_focusable: false,
                pointer_passthrough: passthrough_anchors,
                child: Some(
                    Container::new(fission_core::ui::widgets::Spacer::default())
                        .bg(Color {
                            r: 0,
                            g: 0,
                            b: 0,
                            a: 0,
                        })
                        .into(),
                ),
                ..Default::default()
            }
            .into();

            // Render the backdrop below the anchored flyout.
            // Backdrop is ZStack layer 0. Flyout layer 1.
            use fission_core::ui::ZStack;

            let overlay = ZStack {
                children: vec![
                    fission_core::ui::Positioned {
                        left: Some(0.0),
                        top: Some(0.0),
                        right: Some(0.0),
                        bottom: Some(0.0),
                        child: Some(backdrop),
                        ..Default::default()
                    }
                    .into(),
                    flyout_node,
                ],
                ..Default::default()
            }
            .into();

            ctx.register_anchored_portal(
                fission_core::PortalLayer::Flyout,
                Some(this.id),
                anchor_id,
                overlay,
            );
        } else {
            ctx.register_anchored_portal(
                fission_core::PortalLayer::Flyout,
                Some(this.id),
                anchor_id,
                flyout_node,
            );
        }
    }

    // WidgetIdExt assigns the owning control's ID to the returned root. Keep
    // the anchor on its child even when the popup has a separate explicit ID.
    if fission_core::build::current_widget_id().is_some() {
        Composite::new(trigger_wrapper).into()
    } else {
        trigger_wrapper
    }
}
