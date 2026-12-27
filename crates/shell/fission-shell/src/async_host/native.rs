use fission_core::{
    ActionEnvelope, BoxFuture, CapabilityCtx, CapabilityType, DataStreamRegistry,
    DownloadFileRequest, DownloadFileResult, FileSystemError, FileWriteSource, InlineJob,
    JobCancellationToken, JobCtx, JobRef, JobSpec, OperationCapability, ResourceExecutionContext,
    ServiceCtx, ServiceRunner, ServiceSpec, ServiceType, DOWNLOAD_FILE,
};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{mpsc, Arc, Mutex};
use tokio::runtime::{Builder as TokioRuntimeBuilder, Runtime as TokioRuntime};

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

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
pub struct RunningServiceHandle {
    pub instance_id: u64,
    pub control_tx: mpsc::Sender<ServiceControlMessage>,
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

pub struct AsyncRegistry {
    jobs: HashMap<String, Arc<JobHandler>>,
    services: HashMap<String, Arc<ServiceSpawner>>,
    operations: HashMap<String, Arc<CapabilitySpawner>>,
    data_streams: DataStreamRegistry,
    job_cancellations: Mutex<HashMap<u64, JobCancellationToken>>,
}

impl Default for AsyncRegistry {
    fn default() -> Self {
        let mut registry = Self {
            jobs: HashMap::new(),
            services: HashMap::new(),
            operations: HashMap::new(),
            data_streams: DataStreamRegistry::new(),
            job_cancellations: Mutex::new(HashMap::new()),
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
        Fut: Future<Output = Result<C::Ok, C::Err>> + Send + 'static,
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
        Fut: Future<Output = Result<C::Ok, C::Err>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let data_streams = self.data_streams.clone();
        self.operations.insert(
            capability.name.to_string(),
            Arc::new(move |launch: CapabilityLaunch| {
                let handler = handler.clone();
                let name = capability.name.to_string();
                let data_streams = data_streams.clone();
                std::thread::spawn(move || {
                    let runtime = match new_job_runtime() {
                        Ok(runtime) => runtime,
                        Err(err) => {
                            let _ = launch.tx.send(AsyncMessage::CapabilityErr {
                                capability_name: name,
                                req_id: launch.req_id,
                                payload: None,
                                on_err: launch.on_err,
                                message: Some(err),
                                resource: launch.resource,
                            });
                            (launch.wake)();
                            return;
                        }
                    };

                    let request = match serde_json::from_slice::<C::Request>(&launch.payload) {
                        Ok(request) => request,
                        Err(err) => {
                            let _ = launch.tx.send(AsyncMessage::CapabilityErr {
                                capability_name: name,
                                req_id: launch.req_id,
                                payload: None,
                                on_err: launch.on_err,
                                message: Some(err.to_string()),
                                resource: launch.resource,
                            });
                            (launch.wake)();
                            return;
                        }
                    };

                    match runtime.block_on(handler(
                        request,
                        CapabilityCtx::new_runtime(launch.req_id, data_streams),
                    )) {
                        Ok(ok) => match serde_json::to_vec(&ok) {
                            Ok(payload) => {
                                let _ = launch.tx.send(AsyncMessage::CapabilityOk {
                                    capability_name: name,
                                    req_id: launch.req_id,
                                    payload,
                                    on_ok: launch.on_ok,
                                    resource: launch.resource,
                                });
                            }
                            Err(err) => {
                                let _ = launch.tx.send(AsyncMessage::CapabilityErr {
                                    capability_name: name,
                                    req_id: launch.req_id,
                                    payload: None,
                                    on_err: launch.on_err,
                                    message: Some(err.to_string()),
                                    resource: launch.resource,
                                });
                            }
                        },
                        Err(err) => {
                            let (payload, message) = serde_json::to_vec(&err)
                                .ok()
                                .map(|payload| (Some(payload), None))
                                .unwrap_or_else(|| {
                                    (None, Some("capability error serialization failed".into()))
                                });
                            let _ = launch.tx.send(AsyncMessage::CapabilityErr {
                                capability_name: name,
                                req_id: launch.req_id,
                                payload,
                                on_err: launch.on_err,
                                message,
                                resource: launch.resource,
                            });
                        }
                    }

                    (launch.wake)();
                });
            }),
        );
    }

    pub fn register_job<J, F, Fut>(&mut self, job: JobRef<J>, handler: F)
    where
        J: JobSpec,
        F: Fn(J::Request, JobCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<J::Ok, J::Err>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let data_streams = self.data_streams.clone();
        self.jobs.insert(
            job.name.to_string(),
            Arc::new(move |launch: JobLaunch| {
                let handler = handler.clone();
                let data_streams = data_streams.clone();
                std::thread::spawn(move || {
                    let runtime = match new_job_runtime() {
                        Ok(runtime) => runtime,
                        Err(err) => {
                            let _ = launch.tx.send(AsyncMessage::JobErr {
                                job_name: J::NAME.to_string(),
                                req_id: launch.req_id,
                                payload: None,
                                on_err: launch.on_err,
                                message: Some(err),
                                resource: launch.resource,
                            });
                            (launch.wake)();
                            return;
                        }
                    };
                    let request = match serde_json::from_slice::<J::Request>(&launch.payload) {
                        Ok(request) => request,
                        Err(err) => {
                            let _ = launch.tx.send(AsyncMessage::JobErr {
                                job_name: J::NAME.to_string(),
                                req_id: launch.req_id,
                                payload: None,
                                on_err: launch.on_err,
                                message: Some(err.to_string()),
                                resource: launch.resource,
                            });
                            (launch.wake)();
                            return;
                        }
                    };

                    match runtime.block_on(handler(
                        request,
                        JobCtx::new_runtime_with_cancellation(
                            launch.req_id,
                            data_streams,
                            launch.cancellation.clone(),
                        ),
                    )) {
                        Ok(ok) => match serde_json::to_vec(&ok) {
                            Ok(payload) => {
                                let _ = launch.tx.send(AsyncMessage::JobOk {
                                    job_name: J::NAME.to_string(),
                                    req_id: launch.req_id,
                                    payload,
                                    on_ok: launch.on_ok,
                                    resource: launch.resource,
                                });
                            }
                            Err(err) => {
                                let _ = launch.tx.send(AsyncMessage::JobErr {
                                    job_name: J::NAME.to_string(),
                                    req_id: launch.req_id,
                                    payload: None,
                                    on_err: launch.on_err,
                                    message: Some(err.to_string()),
                                    resource: launch.resource,
                                });
                            }
                        },
                        Err(err) => {
                            let (payload, message) = serde_json::to_vec(&err)
                                .ok()
                                .map(|payload| (Some(payload), None))
                                .unwrap_or_else(|| {
                                    (None, Some("job error serialization failed".into()))
                                });
                            let _ = launch.tx.send(AsyncMessage::JobErr {
                                job_name: J::NAME.to_string(),
                                req_id: launch.req_id,
                                payload,
                                on_err: launch.on_err,
                                message,
                                resource: launch.resource,
                            });
                        }
                    }

                    (launch.wake)();
                });
            }),
        );
    }

    pub fn register_service<S, F, Fut>(&mut self, service: ServiceType<S>, starter: F)
    where
        S: ServiceSpec + 'static,
        F: Fn(S::Config, ServiceCtx<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Box<dyn ServiceRunner<S>>, S::StartErr>> + Send + 'static,
    {
        let starter = Arc::new(starter);
        let data_streams = self.data_streams.clone();
        self.services.insert(
            service.name.to_string(),
            Arc::new(move |launch: ServiceLaunch| {
                let (control_tx, control_rx) = mpsc::channel();
                let starter = starter.clone();
                let data_streams = data_streams.clone();
                let tx = launch.tx.clone();
                let wake = launch.wake.clone();
                let service_name = launch.service_name.clone();
                let slot_key = launch.slot_key.clone();
                let resource = launch.resource.clone();
                let instance_id = launch.instance_id;
                let config_bytes = launch.config.clone();

                std::thread::spawn(move || {
                    let runtime = match new_service_runtime() {
                        Ok(runtime) => runtime,
                        Err(err) => {
                            let _ = tx.send(AsyncMessage::ServiceStartFailed {
                                service_name,
                                slot_key,
                                instance_id,
                                payload: None,
                                message: Some(err),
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
                    let emit = Arc::new(move |payload: Vec<u8>| -> BoxFuture<Result<(), String>> {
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
                            .map_err(|err| err.to_string())?;
                            wake();
                            Ok(())
                        })
                    });

                    let ctx = ServiceCtx::<S>::new_runtime(
                        service_name.clone(),
                        slot_key.clone(),
                        instance_id,
                        data_streams,
                        emit,
                    );

                    let config = match serde_json::from_slice::<S::Config>(&config_bytes) {
                        Ok(config) => config,
                        Err(err) => {
                            let _ = tx.send(AsyncMessage::ServiceStartFailed {
                                service_name,
                                slot_key,
                                instance_id,
                                payload: None,
                                message: Some(err.to_string()),
                                resource,
                            });
                            wake();
                            return;
                        }
                    };

                    let mut runner = match runtime.block_on(starter(config, ctx.clone())) {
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
                        Err(err) => {
                            let payload = serde_json::to_vec(&err).ok();
                            let _ = tx.send(AsyncMessage::ServiceStartFailed {
                                service_name,
                                slot_key,
                                instance_id,
                                payload,
                                message: None,
                                resource,
                            });
                            wake();
                            return;
                        }
                    };

                    while let Ok(message) = control_rx.recv() {
                        match message {
                            ServiceControlMessage::Command {
                                req_id,
                                payload,
                                on_ok,
                                on_err,
                            } => {
                                let command = match serde_json::from_slice::<S::Command>(&payload) {
                                    Ok(command) => command,
                                    Err(err) => {
                                        let _ = tx.send(AsyncMessage::ServiceCommandErr {
                                            service_name: service_name.clone(),
                                            slot_key: slot_key.clone(),
                                            instance_id,
                                            req_id,
                                            payload: None,
                                            on_err,
                                            message: Some(err.to_string()),
                                            resource: resource.clone(),
                                        });
                                        wake();
                                        continue;
                                    }
                                };

                                match runtime.block_on(runner.on_command(command, ctx.clone())) {
                                    Ok(ok) => {
                                        let message = match serde_json::to_vec(&ok) {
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
                                    Err(err) => {
                                        let (payload, message) = serde_json::to_vec(&err)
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
                            ServiceControlMessage::Stop => {
                                runtime.block_on(runner.on_stop(ctx.clone()));
                                let _ = tx.send(AsyncMessage::ServiceStopped {
                                    service_name: service_name.clone(),
                                    slot_key: slot_key.clone(),
                                    instance_id,
                                    resource: resource.clone(),
                                });
                                wake();
                                return;
                            }
                        }
                    }

                    runtime.block_on(runner.on_stop(ctx));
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
                    control_tx,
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
        std::thread::spawn(move || {
            let runtime = match new_job_runtime() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = launch.tx.send(AsyncMessage::JobErr {
                        job_name: name,
                        req_id: launch.req_id,
                        payload: None,
                        on_err: launch.on_err,
                        message: Some(error),
                        resource: launch.resource,
                    });
                    (launch.wake)();
                    return;
                }
            };
            match runtime.block_on(inline.run(
                launch.payload,
                JobCtx::new_runtime_with_cancellation(
                    launch.req_id,
                    data_streams,
                    launch.cancellation.clone(),
                ),
            )) {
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

fn new_job_runtime() -> Result<TokioRuntime, String> {
    TokioRuntimeBuilder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| err.to_string())
}

fn new_service_runtime() -> Result<TokioRuntime, String> {
    TokioRuntimeBuilder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|err| err.to_string())
}
