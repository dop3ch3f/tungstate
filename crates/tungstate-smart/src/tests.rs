use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbImage;

use super::*;
use crate::models::Model;

fn picture(path: &str, size: u64, modified: i64) -> Picture {
    Picture {
        path: path.into(),
        size,
        modified: Some(modified),
    }
}

/// Opens anything, except paths naming how they should fail.
struct Pictures;

impl Source for Pictures {
    fn open(&self, picture: &Picture) -> std::result::Result<RgbImage, Missed> {
        if picture.path.contains("broken") {
            Err(Missed::ForGood("not a picture".into()))
        } else if picture.path.contains("busy") {
            Err(Missed::Later("try later".into()))
        } else {
            Ok(RgbImage::new(4, 4))
        }
    }
}

/// Reads every picture as its own path, counting what it was asked to read,
/// and sets `stop` once it has read `stop_after`.
struct Counting<'a> {
    read: RefCell<Vec<String>>,
    stop_after: usize,
    stop: &'a AtomicBool,
    next: RefCell<Vec<String>>,
}

impl<'a> Counting<'a> {
    fn new(stop: &'a AtomicBool, stop_after: usize) -> Self {
        Self {
            read: RefCell::default(),
            stop_after,
            stop,
            next: RefCell::default(),
        }
    }

    /// Paths to hand back as words, in turn; the reader does not see paths.
    fn queue(&self, pictures: &[Picture]) {
        *self.next.borrow_mut() = pictures.iter().rev().map(|p| p.path.clone()).collect();
    }
}

impl Reader for &Counting<'_> {
    fn read(&mut self, _picture: &RgbImage) -> std::result::Result<String, String> {
        let path = self.next.borrow_mut().pop().unwrap_or_default();
        self.read.borrow_mut().push(path.clone());
        if self.read.borrow().len() >= self.stop_after {
            self.stop.store(true, Ordering::Release);
        }
        if path.contains("unreadable") {
            return Err("no words".into());
        }
        Ok(format!("words in {path}"))
    }
}

/// One whole run over `pictures`: what was due, then the run itself.
fn index_all(
    index: &SmartIndex,
    pictures: &[Picture],
    stop_after: usize,
) -> (Ended, Vec<String>, Progress) {
    let stop = AtomicBool::new(false);
    let reader = Counting::new(&stop, stop_after);
    let (due, start) = index.due(pictures, Pass::Text).unwrap();
    reader.queue(
        &due.iter()
            .filter(|p| !p.path.contains("broken") && !p.path.contains("busy"))
            .cloned()
            .collect::<Vec<_>>(),
    );
    let mut last = start;
    let ended = run(index, &due, start, &Pictures, &mut &reader, &stop, |tick| {
        last = tick.progress;
    })
    .unwrap();
    (ended, reader.read.take(), last)
}

fn phone() -> Vec<Picture> {
    vec![
        picture("/s/DCIM/a.jpg", 10, 1),
        picture("/s/DCIM/b.jpg", 20, 2),
        picture("/s/DCIM/c.jpg", 30, 3),
        picture("/s/DCIM/d.jpg", 40, 4),
    ]
}

#[test]
fn a_second_run_reads_only_what_is_new_or_changed() {
    let index = SmartIndex::open_in_memory().unwrap();
    let (ended, read, progress) = index_all(&index, &phone(), usize::MAX);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(read.len(), 4);
    assert_eq!(progress, Progress { done: 4, total: 4 });

    let mut later = phone();
    later[1].size = 21; // b was edited
    later.push(picture("/s/DCIM/e.jpg", 50, 5)); // e is new
    let (_, read, progress) = index_all(&index, &later, usize::MAX);
    assert_eq!(read, ["/s/DCIM/b.jpg", "/s/DCIM/e.jpg"]);
    assert_eq!(progress, Progress { done: 5, total: 5 });
    assert_eq!(
        index.text("/s/DCIM/b.jpg").unwrap().as_deref(),
        Some("words in /s/DCIM/b.jpg")
    );
}

#[test]
fn a_paused_run_keeps_what_it_read_and_the_next_picks_up_after_it() {
    let index = SmartIndex::open_in_memory().unwrap();
    let (ended, read, progress) = index_all(&index, &phone(), 2);
    assert_eq!(ended, Ended::Stopped);
    assert_eq!(read.len(), 2);
    assert_eq!(progress, Progress { done: 2, total: 4 });

    let (ended, read, _) = index_all(&index, &phone(), usize::MAX);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(read, ["/s/DCIM/c.jpg", "/s/DCIM/d.jpg"]);
}

#[test]
fn what_was_read_survives_the_app_being_killed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("smart.db");
    {
        let index = SmartIndex::open(&file).unwrap();
        index_all(&index, &phone(), 3);
        // Dropped without any goodbye, as when Android kills the app.
    }
    let index = SmartIndex::open(&file).unwrap();
    let (due, progress) = index.due(&phone(), Pass::Text).unwrap();
    assert_eq!(due, [picture("/s/DCIM/d.jpg", 40, 4)]);
    assert_eq!(progress, Progress { done: 3, total: 4 });
}

#[test]
fn a_deleted_picture_is_forgotten() {
    let index = SmartIndex::open_in_memory().unwrap();
    index_all(&index, &phone(), usize::MAX);
    let fewer = &phone()[..3];
    // Counting changes nothing; only a complete list forgets.
    index.due(fewer, Pass::Text).unwrap();
    assert!(index.text("/s/DCIM/d.jpg").unwrap().is_some());
    assert_eq!(index.forget_others(fewer).unwrap(), 1);
    let (due, progress) = index.due(fewer, Pass::Text).unwrap();
    assert_eq!(due, []);
    assert_eq!(progress.total, 3);
    assert_eq!(index.text("/s/DCIM/d.jpg").unwrap(), None);
}

#[test]
fn clearing_forgets_everything_and_gives_the_space_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("smart.db");
    let index = SmartIndex::open(&file).unwrap();
    assert!(index.is_empty().unwrap());
    let many: Vec<Picture> = (0..2000)
        .map(|n| picture(&format!("/s/{n}.jpg"), n, 1))
        .collect();
    for p in &many {
        index.record(p, Pass::Text, &"words ".repeat(50)).unwrap();
    }
    assert!(!index.is_empty().unwrap());
    index.clear().unwrap();
    assert!(index.is_empty().unwrap());
    let wal = std::fs::metadata(dir.path().join("smart.db-wal")).map_or(0, |m| m.len());
    let db = std::fs::metadata(&file).unwrap().len();
    assert!(db + wal < 64 * 1024, "{db} + {wal} bytes left behind");
}

#[test]
fn an_unreadable_picture_is_not_tried_again_until_it_changes() {
    let index = SmartIndex::open_in_memory().unwrap();
    let pictures = vec![
        picture("/s/broken.jpg", 1, 1),
        picture("/s/unreadable.jpg", 2, 2),
    ];
    let (_, _, progress) = index_all(&index, &pictures, usize::MAX);
    assert_eq!(progress, Progress { done: 2, total: 2 });
    assert_eq!(index.due(&pictures, Pass::Text).unwrap().0, []);

    let mut changed = pictures.clone();
    changed[0].modified = Some(9);
    let (due, _) = index.due(&changed, Pass::Text).unwrap();
    assert_eq!(due, [picture("/s/broken.jpg", 1, 9)]);
}

#[test]
fn a_picture_that_is_busy_now_is_left_for_the_next_run() {
    let index = SmartIndex::open_in_memory().unwrap();
    let pictures = vec![picture("/s/busy.jpg", 1, 1), picture("/s/a.jpg", 2, 2)];
    let (ended, _, progress) = index_all(&index, &pictures, usize::MAX);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(progress, Progress { done: 1, total: 2 });
    let (due, _) = index.due(&pictures, Pass::Text).unwrap();
    assert_eq!(due, [picture("/s/busy.jpg", 1, 1)]);
}

#[test]
fn a_big_picture_is_shrunk_to_the_reading_size_and_a_small_one_kept() {
    // Thin, so an unoptimised test build resizes few pixels; only the sides matter.
    let wide = fit(RgbImage::new(4000, 30));
    assert_eq!(wide.dimensions(), (READ_AT, 10));
    let tall = fit(RgbImage::new(27, 2400));
    assert_eq!(tall.dimensions(), (14, READ_AT));
    let small = fit(RgbImage::new(300, 200));
    assert_eq!(small.dimensions(), (300, 200));
}

// ── fetching models ──────────────────────────────────────────────────────

/// Serves `body` over plain HTTP to `requests` requests, honouring a
/// `Range: bytes=N-` header unless `ranges` is false. Answers with the
/// address to fetch from and the `Range` headers it saw.
fn serve(
    body: Vec<u8>,
    requests: usize,
    ranges: bool,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.unwrap();
            let mut from = 0usize;
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    seen.push(range.trim().to_string());
                    if ranges {
                        from = range.trim().trim_end_matches('-').parse().unwrap();
                    }
                }
            }
            let part = &body[from..];
            let status = if from > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            // A client that stops reading closes on us; that is its right.
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                part.len()
            );
            let _ = stream.write_all(part);
        }
        seen
    });
    (host, handle)
}

fn model_of(body: &[u8]) -> Model {
    Model {
        name: "m.onnx",
        bytes: body.len() as u64,
        blake3: Box::leak(blake3::hash(body).to_hex().to_string().into_boxed_str()),
    }
}

fn body() -> Vec<u8> {
    (0..200_000u32).map(|n| (n % 251) as u8).collect()
}

#[test]
fn a_model_is_fetched_checked_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let model = model_of(&body);
    let (host, server) = serve(body.clone(), 1, true);
    let mut heard = Vec::new();
    models::fetch(
        &host,
        dir.path(),
        &[model],
        &AtomicBool::new(false),
        |got| heard.push(got),
    )
    .unwrap();
    assert_eq!(std::fs::read(dir.path().join("m.onnx")).unwrap(), body);
    assert_eq!(heard.last(), Some(&(body.len() as u64)));
    assert_eq!(models::missing(dir.path(), &[model]), [] as [&Model; 0]);
    // One plain request: nothing was there to carry on from.
    assert_eq!(server.join().unwrap(), [] as [String; 0]);
}

#[test]
fn an_interrupted_fetch_carries_on_from_where_it_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let model = model_of(&body);
    std::fs::write(dir.path().join("m.onnx.part"), &body[..70_000]).unwrap();
    assert_eq!(models::have(dir.path(), &[model]), 70_000);
    let (host, server) = serve(body.clone(), 1, true);
    models::fetch(&host, dir.path(), &[model], &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(std::fs::read(dir.path().join("m.onnx")).unwrap(), body);
    assert_eq!(server.join().unwrap(), ["70000-"]);
}

#[test]
fn a_host_that_ignores_the_range_still_gives_a_whole_file() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let model = model_of(&body);
    std::fs::write(dir.path().join("m.onnx.part"), &body[..70_000]).unwrap();
    let (host, server) = serve(body.clone(), 1, false);
    models::fetch(&host, dir.path(), &[model], &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(std::fs::read(dir.path().join("m.onnx")).unwrap(), body);
    server.join().unwrap();
}

#[test]
fn a_damaged_model_is_refused_and_thrown_away() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let mut swapped = body.clone();
    swapped[1234] ^= 1;
    let model = model_of(&body);
    let (host, server) = serve(swapped, 1, true);
    let error =
        models::fetch(&host, dir.path(), &[model], &AtomicBool::new(false), |_| {}).unwrap_err();
    assert!(error.to_string().contains("damaged"), "{error}");
    assert!(!dir.path().join("m.onnx").exists());
    assert!(!dir.path().join("m.onnx.part").exists());
    server.join().unwrap();
}

#[test]
fn a_stopped_fetch_keeps_its_part_for_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let model = model_of(&body);
    let (host, server) = serve(body, 1, true);
    let error =
        models::fetch(&host, dir.path(), &[model], &AtomicBool::new(true), |_| {}).unwrap_err();
    assert!(matches!(error, SmartError::Stopped));
    assert!(dir.path().join("m.onnx.part").exists());
    assert!(!dir.path().join("m.onnx").exists());
    drop(server);
}

#[test]
fn the_pinned_models_are_the_files_the_reader_loads() {
    let names: HashSet<&str> = models::TEXT.iter().map(|m| m.name).collect();
    assert_eq!(names.len(), models::TEXT.len());
    for m in models::TEXT {
        assert_eq!(m.blake3.len(), 64, "{} needs its hash pinned", m.name);
    }
    assert_eq!(models::total(&models::TEXT), 2_499_479 + 9_713_177);
}

/// The real host, over HTTPS with the built-in roots and GitHub's redirect.
/// Needs the network, so only on request: `cargo test -- --ignored`.
#[test]
#[ignore = "downloads 12 MB from GitHub"]
fn the_hosted_models_match_their_pins() {
    let dir = tempfile::tempdir().unwrap();
    models::fetch(
        models::HOST,
        dir.path(),
        &models::TEXT,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        models::missing(dir.path(), &models::TEXT),
        [] as [&Model; 0]
    );
    TextReader::load(dir.path()).unwrap();
}
