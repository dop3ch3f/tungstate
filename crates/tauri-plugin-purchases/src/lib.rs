//! Buying Tungstate on a phone: one lifetime purchase through the App Store
//! or Google Play, by way of `RevenueCat`'s own Swift and Kotlin libraries.
//!
//! `RevenueCat` checks each purchase with the store, remembers it against an
//! anonymous id, and keeps its answer on the phone so it still holds offline.
//! This crate only forwards: the app's Rust decides what a purchase or a trial
//! unlocks. On desktop every call says there is no store.

use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

pub use models::*;

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

mod error;
mod models;

pub use error::{Error, Result};

#[cfg(desktop)]
pub use desktop::Purchases;
#[cfg(mobile)]
pub use mobile::Purchases;

/// `app.purchases()`, from anything that can reach the app's state.
pub trait PurchasesExt<R: Runtime> {
    fn purchases(&self) -> &Purchases<R>;
}

impl<R: Runtime, T: Manager<R>> PurchasesExt<R> for T {
    fn purchases(&self) -> &Purchases<R> {
        self.state::<Purchases<R>>().inner()
    }
}

/// The plugin, to add to the app's builder.
#[must_use]
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("purchases")
        .setup(|app, api| {
            #[cfg(mobile)]
            let purchases = mobile::init(app, api)?;
            #[cfg(desktop)]
            let purchases = desktop::init(app, api);
            app.manage(purchases);
            Ok(())
        })
        .build()
}
