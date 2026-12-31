use serde::{Deserialize, Serialize};

/// Whether the app may look at the photo library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Every photo and video.
    Full,
    /// Only the ones the person picked (iOS's limited access, Android 14's
    /// "select photos").
    Limited,
    /// Refused; only the system's Settings can change it now.
    Denied,
    /// Not asked yet.
    Ask,
}

/// Which photos and videos to count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    All,
    Videos,
    Screenshots,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub kind: Kind,
    /// Only what is older than this many days; zero means everything.
    pub older_than_days: u32,
}

/// How many, and how many bytes.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
pub struct Tally {
    pub count: u64,
    pub bytes: u64,
}

/// One year of the library.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Year {
    pub year: i32,
    pub count: u64,
    pub bytes: u64,
}

/// The library as the filter sees it. Favourites are counted apart from the
/// years, because by default they stay on the phone.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Summary {
    pub years: Vec<Year>,
    pub favourites: Tally,
}

/// One photo or video.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    /// The library's own address for it. Opaque outside the plugin.
    pub id: String,
    pub name: String,
    pub size: u64,
    /// When it was taken, or failing that when its file last changed.
    pub taken_ms: i64,
    /// The year of `taken_ms` in the phone's own time zone, as the summary
    /// counts it, so a photo lands in the year it was counted under.
    pub year: i32,
    pub kind: AssetKind,
    pub favourite: bool,
}

/// What a photo or video is, as far as where it is filed goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Photo,
    Video,
    Screenshot,
}

/// What came of asking to remove photos from the library.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
pub struct Removed {
    /// Gone from the library, counted afterwards.
    pub removed: u64,
    /// False where the phone cannot let an app remove photos (Android 10
    /// and earlier); the person deletes them in their gallery instead.
    pub supported: bool,
}

/// What a file manager's category tiles count. One tally each; a file can
/// be in two (a PDF in Download is a document and a download).
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
pub struct Categories {
    pub images: Tally,
    pub videos: Tally,
    pub audio: Tally,
    pub documents: Tally,
    pub downloads: Tally,
    pub screenshots: Tally,
    /// 100 MB or more, of any kind.
    pub large: Tally,
    /// Archives (`.zip`, `.rar`, `.7z`…) and installer files (`.apk`), not the
    /// apps installed on the phone.
    pub archives: Tally,
    pub whatsapp: Tally,
    /// `WhatsApp` Business, the edition for shops and firms.
    pub business: Tally,
    pub telegram: Tally,
    pub signal: Tally,
}

/// One category tile, as the window names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Images,
    Videos,
    Audio,
    Documents,
    Downloads,
    Screenshots,
    Large,
    Archives,
    Whatsapp,
    Business,
    Telegram,
    Signal,
}

/// How much of the screen the system's bars cover, in CSS pixels: the web
/// view draws under them on Android and is told nothing about them.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
pub struct Insets {
    pub top: f64,
    pub bottom: f64,
}

/// The size of a picture the phone decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

/// Files on shared storage, for sharing or opening in another app.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PathsArgs {
    pub paths: Vec<String>,
}

/// The order a category's first few files are picked in, matching the
/// window's sort so the first screenful is the one the full list starts with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Newest,
    Oldest,
    Name,
    Largest,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct CategoryArgs {
    pub category: Category,
    /// Only this many, picked in `order`; every file when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<u32>,
    pub order: Order,
}

/// A file on the phone's shared storage, by its real path, which the
/// engine reads and moves like any other local file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFile {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified_ms: i64,
}

/// What the phone shows for a transfer kept going in the background: its
/// notification on Android, its progress card on iPhone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// "Copying to Area51".
    pub title: String,
    /// How many of how many and the file in hand, or what it waits for.
    pub text: String,
    /// How far, in thousandths, so it fits a Java `int` whatever the size.
    pub permille: u32,
    /// Waiting for a connection to answer again; the bar shows no progress.
    pub waiting: bool,
}

/// How the phone is online, for downloads that wait for Wi-Fi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct Network {
    /// Any network at all.
    pub online: bool,
    /// Charged by the byte, or capped: mobile data, or a hotspot that says so.
    pub metered: bool,
}

/// The phone's answer to a progress update.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct NoticeAnswer {
    /// Stop was pressed on the notification (or iOS ended the time it gave).
    #[serde(default)]
    pub stop: bool,
}

/// What to read for the search index: rows after `after` (by the system
/// index's own id, for paging), changed since generation `since` (-1 for all).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct NamesArgs {
    pub since: i64,
    pub after: i64,
    pub limit: u32,
}

/// One page of names from the system's index.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamePage {
    pub rows: Vec<NameRow>,
    /// Changes when Android rebuilds its index, which renumbers every row.
    pub version: String,
    /// Whether this Android reports when each row last changed (11 and later).
    /// Without it, every refresh reads every row.
    pub generations: bool,
}

/// One file or folder as the system's index knows it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameRow {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub size: u64,
    /// Zero where the index did not say.
    pub modified_ms: i64,
    pub folder: bool,
    /// When the row last changed, on the index's own clock; zero before 11.
    pub generation: i64,
}
