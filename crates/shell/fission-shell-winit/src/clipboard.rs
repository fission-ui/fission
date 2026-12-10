use fission_core::env::Clipboard;
use fission_core::{
    collect_data_stream, single_chunk_data_stream, Bytes, ClipboardContent, ClipboardError,
    ClipboardText, ClipboardWriteTextRequest, CLEAR_CLIPBOARD, READ_CLIPBOARD_CONTENT,
    READ_CLIPBOARD_TEXT, WRITE_CLIPBOARD_CONTENT, WRITE_CLIPBOARD_TEXT,
};
use fission_shell::async_host::AsyncRegistry;
#[cfg(target_os = "ios")]
use objc::{class, msg_send, sel, sel_impl};
#[cfg(target_os = "ios")]
use std::ffi::CStr;
#[cfg(target_os = "ios")]
use std::os::raw::{c_char, c_void};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
pub struct ClipboardHostItem {
    pub content_type: String,
    pub bytes: Bytes,
    pub suggested_name: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum PreparedClipboardWrite {
    Html {
        html: String,
        plain_text: Option<String>,
    },
    PlainText(String),
}

fn content_type_is(content_type: &str, expected: &str) -> bool {
    content_type
        .split(';')
        .next()
        .is_some_and(|media_type| media_type.trim().eq_ignore_ascii_case(expected))
}

fn prepare_clipboard_write(
    items: &[ClipboardHostItem],
) -> Result<PreparedClipboardWrite, ClipboardError> {
    let mut html = None;
    let mut plain_text = None;

    for item in items {
        let destination = if content_type_is(&item.content_type, "text/html") {
            &mut html
        } else if content_type_is(&item.content_type, "text/plain") {
            &mut plain_text
        } else {
            return Err(ClipboardError::new(
                "unsupported",
                format!(
                    "clipboard MIME type `{}` is not supported",
                    item.content_type
                ),
            ));
        };

        if destination.is_some() {
            return Err(ClipboardError::new(
                "invalid_content",
                format!(
                    "clipboard MIME type `{}` appears more than once",
                    item.content_type
                ),
            ));
        }

        *destination = Some(
            String::from_utf8(item.bytes.to_vec())
                .map_err(|error| ClipboardError::new("invalid_text", error.to_string()))?,
        );
    }

    match (html, plain_text) {
        (Some(html), plain_text) => Ok(PreparedClipboardWrite::Html { html, plain_text }),
        (None, Some(plain_text)) => Ok(PreparedClipboardWrite::PlainText(plain_text)),
        (None, None) => Err(ClipboardError::unsupported("write_content_empty")),
    }
}

fn typed_clipboard_items(
    html: Option<String>,
    plain_text: Option<String>,
) -> Vec<ClipboardHostItem> {
    let mut items = Vec::with_capacity(2);
    if let Some(html) = html {
        items.push(ClipboardHostItem {
            content_type: "text/html".into(),
            bytes: Bytes::from(html),
            suggested_name: None,
        });
    }
    if let Some(plain_text) = plain_text {
        items.push(ClipboardHostItem {
            content_type: "text/plain".into(),
            bytes: Bytes::from(plain_text),
            suggested_name: None,
        });
    }
    items
}

pub(crate) fn require_supported_clipboard_content(
    items: Vec<ClipboardHostItem>,
) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
    if items.is_empty() {
        return Err(ClipboardError::unsupported(
            "read_content_no_supported_mime:text/plain,text/html",
        ));
    }
    Ok(items)
}

fn desktop_clipboard_read_content(
    html: Option<String>,
    plain_text: Option<String>,
) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
    require_supported_clipboard_content(typed_clipboard_items(html, plain_text))
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
use arboard::Clipboard as Arboard;

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn html_write_error(error: arboard::Error) -> ClipboardError {
    let message = error.to_string();
    match error {
        arboard::Error::ClipboardNotSupported
        | arboard::Error::ConversionFailure
        | arboard::Error::ContentNotAvailable => {
            ClipboardError::new(
                "unsupported",
                format!("desktop clipboard cannot preserve text/html: {message}"),
            )
        }
        _ => ClipboardError::new(
            "clipboard_write_failed",
            format!("could not write text/html to the desktop clipboard: {message}"),
        ),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn verify_desktop_html_write(
    read_result: Result<String, arboard::Error>,
) -> Result<(), ClipboardError> {
    read_result.map(|_| ()).map_err(html_write_error)
}

#[cfg(target_os = "ios")]
#[link(name = "UIKit", kind = "framework")]
extern "C" {}

pub struct DesktopClipboard {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    system: Arc<Mutex<Option<Arboard>>>,
    memory: Arc<Mutex<String>>,
}

impl DesktopClipboard {
    pub fn new() -> Self {
        Self {
            #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
            system: Arc::new(Mutex::new(Arboard::new().ok())),
            memory: Arc::new(Mutex::new(String::new())),
        }
    }
}

impl Clipboard for DesktopClipboard {
    fn get_text(&self) -> Option<String> {
        #[cfg(target_os = "ios")]
        if let Some(text) = ios_clipboard_text() {
            return Some(text);
        }

        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        if let Ok(mut lock) = self.system.lock() {
            if let Some(cb) = lock.as_mut() {
                if let Ok(text) = cb.get_text() {
                    return Some(text);
                }
            }
        }
        self.memory.lock().ok().map(|text| text.clone())
    }

    fn set_text(&self, text: &str) {
        if let Ok(mut memory) = self.memory.lock() {
            *memory = text.to_string();
        }
        #[cfg(target_os = "ios")]
        ios_set_clipboard_text(text);

        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        if let Ok(mut lock) = self.system.lock() {
            if let Some(cb) = lock.as_mut() {
                let _ = cb.set_text(text);
            }
        }
    }
}

#[cfg(target_os = "ios")]
fn ios_clipboard_text() -> Option<String> {
    unsafe {
        let pasteboard: *mut objc::runtime::Object =
            msg_send![class!(UIPasteboard), generalPasteboard];
        if pasteboard.is_null() {
            return None;
        }
        let string: *mut objc::runtime::Object = msg_send![pasteboard, string];
        if string.is_null() {
            return None;
        }
        let c_string: *const c_char = msg_send![string, UTF8String];
        if c_string.is_null() {
            return None;
        }
        CStr::from_ptr(c_string)
            .to_str()
            .ok()
            .map(ToOwned::to_owned)
    }
}

#[cfg(target_os = "ios")]
fn ios_set_clipboard_text(text: &str) {
    unsafe {
        let pasteboard: *mut objc::runtime::Object =
            msg_send![class!(UIPasteboard), generalPasteboard];
        if pasteboard.is_null() {
            return;
        }
        let string: *mut objc::runtime::Object = msg_send![class!(NSString), alloc];
        let string: *mut objc::runtime::Object = msg_send![
            string,
            initWithBytes: text.as_ptr() as *const c_void
            length: text.len()
            encoding: 4usize
        ];
        let _: () = msg_send![pasteboard, setString: string];
    }
}

#[cfg(target_os = "ios")]
fn ios_clipboard_items() -> Vec<ClipboardHostItem> {
    typed_clipboard_items(ios_clipboard_html(), ios_clipboard_text())
}

#[cfg(target_os = "ios")]
fn ios_clipboard_html() -> Option<String> {
    // SAFETY: These Objective-C messages use UIKit and Foundation objects with
    // valid selectors. The byte slice is bounded by the NSData length, and its
    // pointer remains valid until the data object is released after conversion.
    unsafe {
        let pasteboard: *mut objc::runtime::Object =
            msg_send![class!(UIPasteboard), generalPasteboard];
        if pasteboard.is_null() {
            return None;
        }
        let html_type: *mut objc::runtime::Object = msg_send![
            class!(NSString),
            stringWithUTF8String: b"public.html\0".as_ptr() as *const c_char
        ];
        if html_type.is_null() {
            return None;
        }
        let data: *mut objc::runtime::Object =
            msg_send![pasteboard, dataForPasteboardType: html_type];
        if data.is_null() {
            return None;
        }
        let length: usize = msg_send![data, length];
        if length == 0 {
            return Some(String::new());
        }
        let bytes: *const u8 = msg_send![data, bytes];
        if bytes.is_null() {
            return None;
        }
        String::from_utf8(std::slice::from_raw_parts(bytes, length).to_vec()).ok()
    }
}

#[cfg(target_os = "ios")]
fn ios_set_clipboard_content(
    html: Option<&str>,
    plain_text: Option<&str>,
) -> Result<(), ClipboardError> {
    // SAFETY: The UIKit and Foundation objects are created and used within this
    // call. Input pointers are valid UTF-8 byte buffers for their supplied
    // lengths, and the pasteboard receives an immutable array of item data.
    unsafe {
        let pasteboard: *mut objc::runtime::Object =
            msg_send![class!(UIPasteboard), generalPasteboard];
        if pasteboard.is_null() {
            return Err(ClipboardError::new(
                "clipboard_unavailable",
                "the system clipboard is unavailable",
            ));
        }

        let item: *mut objc::runtime::Object = msg_send![class!(NSMutableDictionary), dictionary];
        if item.is_null() {
            return Err(ClipboardError::new(
                "clipboard_write_failed",
                "could not create a clipboard item",
            ));
        }

        if let Some(html) = html {
            let key: *mut objc::runtime::Object = msg_send![
                class!(NSString),
                stringWithUTF8String: b"public.html\0".as_ptr() as *const c_char
            ];
            let data: *mut objc::runtime::Object = msg_send![
                class!(NSData),
                dataWithBytes: html.as_ptr() as *const c_void
                length: html.len()
            ];
            if key.is_null() || data.is_null() {
                return Err(ClipboardError::new(
                    "clipboard_write_failed",
                    "could not encode text/html for the system clipboard",
                ));
            }
            let _: () = msg_send![item, setObject: data forKey: key];
        }

        if let Some(plain_text) = plain_text {
            let key: *mut objc::runtime::Object = msg_send![
                class!(NSString),
                stringWithUTF8String: b"public.utf8-plain-text\0".as_ptr() as *const c_char
            ];
            let data: *mut objc::runtime::Object = msg_send![
                class!(NSData),
                dataWithBytes: plain_text.as_ptr() as *const c_void
                length: plain_text.len()
            ];
            if key.is_null() || data.is_null() {
                return Err(ClipboardError::new(
                    "clipboard_write_failed",
                    "could not encode text/plain for the system clipboard",
                ));
            }
            let _: () = msg_send![item, setObject: data forKey: key];
        }

        let items: *mut objc::runtime::Object = msg_send![class!(NSArray), arrayWithObject: item];
        let options: *mut objc::runtime::Object = msg_send![class!(NSDictionary), dictionary];
        if items.is_null() || options.is_null() {
            return Err(ClipboardError::new(
                "clipboard_write_failed",
                "could not create system clipboard item list",
            ));
        }
        let _: () = msg_send![pasteboard, setItems: items options: options];
        Ok(())
    }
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

impl ClipboardHost for DesktopClipboard {
    fn read_text(&self) -> Result<ClipboardText, ClipboardError> {
        Ok(ClipboardText {
            text: self.get_text(),
        })
    }

    fn write_text(&self, request: ClipboardWriteTextRequest) -> Result<(), ClipboardError> {
        self.set_text(&request.text);
        Ok(())
    }

    fn read_content(&self) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
        #[cfg(target_os = "ios")]
        {
            let items = ios_clipboard_items();
            if !items.is_empty() {
                return Ok(items);
            }
        }

        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        {
            let mut lock = self
                .system
                .lock()
                .map_err(|_| ClipboardError::new("lock_poisoned", "clipboard lock was poisoned"))?;
            if let Some(clipboard) = lock.as_mut() {
                return desktop_clipboard_read_content(
                    clipboard.get().html().ok(),
                    clipboard.get_text().ok(),
                );
            }
        }

        let text = self
            .memory
            .lock()
            .map_err(|_| ClipboardError::new("lock_poisoned", "clipboard lock was poisoned"))?
            .clone();
        desktop_clipboard_read_content(None, (!text.is_empty()).then_some(text))
    }

    fn write_content(&self, request: Vec<ClipboardHostItem>) -> Result<(), ClipboardError> {
        let content = prepare_clipboard_write(&request)?;

        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        {
            let mut lock = self
                .system
                .lock()
                .map_err(|_| ClipboardError::new("lock_poisoned", "clipboard lock was poisoned"))?;
            let clipboard = lock.as_mut().ok_or_else(|| {
                ClipboardError::new("clipboard_unavailable", "desktop clipboard is unavailable")
            })?;
            match &content {
                PreparedClipboardWrite::Html { html, plain_text } => clipboard
                    .set_html(html.as_str(), plain_text.as_deref())
                    .map_err(html_write_error)?,
                PreparedClipboardWrite::PlainText(text) => {
                    clipboard.set_text(text.as_str()).map_err(|error| {
                        ClipboardError::new("clipboard_write_failed", error.to_string())
                    })?
                }
            }

            // The Windows host can write the plain-text fallback while failing
            // to register the HTML clipboard format. Verify that the requested
            // rich format is present before reporting a successful typed write.
            #[cfg(target_os = "windows")]
            if matches!(&content, PreparedClipboardWrite::Html { .. }) {
                verify_desktop_html_write(clipboard.get().html())?;
            }
        }

        #[cfg(target_os = "ios")]
        match &content {
            PreparedClipboardWrite::Html { html, plain_text } => {
                ios_set_clipboard_content(Some(html), plain_text.as_deref())?;
            }
            PreparedClipboardWrite::PlainText(text) => {
                ios_set_clipboard_content(None, Some(text))?;
            }
        }

        #[cfg(any(target_os = "android", target_arch = "wasm32"))]
        if matches!(&content, PreparedClipboardWrite::Html { .. }) {
            return Err(ClipboardError::unsupported("write_content_text_html"));
        }

        if let Ok(mut memory) = self.memory.lock() {
            *memory = match content {
                PreparedClipboardWrite::Html { plain_text, .. } => plain_text.unwrap_or_default(),
                PreparedClipboardWrite::PlainText(text) => text,
            };
        }
        Ok(())
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        self.set_text("");
        Ok(())
    }
}

/// In-process clipboard host for tests and non-OS environments.
#[derive(Debug, Default)]
pub struct MemoryClipboardHost {
    content: Arc<Mutex<Vec<ClipboardHostItem>>>,
}

impl ClipboardHost for MemoryClipboardHost {
    fn read_text(&self) -> Result<ClipboardText, ClipboardError> {
        let content = self.content.lock().map_err(|_| {
            ClipboardError::new("lock_poisoned", "memory clipboard lock was poisoned")
        })?;
        let text = content
            .iter()
            .find(|item| item.content_type.starts_with("text/plain"))
            .and_then(|item| String::from_utf8(item.bytes.to_vec()).ok());
        Ok(ClipboardText { text })
    }

    fn write_text(&self, request: ClipboardWriteTextRequest) -> Result<(), ClipboardError> {
        let mut content = self.content.lock().map_err(|_| {
            ClipboardError::new("lock_poisoned", "memory clipboard lock was poisoned")
        })?;
        *content = vec![ClipboardHostItem {
            content_type: "text/plain".into(),
            bytes: Bytes::from(request.text),
            suggested_name: None,
        }];
        Ok(())
    }

    fn read_content(&self) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
        self.content
            .lock()
            .map(|content| content.clone())
            .map_err(|_| ClipboardError::new("lock_poisoned", "memory clipboard lock was poisoned"))
    }

    fn write_content(&self, request: Vec<ClipboardHostItem>) -> Result<(), ClipboardError> {
        let mut content = self.content.lock().map_err(|_| {
            ClipboardError::new("lock_poisoned", "memory clipboard lock was poisoned")
        })?;
        *content = request;
        Ok(())
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        let mut content = self.content.lock().map_err(|_| {
            ClipboardError::new("lock_poisoned", "memory clipboard lock was poisoned")
        })?;
        content.clear();
        Ok(())
    }
}

pub(crate) fn register_clipboard_capabilities(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn item(content_type: &str, value: &str) -> ClipboardHostItem {
        ClipboardHostItem {
            content_type: content_type.into(),
            bytes: Bytes::from(value.to_string()),
            suggested_name: None,
        }
    }

    #[test]
    fn typed_clipboard_conversion_keeps_html_and_plain_text() {
        let content = prepare_clipboard_write(&[
            item("text/html; charset=utf-8", "<b>copied</b>"),
            item("text/plain", "copied"),
        ])
        .unwrap();
        assert_eq!(
            content,
            PreparedClipboardWrite::Html {
                html: "<b>copied</b>".into(),
                plain_text: Some("copied".into()),
            }
        );

        let items = typed_clipboard_items(Some("<b>copied</b>".into()), Some("copied".into()));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].content_type, "text/html");
        assert_eq!(items[0].bytes.to_vec().as_slice(), b"<b>copied</b>");
        assert_eq!(items[1].content_type, "text/plain");
        assert_eq!(items[1].bytes.to_vec().as_slice(), b"copied");
    }

    #[test]
    fn typed_clipboard_conversion_preserves_plain_only_fallback() {
        assert_eq!(
            prepare_clipboard_write(&[item("text/plain", "copied")]).unwrap(),
            PreparedClipboardWrite::PlainText("copied".into())
        );
    }

    #[test]
    fn typed_clipboard_conversion_rejects_unpreserved_mime_types() {
        let error = prepare_clipboard_write(&[
            item("text/plain", "copied"),
            item("image/png", "not an image"),
        ])
        .unwrap_err();

        assert_eq!(error.code, "unsupported");
        assert!(error.message.contains("image/png"));
    }

    #[test]
    fn typed_clipboard_conversion_rejects_duplicate_formats() {
        let error = prepare_clipboard_write(&[
            item("text/plain", "first"),
            item("text/plain; charset=utf-8", "second"),
        ])
        .unwrap_err();

        assert_eq!(error.code, "invalid_content");
    }

    #[test]
    fn desktop_clipboard_read_rejects_content_without_supported_mime_types() {
        let error = desktop_clipboard_read_content(None, None).unwrap_err();

        assert_eq!(error.code, "unsupported");
        assert!(error.message.contains("text/plain"));
        assert!(error.message.contains("text/html"));
    }

    #[test]
    fn desktop_clipboard_read_accepts_an_empty_supported_text_item() {
        let items = desktop_clipboard_read_content(None, Some(String::new())).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].content_type, "text/plain");
        assert!(items[0].bytes.is_empty());
    }

    #[test]
    fn memory_clipboard_reads_and_writes_text() {
        let host = MemoryClipboardHost::default();
        host.write_text(ClipboardWriteTextRequest {
            text: "copied".into(),
        })
        .unwrap();
        assert_eq!(host.read_text().unwrap().text.as_deref(), Some("copied"));
        host.clear().unwrap();
        assert_eq!(host.read_text().unwrap().text, None);
    }

    #[test]
    fn desktop_clipboard_host_supports_text_content() {
        let host = DesktopClipboard::new();
        host.write_text(ClipboardWriteTextRequest {
            text: "copied".into(),
        })
        .unwrap();
        let content = ClipboardHost::read_content(&host).unwrap();
        assert_eq!(content[0].content_type, "text/plain");
    }

    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    #[test]
    fn desktop_html_write_verification_accepts_a_native_format() {
        assert!(verify_desktop_html_write(Ok("<b>copied</b>".into())).is_ok());
    }

    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    #[test]
    fn desktop_html_write_verification_rejects_a_missing_native_format() {
        let error =
            verify_desktop_html_write(Err(arboard::Error::ContentNotAvailable)).unwrap_err();

        assert_eq!(error.code, "unsupported");
        assert!(error.message.contains("text/html"));
    }
}
