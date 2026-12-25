//! Writing a pack and reading it back through the loader, in memory.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_pack::bundle::{Trailer, TRAILER_LEN};
use placewright_pack::{
    image, Fetch, GameOptions, Hash, Index, IndexError, Kind, LoadError, Loaded, Loader, Location,
    MemoryFetch, Pack, PackBuilder, Place, Reply, Saves, Side, Sides, Span, INDEX_PATH,
    MAX_ATTEMPTS, RETRY_DELAYS,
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
fn an_index_of_a_newer_version_is_refused_with_a_clear_message() {
    let mut text = whole()
        .index
        .write()
        .replacen("placewright-pack 2", "placewright-pack 7", 1);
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
         reads (up to 2). Get the current version of the game and try again"
    );
    assert_eq!(loader.failure(), Some(&error));

    // A bundle says its version in its trailer.
    let mut bundle = whole().bundle();
    let at = bundle.len() - TRAILER_LEN as usize;
    let mut trailer = Trailer::read(&bundle[at..]).unwrap();
    trailer.version = 3;
    bundle[at..].copy_from_slice(&trailer.to_bytes());
    let mut fetch = MemoryFetch::new();
    fetch.insert("game.pwpack", bundle);
    let mut loader = Loader::new(Box::new(fetch), Location::Bundle("game.pwpack".into()));
    loader.request("placewright://rigs/default");
    assert_eq!(
        settle(&mut loader)[0].result,
        Err(LoadError::Index(IndexError::Newer { version: 3 }))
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
        assert_eq!(read.subset(Side::Server).options, default);
    }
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
    let bad = "placewright-pack 2\nbuild b\nsides client\noptions tiny\n";
    let bad = format!("{bad}end {}\n", Hash::of(bad.as_bytes()));
    let error = Index::parse(bad.as_bytes()).unwrap_err().to_string();
    assert!(
        error.contains("options [hide-core-menu] [windowed]"),
        "{error}"
    );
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
    let bad = "placewright-pack 1\nbuild b\nsides client\nsaves elsewhere x\n";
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
