//! The loader over files and over HTTP from a static server on 127.0.0.1 gives the
//! same results, failures included.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use placewright_assets::serve::{Faults, StaticServer};
use placewright_assets::{content, write_bundle, write_folder, FileFetch, HttpFetch};
use placewright_pack::{
    image, Fetch, LoadError, Loaded, Loader, Location, Pack, Side, Sides, INDEX_PATH,
};

const BUILD: &str = "test-build";

fn pack() -> Pack {
    content::engine()
        .unwrap()
        .build(BUILD, Sides::BOTH)
        .unwrap()
}

/// A fresh folder for one test.
fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("assets-loader")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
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
    let pack = pack();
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
        assert_eq!(load(fetch, location.clone(), &ids), disk, "{location:?}");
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
    // In memory, everything comes in the poll that asks for it.
    let loaded = loader.poll(0.0);
    assert_eq!(loaded.len(), index_ids.len());
    for item in loaded {
        assert!(item.result.is_ok(), "{item:?}");
    }
}
