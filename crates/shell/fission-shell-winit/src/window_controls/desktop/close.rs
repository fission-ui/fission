//! Native close decisions are confined to the event loop. They never hold a
//! tray/command lock across app code or keep a window's runtime alive.
use fission_core::{
    WindowCloseRequestDecision as Decision, WindowCloseRequestSource as Source,
    WindowCloseRequested as Request, WindowControlError,
};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Queued(Request),
    Delivered(Request),
    ApprovedQuit,
}

type Slot = Cell<State>;

/// One group per event loop. Only opt-in runtimes participate in tray Quit.
/// A weak registration expires together with its window context.
#[derive(Clone, Default)]
pub(crate) struct CloseGroup(Rc<RefCell<Vec<Weak<Slot>>>>);

pub(crate) struct CloseRequests {
    group: CloseGroup,
    slot: Option<Rc<Slot>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CloseEffect {
    #[default]
    None,
    /// App-initiated Close, subject to the normal hide-to-tray policy.
    Normal,
    /// The app has confirmed a pending native window close.
    Confirmed,
    /// Another window must be consulted. Wake the loop, don't tear down.
    NextWindow,
    ExitApplication,
}

impl CloseGroup {
    pub(crate) fn register(&self, enabled: bool) -> CloseRequests {
        let slot = enabled.then(|| {
            let slot = Rc::new(Slot::default());
            let mut windows = self.0.borrow_mut();
            windows.retain(|entry| entry.strong_count() != 0);
            windows.push(Rc::downgrade(&slot));
            slot
        });
        CloseRequests {
            group: self.clone(),
            slot,
        }
    }

    fn any(&self, check: impl Fn(State) -> bool) -> bool {
        self.0
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .any(|s| check(s.get()))
    }

    fn quitting(&self) -> bool {
        self.any(|state| match state {
            State::ApprovedQuit => true,
            State::Queued(r) | State::Delivered(r) => r.source == Source::TrayQuit,
            State::Idle => false,
        })
    }

    fn cancel_quit(&self) {
        for window in self.0.borrow().iter().filter_map(Weak::upgrade) {
            window.set(State::Idle);
        }
    }

    /// Ask one window at a time. No other window has an outstanding prompt
    /// to dismiss if the user cancels. Newly opened windows join the vote.
    fn next_window(&self) -> CloseEffect {
        for window in self.0.borrow().iter().filter_map(Weak::upgrade) {
            if window.get() == State::Idle {
                window.set(State::Queued(request(Source::TrayQuit)));
                return CloseEffect::NextWindow;
            }
        }
        CloseEffect::ExitApplication
    }
}

fn request(source: Source) -> Request {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    Request {
        request_id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        source,
    }
}

impl CloseRequests {
    /// Returns true if this window takes ownership of native close, including
    /// repeated clicks while it already has a prompt or a save in progress.
    pub(crate) fn request_close(&self) -> bool {
        let Some(slot) = &self.slot else {
            return false;
        };
        if slot.get() == State::Idle && !self.group.quitting() {
            slot.set(State::Queued(request(Source::TitleBar)));
        }
        true
    }

    #[cfg(any(feature = "tray", test))]
    pub(crate) fn request_quit(&self) -> CloseEffect {
        if self.group.any(|s| s != State::Idle) {
            // Do not change the meaning of an existing document-close prompt.
            return CloseEffect::None;
        }
        self.group.next_window()
    }

    pub(super) fn take_request(&self) -> Option<Request> {
        let slot = self.slot.as_ref()?;
        let State::Queued(request) = slot.get() else {
            return None;
        };
        slot.set(State::Delivered(request));
        Some(request)
    }

    /// Called once per window on AboutToWait, after native menu handling.
    /// No tray, request group, or command lock may be held across dispatch.
    pub(crate) fn dispatch_pending(
        &self,
        runtime: &mut fission_core::Runtime,
        show_quit_prompt: impl FnOnce(),
    ) -> bool {
        let Some(request) = self.take_request() else {
            return false;
        };
        if request.source == Source::TrayQuit {
            show_quit_prompt();
        }
        if let Err(error) = runtime.dispatch(request.into(), fission_ir::WidgetId::from_u128(0)) {
            // A failed callback is not permission to discard unsaved data.
            let _ = self.resolve(request.request_id, Decision::Cancel);
            eprintln!("native close request failed: {error}");
            return false;
        }
        true
    }

    pub(super) fn explicit_close(&self) -> Result<CloseEffect, WindowControlError> {
        match self.slot.as_ref().map(|slot| slot.get()) {
            Some(State::Delivered(r)) => self.resolve(r.request_id, Decision::Accept),
            Some(State::Idle) if !self.group.quitting() => Ok(CloseEffect::Normal),
            None => Ok(CloseEffect::Normal),
            _ => Err(WindowControlError::Unavailable),
        }
    }

    pub(crate) fn resolve(
        &self,
        id: u64,
        decision: Decision,
    ) -> Result<CloseEffect, WindowControlError> {
        let slot = self
            .slot
            .as_ref()
            .ok_or(WindowControlError::UnknownCloseRequest)?;
        let State::Delivered(r) = slot.get() else {
            return Err(WindowControlError::UnknownCloseRequest);
        };
        if r.request_id != id {
            return Err(WindowControlError::UnknownCloseRequest);
        }
        slot.set(State::Idle);
        match (decision, r.source) {
            (Decision::Accept, Source::TitleBar) => Ok(CloseEffect::Confirmed),
            (Decision::Accept, Source::TrayQuit) => {
                slot.set(State::ApprovedQuit);
                Ok(self.group.next_window())
            }
            (Decision::Cancel, source) => {
                if source == Source::TrayQuit {
                    self.group.cancel_quit();
                }
                Ok(CloseEffect::None)
            }
        }
    }
}
impl Drop for CloseRequests {
    fn drop(&mut self) {
        if let Some(State::Queued(r) | State::Delivered(r)) = self.slot.as_ref().map(|s| s.get()) {
            // If the pending context disappears outside the decision path,
            // do not strand other windows in ApprovedQuit.
            if r.source == Source::TrayQuit {
                self.group.cancel_quit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_gets_a_reducer_call_and_failed_save_keeps_it_open() {
        use fission_core::{
            registry::Handler, ActionRegistry, GlobalState, ReducerContext, Runtime,
        };
        #[derive(Debug, Default)]
        struct Notes(Vec<Request>);
        impl GlobalState for Notes {}
        fn prompt(state: &mut Notes, request: Request, _: &mut ReducerContext<Notes>) {
            state.0.push(request);
        }
        let mut runtime = Runtime::default();
        runtime
            .add_global_state(Box::new(Notes::default()))
            .unwrap();
        let mut registry = ActionRegistry::<Notes>::new();
        registry.register(prompt as Handler<Notes, Request>);
        runtime.absorb_persistent_registry(registry);
        let windows = CloseGroup::default();
        let owner = windows.register(true);
        let other = windows.register(true);
        assert!(owner.request_close());
        let title_bar = || panic!("a title bar close is not a tray prompt");
        assert!(!other.dispatch_pending(&mut runtime, title_bar));
        assert!(owner.dispatch_pending(&mut runtime, title_bar));
        assert!(owner.request_close());
        assert!(!owner.dispatch_pending(&mut runtime, title_bar));
        let [first] = runtime.get_global_state::<Notes>().unwrap().0.as_slice() else {
            panic!("expected exactly one close request");
        };
        // A failed Save resolves as Cancel. A later successful Save must
        // resolve a fresh request, not the failed operation's callback.
        let id = first.request_id;
        assert_eq!(owner.resolve(id, Decision::Cancel), Ok(CloseEffect::None));
        assert!(owner.request_close());
        assert!(owner.dispatch_pending(&mut runtime, title_bar));
        let next = runtime.get_global_state::<Notes>().unwrap().0[1];
        assert_ne!(id, next.request_id);
        assert_eq!(
            owner.resolve(next.request_id, Decision::Accept),
            Ok(CloseEffect::Confirmed)
        );
    }

    #[test]
    fn losing_the_window_with_an_active_prompt_releases_previous_votes() {
        let group = CloseGroup::default();
        let first = group.register(true);
        let last = group.register(true);
        assert_eq!(first.request_quit(), CloseEffect::NextWindow);
        first.take_request().unwrap();
        assert_eq!(first.explicit_close(), Ok(CloseEffect::NextWindow));
        last.take_request().unwrap();
        drop(last);
        assert!(first.request_close());
        assert_eq!(first.take_request().unwrap().source, Source::TitleBar);
    }

    #[test]
    fn legacy_apps_keep_their_close_policy_and_can_quit_immediately() {
        let app = CloseGroup::default().register(false);
        assert!(!app.request_close());
        assert_eq!(app.take_request(), None);
        assert_eq!(app.explicit_close(), Ok(CloseEffect::Normal));
        assert_eq!(app.request_quit(), CloseEffect::ExitApplication);
    }

    #[test]
    fn title_bar_close_is_deferred_and_only_its_owner_can_resolve_it() {
        let group = CloseGroup::default();
        let first = group.register(true);
        let another = group.register(true);
        assert!(first.request_close());
        assert!(first.request_close());
        let request = first.take_request().unwrap();
        assert_eq!(request.source, Source::TitleBar);
        assert!(first.request_close());
        assert_eq!(first.take_request(), None);
        // A tray click must not upgrade a window confirmation to a global one.
        assert_eq!(another.request_quit(), CloseEffect::None);
        assert!(another.request_close());
        let other_id = another.take_request().unwrap().request_id;
        assert_ne!(other_id, request.request_id);
        assert_eq!(
            another.resolve(request.request_id, Decision::Accept),
            Err(WindowControlError::UnknownCloseRequest)
        );
        assert_eq!(
            first.resolve(request.request_id, Decision::Cancel),
            Ok(CloseEffect::None)
        );
        assert!(first.request_close());
        let retry = first.take_request().unwrap();
        assert_ne!(retry.request_id, request.request_id);
        assert_eq!(
            first.resolve(request.request_id, Decision::Accept),
            Err(WindowControlError::UnknownCloseRequest)
        );
        assert_eq!(
            first.resolve(retry.request_id, Decision::Accept),
            Ok(CloseEffect::Confirmed)
        );
        assert_eq!(another.explicit_close(), Ok(CloseEffect::Confirmed));
    }

    #[test]
    fn tray_quit_waits_for_every_window_and_a_veto_resets_earlier_votes() {
        let group = CloseGroup::default();
        let tray = group.register(false);
        let first = group.register(true);
        let second = group.register(true);
        assert_eq!(tray.request_quit(), CloseEffect::NextWindow);
        let previous = first.take_request().unwrap();
        assert_eq!(previous.source, Source::TrayQuit);
        assert_eq!(tray.request_quit(), CloseEffect::None);
        assert_eq!(second.take_request(), None);
        assert_eq!(first.explicit_close(), Ok(CloseEffect::NextWindow));
        let veto = second.take_request().unwrap();
        assert_eq!(veto.source, Source::TrayQuit);
        assert_eq!(first.explicit_close(), Err(WindowControlError::Unavailable));
        assert_eq!(
            second.resolve(veto.request_id, Decision::Cancel),
            Ok(CloseEffect::None)
        );

        assert_eq!(tray.request_quit(), CloseEffect::NextWindow);
        let retry = first.take_request().unwrap();
        assert_ne!(previous.request_id, retry.request_id);
        assert_eq!(
            first.resolve(retry.request_id, Decision::Accept),
            Ok(CloseEffect::NextWindow)
        );
        let approval = second.take_request().unwrap();
        assert_ne!(approval.request_id, veto.request_id);
        assert_eq!(
            second.resolve(veto.request_id, Decision::Accept),
            Err(WindowControlError::UnknownCloseRequest)
        );
        assert_eq!(
            second.resolve(approval.request_id, Decision::Accept),
            Ok(CloseEffect::ExitApplication)
        );
    }

    #[test]
    fn new_windows_join_an_in_progress_quit_and_closed_windows_are_not_kept_alive() {
        let group = CloseGroup::default();
        let app = group.register(true);
        drop(group.register(true));
        assert_eq!(app.request_quit(), CloseEffect::NextWindow);
        app.take_request().unwrap();
        let added = group.register(true);
        assert_eq!(app.explicit_close(), Ok(CloseEffect::NextWindow));
        assert_eq!(added.take_request().unwrap().source, Source::TrayQuit);
        assert_eq!(added.explicit_close(), Ok(CloseEffect::ExitApplication));
    }
}
