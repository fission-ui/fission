use crate::ServerResponse;
use fission_store_sqlite::{
    SQLITE_WEB_BRIDGE, SQLITE_WEB_MODULE, SQLITE_WEB_NOTICE, SQLITE_WEB_OPFS_ASYNC_PROXY,
    SQLITE_WEB_WASM, SQLITE_WEB_WORKER,
};

pub(crate) fn response(path: &str) -> Option<ServerResponse> {
    let filename = path.strip_prefix("/__fission/sqlite/")?;
    let js = "application/javascript; charset=utf-8";
    let (content_type, body) = match filename {
        "fission-sqlite.mjs" => (js, SQLITE_WEB_BRIDGE),
        "fission-sqlite-worker.mjs" => (js, SQLITE_WEB_WORKER),
        "sqlite3.mjs" => (js, SQLITE_WEB_MODULE),
        "sqlite3-opfs-async-proxy.js" => (js, SQLITE_WEB_OPFS_ASYNC_PROXY),
        "sqlite3.wasm" => ("application/wasm", SQLITE_WEB_WASM),
        "NOTICE.txt" => ("text/plain; charset=utf-8", SQLITE_WEB_NOTICE),
        _ => return None,
    };
    Some(ServerResponse::text(200, content_type, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_browser_sqlite_assets_with_correct_content_types() {
        let response = response("/__fission/sqlite/sqlite3.wasm").unwrap();
        assert!(response.body.starts_with(b"\0asm"));
        assert_eq!(
            response.headers,
            vec![("content-type".into(), "application/wasm".into())]
        );
        assert!(super::response("/__fission/sqlite/../sqlite3.wasm").is_none());
    }
}
