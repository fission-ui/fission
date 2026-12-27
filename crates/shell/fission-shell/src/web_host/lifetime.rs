use crate::async_host::AsyncRegistry;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use web_sys::{AbortController, AbortSignal};

thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static CONTROLLERS: RefCell<HashMap<u64, AbortController>> = RefCell::default();
}

/// A browser signal owned by one async registry. Hand the signal to fetch or
/// another browser API to abort work when that host is removed. Only the key
/// crosses the Send + Sync registration boundary, never the JS handle itself.
#[derive(Clone, Copy)]
pub struct BrowserAbortScope(u64);

impl BrowserAbortScope {
    pub fn new(registry: &mut AsyncRegistry) -> Self {
        let id = NEXT.with(|next| next.replace(next.get() + 1));
        let controller = AbortController::new().expect("browser requires AbortController");
        CONTROLLERS.with(|items| items.borrow_mut().insert(id, controller));
        registry.on_shutdown(move || {
            // Release the borrow before the synchronous JS abort callbacks.
            if let Some(controller) = CONTROLLERS.with(|items| items.borrow_mut().remove(&id)) {
                controller.abort();
            }
        });
        Self(id)
    }

    /// Abort operations already using this scope. New calls to `signal`
    /// receive a fresh signal unless the owning host has been disposed.
    pub fn cancel(self) {
        let previous = CONTROLLERS.with(|items| {
            let mut items = items.borrow_mut();
            let controller = items.get_mut(&self.0)?;
            Some(std::mem::replace(controller, AbortController::new().ok()?))
        });
        if let Some(previous) = previous {
            previous.abort();
        }
    }

    /// Requests made after teardown must not accidentally start new work.
    pub fn signal(self) -> AbortSignal {
        CONTROLLERS
            .with(|items| items.borrow().get(&self.0).map(AbortController::signal))
            .unwrap_or_else(|| {
                let controller = AbortController::new().expect("browser requires AbortController");
                controller.abort();
                controller.signal()
            })
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test]
fn abort_signals_are_isolated_by_registry() {
    let mut first = AsyncRegistry::new();
    let mut second = AsyncRegistry::new();
    let owner = BrowserAbortScope::new(&mut first);
    let active = owner.signal();
    let other = BrowserAbortScope::new(&mut second).signal();
    assert!(!active.aborted());
    owner.cancel();
    assert!(active.aborted());
    let active = owner.signal();
    assert!(!active.aborted());
    drop(first);
    assert!(active.aborted());
    assert!(owner.signal().aborted());
    owner.cancel();
    assert!(owner.signal().aborted());
    assert!(!other.aborted());
    drop(second);
    assert!(other.aborted());
}
