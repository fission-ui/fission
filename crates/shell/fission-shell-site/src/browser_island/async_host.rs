use fission_core::Runtime;
use fission_shell::async_host::effects::{
    drain_effect_results, process_pending_effects, ActiveServiceHandle, ServiceBindingKey,
    ServiceKey,
};
use fission_shell::async_host::{AsyncMessage, AsyncRegistry, WakeFn};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

pub(super) trait IslandEffects {
    fn registry(&mut self) -> &mut AsyncRegistry;
    fn dropped_files(&self, mount_id: &str) -> Result<Vec<fission_core::PickedFile>, String>;
    fn process(&mut self, runtime: &mut Runtime);
    fn complete(&mut self, runtime: &mut Runtime) -> bool;
}

pub(super) struct IslandAsyncHost {
    registry: AsyncRegistry,
    tx: mpsc::Sender<AsyncMessage>,
    rx: mpsc::Receiver<AsyncMessage>,
    wake: WakeFn,
    services: HashMap<ServiceKey, ActiveServiceHandle>,
    bindings: HashMap<ServiceBindingKey, fission_core::ServiceBindings>,
    next_service_instance: u64,
}

impl IslandAsyncHost {
    pub(super) fn new(id: String, registry: AsyncRegistry) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            registry,
            tx,
            rx,
            wake: Arc::new(move || wake_browser(&id)),
            services: HashMap::new(),
            bindings: HashMap::new(),
            next_service_instance: 1,
        }
    }
}

impl IslandEffects for IslandAsyncHost {
    fn registry(&mut self) -> &mut AsyncRegistry {
        &mut self.registry
    }

    fn dropped_files(&self, mount_id: &str) -> Result<Vec<fission_core::PickedFile>, String> {
        #[cfg(target_arch = "wasm32")]
        return fission_shell::web_host::take_dropped_files(&self.registry, mount_id);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = mount_id;
            Ok(Vec::new())
        }
    }

    fn process(&mut self, runtime: &mut Runtime) {
        process_pending_effects(
            runtime,
            &self.tx,
            self.wake.clone(),
            &self.registry,
            &mut self.services,
            &mut self.bindings,
            &mut self.next_service_instance,
        );
    }

    fn complete(&mut self, runtime: &mut Runtime) -> bool {
        drain_effect_results(
            runtime,
            &self.rx,
            &self.registry,
            &mut self.services,
            &mut self.bindings,
        )
    }
}

impl Drop for IslandAsyncHost {
    fn drop(&mut self) {
        self.registry.cancel_all_jobs();
        for (_, service) in self.services.drain() {
            service.stop();
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn wake_browser(id: &str) {
    let options = web_sys::CustomEventInit::new();
    options.set_detail(&wasm_bindgen::JsValue::from_str(id));
    if let (Some(window), Ok(event)) = (
        web_sys::window(),
        web_sys::CustomEvent::new_with_event_init_dict("fission:island-wake", &options),
    ) {
        let _ = window.dispatch_event(&event);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn wake_browser(_: &str) {}
