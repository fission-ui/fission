//! Touch selection belongs to a single focused input, not to the app-wide tap target.

use super::{ControllerContext, DragStartBehavior, Semantics, TextInputController, WidgetId};
use crate::event::{PointerId, PointerKind};
use crate::input::selectable_text::{
    SelectableTextController, LONG_PRESS_INTERVAL_MS, MULTI_CLICK_INTERVAL_MS,
};
use crate::time::CurrentTime;
use fission_layout::LayoutPoint;

const TOUCH_SLOP: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TextTouch {
    kind: PointerKind,
    origin: LayoutPoint,
    at: CurrentTime,
    phase: Phase,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Press { pointer: PointerId, repeated: bool },
    Held(PointerId),
    Drag(PointerId),
    Tap,
}

impl TextTouch {
    pub(super) fn begin(
        ctx: &mut ControllerContext,
        previous: Option<Self>,
        pointer: PointerId,
        kind: PointerKind,
        point: LayoutPoint,
    ) -> bool {
        // A second finger down without a completed tap is not a double tap.
        // Sequential contacts need not have the same platform pointer id.
        let repeated = previous.is_some_and(|tap| {
            matches!(tap.phase, Phase::Tap)
                && tap.kind == kind
                && ctx.current_time.saturating_sub(tap.at) <= MULTI_CLICK_INTERVAL_MS
                && tap.near(point)
        });
        ctx.interaction.text_touch = Some(Self {
            kind,
            origin: point,
            at: ctx.current_time,
            phase: Phase::Press { pointer, repeated },
        });
        repeated
    }

    fn near(&self, point: LayoutPoint) -> bool {
        SelectableTextController::distance(self.origin, point) <= TOUCH_SLOP
    }

    pub(in crate::input) fn owns(&self, id: PointerId) -> bool {
        match self.phase {
            Phase::Press { pointer, .. } | Phase::Held(pointer) | Phase::Drag(pointer) => {
                pointer == id
            }
            Phase::Tap => false,
        }
    }

    pub(super) fn drag(
        &mut self,
        id: PointerId,
        point: LayoutPoint,
        behavior: DragStartBehavior,
    ) -> bool {
        if !self.owns(id) {
            return false;
        }
        if matches!(self.phase, Phase::Drag(_)) {
            return true;
        }
        if behavior == DragStartBehavior::Start && self.near(point) {
            return false;
        }
        // Returning to the original point must not turn a drag into a hold.
        self.phase = Phase::Drag(id);
        true
    }
}

impl TextInputController {
    /// The frame scheduler can signal a hold before the finger lifts. Keep
    /// release handling as a fallback for hosts dispatching raw contacts only.
    pub(super) fn hold_touch(ctx: &mut ControllerContext, point: LayoutPoint) -> bool {
        let Some(mut touch) = ctx.interaction.text_touch else {
            return false;
        };
        let Phase::Press { pointer, repeated } = touch.phase else {
            return false;
        };
        let Some(id) = ctx.interaction.focused else {
            return false;
        };
        let Some(sem) = Self::text_input_semantics(ctx, id) else {
            return false;
        };
        if !touch.near(point) {
            return false;
        }
        touch.phase = Phase::Held(pointer);
        ctx.interaction.text_touch = Some(touch);
        ctx.gesture.long_press_dispatched = true;
        if !repeated {
            Self::select_held_word(ctx, id, &sem);
        }
        Self::sync_text_input_affordances(
            ctx,
            id,
            &sem,
            sem.value.as_deref().unwrap_or_default(),
            true,
            None,
        );
        true
    }

    /// Return whether this contact explicitly requested the selection toolbar.
    /// Selection from focus (e.g. select-all-on-focus) is not a gesture.
    pub(super) fn finish_touch(
        ctx: &mut ControllerContext,
        id: WidgetId,
        sem: &Semantics,
        pointer: PointerId,
        point: LayoutPoint,
    ) -> bool {
        let Some(mut touch) = ctx.interaction.text_touch.filter(|t| t.owns(pointer)) else {
            return ctx
                .text_edit
                .get(id)
                .is_some_and(|state| state.affordances.active_handle.is_some());
        };
        ctx.interaction.text_touch = None;
        if matches!(touch.phase, Phase::Held(_)) {
            return true;
        }
        let Phase::Press { repeated, .. } = touch.phase else {
            return ctx
                .text_edit
                .get(id)
                .is_some_and(|state| state.caret != state.anchor);
        };
        if !touch.near(point) {
            return false;
        }
        if repeated {
            return true;
        }
        if ctx.current_time.saturating_sub(touch.at) < LONG_PRESS_INTERVAL_MS {
            touch.phase = Phase::Tap;
            touch.at = ctx.current_time;
            ctx.interaction.text_touch = Some(touch);
            return false;
        }

        Self::select_held_word(ctx, id, sem);
        true // Offer Paste even in an empty field.
    }

    fn select_held_word(ctx: &mut ControllerContext, id: WidgetId, sem: &Semantics) {
        let state = ctx.text_edit.get_mut_or_default(id);
        let previous = (state.anchor, state.caret);
        Self::select_touch_word(state, sem);
        let (start, end) = (state.anchor, state.caret);
        if previous != (start, end) {
            Self::dispatch_cursor_change(ctx, sem, id, end, start);
        }
    }

    pub(super) fn select_touch_word(state: &mut crate::env::TextEditState, sem: &Semantics) {
        // Never reveal word boundaries in a password or interpret a composing
        // caret as an offset into the committed text.
        if !sem.masked && state.preedit.is_none() && state.platform_composing.is_none() {
            (state.anchor, state.caret) =
                SelectableTextController::word_range(&state.committed_text(), state.caret);
        }
    }

    pub(in crate::input) fn cancel_touch(ctx: &mut ControllerContext, pointer: PointerId) -> bool {
        let Some(id) = ctx.interaction.focused else {
            return false;
        };
        let owns_touch = ctx.interaction.text_touch.is_some_and(|t| t.owns(pointer));
        let dragging_handle = ctx
            .text_edit
            .get(id)
            .is_some_and(|state| state.affordances.active_handle.is_some());
        if !owns_touch && !dragging_handle {
            return false;
        }
        ctx.interaction.text_touch = None;
        ctx.interaction.set_pressed(id, false);
        Self::clear_text_input_affordances(ctx, id);
        true
    }
}
