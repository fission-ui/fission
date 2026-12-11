use crate::file_download::download_file_with;
use fission_core::{DownloadFileRequest, FileSystemError, FileWriteSource, DOWNLOAD_FILE};
use fission_shell::async_host::AsyncRegistry;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function fissionDownloadFile(filename, contentType, chunks) {
  if (!globalThis.URL || typeof URL.createObjectURL !== "function") {
    throw Object.assign(new Error("the browser cannot create a temporary download URL"), { name: "unsupported" });
  }
  const blob = new Blob(chunks, { type: contentType });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.style.display = "none";
  const parent = document.body || document.documentElement;
  if (!parent) {
    URL.revokeObjectURL(url);
    throw Object.assign(new Error("the browser document cannot host a download link"), { name: "unavailable" });
  }
  try {
    parent.appendChild(anchor);
    anchor.click();
  } finally {
    anchor.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = fissionDownloadFile)]
    fn start_browser_download(
        filename: &str,
        content_type: &str,
        chunks: &Array,
    ) -> Result<(), JsValue>;
}

pub(crate) fn register_web_download_file_capability(registry: &mut AsyncRegistry) {
    registry.register_operation_capability(
        DOWNLOAD_FILE,
        |request: DownloadFileRequest, ctx| async move {
            if let Err(error) = validate_metadata(&request.filename, &request.content_type) {
                if let FileWriteSource::Stream(id) = &request.source {
                    ctx.release_data_stream(*id);
                }
                return Err(error);
            }
            download_file_with(request, &ctx, |payload| {
                let chunks = Array::new();
                for chunk in &payload.chunks {
                    let bytes = Uint8Array::from(chunk.as_ref());
                    chunks.push(bytes.as_ref());
                }
                start_browser_download(&payload.filename, &payload.content_type, &chunks).map_err(
                    |error| {
                        FileSystemError::new("download_failed", crate::js_error_to_string(error))
                    },
                )
            })
            .await
        },
    );
}

fn validate_metadata(filename: &str, content_type: &str) -> Result<(), FileSystemError> {
    if filename.trim().is_empty() || filename.chars().any(char::is_control) {
        return Err(FileSystemError::new(
            "invalid_filename",
            "a download needs a non-empty file name without control characters",
        ));
    }
    if content_type.trim().is_empty() || content_type.chars().any(char::is_control) {
        return Err(FileSystemError::new(
            "invalid_content_type",
            "a download needs a non-empty content type without control characters",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_metadata_requires_a_filename_and_content_type() {
        assert_eq!(validate_metadata("report.txt", "text/plain"), Ok(()));
        assert_eq!(
            validate_metadata("  ", "text/plain").unwrap_err().code,
            "invalid_filename"
        );
        assert_eq!(
            validate_metadata("report.txt", "\n").unwrap_err().code,
            "invalid_content_type"
        );
    }
}
