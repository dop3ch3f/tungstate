//! The backend over a real SMB server.
//!
//! Gated behind `--features samba-integration` and pointed at a server by
//! `TUNGSTATE_SMB_*`. CI runs it on Linux against Samba. Bring one up with:
//!
//! ```text
//! docker run -d --name tungstate-samba -p 445:445 \
//!   -e NETBIOS_DISABLE=1 -e AVAHI_DISABLE=1 -e WSDD2_DISABLE=1 \
//!   -e ACCOUNT_tungstate=s3cret -e UID_tungstate=1000 \
//!   -e SAMBA_GLOBAL_CONFIG_smb2_SPACE_max_SPACE_credits=256 \
//!   -e 'SAMBA_VOLUME_CONFIG_media=[media]; path=/shares/media; valid users = tungstate; guest ok = no; read only = no' \
//!   ghcr.io/servercontainers/samba:smbd-only-latest
//! docker exec tungstate-samba sh -c 'mkdir -p /shares/media && chown 1000 /shares/media'
//! ```
#![cfg(feature = "samba-integration")]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, SystemTime};

use tungstate_backend::{Backend, BackendError};
use tungstate_backend_smb::{Settings, SmbBackend};

fn settings(root: &str) -> Settings {
    let var =
        |name: &str, fallback: &str| std::env::var(name).unwrap_or_else(|_| fallback.to_string());
    Settings {
        host: var("TUNGSTATE_SMB_HOST", "127.0.0.1"),
        port: var("TUNGSTATE_SMB_PORT", "445").parse().ok(),
        root: root.to_string(),
        username: var("TUNGSTATE_SMB_USER", "tungstate"),
        password: var("TUNGSTATE_SMB_PASSWORD", "s3cret"),
        require_encryption: false,
    }
}

fn share() -> String {
    std::env::var("TUNGSTATE_SMB_SHARE").unwrap_or_else(|_| "media".to_string())
}

/// A folder of this test's own inside the share, made first, and a backend
/// rooted at it. Tests share one server, so each keeps to its own folder.
fn own(label: &str) -> (SmbBackend, String) {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder = format!("{label}-{stamp}");
    let at_share = SmbBackend::connect(&settings(&share()), Path::new(""), "nas").expect("share");
    at_share
        .create_dir_all(Path::new(&folder))
        .expect("own folder");
    let root = format!("{}/{folder}", share());
    (
        SmbBackend::connect(&settings(&root), Path::new(""), "nas").expect("rooted"),
        root,
    )
}

fn put(backend: &SmbBackend, path: &str, bytes: &[u8]) {
    let mut sink = backend.create_write(Path::new(path)).expect("create");
    sink.write_all(bytes).expect("write");
    sink.finish().expect("finish");
}

fn get(backend: &SmbBackend, path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    backend
        .open_read(Path::new(path))
        .expect("open")
        .read_to_end(&mut bytes)
        .expect("read");
    bytes
}

#[test]
fn a_file_round_trips_and_its_size_is_reported() {
    let (backend, _) = own("round-trip");
    put(&backend, "hello.txt", b"hello over smb");
    assert_eq!(get(&backend, "hello.txt"), b"hello over smb");
    let meta = backend.stat(Path::new("hello.txt")).unwrap();
    assert_eq!(meta.len, 14);
    assert!(!meta.is_dir);
    assert!(meta.modified.is_some());
}

#[test]
fn a_file_larger_than_one_request_streams_intact() {
    // Many times the 1 MiB request size, and not a multiple of it, so reads
    // and writes are genuinely split and the last of each is short.
    let (backend, _) = own("large");
    let big: Vec<u8> = (0..20_000_003_u32).map(|n| (n % 251) as u8).collect();
    put(&backend, "big.bin", &big);
    assert_eq!(
        backend.stat(Path::new("big.bin")).unwrap().len,
        big.len() as u64
    );
    assert_eq!(get(&backend, "big.bin"), big);
    assert_eq!(
        backend.read_prefix(Path::new("big.bin"), 10).unwrap(),
        &big[..10]
    );
    // Across a request boundary, and running off the end.
    assert_eq!(
        backend
            .read_range(Path::new("big.bin"), 13_000_000, 2_000_000)
            .unwrap(),
        &big[13_000_000..15_000_000]
    );
    assert_eq!(
        backend
            .read_range(Path::new("big.bin"), 20_000_000, 10)
            .unwrap(),
        &big[20_000_000..]
    );
}

#[test]
fn an_empty_file_reads_as_zero_bytes_rather_than_hanging() {
    let (backend, _) = own("empty");
    put(&backend, "nothing.txt", b"");
    assert!(get(&backend, "nothing.txt").is_empty());
}

#[test]
fn folders_are_made_and_listed_with_paths_relative_to_the_link_end() {
    let (backend, _) = own("listing");
    backend.create_dir_all(Path::new("2024/trip")).unwrap();
    // Again: finding it there is not an error.
    backend.create_dir_all(Path::new("2024/trip")).unwrap();
    put(&backend, "2024/trip/a.jpg", b"a");
    put(&backend, "top.txt", b"t");

    let mut top: Vec<String> = backend
        .read_dir(Path::new(""))
        .unwrap()
        .iter()
        .map(|e| {
            format!(
                "{}{}",
                e.path.display(),
                if e.meta.is_dir { "/" } else { "" }
            )
        })
        .collect();
    top.sort();
    assert_eq!(top, ["2024/", "top.txt"]);
    let inner = backend.read_dir(Path::new("2024/trip")).unwrap();
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].path, Path::new("2024/trip/a.jpg"));
}

#[test]
fn renaming_replaces_what_was_there_and_removing_takes_it_away() {
    let (backend, _) = own("rename");
    put(&backend, "a.tmp", b"new");
    put(&backend, "a.txt", b"old");
    backend
        .rename(Path::new("a.tmp"), Path::new("a.txt"))
        .unwrap();
    assert_eq!(get(&backend, "a.txt"), b"new");
    assert!(backend.stat(Path::new("a.tmp")).is_err());

    backend.create_dir_all(Path::new("empty")).unwrap();
    backend.remove_file(Path::new("a.txt")).unwrap();
    backend.remove_dir(Path::new("empty")).unwrap();
    assert!(backend.read_dir(Path::new("")).unwrap().is_empty());
}

#[test]
fn a_folder_that_is_not_empty_is_not_removed() {
    let (backend, _) = own("not-empty");
    backend.create_dir_all(Path::new("keep")).unwrap();
    put(&backend, "keep/me.txt", b"x");
    assert!(backend.remove_dir(Path::new("keep")).is_err());
    assert_eq!(get(&backend, "keep/me.txt"), b"x");
}

#[test]
fn a_missing_file_reports_not_found_rather_than_a_protocol_error() {
    // The engine reads "not found" as "nothing is there" in three places.
    let (backend, _) = own("missing");
    match backend.stat(Path::new("nope.txt")) {
        Err(BackendError::Io { source, .. }) => {
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("expected not found, got {other:?}"),
    }
    assert!(matches!(
        backend.stat(Path::new("no/such/folder.txt")),
        Err(BackendError::Io { .. })
    ));
}

#[test]
fn a_link_end_that_does_not_exist_yet_is_reachable_and_made_on_first_write() {
    let (_, root) = own("link-end");
    let end = SmbBackend::connect(&settings(&root), Path::new("inbox/2026"), "nas").unwrap();
    // Not made yet: empty, as a sync's new member is, rather than missing.
    assert!(end.read_dir(Path::new("")).unwrap().is_empty());
    // A folder inside it that is not there is still an error.
    assert!(end.read_dir(Path::new("nope")).is_err());
    end.root_token()
        .expect("the connection's folder is what must exist");
    end.create_dir_all(Path::new("")).unwrap();
    let mut sink = end.create_write(Path::new("a.txt")).unwrap();
    sink.write_all(b"landed").unwrap();
    sink.finish().unwrap();

    // Seen from the connection's folder, it is inside `inbox/2026`.
    let from_root = SmbBackend::connect(&settings(&root), Path::new(""), "nas").unwrap();
    assert_eq!(get(&from_root, "inbox/2026/a.txt"), b"landed");
    // And the link end sees only what is inside it.
    assert_eq!(end.read_dir(Path::new("")).unwrap().len(), 1);
}

#[test]
fn a_vanished_folder_stops_the_run_and_is_never_made_again() {
    let (backend, root) = own("vanishing");
    let at_share = SmbBackend::connect(&settings(&share()), Path::new(""), "nas").unwrap();
    let folder = root.split('/').next_back().unwrap().to_string();
    at_share.remove_dir(Path::new(&folder)).unwrap();

    assert!(matches!(
        backend.root_token(),
        Err(BackendError::RootUnreachable(_))
    ));
    // Listing it is not mistaken for an empty folder not made yet.
    assert!(matches!(
        backend.read_dir(Path::new("")),
        Err(BackendError::RootUnreachable(_))
    ));
    assert!(backend.create_dir_all(Path::new("recreated")).is_err());
    assert!(
        at_share.stat(Path::new(&folder)).is_err(),
        "it must not come back"
    );
}

#[test]
fn a_wrong_password_says_so() {
    let mut wrong = settings(&share());
    wrong.password = "definitely-not-it".into();
    assert!(matches!(
        SmbBackend::connect(&wrong, Path::new(""), "nas"),
        Err(BackendError::Auth { .. })
    ));
}

#[test]
fn a_share_that_does_not_exist_is_unreachable_rather_than_a_protocol_puzzle() {
    assert!(matches!(
        SmbBackend::connect(&settings("no-such-share"), Path::new(""), "nas"),
        Err(BackendError::RootUnreachable(_))
    ));
}

#[test]
fn a_modification_time_can_be_set_and_is_read_back() {
    let (backend, _) = own("mtime");
    put(&backend, "old.mp4", b"x");
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    assert!(backend.set_modified(Path::new("old.mp4"), then).unwrap());
    let read = backend
        .stat(Path::new("old.mp4"))
        .unwrap()
        .modified
        .unwrap();
    assert_eq!(
        read.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        1_700_000_000
    );
}

#[test]
fn a_listing_says_what_a_stat_would() {
    // What lets a walk skip a `stat` per file: a round trip each over SMB.
    let (backend, _) = own("complete");
    backend.create_dir_all(Path::new("2024")).unwrap();
    put(&backend, "a.jpg", b"a");
    put(&backend, "2024/b.mp4", b"bb");

    assert!(backend.listing_is_complete());
    let mut seen = 0;
    for folder in ["", "2024"] {
        for entry in backend.read_dir(Path::new(folder)).unwrap() {
            assert_eq!(
                entry.meta,
                backend.stat(&entry.path).unwrap(),
                "{}",
                entry.path.display()
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 3, "a.jpg, 2024 and 2024/b.mp4");
}

#[test]
fn the_server_lists_its_disk_shares_and_hides_the_dollar_ones() {
    let shares = tungstate_backend_smb::list_shares(&settings(""), "nas").expect("shares");
    assert!(shares.contains(&share()), "{shares:?}");
    assert!(shares.iter().all(|s| !s.ends_with('$')), "{shares:?}");
}

#[test]
fn listing_shares_with_a_wrong_password_says_so() {
    let mut wrong = settings("");
    wrong.password = "not-it".into();
    assert!(matches!(
        tungstate_backend_smb::list_shares(&wrong, "nas"),
        Err(BackendError::Auth { .. })
    ));
}

/// A server that needs a moment answers "still working" first, and hands back
/// the request's credits on that answer. smb-rs before 0.12.3 dropped them, so
/// a long move to a slow disk ran out and waited for ever, with no timeout.
///
/// The server above gives out 256 credits rather than Samba's 8192, so losing
/// them shows within half a gigabyte. It takes a slow disk to go wrong: on a
/// Mac, bind-mounting the share from the host is slow enough.
#[test]
fn a_server_that_is_slow_to_answer_never_runs_the_connection_dry() {
    let (done, finished) = std::sync::mpsc::channel();
    // On a thread of its own, because the fault being guarded against is a
    // wait that never ends.
    std::thread::spawn(move || {
        let (backend, _) = own("slow-answers");
        let block = vec![7_u8; 1024 * 1024];
        std::thread::scope(|scope| {
            for n in 0..4 {
                let (backend, block) = (&backend, &block);
                scope.spawn(move || {
                    let name = format!("{n}.bin");
                    let mut sink = backend.create_write(Path::new(&name)).expect("create");
                    for _ in 0..128 {
                        sink.write_all(block).expect("write");
                    }
                    sink.finish().expect("finish");
                    // A megabyte at a time, as the engine reads a file back.
                    let mut from = backend.open_read(Path::new(&name)).expect("open");
                    let mut buf = vec![0_u8; block.len()];
                    let mut read = 0;
                    while let got @ 1.. = from.read(&mut buf).expect("read") {
                        read += got;
                    }
                    assert_eq!(read, 128 * block.len());
                });
            }
        });
        let _ = done.send(());
    });
    finished
        .recv_timeout(Duration::from_secs(180))
        .expect("every file is written, and none waits for ever");
}

/// A relay to the server that stops for a moment in the middle of every large
/// reply, as Wi-Fi does. Returns the port it listens on.
fn stuttering_relay() -> u16 {
    fn forward(mut from: TcpStream, mut to: TcpStream, stutter: bool) -> std::io::Result<()> {
        loop {
            // Four bytes of length, then that many of message.
            let mut head = [0_u8; 4];
            from.read_exact(&mut head)?;
            let len = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
            let mut message = vec![0_u8; len];
            from.read_exact(&mut message)?;
            to.write_all(&head)?;
            let (first, rest) = message.split_at(len / 2);
            to.write_all(first)?;
            if stutter && len > 512 * 1024 {
                std::thread::sleep(Duration::from_millis(250));
            }
            to.write_all(rest)?;
        }
    }
    let server = settings("");
    let server = (server.host, server.port.unwrap_or(445));
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let server = TcpStream::connect((server.0.as_str(), server.1)).expect("server");
            let (up, down) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            std::thread::spawn(move || forward(up, down, false));
            std::thread::spawn(move || forward(server, client, true));
        }
    });
    port
}

/// smb-rs up to 0.13 gave up on a reply that paused for over 100 ms part way
/// and forgot the part it had. The connection was then out of step, and every
/// reply after it was lost.
#[test]
fn a_reply_that_pauses_half_way_is_still_read_whole() {
    let (direct, root) = own("stutter");
    let big: Vec<u8> = (0..8 * 1024 * 1024_u32).map(|n| (n % 251) as u8).collect();
    put(&direct, "big.bin", &big);

    let through = Settings {
        host: "127.0.0.1".into(),
        port: Some(stuttering_relay()),
        ..settings(&root)
    };
    let backend = SmbBackend::connect(&through, Path::new(""), "nas").expect("through the relay");
    let mut from = backend.open_read(Path::new("big.bin")).expect("open");
    let mut got = vec![0_u8; big.len()];
    for part in got.chunks_mut(1024 * 1024) {
        from.read_exact(part).expect("every reply arrives");
    }
    assert!(got == big, "the bytes are the ones that were sent");
}
