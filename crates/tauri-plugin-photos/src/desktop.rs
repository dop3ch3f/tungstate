use std::path::Path;

use serde::de::DeserializeOwned;
use tauri::{AppHandle, Runtime, plugin::PluginApi};

use crate::{
    Access, Asset, Categories, Category, Error, Filter, Network, Order, PixelSize, Removed, Result,
    StoredFile, Summary,
};

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Photos<R> {
    Photos(app.clone())
}

/// A desktop's stand-in: every call says there is no library here.
pub struct Photos<R: Runtime>(#[allow(dead_code)] AppHandle<R>);

#[allow(clippy::unused_self)] // the phone's methods take `&self`; callers must not care which
impl<R: Runtime> Photos<R> {
    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn access(&self) -> Result<Access> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn ask(&self) -> Result<Access> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn summary(&self, _filter: Filter) -> Result<Summary> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn list(&self, _filter: Filter) -> Result<Vec<Asset>> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn export(&self, _id: &str, _to: &Path) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn remove(&self, _ids: &[String]) -> Result<Removed> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn files_access(&self) -> Result<Access> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn ask_files(&self) -> Result<Access> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn categories(&self) -> Result<Categories> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn names(&self, _args: crate::NamesArgs) -> Result<crate::NamePage> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn name_ids(&self) -> Result<Vec<i64>> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn category_files(
        &self,
        _category: Category,
        _first: Option<u32>,
        _order: Order,
    ) -> Result<Vec<StoredFile>> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn share(&self, _paths: Vec<String>) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn open(&self, _path: String) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always [`Error::NoLibrary`].
    pub fn multicast(&self, _on: bool) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: a desktop window has no system bars over it.
    pub fn insets(&self) -> Result<crate::Insets> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: there is no phone here to make pictures with.
    pub fn thumbnail(&self, _path: &str, _size: u32, _out: &Path) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Self::thumbnail`].
    pub fn thumbnail_as(&self, _path: &str, _size: u32, _out: &Path, _how: &str) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: there is no phone decoder here.
    pub fn decode(&self, _path: &str, _out: &Path) -> Result<PixelSize> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: there is no media library here.
    pub fn media_scan(&self, _paths: Vec<String>) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: there is no media library here.
    pub fn photo_ids(&self, _paths: Vec<String>) -> Result<Vec<String>> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: there is no screen lock to hold off here.
    pub fn keep_awake(&self, _on: bool) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always: a desktop app is not suspended in the background.
    pub fn run_began(&self, _notice: &crate::Notice) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn run_progress(&self, _notice: &crate::Notice) -> Result<bool> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn run_ended(&self) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn ask_notifications(&self) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn reading_began(&self, _notice: &crate::Notice) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn reading_progress(&self, _notice: &crate::Notice) -> Result<bool> {
        Err(Error::NoLibrary)
    }

    /// # Errors
    /// Always, as [`Photos::run_began`].
    pub fn reading_ended(&self) -> Result<()> {
        Err(Error::NoLibrary)
    }

    /// A desktop is taken to be on an unmetered line; it has no way to say.
    ///
    /// # Errors
    /// Never; a `Result` as the phone's is.
    #[allow(clippy::unnecessary_wraps)]
    pub fn network(&self) -> Result<Network> {
        Ok(Network {
            online: true,
            metered: false,
        })
    }
}
