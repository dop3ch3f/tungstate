use serde::de::DeserializeOwned;
use tauri::{
    AppHandle, Runtime,
    plugin::{PluginApi, PluginHandle},
};

use crate::{Result, Setup, Status};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_purchases);

/// Registers the Kotlin or Swift side.
pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<Purchases<R>> {
    #[cfg(target_os = "android")]
    let handle =
        api.register_android_plugin("com.ifeanyiibekie.tungstate.purchases", "PurchasesPlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_purchases)?;
    Ok(Purchases(handle))
}

/// The store, through `RevenueCat`'s phone libraries. Every call waits for the
/// store's answer, so call these from a worker thread, never the main one.
pub struct Purchases<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> Purchases<R> {
    /// Points `RevenueCat` at this build's project. Once per launch, before
    /// anything else; a second call is ignored.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn configure(&self, setup: &Setup) -> Result<()> {
        self.0.run_mobile_plugin::<()>("configure", setup)?;
        Ok(())
    }

    /// What the store says now, or `RevenueCat`'s last answer when offline.
    ///
    /// # Errors
    /// The phone's code failed, or it has never reached the store.
    pub fn status(&self) -> Result<Status> {
        Ok(self.0.run_mobile_plugin("status", ())?)
    }

    /// Takes the free trial item (iPhone), through the store's own sheet.
    ///
    /// # Errors
    /// The phone's code failed, or the store refused.
    pub fn start_trial(&self) -> Result<Status> {
        Ok(self.0.run_mobile_plugin("startTrial", ())?)
    }

    /// Shows the store's sheet for the lifetime purchase, and answers once
    /// it is bought or closed (`cancelled`).
    ///
    /// # Errors
    /// The phone's code failed, or the store refused.
    pub fn buy(&self) -> Result<Status> {
        Ok(self.0.run_mobile_plugin("buy", ())?)
    }

    /// Asks the store again for anything this store account bought before.
    ///
    /// # Errors
    /// The phone's code failed, or the store could not be reached.
    pub fn restore(&self) -> Result<Status> {
        Ok(self.0.run_mobile_plugin("restore", ())?)
    }
}
