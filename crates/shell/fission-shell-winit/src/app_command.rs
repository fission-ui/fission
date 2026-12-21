//! Typed, wakeable command ingress for trusted application integrations.
//!
//! The shell does not open an IPC endpoint. Applications may pass a registered
//! [`AppCommandHandle`] to their own authenticated local transport. Only the
//! command types explicitly registered by the application can be submitted.

use fission_core::{Action, ActionEnvelope, Runtime, WidgetId};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

const COMMAND_QUEUE_CAPACITY: usize = 32;

/// Monotonic identifier for a request submitted through an app command handle.
///
/// IDs are unique for the lifetime of one application event loop and are
/// useful when bridging the typed call to a request/reply transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AppCommandRequestId(u64);

impl AppCommandRequestId {
    /// Returns the numeric identifier assigned by the application command
    /// registry.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Failure while submitting or completing a registered application command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCommandError {
    /// The bounded queue for this registered command is full.
    QueueFull,
    /// The application event loop has exited or rejected the wake request.
    AppClosed,
    /// The requesting worker cancelled its wait before the handler completed.
    Cancelled,
    /// The caller's deadline elapsed. The handler may already have run.
    TimedOut,
    /// The application handler explicitly denied the command.
    PermissionDenied(String),
    /// The registered handler failed.
    Handler(String),
    /// Dispatch through the application's reducer registry failed.
    Dispatch(String),
    /// A handler returned without responding or retaining a responder.
    NoResponse,
    /// A response was already completed.
    AlreadyCompleted,
}

impl fmt::Display for AppCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueFull => f.write_str("application command queue is full"),
            Self::AppClosed => f.write_str("application is closed"),
            Self::Cancelled => f.write_str("application command was cancelled"),
            Self::TimedOut => f.write_str("application command timed out"),
            Self::PermissionDenied(reason) => write!(f, "application command denied: {reason}"),
            Self::Handler(reason) => write!(f, "application command failed: {reason}"),
            Self::Dispatch(reason) => write!(f, "application command dispatch failed: {reason}"),
            Self::NoResponse => f.write_str("application command handler did not respond"),
            Self::AlreadyCompleted => f.write_str("application command was already completed"),
        }
    }
}

impl std::error::Error for AppCommandError {}

/// Cloneable capability for submitting one explicitly registered command type.
///
/// A handle is created only by [`WinitApp::register_app_command`](crate::WinitApp::register_app_command).
/// Keep it inside the application's authenticated transport; Fission does not
/// create a socket, listener, or authorization policy on the application's
/// behalf. The queue is bounded so an integration cannot grow unbounded memory
/// by submitting faster than the UI thread can process commands.
pub struct AppCommandHandle<C, R> {
    sender: SyncSender<CommandRequest<C, R>>,
    lifetime: Arc<AppCommandLifetimeInner>,
}

impl<C, R> Clone for AppCommandHandle<C, R> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            lifetime: self.lifetime.clone(),
        }
    }
}

impl<C, R> fmt::Debug for AppCommandHandle<C, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppCommandHandle").finish_non_exhaustive()
    }
}

impl<C, R> AppCommandHandle<C, R>
where
    C: Send + 'static,
    R: Send + 'static,
{
    /// Submit a command and receive a correlated response channel.
    ///
    /// Calling this method is safe from a worker thread. Waiting on the
    /// returned call must happen off the UI thread. A response deadline is
    /// strongly recommended for IPC workers.
    pub fn request(&self, command: C) -> Result<AppCommandCall<R>, AppCommandError> {
        if self.lifetime.closed.load(Ordering::Acquire) {
            return Err(AppCommandError::AppClosed);
        }

        let request_id = AppCommandRequestId(
            self.lifetime
                .next_request_id
                .fetch_add(1, Ordering::Relaxed),
        );
        let (response_tx, response_rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let reply = Arc::new(AppCommandReplyState {
            sender: Mutex::new(Some(response_tx)),
            cancelled: cancelled.clone(),
            lifetime: Arc::downgrade(&self.lifetime),
        });
        self.lifetime.track_reply(&reply);
        let request = CommandRequest {
            command,
            responder: AppCommandResponder {
                state: reply.clone(),
                request_id,
            },
        };

        match self.sender.try_send(request) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                let _ = reply.complete(Err(AppCommandError::QueueFull));
                return Err(AppCommandError::QueueFull);
            }
            Err(TrySendError::Disconnected(_)) => return Err(AppCommandError::AppClosed),
        }

        if self.lifetime.wake().is_err() {
            return Err(AppCommandError::AppClosed);
        }

        Ok(AppCommandCall {
            receiver: response_rx,
            reply: Arc::downgrade(&reply),
            request_id,
        })
    }
}

/// A correlated response wait returned by [`AppCommandHandle::request`].
pub struct AppCommandCall<R> {
    receiver: Receiver<Result<R, AppCommandError>>,
    reply: Weak<AppCommandReplyState<R>>,
    request_id: AppCommandRequestId,
}

impl<R> fmt::Debug for AppCommandCall<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppCommandCall").finish_non_exhaustive()
    }
}

impl<R> AppCommandCall<R> {
    /// Returns the ID paired with the responder delivered to the UI handler.
    pub fn request_id(&self) -> AppCommandRequestId {
        self.request_id
    }

    /// Block this worker until the UI-thread handler responds or the app closes.
    /// Never call this on the UI thread.
    pub fn wait(self) -> Result<R, AppCommandError> {
        self.receiver
            .recv()
            .unwrap_or(Err(AppCommandError::AppClosed))
    }

    /// Wait up to `timeout`. Timing out cancels the caller's response channel;
    /// the handler can observe cancellation through its responder. If the
    /// handler already dispatched a command, cancellation does not roll back
    /// that action.
    pub fn wait_timeout(self, timeout: Duration) -> Result<R, AppCommandError> {
        match self.receiver.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(reply) = self.reply.upgrade() {
                    reply.cancel();
                }
                Err(AppCommandError::TimedOut)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(AppCommandError::AppClosed),
        }
    }

    /// Cancel this caller's wait. A queued command is skipped; an already-run
    /// handler is not rolled back.
    pub fn cancel(self) {
        if let Some(reply) = self.reply.upgrade() {
            reply.cancel();
        }
    }
}

impl<R> Drop for AppCommandCall<R> {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.upgrade() {
            if !reply.is_completed() {
                reply.cancel();
            }
        }
    }
}

/// One-shot completion capability for a registered application command.
///
/// The application may complete immediately or retain a clone while the UI
/// asks the user to approve an operation. Retained responders are closed when
/// the application event loop exits.
pub struct AppCommandResponder<R> {
    state: Arc<AppCommandReplyState<R>>,
    request_id: AppCommandRequestId,
}

impl<R> Clone for AppCommandResponder<R> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            request_id: self.request_id,
        }
    }
}

impl<R> fmt::Debug for AppCommandResponder<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppCommandResponder")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl<R> AppCommandResponder<R> {
    /// Returns the ID paired with the worker's request.
    pub fn request_id(&self) -> AppCommandRequestId {
        self.request_id
    }

    /// Complete the correlated request with a typed result or error.
    pub fn respond(&self, result: Result<R, AppCommandError>) -> Result<(), AppCommandError> {
        self.state.complete(result)
    }

    /// Complete the correlated request successfully.
    pub fn complete(&self, response: R) -> Result<(), AppCommandError> {
        self.respond(Ok(response))
    }

    /// Deny the request with an application-owned explanation.
    pub fn deny(&self, reason: impl Into<String>) -> Result<(), AppCommandError> {
        self.respond(Err(AppCommandError::PermissionDenied(reason.into())))
    }

    /// Whether the requesting worker cancelled or timed out its wait.
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    fn is_completed(&self) -> bool {
        self.state.is_completed()
    }
}

/// Restricted access to the active runtime for a registered command handler.
///
/// Handlers can dispatch typed actions through the normal reducer/effect
/// pipeline. They cannot read or mutate arbitrary global state or submit raw
/// envelopes supplied by an IPC client.
pub struct AppCommandContext<'a> {
    runtime: &'a mut Runtime,
    dispatched: bool,
}

impl<'a> AppCommandContext<'a> {
    pub(crate) fn new(runtime: &'a mut Runtime) -> Self {
        Self {
            runtime,
            dispatched: false,
        }
    }

    /// Dispatch a typed action on the UI thread through the app's reducer
    /// registry. Any effects emitted by reducers are handled by the shell after
    /// the command batch returns.
    pub fn dispatch<A: Action>(
        &mut self,
        action: A,
        target: WidgetId,
    ) -> Result<(), AppCommandError> {
        self.runtime
            .dispatch(ActionEnvelope::from(action), target)
            .map_err(|error| AppCommandError::Dispatch(error.to_string()))?;
        self.dispatched = true;
        Ok(())
    }
}

type CommandHandler<C, R> = dyn for<'a> Fn(C, AppCommandResponder<R>, &mut AppCommandContext<'a>) -> Result<(), AppCommandError>
    + Send
    + Sync;

struct CommandRequest<C, R> {
    command: C,
    responder: AppCommandResponder<R>,
}

pub(crate) trait AppCommandSource: Send {
    fn dispatch_pending(&mut self, runtime: &mut Runtime) -> bool;
}

struct TypedAppCommandSource<C, R> {
    receiver: Receiver<CommandRequest<C, R>>,
    handler: Arc<CommandHandler<C, R>>,
}

impl<C, R> AppCommandSource for TypedAppCommandSource<C, R>
where
    C: Send + 'static,
    R: Send + 'static,
{
    fn dispatch_pending(&mut self, runtime: &mut Runtime) -> bool {
        let mut dispatched = false;
        for _ in 0..COMMAND_QUEUE_CAPACITY {
            let request = match self.receiver.try_recv() {
                Ok(request) => request,
                Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
            };
            if request.responder.is_cancelled() {
                continue;
            }

            let CommandRequest { command, responder } = request;
            let fallback = responder.clone();
            let mut context = AppCommandContext::new(runtime);
            let result = (self.handler)(command, responder, &mut context);
            dispatched |= context.dispatched;
            match result {
                Err(error) => {
                    let _ = fallback.respond(Err(error));
                }
                Ok(()) if !fallback.is_completed() && Arc::strong_count(&fallback.state) == 1 => {
                    let _ = fallback.respond(Err(AppCommandError::NoResponse));
                }
                Ok(()) => {}
            }
        }
        dispatched
    }
}

#[derive(Clone, Default)]
pub(crate) struct AppCommandLifetime {
    inner: Arc<AppCommandLifetimeInner>,
}

impl AppCommandLifetime {
    pub(crate) fn install_waker(&self, wake: Arc<dyn Fn() -> bool + Send + Sync>) {
        let mut waker = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.inner.closed.load(Ordering::Acquire) {
            return;
        }
        *waker = Some(wake);
        drop(waker);
        self.inner.wake_pending.store(false, Ordering::Release);
        let _ = self.inner.wake();
    }

    pub(crate) fn acknowledge_wake(&self) {
        self.inner.wake_pending.store(false, Ordering::Release);
    }

    pub(crate) fn close(&self) {
        self.inner.close();
    }

    pub(crate) fn guard(&self) -> AppCommandLifetimeGuard {
        AppCommandLifetimeGuard(self.clone())
    }
}

/// Closes a per-window command capability when its event handler is dropped.
pub(crate) struct AppCommandLifetimeGuard(AppCommandLifetime);

impl Drop for AppCommandLifetimeGuard {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[derive(Default)]
struct AppCommandLifetimeInner {
    closed: AtomicBool,
    wake_pending: AtomicBool,
    next_request_id: AtomicU64,
    waker: Mutex<Option<Arc<dyn Fn() -> bool + Send + Sync>>>,
    pending_replies: Mutex<Vec<Weak<dyn PendingReply>>>,
}

impl AppCommandLifetimeInner {
    fn wake(&self) -> Result<(), AppCommandError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(AppCommandError::AppClosed);
        }
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(waker) = waker else {
            return Ok(());
        };
        if self.wake_pending.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        if !waker() {
            self.wake_pending.store(false, Ordering::Release);
            self.close();
            return Err(AppCommandError::AppClosed);
        }
        Ok(())
    }

    fn track_reply<R: Send + 'static>(self: &Arc<Self>, reply: &Arc<AppCommandReplyState<R>>) {
        let erased: Arc<dyn PendingReply> = reply.clone();
        let mut pending = self
            .pending_replies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.closed.load(Ordering::Acquire) {
            reply.close();
            return;
        }
        pending.retain(|reply| reply.upgrade().is_some_and(|reply| !reply.is_completed()));
        pending.push(Arc::downgrade(&erased));
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.waker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let replies = std::mem::take(
            &mut *self
                .pending_replies
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for reply in replies.into_iter().filter_map(|reply| reply.upgrade()) {
            reply.close();
        }
    }
}

trait PendingReply: Send + Sync {
    fn close(&self);
    fn is_completed(&self) -> bool;
}

struct AppCommandReplyState<R> {
    sender: Mutex<Option<mpsc::Sender<Result<R, AppCommandError>>>>,
    cancelled: Arc<AtomicBool>,
    lifetime: Weak<AppCommandLifetimeInner>,
}

impl<R> AppCommandReplyState<R> {
    fn is_completed(&self) -> bool {
        self.sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none()
    }

    fn complete(&self, response: Result<R, AppCommandError>) -> Result<(), AppCommandError> {
        if self
            .lifetime
            .upgrade()
            .is_none_or(|lifetime| lifetime.closed.load(Ordering::Acquire))
        {
            self.close_with(AppCommandError::AppClosed);
            return Err(AppCommandError::AppClosed);
        }
        if self.cancelled.load(Ordering::Acquire) {
            self.close_with(AppCommandError::Cancelled);
            return Err(AppCommandError::Cancelled);
        }
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or(AppCommandError::AlreadyCompleted)?;
        sender
            .send(response)
            .map_err(|_| AppCommandError::Cancelled)
    }

    fn cancel(&self) {
        if self.is_completed() {
            return;
        }
        self.cancelled.store(true, Ordering::Release);
        self.close_with(AppCommandError::Cancelled);
    }

    fn close_with(&self, error: AppCommandError) {
        if let Some(sender) = self
            .sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = sender.send(Err(error));
        }
    }
}

impl<R: Send + 'static> PendingReply for AppCommandReplyState<R> {
    fn close(&self) {
        self.close_with(AppCommandError::AppClosed);
    }

    fn is_completed(&self) -> bool {
        AppCommandReplyState::is_completed(self)
    }
}

pub(crate) fn register_app_command<C, R, F>(
    lifetime: &AppCommandLifetime,
    handler: F,
) -> (Box<dyn AppCommandSource>, AppCommandHandle<C, R>)
where
    C: Send + 'static,
    R: Send + 'static,
    F: for<'a> Fn(
            C,
            AppCommandResponder<R>,
            &mut AppCommandContext<'a>,
        ) -> Result<(), AppCommandError>
        + Send
        + Sync
        + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(COMMAND_QUEUE_CAPACITY);
    let handle = AppCommandHandle {
        sender,
        lifetime: lifetime.inner.clone(),
    };
    let source = TypedAppCommandSource {
        receiver,
        handler: Arc::new(handler),
    };
    (Box::new(source), handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use std::sync::atomic::AtomicUsize;

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct Add(u32);

    impl Action for Add {
        fn static_id() -> fission_core::ActionId {
            fission_core::ActionId::from_name("fission_shell_winit::app_command::tests::Add")
        }
    }

    fn add(state: &mut u32, action: &ActionEnvelope, _: WidgetId) -> anyhow::Result<()> {
        let action: Add = serde_json::from_slice(&action.payload)?;
        *state += action.0;
        Ok(())
    }

    fn test_command(
        handler: impl for<'a> Fn(
                u32,
                AppCommandResponder<u32>,
                &mut AppCommandContext<'a>,
            ) -> Result<(), AppCommandError>
            + Send
            + Sync
            + 'static,
    ) -> (
        AppCommandLifetime,
        Box<dyn AppCommandSource>,
        AppCommandHandle<u32, u32>,
    ) {
        let lifetime = AppCommandLifetime::default();
        let (source, handle) = register_app_command(&lifetime, handler);
        (lifetime, source, handle)
    }

    #[test]
    fn request_wakes_and_dispatches_a_typed_action_before_reply() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<AppCommandHandle<u32, u32>>();

        let wakes = Arc::new(AtomicUsize::new(0));
        let (lifetime, mut source, handle) = test_command(|amount, reply, context| {
            context.dispatch(Add(amount), WidgetId::app_root())?;
            reply.complete(amount + 10)
        });
        let wake_count = wakes.clone();
        lifetime.install_waker(Arc::new(move || {
            wake_count.fetch_add(1, Ordering::AcqRel);
            true
        }));
        lifetime.acknowledge_wake();

        let mut runtime = Runtime::default().with_global_state(1_u32);
        runtime
            .register_reducer::<u32>(Add::static_id(), add)
            .unwrap();
        let call = handle.request(4).unwrap();
        assert_eq!(wakes.load(Ordering::Acquire), 2);
        lifetime.acknowledge_wake();
        assert!(source.dispatch_pending(&mut runtime));
        assert_eq!(call.wait().unwrap(), 14);
        assert_eq!(runtime.get_global_state::<u32>(), Some(&5));
        lifetime.close();
    }

    #[test]
    fn request_ids_are_exposed_and_correlated_with_the_handler_responder() {
        let (lifetime, mut source, handle) = test_command(|_, reply, _| {
            reply.complete(u32::try_from(reply.request_id().get()).unwrap())
        });
        let first = handle.request(1).unwrap();
        let second = handle.request(2).unwrap();
        let first_id = first.request_id();
        let second_id = second.request_id();
        assert_ne!(first_id, second_id);

        source.dispatch_pending(&mut Runtime::default());

        assert_eq!(first.wait(), Ok(u32::try_from(first_id.get()).unwrap()));
        assert_eq!(second.wait(), Ok(u32::try_from(second_id.get()).unwrap()));
        lifetime.close();
    }

    #[test]
    fn registered_handler_can_reject_with_permission_error() {
        let (lifetime, mut source, handle) =
            test_command(|_, reply, _| reply.deny("approval required"));
        let mut runtime = Runtime::default();
        let call = handle.request(1).unwrap();
        source.dispatch_pending(&mut runtime);
        assert_eq!(
            call.wait(),
            Err(AppCommandError::PermissionDenied(
                "approval required".into()
            ))
        );
        lifetime.close();
    }

    #[test]
    fn handler_without_response_completes_with_no_response_error() {
        let (lifetime, mut source, handle) = test_command(|_, _, _| Ok(()));
        let call = handle.request(1).unwrap();

        source.dispatch_pending(&mut Runtime::default());

        assert_eq!(call.wait(), Err(AppCommandError::NoResponse));
        lifetime.close();
    }

    #[test]
    fn timeout_cancels_a_deferred_approval_responder() {
        let pending = Arc::new(Mutex::new(None::<AppCommandResponder<u32>>));
        let handler_pending = pending.clone();
        let (lifetime, mut source, handle) = test_command(move |_, reply, _| {
            *handler_pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reply);
            Ok(())
        });
        let mut runtime = Runtime::default();
        let call = handle.request(1).unwrap();
        source.dispatch_pending(&mut runtime);
        assert_eq!(
            call.wait_timeout(Duration::from_millis(1)),
            Err(AppCommandError::TimedOut)
        );
        let reply = pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        assert!(reply.is_cancelled());
        assert_eq!(reply.complete(7), Err(AppCommandError::Cancelled));
        lifetime.close();
    }

    #[test]
    fn completing_a_request_does_not_mark_a_retained_responder_cancelled() {
        let pending = Arc::new(Mutex::new(None::<AppCommandResponder<u32>>));
        let handler_pending = pending.clone();
        let (lifetime, mut source, handle) = test_command(move |_, reply, _| {
            *handler_pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reply.clone());
            reply.complete(7)
        });
        let call = handle.request(1).unwrap();
        source.dispatch_pending(&mut Runtime::default());
        assert_eq!(call.wait(), Ok(7));
        assert!(!pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .unwrap()
            .is_cancelled());
        lifetime.close();
    }

    #[test]
    fn cancelled_queued_commands_are_not_delivered() {
        let delivered = Arc::new(AtomicBool::new(false));
        let handler_delivered = delivered.clone();
        let (lifetime, mut source, handle) = test_command(move |_, reply, _| {
            handler_delivered.store(true, Ordering::Release);
            reply.complete(1)
        });
        let call = handle.request(1).unwrap();
        call.cancel();
        let mut runtime = Runtime::default();
        source.dispatch_pending(&mut runtime);
        assert!(!delivered.load(Ordering::Acquire));
        lifetime.close();
    }

    #[test]
    fn registered_command_queue_is_bounded() {
        let (lifetime, _source, handle) = test_command(|_, reply, _| reply.complete(1));
        let calls = (0..COMMAND_QUEUE_CAPACITY)
            .map(|value| handle.request(value as u32).unwrap())
            .collect::<Vec<_>>();
        assert!(matches!(
            handle.request(99),
            Err(AppCommandError::QueueFull)
        ));
        lifetime.close();
        assert!(calls
            .into_iter()
            .all(|call| call.wait() == Err(AppCommandError::AppClosed)));
    }

    #[test]
    fn app_close_resolves_a_pending_response_and_rejects_new_requests() {
        let pending = Arc::new(Mutex::new(None::<AppCommandResponder<u32>>));
        let handler_pending = pending.clone();
        let (lifetime, mut source, handle) = test_command(move |_, reply, _| {
            *handler_pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reply);
            Ok(())
        });
        let call = handle.request(1).unwrap();
        source.dispatch_pending(&mut Runtime::default());
        drop(lifetime.guard());
        assert_eq!(call.wait(), Err(AppCommandError::AppClosed));
        assert!(matches!(handle.request(2), Err(AppCommandError::AppClosed)));
        let reply = pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        assert_eq!(reply.complete(2), Err(AppCommandError::AppClosed));
    }
}
