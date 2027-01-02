//! Fetching assets, against a stand-in service on this machine and against a fake
//! downloader. No test reaches the network, and every id, key and asset is made up.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use placewright_download::{
    fetch, look_up_here, why_not, Answer, ApiKey, Cache, Details, Downloader, Event, Failure,
    Fetching, Job, Lookup, NamedKey, OpenCloud, Owner, OwnerId, Pace,
};
use placewright_roles::Goods;

const KEY: &str = "made-up-key";

/// A folder of its own for a test, under the build folder.
fn folder(name: &str) -> PathBuf {
    placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "download", name)
}

/// Waits short enough for a test.
fn quick() -> Pace {
    Pace {
        delays: [Duration::from_millis(5); 3],
        longest: Duration::from_secs(3),
    }
}

fn named(name: &str, key: &str) -> NamedKey {
    NamedKey::new(name, key).unwrap()
}

fn job(root: &Path, ids: &[u64]) -> Job {
    Job {
        ids: ids.to_vec(),
        folder: root.join("project/assets"),
        cache: Cache::at(root.join("cache")),
        keys: vec![named("Mine", KEY)],
        again: false,
    }
}

/// Runs a job to its end and gives how each asset ended, with what was started.
fn run(job: &Job, downloader: &dyn Downloader) -> (BTreeMap<u64, Event>, Vec<u64>) {
    let events = Mutex::new(Vec::new());
    fetch(job, downloader, quick(), &AtomicBool::new(false), &|e| {
        events.lock().unwrap().push(e);
    });
    let mut ends = BTreeMap::new();
    let mut started = Vec::new();
    for event in events.into_inner().unwrap() {
        let id = match &event {
            Event::Started(id) => {
                started.push(*id);
                continue;
            }
            Event::KeyRefused(_) => continue,
            Event::Cached(id) | Event::Downloaded(id) | Event::Failed(id, _) => *id,
        };
        assert!(ends.insert(id, event).is_none(), "{id} ended twice");
    }
    started.sort_unstable();
    (ends, started)
}

type Answers = Vec<Result<Vec<u8>, Failure>>;

/// A downloader that gives what it is told, and notes each id asked of it.
#[derive(Default)]
struct Fake {
    /// What each id gives, in turn; the last is given for ever.
    answers: Mutex<BTreeMap<u64, Answers>>,
    asked: Mutex<Vec<u64>>,
}

impl Fake {
    fn with(self, id: u64, answers: &[Result<&[u8], Failure>]) -> Fake {
        let answers = answers.iter().cloned().map(|a| a.map(<[u8]>::to_vec));
        self.answers.lock().unwrap().insert(id, answers.collect());
        self
    }

    fn take_asked(&self) -> Vec<u64> {
        let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.sort_unstable();
        asked
    }
}

impl Downloader for Fake {
    fn download(&self, id: u64, _key: &ApiKey) -> Result<Vec<u8>, Failure> {
        self.asked.lock().unwrap().push(id);
        let mut answers = self.answers.lock().unwrap();
        let answers = answers.get_mut(&id).ok_or(Failure::NotFound)?;
        if answers.len() > 1 {
            answers.remove(0)
        } else {
            answers[0].clone()
        }
    }
}

#[test]
fn nothing_is_fetched_twice_and_projects_share_the_cache() {
    let root = folder("shared");
    let fake = Fake::default()
        .with(11, &[Ok(b"OggS one")])
        .with(12, &[Ok(b"version 2.00 two")]);
    let first = job(&root, &[11, 12, 13, 11]);
    let (ends, started) = run(&first, &fake);
    assert_eq!(started, [11, 12, 13]);
    assert_eq!(ends[&11], Event::Downloaded(11));
    assert_eq!(ends[&13], Event::Failed(13, Failure::NotFound));
    assert_eq!(fake.take_asked(), [11, 12, 13]);
    assert_eq!(
        std::fs::read(first.folder.join("11.ogg")).unwrap(),
        b"OggS one"
    );
    assert_eq!(first.cache.size().0, 2, "a failure is not kept");

    // The same project again, as a retry: only what is missing is asked for.
    let (ends, _) = run(&first, &fake);
    assert_eq!(ends.keys().copied().collect::<Vec<_>>(), [13]);
    assert_eq!(fake.take_asked(), [13]);

    // Another project: from the cache, with no request.
    let second = Job {
        folder: root.join("other/assets"),
        keys: vec![],
        ..job(&root, &[11, 12])
    };
    let (ends, started) = run(&second, &fake);
    assert_eq!((ends[&11].clone(), started), (Event::Cached(11), vec![]));
    assert_eq!(fake.take_asked(), [] as [u64; 0]);
    assert_eq!(
        std::fs::read(second.folder.join("12.mesh")).unwrap(),
        b"version 2.00 two"
    );

    // Cleared, it holds nothing, and what else is in its folder is left.
    let note = first.cache.folder().join("note.txt");
    std::fs::write(&note, "mine").unwrap();
    first.cache.clear().unwrap();
    assert_eq!(first.cache.size(), (0, 0));
    assert!(note.exists() && first.cache.get(11).is_none());
}

#[test]
fn a_damaged_or_unfinished_copy_is_fetched_again() {
    let root = folder("damaged");
    let good: &[u8] = b"OggS whole";
    let job = job(&root, &[21, 22, 23]);
    let mut fake = Fake::default();
    for id in [21, 22, 23] {
        job.cache.put(id, good).unwrap();
        fake = fake.with(id, &[Ok(good)]);
    }
    let cached = |name: &str| job.cache.folder().join(name);
    std::fs::write(cached("21"), &good[..6]).unwrap();
    std::fs::write(cached("22"), b"OggS wh0le").unwrap();
    std::fs::remove_file(cached("23.record")).unwrap();
    let (ends, _) = run(&job, &fake);
    for id in [21, 22, 23] {
        assert_eq!(ends[&id], Event::Downloaded(id));
        assert_eq!(job.cache.get(id).as_deref(), Some(good));
    }
}

#[test]
fn an_asset_asked_for_again_takes_the_place_of_both_copies() {
    let root = folder("again");
    let mut job = job(&root, &[31]);
    run(&job, &Fake::default().with(31, &[Ok(b"OggS old")]));
    job.again = true;
    // Failing leaves what there was.
    run(&job, &Fake::default());
    assert_eq!(job.cache.get(31).as_deref(), Some(&b"OggS old"[..]));
    let (ends, _) = run(&job, &Fake::default().with(31, &[Ok(b"RIFF....WAVE")]));
    assert_eq!(ends[&31], Event::Downloaded(31));
    assert_eq!(job.cache.get(31).as_deref(), Some(&b"RIFF....WAVE"[..]));
    assert!(job.folder.join("31.wav").exists() && !job.folder.join("31.ogg").exists());
    assert!(job.folder.join("31.ogg.replaced").exists());
}

#[test]
fn what_may_pass_is_tried_again_and_what_ends_the_run_does() {
    let root = folder("tries");
    let lost = || Err(Failure::Network("cut".into()));
    let busy = |wait| Err(Failure::RateLimited(wait));
    let ok: Result<&[u8], Failure> = Ok(b"OggS");
    let fake = Fake::default()
        .with(41, &[lost(), busy(None), ok.clone()])
        .with(42, &[busy(Some(Duration::from_millis(30))), ok.clone()])
        .with(43, &[lost()]);
    let (ends, _) = run(&job(&root, &[41, 42, 43]), &fake);
    assert_eq!(ends[&41], Event::Downloaded(41));
    assert_eq!(ends[&42], Event::Downloaded(42));
    assert_eq!(ends[&43], Event::Failed(43, Failure::Network("cut".into())));
    let asked = fake.take_asked();
    assert_eq!(asked.iter().filter(|&&id| id == 43).count(), 4);

    // A wait longer than is waited out, a refused key, and a connection that is gone
    // each end the run: every asset is told of, and few are asked for.
    let ids: Vec<u64> = (100..160).collect();
    for (name, failure) in [
        ("long", Failure::RateLimited(Some(Duration::from_secs(900)))),
        ("key", Failure::KeyRefused),
        ("gone", Failure::Network("gone".into())),
    ] {
        let mut fake = Fake::default();
        for &id in &ids {
            fake = fake.with(id, &[Err(failure.clone())]);
        }
        let (ends, _) = run(&job(&root.join(name), &ids), &fake);
        assert_eq!(ends.len(), ids.len());
        assert!(ends
            .iter()
            .all(|(id, end)| *end == Event::Failed(*id, failure.clone())));
        let mut asked = fake.take_asked();
        asked.dedup();
        assert!(asked.len() <= 12, "{name}: {} asked", asked.len());
    }
}

#[test]
fn a_run_on_its_own_thread_can_be_stopped() {
    let root = folder("stopped");
    let ids: Vec<u64> = (1..500).collect();
    let mut fake = Fake::default();
    for &id in &ids {
        fake = fake.with(
            id,
            &[Err(Failure::RateLimited(Some(Duration::from_secs(2))))],
        );
    }
    let fake = Arc::new(fake);
    let mut running = Fetching::start(job(&root, &ids), fake.clone(), quick());
    running.stop();
    let started = std::time::Instant::now();
    while !running.poll().1 {
        assert!(started.elapsed().as_secs() < 30, "it did not stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(fake.take_asked().len() <= 4);
}

/// One request as the stand-in service got it.
#[derive(Clone, Debug)]
struct Request {
    path: String,
    headers: BTreeMap<String, String>,
}

type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// A stand-in service: answers each request with what `reply` gives for it, and notes
/// it. It is given its own address.
fn serve(
    reply: impl Fn(&Request, &str) -> Reply + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<Request>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (noted, here, reply) = (Arc::clone(&requests), address.clone(), Arc::new(reply));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (noted, here, reply) = (Arc::clone(&noted), here.clone(), Arc::clone(&reply));
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else {
                    return;
                };
                let headers = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .filter_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        Some((name.to_ascii_lowercase(), value.trim().to_owned()))
                    })
                    .collect();
                let request = Request {
                    path: first.split(' ').nth(1).unwrap().to_owned(),
                    headers,
                };
                noted.lock().unwrap().push(request.clone());
                let (status, headers, body) = reply(&request, &here);
                let mut head = format!("HTTP/1.1 {status} X\r\nconnection: close\r\n");
                if !headers.iter().any(|(name, _)| *name == "content-length") {
                    head += &format!("content-length: {}\r\n", body.len());
                }
                for (name, value) in headers {
                    head += &format!("{name}: {value}\r\n");
                }
                let _ = stream.write_all(format!("{head}\r\n").as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    (address, requests)
}

fn json(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

fn error(status: u16, message: &str) -> Reply {
    let body = format!("{{\"errors\":[{{\"code\":0,\"message\":\"{message}\"}}]}}");
    (status, vec![], json(&body))
}

#[test]
fn the_endpoint_is_asked_as_it_is_documented() {
    let (address, requests) = serve(|request, here| match request.path.as_str() {
        "/asset-delivery-api/v1/assetId/51" => (
            200,
            vec![("content-type", "application/json".into())],
            json(&format!("{{\"location\":\"{here}/content/51?signed=1\"}}")),
        ),
        "/content/51?signed=1" => (200, vec![], b"OggS sound".to_vec()),
        _ => error(404, "no such page"),
    });
    let service = OpenCloud::at(&address);
    let key = ApiKey::new(KEY).unwrap();
    let keyless = Job {
        keys: vec![],
        ..job(&folder("keyless"), &[51])
    };
    let (ends, _) = run(&keyless, &service);
    assert_eq!(ends[&51], Event::Failed(51, Failure::NeedsKey));
    assert!(
        requests.lock().unwrap().is_empty(),
        "nothing is asked without a key"
    );
    assert_eq!(service.download(51, &key).unwrap(), b"OggS sound");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].headers["x-api-key"], KEY);
    let agent = &requests[0].headers["user-agent"];
    assert!(agent.starts_with("PlaceWright/"), "{agent}");
    // The content's host is not the service: it is never shown the key.
    assert!(!format!("{:?}", requests[1]).contains(KEY));
    assert!(requests[1].headers["accept-encoding"].contains("gzip"));
}

#[test]
fn compressed_content_is_unpacked_and_content_cut_short_is_not_kept() {
    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        out.write_all(bytes).unwrap();
        out.finish().unwrap()
    }
    let (address, _) = serve(|request, here| {
        if let Some(id) = request.path.strip_prefix("/asset-delivery-api/v1/assetId/") {
            let body = format!("{{\"location\":\"{here}/content/{id}\"}}");
            return (200, vec![], json(&body));
        }
        let packed = gzip(b"version 2.00 mesh");
        match request.path.as_str() {
            "/content/61" => (200, vec![("content-encoding", "gzip".into())], packed),
            "/content/62" => (200, vec![], packed),
            "/content/63" => (200, vec![("content-length", "99".into())], b"OggS".to_vec()),
            _ => (200, vec![], b"<!doctype html><p>Sign in".to_vec()),
        }
    });
    let root = folder("content");
    let job = job(&root, &[61, 62, 63, 64]);
    let (ends, _) = run(&job, &OpenCloud::at(&address));
    for id in [61, 62] {
        assert_eq!(ends[&id], Event::Downloaded(id));
        assert_eq!(job.cache.get(id).unwrap(), b"version 2.00 mesh");
    }
    assert!(matches!(ends[&63], Event::Failed(63, Failure::Network(_))));
    assert!(matches!(ends[&64], Event::Failed(64, Failure::Refused(_))));
    assert_eq!(job.cache.size().0, 2);
    assert!(!job.folder.join("63.ogg").exists());
}

#[test]
fn each_refusal_is_told_by_its_cause() {
    let (address, requests) = serve(|request, here| {
        let id: u64 = request.path.rsplit('/').next().unwrap().parse().unwrap();
        match id {
            71 => error(401, "Authorization has been denied for this request."),
            72 => error(403, "User is not authorized to access Asset."),
            73 => error(404, "Request asset was not found"),
            74 => error(403, "Asset is archived"),
            75 => (429, vec![("retry-after", "7".into())], vec![]),
            76 => (429, vec![("x-ratelimit-reset", "9".into())], vec![]),
            77 => error(503, "busy"),
            78 => error(400, &format!("bad\\n key {KEY}")),
            // A redirect is not followed: the key would go with it.
            79 => (302, vec![("location", format!("{here}/x/80"))], vec![]),
            _ => (200, vec![], json("{}")),
        }
    });
    let service = OpenCloud::at(&address);
    let key = ApiKey::new(KEY).unwrap();
    let why = |id| service.download(id, &key).unwrap_err();
    let seconds = |n| Failure::RateLimited(Some(Duration::from_secs(n)));
    assert_eq!(why(71), Failure::KeyRefused);
    assert_eq!(why(72), Failure::NotPermitted(None));
    assert_eq!(why(73), Failure::NotFound);
    assert_eq!(why(74), Failure::Moderated);
    assert_eq!(why(75), seconds(7));
    assert_eq!(why(76), seconds(9));
    assert!(matches!(why(77), Failure::Network(_)));
    assert_eq!(why(78), Failure::Refused("bad key (key) (400)".into()));
    assert!(matches!(why(79), Failure::Refused(_) | Failure::Network(_)));
    assert!(matches!(why(81), Failure::Refused(_)));
    assert!(!requests
        .lock()
        .unwrap()
        .iter()
        .any(|request| request.path == "/x/80"));

    // A service that is not there.
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = OpenCloud::at(&format!("http://{}", gone.local_addr().unwrap()));
    drop(gone);
    assert!(matches!(
        nowhere.download(1, &key),
        Err(Failure::Network(_))
    ));
}

#[test]
fn few_are_asked_for_at_once_and_a_wait_holds_them_all() {
    use std::sync::atomic::AtomicUsize;
    let now = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let limited = Arc::new(AtomicBool::new(false));
    let waited: Arc<Mutex<Option<std::time::Instant>>> = Arc::default();
    let early = Arc::new(AtomicUsize::new(0));
    let (n, m, l, w, e) = (
        now,
        Arc::clone(&most),
        limited,
        Arc::clone(&waited),
        Arc::clone(&early),
    );
    let (address, _) = serve(move |request, here| {
        if request.path.starts_with("/content") {
            return (200, vec![], b"OggS".to_vec());
        }
        let at_once = n.fetch_add(1, Ordering::SeqCst) + 1;
        m.fetch_max(at_once, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        n.fetch_sub(1, Ordering::SeqCst);
        if let Some(at) = *w.lock().unwrap() {
            // Those already on their way when the wait was asked for may still come.
            let since = at.elapsed().as_millis();
            if (300..950).contains(&since) {
                e.fetch_add(1, Ordering::SeqCst);
            }
        }
        let id = request.path.rsplit('/').next().unwrap();
        if id == "205" && !l.swap(true, Ordering::SeqCst) {
            *w.lock().unwrap() = Some(std::time::Instant::now());
            return (429, vec![("retry-after", "1".into())], vec![]);
        }
        (
            200,
            vec![],
            json(&format!("{{\"location\":\"{here}/content/{id}\"}}")),
        )
    });
    let ids: Vec<u64> = (200..220).collect();
    let (ends, _) = run(&job(&folder("polite"), &ids), &OpenCloud::at(&address));
    assert!(ends.values().all(|end| matches!(end, Event::Downloaded(_))));
    assert!(waited.lock().unwrap().is_some());
    assert!(most.load(Ordering::SeqCst) <= placewright_download::AT_ONCE);
    assert_eq!(early.load(Ordering::SeqCst), 0, "asked during the wait");
}

/// A service with assets of two owners: 1 to 9 are user 7's, which `user-key` may have,
/// and 11 to 19 group 42's, which `group-key` may. `reader` says which keys may be told
/// whose an asset is.
fn two_owners(reader: &'static [&'static str]) -> (String, Arc<Mutex<Vec<Request>>>) {
    serve(move |request, here| {
        let key = request.headers.get("x-api-key").map(String::as_str);
        let id: u64 = request.path.rsplit('/').next().unwrap().parse().unwrap();
        let group = id > 10;
        if request.path.starts_with("/content/") {
            return (200, vec![], format!("OggS {id}").into_bytes());
        }
        let Some(key @ ("user-key" | "group-key")) = key else {
            return error(401, "Authorization has been denied for this request.");
        };
        if request.path.starts_with("/cloud/v2/groups/") {
            return (
                200,
                vec![],
                json("{\"id\":\"42\",\"displayName\":\"Made Up Games\"}"),
            );
        }
        if request.path.starts_with("/assets/v1/assets/") {
            if !reader.contains(&key) {
                return error(403, "Doesn't have the required permission.");
            }
            let creator = if group {
                "\"groupId\":\"42\""
            } else {
                "\"userId\":\"7\""
            };
            let body = format!("{{\"creationContext\":{{\"creator\":{{{creator}}}}}}}");
            return (200, vec![], json(&body));
        }
        if (key == "group-key") != group {
            return error(403, "User is not authorized to access Asset.");
        }
        (
            200,
            vec![],
            json(&format!("{{\"location\":\"{here}/content/{id}\"}}")),
        )
    })
}

/// How many times the delivery endpoint was asked, with each key.
fn asks(requests: &Mutex<Vec<Request>>) -> BTreeMap<String, usize> {
    let mut asks = BTreeMap::new();
    for request in requests.lock().unwrap().iter() {
        if request.path.starts_with("/asset-delivery-api/") {
            *asks
                .entry(request.headers["x-api-key"].clone())
                .or_default() += 1;
        }
    }
    asks
}

#[test]
fn each_owners_assets_are_asked_for_with_the_key_that_may_have_them() {
    let (address, requests) = two_owners(&["user-key", "group-key"]);
    let ids: Vec<u64> = (1..10).chain(11..20).collect();
    let mut both = job(&folder("two-keys"), &ids);
    // The stale key is first, and is asked with once or so and no more.
    both.keys = vec![
        named("Old", "stale-key"),
        named("Mine", "user-key"),
        named("Group", "group-key"),
    ];
    let told = Mutex::new(Vec::new());
    let (stop, service) = (AtomicBool::new(false), OpenCloud::at(&address));
    fetch(&both, &service, quick(), &stop, &|event| {
        told.lock().unwrap().push(event);
    });
    let told = told.into_inner().unwrap();
    for id in &ids {
        assert!(told.contains(&Event::Downloaded(*id)), "{id}: {told:?}");
    }
    let old = Event::KeyRefused("Old".into());
    assert_eq!(told.iter().filter(|event| **event == old).count(), 1);
    // Once a key has worked for an owner, that owner's assets go to it first. Those
    // already on their way when it did may have been asked for with another.
    let asks = asks(&requests);
    let at_once = placewright_download::AT_ONCE;
    assert!(asks.get("stale-key").is_none_or(|n| *n <= at_once));
    assert!((9..=9 + at_once).contains(&asks["user-key"]), "{asks:?}");
    assert!((9..=9 + at_once).contains(&asks["group-key"]), "{asks:?}");
}

#[test]
fn a_missing_key_fails_its_owners_assets_alone_and_names_the_owner() {
    let (address, requests) = two_owners(&["user-key"]);
    let mut job = job(&folder("one-key"), &[1, 2, 11, 12, 13]);
    job.keys = vec![named("Mine", "user-key")];
    let (ends, _) = run(&job, &OpenCloud::at(&address));
    let group = Owner {
        id: OwnerId::Group(42),
        name: Some("Made Up Games".into()),
    };
    assert_eq!(group.to_string(), "group Made Up Games (42)");
    // The refusal says whose the asset is and what to do, by who that is.
    let says = |owner: Option<Owner>| Failure::NotPermitted(owner).to_string();
    let theirs = says(Some(group.clone()));
    assert!(
        theirs.contains("belongs to group Made Up Games (42)"),
        "{theirs}"
    );
    assert!(theirs.contains("add a key"), "{theirs}");
    let roblox = says(Some(Owner {
        id: OwnerId::User(1),
        name: None,
    }));
    assert!(
        roblox.contains("does not use Roblox's own assets"),
        "{roblox}"
    );
    assert!(!roblox.contains("add a key"), "{roblox}");
    let unknown = says(None);
    assert!(unknown.contains("Roblox's own") && unknown.contains("another creator's"));
    for text in [&theirs, &roblox, &unknown] {
        assert!(text.contains("supply a file of your own") || text.contains("Supply a file of"));
    }
    for id in [1, 2] {
        assert_eq!(ends[&id], Event::Downloaded(id));
    }
    for id in [11, 12, 13] {
        let failure = Failure::NotPermitted(Some(group.clone()));
        assert_eq!(ends[&id], Event::Failed(id, failure));
    }
    // With the key added, a retry asks for those alone.
    requests.lock().unwrap().clear();
    job.keys.push(named("Group", "group-key"));
    let (ends, started) = run(&job, &OpenCloud::at(&address));
    assert_eq!(started, [11, 12, 13]);
    assert!(ends.values().all(|end| matches!(end, Event::Downloaded(_))));
}

#[test]
fn keys_that_cannot_tell_an_owner_still_fetch() {
    let (address, requests) = two_owners(&[]);
    let ids: Vec<u64> = (1..10).chain(11..20).collect();
    let mut job = job(&folder("no-owner"), &ids);
    job.keys = vec![named("Mine", "user-key"), named("Group", "group-key")];
    let (ends, _) = run(&job, &OpenCloud::at(&address));
    assert!(ends.values().all(|end| matches!(end, Event::Downloaded(_))));
    // Asking whose each is stops once it is plain that no key can tell.
    let owners = requests
        .lock()
        .unwrap()
        .iter()
        .filter(|request| request.path.starts_with("/assets/v1/"))
        .count();
    assert!(
        owners <= 2 * (3 + placewright_download::AT_ONCE),
        "{owners}"
    );

    // With one key and no owner told, the refusal still says what it can.
    let mut job = self::job(&folder("no-owner-one"), &[11]);
    job.keys = vec![named("Mine", "user-key")];
    let (ends, _) = run(&job, &OpenCloud::at(&address));
    assert_eq!(ends[&11], Event::Failed(11, Failure::NotPermitted(None)));
}

/// What the service says of an asset with a good status, an address of content that ran
/// out before it was used, and a key without the scope.
#[test]
fn an_error_in_a_good_answer_and_an_address_that_ran_out_are_told() {
    let (address, requests) = serve(|request, here| {
        let place = |id: &str, n: usize| {
            let body = format!("{{\"location\":\"{here}/content/{id}/{n}\"}}");
            (200, vec![], json(&body))
        };
        static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        match request.path.as_str() {
            "/asset-delivery-api/v1/assetId/91" => {
                let (_, headers, body) = error(200, "User is not authorized to access Asset.");
                (200, headers, body)
            }
            "/asset-delivery-api/v1/assetId/92" => {
                place("92", ASKED.fetch_add(1, Ordering::SeqCst))
            }
            "/asset-delivery-api/v1/assetId/93" => error(403, "Scope not authorized."),
            "/asset-delivery-api/v1/assetId/94" => (200, vec![], json("{\"location\":\"\"}")),
            "/asset-delivery-api/v1/assetId/95" => (200, vec![], b"not json".to_vec()),
            // The first address has run out; the next is good.
            "/content/92/0" => (403, vec![], b"<Error>Request has expired</Error>".to_vec()),
            "/content/92/1" => (200, vec![], b"OggS".to_vec()),
            _ => error(404, "no such page"),
        }
    });
    let service = OpenCloud::at(&address);
    let key = ApiKey::new(KEY).unwrap();
    let why = |id| service.download(id, &key).unwrap_err();
    assert_eq!(why(91), Failure::NotPermitted(None));
    assert_eq!(why(93), Failure::MissingScope);
    assert!(matches!(why(94), Failure::Refused(_)));
    assert!(matches!(why(95), Failure::Refused(_)));
    let (ends, _) = run(&job(&folder("ran-out"), &[92]), &service);
    assert_eq!(ends[&92], Event::Downloaded(92));
    let asked = requests.lock().unwrap();
    let paths = asked.iter().map(|request| request.path.as_str());
    let of_it: Vec<_> = paths.filter(|path| path.contains("92")).collect();
    assert_eq!(of_it.len(), 4, "{of_it:?}");
}

/// Whatever type an asset's content is of, it is kept with the end that type has.
#[test]
fn content_of_every_type_is_kept_under_its_own_end() {
    const ALL: [(&[u8], &str); 12] = [
        (b"\x89PNG\r\n\x1a\n", "png"),
        (b"\xff\xd8\xff\xe0", "jpg"),
        (b"BM\x46\0\0\0\0\0\0\0", "bmp"),
        (b"GIF89a", "gif"),
        (b"RIFF\0\0\0\0WEBPVP8 ", "webp"),
        (b"OggS\0", "ogg"),
        (b"ID3\x04", "mp3"),
        (b"fLaC", "flac"),
        (b"version 5.00\n", "mesh"),
        (b"<roblox!\x89\xff", "rbxm"),
        (b"\0\x01\0\0\0\x0c", "ttf"),
        (br#"{"faces":[{"assetId":"rbxassetid://1"}]}"#, "json"),
    ];
    let (address, _) = serve(|request, here| {
        let (of, id) = request.path.rsplit_once('/').unwrap();
        match of {
            "/content" => (
                200,
                vec![],
                ALL[id.parse::<usize>().unwrap() - 1].0.to_vec(),
            ),
            _ => (
                200,
                vec![],
                json(&format!("{{\"location\":\"{here}/content/{id}\"}}")),
            ),
        }
    });
    let ids: Vec<u64> = (1..=ALL.len() as u64).collect();
    let job = job(&folder("types"), &ids);
    let (ends, _) = run(&job, &OpenCloud::at(&address));
    for (id, (bytes, end)) in ids.iter().zip(ALL) {
        assert_eq!(ends[id], Event::Downloaded(*id));
        let kept = job.folder.join(format!("{id}.{end}"));
        assert_eq!(std::fs::read(kept).unwrap(), bytes, "{end}");
    }
}

#[test]
fn what_a_game_sells_is_looked_up_as_it_is_documented() {
    const PRODUCTS: &str = "/developer-products/v2/universes/9/developer-products/";
    const PASSES: &str = "/game-passes/v1/universes/9/game-passes/";
    const MONTHLY: &str =
        "/experience-subscriptions/v1/experiences/9/experience-subscriptions/EXP-91";
    let (address, requests) = serve(|request, _| {
        let key = request.headers["x-api-key"].as_str();
        if request.path == MONTHLY && key == "made-up-key" {
            let told = r#"{"name":"The club","description":"A hat.","imageAssetId":557,
                "priceInRobux":499,"basePriceId":""}"#;
            return (200, vec![], json(told));
        }
        let path = request.path.strip_suffix("/creator").unwrap_or_default();
        if let Some(id) = path.strip_prefix(PRODUCTS) {
            return match (key, id) {
                (_, "73") => error(404, "Not found"),
                ("made-up-key", "71") => (
                    200,
                    vec![],
                    json(
                        r#"{"productId":71,"name":"100 coins","description":"Shiny.",
                        "iconImageAssetId":555,"universeId":9,"isForSale":true,
                        "priceInformation":{"defaultPriceInRobux":300,"enabledFeatures":[]}}"#,
                    ),
                ),
                ("made-up-key", _) => (
                    200,
                    vec![],
                    json(
                        r#"{"productId":72,"name":"Old","description":"","isForSale":false,
                        "priceInformation":{"defaultPriceInRobux":5,"enabledFeatures":[]}}"#,
                    ),
                ),
                _ => error(403, "Scope not authorized."),
            };
        }
        match (key, path.strip_prefix(PASSES)) {
            ("passes-key", Some("81")) => (
                200,
                vec![],
                json(
                    r#"{"gamePassId":81,"name":"Gold","description":"It shines.",
                    "isForSale":true,"iconAssetId":556,
                    "priceInformation":{"defaultPriceInRobux":99,"enabledFeatures":[]}}"#,
                ),
            ),
            _ => error(403, "Scope not authorized."),
        }
    });
    let look = |keys: Vec<NamedKey>| {
        let sold = [
            (Goods::Product, 71),
            (Goods::Product, 72),
            (Goods::Product, 73),
            (Goods::Pass, 81),
            (Goods::Subscription, 91),
        ];
        let lookup = Lookup {
            experience: 9,
            sold: sold.to_vec(),
            keys,
        };
        let ends = Mutex::new(BTreeMap::new());
        let stop = AtomicBool::new(false);
        look_up_here(&lookup, &OpenCloud::at(&address), quick(), &stop, &|a| {
            match a {
                Answer::Started(..) => return,
                Answer::Came(_, id, details) => ends.lock().unwrap().insert(id, Ok(details)),
                Answer::Failed(_, id, why) => ends.lock().unwrap().insert(id, Err(why)),
            };
        });
        ends.into_inner().unwrap()
    };
    let details = |name: &str, about: &str, robux, icon| {
        Ok(Details {
            name: name.to_owned(),
            description: about.to_owned(),
            robux,
            icon,
        })
    };
    // Each key has the scope for one kind alone, and both kinds are had.
    let ends = look(vec![named("Mine", KEY), named("Passes", "passes-key")]);
    assert_eq!(
        ends[&71],
        details("100 coins", "Shiny.", Some(300), Some(555))
    );
    assert_eq!(ends[&72], details("Old", "", None, None));
    assert_eq!(ends[&73], Err(Failure::NotFound));
    assert_eq!(
        ends[&81],
        details("Gold", "It shines.", Some(99), Some(556))
    );
    assert_eq!(
        ends[&91],
        details("The club", "A hat.", Some(499), Some(557))
    );

    let ends = look(vec![named("Mine", KEY)]);
    assert!(ends[&71].is_ok());
    assert_eq!(ends[&81], Err(Failure::MissingScope));
    let why = why_not(Goods::Pass, &Failure::MissingScope);
    assert!(why.contains("game-pass:read"), "{why}");
    let why = why_not(Goods::Subscription, &Failure::MissingScope);
    assert!(why.contains("universe.subscription-product:read"), "{why}");

    requests.lock().unwrap().clear();
    let ends = look(vec![]);
    assert!(ends.values().all(|end| *end == Err(Failure::NeedsKey)));
    assert!(requests.lock().unwrap().is_empty());
}
