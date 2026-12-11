use fission_core::{
    Bytes, IncomingFile, IncomingFileHandle, IncomingFileReceived, OpenIncomingFileError,
    OpenIncomingFileRequest, OpenIncomingFileResult, OPEN_INCOMING_FILE,
};
use fission_shell::async_host::AsyncRegistry;
use fission_test_driver::TestEvent;
use futures_core::Stream;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use winit::event_loop::EventLoopProxy;

const MAX_PENDING_INCOMING_FILES: usize = 32;
const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

struct IncomingFileSource {
    stream: Option<fission_core::BoxFissionDataStream>,
    byte_len: Option<u64>,
}

#[derive(Default)]
struct PendingDeliveryQueue {
    deliveries: VecDeque<IncomingFileReceived>,
}

impl PendingDeliveryQueue {
    fn push(&mut self, received: IncomingFileReceived) {
        self.deliveries.push_back(received);
    }

    fn drain(&mut self) -> Vec<IncomingFileReceived> {
        self.deliveries.drain(..).collect()
    }
}

#[derive(Default)]
struct IncomingFileHost {
    sources: Mutex<HashMap<IncomingFileHandle, IncomingFileSource>>,
    deliveries: Mutex<PendingDeliveryQueue>,
    proxy: Mutex<Option<EventLoopProxy<TestEvent>>>,
}

fn host() -> &'static IncomingFileHost {
    static HOST: OnceLock<IncomingFileHost> = OnceLock::new();
    HOST.get_or_init(IncomingFileHost::default)
}

fn next_handle() -> IncomingFileHandle {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    IncomingFileHandle(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A chunked reader used to retain an already-authorized host file descriptor.
pub(crate) struct IncomingFileReadStream {
    reader: Box<dyn Read + Send>,
    chunk_bytes: usize,
    finished: bool,
}

impl IncomingFileReadStream {
    pub(crate) fn new(reader: impl Read + Send + 'static) -> Self {
        Self {
            reader: Box::new(reader),
            chunk_bytes: DEFAULT_CHUNK_BYTES,
            finished: false,
        }
    }
}

impl Stream for IncomingFileReadStream {
    type Item = Result<Bytes, fission_core::FissionDataStreamError>;

    fn poll_next(mut self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.finished {
            return Poll::Ready(None);
        }
        let mut bytes = vec![0; self.chunk_bytes];
        match self.reader.read(&mut bytes) {
            Ok(0) => {
                self.finished = true;
                Poll::Ready(None)
            }
            Ok(read) => {
                bytes.truncate(read);
                Poll::Ready(Some(Ok(Bytes::from(bytes))))
            }
            Err(error) => {
                self.finished = true;
                Poll::Ready(Some(Err(error.into())))
            }
        }
    }
}

/// Queues a native file event while retaining its authorized stream source.
///
/// Hosts open provider-backed URLs before calling this function. The URI or
/// path itself is deliberately not retained or sent through the action API.
pub(crate) fn deliver_native_file(
    name: String,
    content_type: Option<String>,
    byte_len: Option<u64>,
    cold_start: bool,
    stream: fission_core::BoxFissionDataStream,
) -> Result<(), OpenIncomingFileError> {
    let handle = next_handle();
    {
        let mut sources = host().sources.lock().map_err(|_| {
            OpenIncomingFileError::new("host_unavailable", "incoming file host is unavailable")
        })?;
        if sources.len() >= MAX_PENDING_INCOMING_FILES {
            return Err(OpenIncomingFileError::new(
                "too_many_incoming_files",
                "too many incoming files are awaiting application handling",
            ));
        }
        sources.insert(
            handle,
            IncomingFileSource {
                stream: Some(stream),
                byte_len,
            },
        );
    }

    let received = IncomingFileReceived {
        file: IncomingFile {
            handle,
            name,
            content_type,
            byte_len,
            cold_start,
        },
    };
    if let Ok(mut queue) = host().deliveries.lock() {
        queue.push(received);
    } else {
        if let Ok(mut sources) = host().sources.lock() {
            sources.remove(&handle);
        }
        return Err(OpenIncomingFileError::new(
            "host_unavailable",
            "incoming file delivery queue is unavailable",
        ));
    }

    let proxy = host().proxy.lock().ok().and_then(|proxy| proxy.clone());
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(TestEvent::Wake);
    }
    Ok(())
}

/// Installs the runtime wake proxy and replays files queued before startup.
pub(crate) fn install_event_proxy(proxy: EventLoopProxy<TestEvent>) {
    if let Ok(mut current) = host().proxy.lock() {
        *current = Some(proxy.clone());
    }
    let has_pending = host()
        .deliveries
        .lock()
        .map(|queue| !queue.deliveries.is_empty())
        .unwrap_or(false);
    if has_pending {
        let _ = proxy.send_event(TestEvent::Wake);
    }
}

/// Takes all queued host file events for dispatch on the runtime thread.
pub(crate) fn drain_pending() -> Vec<IncomingFileReceived> {
    host()
        .deliveries
        .lock()
        .map(|mut queue| queue.drain())
        .unwrap_or_default()
}

pub(crate) fn register_open_incoming_file(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(
        OPEN_INCOMING_FILE,
        |request: OpenIncomingFileRequest, context| async move {
            let (stream, byte_len) = take_source(request.file)?;
            Ok(OpenIncomingFileResult {
                stream: context.register_data_stream(stream),
                byte_len,
            })
        },
    );
}

fn take_source(
    handle: IncomingFileHandle,
) -> Result<(fission_core::BoxFissionDataStream, Option<u64>), OpenIncomingFileError> {
    let mut sources = host().sources.lock().map_err(|_| {
        OpenIncomingFileError::new("host_unavailable", "incoming file host is unavailable")
    })?;
    let source = sources.get_mut(&handle).ok_or_else(|| {
        OpenIncomingFileError::new(
            "invalid_handle",
            "incoming file access is no longer available",
        )
    })?;
    let stream = source.stream.take().ok_or_else(|| {
        OpenIncomingFileError::new(
            "already_opened",
            "incoming file contents can only be opened once",
        )
    })?;
    let byte_len = source.byte_len;
    sources.remove(&handle);
    Ok((stream, byte_len))
}

#[cfg(test)]
mod tests {
    use super::{
        host, next_handle, take_source, IncomingFileReceived, IncomingFileSource,
        PendingDeliveryQueue,
    };
    use fission_core::{single_chunk_data_stream, Bytes, IncomingFile, IncomingFileHandle};

    #[test]
    fn queued_deliveries_preserve_order_and_startup_context() {
        let mut queue = PendingDeliveryQueue::default();
        queue.push(IncomingFileReceived {
            file: IncomingFile {
                handle: IncomingFileHandle(1),
                name: "launch.pdf".into(),
                cold_start: true,
                ..IncomingFile::default()
            },
        });
        queue.push(IncomingFileReceived {
            file: IncomingFile {
                handle: IncomingFileHandle(2),
                name: "shared.pdf".into(),
                cold_start: false,
                ..IncomingFile::default()
            },
        });

        let delivered = queue.drain();
        assert_eq!(delivered.len(), 2);
        assert!(delivered[0].file.cold_start);
        assert!(!delivered[1].file.cold_start);
        assert!(queue.drain().is_empty());
    }

    #[test]
    fn incoming_file_stream_handle_is_consumed_once() {
        let handle = next_handle();
        host().sources.lock().unwrap().insert(
            handle,
            IncomingFileSource {
                stream: Some(single_chunk_data_stream(Bytes::from_static(b"file bytes"))),
                byte_len: Some(10),
            },
        );

        let (_, byte_len) = take_source(handle).unwrap();
        assert_eq!(byte_len, Some(10));
        assert!(matches!(take_source(handle), Err(error) if error.code == "invalid_handle"));
    }
}
