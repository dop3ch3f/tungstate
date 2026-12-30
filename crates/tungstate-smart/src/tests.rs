use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbImage;

use super::*;
use crate::models::Model;

fn picture(path: &str, size: u64, modified: i64) -> Item {
    Item {
        path: path.into(),
        size,
        modified: Some(modified),
    }
}

/// Opens anything, except paths naming how they should fail.
struct Pictures;

impl Source for Pictures {
    fn open(&self, picture: &Item) -> std::result::Result<RgbImage, Missed> {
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
    fn queue(&self, pictures: &[Item]) {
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
    pictures: &[Item],
    stop_after: usize,
) -> (Ended, Vec<String>, Progress) {
    let stop = AtomicBool::new(false);
    let reader = Counting::new(&stop, stop_after);
    let (due, start) = index.due(pictures, &[Pass::Text]).unwrap();
    reader.queue(
        &items(&due)
            .into_iter()
            .filter(|p| !p.path.contains("broken") && !p.path.contains("busy"))
            .collect::<Vec<_>>(),
    );
    let mut last = start;
    let (ended, left) = run(
        index,
        &due,
        start,
        picture_readings(&Pictures, &mut &reader, None),
        &stop,
        |tick| last = tick.progress,
    )
    .unwrap();
    assert_eq!(left, last, "the answer agrees with the last tick");
    (ended, reader.read.take(), last)
}

/// Just the files of a list of due ones.
fn items(due: &[Due]) -> Vec<Item> {
    due.iter().map(|d| d.item.clone()).collect()
}

fn phone() -> Vec<Item> {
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
    let (due, progress) = index.due(&phone(), &[Pass::Text]).unwrap();
    assert_eq!(items(&due), [picture("/s/DCIM/d.jpg", 40, 4)]);
    assert_eq!(progress, Progress { done: 3, total: 4 });
}

#[test]
fn a_deleted_picture_is_forgotten() {
    let index = SmartIndex::open_in_memory().unwrap();
    index_all(&index, &phone(), usize::MAX);
    let fewer = &phone()[..3];
    // Counting changes nothing; only a complete list forgets.
    index.due(fewer, &[Pass::Text]).unwrap();
    assert!(index.text("/s/DCIM/d.jpg").unwrap().is_some());
    assert_eq!(index.forget_others(fewer).unwrap(), 1);
    let (due, progress) = index.due(fewer, &[Pass::Text]).unwrap();
    assert_eq!(due, []);
    assert_eq!(progress.total, 3);
    assert_eq!(index.text("/s/DCIM/d.jpg").unwrap(), None);
}

#[test]
fn a_moved_photo_keeps_what_was_read_from_it() {
    let index = SmartIndex::open_in_memory().unwrap();
    look_all(&index, &phone());
    // Organise filed a.jpg into Pets: same name, size and time.
    let mut later = phone();
    later[0].path = "/s/DCIM/Pets/a.jpg".into();
    assert_eq!(index.forget_others(&later).unwrap(), 0);

    assert_eq!(index.due(&later, &[Pass::Text, Pass::Looks]).unwrap().0, []);
    assert_eq!(
        index.text("/s/DCIM/Pets/a.jpg").unwrap().as_deref(),
        Some("words in /s/DCIM/a.jpg")
    );
    let paths: Vec<String> = index
        .looks_like(&toward(0, 1, 1.0), 10)
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect();
    assert!(paths.contains(&"/s/DCIM/Pets/a.jpg".to_string()));
    assert!(!paths.contains(&"/s/DCIM/a.jpg".to_string()));
}

#[test]
fn a_moved_photo_that_could_be_either_of_two_new_ones_is_read_again() {
    let index = SmartIndex::open_in_memory().unwrap();
    look_all(&index, &phone());
    let mut later = phone();
    later[0].path = "/s/DCIM/Pets/a.jpg".into();
    later.push(picture("/s/DCIM/Food/a.jpg", 10, 1));
    // Nothing else moved, and a different size or time is a different file.
    later.push(picture("/s/DCIM/Other/b.jpg", 21, 2));
    assert_eq!(index.forget_others(&later).unwrap(), 1);
    let (due, _) = index.due(&later, &[Pass::Text, Pass::Looks]).unwrap();
    let mut paths: Vec<String> = items(&due).into_iter().map(|i| i.path).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "/s/DCIM/Food/a.jpg",
            "/s/DCIM/Other/b.jpg",
            "/s/DCIM/Pets/a.jpg"
        ]
    );
}

#[test]
fn clearing_forgets_everything_and_gives_the_space_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("smart.db");
    let index = SmartIndex::open(&file).unwrap();
    assert!(index.is_empty().unwrap());
    let many: Vec<Item> = (0..2000)
        .map(|n| picture(&format!("/s/{n}.jpg"), n, 1))
        .collect();
    for p in &many {
        index.record(p, &"words ".repeat(50)).unwrap();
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
    assert_eq!(index.due(&pictures, &[Pass::Text]).unwrap().0, []);

    let mut changed = pictures.clone();
    changed[0].modified = Some(9);
    let (due, _) = index.due(&changed, &[Pass::Text]).unwrap();
    assert_eq!(items(&due), [picture("/s/broken.jpg", 1, 9)]);
}

#[test]
fn a_picture_that_is_busy_now_is_left_for_the_next_run() {
    let index = SmartIndex::open_in_memory().unwrap();
    let pictures = vec![picture("/s/busy.jpg", 1, 1), picture("/s/a.jpg", 2, 2)];
    let (ended, _, progress) = index_all(&index, &pictures, usize::MAX);
    assert_eq!(ended, Ended::Finished);
    assert_eq!(progress, Progress { done: 1, total: 2 });
    let (due, _) = index.due(&pictures, &[Pass::Text]).unwrap();
    assert_eq!(items(&due), [picture("/s/busy.jpg", 1, 1)]);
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

// ── what photos show ─────────────────────────────────────────────────────

/// A unit vector `a` of the way along axis `i` and the rest along `j`, so
/// its score against axis `i` is `a`.
fn toward(i: usize, j: usize, a: f32) -> Vec<f32> {
    let mut v = vec![0.0; looks::SIZE];
    v[i] = a;
    v[j] = (1.0 - a * a).sqrt();
    v
}

/// Sees every picture as pointing along the first axis, and counts the
/// pictures it was shown.
#[derive(Default)]
struct Looking {
    seen: usize,
}

impl Looker for Looking {
    fn look(&mut self, _picture: &RgbImage) -> std::result::Result<Vec<f32>, String> {
        self.seen += 1;
        Ok(toward(0, 1, 1.0))
    }
}

/// Opens pictures and counts how often, so reading two passes can be seen
/// to open each picture once.
#[derive(Default)]
struct CountingSource {
    opened: RefCell<usize>,
}

impl Source for CountingSource {
    fn open(&self, picture: &Item) -> std::result::Result<RgbImage, Missed> {
        *self.opened.borrow_mut() += 1;
        Pictures.open(picture)
    }
}

/// Runs both passes over `pictures`, with words that fail for "unreadable".
fn look_all(index: &SmartIndex, pictures: &[Item]) -> (usize, usize, Progress) {
    let stop = AtomicBool::new(false);
    let reader = Counting::new(&stop, usize::MAX);
    let mut looker = Looking::default();
    let source = CountingSource::default();
    let (due, start) = index.due(pictures, &[Pass::Text, Pass::Looks]).unwrap();
    reader.queue(
        &due.iter()
            .filter(|d| d.passes.contains(&Pass::Text))
            .map(|d| d.item.clone())
            .collect::<Vec<_>>(),
    );
    let (_, progress) = run(
        index,
        &due,
        start,
        picture_readings(&source, &mut &reader, Some(&mut looker)),
        &stop,
        |_| {},
    )
    .unwrap();
    (source.opened.take(), looker.seen, progress)
}

#[test]
fn both_passes_read_a_photo_opened_once() {
    let index = SmartIndex::open_in_memory().unwrap();
    let (opened, seen, progress) = look_all(&index, &phone());
    assert_eq!((opened, seen), (4, 4));
    assert_eq!(progress, Progress { done: 4, total: 4 });
    assert_eq!(index.looks_like(&toward(0, 1, 1.0), 10).unwrap().len(), 4);
    assert_eq!(found(&index, "words").len(), 4);
}

#[test]
fn switching_looks_on_later_looks_at_each_photo_and_keeps_its_words() {
    let index = SmartIndex::open_in_memory().unwrap();
    index_all(&index, &phone(), usize::MAX);
    let (due, progress) = index.due(&phone(), &[Pass::Text, Pass::Looks]).unwrap();
    assert_eq!(progress, Progress { done: 0, total: 4 });
    assert!(due.iter().all(|d| d.passes == [Pass::Looks]));

    let (_, seen, progress) = look_all(&index, &phone());
    assert_eq!((seen, progress.done), (4, 4));
    // Recording what a photo shows leaves its words alone.
    assert_eq!(
        index.text("/s/DCIM/a.jpg").unwrap().as_deref(),
        Some("words in /s/DCIM/a.jpg")
    );
    assert_eq!(found(&index, "words").len(), 4);
    assert_eq!(
        index.due(&phone(), &[Pass::Text, Pass::Looks]).unwrap().0,
        []
    );
}

#[test]
fn a_photo_whose_words_fail_is_still_looked_at() {
    let index = SmartIndex::open_in_memory().unwrap();
    let pictures = [picture("/s/unreadable.jpg", 1, 1)];
    let (_, seen, _) = look_all(&index, &pictures);
    assert_eq!(seen, 1);
    assert_eq!(index.text(&pictures[0].path).unwrap(), None);
    assert_eq!(index.looks_like(&toward(0, 1, 1.0), 10).unwrap().len(), 1);
    assert_eq!(
        index.due(&pictures, &[Pass::Text, Pass::Looks]).unwrap().0,
        []
    );
}

#[test]
fn an_edited_or_deleted_photo_loses_what_it_showed() {
    let index = SmartIndex::open_in_memory().unwrap();
    look_all(&index, &phone());
    let search = toward(0, 1, 1.0);

    let mut later = phone();
    later[0].size = 11;
    let (due, _) = index.due(&later, &[Pass::Text, Pass::Looks]).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].passes, [Pass::Text, Pass::Looks]);
    // Its words are read again first: the old vector must not survive that.
    index.record(&later[0], "new words").unwrap();
    assert_eq!(index.looks_like(&search, 10).unwrap().len(), 3);

    index.forget_others(&later[1..]).unwrap();
    let left: Vec<String> = index
        .looks_like(&search, 10)
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect();
    assert_eq!(left.len(), 3);
    assert!(!left.contains(&"/s/DCIM/a.jpg".to_string()));
}

#[test]
fn the_photos_most_like_a_search_come_first_and_misses_stay_out() {
    let index = SmartIndex::open_in_memory().unwrap();
    // Scores as a search's vector gives them: how far each stands out.
    for (name, score) in [
        ("close", 0.05),
        ("best", 0.09),
        ("faint", 0.02),
        ("under", 0.01),
        ("other", -0.03),
    ] {
        index
            .record_looks(
                &picture(&format!("/s/{name}.jpg"), 1, 1),
                &toward(0, 1, score),
            )
            .unwrap();
    }
    let search = toward(0, 1, 1.0);
    let hits = index.looks_like(&search, 10).unwrap();
    let names: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(names, ["/s/best.jpg", "/s/close.jpg", "/s/faint.jpg"]);
    // Kept as bytes, the scores barely move.
    assert!((hits[0].score - 0.09).abs() < 0.005, "{}", hits[0].score);
    assert_eq!(index.looks_like(&search, 2).unwrap().len(), 2);
}

#[test]
fn a_search_nothing_looks_like_finds_nothing() {
    let search = toward(0, 1, 1.0);
    let index = SmartIndex::open_in_memory().unwrap();
    assert_eq!(index.looks_like(&search, 10).unwrap(), []);
    index
        .record_looks(&picture("/s/a.jpg", 1, 1), &toward(0, 1, 0.005))
        .unwrap();
    assert_eq!(index.looks_like(&search, 10).unwrap(), []);
}

#[test]
fn forgetting_looks_keeps_the_words_and_looks_again_next_time() {
    let index = SmartIndex::open_in_memory().unwrap();
    look_all(&index, &phone());
    assert!(index.has_looks().unwrap());
    index.forget_looks().unwrap();
    assert!(!index.has_looks().unwrap());
    assert_eq!(found(&index, "words").len(), 4);
    let (due, progress) = index.due(&phone(), &[Pass::Text, Pass::Looks]).unwrap();
    assert_eq!(progress.done, 0);
    assert!(due.iter().all(|d| d.passes == [Pass::Looks]));
    assert_eq!(index.due(&phone(), &[Pass::Text]).unwrap().0, []);
}

#[test]
fn clearing_forgets_what_photos_show_too() {
    let index = SmartIndex::open_in_memory().unwrap();
    look_all(&index, &phone());
    index.clear().unwrap();
    assert!(!index.has_looks().unwrap());
}

/// A sorter whose captions each point along their own axis, so a photo
/// `toward` a caption's axis scores what it is told for that caption alone.
fn axes() -> Sorter {
    let n = groups::captions().count();
    Sorter::with((0..n).map(|k| toward(k, n, 1.0)))
}

/// Where `caption` sits in the built-in order.
fn axis(caption: &str) -> usize {
    groups::captions()
        .position(|(_, c)| c == caption)
        .unwrap_or_else(|| panic!("no caption “{caption}”"))
}

fn look(index: &SmartIndex, path: &str, vector: &[f32]) {
    index.record_looks(&picture(path, 1, 1), vector).unwrap();
}

#[test]
fn a_photo_goes_to_the_group_of_its_best_caption() {
    let index = SmartIndex::open_in_memory().unwrap();
    let n = groups::captions().count();
    look(
        &index,
        "/s/DCIM/cat.jpg",
        &toward(axis("a photo of a cat"), n + 1, 0.05),
    );
    look(
        &index,
        "/s/DCIM/kids.jpg",
        &toward(axis("a photo of a child"), n + 1, 0.03),
    );
    let mut shown: Vec<(String, Group)> = index
        .sorted(&axes())
        .unwrap()
        .iter()
        .map(|s| (s.path.clone(), s.group))
        .collect();
    shown.sort();
    assert_eq!(
        shown,
        [
            ("/s/DCIM/cat.jpg".to_string(), Group::Pets),
            ("/s/DCIM/kids.jpg".to_string(), Group::People),
        ]
    );
}

#[test]
fn a_photo_like_a_decoy_or_like_nothing_much_goes_nowhere() {
    let index = SmartIndex::open_in_memory().unwrap();
    let n = groups::captions().count();
    look(
        &index,
        "/s/DCIM/lounge.jpg",
        &toward(axis("a photo of a room"), n + 1, 0.05),
    );
    look(
        &index,
        "/s/DCIM/faint.jpg",
        &toward(axis("a photo of a dog"), n + 1, 0.008),
    );
    assert_eq!(*index.sorted(&axes()).unwrap(), []);
}

#[test]
fn a_screenshot_goes_in_no_group() {
    let index = SmartIndex::open_in_memory().unwrap();
    let n = groups::captions().count();
    let dog = toward(axis("a photo of a dog"), n + 1, 0.05);
    look(&index, "/s/Pictures/Screenshots/Screenshot_1.png", &dog);
    look(&index, "/s/DCIM/screenshots/dog.png", &dog);
    look(&index, "/s/DCIM/dog.jpg", &dog);
    let shown = index.sorted(&axes()).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].path, "/s/DCIM/dog.jpg");
}

#[test]
fn sorting_is_kept_until_the_index_changes() {
    let index = SmartIndex::open_in_memory().unwrap();
    let n = groups::captions().count();
    let sorter = axes();
    look(
        &index,
        "/s/DCIM/a.jpg",
        &toward(axis("a photo of a dog"), n + 1, 0.05),
    );
    let first = index.sorted(&sorter).unwrap();
    assert!(Arc::ptr_eq(&first, &index.sorted(&sorter).unwrap()));

    look(
        &index,
        "/s/DCIM/b.jpg",
        &toward(axis("a photo of food"), n + 1, 0.05),
    );
    assert_eq!(index.sorted(&sorter).unwrap().len(), 2);
    // A deletion reaches the vectors by trigger; it counts as a change too.
    index
        .forget_others(&[picture("/s/DCIM/b.jpg", 1, 1)])
        .unwrap();
    assert_eq!(index.sorted(&sorter).unwrap().len(), 1);
}

#[test]
fn the_built_in_group_vectors_are_for_these_captions() {
    // Panics if a caption changed and groups.bin wasn't written again.
    let sorter = Sorter::default();
    let index = SmartIndex::open_in_memory().unwrap();
    look(&index, "/s/DCIM/a.jpg", &toward(0, 1, 1.0));
    index.sorted(&sorter).unwrap();
    assert!(
        Group::ALL
            .iter()
            .all(|g| Group::from_key(g.key()) == Some(*g))
    );
}

/// Writes `groups.bin` from the captions with the real text model. Needs the
/// models: set `TUNGSTATE_MODELS` to a folder holding them, or it downloads.
#[test]
#[ignore = "writes groups.bin with the 65 MB text model"]
fn writes_the_group_vectors() {
    let (_fetched, dir) = models_dir();
    let words = WordLooks::load(&dir).unwrap();
    let file = groups::vectors_file(&words).unwrap();
    std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/groups.bin"),
        file,
    )
    .unwrap();
}

/// The photo models: from `TUNGSTATE_MODELS` if set, or fetched into a
/// folder that lasts as long as the first half of the answer.
fn models_dir() -> (tempfile::TempDir, std::path::PathBuf) {
    let fetched = tempfile::tempdir().unwrap();
    let dir = std::env::var_os("TUNGSTATE_MODELS").map_or_else(
        || {
            models::fetch(
                models::HOST,
                fetched.path(),
                &models::LOOKS,
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap();
            fetched.path().to_path_buf()
        },
        std::path::PathBuf::from,
    );
    assert_eq!(models::missing(&dir, &models::LOOKS), [] as [&Model; 0]);
    (fetched, dir)
}

/// The real models, on two plain pictures. Needs the models: set
/// `TUNGSTATE_MODELS` to a folder holding them, or it downloads 155 MB.
#[test]
#[ignore = "needs the 155 MB photo model"]
fn a_photo_is_found_by_words_for_what_it_shows() {
    let (_fetched, dir) = models_dir();
    let mut photo = PhotoLooks::load(&dir).unwrap();
    let words = WordLooks::load(&dir).unwrap();

    let red = photo
        .look(&RgbImage::from_pixel(640, 480, image::Rgb([220, 20, 20])))
        .unwrap();
    let blue = photo
        .look(&RgbImage::from_pixel(480, 640, image::Rgb([20, 40, 220])))
        .unwrap();
    let says_red = words.look("a plain red picture").unwrap();
    let says_blue = words.look("a plain blue picture").unwrap();
    for v in [&red, &blue, &says_red, &says_blue] {
        assert_eq!(v.len(), looks::SIZE);
        assert!((looks::alike(v, v) - 1.0).abs() < 1e-3);
    }
    let score = |p: &[f32], w: &[f32]| looks::alike(p, w);
    assert!(score(&red, &says_red) > score(&red, &says_blue));
    assert!(score(&blue, &says_blue) > score(&blue, &says_red));
    // Against the plain caption, the red picture stands out for "red" and
    // not for "blue".
    let red_search = words.search("a plain red picture").unwrap();
    let blue_search = words.search("a plain blue picture").unwrap();
    assert!(
        score(&red, &red_search) > LOOKS_FLOOR,
        "{}",
        score(&red, &red_search)
    );
    assert!(score(&red, &blue_search) < score(&red, &red_search));
    // Long searches are cut to what the model takes, not refused.
    words.search(&"dog on a beach ".repeat(40)).unwrap();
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

    let all: HashSet<&str> = models::TEXT
        .iter()
        .chain(&models::LOOKS)
        .map(|m| m.name)
        .collect();
    // Removing one set must never take a file of the other.
    assert_eq!(all.len(), models::TEXT.len() + models::LOOKS.len());
    for m in models::LOOKS {
        assert_eq!(m.blake3.len(), 64, "{} needs its hash pinned", m.name);
    }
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

// ── searching what was read ──────────────────────────────────────────────

/// The snippet with its markers shown as brackets, to read in an assert.
fn marked(snippet: &str) -> String {
    snippet.replace(MARK.0, "[").replace(MARK.1, "]")
}

fn found(index: &SmartIndex, query: &str) -> Vec<(String, String)> {
    index
        .find(query, 100)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| (h.path, marked(&h.snippet)))
        .collect()
}

#[test]
fn a_file_is_found_by_a_word_starting_with_what_was_typed() {
    let index = SmartIndex::open_in_memory().unwrap();
    let screenshot = picture("/s/Screenshots/storage.png", 1, 1);
    let receipt = picture("/s/Download/receipt.pdf", 2, 2);
    index
        .record(&screenshot, "Storage\n61 GB free of 128 GB")
        .unwrap();
    index.record(&receipt, "Café Lumière\nTotal 4. 20").unwrap();
    index
        .unreadable(&picture("/s/broken.jpg", 3, 3), Pass::Text)
        .unwrap();

    assert_eq!(
        found(&index, "stor"),
        [(
            screenshot.path.clone(),
            "[Storage]\n61 GB free of 128 GB".into()
        )]
    );
    // Every word must match, each as the start of a word, accents ignored.
    assert_eq!(found(&index, "cafe lum").len(), 1);
    assert_eq!(found(&index, "free 128").len(), 1);
    assert_eq!(found(&index, "free 129"), []);
    // OCR read "4.20" as "4. 20": typed loosely, it is still found.
    assert_eq!(found(&index, "4.20")[0].0, receipt.path);
    assert_eq!(index.find("gb", 100).unwrap().total, 1);
}

#[test]
fn nothing_typed_is_read_as_query_syntax() {
    let index = SmartIndex::open_in_memory().unwrap();
    index
        .record(&picture("/s/a.png", 1, 1), "near the text")
        .unwrap();
    for typed in [
        "\"",
        "NEAR(",
        "text:near",
        "AND OR NOT",
        "*",
        "-near",
        "^near",
        "",
    ] {
        index.find(typed, 100).unwrap();
    }
    assert_eq!(found(&index, "text:near").len(), 1);
    assert_eq!(index.find("  ", 100).unwrap(), Found::default());
}

#[test]
fn an_edited_or_deleted_file_is_found_by_its_new_words_only() {
    let index = SmartIndex::open_in_memory().unwrap();
    let before = picture("/s/note.txt", 1, 1);
    index.record(&before, "old words").unwrap();
    let after = picture("/s/note.txt", 2, 2);
    index.record(&after, "new words").unwrap();
    assert_eq!(found(&index, "old"), []);
    assert_eq!(found(&index, "new").len(), 1);

    index.forget_others(&[]).unwrap();
    assert_eq!(found(&index, "new"), []);
    assert_eq!(found(&index, "words"), []);
}

#[test]
fn the_best_matches_come_first_and_the_total_counts_them_all() {
    let index = SmartIndex::open_in_memory().unwrap();
    for n in 0..30 {
        let text = if n == 7 {
            "ticket ticket ticket gate 12"
        } else {
            "a ticket somewhere in a long page of other words"
        };
        index
            .record(&picture(&format!("/s/{n}.png"), n, 1), text)
            .unwrap();
    }
    let found = index.find("ticket", 5).unwrap();
    assert_eq!(found.total, 30);
    assert_eq!(found.hits.len(), 5);
    assert_eq!(found.hits[0].path, "/s/7.png");
}

#[test]
fn words_read_before_documents_came_along_are_kept_and_searchable() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("smart.db");
    {
        // The layout F3b shipped.
        let conn = rusqlite::Connection::open(&file).unwrap();
        conn.execute_batch(
            "CREATE TABLE pictures (
                 path TEXT PRIMARY KEY, size INTEGER NOT NULL, modified INTEGER,
                 passes INTEGER NOT NULL DEFAULT 0, failed INTEGER NOT NULL DEFAULT 0, text TEXT
             );
             INSERT INTO pictures VALUES ('/s/DCIM/a.jpg', 10, 1, 1, 0, 'boarding pass');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let index = SmartIndex::open(&file).unwrap();
    assert_eq!(found(&index, "board")[0].0, "/s/DCIM/a.jpg");
    let (due, progress) = index.due(&phone(), &[Pass::Text]).unwrap();
    assert_eq!(progress, Progress { done: 1, total: 4 });
    assert_eq!(due.len(), 3);
    drop(index);
    // Opening it again changes nothing.
    let index = SmartIndex::open(&file).unwrap();
    assert_eq!(found(&index, "pass").len(), 1);
}

#[test]
fn a_stray_marker_in_what_was_read_cannot_fake_a_match() {
    let index = SmartIndex::open_in_memory().unwrap();
    index
        .record(&picture("/s/a.txt", 1, 1), "odd \u{2}bytes\u{3} here")
        .unwrap();
    assert_eq!(found(&index, "here")[0].1, "odd  bytes  [here]");
}

// ── documents ────────────────────────────────────────────────────────────

fn zipped(dir: &std::path::Path, name: &str, parts: &[(&str, &str)]) -> std::path::PathBuf {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (part, body) in parts {
        zip.start_file(*part, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn read_doc(path: &std::path::Path) -> std::result::Result<String, Missed> {
    documents::read(path, std::fs::metadata(path).map_or(0, |m| m.len()))
}

#[test]
fn a_word_file_gives_its_paragraphs_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    // Word splits words across runs, and keeps field codes beside the text.
    let doc = zipped(
        dir.path(),
        "Letter.docx",
        &[
            ("[Content_Types].xml", "<Types/>"),
            (
                "word/document.xml",
                r#"<w:document xmlns:w="w"><w:body>
                <w:p><w:r><w:t>Dear Ada</w:t></w:r><w:r><w:t xml:space="preserve">lin</w:t></w:r><w:r><w:t>e,</w:t></w:r></w:p>
                <w:p><w:r><w:instrText>PAGE \* MERGEFORMAT</w:instrText></w:r><w:r><w:t>Tea &amp; cake</w:t><w:tab/><w:t>&#163;4</w:t></w:r></w:p>
                </w:body></w:document>"#,
            ),
        ],
    );
    assert_eq!(read_doc(&doc).unwrap(), "Dear Adaline,\nTea & cake £4\n");
}

#[test]
fn sheets_slides_open_documents_and_books_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let sheet = zipped(
        dir.path(),
        "Budget.xlsx",
        &[(
            "xl/sharedStrings.xml",
            "<sst><si><t>Rent</t></si><si><r><t>Ele</t></r><r><t>ctricity</t></r></si></sst>",
        )],
    );
    assert_eq!(read_doc(&sheet).unwrap(), "Rent\nElectricity\n");

    let slides = zipped(
        dir.path(),
        "Talk.pptx",
        &[
            (
                "ppt/slides/slide10.xml",
                "<p:sld><a:p><a:r><a:t>Ten</a:t></a:r></a:p></p:sld>",
            ),
            (
                "ppt/slides/slide2.xml",
                "<p:sld><a:p><a:r><a:t>Two</a:t></a:r></a:p></p:sld>",
            ),
            ("ppt/slides/_rels/slide2.xml.rels", "<Relationships/>"),
        ],
    );
    assert_eq!(read_doc(&slides).unwrap(), "Two\nTen\n");

    let odt = zipped(
        dir.path(),
        "Notes.odt",
        &[(
            "content.xml",
            "<office:document-content><office:body><text:h>Plan</text:h><text:p>one<text:s/>two</text:p></office:body></office:document-content>",
        )],
    );
    assert_eq!(read_doc(&odt).unwrap(), "Plan\none two\n");

    let book = zipped(
        dir.path(),
        "Novel.epub",
        &[(
            "OEBPS/ch1.xhtml",
            "<html><head><title>Chapter One</title><style>p{color:red}</style><script>var x=1;</script></head><body><p>It was a dark&nbsp;night.</p></body></html>",
        )],
    );
    let text = read_doc(&book).unwrap();
    assert!(text.contains("Chapter One"), "{text:?}");
    assert!(text.contains("It was a dark night."), "{text:?}");
    assert!(
        !text.contains("color") && !text.contains("var x"),
        "{text:?}"
    );
}

#[test]
fn a_pdf_gives_its_words() {
    use pdf_extract::content::{Content, Operation};
    use pdf_extract::{Document, Object, Stream, dictionary};

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 24.into()]),
            Operation::new("Td", vec![72.into(), 700.into()]),
            Operation::new("Tj", vec![Object::string_literal("Invoice 2041")]),
            Operation::new("ET", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let the_page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content_id,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![the_page.into()], "Count" => 1,
            "Resources" => resources_id, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Invoice.pdf");
    doc.save(&path).unwrap();

    let text = read_doc(&path).unwrap();
    assert!(text.contains("Invoice 2041"), "{text:?}");
}

#[test]
fn damaged_missing_and_oversized_documents_say_whether_to_try_again() {
    let dir = tempfile::tempdir().unwrap();
    let junk_pdf = dir.path().join("junk.pdf");
    std::fs::write(&junk_pdf, b"%PDF-1.7\n1 0 obj << /Type /Catalog /Pages 9 0 R >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF").unwrap();
    assert!(matches!(read_doc(&junk_pdf), Err(Missed::ForGood(_))));
    let junk_zip = dir.path().join("junk.docx");
    std::fs::write(&junk_zip, b"PK not really").unwrap();
    assert!(matches!(read_doc(&junk_zip), Err(Missed::ForGood(_))));

    assert!(matches!(
        documents::read(&dir.path().join("gone.pdf"), 10),
        Err(Missed::Later(_))
    ));
    assert!(matches!(
        documents::read(&junk_pdf, 1 << 40),
        Err(Missed::ForGood(_))
    ));
    assert!(matches!(
        read_doc(&dir.path().join("photo.doc")),
        Err(Missed::ForGood(_))
    ));
    assert!(documents::readable("A.PDF") && documents::readable("b.docx"));
    assert!(!documents::readable("old.doc") && !documents::readable("pic.jpg"));
}

#[test]
fn a_huge_document_keeps_only_its_first_pages() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log.txt");
    std::fs::write(&log, "é".repeat(documents::MOST_TEXT)).unwrap();
    let text = read_doc(&log).unwrap();
    assert!(text.len() <= documents::MOST_TEXT && text.len() > documents::MOST_TEXT - 4);
    // A part that unpacks to far more than the zip holds stops early too.
    let body = format!("<sst>{}</sst>", "<si><t>word</t></si>".repeat(200_000));
    let sheet = zipped(dir.path(), "Big.xlsx", &[("xl/sharedStrings.xml", &body)]);
    assert!(body.len() > 4_000_000 && std::fs::metadata(&sheet).unwrap().len() < 200_000);
    assert!(read_doc(&sheet).unwrap().len() <= documents::MOST_TEXT);
}
