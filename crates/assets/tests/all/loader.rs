//! The loader over files and over HTTP from a static server on 127.0.0.1 gives the
//! same results, failures included.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_assets::serve::{Faults, StaticServer};
use placewright_assets::{content, get, write_bundle, write_folder, FileFetch, HttpFetch};
use placewright_pack::{
    image, Fetch, FetchError, LoadError, Loaded, Loader, Location, Pack, Side, Sides, Span,
    INDEX_PATH,
};

const BUILD: &str = "test-build";

/// The engine's own pack, compressed quickly.
fn pack() -> Pack {
    content::engine_with(image::Effort::Quick)
        .unwrap()
        .build(BUILD, Sides::BOTH)
        .unwrap()
}

/// A fresh folder for one test.
fn scratch(name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "assets-loader", name)
}

/// Polls until nothing is pending, on the machine's clock run `speed` times as fast,
/// and returns what came, sorted by id, and the longest any one poll took.
fn settle(loader: &mut Loader, limit: Duration, speed: f64) -> (Vec<Loaded>, Duration) {
    let started = Instant::now();
    let mut loaded = Vec::new();
    let mut longest = Duration::ZERO;
    while started.elapsed() < limit {
        let before = Instant::now();
        loaded.extend(loader.poll(started.elapsed().as_secs_f64() * speed));
        longest = longest.max(before.elapsed());
        if loader.pending() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    loaded.sort_by(|a, b| a.id.cmp(&b.id));
    (loaded, longest)
}

/// Loads assets with the clock run 20 times as fast, so that retries come due
/// quickly while a fetch on this machine still has ample time.
fn load(fetch: Box<dyn Fetch>, location: Location, ids: &[&str]) -> Vec<Loaded> {
    let mut loader = Loader::new(fetch, location).expect_build(BUILD);
    for id in ids {
        loader.request(id);
    }
    settle(&mut loader, Duration::from_secs(60), 20.0).0
}

fn every_id(pack: &Pack) -> Vec<&str> {
    pack.index.assets.keys().map(String::as_str).collect()
}

#[test]
fn over_http_and_from_disk_a_pack_reads_the_same_as_a_folder_and_as_a_bundle() {
    // Compressed as a release's is.
    let pack = content::engine()
        .unwrap()
        .build(BUILD, Sides::BOTH)
        .unwrap();
    let folder = scratch("same");
    write_folder(&pack, &folder.join("game")).unwrap();
    write_bundle(&pack, &folder.join("game.pwpack")).unwrap();
    let server = StaticServer::start(&folder, 0).unwrap();
    let ids = every_id(&pack);
    let path = |name: &str| folder.join(name).to_string_lossy().into_owned();

    let disk = load(
        Box::new(FileFetch::new()),
        Location::Folder(path("game")),
        &ids,
    );
    assert_eq!(disk.len(), ids.len());
    assert!(disk.iter().all(|loaded| loaded.result.is_ok()), "{disk:?}");
    for (fetch, location) in [
        (
            Box::new(FileFetch::new()) as Box<dyn Fetch>,
            Location::Bundle(path("game.pwpack")),
        ),
        (
            Box::new(HttpFetch::new()),
            Location::Folder(format!("{}/game", server.url())),
        ),
        (
            Box::new(HttpFetch::new()),
            Location::Bundle(format!("{}/game.pwpack", server.url())),
        ),
    ] {
        // Not by `assert_eq`, which writes out tens of millions of bytes where they differ.
        let same = load(fetch, location.clone(), &ids) == disk;
        assert!(same, "{location:?}");
    }
    // A reference a place uses reaches the image that stands for it.
    let grid = load(
        Box::new(HttpFetch::new()),
        Location::Folder(format!("{}/game", server.url())),
        &["rbxassetid://6372755229"],
    );
    let decoded = image::decode_png(grid[0].result.as_ref().unwrap()).unwrap();
    let drawn = placewright_scene::placeholders::grid();
    assert_eq!(
        decoded.rgba,
        drawn.rgba(),
        "an image comes back exactly as drawn"
    );
}

#[test]
fn a_missing_piece_and_a_truncated_one_fail_alike_on_disk_and_over_http() {
    let pack = pack();
    let folder = scratch("broken");
    write_folder(&pack, &folder).unwrap();
    let missing = pack.index.assets[content::SUN].piece;
    let cut = pack.index.assets[content::MOON].piece;
    std::fs::remove_file(folder.join(format!("pieces/{missing}"))).unwrap();
    let server = StaticServer::start(&folder, 0).unwrap();
    server.set_faults(Faults {
        truncate: vec![format!("pieces/{cut}")],
        ..Faults::default()
    });
    let ids = [content::MOON, content::SUN];
    let over_http = load(
        Box::new(HttpFetch::new()),
        Location::Folder(server.url()),
        &ids,
    );
    // On disk the piece is cut short in the file itself.
    let piece = folder.join(format!("pieces/{cut}"));
    let bytes = std::fs::read(&piece).unwrap();
    std::fs::write(&piece, &bytes[..bytes.len() / 2]).unwrap();
    let base = folder.to_string_lossy().into_owned();
    let on_disk = load(
        Box::new(FileFetch::new()),
        Location::Folder(base.clone()),
        &ids,
    );
    for (loaded, base) in [(&over_http, server.url()), (&on_disk, base)] {
        let size = pack.index.pieces[&cut].stored_size;
        match &loaded[0].result {
            Err(LoadError::Truncated {
                expected,
                got,
                tries,
                ..
            }) => {
                assert_eq!((*expected, *got), (size, size / 2));
                assert_eq!(*tries, placewright_pack::MAX_ATTEMPTS);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            loaded[1].result,
            Err(LoadError::Missing {
                location: format!("{base}/pieces/{missing}")
            })
        );
    }
}

#[test]
fn a_slow_server_never_holds_a_poll() {
    let pack = pack();
    let folder = scratch("slow");
    write_folder(&pack, &folder).unwrap();
    let server = StaticServer::start(&folder, 0).unwrap();
    let slow = pack.index.assets[content::GRID].piece;
    server.set_faults(Faults {
        delay: [
            (INDEX_PATH.to_owned(), Duration::from_millis(300)),
            (format!("pieces/{slow}"), Duration::from_millis(1500)),
        ]
        .into(),
        ..Faults::default()
    });
    let mut loader = Loader::new(Box::new(HttpFetch::new()), Location::Folder(server.url()));
    loader.request(content::GRID);
    loader.request(content::SPAWN);
    let started = Instant::now();
    let (loaded, longest) = settle(&mut loader, Duration::from_secs(30), 1.0);
    assert!(started.elapsed() >= Duration::from_millis(1800));
    assert!(loaded.iter().all(|loaded| loaded.result.is_ok()));
    assert!(
        longest < Duration::from_millis(100),
        "a poll took {longest:?}"
    );
}

#[test]
fn a_pack_attached_to_the_end_of_an_executable_is_found_and_read() {
    let pack = pack();
    let folder = scratch("attached");
    let program = folder.join("game.exe");
    let mut bytes = b"MZ pretend this is a program".repeat(1000);
    bytes.extend(pack.bundle());
    std::fs::write(&program, bytes).unwrap();
    let fetch = FileFetch::attached(&program).unwrap();
    let ids = every_id(&pack);
    let loaded = load(
        Box::new(fetch),
        Location::Bundle(program.to_string_lossy().into_owned()),
        &ids,
    );
    assert_eq!(loaded.len(), ids.len());
    assert!(loaded.iter().all(|loaded| loaded.result.is_ok()));
    let plain = folder.join("plain.exe");
    std::fs::write(&plain, b"MZ no pack here".repeat(10)).unwrap();
    assert!(FileFetch::attached(&plain).is_err());
}

/// A 64-bit Windows program's headers, as far as an attached pack's reader looks,
/// with its security directory pointing at a certificate table at `table` of `len`
/// bytes.
fn program_head(table: u32, len: u32) -> Vec<u8> {
    let mut head = vec![0u8; 0x400];
    head[..2].copy_from_slice(b"MZ");
    head[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    head[0x80..0x84].copy_from_slice(b"PE\0\0");
    let optional = 0x80 + 24;
    head[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    head[optional + 108..optional + 112].copy_from_slice(&16u32.to_le_bytes());
    let security = optional + 112 + 4 * 8;
    head[security..security + 4].copy_from_slice(&table.to_le_bytes());
    head[security + 4..security + 8].copy_from_slice(&len.to_le_bytes());
    head
}

#[test]
fn a_pack_attached_to_a_program_signed_afterwards_is_found_through_its_headers() {
    let pack = pack();
    let folder = scratch("signed");
    let ids = every_id(&pack);
    // Each amount of padding signing may add before its table, 8-byte aligned.
    for padding in [0usize, 3, 7] {
        let mut body = b"pretend this is a program".repeat(40);
        body.extend(pack.bundle());
        body.extend(std::iter::repeat_n(0u8, padding));
        let table = 0x400 + body.len();
        let certificates = vec![0xabu8; 1000];
        let mut bytes = program_head(table as u32, certificates.len() as u32);
        bytes.extend(body);
        bytes.extend(&certificates);
        let program = folder.join(format!("signed-{padding}.exe"));
        std::fs::write(&program, bytes).unwrap();
        let fetch = FileFetch::attached(&program).unwrap();
        let loaded = load(
            Box::new(fetch),
            Location::Bundle(program.to_string_lossy().into_owned()),
            &ids,
        );
        assert_eq!(loaded.len(), ids.len());
        assert!(
            loaded.iter().all(|loaded| loaded.result.is_ok()),
            "{padding}"
        );
    }
    // Read back from the end, the signed program shows no pack: the table hides it.
    let mut bytes = program_head(0, 0);
    bytes.extend(pack.bundle());
    bytes.extend(vec![0xabu8; 1000]);
    let unsigned_headers = folder.join("unsigned-headers.exe");
    std::fs::write(&unsigned_headers, bytes).unwrap();
    assert!(FileFetch::attached(&unsigned_headers).is_err());
    // A program with headers but nothing signed reads from its end, as before.
    let mut bytes = program_head(0, 0);
    bytes.extend(pack.bundle());
    let unsigned = folder.join("unsigned.exe");
    std::fs::write(&unsigned, bytes).unwrap();
    assert!(FileFetch::attached(&unsigned).is_ok());
}

#[test]
fn the_built_in_pack_holds_the_textures_the_sky_and_the_rig_for_a_client() {
    let mut loader = placewright_assets::built_in(BUILD, Side::Client).unwrap();
    let index_ids = {
        loader.poll(0.0);
        let index = loader.index().unwrap();
        assert!(index.misplaced().is_empty());
        index.assets.keys().cloned().collect::<Vec<_>>()
    };
    for id in [
        content::GRID,
        content::SPAWN,
        content::SKY_SIDE,
        content::SKY_UP,
        content::SKY_DOWN,
        content::SUN,
        content::MOON,
        placewright_rig::bundled::DEFAULT_RIG,
        placewright_rig::bundled::WALK,
        placewright_scene::avatar::FACE,
    ] {
        assert!(index_ids.iter().any(|known| known == id), "{id}");
    }
    for id in &index_ids {
        loader.request(id);
    }
    let mut loaded = Vec::new();
    while loader.pending() > 0 {
        loaded.extend(loader.poll(0.0));
    }
    assert_eq!(loaded.len(), index_ids.len());
    for item in loaded {
        assert!(item.result.is_ok(), "{item:?}");
    }
}

/// Answers one request on `listener` with `answer`, and gives the request's head.
fn answer_once(listener: TcpListener, answer: &'static [u8]) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut head = String::new();
        let mut lines = BufReader::new(&stream);
        while !head.ends_with("\r\n\r\n") {
            assert!(lines.read_line(&mut head).unwrap() > 0, "{head}");
        }
        (&stream).write_all(answer).unwrap();
        head
    })
}

#[test]
fn a_host_is_reached_at_whichever_of_its_addresses_answers() {
    let folder = scratch("addresses");
    std::fs::write(folder.join("file"), b"0123456789").unwrap();
    // The server listens on 127.0.0.1 alone, and `localhost` may be `::1` first.
    let server = StaticServer::start(&folder, 0).unwrap();
    let url = format!("http://localhost:{}/file", server.port());
    assert_eq!(get(&url, None), Ok(b"0123456789".to_vec()));
    let middle = Span::At { start: 2, len: 3 };
    assert_eq!(get(&url, Some(middle)), Ok(b"234".to_vec()));
    assert_eq!(get(&url, Some(Span::Last { len: 2 })), Ok(b"89".to_vec()));
}

#[test]
fn a_host_is_reached_by_an_ipv6_address_in_brackets() {
    let Ok(listener) = TcpListener::bind(("::1", 0)) else {
        eprintln!("skipped: this machine has no IPv6");
        return;
    };
    let port = listener.local_addr().unwrap().port();
    let asked = answer_once(listener, b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
    let url = format!("http://[::1]:{port}/a/b");
    assert_eq!(get(&url, None), Ok(b"hi".to_vec()));
    let head = asked.join().unwrap();
    assert!(head.starts_with("GET /a/b HTTP/1.1\r\n"), "{head}");
    assert!(
        head.contains(&format!("\r\nHost: [::1]:{port}\r\n")),
        "{head}"
    );
}

#[test]
fn a_host_that_says_it_will_send_too_much_is_refused() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let asked = answer_once(
        listener,
        b"HTTP/1.1 200 OK\r\nContent-Length: 4294967297\r\n\r\nhi",
    );
    let answer = get(&url, None);
    assert!(
        matches!(&answer, Err(FetchError::Failed(why)) if why.contains("too long")),
        "{answer:?}"
    );
    asked.join().unwrap();
}
