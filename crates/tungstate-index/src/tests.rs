use std::collections::HashSet;

use super::*;

fn file(key: &str, path: &str, size: u64, modified: i64) -> Named {
    Named {
        key: key.into(),
        path: path.into(),
        name: path.rsplit('/').next().unwrap_or(path).into(),
        folder: false,
        size,
        modified: Some(modified),
    }
}

fn folder(key: &str, path: &str) -> Named {
    Named {
        folder: true,
        ..file(key, path, 0, 0)
    }
}

fn ask(query: &str) -> Ask<'_> {
    Ask {
        query,
        hidden: false,
        order: Order::Newest,
        most: MOST,
    }
}

fn names(found: &Found) -> Vec<&str> {
    found.hits.iter().map(|h| h.name.as_str()).collect()
}

fn phone() -> NameIndex {
    let index = NameIndex::open_in_memory().unwrap();
    index
        .put(&[
            file("1", "/s/Download/Invoice-March.pdf", 10, 300),
            file("2", "/s/Download/invoice_april.pdf", 20, 400),
            file("3", "/s/Documents/MyInvoice2024.docx", 30, 100),
            file("4", "/s/DCIM/Camera/IMG_20240101_120000.jpg", 40, 200),
            folder("5", "/s/Documents/Invoices"),
            file("6", "/s/.thumbnails/invoice-thumb.jpg", 1, 500),
            file("7", "/s/Music/Café del Mar.mp3", 5, 50),
        ])
        .unwrap();
    index
}

#[test]
fn a_word_finds_every_name_starting_a_word_with_it() {
    let found = phone().find(&ask("invoice")).unwrap();
    // Folders first, then newest first; the hidden thumbnail is left out.
    assert_eq!(
        names(&found),
        [
            "Invoices",
            "invoice_april.pdf",
            "Invoice-March.pdf",
            "MyInvoice2024.docx"
        ]
    );
    assert_eq!(found.total, 4);
}

#[test]
fn every_typed_word_must_match_as_a_prefix() {
    let index = phone();
    assert_eq!(
        names(&index.find(&ask("inv mar")).unwrap()),
        ["Invoice-March.pdf"]
    );
    assert_eq!(
        names(&index.find(&ask("2024")).unwrap()),
        ["IMG_20240101_120000.jpg", "MyInvoice2024.docx"]
    );
    assert_eq!(names(&index.find(&ask("pdf")).unwrap()).len(), 2);
    // Not the middle of a word.
    assert_eq!(index.find(&ask("voice")).unwrap().total, 0);
}

#[test]
fn accents_and_case_do_not_matter() {
    let index = phone();
    assert_eq!(
        names(&index.find(&ask("CAFE")).unwrap()),
        ["Café del Mar.mp3"]
    );
}

#[test]
fn hidden_names_only_when_asked_for() {
    let index = phone();
    let mut with_hidden = ask("invoice");
    with_hidden.hidden = true;
    let found = index.find(&with_hidden).unwrap();
    assert_eq!(found.total, 5);
    assert!(names(&found).contains(&"invoice-thumb.jpg"));
}

#[test]
fn query_syntax_typed_by_a_person_is_just_text() {
    let index = phone();
    for odd in [
        "\"",
        "invoice\"",
        "NEAR(",
        "name:invoice",
        "-",
        "*",
        "AND OR",
    ] {
        index.find(&ask(odd)).unwrap();
    }
    assert_eq!(index.find(&ask("   ")).unwrap().total, 0);
}

#[test]
fn the_cap_limits_rows_but_not_the_count() {
    let index = phone();
    let mut few = ask("invoice");
    few.most = 2;
    let found = index.find(&few).unwrap();
    assert_eq!(found.hits.len(), 2);
    assert_eq!(found.total, 4);
}

#[test]
fn order_picks_which_rows_make_the_cut() {
    let index = phone();
    let mut biggest = ask("invoice");
    biggest.order = Order::Largest;
    biggest.most = 2;
    // The folder still leads; then the largest file.
    assert_eq!(
        names(&index.find(&biggest).unwrap()),
        ["Invoices", "MyInvoice2024.docx"]
    );
}

#[test]
fn a_renamed_file_replaces_its_old_row() {
    let index = phone();
    index
        .put(&[file("1", "/s/Download/Receipt-March.pdf", 10, 300)])
        .unwrap();
    assert_eq!(index.find(&ask("invoice mar")).unwrap().total, 0);
    assert_eq!(
        names(&index.find(&ask("receipt")).unwrap()),
        ["Receipt-March.pdf"]
    );
    assert_eq!(index.len().unwrap(), 7);
}

#[test]
fn keep_only_drops_what_the_feeder_no_longer_has() {
    let index = phone();
    let alive: HashSet<String> = ["1", "2", "3"].map(String::from).into();
    assert_eq!(index.keep_only(&alive).unwrap(), 4);
    assert_eq!(index.len().unwrap(), 3);
    assert_eq!(index.find(&ask("img")).unwrap().total, 0);
    // Twice in a row, as a second refresh would.
    assert_eq!(index.keep_only(&alive).unwrap(), 0);
}

#[test]
fn marks_survive_and_clear_empties_everything() {
    let index = phone();
    assert_eq!(index.marked("generation").unwrap(), None);
    index.mark("generation", "41").unwrap();
    index.mark("generation", "42").unwrap();
    assert_eq!(index.marked("generation").unwrap().as_deref(), Some("42"));
    index.clear().unwrap();
    assert!(index.is_empty().unwrap());
    assert_eq!(index.marked("generation").unwrap(), None);
    assert_eq!(index.find(&ask("invoice")).unwrap().total, 0);
}

#[test]
fn reopening_keeps_the_index_and_a_new_schema_starts_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.db");
    NameIndex::open(&path)
        .unwrap()
        .put(&[file("1", "/s/a.txt", 1, 1)])
        .unwrap();
    assert_eq!(NameIndex::open(&path).unwrap().len().unwrap(), 1);

    let raw = Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", SCHEMA + 1).unwrap();
    drop(raw);
    assert!(NameIndex::open(&path).unwrap().is_empty().unwrap());
}

#[test]
fn words_finds_the_words_inside_words() {
    assert_eq!(
        words("Scan2024Receipt.pdf"),
        "Scan2024Receipt.pdf Scan 2024 Receipt"
    );
    assert_eq!(words("PDFFile"), "PDFFile PDF File");
    assert_eq!(words("IMG_20240101.jpg"), "IMG_20240101.jpg");
    assert_eq!(words("notes"), "notes");
}

#[test]
fn hidden_means_a_dot_anywhere_in_the_path() {
    assert!(hidden("/s/.thumbnails/a.jpg"));
    assert!(hidden("/s/Download/.nomedia"));
    assert!(!hidden("/s/Download/a.b.c"));
}
