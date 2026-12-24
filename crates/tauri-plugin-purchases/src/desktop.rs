use serde::de::DeserializeOwned;
use tauri::{AppHandle, Runtime, plugin::PluginApi};

use crate::{Error, Result, Setup, Status};

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Purchases<R> {
    Purchases(app.clone())
}

/// A desktop's stand-in: every call says there is no store here.
pub struct Purchases<R: Runtime>(#[allow(dead_code)] AppHandle<R>);

#[allow(clippy::unused_self)] // the phone's methods take `&self`; callers must not care which
impl<R: Runtime> Purchases<R> {
    /// # Errors
    /// Always [`Error::NoStore`].
    pub fn configure(&self, _setup: &Setup) -> Result<()> {
        Err(Error::NoStore)
    }

    /// # Errors
    /// Always [`Error::NoStore`].
    pub fn status(&self) -> Result<Status> {
        Err(Error::NoStore)
    }

    /// # Errors
    /// Always [`Error::NoStore`].
    pub fn start_trial(&self) -> Result<Status> {
        Err(Error::NoStore)
    }

    /// # Errors
    /// Always [`Error::NoStore`].
    pub fn buy(&self) -> Result<Status> {
        Err(Error::NoStore)
    }

    /// # Errors
    /// Always [`Error::NoStore`].
    pub fn restore(&self) -> Result<Status> {
        Err(Error::NoStore)
    }
}
