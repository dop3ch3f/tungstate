//! The model files smart search needs, and fetching them.
//!
//! Downloaded when smart search is first switched on rather than shipped in
//! the app, so the app stays small for everyone who never uses it. Served
//! from this project's own releases: the upstream links are not promised to
//! last. Each file's length and BLAKE3 hash are pinned here, so a damaged or
//! swapped file is refused before it is ever loaded.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{Result, SmartError};

/// Where the files are, with a trailing slash. A release of its own, marked
/// as a pre-release so the desktop updater, which follows the latest
/// release, never looks at it.
pub const HOST: &str = "https://github.com/dop3ch3f/tungstate/releases/download/models-1/";

/// One model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// Its file name, here and on the host.
    pub name: &'static str,
    /// Its exact length in bytes.
    pub bytes: u64,
    /// Its BLAKE3 hash, in hex.
    pub blake3: &'static str,
}

/// Finds where the words are in a picture. From `ocrs` (CC BY-SA 4.0).
pub const TEXT_FINDER: Model = Model {
    name: "text-detection.onnx",
    bytes: 2_499_479,
    blake3: "73dee5c1ff55e67ec6b333ddb17107c4e12a1d60292ebe81d99317c6f1a61afc",
};

/// Reads each line of words it found. From `ocrs` (CC BY-SA 4.0).
pub const TEXT_READER: Model = Model {
    name: "text-recognition.onnx",
    bytes: 9_713_177,
    blake3: "135d28197ec704aca80194c435f4aac19c389a2ee2f26f56eb54b9005e4a6840",
};

/// Everything reading text needs.
pub const TEXT: [Model; 2] = [TEXT_FINDER, TEXT_READER];

/// Turns a photo into what it shows. CLIP ViT-B/32, quantized, from
/// Xenova/clip-vit-base-patch32 (MIT).
pub const PHOTO_LOOKS: Model = Model {
    name: "clip-vision.onnx",
    bytes: 89_117_001,
    blake3: "8907414b46eab30c4e974c755bc8c33905c9b9a8f6d9db79c64f9834e09d0be0",
};

/// Turns words into what they describe, comparable with [`PHOTO_LOOKS`].
pub const WORD_LOOKS: Model = Model {
    name: "clip-text.onnx",
    bytes: 64_504_507,
    blake3: "13aca4109716d90d441cfb24de611a3308dd98f596bcc62fef9ad71be48160b5",
};

/// Splits words into the pieces [`WORD_LOOKS`] takes. The upstream file with
/// `"ignore_merges": false` added, which `rten-text` needs to load it.
pub const WORD_PIECES: Model = Model {
    name: "clip-tokenizer.json",
    bytes: 1_486_000,
    blake3: "2346e0ce163323603a48cea203dc81fe38f0730243fa1630bb10d5ba9c6724f3",
};

/// Everything finding photos by what they show needs: its own download, as
/// it is switched on apart from reading text.
pub const LOOKS: [Model; 3] = [PHOTO_LOOKS, WORD_LOOKS, WORD_PIECES];

/// Bytes in all of `set`.
#[must_use]
pub fn total(set: &[Model]) -> u64 {
    set.iter().map(|m| m.bytes).sum()
}

/// The files of `set` not yet in `dir`. A file is trusted by its length
/// here: its hash was checked when it was fetched, and hashing a hundred
/// megabytes on every launch would be slow for nothing.
#[must_use]
pub fn missing<'a>(dir: &Path, set: &'a [Model]) -> Vec<&'a Model> {
    set.iter()
        .filter(|m| fs::metadata(dir.join(m.name)).map_or(true, |meta| meta.len() != m.bytes))
        .collect()
}

/// Bytes of `set` already in `dir`, finished or part-fetched, for a bar that
/// starts where an interrupted download stopped.
#[must_use]
pub fn have(dir: &Path, set: &[Model]) -> u64 {
    set.iter()
        .map(|m| {
            let done = fs::metadata(dir.join(m.name)).map(|meta| meta.len());
            let part = fs::metadata(part_of(dir, m)).map(|meta| meta.len());
            done.or(part).unwrap_or(0).min(m.bytes)
        })
        .sum()
}

/// Remove every model file and part in `dir`.
pub fn remove(dir: &Path, set: &[Model]) {
    for m in set {
        let _ = fs::remove_file(dir.join(m.name));
        let _ = fs::remove_file(part_of(dir, m));
    }
}

fn part_of(dir: &Path, model: &Model) -> PathBuf {
    dir.join(format!("{}.part", model.name))
}

/// Fetch whatever of `set` is missing from `host` into `dir`, carrying on
/// from any part an earlier attempt left. `progress` hears the bytes in hand
/// of all of `set` as they arrive. Checks `stop` between chunks.
///
/// # Errors
/// [`SmartError::Stopped`] if stopped; [`SmartError::Model`] if the host
/// cannot be reached or a file arrives damaged, in which case its part is
/// thrown away so the next try starts it afresh.
pub fn fetch(
    host: &str,
    dir: &Path,
    set: &[Model],
    stop: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| fail("make a folder for the models", &e))?;
    for model in missing(dir, set) {
        // Everything else's bytes, so the one figure covers the whole set.
        let before = have(dir, set) - have(dir, std::slice::from_ref(model));
        fetch_one(host, dir, model, stop, |got| progress(before + got))?;
    }
    Ok(())
}

fn fetch_one(
    host: &str,
    dir: &Path,
    model: &Model,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let part = part_of(dir, model);
    // Not `append`: Windows refuses to truncate an append-only handle, and a
    // host that ignores the range needs the part emptied.
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&part)
        .map_err(|e| fail("start the download", &e))?;
    let mut got = file
        .metadata()
        .map_err(|e| fail("start the download", &e))?
        .len();
    if got > model.bytes {
        file.set_len(0)
            .map_err(|e| fail("start the download", &e))?;
        got = 0;
    }

    let mut request = client()?.get(format!("{host}{}", model.name));
    if got > 0 {
        request = request.header("Range", format!("bytes={got}-"));
    }
    let mut response = request
        .send()
        .map_err(|e| SmartError::Model(format!("Couldn't reach the download: {e}")))?;
    let status = response.status();
    if !status.is_success() {
        return Err(SmartError::Model(format!(
            "The download answered {status}. Try again later."
        )));
    }
    // A server that ignores the range sends the whole file again.
    if got > 0 && status.as_u16() != 206 {
        file.set_len(0)
            .map_err(|e| fail("restart the download", &e))?;
        got = 0;
    }
    // Without `append` the file opens at 0; carry on after the bytes already kept.
    file.seek(SeekFrom::Start(got))
        .map_err(|e| fail("start the download", &e))?;
    progress(got);

    let mut buffer = vec![0; 64 * 1024];
    loop {
        if stop.load(Ordering::Acquire) {
            return Err(SmartError::Stopped);
        }
        let n = response
            .read(&mut buffer)
            .map_err(|e| SmartError::Model(format!("The download broke off: {e}")))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n])
            .map_err(|e| fail("save the download", &e))?;
        got += n as u64;
        progress(got);
    }
    file.flush().map_err(|e| fail("save the download", &e))?;

    if got != model.bytes || hash(&mut file)? != model.blake3 {
        drop(file);
        let _ = fs::remove_file(&part);
        return Err(SmartError::Model(
            "The download arrived damaged and was thrown away. Try again.".into(),
        ));
    }
    drop(file);
    fs::rename(&part, dir.join(model.name)).map_err(|e| fail("keep the download", &e))
}

/// The whole file's hash, read from the start: a resumed download's first
/// part came from an earlier run, so only the finished file can be trusted.
fn hash(file: &mut File) -> Result<String> {
    file.rewind().map_err(|e| fail("check the download", &e))?;
    let mut hasher = blake3::Hasher::new();
    hasher
        .update_reader(file)
        .map_err(|e| fail("check the download", &e))?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn fail(doing: &str, error: &std::io::Error) -> SmartError {
    SmartError::Model(format!("Couldn't {doing}: {error}"))
}

fn client() -> Result<&'static reqwest::blocking::Client> {
    static CLIENT: OnceLock<std::result::Result<reqwest::blocking::Client, String>> =
        OnceLock::new();
    CLIENT
        .get_or_init(|| {
            // First wins; a provider the app installed earlier is fine too.
            let _ = rustls::crypto::ring::default_provider().install_default();
            let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .filter_map(|der| reqwest::Certificate::from_der(der).ok());
            reqwest::blocking::Client::builder()
                .tls_certs_only(roots)
                .connect_timeout(Duration::from_secs(20))
                // Per read, not for the whole download: a slow link is fine,
                // a dead one is not.
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| SmartError::Model(format!("Couldn't start a download: {e}")))
}
