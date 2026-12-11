use fission_core::{
    CapabilityCtx, DownloadFileRequest, DownloadFileResult, FileSystemError, FileWriteSource,
};
use futures_core::Stream;

pub(crate) struct DownloadFilePayload {
    pub(crate) filename: String,
    pub(crate) content_type: String,
    pub(crate) chunks: Vec<fission_core::Bytes>,
    pub(crate) byte_len: u64,
}

pub(crate) async fn collect_download_file_payload(
    request: DownloadFileRequest,
    ctx: &CapabilityCtx,
) -> Result<DownloadFilePayload, FileSystemError> {
    let mut chunks = Vec::new();
    let mut byte_len = 0_u64;
    match request.source {
        FileWriteSource::Bytes(bytes) => {
            byte_len = u64::try_from(bytes.len()).map_err(|_| {
                FileSystemError::new(
                    "invalid_length",
                    "download byte length exceeds the supported range",
                )
            })?;
            chunks.push(bytes.into());
        }
        FileWriteSource::Stream(id) => {
            let mut stream = ctx
                .open_data_stream(id)
                .map_err(|error| FileSystemError::new("stream_open_failed", error.to_string()))?;
            while let Some(chunk) =
                std::future::poll_fn(|context| stream.as_mut().poll_next(context)).await
            {
                let chunk = chunk.map_err(|error| {
                    FileSystemError::new("stream_read_failed", error.to_string())
                })?;
                let chunk_len = u64::try_from(chunk.len()).map_err(|_| {
                    FileSystemError::new(
                        "invalid_length",
                        "download byte length exceeds the supported range",
                    )
                })?;
                byte_len = byte_len.checked_add(chunk_len).ok_or_else(|| {
                    FileSystemError::new(
                        "invalid_length",
                        "download byte length exceeds the supported range",
                    )
                })?;
                chunks.push(chunk);
            }
        }
    }

    Ok(DownloadFilePayload {
        filename: request.filename,
        content_type: request.content_type,
        chunks,
        byte_len,
    })
}

pub(crate) async fn download_file_with(
    request: DownloadFileRequest,
    ctx: &CapabilityCtx,
    start_download: impl FnOnce(&DownloadFilePayload) -> Result<(), FileSystemError>,
) -> Result<DownloadFileResult, FileSystemError> {
    let payload = collect_download_file_payload(request, ctx).await?;
    start_download(&payload)?;
    Ok(DownloadFileResult {
        byte_len: payload.byte_len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::{single_chunk_data_stream, DataStreamRegistry};
    use std::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};

    struct NoopWaker;

    impl Wake for NoopWaker {
        fn wake(self: Arc<Self>) {}
    }

    fn run_ready<F: Future>(future: F) -> F::Output {
        let waker = Waker::from(Arc::new(NoopWaker));
        let mut context = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the in-memory stream should complete synchronously"),
        }
    }

    #[test]
    fn streamed_download_payload_preserves_metadata_and_bytes() {
        let ctx = CapabilityCtx::new_runtime(1, DataStreamRegistry::new());
        let stream =
            ctx.register_data_stream(single_chunk_data_stream(b"first\nsecond".as_slice()));
        let expected = b"first\nsecond";
        let result = run_ready(download_file_with(
            DownloadFileRequest {
                filename: "report.txt".into(),
                content_type: "text/plain".into(),
                source: FileWriteSource::Stream(stream),
            },
            &ctx,
            |payload| {
                assert_eq!(payload.filename, "report.txt");
                assert_eq!(payload.content_type, "text/plain");
                let bytes = payload
                    .chunks
                    .iter()
                    .flat_map(|chunk| chunk.iter().copied())
                    .collect::<Vec<_>>();
                assert_eq!(bytes, expected);
                assert_eq!(payload.byte_len, expected.len() as u64);
                Ok(())
            },
        ))
        .unwrap();
        assert_eq!(result.byte_len, expected.len() as u64);
    }
}
