use fission_core::{
    ActionEnvelope, CapabilityCtx, CapabilityType, DataStreamRegistry, DownloadFileRequest,
    DownloadFileResult, FileSystemError, FileWriteSource, InlineJob, JobCancellationToken, JobCtx,
    JobRef, JobSpec, OperationCapability, ResourceExecutionContext, ServiceCtx, ServiceRunner,
    ServiceSpec, ServiceType, DOWNLOAD_FILE,
};
use futures_channel::mpsc as async_mpsc;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{mpsc, Arc, Mutex};

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// A browser can deliver an action well after the originating capability
/// completed (e.g. tapping a notification). Keep the destination weak and
/// wake the same runtime that issued the operation.
pub(crate) struct BrowserActionSink {
    pending: std::sync::Weak<Mutex<Vec<ActionEnvelope>>>,
    wake: WakeFn,
}

impl BrowserActionSink {
    pub(crate) fn send(self, action: impl Into<ActionEnvelope>) {
        let Some(pending) = self.pending.upgrade() else {
            return;
        };
        if let Ok(mut actions) = pending.lock() {
            actions.push(action.into());
        } else {
            return;
        }
        (self.wake)();
    }
}

#[derive(Clone, Debug)]
pub enum AsyncMessage {
    JobOk {
        job_name: String,
        req_id: u64,
        payload: Vec<u8>,
        on_ok: Option<ActionEnvelope>,
        resource: Option<ResourceExecutionContext>,
    },
    JobErr {
        job_name: String,
        req_id: u64,
        payload: Option<Vec<u8>>,
        on_err: Option<ActionEnvelope>,
        message: Option<String>,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceStarted {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceStartFailed {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        payload: Option<Vec<u8>>,
        message: Option<String>,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceEvent {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        payload: Vec<u8>,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceStopped {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceCommandOk {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        req_id: u64,
        payload: Option<Vec<u8>>,
        on_ok: Option<ActionEnvelope>,
        resource: Option<ResourceExecutionContext>,
    },
    ServiceCommandErr {
        service_name: String,
        slot_key: String,
        instance_id: u64,
        req_id: u64,
        payload: Option<Vec<u8>>,
        on_err: Option<ActionEnvelope>,
        message: Option<String>,
        resource: Option<ResourceExecutionContext>,
    },
    CapabilityOk {
        capability_name: String,
        req_id: u64,
        payload: Vec<u8>,
        on_ok: Option<ActionEnvelope>,
        resource: Option<ResourceExecutionContext>,
    },
    CapabilityErr {
        capability_name: String,
        req_id: u64,
        payload: Option<Vec<u8>>,
        on_err: Option<ActionEnvelope>,
        message: Option<String>,
        resource: Option<ResourceExecutionContext>,
    },
}

#[derive(Clone)]
pub enum ServiceControlMessage {
    Command {
        req_id: u64,
        payload: Vec<u8>,
        on_ok: Option<ActionEnvelope>,
        on_err: Option<ActionEnvelope>,
    },
    Stop,
}

#[derive(Clone)]
pub struct ServiceControlSender {
    inner: async_mpsc::UnboundedSender<ServiceControlMessage>,
}

impl ServiceControlSender {
    pub fn send(&self, message: ServiceControlMessage) -> Result<(), ServiceControlMessage> {
        self.inner
            .unbounded_send(message)
            .map_err(|error| error.into_inner())
    }
}

#[derive(Clone)]
pub struct RunningServiceHandle {
    pub instance_id: u64,
    pub control_tx: ServiceControlSender,
}

#[derive(Clone)]
struct JobLaunch {
    req_id: u64,
    cancellation: JobCancellationToken,
    payload: Vec<u8>,
    on_ok: Option<ActionEnvelope>,
    on_err: Option<ActionEnvelope>,
    resource: Option<ResourceExecutionContext>,
    tx: mpsc::Sender<AsyncMessage>,
    wake: WakeFn,
}

#[derive(Clone)]
struct CapabilityLaunch {
    req_id: u64,
    payload: Vec<u8>,
    on_ok: Option<ActionEnvelope>,
    on_err: Option<ActionEnvelope>,
    resource: Option<ResourceExecutionContext>,
    tx: mpsc::Sender<AsyncMessage>,
    wake: WakeFn,
}

#[derive(Clone)]
struct ServiceLaunch {
    service_name: String,
    slot_key: String,
    instance_id: u64,
    config: Vec<u8>,
    resource: Option<ResourceExecutionContext>,
    tx: mpsc::Sender<AsyncMessage>,
    wake: WakeFn,
}

type JobHandler = dyn Fn(JobLaunch) + Send + Sync;
type ServiceSpawner = dyn Fn(ServiceLaunch) -> RunningServiceHandle + Send + Sync;
type CapabilitySpawner = dyn Fn(CapabilityLaunch) + Send + Sync;

// A host (including an individual island inside a shared Wasm module) owns
// these futures. Cooperative job cancellation alone does not wake a pending
// capability or a service waiting indefinitely for its next command.
async fn while_mounted<F: Future>(lifetime: &JobCancellationToken, task: F) -> Option<F::Output> {
    let shutdown = lifetime.cancelled();
    futures_util::pin_mut!(shutdown, task);
    match futures_util::future::select(shutdown, task).await {
        futures_util::future::Either::Left(_) => None,
        futures_util::future::Either::Right((result, _)) => Some(result),
    }
}

fn spawn_mounted(lifetime: JobCancellationToken, task: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        while_mounted(&lifetime, task).await;
    });
}

pub struct AsyncRegistry {
    browser_actions: Arc<Mutex<Vec<ActionEnvelope>>>,
    jobs: HashMap<String, Arc<JobHandler>>,
    services: HashMap<String, Arc<ServiceSpawner>>,
    operations: HashMap<String, Arc<CapabilitySpawner>>,
    data_streams: DataStreamRegistry,
    job_cancellations: Mutex<HashMap<u64, JobCancellationToken>>,
    lifetime: JobCancellationToken,
    cleanup: Vec<Box<dyn FnOnce() + Send + Sync>>,
}

impl Drop for AsyncRegistry {
    fn drop(&mut self) {
        self.cancel_all_jobs();
        self.lifetime.cancel();
        for cleanup in self.cleanup.drain(..).rev() {
            cleanup();
        }
    }
}

impl Default for AsyncRegistry {
    fn default() -> Self {
        let mut registry = Self {
            browser_actions: Arc::default(),
            jobs: HashMap::new(),
            services: HashMap::new(),
            operations: HashMap::new(),
            data_streams: DataStreamRegistry::new(),
            job_cancellations: Mutex::new(HashMap::new()),
            lifetime: JobCancellationToken::new(),
            cleanup: Vec::new(),
        };
        registry.register_operation_capability(
            DOWNLOAD_FILE,
            |request: DownloadFileRequest, ctx| async move {
                if let FileWriteSource::Stream(id) = request.source {
                    ctx.release_data_stream(id);
                }
                Err::<DownloadFileResult, _>(FileSystemError::unsupported("download_file"))
            },
        );
        registry
    }
}

impl AsyncRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Releases a runtime-owned stream that a host will not consume.
    pub fn release_data_stream(&self, id: fission_core::DataStreamId) -> bool {
        self.data_streams.release(id)
    }

    pub(crate) fn browser_stream_context(&self) -> CapabilityCtx {
        CapabilityCtx::new_runtime(0, self.data_streams.clone())
    }

    /// Release resources owned by this browser host, not other hosts in the
    /// same module. Called synchronously on disposal, in reverse order.
    pub fn on_shutdown(&mut self, cleanup: impl FnOnce() + Send + Sync + 'static) {
        self.cleanup.push(Box::new(cleanup));
    }

    pub fn has_operation_capability<C: OperationCapability>(
        &self,
        capability: CapabilityType<C>,
    ) -> bool {
        self.operations.contains_key(capability.name)
    }

    /// Registers a host capability only when no provider is already present.
    /// Returns `true` when this call installs the provider.
    pub fn register_operation_capability_if_absent<C, F, Fut>(
        &mut self,
        capability: CapabilityType<C>,
        handler: F,
    ) -> bool
    where
        C: OperationCapability,
        F: Fn(C::Request, CapabilityCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<C::Ok, C::Err>> + 'static,
    {
        if self.operations.contains_key(capability.name) {
            return false;
        }
        self.register_operation_capability(capability, handler);
        true
    }

    pub fn register_operation_capability<C, F, Fut>(
        &mut self,
        capability: CapabilityType<C>,
        handler: F,
    ) where
        C: OperationCapability,
        F: Fn(C::Request, CapabilityCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<C::Ok, C::Err>> + 'static,
    {
        let handler = Arc::new(handler);
        self.register_operation_capability_with_sync_preflight(
            capability,
            |_| Ok::<(), C::Err>(()),
            move |request, (), ctx| handler(request, ctx),
        );
    }

    /// Registers an operation with a synchronous preflight before its future
    /// is scheduled on the browser event loop.
    ///
    /// The preflight runs in the capability-dispatch stack, so it can perform
    /// browser operations that require transient user activation (for example,
    /// opening a print window). Keep it short and synchronous; asynchronous
    /// work belongs in `handler`.
    pub fn register_operation_capability_with_sync_preflight<C, P, Prepared, F, Fut>(
        &mut self,
        capability: CapabilityType<C>,
        preflight: P,
        handler: F,
    ) where
        C: OperationCapability,
        P: Fn(&C::Request) -> Result<Prepared, C::Err> + Send + Sync + 'static,
        Prepared: 'static,
        F: Fn(C::Request, Prepared, CapabilityCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<C::Ok, C::Err>> + 'static,
    {
        self.register_with_launch(capability, move |request, _| preflight(request), handler);
    }

    pub(super) fn take_browser_actions(&self) -> Vec<ActionEnvelope> {
        self.browser_actions
            .lock()
            .map(|mut pending| std::mem::take(&mut *pending))
            .unwrap_or_default()
    }

    pub(crate) fn register_with_response<C, F, Fut>(
        &mut self,
        capability: CapabilityType<C>,
        handler: F,
    ) where
        C: OperationCapability,
        F: Fn(C::Request, BrowserActionSink) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<C::Ok, C::Err>> + 'static,
    {
        let pending = Arc::downgrade(&self.browser_actions);
        self.register_with_launch(
            capability,
            move |_, launch| {
                Ok(BrowserActionSink {
                    pending: pending.clone(),
                    wake: launch.wake.clone(),
                })
            },
            move |request, sink, _| handler(request, sink),
        );
    }

    fn register_with_launch<C, P, Prepared, F, Fut>(
        &mut self,
        capability: CapabilityType<C>,
        preflight: P,
        handler: F,
    ) where
        C: OperationCapability,
        P: Fn(&C::Request, &CapabilityLaunch) -> Result<Prepared, C::Err> + Send + Sync + 'static,
        Prepared: 'static,
        F: Fn(C::Request, Prepared, CapabilityCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<C::Ok, C::Err>> + 'static,
    {
        let preflight = Arc::new(preflight);
        let lifetime = self.lifetime.clone();
        let handler = Arc::new(handler);
        let data_streams = self.data_streams.clone();
        self.operations.insert(
            capability.name.to_string(),
            Arc::new(move |launch: CapabilityLaunch| {
                let name = capability.name.to_string();
                let preflight = preflight.clone();
                let handler = handler.clone();
                let data_streams = data_streams.clone();
                let request = match serde_json::from_slice::<C::Request>(&launch.payload) {
                    Ok(request) => request,
                    Err(err) => {
                        send_capability_err(name, launch, None, Some(err.to_string()));
                        return;
                    }
                };

                let prepared = match preflight(&request, &launch) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        let (payload, message) = serde_json::to_vec(&error)
                            .ok()
                            .map(|payload| (Some(payload), None))
                            .unwrap_or_else(|| {
                                (None, Some("capability error serialization failed".into()))
                            });
                        send_capability_err(name, launch, payload, message);
                        return;
                    }
                };

                spawn_mounted(lifetime.clone(), async move {
                    match handler(
                        request,
                        prepared,
                        CapabilityCtx::new_runtime(launch.req_id, data_streams),
                    )
                    .await
                    {
                        Ok(ok) => match serde_json::to_vec(&ok) {
                            Ok(payload) => {
                                let _ = launch.tx.send(AsyncMessage::CapabilityOk {
                                    capability_name: name,
                                    req_id: launch.req_id,
                                    payload,
                                    on_ok: launch.on_ok,
                                    resource: launch.resource,
                                });
                                (launch.wake)();
                            }
                            Err(err) => {
                                send_capability_err(name, launch, None, Some(err.to_string()))
                            }
                        },
                        Err(err) => {
                            let (payload, message) = serde_json::to_vec(&err)
                                .ok()
                                .map(|payload| (Some(payload), None))
                                .unwrap_or_else(|| {
                                    (None, Some("capability error serialization failed".into()))
                                });
                            send_capability_err(name, launch, payload, message);
                        }
                    }
                });
            }),
        );
    }

    pub fn register_job<J, F, Fut>(&mut self, job: JobRef<J>, handler: F)
    where
        J: JobSpec,
        F: Fn(J::Request, JobCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<J::Ok, J::Err>> + 'static,
    {
        let handler = Arc::new(handler);
        let data_streams = self.data_streams.clone();
        let lifetime = self.lifetime.clone();
        self.jobs.insert(
            job.name.to_string(),
            Arc::new(move |launch: JobLaunch| {
                let handler = handler.clone();
                let data_streams = data_streams.clone();
                let request = match serde_json::from_slice::<J::Request>(&launch.payload) {
                    Ok(request) => request,
                    Err(err) => {
                        send_job_err::<J>(launch, None, Some(err.to_string()));
                        return;
                    }
                };

                spawn_mounted(lifetime.clone(), async move {
                    match handler(
                        request,
                        JobCtx::new_runtime_with_cancellation(
                            launch.req_id,
                            data_streams,
                            launch.cancellation.clone(),
                        ),
                    )
                    .await
                    {
                        Ok(ok) => match serde_json::to_vec(&ok) {
                            Ok(payload) => {
                                let _ = launch.tx.send(AsyncMessage::JobOk {
                                    job_name: J::NAME.to_string(),
                                    req_id: launch.req_id,
                                    payload,
                                    on_ok: launch.on_ok,
                                    resource: launch.resource,
                                });
                                (launch.wake)();
                            }
                            Err(err) => send_job_err::<J>(launch, None, Some(err.to_string())),
                        },
                        Err(err) => {
                            let (payload, message) = serde_json::to_vec(&err)
                                .ok()
                                .map(|payload| (Some(payload), None))
                                .unwrap_or_else(|| {
                                    (None, Some("job error serialization failed".into()))
                                });
                            send_job_err::<J>(launch, payload, message);
                        }
                    }
                });
            }),
        );
    }

    pub fn register_service<S, F, Fut>(&mut self, service: ServiceType<S>, starter: F)
    where
        S: ServiceSpec + 'static,
        F: Fn(S::Config, fission_core::ServiceCtx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Box<dyn ServiceRunner<S>>, S::StartErr>> + 'static,
    {
        let starter = Arc::new(starter);
        let lifetime = self.lifetime.clone();
        let data_streams = self.data_streams.clone();
        self.services.insert(
            service.name.to_string(),
            Arc::new(move |launch: ServiceLaunch| {
                let lifetime = lifetime.clone();
                let (control_tx, mut control_rx) = async_mpsc::unbounded();
                let starter = starter.clone();
                let data_streams = data_streams.clone();
                let service_name = launch.service_name.clone();
                let slot_key = launch.slot_key.clone();
                let instance_id = launch.instance_id;
                let resource = launch.resource.clone();
                let tx = launch.tx.clone();
                let wake = launch.wake.clone();

                wasm_bindgen_futures::spawn_local(async move {
                    let config = match serde_json::from_slice::<S::Config>(&launch.config) {
                        Ok(config) => config,
                        Err(error) => {
                            let _ = tx.send(AsyncMessage::ServiceStartFailed {
                                service_name,
                                slot_key,
                                instance_id,
                                payload: None,
                                message: Some(error.to_string()),
                                resource,
                            });
                            wake();
                            return;
                        }
                    };

                    let tx_for_emit = tx.clone();
                    let wake_for_emit = wake.clone();
                    let service_name_for_emit = service_name.clone();
                    let slot_key_for_emit = slot_key.clone();
                    let resource_for_emit = resource.clone();
                    let emit = Arc::new(move |payload: Vec<u8>| {
                        let tx = tx_for_emit.clone();
                        let wake = wake_for_emit.clone();
                        let service_name = service_name_for_emit.clone();
                        let slot_key = slot_key_for_emit.clone();
                        let resource = resource_for_emit.clone();
                        Box::pin(async move {
                            tx.send(AsyncMessage::ServiceEvent {
                                service_name,
                                slot_key,
                                instance_id,
                                payload,
                                resource,
                            })
                            .map_err(|error| error.to_string())?;
                            wake();
                            Ok(())
                        }) as fission_core::BoxFuture<Result<(), String>>
                    });
                    let ctx = ServiceCtx::<S>::new_runtime(
                        service_name.clone(),
                        slot_key.clone(),
                        instance_id,
                        data_streams,
                        emit,
                    );

                    let Some(started) = while_mounted(&lifetime, starter(config, ctx.clone())).await else {
                        return;
                    };
                    let mut runner = match started {
                        Ok(runner) => {
                            let _ = tx.send(AsyncMessage::ServiceStarted {
                                service_name: service_name.clone(),
                                slot_key: slot_key.clone(),
                                instance_id,
                                resource: resource.clone(),
                            });
                            wake();
                            runner
                        }
                        Err(error) => {
                            let (payload, message) = serde_json::to_vec(&error)
                                .ok()
                                .map(|payload| (Some(payload), None))
                                .unwrap_or_else(|| {
                                    (
                                        None,
                                        Some("service start error serialization failed".into()),
                                    )
                                });
                            let _ = tx.send(AsyncMessage::ServiceStartFailed {
                                service_name,
                                slot_key,
                                instance_id,
                                payload,
                                message,
                                resource,
                            });
                            wake();
                            return;
                        }
                    };

                    while let Some(Some(message)) = while_mounted(&lifetime, control_rx.next()).await {
                        match message {
                            ServiceControlMessage::Command {
                                req_id,
                                payload,
                                on_ok,
                                on_err,
                            } => {
                                let command = match serde_json::from_slice::<S::Command>(&payload) {
                                    Ok(command) => command,
                                    Err(error) => {
                                        let _ = tx.send(AsyncMessage::ServiceCommandErr {
                                            service_name: service_name.clone(),
                                            slot_key: slot_key.clone(),
                                            instance_id,
                                            req_id,
                                            payload: None,
                                            on_err,
                                            message: Some(error.to_string()),
                                            resource: resource.clone(),
                                        });
                                        wake();
                                        continue;
                                    }
                                };

                                let Some(result) = while_mounted(&lifetime, runner.on_command(command, ctx.clone())).await else {
                                    break;
                                };
                                match result {
                                    Ok(result) => {
                                        let message = match serde_json::to_vec(&result) {
                                            Ok(payload) => AsyncMessage::ServiceCommandOk {
                                                service_name: service_name.clone(),
                                                slot_key: slot_key.clone(),
                                                instance_id,
                                                req_id,
                                                payload: Some(payload),
                                                on_ok,
                                                resource: resource.clone(),
                                            },
                                            Err(error) => AsyncMessage::ServiceCommandErr {
                                                service_name: service_name.clone(),
                                                slot_key: slot_key.clone(),
                                                instance_id,
                                                req_id,
                                                payload: None,
                                                on_err,
                                                message: Some(format!(
                                                    "service command result serialization failed: {error}"
                                                )),
                                                resource: resource.clone(),
                                            },
                                        };
                                        let _ = tx.send(message);
                                    }
                                    Err(error) => {
                                        let (payload, message) = serde_json::to_vec(&error)
                                            .ok()
                                            .map(|payload| (Some(payload), None))
                                            .unwrap_or_else(|| {
                                                (
                                                    None,
                                                    Some(
                                                        "service command error serialization failed"
                                                            .into(),
                                                    ),
                                                )
                                            });
                                        let _ = tx.send(AsyncMessage::ServiceCommandErr {
                                            service_name: service_name.clone(),
                                            slot_key: slot_key.clone(),
                                            instance_id,
                                            req_id,
                                            payload,
                                            on_err,
                                            message,
                                            resource: resource.clone(),
                                        });
                                    }
                                }
                                wake();
                            }
                            ServiceControlMessage::Stop => break,
                        }
                    }

                    runner.on_stop(ctx).await;
                    if lifetime.is_cancelled() {
                        return;
                    }
                    let _ = tx.send(AsyncMessage::ServiceStopped {
                        service_name,
                        slot_key,
                        instance_id,
                        resource,
                    });
                    wake();
                });

                RunningServiceHandle {
                    instance_id: launch.instance_id,
                    control_tx: ServiceControlSender { inner: control_tx },
                }
            }),
        );
    }

    pub fn spawn_job(
        &self,
        job_name: &str,
        inline: Option<InlineJob>,
        req_id: u64,
        payload: Vec<u8>,
        on_ok: Option<ActionEnvelope>,
        on_err: Option<ActionEnvelope>,
        resource: Option<ResourceExecutionContext>,
        tx: &mpsc::Sender<AsyncMessage>,
        wake: WakeFn,
    ) -> bool {
        let handler = if inline.is_none() {
            let Some(handler) = self.jobs.get(job_name) else {
                return false;
            };
            Some(handler.clone())
        } else {
            None
        };
        let cancellation = JobCancellationToken::new();
        self.job_cancellations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(req_id, cancellation.clone());
        let launch = JobLaunch {
            req_id,
            cancellation,
            payload,
            on_ok,
            on_err,
            resource,
            tx: tx.clone(),
            wake,
        };
        let Some(inline) = inline else {
            let Some(handler) = handler else {
                return false;
            };
            handler(launch);
            return true;
        };
        let data_streams = self.data_streams.clone();
        let name = job_name.to_string();
        spawn_mounted(self.lifetime.clone(), async move {
            match inline
                .run(
                    launch.payload,
                    JobCtx::new_runtime_with_cancellation(
                        launch.req_id,
                        data_streams,
                        launch.cancellation.clone(),
                    ),
                )
                .await
            {
                Ok(payload) => {
                    let _ = launch.tx.send(AsyncMessage::JobOk {
                        job_name: name,
                        req_id: launch.req_id,
                        payload,
                        on_ok: launch.on_ok,
                        resource: launch.resource,
                    });
                }
                Err(error) => {
                    let _ = launch.tx.send(AsyncMessage::JobErr {
                        job_name: name,
                        req_id: launch.req_id,
                        payload: error.payload,
                        on_err: launch.on_err,
                        message: error.message,
                        resource: launch.resource,
                    });
                }
            }
            (launch.wake)();
        });
        true
    }

    /// Requests cooperative cancellation of the app job with this request id.
    ///
    /// The result stays registered until its completion message is drained, so
    /// the shell can suppress a completion that races with cancellation.
    pub fn cancel_job(&self, req_id: u64) -> bool {
        let cancellation = self
            .job_cancellations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&req_id)
            .cloned();
        let Some(cancellation) = cancellation else {
            return false;
        };
        cancellation.cancel();
        true
    }

    /// Removes the completed job registration and reports whether it was cancelled.
    pub fn finish_job(&self, req_id: u64) -> bool {
        self.job_cancellations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&req_id)
            .is_some_and(|cancellation| cancellation.is_cancelled())
    }

    /// Signals cancellation to all jobs owned by this host.
    pub fn cancel_all_jobs(&self) {
        let jobs = std::mem::take(
            &mut *self
                .job_cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for token in jobs.into_values() {
            token.cancel();
        }
    }

    pub fn spawn_capability(
        &self,
        capability_name: &str,
        req_id: u64,
        payload: Vec<u8>,
        on_ok: Option<ActionEnvelope>,
        on_err: Option<ActionEnvelope>,
        resource: Option<ResourceExecutionContext>,
        tx: &mpsc::Sender<AsyncMessage>,
        wake: WakeFn,
    ) -> bool {
        let Some(handler) = self.operations.get(capability_name) else {
            return false;
        };
        handler(CapabilityLaunch {
            req_id,
            payload,
            on_ok,
            on_err,
            resource,
            tx: tx.clone(),
            wake,
        });
        true
    }

    pub fn spawn_service(
        &self,
        service_name: &str,
        slot_key: &str,
        instance_id: u64,
        config: Vec<u8>,
        resource: Option<ResourceExecutionContext>,
        tx: &mpsc::Sender<AsyncMessage>,
        wake: WakeFn,
    ) -> Option<RunningServiceHandle> {
        let spawner = self.services.get(service_name)?;
        Some(spawner(ServiceLaunch {
            service_name: service_name.to_string(),
            slot_key: slot_key.to_string(),
            instance_id,
            config,
            resource,
            tx: tx.clone(),
            wake,
        }))
    }
}

fn send_job_err<J: JobSpec>(launch: JobLaunch, payload: Option<Vec<u8>>, message: Option<String>) {
    let _ = launch.tx.send(AsyncMessage::JobErr {
        job_name: J::NAME.to_string(),
        req_id: launch.req_id,
        payload,
        on_err: launch.on_err,
        message,
        resource: launch.resource,
    });
    (launch.wake)();
}

fn send_capability_err(
    capability_name: String,
    launch: CapabilityLaunch,
    payload: Option<Vec<u8>>,
    message: Option<String>,
) {
    let _ = launch.tx.send(AsyncMessage::CapabilityErr {
        capability_name,
        req_id: launch.req_id,
        payload,
        on_err: launch.on_err,
        message,
        resource: launch.resource,
    });
    (launch.wake)();
}

#[cfg(test)]
mod tests {
    use super::{
        AsyncMessage, AsyncRegistry, ServiceControlMessage, ServiceSpec, ServiceType, WakeFn,
    };
    use fission_core::{
        BoxFuture, CapabilityType, OperationCapability, ServiceCtx, ServiceRunner, ServiceSlot,
    };
    use futures_util::StreamExt;
    use serde::{Deserialize, Serialize};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

    wasm_bindgen_test_configure!(run_in_browser);

    struct EchoService;

    #[derive(Serialize, Deserialize)]
    struct EchoConfig;

    #[derive(Serialize, Deserialize)]
    enum EchoCommand {
        Echo(String),
    }

    #[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
    enum EchoEvent {
        Ready,
        Echoed(String),
    }

    impl ServiceSpec for EchoService {
        type Config = EchoConfig;
        type Command = EchoCommand;
        type CommandOk = String;
        type CommandErr = String;
        type Event = EchoEvent;
        type StartErr = String;
        const NAME: &'static str = "wasm-echo-service";
    }

    const ECHO_SERVICE: ServiceType<EchoService> = ServiceType::new("wasm-echo-service");

    struct SyncPreflightCapability;

    impl OperationCapability for SyncPreflightCapability {
        type Request = ();
        type Ok = ();
        type Err = String;
    }

    const SYNC_PREFLIGHT_CAPABILITY: CapabilityType<SyncPreflightCapability> =
        CapabilityType::new("wasm-sync-preflight");

    struct EchoRunner;

    impl ServiceRunner<EchoService> for EchoRunner {
        fn on_command(
            &mut self,
            command: EchoCommand,
            ctx: ServiceCtx<EchoService>,
        ) -> BoxFuture<Result<String, String>> {
            Box::pin(async move {
                let EchoCommand::Echo(value) = command;
                ctx.emit(EchoEvent::Echoed(value.clone()))
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(value)
            })
        }

        fn on_stop(self: Box<Self>, _ctx: ServiceCtx<EchoService>) -> BoxFuture<()> {
            Box::pin(async {})
        }
    }

    async fn next_message(
        messages: &mpsc::Receiver<AsyncMessage>,
        wake_rx: &mut futures_channel::mpsc::UnboundedReceiver<()>,
    ) -> AsyncMessage {
        loop {
            let _ = wake_rx.next().await;
            match messages.try_recv() {
                Ok(message) => return message,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    panic!("service message channel disconnected")
                }
            }
        }
    }

    #[wasm_bindgen_test]
    async fn wasm_services_start_emit_handle_commands_and_stop() {
        let mut registry = AsyncRegistry::new();
        registry.register_service(
            ECHO_SERVICE,
            |_config: EchoConfig, ctx: ServiceCtx<EchoService>| async move {
                ctx.emit(EchoEvent::Ready)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(Box::new(EchoRunner) as Box<dyn ServiceRunner<EchoService>>)
            },
        );

        let (message_tx, message_rx) = mpsc::channel();
        let (wake_tx, mut wake_rx) = futures_channel::mpsc::unbounded();
        let wake: WakeFn = Arc::new(move || {
            let _ = wake_tx.unbounded_send(());
        });
        let handle = registry
            .spawn_service(
                ECHO_SERVICE.name,
                ServiceSlot::singleton(ECHO_SERVICE).slot_key(),
                7,
                serde_json::to_vec(&EchoConfig).unwrap(),
                None,
                &message_tx,
                wake,
            )
            .expect("registered wasm service");

        let first = next_message(&message_rx, &mut wake_rx).await;
        let second = next_message(&message_rx, &mut wake_rx).await;
        assert!(
            matches!(first, AsyncMessage::ServiceStarted { instance_id: 7, .. })
                || matches!(second, AsyncMessage::ServiceStarted { instance_id: 7, .. })
        );
        assert!(
            matches!(first, AsyncMessage::ServiceEvent { payload, .. } if serde_json::from_slice::<EchoEvent>(&payload).ok() == Some(EchoEvent::Ready))
                || matches!(second, AsyncMessage::ServiceEvent { payload, .. } if serde_json::from_slice::<EchoEvent>(&payload).ok() == Some(EchoEvent::Ready))
        );

        assert!(handle
            .control_tx
            .send(ServiceControlMessage::Command {
                req_id: 9,
                payload: serde_json::to_vec(&EchoCommand::Echo("hello".into())).unwrap(),
                on_ok: None,
                on_err: None,
            })
            .is_ok());

        let first = next_message(&message_rx, &mut wake_rx).await;
        let second = next_message(&message_rx, &mut wake_rx).await;
        assert!(
            matches!(&first, AsyncMessage::ServiceCommandOk { req_id: 9, payload: Some(payload), .. } if serde_json::from_slice::<String>(payload).ok().as_deref() == Some("hello"))
                || matches!(&second, AsyncMessage::ServiceCommandOk { req_id: 9, payload: Some(payload), .. } if serde_json::from_slice::<String>(payload).ok().as_deref() == Some("hello"))
        );
        assert!(
            matches!(first, AsyncMessage::ServiceEvent { payload, .. } if serde_json::from_slice::<EchoEvent>(&payload).ok() == Some(EchoEvent::Echoed("hello".into())))
                || matches!(second, AsyncMessage::ServiceEvent { payload, .. } if serde_json::from_slice::<EchoEvent>(&payload).ok() == Some(EchoEvent::Echoed("hello".into())))
        );

        assert!(handle.control_tx.send(ServiceControlMessage::Stop).is_ok());
        assert!(matches!(
            next_message(&message_rx, &mut wake_rx).await,
            AsyncMessage::ServiceStopped { instance_id: 7, .. }
        ));
    }

    #[wasm_bindgen_test]
    async fn disposing_one_host_drops_only_its_pending_operations() {
        struct Guard(
            u8,
            futures_channel::mpsc::UnboundedSender<(u8, &'static str)>,
        );
        impl Drop for Guard {
            fn drop(&mut self) {
                self.1.unbounded_send((self.0, "dropped")).unwrap();
            }
        }
        let (events, mut rx) = futures_channel::mpsc::unbounded();
        let host = |id| {
            let mut registry = AsyncRegistry::new();
            let cleanup = events.clone();
            registry.on_shutdown(move || cleanup.unbounded_send((id, "cleanup")).unwrap());
            let tx = events.clone();
            registry.register_operation_capability(SYNC_PREFLIGHT_CAPABILITY, move |(), _| {
                let guard = Guard(id, tx.clone());
                async move {
                    guard.1.unbounded_send((id, "started")).unwrap();
                    std::future::pending::<()>().await;
                    drop(guard);
                    Ok(())
                }
            });
            let (tx, _) = mpsc::channel();
            assert!(registry.spawn_capability(
                SYNC_PREFLIGHT_CAPABILITY.name,
                1,
                b"null".to_vec(),
                None,
                None,
                None,
                &tx,
                Arc::new(|| panic!("late wake"))
            ));
            registry
        };
        let first = host(1);
        assert_eq!(rx.next().await, Some((1, "started")));
        let second = host(2);
        assert_eq!(rx.next().await, Some((2, "started")));
        drop(first);
        assert_eq!(rx.next().await, Some((1, "cleanup")));
        assert_eq!(rx.next().await, Some((1, "dropped")));
        drop(second);
        assert_eq!(rx.next().await, Some((2, "cleanup")));
        assert_eq!(rx.next().await, Some((2, "dropped")));
    }

    #[wasm_bindgen_test]
    async fn browser_window_command_reports_typed_unsupported_without_a_window_shell() {
        use fission_core::{WindowCommand, WindowControlError, WINDOW_CONTROL};
        let mut registry = AsyncRegistry::new();
        crate::web_host::register_browser_capabilities(&mut registry, false);
        let (tx, rx) = mpsc::channel();
        let (wake_tx, mut wake_rx) = futures_channel::mpsc::unbounded();
        assert!(registry.spawn_capability(
            WINDOW_CONTROL.name,
            7,
            serde_json::to_vec(&WindowCommand::Minimize).unwrap(),
            None,
            None,
            None,
            &tx,
            Arc::new(move || {
                let _ = wake_tx.unbounded_send(());
            }),
        ));
        let AsyncMessage::CapabilityErr {
            req_id: 7,
            payload: Some(payload),
            ..
        } = next_message(&rx, &mut wake_rx).await
        else {
            panic!("expected a typed window-control error");
        };
        assert_eq!(
            serde_json::from_slice::<WindowControlError>(&payload).unwrap(),
            WindowControlError::Unsupported
        );
    }

    #[wasm_bindgen_test]
    async fn operation_sync_preflight_runs_before_async_continuation_is_scheduled() {
        let preflight_ran = Arc::new(AtomicBool::new(false));
        let continuation_ran = Arc::new(AtomicBool::new(false));
        let mut registry = AsyncRegistry::new();
        let preflight_ran_in_callback = Arc::clone(&preflight_ran);
        let continuation_ran_in_handler = Arc::clone(&continuation_ran);
        registry.register_operation_capability_with_sync_preflight(
            SYNC_PREFLIGHT_CAPABILITY,
            move |_| {
                preflight_ran_in_callback.store(true, Ordering::SeqCst);
                Ok::<_, String>(())
            },
            move |(), (), _ctx| {
                let continuation_ran = Arc::clone(&continuation_ran_in_handler);
                async move {
                    continuation_ran.store(true, Ordering::SeqCst);
                    Ok::<_, String>(())
                }
            },
        );

        let (message_tx, message_rx) = mpsc::channel();
        let (wake_tx, mut wake_rx) = futures_channel::mpsc::unbounded();
        let wake: WakeFn = Arc::new(move || {
            let _ = wake_tx.unbounded_send(());
        });
        assert!(registry.spawn_capability(
            SYNC_PREFLIGHT_CAPABILITY.name,
            11,
            serde_json::to_vec(&()).unwrap(),
            None,
            None,
            None,
            &message_tx,
            wake,
        ));

        assert!(preflight_ran.load(Ordering::SeqCst));
        assert!(!continuation_ran.load(Ordering::SeqCst));
        assert!(matches!(
            next_message(&message_rx, &mut wake_rx).await,
            AsyncMessage::CapabilityOk {
                req_id: 11,
                capability_name,
                ..
            } if capability_name == SYNC_PREFLIGHT_CAPABILITY.name
        ));
        assert!(continuation_ran.load(Ordering::SeqCst));
    }
}
