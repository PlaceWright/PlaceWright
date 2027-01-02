//! Uploading a project's assets, against a stand-in for the service on this computer. No
//! test reaches the network, and every id, key and asset is made up.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use placewright_download::{
    ApiKey, Downloader, Failure, NamedKey, OpenCloud, Outcome, OwnerId, Parcel, Review, Unsent,
    Uploader,
};
use placewright_pack::image;
use placewright_packager::assets::{Files, Seen};
use placewright_packager::naming::{self, Where};
use placewright_packager::{project, Project};
use placewright_testkit::open_cloud::{self as stand_in, Instead, KEY, USER};
use placewright_upload::{
    counts, items, run, start, Event, Ids, Item, Job, Lock, Pace, State, Summary, Sums, To,
};

const ME: To = To::User(USER);

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="W">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Decal" referent="D">
      <Properties>
        <string name="Name">Decal</string>
        <Content name="Texture"><url>asset://images/door.png</url></Content>
      </Properties>
    </Item>
    <Item class="Script" referent="C">
      <Properties>
        <string name="Name">Main</string>
        <ProtectedString name="Source"><![CDATA[local sound = Instance.new("Sound")
sound.SoundId = "asset://sounds/ding.wav"
sound.SoundId = "asset://sounds/" .. name
sound.SoundId = "asset://123.png"
]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
</roblox>
"#;

fn pace() -> Pace {
    Pace {
        first: Duration::from_millis(1),
        longest: Duration::from_millis(20),
        rounds: 6,
    }
}

fn png(shade: u8) -> Vec<u8> {
    image::encode_png(2, 2, &[shade; 16]).unwrap()
}

fn wav(seconds: usize) -> Vec<u8> {
    let len = 100 * seconds;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + len as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(100u32.to_le_bytes());
    out.extend(100u32.to_le_bytes());
    out.extend(b"\x01\0\x08\0data");
    out.extend((len as u32).to_le_bytes());
    out.extend(vec![128; len]);
    out
}

/// A game of one place with an image, a sound and one file named for its id.
struct Game(Project);

impl Game {
    fn new(name: &str) -> Game {
        let folder = placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "up", name);
        std::fs::write(folder.join("Test.rbxlx"), PLACE).unwrap();
        let file = folder.join(project::FILE_NAME);
        let text = "[game]\nname = \"T\"\n[[places]]\nid = 1\nfile = \"Test.rbxlx\"\n";
        std::fs::write(&file, text).unwrap();
        let game = Game(project::read(&file).unwrap());
        game.put("images/door.png", &png(1));
        game.put("sounds/ding.wav", &wav(1));
        game.put("123.png", &png(9));
        game
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.0.assets_folder().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn lock_path(&self) -> PathBuf {
        self.0.folder().join("assets.lock.toml")
    }

    fn lock(&self) -> Lock {
        Lock::read(&self.lock_path()).unwrap()
    }

    fn files(&self) -> Files {
        Files::of(&self.0, &mut Seen::default()).unwrap()
    }

    fn items(&self) -> Vec<Item> {
        items(&self.files(), &self.lock(), ME, &mut Sums::default())
    }

    fn states(&self) -> BTreeMap<String, State> {
        let items = self.items().into_iter();
        items.map(|item| (item.file, item.state)).collect()
    }

    fn job(&self) -> Job {
        Job {
            lock: self.lock_path(),
            to: ME,
            keys: vec![NamedKey::new("Mine", KEY).unwrap()],
            items: self.items(),
            anew: Default::default(),
            known: Default::default(),
        }
    }

    fn run(&self, cloud: &stand_in::OpenCloud) -> Summary {
        run_job(&self.job(), &OpenCloud::at(&cloud.address))
    }
}

fn run_job(job: &Job, service: &dyn placewright_upload::Service) -> Summary {
    run(job, service, pace(), &AtomicBool::new(false), &|_| ()).unwrap()
}

/// Every file under a folder that holds a text.
fn holding(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for item in std::fs::read_dir(folder).unwrap().flatten() {
        let path = item.path();
        if path.is_dir() {
            found.extend(holding(&path, text));
        } else if std::fs::read(&path)
            .is_ok_and(|bytes| bytes.windows(text.len()).any(|at| at == text.as_bytes()))
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_second_upload_sends_only_what_changed_and_a_clone_sends_nothing() {
    let (game, cloud) = (Game::new("twice"), stand_in::OpenCloud::start());
    cloud.state().waits = 2;
    let sent = game.run(&cloud);
    assert!(sent.is_whole(), "{sent:?}");
    assert_eq!(
        sent.uploaded.len(),
        2,
        "the file named for its id is there already"
    );
    {
        let state = cloud.state();
        let door = &state.given[0];
        assert_eq!(door.content_type, "image/png");
        assert_eq!(door.bytes, png(1));
        for part in [
            r#""assetType":"Image""#,
            r#""displayName":"door""#,
            r#""userId":"7""#,
            // No fee is agreed to.
            r#""expectedPrice":0"#,
        ] {
            assert!(door.request.contains(part), "{}", door.request);
        }
        for request in &state.requests {
            let agent = request
                .headers
                .iter()
                .find(|one| one.starts_with("user-agent: "));
            let agent = agent.unwrap().trim_start_matches("user-agent: ");
            assert_eq!(agent, concat!("PlaceWright/", env!("CARGO_PKG_VERSION")));
            assert!(!request.line.contains(KEY));
        }
    }
    assert_eq!(cloud.take_names(), ["door", "ding"]);

    let first = game.lock().of("images/door.png", ME).unwrap().id;
    game.put("images/door.png", &png(2));
    assert_eq!(game.states()["images/door.png"], State::Changed);
    assert!(game.run(&cloud).is_whole());
    assert_eq!(cloud.take_names(), ["door"]);
    let lock = game.lock();
    let door = lock.of("images/door.png", ME).unwrap();
    assert_eq!(door.was, [first]);
    assert!(lock.attempts.is_empty());

    // Somebody else's copy has no key, and asks the service for nothing.
    cloud.state().requests.clear();
    let clone = Job {
        keys: vec![],
        ..game.job()
    };
    let there = run_job(&clone, &OpenCloud::at(&cloud.address));
    assert!(there.is_whole() && there.uploaded.len() == 2, "{there:?}");
    assert!(cloud.state().requests.is_empty());
    assert_eq!(holding(game.0.folder(), KEY), [] as [PathBuf; 0]);
}

/// Passes everything on until a call it was told to die at, before it is made or after.
struct Dies<'a> {
    inner: OpenCloud,
    calls: AtomicUsize,
    at: usize,
    after: bool,
    reached: &'a AtomicBool,
}

impl Dies<'_> {
    fn pass<T>(&self, call: impl FnOnce() -> T) -> T {
        let this = self.calls.fetch_add(1, Ordering::Relaxed) == self.at;
        self.reached.fetch_or(this, Ordering::Relaxed);
        let die = || std::panic::resume_unwind(Box::new("stopped"));
        if this && !self.after {
            die();
        }
        let answer = call();
        if this {
            die();
        }
        answer
    }
}

impl Uploader for Dies<'_> {
    fn send(&self, parcel: &Parcel<'_>, over: Option<u64>, key: &ApiKey) -> Result<String, Unsent> {
        self.pass(|| self.inner.send(parcel, over, key))
    }
    fn outcome(&self, operation: &str, key: &ApiKey) -> Result<Outcome, Failure> {
        self.pass(|| self.inner.outcome(operation, key))
    }
    fn review(&self, id: u64, key: &ApiKey) -> Result<Review, Failure> {
        self.pass(|| self.inner.review(id, key))
    }
}

impl Downloader for Dies<'_> {
    fn download(&self, id: u64, key: &ApiKey) -> Result<Vec<u8>, Failure> {
        self.pass(|| self.inner.download(id, key))
    }
    fn owner(&self, id: u64, key: &ApiKey) -> Result<Option<OwnerId>, Failure> {
        self.pass(|| self.inner.owner(id, key))
    }
}

#[test]
fn stopped_at_any_moment_no_file_is_sent_twice() {
    let mut moments = 0;
    for after in [false, true] {
        for at in 0.. {
            let game = Game::new(&format!("stopped-{after}-{at}"));
            game.put("rock.fbx", b"Kaydara FBX Binary  \0 one");
            let cloud = stand_in::OpenCloud::start();
            cloud.state().waits = 1;
            let reached = AtomicBool::new(false);
            let dies = Dies {
                inner: OpenCloud::at(&cloud.address),
                calls: AtomicUsize::new(0),
                at,
                after,
                reached: &reached,
            };
            let job = game.job();
            let ended = std::panic::catch_unwind(AssertUnwindSafe(|| run_job(&job, &dies)));
            if !reached.load(Ordering::Relaxed) {
                assert!(ended.unwrap().is_whole());
                break;
            }
            moments += 1;
            assert!(ended.is_err());
            let again = game.run(&cloud);
            let mut names = cloud.take_names();
            names.sort();
            let all = names.len();
            names.dedup();
            assert_eq!(names.len(), all, "one was sent twice at {at}, {after}");
            // At most the one file that was on its way is not known of, and it is said.
            assert!(again.unsure.len() <= 1, "{again:?}");
            assert_eq!(again.uploaded.len() + again.unsure.len(), 3, "{again:?}");
            assert!(again.failed.is_empty() && again.refused.is_empty());
        }
    }
    assert!(moments >= 14, "{moments}");
}

#[test]
fn a_file_that_may_have_arrived_waits_for_the_developers_word() {
    let (game, cloud) = (Game::new("unsure"), stand_in::OpenCloud::start());
    cloud.state().instead.push_back(Instead::TakeAndCut);
    let cut = game.run(&cloud);
    assert_eq!(cut.unsure.iter().collect::<Vec<_>>(), ["images/door.png"]);
    assert!(cut.stopped.unwrap().contains("may have arrived"));
    assert_eq!(cut.left.iter().collect::<Vec<_>>(), ["sounds/ding.wav"]);
    let id = cloud.state().given[0].id;
    assert_eq!(cloud.take_names(), ["door"]);
    assert_eq!(game.states()["images/door.png"], State::MayHaveArrived);
    // The other goes on, and this one is left.
    assert_eq!(game.run(&cloud).unsure.len(), 1);
    assert_eq!(cloud.take_names(), ["ding"]);
    // Found on the developer's own page, its id is given.
    let known = Job {
        known: [("images/door.png".to_owned(), id)].into(),
        ..game.job()
    };
    let there = run_job(&known, &OpenCloud::at(&cloud.address));
    assert!(there.is_whole(), "{there:?}");
    assert_eq!(there.uploaded["images/door.png"], id);
    assert_eq!(cloud.take_names(), [] as [&str; 0]);

    // Or it is sent anew, where it was not there.
    game.put("images/door.png", &png(5));
    cloud.state().instead.push_back(Instead::TakeAndCut);
    game.run(&cloud);
    let anew = Job {
        anew: ["images/door.png".to_owned()].into(),
        ..game.job()
    };
    assert!(run_job(&anew, &OpenCloud::at(&cloud.address)).is_whole());
    assert_eq!(cloud.take_names(), ["door", "door"]);

    // An id of somebody else's is not taken.
    game.put("images/door.png", &png(6));
    let theirs = Job {
        to: To::Group(42),
        known: [("images/door.png".to_owned(), 5)].into(),
        items: items(
            &game.files(),
            &game.lock(),
            To::Group(42),
            &mut Sums::default(),
        ),
        ..game.job()
    };
    let refused = run_job(&theirs, &OpenCloud::at(&cloud.address));
    let why = &refused.failed["images/door.png"];
    assert!(why.contains("not one of group 42's"), "{why}");
}

#[test]
fn what_is_refused_is_told_and_what_would_meet_every_file_ends_the_run() {
    let (game, cloud) = (Game::new("refused"), stand_in::OpenCloud::start());
    let say = |game: &Game, instead: &[Instead]| {
        cloud.state().instead.extend(instead.iter().cloned());
        game.run(&cloud)
    };
    // The key, should the service repeat it, is not.
    let repeats = r#"{"code":"INVALID_ARGUMENT","message":"bad made-up-key-that-may-upload"}"#;
    let first = say(
        &game,
        &[Instead::Say(400, repeats), Instead::Become("Rejected")],
    );
    let why = &first.refused["images/door.png"];
    assert!(why.contains("bad (key)"), "{why}");
    assert!(first.refused["sounds/ding.wav"].contains("moderation"));
    assert!(!format!("{first:?}").contains(KEY));
    assert_eq!(holding(game.0.folder(), KEY), [] as [PathBuf; 0]);
    // It is not sent again as it is, and is when it is changed.
    cloud.take_names();
    assert_eq!(say(&game, &[]).refused.len(), 2);
    assert_eq!(cloud.take_names(), [] as [&str; 0]);
    game.put("images/door.png", &png(3));
    game.put("sounds/ding.wav", &wav(2));
    let priced = say(&game, &[Instead::Become("the price is more than expected")]);
    assert!(priced.refused["images/door.png"].contains("more than expected"));
    assert_eq!(priced.uploaded.len(), 1);

    // A limit, a key that will not do and a service that is gone are of no file.
    for (at, (status, said, word)) in [
        (
            429,
            r#"{"code":"RESOURCE_EXHAUSTED","message":"slow down"}"#,
            "too many",
        ),
        (
            400,
            r#"{"message":"Monthly upload quota reached"}"#,
            "quota",
        ),
        (
            403,
            r#"{"code":"INSUFFICIENT_SCOPE","message":"no"}"#,
            "asset:write",
        ),
        (401, "{}", "refused"),
    ]
    .into_iter()
    .enumerate()
    {
        let game = Game::new(&format!("limit-{at}"));
        let ended = say(&game, &vec![Instead::Say(status, said); 4]);
        cloud.state().instead.clear();
        let why = ended.stopped.unwrap();
        assert!(why.contains(word), "{status}: {why}");
        assert!(
            ended.refused.is_empty() && ended.left.len() == 2,
            "{status}"
        );
        assert!(game.lock().attempts.is_empty());
    }
    let game = Game::new("gone");
    let gone = run_job(&game.job(), &Gone);
    assert!(gone.unsure.is_empty() && gone.left.len() == 2, "{gone:?}");

    // The keys are tried in turn, and only the one that may is used after.
    let mut job = game.job();
    job.keys.insert(0, NamedKey::new("Old", "stale").unwrap());
    cloud.state().requests.clear();
    assert!(run_job(&job, &OpenCloud::at(&cloud.address)).is_whole());
    let stale = |one: &&stand_in::Request| one.headers.contains(&"x-api-key: stale".to_owned());
    assert_eq!(cloud.state().requests.iter().filter(stale).count(), 1);
}

/// A service that cannot be reached.
struct Gone;

impl Uploader for Gone {
    fn send(&self, _: &Parcel<'_>, _: Option<u64>, _: &ApiKey) -> Result<String, Unsent> {
        Err(Unsent {
            why: Failure::Network("gone".to_owned()),
            may_have_arrived: false,
        })
    }
    fn outcome(&self, _: &str, _: &ApiKey) -> Result<Outcome, Failure> {
        unreachable!("nothing was sent")
    }
    fn review(&self, _: u64, _: &ApiKey) -> Result<Review, Failure> {
        unreachable!("nothing was sent")
    }
}

impl Downloader for Gone {
    fn download(&self, _: u64, _: &ApiKey) -> Result<Vec<u8>, Failure> {
        unreachable!("nothing was sent")
    }
}

#[test]
fn what_roblox_was_looking_at_is_asked_after_later() {
    let (game, cloud) = (Game::new("looked-at"), stand_in::OpenCloud::start());
    cloud
        .state()
        .instead
        .push_back(Instead::Become("Reviewing"));
    assert!(game.run(&cloud).is_whole());
    assert_eq!(
        game.states()["images/door.png"],
        State::Uploaded { reviewing: true }
    );
    assert!(game.run(&cloud).is_whole());
    assert_eq!(
        game.states()["images/door.png"],
        State::Uploaded { reviewing: false }
    );
    assert_eq!(cloud.take_names(), ["door", "ding"]);

    // An operation that takes long is left, and the next run asks after it.
    game.put("images/door.png", &png(4));
    cloud.state().waits = 8;
    assert_eq!(game.run(&cloud).waiting.len(), 1);
    assert_eq!(game.states()["images/door.png"], State::Waiting);
    assert!(game.run(&cloud).is_whole());
    assert_eq!(cloud.take_names(), ["door"]);

    // Stopped, it begins no more.
    game.put("images/door.png", &png(5));
    let stop = AtomicBool::new(true);
    let job = game.job();
    let ended = run(&job, &OpenCloud::at(&cloud.address), pace(), &stop, &|_| ()).unwrap();
    assert_eq!(ended.left.len(), 1);
    assert_eq!(cloud.take_names(), [] as [&str; 0]);
}

#[test]
fn each_type_is_sent_as_roblox_takes_it_or_not_at_all() {
    let (game, cloud) = (Game::new("types"), stand_in::OpenCloud::start());
    let fbx = b"Kaydara FBX Binary  \0 one";
    let mp4 = include_bytes!("../../video/tests/clips/h264.mp4");
    let webm = include_bytes!("../../video/tests/clips/colours.webm");
    game.put(
        "rock.mesh",
        b"version 1.00\n1\n[0,0,0][0,0,1][0,0,0][1,0,0][0,0,1][0,0,0][0,1,0][0,0,1][0,0,0]",
    );
    game.put("rock.fbx", fbx);
    game.put("film.webm", webm);
    game.put("film.mp4", mp4);
    game.put("alone.webm", webm);
    game.put("copy.png", &png(1));
    game.put("long.wav", &wav(421));
    game.put(
        "wide.png",
        &image::encode_png(8000, 1, &[0; 32000]).unwrap(),
    );
    game.put("two.tga", &placewright_testkit::files::tga());
    let anim = r#"<roblox version="4"><Item class="KeyframeSequence" referent="K"><Properties><string name="Name">Wave</string></Properties></Item></roblox>"#;
    game.put("wave.rbxmx", anim.as_bytes());
    let all = game.items();
    let of = |name: &str| all.iter().find(|item| item.file == name).unwrap();
    for (name, why) in [
        ("alone.webm", "MP4"),
        ("long.wav", "7.0 minutes"),
        ("wide.png", "8000"),
    ] {
        let said = of(name).state.to_string();
        assert!(said.contains(why), "{name}: {said}");
    }
    assert_eq!(of("film.mp4").beside.as_deref(), Some("film.webm"));
    let limits = counts(
        all.iter()
            .filter(|item| item.beside.is_none() && item.is_to_send()),
    );
    assert_eq!(limits.len(), 2, "{limits:?}");
    assert!(limits[0].starts_with("1 sound counts"), "{limits:?}");

    // As a person chooses them: what is only kept beside another is sent for it.
    let mut job = game.job();
    job.items.retain(|item| item.beside.is_none());
    let sent = run_job(&job, &OpenCloud::at(&cloud.address));
    assert_eq!(sent.failed.len(), 3, "{sent:?}");
    {
        let given = &cloud.state().given;
        let mut kinds: Vec<_> = given.iter().map(|one| one.content_type.as_str()).collect();
        kinds.sort();
        // The copy of the door is the door.
        let taken = [
            "audio/wav",
            "image/png",
            "image/tga",
            "model/fbx",
            "model/x-rbxm",
            "video/mp4",
        ];
        assert_eq!(kinds, taken);
    }
    assert_eq!(sent.uploaded["copy.png"], sent.uploaded["images/door.png"]);
    let lock = game.lock();
    let rock = lock.of("rock.mesh", ME).unwrap();
    assert_eq!(rock.sent.from.as_deref(), Some("rock.fbx"));
    let model = rock.model.unwrap();
    assert_eq!(rock.id, model + 50000, "the mesh's own id");

    // An FBX keeps its id, so it is given new content.
    cloud.state().requests.clear();
    game.put("rock.fbx", b"Kaydara FBX Binary  \0 two");
    let mut job = game.job();
    job.items.retain(|item| item.file == "rock.mesh");
    assert!(run_job(&job, &OpenCloud::at(&cloud.address)).is_whole());
    let patch = format!("PATCH /assets/v1/assets/{model}");
    assert_eq!(cloud.state().requests[0].line, patch);
    assert_eq!(game.lock().of("rock.mesh", ME).unwrap().id, model + 50000);
}

#[test]
fn the_ids_take_the_places_of_the_paths() {
    let (game, cloud) = (Game::new("ids"), stand_in::OpenCloud::start());
    let classes = placewright_classdata::class_db();
    // The place as a folder, as only that is exported.
    let folder = game.0.folder().join("src");
    let dom = placewright_place::read_dom(PLACE.as_bytes()).unwrap();
    let options = placewright_project::Options {
        name: "Test".to_owned(),
        group_loose_parts: false,
    };
    let made = placewright_project::Folder::of_place(dom, &classes, &options);
    made.write(&folder, false).unwrap();
    let text = std::fs::read_to_string(&game.0.path).unwrap();
    let text = text.replace("Test.rbxlx", "src/default.project.json");
    std::fs::write(&game.0.path, text).unwrap();
    let game = Game(project::read(&game.0.path).unwrap());
    let export = |game: &Game| {
        let ids = Ids::of(&game.files(), &game.lock(), Some(ME), &mut Sums::default());
        let alone = placewright_project::alone(&game.0.place_path(&game.0.places[0]));
        let mut tree = alone.read(&classes).unwrap();
        let (turned, left) =
            naming::in_tree(&mut tree, &|reference, form| ids.turn(reference, form));
        let to = game.0.folder().join("out.rbxlx");
        tree.write_place(&classes, &to).unwrap();
        let text = std::fs::read_to_string(to).unwrap();
        (turned, left, ids.older(), text)
    };
    let (turned, left, _, _) = export(&game);
    assert_eq!((turned, left.len()), (1, 3), "{left:?}");
    assert!(left[0].why.contains("not uploaded to user 7"), "{left:?}");

    assert!(game.run(&cloud).is_whole());
    let (door, ding) = {
        let lock = game.lock();
        let id = |file| lock.of(file, ME).unwrap().id;
        (id("images/door.png"), id("sounds/ding.wav"))
    };
    let (turned, left, older, text) = export(&game);
    assert_eq!((turned, left.len(), older.len()), (3, 1, 0), "{left:?}");
    assert!(!left[0].whole && left[0].at.ends_with("Main:3"), "{left:?}");
    for id in [door, ding, 123] {
        assert!(text.contains(&format!("rbxassetid://{id}")), "{id}");
    }
    assert!(text.contains("\"asset://sounds/\" .. name"));

    // One changed since goes by the id it has, and is told of.
    game.put("images/door.png", &png(7));
    let (turned, _, older, _) = export(&game);
    assert_eq!(turned, 3);
    assert_eq!(older, [("images/door.png".to_owned(), State::Changed)]);

    // In the source files, for those who sync them with Studio.
    let ids = Ids::of(&game.files(), &game.lock(), Some(ME), &mut Sums::default());
    let edits = naming::in_sources(&game.0, Where::Places, &|reference, form| {
        ids.turn(reference, form)
    });
    edits.unwrap().write().unwrap();
    let script = std::fs::read_to_string(folder.join("world/Workspace/Main.server.luau")).unwrap();
    assert!(
        script.contains(&format!("sound.SoundId = \"rbxassetid://{ding}\"\n")),
        "{script}"
    );
    assert!(script.contains("\"asset://sounds/\" .. name"), "{script}");
}

#[test]
fn a_window_hears_of_each_step() {
    let (game, cloud) = (Game::new("window"), stand_in::OpenCloud::start());
    let service = Arc::new(OpenCloud::at(&cloud.address));
    let mut uploading = start(game.job(), service, pace());
    let mut heard = Vec::new();
    loop {
        let (events, over) = uploading.poll();
        heard.extend(events);
        if over {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(heard[0], Event::Sending("images/door.png".to_owned()));
    assert!(matches!(heard.last(), Some(Event::Ended(Ok(all))) if all.is_whole()));
    assert!(!format!("{heard:?}").contains(KEY));
}
