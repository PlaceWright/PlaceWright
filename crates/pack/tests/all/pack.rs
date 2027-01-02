//! Writing a pack and reading it back through the loader, in memory.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_pack::bundle::{Trailer, TRAILER_LEN};
use placewright_pack::{
    image, Fetch, GameOptions, Hash, Index, IndexError, Kind, LoadError, Loaded, Loader, Location,
    Logins, MemoryFetch, Pack, PackBuilder, Place, RelayAt, Reply, Saves, Side, Sides, Span,
    INDEX_PATH, MAX_ATTEMPTS, RETRY_DELAYS,
};

const BUILD: &str = "test-build";

fn originals() -> Vec<(&'static str, Kind, Vec<u8>)> {
    vec![
        (
            "placewright://textures/grid",
            Kind::Image,
            image::encode_png(2, 2, &[255; 16]).unwrap(),
        ),
        (
            "placewright://rigs/default",
            Kind::Rig,
            b"placewright-rig 1\n".repeat(200),
        ),
        (
            "placewright://animations/walk",
            Kind::Animation,
            b"walk".to_vec(),
        ),
        (
            "placewright://scripts/server",
            Kind::ServerScript,
            b"print(1)".to_vec(),
        ),
        (
            "placewright://scripts/client",
            Kind::ClientScript,
            b"print(2)".to_vec(),
        ),
    ]
}

fn builder() -> PackBuilder {
    let mut pack = PackBuilder::new();
    for (id, kind, bytes) in originals() {
        pack.add(id, kind, bytes);
    }
    pack.alias("rbxassetid://1", "placewright://textures/grid");
    pack
}

fn whole() -> Pack {
    builder().build(BUILD, Sides::BOTH).unwrap()
}

fn folder_fetch(pack: &Pack) -> MemoryFetch {
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    fetch
}

/// Polls until nothing is pending, moving the clock on so retries come due.
fn settle(loader: &mut Loader) -> Vec<Loaded> {
    let mut loaded = Vec::new();
    let mut now = 0.0;
    for _ in 0..1000 {
        loaded.extend(loader.poll(now));
        if loader.pending() == 0 {
            break;
        }
        now += 0.5;
    }
    loaded.sort_by(|a, b| a.id.cmp(&b.id));
    loaded
}

fn load_all(loader: &mut Loader, pack: &Pack) -> Vec<Loaded> {
    for id in pack.index.assets.keys() {
        loader.request(id);
    }
    settle(loader)
}

#[test]
fn a_pack_written_then_read_gives_the_same_bytes_as_a_folder_and_as_a_bundle() {
    let pack = whole();
    let mut expected: Vec<(String, Vec<u8>)> = originals()
        .into_iter()
        .map(|(id, _, bytes)| (id.to_owned(), bytes))
        .collect();
    expected.sort();
    let mut from_folder = Loader::new(
        Box::new(folder_fetch(&pack)),
        Location::Folder("pack".into()),
    );
    let mut bundle = MemoryFetch::new();
    bundle.insert("game.pwpack", pack.bundle());
    let mut from_bundle = Loader::new(Box::new(bundle), Location::Bundle("game.pwpack".into()));
    let folder = load_all(&mut from_folder, &pack);
    let bundled = load_all(&mut from_bundle, &pack);
    assert_eq!(folder, bundled);
    let got: Vec<(String, Vec<u8>)> = folder
        .into_iter()
        .map(|loaded| (loaded.id, loaded.result.unwrap()))
        .collect();
    assert_eq!(got, expected);
    assert_eq!(from_folder.index(), Some(&pack.index));
}

#[test]
fn the_same_assets_always_make_the_same_files() {
    assert_eq!(whole().folder(), whole().folder());
    assert_eq!(whole().bundle(), whole().bundle());
}

/// Takes a few bytes at a time, and no more than it has room for.
struct Small {
    room: usize,
    took: Vec<u8>,
}

impl std::io::Write for Small {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let some = bytes.len().min(7).min(self.room - self.took.len());
        self.took.extend_from_slice(&bytes[..some]);
        Ok(some)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_bundle_written_a_piece_at_a_time_is_the_one_made_in_memory() {
    let pack = whole();
    let bundle = pack.bundle();
    // The pieces, one after another, and what says where they are.
    let pieces: Vec<u8> = pack
        .pieces
        .values()
        .flat_map(|bytes| bytes.to_vec())
        .collect();
    assert!(bundle.starts_with(&pieces));
    let mut whole = Small {
        room: bundle.len(),
        took: Vec::new(),
    };
    pack.write_bundle(&mut whole).unwrap();
    assert!(whole.took == bundle);
    let mut full = Small {
        room: bundle.len() - 1,
        took: Vec::new(),
    };
    assert!(pack.write_bundle(&mut full).is_err());
}

#[test]
fn an_image_is_in_memory_once_for_the_builder_and_every_pack_made_with_it() {
    let mut builder = PackBuilder::new();
    let id = "placewright://images/test";
    builder.add(id, Kind::Image, vec![7; 1000]);
    let held = builder.named(Kind::Image).next().unwrap().1.as_ptr();
    let pack = builder.build("test", Sides::BOTH).unwrap();
    let piece = pack.index.assets[id].piece;
    assert_eq!(pack.pieces[&piece].as_ptr(), held);
    let client = pack.subset(Side::Client);
    assert_eq!(client.pieces[&piece].as_ptr(), held);
}

#[test]
fn text_is_compressed_and_images_are_stored_as_they_are() {
    let pack = whole();
    let piece_of = |id: &str| &pack.index.pieces[&pack.index.assets[id].piece];
    let rig = piece_of("placewright://rigs/default");
    assert_eq!(rig.encoding, placewright_pack::Encoding::Deflate);
    assert!(rig.stored_size < rig.size / 10);
    let grid = piece_of("placewright://textures/grid");
    assert_eq!(grid.encoding, placewright_pack::Encoding::None);
    // Too short to gain from it.
    let walk = piece_of("placewright://animations/walk");
    assert_eq!(walk.encoding, placewright_pack::Encoding::None);
}

#[test]
fn a_changed_asset_changes_only_its_piece_and_the_index() {
    let before = whole();
    let mut changed = builder();
    changed.add(
        "placewright://animations/walk",
        Kind::Animation,
        b"walk faster".to_vec(),
    );
    let after = changed.build(BUILD, Sides::BOTH).unwrap();
    let files = |pack: &Pack| -> std::collections::BTreeMap<String, Vec<u8>> {
        pack.folder().into_iter().collect()
    };
    let (before, after) = (files(&before), files(&after));
    let gone: Vec<&String> = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .collect();
    let new: Vec<&String> = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .collect();
    let rewritten: Vec<&String> = before
        .keys()
        .filter(|path| {
            after
                .get(*path)
                .is_some_and(|bytes| *bytes != before[*path])
        })
        .collect();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(rewritten, vec![&INDEX_PATH.to_owned()]);
    assert_eq!(
        *new[0],
        format!("pieces/{}", Hash::of(b"walk faster")),
        "a piece is named by the hash of its bytes"
    );
}

#[test]
fn a_reference_reaches_the_asset_it_stands_for() {
    let pack = whole();
    let mut loader = Loader::new(
        Box::new(folder_fetch(&pack)),
        Location::Folder("pack".into()),
    );
    loader.request("rbxassetid://1");
    loader.request("rbxassetid://2");
    let loaded = settle(&mut loader);
    let decoded = image::decode_png(loaded[0].result.as_ref().unwrap()).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(decoded.rgba, vec![255; 16]);
    assert_eq!(loaded[1].result, Err(LoadError::Unknown));
}

#[test]
fn a_corrupted_piece_is_refused_after_its_tries() {
    let pack = whole();
    let mut fetch = MemoryFetch::new();
    let id = "placewright://rigs/default";
    let hash = pack.index.assets[id].piece;
    for (path, mut bytes) in pack.folder() {
        if path == format!("pieces/{hash}") {
            bytes[3] ^= 0x40;
        }
        fetch.insert(&format!("pack/{path}"), bytes);
    }
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()));
    loader.request(id);
    loader.request("placewright://animations/walk");
    let loaded = settle(&mut loader);
    // Sorted by id: the walk, then the rig.
    assert!(loaded[0].result.is_ok());
    let error = loaded[1].result.clone().unwrap_err();
    assert!(
        matches!(error, LoadError::Corrupt { tries, .. } if tries == MAX_ATTEMPTS),
        "{error:?}"
    );
    assert!(error.to_string().contains("is damaged"), "{error}");
}

#[test]
fn a_truncated_piece_and_a_missing_piece_each_say_so() {
    let pack = whole();
    let rig = pack.index.assets["placewright://rigs/default"].piece;
    let walk = pack.index.assets["placewright://animations/walk"].piece;
    let mut fetch = MemoryFetch::new();
    for (path, mut bytes) in pack.folder() {
        if path == format!("pieces/{rig}") {
            bytes.truncate(bytes.len() / 2);
        }
        if path == format!("pieces/{walk}") {
            continue;
        }
        fetch.insert(&format!("pack/{path}"), bytes);
    }
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()));
    loader.request("placewright://rigs/default");
    loader.request("placewright://animations/walk");
    let loaded = settle(&mut loader);
    assert!(
        matches!(&loaded[1].result, Err(LoadError::Truncated { tries, .. }) if *tries == MAX_ATTEMPTS),
        "{:?}",
        loaded[1]
    );
    assert_eq!(
        loaded[0].result,
        Err(LoadError::Missing {
            location: format!("pack/pieces/{walk}")
        })
    );
    assert_eq!(
        loaded[0].result.as_ref().unwrap_err().to_string(),
        format!("`pack/pieces/{walk}` is missing from the game's files")
    );
}

#[test]
fn an_index_of_an_older_version_is_refused_with_a_clear_message() {
    let text = whole().index.write();
    let text = text.replacen("placewright-pack 3", "placewright-pack 2", 1);
    let error = Index::parse(text.as_bytes()).unwrap_err();
    assert_eq!(error, IndexError::Older { version: 2 });
    assert_eq!(
        error.to_string(),
        "the game's files are an older version (pack version 2) than this copy of the game \
         reads (3). They were made by an older PlaceWright: build the game again, or get its \
         current version"
    );
}

#[test]
fn an_index_of_a_newer_version_is_refused_with_a_clear_message() {
    let mut text = whole()
        .index
        .write()
        .replacen("placewright-pack 3", "placewright-pack 7", 1);
    // Whatever else a newer index changed, it is named by its version.
    text.push_str("something new\n");
    assert_eq!(
        Index::parse(text.as_bytes()),
        Err(IndexError::Newer { version: 7 })
    );
    let mut fetch = MemoryFetch::new();
    fetch.insert("pack/index", text.into_bytes());
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()));
    loader.request("placewright://rigs/default");
    let loaded = settle(&mut loader);
    let error = loaded[0].result.clone().unwrap_err();
    assert_eq!(error, LoadError::Index(IndexError::Newer { version: 7 }));
    assert_eq!(
        error.to_string(),
        "the game's files are a newer version (pack version 7) than this copy of the game \
         reads (up to 3). Get the current version of the game and try again"
    );
    assert_eq!(loader.failure(), Some(&error));

    // A bundle says its version in its trailer.
    let mut bundle = whole().bundle();
    let at = bundle.len() - TRAILER_LEN as usize;
    let mut trailer = Trailer::read(&bundle[at..]).unwrap();
    trailer.version = 9;
    bundle[at..].copy_from_slice(&trailer.to_bytes());
    let mut fetch = MemoryFetch::new();
    fetch.insert("game.pwpack", bundle);
    let mut loader = Loader::new(Box::new(fetch), Location::Bundle("game.pwpack".into()));
    loader.request("placewright://rigs/default");
    assert_eq!(
        settle(&mut loader)[0].result,
        Err(LoadError::Index(IndexError::Newer { version: 9 }))
    );
}

#[test]
fn the_games_id_and_its_places_are_in_every_sides_pack() {
    let place = |id, start| Place {
        id,
        max_players: 12,
        start,
    };
    let of = |places: Vec<Place>| {
        let mut pack = builder();
        pack.set_places(77, places);
        pack
    };
    let places = vec![place(5, false), place(9, true)];
    for sides in [Sides::BOTH, Sides::CLIENT, Sides::SERVER] {
        let pack = of(places.clone()).build(BUILD, sides).unwrap();
        let read = Index::parse(pack.index.write().as_bytes()).unwrap();
        assert_eq!((read.game_id, &read.places), (77, &places));
        assert_eq!(read.start_place(), Some(&place(9, true)));
    }
    // Players start in one place, and an id names one place.
    for wrong in [
        vec![place(5, false)],
        vec![place(5, true), place(9, true)],
        vec![place(5, true), place(5, false)],
    ] {
        let text = match of(wrong).build(BUILD, Sides::BOTH) {
            Ok(pack) => pack.index.write(),
            Err(_) => continue,
        };
        assert!(Index::parse(text.as_bytes()).is_err(), "{text}");
    }
}

#[test]
fn a_damaged_or_cut_index_is_refused() {
    let text = whole().index.write();
    let cut = &text.as_bytes()[..text.len() - 40];
    assert!(matches!(Index::parse(cut), Err(IndexError::Damaged(_))));
    let changed = text.replacen("sides client server", "sides client", 1);
    assert!(matches!(
        Index::parse(changed.as_bytes()),
        Err(IndexError::Damaged(_))
    ));
    assert_eq!(Index::parse(text.as_bytes()).unwrap(), whole().index);
}

#[test]
fn a_pack_of_another_build_or_for_the_other_side_is_refused() {
    let pack = whole();
    let mut loader = Loader::new(
        Box::new(folder_fetch(&pack)),
        Location::Folder("pack".into()),
    )
    .expect_build("another-build");
    loader.request("placewright://rigs/default");
    let error = settle(&mut loader)[0].result.clone().unwrap_err();
    assert_eq!(
        error.to_string(),
        "the game's files are from a different version (they are build test-build, this \
         copy is build another-build). Get the current version of the game and try again"
    );

    let server = pack.subset(Side::Server);
    let mut loader = Loader::new(
        Box::new(folder_fetch(&server)),
        Location::Folder("pack".into()),
    )
    .expect_build(BUILD)
    .expect_side(Side::Client);
    loader.request("placewright://rigs/default");
    assert_eq!(
        settle(&mut loader)[0].result,
        Err(LoadError::WrongSide(Side::Client))
    );
}

#[test]
fn the_client_pack_holds_no_server_scripts_and_the_server_pack_no_images() {
    let pack = whole();
    assert!(pack.index.misplaced().is_empty());
    let client = pack.subset(Side::Client);
    let server = pack.subset(Side::Server);
    for (pack, side) in [(&client, Side::Client), (&server, Side::Server)] {
        assert!(
            pack.index.misplaced().is_empty(),
            "{:?}",
            pack.index.misplaced()
        );
        for asset in pack.index.assets.values() {
            assert!(asset.kind.sides().has(side));
        }
        // Every piece the index names is there, and only those.
        assert_eq!(
            pack.pieces.keys().collect::<Vec<_>>(),
            pack.index.pieces.keys().collect::<Vec<_>>()
        );
    }
    let kinds =
        |pack: &Pack| -> Vec<Kind> { pack.index.assets.values().map(|asset| asset.kind).collect() };
    assert!(!kinds(&client).contains(&Kind::ServerScript));
    assert!(kinds(&client).contains(&Kind::ClientScript));
    assert!(!kinds(&server).contains(&Kind::Image));
    assert!(kinds(&server).contains(&Kind::ServerScript));
    assert!(server.index.aliases.is_empty());
    assert_eq!(client.index.aliases.len(), 1);

    // The check finds a pack that is wrong.
    let mut wrong = client.index.clone();
    wrong.assets.insert(
        "placewright://scripts/server".into(),
        pack.index.assets["placewright://scripts/server"].clone(),
    );
    assert_eq!(
        wrong.misplaced(),
        vec![
            "placewright://scripts/server is a server-script asset, which a client pack does \
              not carry"
                .to_owned()
        ]
    );
    // A builder told the sides leaves out what they do not carry.
    let built = builder().build(BUILD, Sides::SERVER).unwrap();
    assert_eq!(built, server);
}

/// A host that keeps every request and answers only when told to.
/// What a host was asked: the location, the span and where to answer.
type Asked = (String, Option<Span>, Reply);

#[derive(Clone, Default)]
struct Held(Rc<RefCell<Vec<Asked>>>);

impl Fetch for Held {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        self.0.borrow_mut().push((location.to_owned(), span, reply));
    }
}

#[test]
fn derived_packs_share_piece_bytes() {
    let pack = whole();
    assert!(!pack.pieces.is_empty());
    let derived = [
        pack.subset(Side::Client),
        pack.subset(Side::Server),
        pack.images_in_blocks_alone(),
        pack.meshes_ready_alone(&std::collections::BTreeSet::new()),
    ];
    for other in &derived {
        assert!(!other.pieces.is_empty());
        for (hash, bytes) in &other.pieces {
            assert_eq!(bytes.as_ptr(), pack.pieces[hash].as_ptr());
        }
    }
}

#[test]
fn a_host_that_never_answers_times_out_and_every_poll_returns_at_once() {
    let held = Held::default();
    let mut loader = Loader::new(Box::new(held.clone()), Location::Folder("pack".into()));
    loader.request("placewright://rigs/default");
    let mut now = 0.0;
    let mut loaded = Vec::new();
    while loaded.is_empty() && now < 1000.0 {
        loaded = loader.poll(now);
        now += 1.0;
    }
    let tries = held.0.borrow().len() as u32;
    assert_eq!(tries, MAX_ATTEMPTS);
    assert_eq!(
        loaded[0].result,
        Err(LoadError::TimedOut {
            location: "pack/index".into(),
            tries: MAX_ATTEMPTS
        })
    );
    let waited: f64 = RETRY_DELAYS.iter().sum::<f64>()
        + f64::from(MAX_ATTEMPTS) * placewright_pack::ATTEMPT_TIMEOUT;
    assert!(now >= waited && now < waited + 10.0, "{now}");
    // A late answer to a try that was given up changes nothing.
    held.0.borrow()[0].2.send(Ok(b"late".to_vec()));
    assert!(loader.poll(now).is_empty());
}

#[test]
fn a_small_piece_that_hangs_is_asked_for_once_more_and_either_answer_is_taken() {
    let pack = whole();
    let id = "placewright://rigs/default";
    let folder = pack.folder();
    let file = |path: &str| {
        let found = folder.iter().find(|(name, _)| name == path);
        found.unwrap().1.clone()
    };
    let piece = pack.index.resolve(id).unwrap().1.piece;
    let stored = file(&placewright_pack::piece_path(&piece));
    for answers in [0, 1] {
        let held = Held::default();
        let mut loader = Loader::new(Box::new(held.clone()), Location::Folder("pack".into()));
        loader.request(id);
        assert!(loader.poll(0.0).is_empty());
        held.0.borrow()[0].2.send(Ok(file(INDEX_PATH)));
        assert!(loader.poll(0.0).is_empty());
        let asked = || held.0.borrow().len() - 1;
        assert_eq!(asked(), 1);
        assert!(loader.poll(placewright_pack::HURRY).is_empty());
        assert_eq!(asked(), 1);
        for later in [0.5, 1.0, 9.0] {
            assert!(loader.poll(placewright_pack::HURRY + later).is_empty());
            assert_eq!(asked(), 2);
        }
        // One of them failing leaves the other to come.
        let reply = |which: usize| held.0.borrow()[1 + which].2.clone();
        reply(1 - answers).send(Err(placewright_pack::FetchError::Failed("cut".into())));
        assert!(loader.poll(15.0).is_empty());
        reply(answers).send(Ok(stored.clone()));
        assert!(loader.poll(16.0)[0].result.is_ok());
        assert_eq!(asked(), 2);
    }
}

/// A page whose cache holds on to one location: only what is fetched afresh is answered.
struct Stuck(MemoryFetch, String);

impl Fetch for Stuck {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        if !location.ends_with(&self.1) {
            self.0.fetch(location, span, reply);
        }
    }

    fn fetch_again(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        self.0.fetch(location, span, reply);
    }
}

#[test]
fn every_try_after_the_first_is_fetched_afresh() {
    // Too large to be hurried, so it is the next try that has to do it.
    let id = "placewright://pictures/large";
    let large: Vec<u8> = (0..200_000u32)
        .flat_map(|at| at.wrapping_mul(2_654_435_761).to_le_bytes())
        .collect();
    let mut builder = builder();
    builder.add(id, Kind::Animation, large.clone());
    let pack = builder.build(BUILD, Sides::BOTH).unwrap();
    let piece = pack.index.resolve(id).unwrap().1.piece;
    let stuck = Stuck(folder_fetch(&pack), piece.to_string());
    let mut loader = Loader::new(Box::new(stuck), Location::Folder("pack".into()));
    loader.request(id);
    let mut loaded = Vec::new();
    for second in 0..40 {
        loaded.extend(loader.poll(f64::from(second)));
    }
    assert_eq!(loaded.len(), 1, "it came at the second try");
    assert_eq!(loaded[0].result.as_ref().unwrap(), &large);
}

#[test]
fn answers_that_come_later_are_handed_over_by_a_later_poll() {
    let pack = whole();
    let held = Held::default();
    let mut loader = Loader::new(Box::new(held.clone()), Location::Bundle("game".into()));
    loader.request("placewright://rigs/default");
    loader.request("placewright://rigs/default");
    let bundle = pack.bundle();
    let mut answered = 0;
    let mut loaded = Vec::new();
    for turn in 0..10 {
        loaded.extend(loader.poll(f64::from(turn)));
        let asks: Vec<_> = held.0.borrow()[answered..].to_vec();
        for (location, span, reply) in asks {
            assert_eq!(location, "game");
            let len = bundle.len() as u64;
            let (start, end) = match span.expect("a bundle is read in spans") {
                Span::At { start, len } => (start, start + len),
                Span::Last { len: last } => (len - last, len),
            };
            reply.send(Ok(bundle[start as usize..end as usize].to_vec()));
            answered += 1;
        }
    }
    // The trailer, the index and the one piece; asked for twice, handed over once.
    assert_eq!(answered, 3);
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].result.as_ref().unwrap(),
        &b"placewright-rig 1\n".repeat(200)
    );
}

#[test]
fn a_host_that_sends_the_whole_file_for_a_span_still_works() {
    struct Whole(Vec<u8>);
    impl Fetch for Whole {
        fn fetch(&mut self, _: &str, _: Option<Span>, reply: Reply) {
            reply.send(Ok(self.0.clone()));
        }
    }
    let pack = whole();
    let mut loader = Loader::new(Box::new(Whole(pack.bundle())), Location::Bundle("x".into()));
    let loaded = load_all(&mut loader, &pack);
    assert!(loaded.iter().all(|loaded| loaded.result.is_ok()));
    assert_eq!(loaded.len(), pack.index.assets.len());
}

#[test]
fn a_pack_made_for_a_game_names_it_in_its_index() {
    assert_eq!(whole().index.game, None);
    let mut named = builder();
    named.set_game("Two Rooms");
    let pack = named.build(BUILD, Sides::BOTH).unwrap();
    let text = pack.index.write();
    assert!(text.contains("\ngame Two Rooms\n"), "{text}");
    let read = Index::parse(text.as_bytes()).unwrap();
    assert_eq!(read.game.as_deref(), Some("Two Rooms"));
    assert_eq!(read.subset(Side::Client).game.as_deref(), Some("Two Rooms"));
    named.set_game("two\nlines");
    assert!(named.build(BUILD, Sides::BOTH).is_err());
}

#[test]
fn a_games_options_are_carried_to_the_client_and_its_window_not_to_the_server() {
    let default = GameOptions::default();
    assert!(!whole().index.write().contains("\noptions"));
    for (hide_core_menu, fullscreen, line) in [
        (true, true, "\noptions hide-core-menu\n"),
        (false, false, "\noptions windowed\n"),
        (true, false, "\noptions hide-core-menu windowed\n"),
    ] {
        let options = GameOptions {
            hide_core_menu,
            fullscreen,
            ..default
        };
        let mut chosen = builder();
        chosen.set_options(options);
        let text = chosen.build(BUILD, Sides::BOTH).unwrap().index.write();
        assert!(text.contains(line), "{text}");
        let read = Index::parse(text.as_bytes()).unwrap();
        assert_eq!(read.options, options);
        assert_eq!(read.subset(Side::Client).options, options);
        // The server says where a player deletes their account, which is in the menu.
        let of_server = GameOptions {
            hide_core_menu,
            ..default
        };
        assert_eq!(read.subset(Side::Server).options, of_server);
    }
    // How a phone is held is of the window too.
    let turns = GameOptions {
        landscape: false,
        ..default
    };
    let mut chosen = builder();
    chosen.set_options(turns);
    let text = chosen.build(BUILD, Sides::BOTH).unwrap().index.write();
    assert!(text.contains("\noptions no-landscape\n"), "{text}");
    let read = Index::parse(text.as_bytes()).unwrap();
    assert_eq!(read.options, turns);
    assert_eq!(read.subset(Side::Server).options, default);
    // `Sensor` alone is the option's to turn into landscape.
    assert_eq!(
        [0, 1, 2, 3, 4].map(|way| default.orientation(way)),
        [0, 1, 2, 3, 2]
    );
    assert_eq!(
        [0, 1, 2, 3, 4].map(|way| turns.orientation(way)),
        [0, 1, 2, 3, 4]
    );
    // What the game has of the engine's own interface is told to both sides.
    let bare = GameOptions {
        chat: false,
        player_list: false,
        ..default
    };
    let mut chosen = builder();
    chosen.set_options(GameOptions {
        fullscreen: false,
        ..bare
    });
    let text = chosen.build(BUILD, Sides::BOTH).unwrap().index.write();
    assert!(
        text.contains("\noptions windowed no-chat no-player-list\n"),
        "{text}"
    );
    let read = Index::parse(text.as_bytes()).unwrap();
    assert!(!read.options.chat && !read.options.player_list && !read.options.fullscreen);
    assert_eq!(read.subset(Side::Server).options, bare);
    let bad = "placewright-pack 3\nbuild b\nsides client\noptions tiny\n";
    let bad = format!("{bad}end {}\n", Hash::of(bad.as_bytes()));
    let error = Index::parse(bad.as_bytes()).unwrap_err().to_string();
    assert!(
        error.contains("options [hide-core-menu] [windowed]"),
        "{error}"
    );
}

#[test]
fn how_players_log_in_is_carried_to_the_server_alone_and_with_no_secret() {
    assert!(!whole().index.write().contains("\nlogin"));
    let logins = Logins {
        guest: false,
        google: true,
        email: true,
        google_client: Some("desktop.example".to_owned()),
        google_secret: Some("hidden".to_owned()),
        google_web_client: Some("web.example".to_owned()),
        ..Logins::default()
    };
    let mut chosen = builder();
    chosen.set_logins(logins.clone());
    let text = chosen.build(BUILD, Sides::BOTH).unwrap().index.write();
    assert!(text.contains("\nlogin google email\n"), "{text}");
    let read = Index::parse(text.as_bytes()).unwrap();
    assert!(read.logins == logins && logins.has_screen());
    let server = read.subset(Side::Server);
    assert!(!server.write().contains("hidden"));
    assert_eq!(server.logins, logins.told());
    // A client asks its coordinator.
    assert!(!read.subset(Side::Client).write().contains("\nlogin"));
    assert!(logins.on_a_page().google);
    let unknown = Logins {
        google_web_client: None,
        ..logins
    };
    assert!(!unknown.on_a_page().google && !Logins::default().has_screen());
}

#[test]
fn where_the_privacy_policy_is_is_carried_to_the_client_alone() {
    let address = "https://example.com/privacy policy";
    let mut chosen = builder();
    chosen.set_privacy_policy(address);
    let text = chosen.build(BUILD, Sides::BOTH).unwrap().index.write();
    let read = Index::parse(text.as_bytes()).unwrap();
    assert_eq!(read.privacy_policy.as_deref(), Some(address));
    let client = read.subset(Side::Client);
    assert_eq!(client.privacy_policy.as_deref(), Some(address));
    assert_eq!(read.subset(Side::Server).privacy_policy, None);
    chosen.set_privacy_policy("two\nlines");
    assert!(chosen.build(BUILD, Sides::BOTH).is_err());
}

#[test]
fn where_a_game_saves_is_carried_to_the_client_and_not_the_server() {
    assert_eq!(whole().index.saves, None);
    for saves in [
        Saves::Data("Studio/Two Rooms".to_owned()),
        Saves::Beside("saves".to_owned()),
    ] {
        let mut chosen = builder();
        chosen.set_game("Two Rooms");
        chosen.set_saves(saves.clone());
        let pack = chosen.build(BUILD, Sides::BOTH).unwrap();
        let text = pack.index.write();
        let line = format!(
            "\nsaves {} {}\n",
            if matches!(saves, Saves::Data(_)) {
                "data"
            } else {
                "beside"
            },
            saves.folder()
        );
        assert!(text.contains(&line), "{text}");
        let read = Index::parse(text.as_bytes()).unwrap();
        assert_eq!(read.saves.as_ref(), Some(&saves));
        assert_eq!(read.subset(Side::Client).saves, Some(saves));
        assert_eq!(read.subset(Side::Server).saves, None);
    }
    let mut wrong = builder();
    wrong.set_saves(Saves::Beside("two\nlines".to_owned()));
    assert!(wrong.build(BUILD, Sides::BOTH).is_err());
    // A malformed line is refused with the line's form.
    let bad = "placewright-pack 3\nbuild b\nsides client\nsaves elsewhere x\n";
    let bad = format!("{bad}end {}\n", Hash::of(bad.as_bytes()));
    let error = Index::parse(bad.as_bytes()).unwrap_err().to_string();
    assert!(error.contains("saves data <folder>"), "{error}");
}

#[test]
fn a_thumbnail_is_the_picture_the_pack_has_for_it() {
    use placewright_pack::ids;
    let mut pack = PackBuilder::new();
    let mut add = |id: &str, kind| pack.add(id, kind, id.as_bytes().to_vec());
    add(&ids::asset(5), Kind::Image);
    add(&ids::asset(6), Kind::Mesh);
    add(ids::GAME_ICON, Kind::Image);
    add(ids::PERSON, Kind::Image);
    add("placewright://named/pass", Kind::Image);
    pack.alias("rbxthumb://type=GamePass&id=9", "placewright://named/pass");
    let index = pack.build(BUILD, Sides::CLIENT).unwrap().index;
    let of = |reference: &str| index.resolve(reference).map(|(id, _)| id.to_owned());
    for (reference, id) in [
        (
            "rbxthumb://type=Asset&id=5&w=150&h=150",
            Some(ids::asset(5)),
        ),
        (
            "RBXTHUMB://W=420&H=420&ID=5&TYPE=asset",
            Some(ids::asset(5)),
        ),
        // A mesh is no picture, and there is none of what the game does not hold.
        ("rbxthumb://type=Asset&id=6&w=150&h=150", None),
        ("rbxthumb://type=Asset&id=7&w=150&h=150", None),
        (
            "rbxthumb://type=GameIcon&id=1&w=50&h=50",
            Some(ids::GAME_ICON.to_owned()),
        ),
        (
            "rbxthumb://type=AvatarHeadShot&id=1&w=48&h=48",
            Some(ids::PERSON.to_owned()),
        ),
        (
            "rbxthumb://type=GamePass&id=9&w=150&h=150",
            Some("placewright://named/pass".to_owned()),
        ),
        ("rbxthumb://type=GamePass&id=8&w=150&h=150", None),
        ("rbxthumb://type=Nothing&id=5", None),
        ("rbxthumb://id=5", None),
        ("rbxthumb", None),
    ] {
        assert_eq!(of(reference), id, "{reference}");
    }
}

#[test]
fn an_id_of_a_form_names_what_was_made_of_the_asset_or_the_asset() {
    use placewright_pack::ids::Form;
    use placewright_pack::image::Effort;
    use placewright_pack::{FetchState, Fetches, Stored};
    let mut builder = PackBuilder::new();
    builder.add("placewright://a", Kind::Mesh, vec![1]);
    builder.add("placewright://b", Kind::Mesh, vec![2]);
    let hulls = Stored::new(&[3; 900], Kind::Hulls, Effort::Quick);
    assert!(hulls.bytes.len() < 900);
    builder.add_stored(&Form::Hulls.of("placewright://a"), Kind::Hulls, hulls);
    builder.alias("rbxassetid://1", "placewright://a");
    let pack = builder.build("b", Sides::BOTH).unwrap();
    let fetches = Fetches::default();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("p", pack.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("p".to_owned()));
    let mut loader = loader.report_to(&fetches);
    let mut had = |id: &str| {
        loader.request(id);
        loader.poll(0.0).remove(0).result
    };
    assert_eq!(had(&Form::Hulls.of("rbxassetid://1")), Ok(vec![3; 900]));
    assert_eq!(had(&Form::Drawn.of("rbxassetid://1")), Ok(vec![1]));
    assert_eq!(had(&Form::Hulls.of("placewright://b")), Ok(vec![2]));
    assert!(had(&Form::Hulls.of("placewright://c")).is_err());
    // It is the asset that is told of, and not its form.
    assert_eq!(fetches.state("rbxassetid://1"), Some(FetchState::Come));
    assert_eq!(fetches.pending(), 0);
    // What was kept ahead is given for a form only where it is what the form names.
    fetches.keep("rbxassetid://1".to_owned(), Some(&pack.index), vec![9]);
    assert_eq!(had(&Form::Hulls.of("rbxassetid://1")), Ok(vec![3; 900]));
    assert_eq!(had(&Form::Drawn.of("placewright://a")), Ok(vec![9]));
    // A pack for a browser is without them.
    let plain = pack.subset_of(Side::Client, &|kind| kind != Kind::Hulls);
    assert_eq!(plain.index.assets.len(), 2);
}

#[test]
fn a_pack_with_an_image_in_blocks_alone_gives_the_blocks_for_its_file() {
    use placewright_pack::ids::Form;
    let (one, two) = ("placewright://assets/1", "placewright://assets/2");
    let png = image::encode_png(2, 2, &[255; 16]).unwrap();
    let mut builder = PackBuilder::new();
    builder.add(one, Kind::Image, vec![1; 40]);
    builder.add(&Form::Drawn.of(one), Kind::Texture, vec![7; 40]);
    // One the packager made no blocks of keeps its file.
    builder.add(two, Kind::Image, png.clone());
    builder.add("placewright://meshes/m", Kind::Mesh, vec![3]);
    builder.add("placewright://meshes/m#drawn", Kind::DrawnMesh, vec![4]);
    builder.alias("rbxassetid://1", one);
    builder.alias("rbxassetid://2", two);
    let whole = builder.build(BUILD, Sides::CLIENT).unwrap();
    let pack = whole.images_in_blocks_alone();
    assert_eq!(pack.index.assets.len(), whole.index.assets.len() - 1);
    assert!(!pack.index.assets.contains_key(one));
    assert_eq!(pack.pieces.len(), 4);
    assert_eq!(
        pack.pieces.keys().collect::<Vec<_>>(),
        pack.index.pieces.keys().collect::<Vec<_>>()
    );
    // It is written and read as any index is.
    assert_eq!(
        Index::parse(pack.index.write().as_bytes()),
        Ok(pack.index.clone())
    );
    let mut loader = Loader::new(
        Box::new(folder_fetch(&pack)),
        Location::Folder("pack".into()),
    );
    let mut had = |id: &str| {
        loader.request(id);
        settle(&mut loader).remove(0).result
    };
    // By its id, by what stands for it, as a thumbnail and as what is drawn.
    for name in [
        one,
        "rbxassetid://1",
        "rbxthumb://type=Asset&id=1&w=150&h=150",
        "placewright://assets/1#drawn",
        "rbxassetid://1#drawn",
    ] {
        assert_eq!(had(name), Ok(vec![7; 40]), "{name}");
    }
    for name in [two, "rbxassetid://2", "rbxassetid://2#drawn"] {
        assert_eq!(had(name), Ok(png.clone()), "{name}");
    }
    assert_eq!(had("placewright://meshes/m"), Ok(vec![3]));
    assert!(had("placewright://assets/3").is_err());
    // A pack with no blocks is as it was.
    let plain = whole.subset_of(Side::Client, &|kind| kind != Kind::Texture);
    assert_eq!(plain.images_in_blocks_alone(), plain);
}

#[test]
fn a_pack_with_a_mesh_ready_alone_gives_that_for_its_file_and_its_hulls_by_its_name() {
    use placewright_pack::ids::Form;
    use std::collections::BTreeSet;
    let (one, two, three) = (
        "placewright://meshes/1",
        "placewright://meshes/2",
        "placewright://meshes/3",
    );
    let mut builder = PackBuilder::new();
    for (id, byte) in [(one, 1), (two, 2), (three, 3)] {
        builder.add(id, Kind::Mesh, vec![byte; 30]);
        builder.add(&Form::Hulls.of(id), Kind::Hulls, vec![byte + 20; 30]);
    }
    // One with bones has nothing ready to draw.
    for (id, byte) in [(one, 11), (two, 12)] {
        builder.add(&Form::Drawn.of(id), Kind::DrawnMesh, vec![byte; 30]);
    }
    builder.add("placewright://assets/i", Kind::Image, vec![9; 30]);
    builder.add("placewright://assets/i#drawn", Kind::Texture, vec![8; 30]);
    builder.alias("rbxassetid://1", one);
    builder.alias("rbxassetid://2", two);
    let whole = builder.build(BUILD, Sides::BOTH).unwrap();
    // The second is wanted as its file.
    let pack = whole.meshes_ready_alone(&BTreeSet::from([two.to_owned()]));
    assert_eq!(pack.index.assets.len(), whole.index.assets.len() - 1);
    assert!(!pack.index.assets.contains_key(one));
    assert_eq!(
        pack.pieces.keys().collect::<Vec<_>>(),
        pack.index.pieces.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        Index::parse(pack.index.write().as_bytes()),
        Ok(pack.index.clone())
    );
    let mut loader = Loader::new(
        Box::new(folder_fetch(&pack)),
        Location::Folder("pack".into()),
    );
    let mut had = |id: &str| {
        loader.request(id);
        settle(&mut loader).remove(0).result
    };
    for name in [one, "rbxassetid://1", "rbxassetid://1#drawn"] {
        assert_eq!(had(name), Ok(vec![11; 30]), "{name}");
    }
    for name in ["placewright://meshes/1#hulls", "rbxassetid://1#hulls"] {
        assert_eq!(had(name), Ok(vec![21; 30]), "{name}");
    }
    assert_eq!(had(two), Ok(vec![2; 30]));
    assert_eq!(had("rbxassetid://2#drawn"), Ok(vec![12; 30]));
    assert_eq!(had("rbxassetid://2#hulls"), Ok(vec![22; 30]));
    assert_eq!(had(three), Ok(vec![3; 30]));
    assert_eq!(had("placewright://meshes/3#drawn"), Ok(vec![3; 30]));
    // The image keeps its file: that is another choice.
    assert_eq!(had("placewright://assets/i"), Ok(vec![9; 30]));
}

#[test]
fn where_the_game_played_alone_sells_is_in_its_pack_and_in_no_other() {
    let mut pack = whole();
    assert!(!pack.index.write().contains("\nrelay"));
    let relay = RelayAt {
        address: "https://game.example".to_owned(),
        key: "a-public-key".to_owned(),
    };
    pack.index.relay = Some(relay.clone());
    let given = [("app-id", "com.studio.game, b.c"), ("key", "a-key")];
    let given = given.map(|(key, value)| (key.to_owned(), value.to_owned()));
    let stores = std::collections::BTreeMap::from([(
        "a-store".to_owned(),
        std::collections::BTreeMap::from(given),
    )]);
    pack.index.stores = stores.clone();
    let text = pack.index.write();
    assert!(text.contains("\nrelay https://game.example a-public-key\n"));
    let read = Index::parse(text.as_bytes()).unwrap();
    assert_eq!(read.relay, Some(relay));
    assert!(text.contains("\nstore a-store app-id com.studio.game, b.c\nstore a-store key a-key\n"));
    assert_eq!(read.stores, stores);
    let cut = text.replace("store a-store key a-key", "store a-store key");
    assert!(Index::parse(cut.as_bytes()).is_err());
    for side in [Side::Client, Side::Server] {
        assert_eq!(read.subset(side).relay, None);
        assert!(read.subset(side).stores.is_empty());
    }
}

#[test]
fn a_reference_with_spaces_after_it_finds_its_asset() {
    let mut builder = builder();
    builder.alias(
        "http://www.roblox.com/asset/?id=1",
        "placewright://textures/grid",
    );
    let index = builder.build(BUILD, Sides::BOTH).unwrap().index;
    let grid = index.resolve("rbxassetid://1");
    assert!(grid.is_some());
    for written in [
        "http://www.roblox.com/asset/?id=1 ",
        "rbxassetid://1  ",
        "placewright://textures/grid  ",
    ] {
        assert_eq!(index.resolve(written), grid, "{written:?}");
    }
    // Studio loads neither of these.
    for written in [" rbxassetid://1", "rbxassetid://1\n"] {
        assert_eq!(index.resolve(written), None, "{written:?}");
    }
}

#[test]
fn an_exact_alias_with_a_space_after_it_is_found_and_wins_over_the_trimmed_one() {
    let mut only_spaced = builder();
    only_spaced.alias("my alias ", "placewright://animations/walk");
    let index = only_spaced.build(BUILD, Sides::BOTH).unwrap().index;
    assert_eq!(
        index.resolve("my alias ").map(|(id, _)| id),
        Some("placewright://animations/walk")
    );

    let mut both = builder();
    both.alias("my alias", "placewright://rigs/default");
    both.alias("my alias ", "placewright://animations/walk");
    let index = both.build(BUILD, Sides::BOTH).unwrap().index;
    assert_eq!(
        index.resolve("my alias ").map(|(id, _)| id),
        Some("placewright://animations/walk")
    );
    assert_eq!(
        index.resolve("my alias").map(|(id, _)| id),
        Some("placewright://rigs/default")
    );
}

#[test]
fn a_reference_with_a_space_after_it_finds_an_image_held_in_blocks_alone() {
    use placewright_pack::ids::Form;
    let grid = "placewright://textures/grid";
    let drawn = Form::Drawn.of(grid);
    let mut builder = PackBuilder::new();
    builder.add(grid, Kind::Image, vec![1; 40]);
    builder.add(&drawn, Kind::Texture, vec![7; 40]);
    builder.alias("rbxassetid://1", grid);
    let pack = builder
        .build(BUILD, Sides::CLIENT)
        .unwrap()
        .images_in_blocks_alone();
    for written in [
        "placewright://textures/grid ",
        "placewright://textures/grid#drawn ",
        "rbxassetid://1#drawn ",
        "rbxassetid://1 #drawn",
    ] {
        assert_eq!(
            pack.index.resolve(written).map(|(id, _)| id),
            Some(drawn.as_str()),
            "{written:?}"
        );
    }
}

#[test]
fn a_file_of_the_project_is_found_by_its_path_as_written() {
    let mut builder = builder();
    builder.alias("asset://images/Door.png", "placewright://textures/grid");
    let index = builder.build("test", Sides::BOTH).unwrap().index;
    let found = index.resolve("asset://images/Door.png");
    assert!(found.is_some());
    assert_eq!(index.resolve("ASSET://images/Door.png "), found);
    assert_eq!(index.resolve("asset://images/door.png"), None);
}
