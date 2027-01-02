use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use placewright_testkeys::RsaKey;

use serde_json::json;

use super::super::stand_in::{key_file, key_file_of, marked, Google as StandIn, Shelf, ADMIN};
use super::*;
use crate::{Piece, Reply, Request, Took};

pub(super) const APP: &str = "com.studio.game";
static ACCOUNT: LazyLock<RsaKey> = LazyLock::new(RsaKey::make);
const MEGABYTE: usize = 1024 * 1024;

const TESTERS: Order = Order {
    to: To::Testers,
    notes: "",
    anew: false,
};

/// What becomes of one of the calls to Google.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goes {
    Well,
    /// It never comes there.
    Lost,
    /// It is done, and its answer is lost.
    Unheard,
    /// Google is out of order.
    Broken,
    /// The developer stops as it is made.
    Stopped,
}

/// Google as it is reached over a bad line.
pub(super) struct Line {
    google: StandIn,
    calls: AtomicUsize,
    /// What becomes of the calls from one on, and of how many.
    from: usize,
    count: usize,
    goes: Goes,
    stop: AtomicBool,
    pub(super) said: Mutex<Vec<(String, f32)>>,
    pub(super) sent: Mutex<Vec<String>>,
}

impl Line {
    pub(super) fn new(google: &StandIn, from: usize, count: usize, goes: Goes) -> Line {
        Line {
            google: google.clone(),
            calls: AtomicUsize::new(0),
            from,
            count,
            goes,
            stop: AtomicBool::new(false),
            said: Mutex::default(),
            sent: Mutex::default(),
        }
    }

    pub(super) fn good(google: &StandIn) -> Line {
        Line::new(google, 0, 0, Goes::Well)
    }

    fn through<T>(&self, call: impl Fn() -> Result<T, String>, broken: T) -> Result<T, String> {
        let at = self.calls.fetch_add(1, Ordering::Relaxed);
        let lost = || Err("the connection was closed".to_owned());
        match self.goes {
            _ if at < self.from || at >= self.from + self.count => call(),
            Goes::Well => call(),
            Goes::Lost => lost(),
            Goes::Unheard => call().and_then(|_| lost()),
            Goes::Broken => Ok(broken),
            Goes::Stopped => {
                self.stop.store(true, Ordering::Relaxed);
                call()
            }
        }
    }

    /// Does something with Google over this line.
    pub(super) fn run<T>(&self, work: impl FnOnce(&Job<'_>) -> T) -> T {
        let say = |what: &str, done: f32| {
            self.said.lock().unwrap().push((what.to_owned(), done));
        };
        work(&Job {
            asks: self,
            stop: &self.stop,
            say: &say,
            wait: Duration::ZERO,
        })
    }

    pub(super) fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }
}

fn broken() -> Reply {
    Reply {
        status: 503,
        body: String::new(),
    }
}

impl Asks for Line {
    fn ask(&self, request: &Request) -> Result<Reply, String> {
        self.through(|| self.google.ask(request), broken())
    }

    fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
        let method = format!("{:?} {}", piece.method, piece.address);
        self.sent.lock().unwrap().push(method);
        let broken = Took {
            reply: broken(),
            location: None,
            range: None,
        };
        self.through(|| self.google.send(piece), broken)
    }
}

pub(super) fn key() -> String {
    key_file_of(ADMIN, &ACCOUNT.pem())
}

pub(super) fn google() -> StandIn {
    StandIn::new(&[APP], &ACCOUNT.public(), |_| String::new())
}

pub(super) fn folder(name: &str) -> PathBuf {
    let name = format!("placewright-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A bundle on the disk, in a folder that goes with it.
struct OnDisk(Parcel);

impl std::ops::Deref for OnDisk {
    type Target = Parcel;
    fn deref(&self) -> &Parcel {
        &self.0
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.file.parent().unwrap());
    }
}

/// A bundle with this number, in pieces of more than one size.
fn parcel(name: &str, number: u32) -> OnDisk {
    let file = folder(name).join(format!("{number}.aab"));
    std::fs::write(&file, marked(APP, number, "a-key", 4 * MEGABYTE + 77)).unwrap();
    OnDisk(Parcel {
        app: APP.to_owned(),
        number,
        version: "1.2".to_owned(),
        file,
        symbols: None,
    })
}

fn with_symbols(mut parcel: OnDisk) -> OnDisk {
    let file = parcel.file.with_extension("zip");
    std::fs::write(&file, vec![7; MEGABYTE + 5]).unwrap();
    parcel.0.symbols = Some(file);
    parcel
}

/// The numbers and the status of a track's releases.
fn on(shelf: &Shelf, track: &str) -> Vec<(u32, String)> {
    let all = shelf.tracks.get(track).into_iter().flatten();
    all.flat_map(|one| {
        let status = one["status"].as_str().unwrap().to_owned();
        numbers(one).map(move |number| (number, status.clone()))
    })
    .collect()
}

fn out(number: u32) -> Vec<(u32, String)> {
    vec![(number, "completed".to_owned())]
}

fn send_well(google: &StandIn, parcel: &Parcel, order: &Order) -> Result<Released, Refused> {
    Line::good(google).run(|job| send(&key(), parcel, order, job))
}

#[test]
fn a_bundle_goes_to_the_testers_in_pieces_and_is_released() {
    let (google, parcel) = (google(), with_symbols(parcel("upload-well", 7)));
    let line = Line::good(&google);
    let order = Order {
        notes: "  New tracks.\n",
        ..TESTERS
    };
    let released = line.run(|job| send(&key(), &parcel, &order, job)).unwrap();
    assert_eq!(released.name, "1.2 (build 7)");
    assert_eq!((released.left, released.no_symbols), (Left::Nothing, None));
    let shelf = google.shelf(APP);
    assert_eq!(on(&shelf, "internal"), out(7));
    assert!(on(&shelf, "production").is_empty(), "never by itself");
    let notes = &shelf.tracks["internal"][0]["releaseNotes"];
    assert_eq!(
        *notes,
        json!([{ "language": "en-GB", "text": "New tracks." }])
    );
    assert_eq!(shelf.symbols[&7], MEGABYTE + 5);
    assert!(!google.has_open_edit());

    // How far it is never falls, and more than one piece was sent.
    let said = line.said.lock().unwrap();
    assert!(said.windows(2).all(|two| two[0].1 <= two[1].1), "{said:?}");
    assert!(said
        .iter()
        .any(|(what, _)| what == "Uploading the game: 2 of 5 MB"));

    // Sent again, as after an answer that was lost, none of it goes twice.
    let taken = google.bytes_taken();
    let same = Parcel {
        symbols: None,
        ..parcel.clone()
    };
    send_well(&google, &same, &TESTERS).unwrap();
    assert_eq!(google.bytes_taken(), taken);
    assert_eq!(google.shelf(APP).numbers(), [7]);
}

/// A stop at each call leaves the app as it was, unless all of it was done by then.
#[test]
fn a_stop_anywhere_leaves_nothing_half_done() {
    let parcel = with_symbols(parcel("upload-stopped", 7));
    let calls = {
        let google = google();
        let line = Line::good(&google);
        line.run(|job| send(&key(), &parcel, &TESTERS, job))
            .unwrap();
        line.calls()
    };
    assert!(calls > 12, "{calls}");
    for at in 0..calls {
        let google = google();
        let line = Line::new(&google, at, 1, Goes::Stopped);
        let done = line.run(|job| send(&key(), &parcel, &TESTERS, job));
        assert!(!google.has_open_edit(), "{at}");
        let shelf = google.shelf(APP);
        match done {
            Ok(_) => assert_eq!((at, on(&shelf, "internal")), (calls - 1, out(7))),
            Err(refused) => {
                assert_eq!(refused.kind, Kind::Stopped, "{at}: {refused:?}");
                assert!(shelf.numbers().is_empty() && on(&shelf, "internal").is_empty());
            }
        }
    }
}

/// The line goes at each call, for one or for some, before the call is there or after.
#[test]
fn a_lost_connection_anywhere_is_gone_on_after() {
    let parcel = with_symbols(parcel("upload-lost", 7));
    for goes in [Goes::Lost, Goes::Unheard, Goes::Broken] {
        for count in [1, 3] {
            for at in 1..24 {
                let google = google();
                let line = Line::new(&google, at, count, goes);
                let done = line.run(|job| send(&key(), &parcel, &TESTERS, job));
                let what = format!("{goes:?} {count} at {at}");
                assert!(done.is_ok(), "{what}: {done:?}");
                let shelf = google.shelf(APP);
                assert_eq!(on(&shelf, "internal"), out(7), "{what}");
                assert_eq!(shelf.numbers(), [7], "{what}");
                assert!(!google.has_open_edit(), "{what}");
            }
        }
    }
}

/// What is there of a file is not sent again after the line went.
#[test]
fn a_file_goes_on_from_what_google_has() {
    let (google, parcel) = (google(), parcel("upload-on", 7));
    let len = std::fs::metadata(&parcel.file).unwrap().len();
    // The answer to a piece is lost, of which Google kept a part.
    google.keeps_of_next(3 * 256 * 1024);
    let line = Line::new(&google, 4, 1, Goes::Unheard);
    line.run(|job| send(&key(), &parcel, &TESTERS, job))
        .unwrap();
    assert_eq!(google.bytes_taken(), len);
    let said = line.said.lock().unwrap();
    assert!(
        said.iter()
            .any(|(what, _)| what.contains("connection was lost")),
        "{said:?}"
    );
}

/// One that stays away ends the upload, and what was sent is not released later.
#[test]
fn a_connection_that_stays_away_ends_it_in_plain_words() {
    let parcel = parcel("upload-away", 7);
    for at in 0..11 {
        let google = google();
        let line = Line::new(&google, at, usize::MAX - at, Goes::Lost);
        let refused = line
            .run(|job| send(&key(), &parcel, &TESTERS, job))
            .unwrap_err();
        assert!(refused.fault.passes, "{at}: {refused:?}");
        assert!(refused.fault.why.contains("connection"), "{refused:?}");
        assert!(google.shelf(APP).numbers().is_empty());
        // And the next goes well.
        send_well(&google, &parcel, &TESTERS).unwrap();
        assert_eq!(on(&google.shelf(APP), "internal"), out(7));
    }
}

#[test]
fn an_upload_that_google_forgot_begins_again() {
    struct Forgets(Line, AtomicUsize);
    impl Asks for Forgets {
        fn ask(&self, request: &Request) -> Result<Reply, String> {
            self.0.ask(request)
        }
        fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
            if piece.method == Method::Put && self.1.fetch_add(1, Ordering::Relaxed) == 1 {
                self.0.google.forget_uploads();
                self.0.google.forget_tokens();
            }
            self.0.send(piece)
        }
    }
    let (google, parcel) = (google(), parcel("upload-forgot", 7));
    let asks = Forgets(Line::good(&google), AtomicUsize::new(0));
    let job = Job {
        asks: &asks,
        stop: &AtomicBool::new(false),
        say: &|_, _| {},
        wait: Duration::ZERO,
    };
    send(&key(), &parcel, &TESTERS, &job).unwrap();
    assert_eq!(on(&google.shelf(APP), "internal"), out(7));
    assert_eq!(google.tokens_given(), 2, "a token that ran out is renewed");
}

/// What each refusal is turned into, and that it leaves nothing behind.
#[test]
fn a_refusal_says_what_to_do_next() {
    type Change = fn(&StandIn);
    let all: [(Change, Kind, &str); 6] = [
        (
            |google| google.allows(ADMIN, true, false),
            Kind::Other,
            "Apply alone keeps nothing",
        ),
        (
            |google| google.change_shelf(APP, |shelf| shelf.have("internal", 7, "7")),
            Kind::Number,
            "with a higher one",
        ),
        (
            |google| google.change_shelf(APP, |shelf| shelf.key = Some("another".to_owned())),
            Kind::Other,
            "folder of the right key",
        ),
        (
            |google| google.change_shelf(APP, |shelf| shelf.is_in_review = true),
            Kind::InReview,
            "can take some days",
        ),
        (
            |google| google.reads_bundles(|_| None),
            Kind::Other,
            "not a valid Android App Bundle",
        ),
        (
            |google| google.answers(Some((403, "rateLimitExceeded", "Slow down"))),
            Kind::Other,
            "too often",
        ),
    ];
    let parcel = parcel("upload-refused", 7);
    for (change, kind, told) in all {
        let google = google();
        change(&google);
        let before = google.shelf(APP);
        let refused = send_well(&google, &parcel, &TESTERS).unwrap_err();
        assert_eq!(refused.kind, kind, "{refused:?}");
        let why = &refused.fault.why;
        assert!(why.contains(told), "{told}: {why}");
        assert!(!why.contains("ya29") && !why.contains("PRIVATE") && !why.contains("upload_id"));
        assert!(!google.has_open_edit());
        let after = google.shelf(APP);
        assert_eq!(after.numbers(), before.numbers());
        assert_eq!(after.tracks, before.tracks);
    }
}

/// An app that Google does not know from here: nothing of the file is sent for it.
#[test]
fn the_first_bundle_of_an_app_is_led_to_the_way_by_hand() {
    let google = StandIn::new(&[], &ACCOUNT.public(), |_| String::new());
    let refused = send_well(&google, &parcel("upload-first", 1), &TESTERS).unwrap_err();
    assert_eq!(refused.kind, Kind::FirstByHand);
    assert!(refused.fault.warns && refused.fault.why.contains("by hand"));
    assert_eq!(google.bytes_taken(), 0);
}

/// An app that was never released takes the file, and its release waits to be rolled out.
#[test]
fn a_draft_apps_release_is_left_to_be_rolled_out() {
    let google = google();
    google.change_shelf(APP, |shelf| shelf.is_draft = true);
    let released = send_well(&google, &parcel("upload-draft", 1), &TESTERS).unwrap();
    assert_eq!(released.left, Left::RollOut);
    let shelf = google.shelf(APP);
    assert_eq!(on(&shelf, "internal"), [(1, "draft".to_owned())]);
}

#[test]
fn a_change_elsewhere_ends_it_and_says_so() {
    struct Changes<'a>(&'a StandIn, AtomicUsize, usize);
    impl Asks for Changes<'_> {
        fn ask(&self, request: &Request) -> Result<Reply, String> {
            self.0.ask(request)
        }
        fn send(&self, piece: &Piece<'_>) -> Result<Took, String> {
            if self.1.fetch_add(1, Ordering::Relaxed) == self.2 {
                self.0
                    .change_shelf(APP, |shelf| shelf.language = "fr-FR".to_owned());
            }
            self.0.send(piece)
        }
    }
    let parcel = parcel("upload-elsewhere", 7);
    for at in 2..10 {
        let google = google();
        let asks = Changes(&google, AtomicUsize::new(0), at);
        let job = Job {
            asks: &asks,
            stop: &AtomicBool::new(false),
            say: &|_, _| {},
            wait: Duration::ZERO,
        };
        let refused = send(&key(), &parcel, &TESTERS, &job).unwrap_err();
        assert!(
            refused.fault.why.contains("changed in Play Console"),
            "{at}: {refused:?}"
        );
        assert!(google.shelf(APP).numbers().is_empty());
    }
}

#[test]
fn a_review_is_begun_anew_only_when_told_and_by_hand_where_google_wants_that() {
    let (google, parcel) = (google(), parcel("upload-review", 7));
    google.change_shelf(APP, |shelf| shelf.is_in_review = true);
    assert!(send_well(&google, &parcel, &TESTERS).is_err());
    let anew = Order {
        anew: true,
        ..TESTERS
    };
    send_well(&google, &parcel, &anew).unwrap();
    assert_eq!(google.shelf(APP).reviews_begun_anew, 1);

    let google = self::google();
    google.change_shelf(APP, |shelf| shelf.is_turned_down = true);
    let released = send_well(&google, &parcel, &TESTERS).unwrap();
    assert_eq!(released.left, Left::SendForReview);
    assert_eq!(google.shelf(APP).left_to_send, 1);
}

#[test]
fn symbols_that_are_refused_keep_no_game_back() {
    let (google, parcel) = (google(), with_symbols(parcel("upload-symbols", 7)));
    google.change_shelf(APP, |shelf| shelf.takes_no_symbols = true);
    let released = send_well(&google, &parcel, &TESTERS).unwrap();
    assert!(released.no_symbols.unwrap().contains("symbols"));
    assert_eq!(on(&google.shelf(APP), "internal"), out(7));
}

/// Only a game that is public takes an update for every player, and that is what its testers
/// have.
#[test]
fn players_are_given_what_the_testers_have_once_the_game_is_public() {
    let google = google();
    let parcel = parcel("upload-public", 7);
    let public = Order {
        to: To::Public,
        ..TESTERS
    };
    let refused = send_well(&google, &parcel, &public).unwrap_err();
    assert_eq!(refused.fault.short, "Not public yet");
    assert_eq!(google.bytes_taken(), 0);

    google.change_shelf(APP, |shelf| {
        shelf.have("production", 5, "1.1 (build 5)");
        shelf.is_public = true;
    });
    send_well(&google, &parcel, &TESTERS).unwrap();
    let look = || {
        Line::good(&google)
            .run(|job| standing(&key(), APP, job))
            .unwrap()
    };
    let stands = look();
    let tested = stands.testers.unwrap();
    assert_eq!((tested.number, tested.name.as_str()), (7, "1.2 (build 7)"));
    assert_eq!(stands.public.unwrap().name, "1.1 (build 5)");
    assert!(stands.is_public && !google.has_open_edit());

    let taken = google.bytes_taken();
    let some = Order {
        to: To::Some(10),
        ..TESTERS
    };
    let give =
        |order: &Order| Line::good(&google).run(|job| promote(&key(), APP, &tested, order, job));
    give(&some).unwrap();
    let stands = look();
    assert_eq!(stands.public.as_ref().unwrap().part, Some(10));
    assert_eq!(stands.public.unwrap().number, 7);
    give(&public).unwrap();
    assert_eq!(look().public.unwrap().part, None);
    assert_eq!(on(&google.shelf(APP), "production"), out(7));
    assert_eq!(google.bytes_taken(), taken, "the file is there already");
    for part in [0, 100] {
        let to = To::Some(part);
        assert!(give(&Order { to, ..TESTERS }).is_err());
    }
}

/// As the promotion's answer is lost, it is found out whether it was made.
#[test]
fn a_lost_connection_while_players_are_given_it_is_gone_on_after() {
    let tested = Out {
        number: 7,
        name: "1.2 (build 7)".to_owned(),
        part: None,
    };
    for goes in [Goes::Lost, Goes::Unheard, Goes::Broken, Goes::Stopped] {
        for at in 1..10 {
            let google = google();
            google.change_shelf(APP, |shelf| {
                shelf.have("production", 5, "5");
                shelf.have("internal", 7, "7");
                shelf.is_public = true;
            });
            let order = Order {
                to: To::Some(10),
                ..TESTERS
            };
            let line = Line::new(&google, at, 1, goes);
            let done = line.run(|job| promote(&key(), APP, &tested, &order, job));
            let now = on(&google.shelf(APP), "production");
            let is_out = now == [(7, "inProgress".to_owned())];
            assert_eq!(done.is_ok(), is_out, "{goes:?} {at}: {done:?}");
            assert!(is_out || now == out(5), "{now:?}");
            assert!(is_out || goes == Goes::Stopped, "{goes:?} {at}: {done:?}");
            assert!(!google.has_open_edit());
        }
    }
}

#[test]
fn a_build_gets_a_number_that_is_free() {
    let google = google();
    let free = |wanted| {
        let apps = [APP.to_owned(), "com.studio.unknown".to_owned()];
        Line::good(&google).run(|job| free_number(&key(), &apps, wanted, job))
    };
    assert_eq!(free(1), Ok(1));
    google.change_shelf(APP, |shelf| {
        shelf.have("production", 5, "5");
        shelf.have("internal", 9, "9");
    });
    assert_eq!(free(1), Ok(10));
    assert_eq!(free(9), Ok(10));
    assert_eq!(free(10), Ok(10));
    assert_eq!(free(40), Ok(40));
    assert!(!google.has_open_edit());
    google.allows(ADMIN, true, false);
    assert!(free(1).is_err());
}

#[test]
fn what_google_would_not_take_is_said_before_it_is_asked() {
    let google = google();
    let notes = "é".repeat(MOST_NOTES + 1);
    let order = Order {
        notes: &notes,
        ..TESTERS
    };
    let refused = send_well(&google, &parcel("upload-notes", 7), &order).unwrap_err();
    assert!(refused.fault.why.contains("501 characters"));
    assert_eq!(google.asked(), 0);
    let long = release_name(&"1".repeat(80), 2_100_000_000);
    assert!(long.chars().count() <= 50 && long.ends_with("(build 2100000000)"));
    // The server's own key uploads nothing.
    let line = Line::good(&google);
    let parcel = parcel("upload-notes", 7);
    let server = key_file(&ACCOUNT.pem());
    let refused = line.run(|job| send(&server, &parcel, &TESTERS, job));
    assert!(refused.unwrap_err().fault.why.contains("Admin"));
}
