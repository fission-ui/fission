use super::{java_string, system_service, AndroidHostContext};
use crate::clipboard::{require_supported_clipboard_content, ClipboardHostItem};
use crate::ClipboardHost;
use fission_core::{Bytes, ClipboardError, ClipboardText, ClipboardWriteTextRequest};
use jni::objects::{JObject, JValue};
use jni::{errors::Result as JniResult, JNIEnv};

pub(super) struct AndroidClipboardHost {
    context: AndroidHostContext,
}

impl AndroidClipboardHost {
    pub(super) fn new(context: AndroidHostContext) -> Self {
        Self { context }
    }

    fn with_env<R>(
        &self,
        f: impl for<'env> FnOnce(&mut JNIEnv<'env>, &JObject<'static>) -> JniResult<R>,
    ) -> Result<R, String> {
        // Text input also calls us on an already attached event thread. Release
        // local references after each clipboard operation, not at thread exit.
        self.context
            .with_env(|env, activity| env.with_local_frame(16, |env| f(env, activity)))
    }
}

// The runtime's editing commands and the application's asynchronous clipboard
// capabilities must refer to the same system clipboard.
impl fission_core::env::Clipboard for AndroidClipboardHost {
    fn get_text(&self) -> Option<String> {
        self.read_text().ok()?.text
    }

    fn set_text(&self, text: &str) {
        let _ = self.write_text(ClipboardWriteTextRequest {
            text: text.to_owned(),
        });
    }
}

impl ClipboardHost for AndroidClipboardHost {
    fn read_text(&self) -> Result<ClipboardText, ClipboardError> {
        let text = self
            .read_content()?
            .into_iter()
            .find(|item| clipboard_mime_type(&item.content_type) == "text/plain")
            .and_then(|item| String::from_utf8(item.bytes.to_vec()).ok());
        Ok(ClipboardText { text })
    }

    fn write_text(&self, request: ClipboardWriteTextRequest) -> Result<(), ClipboardError> {
        self.with_env(|env, activity| {
            let clipboard = system_service(env, activity, "clipboard")?;
            let label = env.new_string("Fission")?;
            let label_obj = JObject::from(label);
            let text = env.new_string(&request.text)?;
            let text_obj = JObject::from(text);
            let clip = env
                .call_static_method(
                    "android/content/ClipData",
                    "newPlainText",
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                    &[JValue::Object(&label_obj), JValue::Object(&text_obj)],
                )?
                .l()?;
            env.call_method(
                &clipboard,
                "setPrimaryClip",
                "(Landroid/content/ClipData;)V",
                &[JValue::Object(&clip)],
            )?;
            Ok(())
        })
        .map_err(clipboard_host_error)
    }

    fn read_content(&self) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
        let (content, clip_has_items) = self
            .with_env(|env, activity| {
                let clipboard = system_service(env, activity, "clipboard")?;
                let has_clip = env
                    .call_method(&clipboard, "hasPrimaryClip", "()Z", &[])?
                    .z()?;
                if !has_clip {
                    return Ok((Vec::new(), false));
                }

                let clip = env
                    .call_method(
                        &clipboard,
                        "getPrimaryClip",
                        "()Landroid/content/ClipData;",
                        &[],
                    )?
                    .l()?;
                if clip.as_raw().is_null() {
                    return Ok((Vec::new(), false));
                }

                let item_count = env.call_method(&clip, "getItemCount", "()I", &[])?.i()?;
                let mut content = Vec::new();
                for index in 0..item_count {
                    let item = env
                        .call_method(
                            &clip,
                            "getItemAt",
                            "(I)Landroid/content/ClipData$Item;",
                            &[JValue::Int(index)],
                        )?
                        .l()?;
                    if item.as_raw().is_null() {
                        continue;
                    }

                    let text = env
                        .call_method(&item, "getText", "()Ljava/lang/CharSequence;", &[])?
                        .l()?;
                    if !text.as_raw().is_null() {
                        content.push(ClipboardHostItem {
                            content_type: "text/plain".into(),
                            bytes: Bytes::from(char_sequence_to_string(env, &text)?),
                            suggested_name: None,
                        });
                    }

                    let html = env
                        .call_method(&item, "getHtmlText", "()Ljava/lang/String;", &[])?
                        .l()?;
                    if !html.as_raw().is_null() {
                        content.push(ClipboardHostItem {
                            content_type: "text/html".into(),
                            bytes: Bytes::from(java_string(env, html)?),
                            suggested_name: None,
                        });
                    }
                }
                Ok((content, item_count > 0))
            })
            .map_err(clipboard_host_error)?;
        android_clipboard_read_result(content, clip_has_items)
    }

    fn write_content(&self, request: Vec<ClipboardHostItem>) -> Result<(), ClipboardError> {
        let (text, html) = android_clipboard_text_content(request)?;
        self.with_env(|env, activity| {
                let clipboard = system_service(env, activity, "clipboard")?;
                let label = env.new_string("Clipboard")?;
                let label_obj = JObject::from(label);
                let text = env.new_string(text.as_deref().unwrap_or_default())?;
                let text_obj = JObject::from(text);
                let clip = if let Some(html) = html.as_deref() {
                    let html = env.new_string(html)?;
                    let html_obj = JObject::from(html);
                    env.call_static_method(
                        "android/content/ClipData",
                        "newHtmlText",
                        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/String;)Landroid/content/ClipData;",
                        &[
                            JValue::Object(&label_obj),
                            JValue::Object(&text_obj),
                            JValue::Object(&html_obj),
                        ],
                    )?
                    .l()?
                } else {
                    env.call_static_method(
                        "android/content/ClipData",
                        "newPlainText",
                        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                        &[JValue::Object(&label_obj), JValue::Object(&text_obj)],
                    )?
                    .l()?
                };
                env.call_method(
                    &clipboard,
                    "setPrimaryClip",
                    "(Landroid/content/ClipData;)V",
                    &[JValue::Object(&clip)],
                )?;
                Ok(())
            })
            .map_err(clipboard_host_error)
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        self.write_text(ClipboardWriteTextRequest {
            text: String::new(),
        })
    }
}

fn clipboard_mime_type(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or_default().trim()
}

pub(super) fn android_clipboard_read_result(
    items: Vec<ClipboardHostItem>,
    clip_has_items: bool,
) -> Result<Vec<ClipboardHostItem>, ClipboardError> {
    if clip_has_items {
        require_supported_clipboard_content(items)
    } else {
        Ok(items)
    }
}

pub(super) fn android_clipboard_text_content(
    request: Vec<ClipboardHostItem>,
) -> Result<(Option<String>, Option<String>), ClipboardError> {
    let mut text = None;
    let mut html = None;
    for item in request {
        let mime = clipboard_mime_type(&item.content_type);
        let target = match mime.to_ascii_lowercase().as_str() {
            "text/plain" => &mut text,
            "text/html" => &mut html,
            _ => {
                return Err(ClipboardError::new(
                    "unsupported",
                    format!(
                        "clipboard MIME type `{}` cannot be preserved by this host",
                        item.content_type
                    ),
                ));
            }
        };
        if target.is_some() {
            return Err(ClipboardError::new(
                "duplicate_mime",
                format!("clipboard content contains multiple `{mime}` items"),
            ));
        }
        *target = Some(
            String::from_utf8(item.bytes.to_vec())
                .map_err(|error| ClipboardError::new("invalid_text", error.to_string()))?,
        );
    }

    if text.is_none() && html.is_none() {
        return Err(ClipboardError::unsupported("write_content_empty"));
    }
    Ok((text, html))
}

fn char_sequence_to_string(env: &mut JNIEnv<'_>, value: &JObject<'_>) -> JniResult<String> {
    let string = env
        .call_method(value, "toString", "()Ljava/lang/String;", &[])?
        .l()?;
    java_string(env, string)
}

fn clipboard_host_error(error: String) -> ClipboardError {
    ClipboardError::new("host_error", error)
}
