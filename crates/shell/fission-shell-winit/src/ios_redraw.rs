//! Winit delivers UIKit redraws synchronously from `drawRect:`. Asking the
//! same view to draw again before it returns can lose the invalidation.
use std::sync::{Arc, Weak};
use winit::event::{Event, WindowEvent};

/// Per-window context, independent of the shared frame-rate and coalescing gate.
pub(super) struct Redraw<W> {
    drawing: Option<Weak<W>>,
    pending: Option<Arc<()>>,
}

impl<W> Default for Redraw<W> {
    fn default() -> Self {
        Self {
            drawing: None,
            pending: None,
        }
    }
}

impl<W> Redraw<W> {
    /// Set on every callback, including those following early returns from drawing.
    pub(super) fn begin_event<T>(&mut self, window: &Arc<W>, event: &Event<T>) {
        self.drawing = matches!(
            event,
            Event::WindowEvent {
                event: WindowEvent::RedrawRequested,
                ..
            }
        )
        .then(|| Arc::downgrade(window));
    }

    fn deferred_request(&mut self, redraw: fn(&W)) -> Option<impl FnOnce() + Send + 'static>
    where
        W: Send + Sync + 'static,
    {
        let window = self.drawing.clone()?;
        // A system redraw or occlusion may beat this block to the main queue.
        // A weak ticket prevents an old block from consuming a newer request.
        let ticket = Arc::downgrade(self.pending.insert(Arc::new(())));
        Some(move || {
            if let (Some(_ticket), Some(window)) = (ticket.upgrade(), window.upgrade()) {
                redraw(&window);
            }
        })
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(target_os = "ios")]
impl Redraw<winit::window::Window> {
    pub(super) fn defer_if_drawing(&mut self) -> bool {
        let Some(redraw) = self.deferred_request(winit::window::Window::request_redraw) else {
            return false;
        };
        dispatch::Queue::main().exec_async(redraw);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrameScheduleState;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use winit::window::WindowId;

    fn draw() -> Event<()> {
        Event::WindowEvent {
            window_id: WindowId::dummy(),
            event: WindowEvent::RedrawRequested,
        }
    }

    fn request(calls: &AtomicUsize) {
        calls.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn requests_during_startup_and_later_draws_wait_for_the_main_queue() {
        let window = Arc::new(AtomicUsize::new(0));
        let mut redraw = Redraw::default();
        let mut schedule = FrameScheduleState::default();
        for frame in 0..3 {
            redraw.begin_event(&window, &draw());
            let _ = schedule.redraw_started();
            assert!(schedule.mark_redraw_scheduled());
            let queued = redraw.deferred_request(request).unwrap();
            assert_eq!(window.load(Ordering::Relaxed), frame);
            assert!(!schedule.mark_redraw_scheduled());

            redraw.begin_event(&window, &Event::<()>::AboutToWait);
            queued();
            assert_eq!(window.load(Ordering::Relaxed), frame + 1);
            assert!(!schedule.mark_redraw_scheduled());
        }
    }

    #[test]
    fn non_draw_events_do_not_delay_a_normal_request() {
        let window = Arc::new(AtomicUsize::new(0));
        let mut redraw = Redraw::default();
        assert!(redraw.deferred_request(request).is_none());
        redraw.begin_event(&window, &draw());
        redraw.begin_event(&window, &Event::UserEvent(()));
        assert!(redraw.deferred_request(request).is_none());
    }

    #[test]
    fn cancelled_work_cannot_redraw_a_new_frame_or_keep_a_window_alive() {
        let window = Arc::new(AtomicUsize::new(0));
        let mut redraw = Redraw::default();
        redraw.begin_event(&window, &draw());
        let stale = redraw.deferred_request(request).unwrap();
        redraw.cancel();
        let current = redraw.deferred_request(request).unwrap();
        stale();
        assert_eq!(window.load(Ordering::Relaxed), 0);
        current();
        assert_eq!(window.load(Ordering::Relaxed), 1);

        let closed = redraw
            .deferred_request(|_| panic!("window already closed"))
            .unwrap();
        let weak = Arc::downgrade(&window);
        drop(window);
        assert!(weak.upgrade().is_none());
        closed();
    }
}
