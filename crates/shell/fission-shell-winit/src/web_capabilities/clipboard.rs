use super::{
    await_promise, fissionClipboardReadContent, fissionClipboardReadText,
    fissionClipboardWriteContent, fissionClipboardWriteText, js_error, string_prop,
};
use fission_core::{
    collect_data_stream, single_chunk_data_stream, Bytes, ClipboardContent, ClipboardError,
    ClipboardItem, ClipboardText, CLEAR_CLIPBOARD, READ_CLIPBOARD_CONTENT, READ_CLIPBOARD_TEXT,
    WRITE_CLIPBOARD_CONTENT, WRITE_CLIPBOARD_TEXT,
};
use fission_shell::async_host::AsyncRegistry;
use js_sys::{Array, Object, Reflect, Uint8Array};
use wasm_bindgen::JsValue;

pub(super) fn register_clipboard(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(READ_CLIPBOARD_TEXT, move |(), _| async {
        let value = await_promise(fissionClipboardReadText())
            .await
            .map_err(clipboard_error)?;
        Ok(ClipboardText {
            text: value.as_string(),
        })
    });

    async_registry.register_operation_capability(
        WRITE_CLIPBOARD_TEXT,
        move |request, _| async move {
            await_promise(fissionClipboardWriteText(&request.text))
                .await
                .map_err(clipboard_error)?;
            Ok(())
        },
    );

    async_registry.register_operation_capability(
        READ_CLIPBOARD_CONTENT,
        move |(), ctx| async move {
            let value = await_promise(fissionClipboardReadContent())
                .await
                .map_err(clipboard_error)?;
            let entries = Array::from(&value);
            let mut items = Vec::with_capacity(entries.length() as usize);
            for entry in entries.iter() {
                let raw_content_type = string_prop(&entry, "contentType").ok_or_else(|| {
                    ClipboardError::new(
                        "invalid_clipboard_content",
                        "clipboard item has no content type",
                    )
                })?;
                let content_type =
                    supported_clipboard_content_type(&raw_content_type).ok_or_else(|| {
                        ClipboardError::unsupported(format!("read_content_mime:{raw_content_type}"))
                    })?;
                let value =
                    Reflect::get(&entry, &JsValue::from_str("bytes")).map_err(clipboard_error)?;
                let bytes = Uint8Array::new(&value).to_vec();
                let byte_len = bytes.len() as u64;
                items.push(ClipboardItem {
                    content_type: content_type.into(),
                    byte_len: Some(byte_len),
                    stream: ctx.register_data_stream(single_chunk_data_stream(Bytes::from(bytes))),
                    suggested_name: None,
                });
            }
            Ok(ClipboardContent { items })
        },
    );

    async_registry.register_operation_capability(
        WRITE_CLIPBOARD_CONTENT,
        move |request, ctx| async move {
            let mut requested_items = Vec::with_capacity(request.items.len());
            for item in request.items {
                let stream = ctx.open_data_stream(item.stream).map_err(|error| {
                    ClipboardError::new("stream_open_failed", error.to_string())
                })?;
                let bytes = collect_data_stream(stream).await.map_err(|error| {
                    ClipboardError::new("stream_read_failed", error.to_string())
                })?;
                requested_items.push((item.content_type, bytes));
            }

            let payload = Array::new();
            let mut seen_types = Vec::with_capacity(requested_items.len());
            for (raw_content_type, bytes) in requested_items {
                let Some(content_type) = supported_clipboard_content_type(&raw_content_type) else {
                    return Err(ClipboardError::unsupported(format!(
                        "write_content_mime:{}",
                        raw_content_type
                    )));
                };
                if seen_types.contains(&content_type) {
                    return Err(ClipboardError::unsupported(format!(
                        "write_content_duplicate_mime:{content_type}"
                    )));
                }
                seen_types.push(content_type);

                let browser_item = Object::new();
                Reflect::set(
                    browser_item.as_ref(),
                    &JsValue::from_str("contentType"),
                    &JsValue::from_str(content_type),
                )
                .map_err(clipboard_error)?;
                let bytes = Uint8Array::from(bytes.as_ref());
                Reflect::set(
                    browser_item.as_ref(),
                    &JsValue::from_str("bytes"),
                    bytes.as_ref(),
                )
                .map_err(clipboard_error)?;
                payload.push(browser_item.as_ref());
            }
            await_promise(fissionClipboardWriteContent(&payload))
                .await
                .map_err(clipboard_error)?;
            Ok(())
        },
    );

    async_registry.register_operation_capability(CLEAR_CLIPBOARD, move |(), _| async {
        await_promise(fissionClipboardWriteText(""))
            .await
            .map_err(clipboard_error)?;
        Ok(())
    });
}

pub(super) fn supported_clipboard_content_type(content_type: &str) -> Option<&'static str> {
    let mime_type = content_type.split(';').next().unwrap_or_default().trim();
    if mime_type.eq_ignore_ascii_case("text/plain") {
        Some("text/plain")
    } else if mime_type.eq_ignore_ascii_case("text/html") {
        Some("text/html")
    } else {
        None
    }
}

fn clipboard_error(value: JsValue) -> ClipboardError {
    let (code, message) = js_error(value);
    ClipboardError::new(code, message)
}
