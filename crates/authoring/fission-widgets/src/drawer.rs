use crate::motion_support::{
    dedupe, exit_for, fade_in, presence_active, push_enter_with_exit, resolve_motion, slide_x_in,
    slide_y_in, slot_id, SLOT_BACKDROP, SLOT_FOCUS_SCOPE, SLOT_PANEL,
};
use fission_core::motion::{MotionTrack, Presence};
use fission_core::op::{BoxShadow, Color, CornerRadii};
use fission_core::ui::{Container, Positioned, SemanticsRegion, Widget, ZStack};
use fission_core::{ActionEnvelope, WidgetId};
use fission_theme::Tokens;
use serde::{Deserialize, Serialize};
use std::ops::Add;

/// The edge from which a [`Drawer`] slides out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawerSide {
    /// Anchor the panel to the left viewport edge.
    Left,
    /// Anchor the panel to the right viewport edge.
    Right,
}

impl Default for DrawerSide {
    fn default() -> Self {
        Self::Left
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Optional motion presets owned by [`Drawer`].
///
/// Drawers play their default motion unless [`Drawer::motion`] chooses another
/// preset, `Some(DrawerMotion::None)` turns it off, or the app sets
/// `Env::widget_motion` to `Off`. Presets
/// lower to native presence tracks for the stable `backdrop` and `panel` slots.
///
/// ```rust,ignore
/// let motion = Some(DrawerMotion::FromSide + DrawerMotion::Fade);
/// ```
pub enum DrawerMotion {
    /// No drawer-owned motion.
    None,
    /// Curated default: side slide plus fade.
    Default,
    /// Fade the backdrop and panel.
    Fade,
    /// Slide from the drawer's configured [`DrawerSide`].
    FromSide,
    /// Slide the panel from the left edge.
    FromLeft,
    /// Slide the panel from the right edge.
    FromRight,
    /// Slide the panel from the top edge.
    FromTop,
    /// Slide the panel from the bottom edge.
    FromBottom,
    /// Compound fade plus side slide preset.
    FadeAndSlide,
    /// Ordered composition of drawer motion atoms.
    Composition(Vec<DrawerMotion>),
    /// Caller-provided tracks for drawer stable slots.
    Custom {
        /// Optional backdrop tracks.
        backdrop: Option<Vec<MotionTrack>>,
        /// Panel enter tracks.
        panel_enter: Vec<MotionTrack>,
        /// Panel exit tracks.
        panel_exit: Vec<MotionTrack>,
        /// Whether the drawer remains rendered after exit completes.
        keep_rendered: bool,
    },
}

impl DrawerMotion {
    /// Flattens and normalizes an ordered drawer-motion composition.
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

    fn plan(&self, side: DrawerSide, width: f32) -> DrawerMotionPlan {
        let mut plan = DrawerMotionPlan::default();
        self.append_plan(side, width, &mut plan);
        plan.normalize()
    }

    fn append_plan(&self, side: DrawerSide, width: f32, plan: &mut DrawerMotionPlan) {
        match self {
            Self::Default | Self::FadeAndSlide => {
                Self::FromSide.append_plan(side, width, plan);
                Self::Fade.append_plan(side, width, plan);
            }
            Self::Fade => {
                push_enter_with_exit(
                    &mut plan.backdrop_enter,
                    &mut plan.backdrop_exit,
                    fade_in(140),
                );
                push_enter_with_exit(&mut plan.panel_enter, &mut plan.panel_exit, fade_in(140));
            }
            Self::FromSide => match side {
                DrawerSide::Left => Self::FromLeft.append_plan(side, width, plan),
                DrawerSide::Right => Self::FromRight.append_plan(side, width, plan),
            },
            Self::FromLeft => {
                push_enter_with_exit(
                    &mut plan.panel_enter,
                    &mut plan.panel_exit,
                    slide_x_in(-width, 190),
                );
            }
            Self::FromRight => {
                push_enter_with_exit(
                    &mut plan.panel_enter,
                    &mut plan.panel_exit,
                    slide_x_in(width, 190),
                );
            }
            Self::FromTop => {
                push_enter_with_exit(
                    &mut plan.panel_enter,
                    &mut plan.panel_exit,
                    slide_y_in(-320.0, 190),
                );
            }
            Self::FromBottom => {
                push_enter_with_exit(
                    &mut plan.panel_enter,
                    &mut plan.panel_exit,
                    slide_y_in(320.0, 190),
                );
            }
            Self::Composition(items) => {
                for item in items {
                    item.append_plan(side, width, plan);
                }
            }
            Self::None => {}
            Self::Custom {
                backdrop,
                panel_enter,
                panel_exit,
                keep_rendered,
            } => {
                if let Some(backdrop) = backdrop {
                    plan.backdrop_enter.extend(backdrop.clone());
                }
                plan.panel_enter.extend(panel_enter.clone());
                plan.panel_exit.extend(panel_exit.clone());
                plan.keep_rendered |= *keep_rendered;
            }
        }
    }
}

impl Add for DrawerMotion {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::compose([self, rhs])
    }
}

#[derive(Default)]
struct DrawerMotionPlan {
    backdrop_enter: Vec<MotionTrack>,
    backdrop_exit: Vec<MotionTrack>,
    panel_enter: Vec<MotionTrack>,
    panel_exit: Vec<MotionTrack>,
    keep_rendered: bool,
}

impl DrawerMotionPlan {
    fn normalize(mut self) -> Self {
        if self.backdrop_exit.is_empty() {
            self.backdrop_exit = exit_for(&self.backdrop_enter);
        }
        if self.panel_exit.is_empty() {
            self.panel_exit = exit_for(&self.panel_enter);
        }
        self.backdrop_enter = dedupe(self.backdrop_enter);
        self.backdrop_exit = dedupe(self.backdrop_exit);
        self.panel_enter = dedupe(self.panel_enter);
        self.panel_exit = dedupe(self.panel_exit);
        self
    }
}

/// A slide-out panel from the left or right edge of the screen.
///
/// When `is_open` is `true`, the drawer renders as a portal overlay with a
/// semi-transparent backdrop and a fixed-width panel positioned against the
/// specified `side`. Tapping the backdrop dispatches `on_dismiss`.
/// Use [`Drawer::inline`] instead to put a non-modal panel beside other content.
///
/// # Fields
///
/// * `side` - `Left` or `Right` edge.
/// * `width` - Panel width in logical pixels (default 300).
/// * `is_open` - Controls visibility.
/// * `on_dismiss` - Action dispatched when the backdrop is tapped.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drawer {
    /// Stable identity used for portal registration and motion slots, or for
    /// the in-flow panel when using [`Drawer::inline`].
    pub id: WidgetId,
    /// Viewport edge from which the panel appears.
    pub side: DrawerSide,
    /// Controlled visibility state.
    pub is_open: bool,
    /// Action dispatched when the backdrop requests dismissal.
    pub on_dismiss: Option<ActionEnvelope>,
    /// Stable identifier exposed on the generated dismissal backdrop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismiss_semantics_identifier: Option<String>,
    /// Panel contents.
    pub content: Widget,
    /// Preferred logical panel width, clamped to the viewport.
    pub width: Option<f32>,
    /// Drawer motion. `None` plays the default motion unless the app turns widget motion off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<DrawerMotion>,
}

impl Default for Drawer {
    fn default() -> Self {
        Self {
            id: WidgetId::from_u128(0),
            side: DrawerSide::default(),
            is_open: false,
            on_dismiss: None,
            dismiss_semantics_identifier: None,
            content: fission_core::ui::widgets::Spacer::default().into(),
            width: None,
            motion: None,
        }
    }
}

impl Drawer {
    /// Renders the panel as part of the parent layout, without a scrim or a
    /// focus barrier. Put it before or after its sibling in a row to choose
    /// its placement. `side` determines which edge of the panel is rounded.
    ///
    /// Closing removes the panel from the parent's flow. Dismissal and
    /// visibility are controlled by the app; the modal portal's
    /// `on_dismiss`, `dismiss_semantics_identifier` and `motion` are not used.
    pub fn inline(self) -> Widget {
        let id = (self.id != WidgetId::from_u128(0))
            .then_some(self.id)
            .or_else(fission_core::build::current_widget_id);
        if !self.is_open {
            // Keep a stable widget identity with no content, hit area or
            // place in the row. A zero-width *flow* item still adds a gap.
            return Positioned {
                id,
                width: Some(0.0),
                height: Some(0.0),
                ..Default::default()
            }
            .into();
        }

        let (_, view) = fission_core::build::current::<()>();
        Container {
            id,
            ..drawer_panel(
                self.content,
                self.side,
                self.width.unwrap_or(300.0),
                &view.env().theme.tokens,
            )
        }
        .into()
    }
}

fn drawer_panel(content: Widget, side: DrawerSide, width: f32, tokens: &Tokens) -> Container {
    // Round the edge that faces the rest of the app, not the docked side.
    let panel_radii = match side {
        DrawerSide::Left => CornerRadii::right(tokens.radii.large),
        DrawerSide::Right => CornerRadii::left(tokens.radii.large),
    };
    Container::new(content)
        .bg(tokens.colors.surface)
        .border_radii(panel_radii)
        .width(width)
        .shadow(tokens.elevations.level3.unwrap_or(BoxShadow {
            spread_radius: 0.0,
            inset: false,
            color: Color {
                r: 0,
                g: 0,
                b: 0,
                a: 60,
            },
            blur_radius: 16.0,
            offset: (0.0, 0.0),
        }))
        .padding_all(0.0)
}

impl From<Drawer> for Widget {
    fn from(component: Drawer) -> Self {
        let (ctx, view) = fission_core::build::current::<()>();
        let mut component = component;
        if let Some(id) = fission_core::build::current_widget_id() {
            component.id = id;
        }
        let this = &component;

        let tokens = &view.env().theme.tokens;
        let viewport = view.viewport_size();
        let max_panel_width = if viewport.width.is_finite() && viewport.width > 0.0 {
            (viewport.width - 24.0).max(180.0)
        } else {
            this.width.unwrap_or(300.0)
        };
        let width = this.width.unwrap_or(300.0).min(max_panel_width);
        let motion = resolve_motion(
            &this.motion,
            DrawerMotion::Default,
            DrawerMotion::None,
            view.env(),
        );
        if !this.is_open && !(motion.is_some() && presence_active(slot_id(this.id, SLOT_PANEL))) {
            return fission_core::ui::widgets::Spacer::default().into();
        }
        let motion_plan = motion.as_ref().map(|motion| motion.plan(this.side, width));

        // Dismissal belongs only to the logical open state. The visual scrim
        // may remain mounted for exit motion, but it must stop owning input on
        // the first closing build.
        let backdrop_visual: Widget = Container::new(fission_core::ui::widgets::Spacer::default())
            // The scrim tints the app behind the panel, so it has to come from
            // the design system rather than assuming a black backdrop.
            .bg(tokens.colors.on_background.with_alpha(128))
            .flex_grow(1.0)
            .into();
        let mut backdrop: Widget = if this.is_open {
            let mut semantics = SemanticsRegion::new(backdrop_visual)
                .focusable(false)
                .sequential_focusable(false);
            semantics.identifier = this.dismiss_semantics_identifier.clone();
            if let Some(on_dismiss) = this.on_dismiss.clone() {
                semantics = semantics.default_action(on_dismiss);
            }
            semantics.into()
        } else {
            backdrop_visual
        };
        if let Some(plan) = &motion_plan {
            backdrop = Presence {
                id: slot_id(this.id, SLOT_BACKDROP),
                visible: this.is_open,
                enter: plan.backdrop_enter.clone(),
                exit: plan.backdrop_exit.clone(),
                keep_rendered: plan.keep_rendered,
                child: backdrop,
                ..Default::default()
            }
            .into();
        }

        let panel_surface = drawer_panel(this.content.clone(), this.side, width, tokens);
        let mut panel_semantics = fission_core::ui::SemanticsRegion::new(panel_surface)
            .role(fission_ir::Role::Dialog)
            .modal(true)
            // The panel itself is the focus fallback for a static drawer, but
            // does not become an extra Tab stop when it contains controls.
            .focusable(true)
            .sequential_focusable(false);
        if this.is_open {
            if let Some(on_dismiss) = this.on_dismiss.clone() {
                panel_semantics = panel_semantics.dismiss_action(on_dismiss);
            }
        }
        let mut content_node: Widget = panel_semantics.into();
        if let Some(plan) = &motion_plan {
            content_node = Presence {
                id: slot_id(this.id, SLOT_PANEL),
                visible: this.is_open,
                enter: plan.panel_enter.clone(),
                exit: plan.panel_exit.clone(),
                keep_rendered: plan.keep_rendered,
                child: content_node,
                ..Default::default()
            }
            .into();
        }

        let positioned_content: Widget = match this.side {
            DrawerSide::Left => fission_core::ui::Positioned {
                left: Some(0.0),
                top: Some(0.0),
                bottom: Some(0.0),
                right: None,
                width: Some(width),
                child: Some(content_node),
                ..Default::default()
            },
            DrawerSide::Right => fission_core::ui::Positioned {
                right: Some(0.0),
                top: Some(0.0),
                bottom: Some(0.0),
                left: None,
                width: Some(width),
                child: Some(content_node),
                ..Default::default()
            },
        }
        .into();

        // The scrim dismisses pointer input but is not part of the panel's
        // keyboard traversal order. Scope focus to panel contents only.
        let panel_layer = if this.is_open {
            fission_core::ui::widgets::FocusScope {
                id: Some(slot_id(this.id, SLOT_FOCUS_SCOPE)),
                is_barrier: true,
                children: vec![positioned_content],
            }
            .into()
        } else {
            positioned_content
        };

        let root = ZStack {
            children: vec![
                fission_core::ui::Positioned {
                    left: Some(0.0),
                    right: Some(0.0),
                    top: Some(0.0),
                    bottom: Some(0.0),
                    child: Some(backdrop),
                    ..Default::default()
                }
                .into(),
                panel_layer,
            ],
            id: None,
        }
        .into();

        let overlay_root = fission_core::ui::Positioned {
            left: Some(0.0),
            right: Some(0.0),
            top: Some(0.0),
            bottom: Some(0.0),
            child: Some(root),
            ..Default::default()
        }
        .into();
        ctx.register_portal_with_layer(
            fission_core::PortalLayer::Modal,
            Some(this.id),
            overlay_root,
        );

        fission_core::ui::widgets::Spacer::default().into()
    }
}
