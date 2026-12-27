use crate::async_host::AsyncRegistry;
use fission_core::{
    VolumeAdjustRequest, VolumeError, VolumeLevel, VolumeSetRequest, VolumeStream,
    ADJUST_VOLUME_LEVEL, GET_VOLUME_LEVEL, SET_VOLUME_LEVEL,
};
use std::sync::Arc;

/// Host-side volume-control provider.
pub trait VolumeHost: Send + Sync + 'static {
    /// Reads the current level and mute state for one logical volume stream.
    fn get_level(&self, stream: VolumeStream) -> Result<VolumeLevel, VolumeError>;
    /// Sets the level and optional mute state for one logical volume stream.
    fn set_level(&self, request: VolumeSetRequest) -> Result<VolumeLevel, VolumeError>;
    /// Adjusts one logical volume stream relative to its current state.
    fn adjust_level(&self, request: VolumeAdjustRequest) -> Result<VolumeLevel, VolumeError>;
}

#[doc(hidden)]
pub fn register_volume_capabilities(async_registry: &mut AsyncRegistry, host: Arc<dyn VolumeHost>) {
    let get_host = host.clone();
    async_registry.register_operation_capability(GET_VOLUME_LEVEL, move |request, _| {
        let host = get_host.clone();
        async move { host.get_level(request) }
    });

    let set_host = host.clone();
    async_registry.register_operation_capability(SET_VOLUME_LEVEL, move |request, _| {
        let host = set_host.clone();
        async move { host.set_level(request) }
    });

    async_registry.register_operation_capability(ADJUST_VOLUME_LEVEL, move |request, _| {
        let host = host.clone();
        async move { host.adjust_level(request) }
    });
}
