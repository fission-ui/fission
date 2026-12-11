use super::*;
use std::thread::{self, ThreadId};

type Observations = Arc<Mutex<Vec<(&'static str, ThreadId, bool)>>>;

#[derive(Clone)]
struct CallbackProbe {
    name: &'static str,
    observations: Observations,
}

impl CallbackProbe {
    fn record(&self) {
        self.observations.lock().unwrap().push((
            self.name,
            thread::current().id(),
            tokio::runtime::Handle::try_current().is_ok(),
        ));
    }
}

impl From<CallbackProbe> for Widget {
    fn from(probe: CallbackProbe) -> Self {
        probe.record();
        Text::new(probe.name).into()
    }
}

#[test]
fn configured_stack_override_preserves_request_callback_boundaries() {
    let observations = Observations::default();
    let probe = |name| CallbackProbe {
        name,
        observations: observations.clone(),
    };
    let http = probe("HTTP probe");
    let app = FissionServerApp::new("Test")
        .server_route_widget::<TestState, _>("/probe", "Probe", None, probe("Route probe"))
        .footer_widget::<TestState, _>(probe("Footer probe"))
        .http_handler("GET", "/api/probe", move |_ctx| {
            http.record();
            Ok(ServerResponse::text(200, "text/plain", http.name))
        });
    let config = ServerRuntimeConfig {
        scoped_thread_stack_size_bytes: NonZeroUsize::new(8 * 1024 * 1024),
        ..Default::default()
    };
    let renderer = ServerRenderer::with_config(app, config).unwrap();
    assert_eq!(
        renderer.scoped_thread_stack_size_bytes,
        NonZeroUsize::new(8 * 1024 * 1024)
    );
    let exercise = || {
        let html = renderer
            .handle(ServerRequest::get("/probe"))
            .unwrap()
            .body_string();
        assert!(html.contains("Route probe"));
        assert!(html.contains("Footer probe"));
        let response = renderer.handle(ServerRequest::get("/api/probe")).unwrap();
        assert_eq!(response.body_string(), "HTTP probe");
    };
    let assert_scope = |is_scoped| {
        let seen = std::mem::take(&mut *observations.lock().unwrap());
        for expected in ["Route probe", "Footer probe", "HTTP probe"] {
            assert!(seen.iter().any(|(name, _, _)| *name == expected));
        }
        for (name, callback_thread, has_tokio) in seen {
            assert_eq!(
                callback_thread != thread::current().id(),
                is_scoped,
                "{name}"
            );
            assert!(
                !has_tokio,
                "{name} must not inherit the caller's Tokio runtime"
            );
        }
    };

    exercise();
    assert_scope(false);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async { exercise() });
    assert_scope(true);
}

#[test]
fn scoped_callback_stack_builder_is_optional_and_rejects_zero() {
    let renderer = || ServerRenderer::new(FissionServerApp::new("Test"));
    assert_eq!(renderer().scoped_thread_stack_size_bytes, None);
    assert!(renderer().with_scoped_thread_stack_size(0).is_err());
    assert_eq!(
        renderer()
            .with_scoped_thread_stack_size(4 * 1024 * 1024)
            .unwrap()
            .scoped_thread_stack_size_bytes,
        NonZeroUsize::new(4 * 1024 * 1024)
    );
}
