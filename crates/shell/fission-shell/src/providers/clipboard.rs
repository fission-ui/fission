use crate::async_host::AsyncRegistry;
use fission_core::{
    collect_data_stream, single_chunk_data_stream, Bytes, ClipboardContent, ClipboardError,
    ClipboardText, ClipboardWriteTextRequest, CLEAR_CLIPBOARD, READ_CLIPBOARD_CONTENT,
    READ_CLIPBOARD_TEXT, WRITE_CLIPBOARD_CONTENT, WRITE_CLIPBOARD_TEXT,
};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct ClipboardHostItem {
    pub content_type: String,
    pub bytes: Bytes,
    pub suggested_name: Option<String>,
}

/// Host-side clipboard provider used by shell capability registration.
pub trait ClipboardHost: Send + Sync + 'static {
    /// Reads plain text from the host clipboard.
    fn read_text(&self) -> Result<ClipboardText, ClipboardError>;
    /// Writes plain text to the host clipboard.
    fn write_text(&self, request: ClipboardWriteTextRequest) -> Result<(), ClipboardError>;
    /// Reads typed clipboard items from the host clipboard.
    fn read_content(&self) -> Result<Vec<ClipboardHostItem>, ClipboardError>;
    /// Writes typed clipboard items to the host clipboard.
    fn write_content(&self, request: Vec<ClipboardHostItem>) -> Result<(), ClipboardError>;
    /// Clears clipboard content when the host allows apps to do that.
    fn clear(&self) -> Result<(), ClipboardError>;
}

#[doc(hidden)]
pub fn register_clipboard_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn ClipboardHost>,
) {
    let read_text_host = host.clone();
    async_registry.register_operation_capability(READ_CLIPBOARD_TEXT, move |(), _| {
        let host = read_text_host.clone();
        async move { host.read_text() }
    });

    let write_text_host = host.clone();
    async_registry.register_operation_capability(WRITE_CLIPBOARD_TEXT, move |request, _| {
        let host = write_text_host.clone();
        async move { host.write_text(request) }
    });

    let read_content_host = host.clone();
    async_registry.register_operation_capability(READ_CLIPBOARD_CONTENT, move |(), ctx| {
        let host = read_content_host.clone();
        async move {
            let items = host.read_content()?;
            Ok(ClipboardContent {
                items: items
                    .into_iter()
                    .map(|item| {
                        let byte_len = item.bytes.len() as u64;
                        let stream = ctx.register_data_stream(single_chunk_data_stream(item.bytes));
                        fission_core::ClipboardItem {
                            content_type: item.content_type,
                            stream,
                            byte_len: Some(byte_len),
                            suggested_name: item.suggested_name,
                        }
                    })
                    .collect(),
            })
        }
    });

    let write_content_host = host.clone();
    async_registry.register_operation_capability(WRITE_CLIPBOARD_CONTENT, move |request, ctx| {
        let host = write_content_host.clone();
        async move {
            let mut items = Vec::with_capacity(request.items.len());
            for item in request.items {
                let stream = ctx.open_data_stream(item.stream).map_err(|error| {
                    ClipboardError::new("stream_open_failed", error.to_string())
                })?;
                let bytes = collect_data_stream(stream).await.map_err(|error| {
                    ClipboardError::new("stream_read_failed", error.to_string())
                })?;
                items.push(ClipboardHostItem {
                    content_type: item.content_type,
                    bytes,
                    suggested_name: item.suggested_name,
                });
            }
            host.write_content(items)
        }
    });

    async_registry.register_operation_capability(CLEAR_CLIPBOARD, move |(), _| {
        let host = host.clone();
        async move { host.clear() }
    });
}
