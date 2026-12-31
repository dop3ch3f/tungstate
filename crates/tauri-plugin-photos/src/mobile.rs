use std::path::Path;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tauri::{
    AppHandle, Runtime,
    plugin::{PluginApi, PluginHandle},
};

use crate::{
    Access, Asset, Categories, Category, CategoryArgs, Filter, Insets, NamePage, NamesArgs,
    Network, Notice, NoticeAnswer, Order, PathsArgs, PixelSize, Removed, Result, StoredFile,
    Summary,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_photos);

/// Registers the Kotlin or Swift side.
pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<Photos<R>> {
    #[cfg(target_os = "android")]
    let handle =
        api.register_android_plugin("com.ifeanyiibekie.tungstate.photos", "PhotosPlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_photos)?;
    Ok(Photos(handle))
}

/// The photo library, through the phone's own code.
pub struct Photos<R: Runtime>(PluginHandle<R>);

/// Kotlin and Swift answer with an object; the access is its one field.
#[derive(Deserialize)]
struct Answer {
    access: Access,
}

#[derive(Deserialize)]
struct Assets {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Files {
    files: Vec<StoredFile>,
}

#[derive(Deserialize)]
struct RowIds {
    ids: Vec<i64>,
}

#[derive(Serialize)]
struct Export<'a> {
    id: &'a str,
    path: std::borrow::Cow<'a, str>,
}

#[derive(Serialize)]
struct Ids<'a> {
    ids: &'a [String],
}

#[derive(Serialize)]
struct Awake {
    on: bool,
}

#[derive(Serialize)]
struct Decode<'a> {
    path: &'a str,
    out: std::borrow::Cow<'a, str>,
}

#[derive(Deserialize)]
struct PhotoIds {
    ids: Vec<String>,
}

#[derive(Serialize)]
struct Shrink<'a> {
    path: &'a str,
    size: u32,
    out: std::borrow::Cow<'a, str>,
    how: &'a str,
}

impl<R: Runtime> Photos<R> {
    /// # Errors
    /// The phone's code failed.
    pub fn access(&self) -> Result<Access> {
        Ok(self.0.run_mobile_plugin::<Answer>("access", ())?.access)
    }

    /// Shows the system's own question, and answers once it is answered.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn ask(&self) -> Result<Access> {
        Ok(self.0.run_mobile_plugin::<Answer>("ask", ())?.access)
    }

    /// # Errors
    /// The phone's code failed, or access was not given.
    pub fn summary(&self, filter: Filter) -> Result<Summary> {
        Ok(self.0.run_mobile_plugin("summary", filter)?)
    }

    /// Every photo and video the filter covers, favourites included.
    ///
    /// # Errors
    /// The phone's code failed, or access was not given.
    pub fn list(&self, filter: Filter) -> Result<Vec<Asset>> {
        Ok(self.0.run_mobile_plugin::<Assets>("list", filter)?.assets)
    }

    /// Copies one photo or video, untouched, into a file at `to`.
    ///
    /// # Errors
    /// The phone's code failed: the photo is gone, unreadable, or the file
    /// could not be written.
    pub fn export(&self, id: &str, to: &Path) -> Result<()> {
        let path = to.to_string_lossy();
        self.0
            .run_mobile_plugin::<()>("export", Export { id, path })?;
        Ok(())
    }

    /// Asks the person, through the system's own prompt, to remove these.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn remove(&self, ids: &[String]) -> Result<Removed> {
        Ok(self.0.run_mobile_plugin("remove", Ids { ids })?)
    }

    /// Whether the app may read and change all of shared storage, which a
    /// file manager needs ("All files access" on Android 11 and later).
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn files_access(&self) -> Result<Access> {
        Ok(self
            .0
            .run_mobile_plugin::<Answer>("filesAccess", ())?
            .access)
    }

    /// Opens the system's own page for All files access, and answers once
    /// the person is back from it.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn ask_files(&self) -> Result<Access> {
        Ok(self.0.run_mobile_plugin::<Answer>("askFiles", ())?.access)
    }

    /// Counts and sizes for the category tiles.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn categories(&self) -> Result<Categories> {
        Ok(self.0.run_mobile_plugin("categories", ())?)
    }

    /// Every file in one category, by its real path, or only the `first`
    /// few in `order`: a big category takes seconds to list in full, and its
    /// first screenful can be drawn long before.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn category_files(
        &self,
        category: Category,
        first: Option<u32>,
        order: Order,
    ) -> Result<Vec<StoredFile>> {
        let args = CategoryArgs {
            category,
            first,
            order,
        };
        Ok(self
            .0
            .run_mobile_plugin::<Files>("categoryFiles", args)?
            .files)
    }

    /// One page of every file and folder's name, for the search index.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn names(&self, args: NamesArgs) -> Result<NamePage> {
        Ok(self.0.run_mobile_plugin("names", args)?)
    }

    /// The id of every row the system's index holds, so the search index can
    /// drop what has gone.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn name_ids(&self) -> Result<Vec<i64>> {
        Ok(self.0.run_mobile_plugin::<RowIds>("nameIds", ())?.ids)
    }

    /// Offers these files to other apps through the system's share sheet.
    ///
    /// # Errors
    /// The phone's code failed, or a file is outside shared storage.
    pub fn share(&self, paths: Vec<String>) -> Result<()> {
        self.0
            .run_mobile_plugin::<()>("share", PathsArgs { paths })?;
        Ok(())
    }

    /// Opens one file in the app the phone uses for its kind.
    ///
    /// # Errors
    /// The phone's code failed, or no app opens files of this kind.
    pub fn open(&self, path: String) -> Result<()> {
        self.0
            .run_mobile_plugin::<()>("open", PathsArgs { paths: vec![path] })?;
        Ok(())
    }

    /// Holds Wi-Fi multicast open while on, so mDNS answers reach the app.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn multicast(&self, on: bool) -> Result<()> {
        self.0.run_mobile_plugin::<()>("multicast", Awake { on })?;
        Ok(())
    }

    /// The status and navigation bars' heights.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn insets(&self) -> Result<Insets> {
        Ok(self.0.run_mobile_plugin("insets", ())?)
    }

    /// Writes a JPEG of `path` no bigger than `size` on its long side to
    /// `out`, using the phone's own decoders: photos (HEIC too), a video's
    /// frame, an app installer's icon, a song's cover.
    ///
    /// # Errors
    /// The phone's code failed, or it has no picture for this kind of file.
    pub fn thumbnail(&self, path: &str, size: u32, out: &Path) -> Result<()> {
        self.thumbnail_as(path, size, out, "auto")
    }

    /// As [`Self::thumbnail`], told how to read the file: `"auto"` by its
    /// ending, `"text"` drawn as a page, or `"start"` for a video holding only
    /// its first frames (a partial copy of one on a connection).
    ///
    /// # Errors
    /// The phone's code failed, or has no picture for this kind of file.
    pub fn thumbnail_as(&self, path: &str, size: u32, out: &Path, how: &str) -> Result<()> {
        let out = out.to_string_lossy();
        self.0.run_mobile_plugin::<()>(
            "thumbnail",
            Shrink {
                path,
                size,
                out,
                how,
            },
        )?;
        Ok(())
    }

    /// Writes every pixel of a photo the engine can't decode itself (HEIC)
    /// to `out` as raw RGBA rows, upright and in sRGB, using the phone's own
    /// decoder. Answers its size.
    ///
    /// # Errors
    /// The phone's code failed, or this Android (before 9) can't read it.
    pub fn decode(&self, path: &str, out: &Path) -> Result<PixelSize> {
        let out = out.to_string_lossy();
        Ok(self.0.run_mobile_plugin("decode", Decode { path, out })?)
    }

    /// Tells the media library to look at these paths again: new files are
    /// added, gone ones dropped. Waits until it has (or ten seconds).
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn media_scan(&self, paths: Vec<String>) -> Result<()> {
        self.0
            .run_mobile_plugin::<()>("mediaScan", PathsArgs { paths })?;
        Ok(())
    }

    /// Each photo's media library id, in the form [`Self::remove`] takes, or
    /// an empty string for one it hasn't indexed.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn photo_ids(&self, paths: Vec<String>) -> Result<Vec<String>> {
        Ok(self
            .0
            .run_mobile_plugin::<PhotoIds>("photoIds", PathsArgs { paths })?
            .ids)
    }

    /// Keeps the screen on, or lets it sleep again.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn keep_awake(&self, on: bool) -> Result<()> {
        self.0.run_mobile_plugin::<()>("keepAwake", Awake { on })?;
        Ok(())
    }

    /// A transfer the person started has begun: keep the app running with
    /// the screen off or in the background (Android's user-initiated data
    /// transfer job, iOS's continued processing task), and show `notice`.
    ///
    /// # Errors
    /// The phone's code failed. The transfer runs regardless.
    pub fn run_began(&self, notice: &Notice) -> Result<()> {
        self.0.run_mobile_plugin::<()>("runBegan", notice)?;
        Ok(())
    }

    /// Updates what the notification shows, and answers whether Stop was
    /// pressed there since the last update.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn run_progress(&self, notice: &Notice) -> Result<bool> {
        Ok(self
            .0
            .run_mobile_plugin::<NoticeAnswer>("runProgress", notice)?
            .stop)
    }

    /// The transfer is over: let the app be treated as any other again.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn run_ended(&self) -> Result<()> {
        self.0.run_mobile_plugin::<()>("runEnded", ())?;
        Ok(())
    }

    /// Smart search's reading, started by hand, has begun: keep the app
    /// running with the screen off and show `notice`, with a Pause button.
    /// Its own notification and service, so it can run beside a transfer.
    ///
    /// # Errors
    /// The phone's code failed. The reading runs regardless.
    pub fn reading_began(&self, notice: &Notice) -> Result<()> {
        self.0.run_mobile_plugin::<()>("readingBegan", notice)?;
        Ok(())
    }

    /// Updates the reading's notification, and answers whether Pause was
    /// pressed there since the last update.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn reading_progress(&self, notice: &Notice) -> Result<bool> {
        Ok(self
            .0
            .run_mobile_plugin::<NoticeAnswer>("readingProgress", notice)?
            .stop)
    }

    /// The reading is over or paused: take its notification away.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn reading_ended(&self) -> Result<()> {
        self.0.run_mobile_plugin::<()>("readingEnded", ())?;
        Ok(())
    }

    /// Whether the phone is online, and whether by the byte.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn network(&self) -> Result<Network> {
        Ok(self.0.run_mobile_plugin("network", ())?)
    }

    /// Asks to show notifications (Android 13 and later), so a transfer kept
    /// going in the background can be seen and stopped from the shade.
    ///
    /// # Errors
    /// The phone's code failed.
    pub fn ask_notifications(&self) -> Result<()> {
        self.0.run_mobile_plugin::<()>("askNotifications", ())?;
        Ok(())
    }
}
