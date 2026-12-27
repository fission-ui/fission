//! Explicit provider overrides for both widget and controller islands.
#[cfg(feature = "store")]
use super::{BrowserIslandApp, GlobalState, Widget};
#[cfg(feature = "store")]
use std::sync::Arc;

#[cfg(feature = "store")]
impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    /// Replace the key/value store for this island without replacing its SQL handler.
    pub fn with_store_provider<P>(self, provider: P) -> Self
    where
        P: fission_core::StoreProvider + Send + Sync,
    {
        self.with_async(|registry| {
            fission_shell::store_host::register_store_provider(registry, Arc::new(provider));
        })
    }

    /// Use the same application provider for key/value and SQL operations.
    #[cfg(feature = "store-sql")]
    pub fn with_sql_store_provider<P>(self, provider: P) -> Self
    where
        P: fission_core::SqlStoreProvider + Send + Sync,
    {
        self.with_async(|registry| {
            fission_shell::store_host::register_sql_store_provider(registry, Arc::new(provider));
        })
    }
}
