//! Android-only state shared between the Winit thread and the Java UI thread.

use fission_render::LayoutRect;
use winit::event::ImeTextState;

#[cfg(target_os = "android")]
mod host;
#[cfg(target_os = "android")]
pub(super) use host::AndroidTextHost;

/// GameTextInput restarts the IME when the application sets its state. Don't
/// echo an accepted platform edit or resubmit the same state on every layout.
#[derive(Default)]
pub(super) struct EditingState(Option<ImeTextState>);

impl EditingState {
    pub(super) fn observe(&mut self, value: &ImeTextState) {
        self.0 = Some(value.clone());
    }

    pub(super) fn should_publish(&mut self, value: &ImeTextState) -> bool {
        if self.0.as_ref() == Some(value) {
            return false;
        }
        self.observe(value);
        true
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }
}

/// Coordinates in physical pixels local to the GameActivity surface.
/// The Java view's matrix supplies the separate local-to-screen transform.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Marker {
    horizontal: f32,
    top: f32,
    bottom: f32,
}

impl Marker {
    fn new(rect: LayoutRect, scale: f32) -> Option<Self> {
        let horizontal = rect.x() * scale;
        let top = rect.y() * scale;
        let bottom = (rect.y() + rect.height()) * scale;
        (scale > 0.0
            && horizontal.is_finite()
            && top.is_finite()
            && bottom.is_finite()
            && bottom > top)
            .then_some(Self {
                horizontal,
                top,
                bottom,
            })
    }
}

/// One queued Java callback per burst. Some(empty) explicitly clears autofill;
/// None leaves the current configuration alone.
#[derive(Default)]
struct Pending {
    hints: Option<Vec<String>>,
    marker: Option<Marker>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.hints.is_none() && self.marker.is_none()
    }

    fn configure(&mut self, hints: &[String], allowed: bool) {
        if !allowed {
            self.marker = None;
        }
        self.hints = Some(if allowed { hints.to_vec() } else { Vec::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_is_view_local_and_scaled_exactly_once() {
        let rect = LayoutRect::new(12.5, 6.0, 2.0, 18.0);
        assert_eq!(
            Marker::new(rect, 2.5),
            Some(Marker {
                horizontal: 31.25,
                top: 15.0,
                bottom: 60.0
            })
        );
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MAX] {
            assert!(Marker::new(rect, scale).is_none());
        }
        for height in [-1.0, 0.0, f32::NAN] {
            assert!(Marker::new(LayoutRect::new(0.0, 2.0, 2.0, height), 2.0).is_none());
        }
    }

    #[test]
    fn blur_cancels_the_queued_marker_but_still_clears_the_previous_hint() {
        let mut pending = Pending::default();
        assert!(pending.is_empty());
        pending.configure(&["name".into()], true);
        pending.marker = Marker::new(LayoutRect::new(10.0, 20.0, 2.0, 18.0), 2.0);
        assert!(pending.marker.is_some());
        pending.configure(&["name".into()], false);
        assert!(!pending.is_empty());
        assert_eq!(pending.hints, Some(Vec::new()));
        assert_eq!(pending.marker, None);
        let _ = std::mem::take(&mut pending);
        assert!(pending.is_empty());
    }

    #[test]
    fn keyboard_state_is_not_echoed_and_app_corrections_are_not_lost() {
        let mut editing = EditingState::default();
        let mut value = ImeTextState {
            text: "a💚".to_string(),
            selection_start: 3,
            selection_end: 3,
            composing: Some((1, 3)),
        };
        editing.observe(&value);
        assert!(!editing.should_publish(&value));
        value.composing = None;
        assert!(editing.should_publish(&value));
        value.selection_end = 1;
        assert!(editing.should_publish(&value));
        value.text = "A💚".to_string();
        assert!(editing.should_publish(&value));
        assert!(!editing.should_publish(&value));
        editing.clear();
        assert!(
            editing.should_publish(&value),
            "a new editor needs its initial value"
        );
    }
}
