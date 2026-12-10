use crate::action::ActionEnvelope;
use crate::data_stream::{
    BoxFissionDataStream, DataStreamId, DataStreamRegistry, FissionDataStreamError,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::borrow::Cow;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

pub trait JobSpec {
    type Request: Serialize + DeserializeOwned + Send + 'static;
    type Ok: Serialize + DeserializeOwned + Send + 'static;
    type Err: Serialize + DeserializeOwned + Send + 'static;
    const NAME: &'static str;
}

/// A component-owned, one-shot asynchronous operation whose executable
/// handler accompanies its in-process job request.
pub trait AppEffect: Send + Sync + 'static {
    type Request: Serialize + DeserializeOwned + Send + 'static;
    type Ok: Serialize + DeserializeOwned + Send + 'static;
    type Err: Serialize + DeserializeOwned + Send + 'static;

    const NAME: &'static str;

    fn run(request: Self::Request, ctx: JobCtx) -> BoxFuture<Result<Self::Ok, Self::Err>>;
}

#[derive(Debug)]
pub struct AppEffectJob<E>(PhantomData<fn() -> E>);

impl<E: AppEffect> JobSpec for AppEffectJob<E> {
    type Request = E::Request;
    type Ok = E::Ok;
    type Err = E::Err;

    const NAME: &'static str = E::NAME;
}

#[derive(Debug)]
pub struct InlineJobError {
    pub payload: Option<Vec<u8>>,
    pub message: Option<String>,
}

trait ErasedInlineJob: Send + Sync {
    fn name(&self) -> &'static str;
    fn run(&self, payload: Vec<u8>, ctx: JobCtx) -> BoxFuture<Result<Vec<u8>, InlineJobError>>;
}

struct TypedInlineJob<E>(PhantomData<fn() -> E>);

impl<E: AppEffect> ErasedInlineJob for TypedInlineJob<E> {
    fn name(&self) -> &'static str {
        E::NAME
    }

    fn run(&self, payload: Vec<u8>, ctx: JobCtx) -> BoxFuture<Result<Vec<u8>, InlineJobError>> {
        Box::pin(async move {
            let request =
                serde_json::from_slice::<E::Request>(&payload).map_err(|error| InlineJobError {
                    payload: None,
                    message: Some(error.to_string()),
                })?;
            match E::run(request, ctx).await {
                Ok(value) => serde_json::to_vec(&value).map_err(|error| InlineJobError {
                    payload: None,
                    message: Some(error.to_string()),
                }),
                Err(error) => {
                    let payload = serde_json::to_vec(&error).ok();
                    Err(InlineJobError {
                        message: payload
                            .is_none()
                            .then(|| "app effect error serialization failed".to_string()),
                        payload,
                    })
                }
            }
        })
    }
}

/// Type-erased executable attached to an in-process app-effect request.
#[derive(Clone)]
pub struct InlineJob(Arc<dyn ErasedInlineJob>);

impl InlineJob {
    pub fn for_effect<E: AppEffect>() -> Self {
        Self(Arc::new(TypedInlineJob::<E>(PhantomData)))
    }

    pub fn name(&self) -> &'static str {
        self.0.name()
    }

    pub fn run(&self, payload: Vec<u8>, ctx: JobCtx) -> BoxFuture<Result<Vec<u8>, InlineJobError>> {
        self.0.run(payload, ctx)
    }
}

impl std::fmt::Debug for InlineJob {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("InlineJob")
            .field(&self.name())
            .finish()
    }
}

#[derive(Debug)]
pub struct JobRef<J: JobSpec> {
    pub name: &'static str,
    _marker: PhantomData<fn() -> J>,
}

impl<J: JobSpec> JobRef<J> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }
}

impl<J: JobSpec> Clone for JobRef<J> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<J: JobSpec> Copy for JobRef<J> {}

pub trait ServiceSpec {
    type Config: Serialize + DeserializeOwned + Send + 'static;
    type Command: Serialize + DeserializeOwned + Send + 'static;
    type CommandOk: Serialize + DeserializeOwned + Send + 'static;
    type CommandErr: Serialize + DeserializeOwned + Send + 'static;
    type Event: Serialize + DeserializeOwned + Send + 'static;
    type StartErr: Serialize + DeserializeOwned + Send + 'static;
    const NAME: &'static str;
}

#[derive(Debug)]
pub struct ServiceType<S: ServiceSpec> {
    pub name: &'static str,
    _marker: PhantomData<fn() -> S>,
}

impl<S: ServiceSpec> ServiceType<S> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }
}

impl<S: ServiceSpec> Clone for ServiceType<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: ServiceSpec> Copy for ServiceType<S> {}

#[derive(Debug)]
pub struct ServiceSlot<S: ServiceSpec> {
    pub ty: ServiceType<S>,
    pub slot_key: Cow<'static, str>,
}

impl<S: ServiceSpec> ServiceSlot<S> {
    pub fn singleton(ty: ServiceType<S>) -> Self {
        Self {
            ty,
            slot_key: Cow::Borrowed("singleton"),
        }
    }

    pub fn keyed(ty: ServiceType<S>, key: impl Into<String>) -> Self {
        Self {
            ty,
            slot_key: Cow::Owned(key.into()),
        }
    }

    pub fn slot_key(&self) -> &str {
        self.slot_key.as_ref()
    }
}

impl<S: ServiceSpec> Clone for ServiceSlot<S> {
    fn clone(&self) -> Self {
        Self {
            ty: self.ty,
            slot_key: self.slot_key.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRequestPayload {
    pub job_name: String,
    pub payload: Vec<u8>,
    #[serde(skip)]
    pub inline: Option<InlineJob>,
}

impl PartialEq for JobRequestPayload {
    fn eq(&self, other: &Self) -> bool {
        self.job_name == other.job_name
            && self.payload == other.payload
            && self.inline.as_ref().map(InlineJob::name)
                == other.inline.as_ref().map(InlineJob::name)
    }
}

impl Eq for JobRequestPayload {}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceStartPayload {
    pub service_name: String,
    pub slot_key: String,
    pub config: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceCommandPayload {
    pub service_name: String,
    pub slot_key: String,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceStopPayload {
    pub service_name: String,
    pub slot_key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ServiceBindings {
    pub on_started: Option<ActionEnvelope>,
    pub on_start_failed: Option<ActionEnvelope>,
    pub on_event: Option<ActionEnvelope>,
    pub on_stopped: Option<ActionEnvelope>,
    pub on_command_ok: Option<ActionEnvelope>,
    pub on_command_err: Option<ActionEnvelope>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceExecutionContext {
    pub key: String,
    pub generation: u64,
}

#[derive(Debug, Default)]
struct JobCancellationState {
    cancelled: AtomicBool,
    wakers: Mutex<Vec<Option<Waker>>>,
}

// A cancelled() future may be dropped each time another branch of select wins.
// Its registration must disappear with it instead of retaining obsolete tasks.
struct JobCancellationWaiter<'a> {
    state: &'a JobCancellationState,
    slot: Option<usize>,
}

impl Drop for JobCancellationWaiter<'_> {
    fn drop(&mut self) {
        let Some(slot) = self.slot else {
            return;
        };
        let mut wakers = self
            .state
            .wakers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(waker) = wakers.get_mut(slot) {
            *waker = None;
        }
        while wakers.last().is_some_and(Option::is_none) {
            wakers.pop();
        }
    }
}

/// Cooperative cancellation signal for one app job.
///
/// The shell sets this when the app cancels a job request. A job can inspect
/// [`is_cancelled`](Self::is_cancelled) between units of work or await
/// [`cancelled`](Self::cancelled) alongside its other asynchronous work. The
/// runtime also uses the signal to ignore results from cancelled requests.
#[derive(Debug, Clone, Default)]
pub struct JobCancellationToken {
    state: Arc<JobCancellationState>,
}

impl JobCancellationToken {
    /// Creates a cancellation signal that has not been cancelled.
    #[doc(hidden)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks this job as cancelled and wakes tasks awaiting cancellation.
    pub fn cancel(&self) -> bool {
        if self.state.cancelled.swap(true, Ordering::AcqRel) {
            return false;
        }
        let wakers = std::mem::take(
            &mut *self
                .state
                .wakers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for waker in wakers.into_iter().flatten() {
            waker.wake();
        }
        true
    }

    /// Returns whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    /// Completes when cancellation is requested.
    pub async fn cancelled(&self) {
        let mut waiter = JobCancellationWaiter {
            state: &self.state,
            slot: None,
        };
        std::future::poll_fn(|context| {
            if self.is_cancelled() {
                return std::task::Poll::Ready(());
            }

            let mut wakers = self
                .state
                .wakers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.is_cancelled() {
                std::task::Poll::Ready(())
            } else {
                let slot = *waiter.slot.get_or_insert_with(|| {
                    wakers.iter().position(Option::is_none).unwrap_or_else(|| {
                        wakers.push(None);
                        wakers.len() - 1
                    })
                });
                if !wakers[slot]
                    .as_ref()
                    .is_some_and(|waker| waker.will_wake(context.waker()))
                {
                    wakers[slot] = Some(context.waker().clone());
                }
                std::task::Poll::Pending
            }
        })
        .await
    }
}

#[derive(Clone, Debug)]
pub struct JobCtx {
    pub req_id: u64,
    data_streams: DataStreamRegistry,
    cancellation: JobCancellationToken,
}

impl JobCtx {
    #[doc(hidden)]
    pub fn new_runtime(req_id: u64, data_streams: DataStreamRegistry) -> Self {
        Self::new_runtime_with_cancellation(req_id, data_streams, JobCancellationToken::new())
    }

    #[doc(hidden)]
    pub fn new_runtime_with_cancellation(
        req_id: u64,
        data_streams: DataStreamRegistry,
        cancellation: JobCancellationToken,
    ) -> Self {
        Self {
            req_id,
            data_streams,
            cancellation,
        }
    }

    /// Returns whether this job has been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Completes when the shell requests cancellation for this job.
    pub async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }

    /// Registers a one-shot stream produced by this job.
    ///
    /// Return the resulting [`DataStreamId`] from the job, then pass it to a
    /// capability or another job that consumes the stream. This keeps large
    /// generated outputs out of serialized job results and action payloads.
    pub fn register_data_stream(&self, stream: BoxFissionDataStream) -> DataStreamId {
        self.data_streams.register(stream)
    }

    /// Opens a runtime-owned data stream for this job.
    ///
    /// Streams are one-shot by default. The stream's registry entry is released
    /// when the returned stream is dropped.
    pub fn open_data_stream(
        &self,
        id: DataStreamId,
    ) -> Result<BoxFissionDataStream, FissionDataStreamError> {
        self.data_streams.open(id)
    }

    /// Releases a stream that will not be opened.
    pub fn release_data_stream(&self, id: DataStreamId) -> bool {
        self.data_streams.release(id)
    }
}

#[cfg(test)]
mod job_context_tests {
    use super::{JobCancellationToken, JobCtx};
    use crate::data_stream::{empty_data_stream, DataStreamRegistry};
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    #[test]
    fn dropped_cancellation_waiters_do_not_accumulate_task_references() {
        let token = JobCancellationToken::new();
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..1000 {
            let mut waiter = Box::pin(token.cancelled());
            assert_eq!(waiter.as_mut().poll(&mut context), Poll::Pending);
            drop(waiter);
            assert!(token.state.wakers.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn cancellation_reaches_all_waiters_and_is_idempotent() {
        let token = JobCancellationToken::new();
        let mut first = Box::pin(token.cancelled());
        let mut second = Box::pin(token.cancelled());
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(first.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(second.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(token.state.wakers.lock().unwrap().len(), 2);
        assert!(token.cancel());
        assert!(!token.cancel());
        assert_eq!(first.as_mut().poll(&mut context), Poll::Ready(()));
        assert_eq!(second.as_mut().poll(&mut context), Poll::Ready(()));
        assert!(token.state.wakers.lock().unwrap().is_empty());
    }

    #[test]
    fn job_can_register_a_stream_for_a_later_capability() {
        let streams = DataStreamRegistry::new();
        let job = JobCtx::new_runtime(1, streams.clone());
        let stream_id = job.register_data_stream(empty_data_stream());

        let capability = JobCtx::new_runtime(2, streams);
        assert!(capability.open_data_stream(stream_id).is_ok());
        assert!(capability.open_data_stream(stream_id).is_err());
    }
}

#[cfg(test)]
mod service_context_tests {
    use super::{EmitFn, ServiceCtx, ServiceSpec};
    use crate::{
        single_chunk_data_stream, Bytes, DataStreamRegistry, FissionDataStreamErrorKind,
    };
    use futures_core::Stream;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    struct StreamService;

    impl ServiceSpec for StreamService {
        type Config = ();
        type Command = ();
        type CommandOk = ();
        type CommandErr = ();
        type Event = ();
        type StartErr = ();
        const NAME: &'static str = "stream-service";
    }

    #[test]
    fn service_can_register_a_stream_for_a_later_consumer() {
        let streams = DataStreamRegistry::new();
        let emit: Arc<EmitFn> = Arc::new(|_| Box::pin(async { Ok(()) }));
        let service = ServiceCtx::<StreamService>::new_runtime(
            "stream-service".into(),
            "default".into(),
            1,
            streams,
            emit,
        );
        let id = service.register_data_stream(single_chunk_data_stream(
            Bytes::from_static(b"snapshot bytes"),
        ));

        let mut reader = service.open_data_stream(id).unwrap();
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(
            reader.as_mut().poll_next(&mut context),
            Poll::Ready(Some(Ok(Bytes::from_static(b"snapshot bytes"))))
        );
        assert!(matches!(
            service.open_data_stream(id),
            Err(error) if error.kind == FissionDataStreamErrorKind::AlreadyConsumed
        ));
    }
}

type EmitFn = dyn Fn(Vec<u8>) -> BoxFuture<Result<(), String>> + Send + Sync;

struct ServiceCtxInner {
    service_name: String,
    slot_key: String,
    instance_id: u64,
    data_streams: DataStreamRegistry,
    emit: Arc<EmitFn>,
}

pub struct ServiceCtx<S: ServiceSpec> {
    inner: Arc<ServiceCtxInner>,
    _marker: PhantomData<fn() -> S>,
}

impl<S: ServiceSpec> std::fmt::Debug for ServiceCtx<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceCtx")
            .field("service_name", &self.inner.service_name)
            .field("slot_key", &self.inner.slot_key)
            .field("instance_id", &self.inner.instance_id)
            .finish()
    }
}

impl<S: ServiceSpec> Clone for ServiceCtx<S> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            _marker: PhantomData,
        }
    }
}

impl<S: ServiceSpec> ServiceCtx<S> {
    #[doc(hidden)]
    pub fn new_runtime(
        service_name: String,
        slot_key: String,
        instance_id: u64,
        data_streams: DataStreamRegistry,
        emit: Arc<EmitFn>,
    ) -> Self {
        Self {
            inner: Arc::new(ServiceCtxInner {
                service_name,
                slot_key,
                instance_id,
                data_streams,
                emit,
            }),
            _marker: PhantomData,
        }
    }

    pub fn service_name(&self) -> &str {
        &self.inner.service_name
    }

    pub fn slot_key(&self) -> &str {
        &self.inner.slot_key
    }

    pub fn instance_id(&self) -> u64 {
        self.inner.instance_id
    }

    pub fn emit(&self, event: S::Event) -> BoxFuture<Result<(), String>> {
        match serde_json::to_vec(&event) {
            Ok(bytes) => (self.inner.emit)(bytes),
            Err(err) => Box::pin(async move { Err(err.to_string()) }),
        }
    }

    /// Registers a host-owned stream that a later command or capability can open.
    ///
    /// The returned identifier can be included in a service event or another
    /// typed result without serializing the stream bytes. Each stream can be
    /// opened by one consumer.
    pub fn register_data_stream(&self, stream: BoxFissionDataStream) -> DataStreamId {
        self.inner.data_streams.register(stream)
    }

    /// Opens a runtime-owned data stream for this service.
    ///
    /// Streams are one-shot by default. The stream's registry entry is released
    /// when the returned stream is dropped.
    pub fn open_data_stream(
        &self,
        id: DataStreamId,
    ) -> Result<BoxFissionDataStream, FissionDataStreamError> {
        self.inner.data_streams.open(id)
    }

    /// Releases a stream that will not be opened.
    pub fn release_data_stream(&self, id: DataStreamId) -> bool {
        self.inner.data_streams.release(id)
    }
}

pub trait ServiceRunner<S: ServiceSpec>: Send + 'static {
    fn on_command(
        &mut self,
        command: S::Command,
        ctx: ServiceCtx<S>,
    ) -> BoxFuture<Result<S::CommandOk, S::CommandErr>>;

    fn on_stop(self: Box<Self>, ctx: ServiceCtx<S>) -> BoxFuture<()>;
}
