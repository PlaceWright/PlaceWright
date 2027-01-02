//! The login screen's turns with no window: a trip to a provider's page and back through
//! the identity role, with stand-ins for the browser, for the system's picker and for the
//! provider.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use placewright_identity::{AccountIdentity, Outside};
use placewright_login::pages::{field, read_query};
use placewright_login::{DeskLink, GuestKey, LoginStore, MemoryLoginStore};
use placewright_pack::Logins;
use placewright_roles::{
    CoordinatorLink, EnterAs, InProcessCoordinator, InProcessLauncher, MemoryUserRecords,
    RunningServer, Secret, ServerAddress, ServerReply, SessionToken,
};
use placewright_ticket::{unix_ms, wall_clock, TicketSigner};
use ring::rsa::PublicKeyComponents;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde_json::json;

use crate::machine::google::{Picker, Why};
use crate::machine::pages::{Fields, Pages};
use crate::screens::login::{Choice, Shown};
use crate::session::login::{Ended, Leaver, LogIn, Ways};
use crate::session::roles::{GAME, PLACE};

const BACK_TO: &str = "http://127.0.0.1:5000/signed-in";

/// A browser that is told what to send back, and the pages it was sent to.
#[derive(Default)]
struct Browser {
    opened: Vec<String>,
    answers: VecDeque<Fields>,
    listening: bool,
    came_back: usize,
}

struct StandIn(Rc<RefCell<Browser>>);

impl Pages for StandIn {
    fn listen(&mut self) -> Result<String, String> {
        self.0.borrow_mut().listening = true;
        Ok(BACK_TO.to_owned())
    }

    fn open(&mut self, address: &str) -> Result<(), String> {
        self.0.borrow_mut().opened.push(address.to_owned());
        Ok(())
    }

    fn poll(&mut self) -> Option<Fields> {
        self.0.borrow_mut().answers.pop_front()
    }

    fn stop(&mut self) {
        self.0.borrow_mut().listening = false;
    }

    fn come_back(&mut self) {
        self.0.borrow_mut().came_back += 1;
    }
}

/// The system's picker, told what the player does in it, and what was asked of it.
#[derive(Default)]
struct Picking {
    /// The client and the nonce of each time it was opened.
    asked: Vec<(String, String)>,
    answers: VecDeque<Result<Secret, Why>>,
    open: bool,
    forgot: usize,
}

struct PickerStandIn(Rc<RefCell<Picking>>);

impl Picker for PickerStandIn {
    fn ask(&mut self, client: &str, nonce: &str) {
        let mut picking = self.0.borrow_mut();
        picking.asked.push((client.to_owned(), nonce.to_owned()));
        picking.open = true;
    }

    fn poll(&mut self) -> Option<Result<Secret, Why>> {
        let mut picking = self.0.borrow_mut();
        let answer = picking.answers.pop_front()?;
        picking.open = false;
        Some(answer)
    }

    fn stop(&mut self) {
        self.0.borrow_mut().open = false;
    }

    fn forget(&mut self) {
        self.0.borrow_mut().forgot += 1;
    }
}

/// The key that stands in for Google's.
fn google_key() -> RsaKeyPair {
    RsaKeyPair::from_pkcs8(include_bytes!(
        "../../../identity/tests/google-stand-in.der"
    ))
    .unwrap()
}

/// An ID token as Google gives one for its account `sub`.
fn id_token(client: &str, nonce: &str, sub: &str) -> Secret {
    let part = |json: serde_json::Value| URL_SAFE_NO_PAD.encode(json.to_string());
    let claims = json!({
        "iss": "https://accounts.google.com", "aud": client, "azp": "the-app.example",
        "sub": sub, "nonce": nonce, "exp": unix_ms() / 1000 + 3600, "name": "Ada",
    });
    let signed = format!(
        "{}.{}",
        part(json!({"alg": "RS256", "kid": "one"})),
        part(claims)
    );
    let key = google_key();
    let mut signature = vec![0; key.public().modulus_len()];
    let random = ring::rand::SystemRandom::new();
    key.sign(
        &RSA_PKCS1_SHA256,
        &random,
        signed.as_bytes(),
        &mut signature,
    )
    .unwrap();
    Secret(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// Steam, which confirms whatever it is asked, and Google's keys.
struct Steam;

impl Outside for Steam {
    fn get(&self, address: &str) -> Result<String, String> {
        if address.ends_with("/certs") {
            let parts = PublicKeyComponents::<Vec<u8>>::from(google_key().public());
            let [n, e] = [parts.n, parts.e].map(|part| URL_SAFE_NO_PAD.encode(part));
            return Ok(json!({"keys": [{"kid": "one", "n": n, "e": e}]}).to_string());
        }
        Ok("<steamID><![CDATA[Ada]]></steamID>".to_owned())
    }

    fn post(&self, _: &str, _: &str) -> Result<String, String> {
        Ok("is_valid:true\n".to_owned())
    }
}

/// A game server that is only joined in name.
struct Nowhere;

impl RunningServer for Nowhere {
    fn address(&self) -> ServerAddress {
        ServerAddress("nowhere".to_owned())
    }

    fn stop(&mut self) {}

    fn tell(&mut self, _: u64, _: &ServerReply) {}

    fn exited(&mut self) -> Option<Result<(), String>> {
        None
    }
}

struct Setup {
    browser: Rc<RefCell<Browser>>,
    ways: Ways,
    link: DeskLink,
    log_in: LogIn,
}

fn setup() -> Setup {
    let logins = Logins {
        steam: true,
        email: true,
        ..Logins::default()
    };
    setup_with(logins, None)
}

/// A game with Google Login on a device whose system has a picker.
fn setup_picker() -> (Setup, Rc<RefCell<Picking>>) {
    let logins = Logins {
        google: true,
        email: true,
        google_client: Some("desktop.example".to_owned()),
        google_web_client: Some("web.example".to_owned()),
        ..Logins::default()
    };
    let picking = Rc::new(RefCell::new(Picking::default()));
    let picker = Box::new(PickerStandIn(Rc::clone(&picking)));
    (setup_with(logins, Some(picker)), picking)
}

fn setup_with(logins: Logins, picker: Option<Box<dyn Picker>>) -> Setup {
    let identity = AccountIdentity::new(
        logins.clone(),
        Vec::new(),
        Box::new(MemoryUserRecords::new()),
        wall_clock(),
        Arc::new(Steam),
    );
    let signer = TicketSigner::generate(wall_clock()).unwrap();
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    coordinator.add_launcher(Box::new(InProcessLauncher::new(|_| Ok(Box::new(Nowhere)))));
    coordinator.add_place(GAME, PLACE, 10);
    let key = GuestKey::from_seed(&[1; 32]);
    let browser = Rc::new(RefCell::new(Browser::default()));
    let pages = Box::new(StandIn(Rc::clone(&browser)));
    let mut ways = Ways::new(Box::new(MemoryLoginStore::default()), pages, picker);
    ways.offer(logins).unwrap();
    Setup {
        browser,
        ways,
        link: DeskLink::new(Box::new(coordinator), Box::new(identity), key),
        log_in: LogIn::new(""),
    }
}

impl Setup {
    fn choose(&mut self, choice: Choice) -> Option<EnterAs> {
        let Setup {
            ways, link, log_in, ..
        } = self;
        log_in.chosen(choice, ways, link, GAME)
    }

    /// Turns until it waits for the player, or has a login.
    fn turns(&mut self, now: f64) -> Option<EnterAs> {
        let Setup {
            ways, link, log_in, ..
        } = self;
        for _ in 0..5000 {
            let entry = log_in.turn(ways, link, GAME, now);
            let done = log_in.ended().is_some();
            if entry.is_some() || done || log_in.waits_for_player() {
                return entry;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("no answer came");
    }

    fn notice(&mut self) -> String {
        match self.log_in.shown().0 {
            Shown::Choosing(notice) | Shown::Deleting { notice, .. } => notice.to_owned(),
            Shown::Busy(_) => panic!("busy"),
            Shown::Away(provider) => panic!("away at {provider}"),
            Shown::Picking => panic!("at the picker"),
        }
    }

    /// What Steam sends back for the page last opened.
    fn assertion(&self) -> Fields {
        let browser = self.browser.borrow();
        let opened = browser.opened.last().unwrap();
        let asked = read_query(opened.split_once('?').unwrap().1);
        let back = field(&asked, "openid.return_to").unwrap();
        let id = "https://steamcommunity.com/openid/id/76561190000000001";
        let mut fields = read_query(back.split_once('?').unwrap().1);
        let sent = [
            ("openid.ns", "http://specs.openid.net/auth/2.0"),
            ("openid.mode", "id_res"),
            (
                "openid.op_endpoint",
                "https://steamcommunity.com/openid/login",
            ),
            ("openid.claimed_id", id),
            ("openid.identity", id),
            ("openid.return_to", back),
            ("openid.response_nonce", "2026-01-01T00:00:00Zabc"),
            ("openid.assoc_handle", "1"),
            (
                "openid.signed",
                "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
            ),
            ("openid.sig", "c2ln"),
        ];
        fields.extend(sent.map(|(name, value)| (name.to_owned(), value.to_owned())));
        fields
    }
}

#[test]
fn a_player_goes_to_steams_page_and_comes_back_with_a_session() {
    let mut s = setup();
    assert_eq!(s.choose(Choice::Steam), None);
    assert_eq!(s.turns(0.0), None);
    assert!(matches!(s.log_in.shown().0, Shown::Away("Steam")));
    // Anything on the machine may ask for the address; it is not taken for the answer.
    let answer = s.assertion();
    let stray = vec![("state".to_owned(), "00".to_owned())];
    s.browser.borrow_mut().answers.extend([stray, answer]);
    let entry = s.turns(1.0);
    assert!(matches!(entry, None | Some(EnterAs::Session(_))));
    let entry = entry.or_else(|| s.turns(1.0));
    assert!(matches!(entry, Some(EnterAs::Session(_))), "{entry:?}");
    assert!(!s.browser.borrow().listening);
    // The stray answer brought nobody back, and the page's own did.
    assert_eq!(s.browser.borrow().came_back, 1);
}

#[test]
fn a_trip_that_is_given_up_or_forgotten_comes_back_to_the_screen() {
    let mut s = setup();
    s.choose(Choice::Steam);
    s.turns(0.0);
    s.choose(Choice::Cancel);
    assert_eq!(s.notice(), "");
    assert!(!s.browser.borrow().listening);
    s.choose(Choice::Steam);
    s.turns(10.0);
    s.turns(309.0);
    assert!(matches!(s.log_in.shown().0, Shown::Away("Steam")));
    s.turns(311.0);
    assert_eq!(s.notice(), "The sign-in was not finished.");
}

#[test]
fn a_refused_login_says_why_and_a_guest_needs_no_answer() {
    let mut s = setup();
    s.choose(Choice::Email);
    assert_eq!(s.notice(), "Enter your email and your password.");
    s.log_in.form.email = "ada@example.com".to_owned();
    s.log_in.form.password = "correct horse".to_owned();
    s.choose(Choice::Email);
    assert_eq!(s.turns(0.0), None);
    assert_eq!(s.notice(), "The email or the password is wrong.");
    assert_eq!(s.choose(Choice::Guest), Some(EnterAs::Guest));
}

#[test]
fn an_account_is_deleted_once_its_own_login_is_shown_again() {
    let mut s = setup();
    let register = |s: &mut Setup, email: &str| {
        s.log_in = LogIn::new("");
        s.log_in.form.registering = true;
        s.log_in.form.email = email.to_owned();
        s.log_in.form.name = email[..3].to_owned();
        s.log_in.form.password = "correct horse".to_owned();
        s.choose(Choice::Email);
        let entry = s.turns(0.0).unwrap();
        s.link.enter_as(entry);
        s.link.ask_join(GAME, PLACE);
        s.link.poll_join().unwrap().unwrap().1.user
    };
    let ada = register(&mut s, "ada@example.com");
    register(&mut s, "bob@example.com");
    let leaver = Leaver {
        user: ada,
        guest: false,
        alone: false,
    };
    s.log_in = LogIn::deleting(leaver);
    let tries = [
        ("bob@example.com", "correct horse", "another account"),
        ("ada@example.com", "wrong horse", "password is wrong"),
    ];
    for (email, password, why) in tries {
        s.log_in.form.email = email.to_owned();
        s.log_in.form.password = password.to_owned();
        s.choose(Choice::Email);
        assert_eq!(s.turns(0.0), None);
        assert!(s.notice().contains(why), "{}", s.notice());
        assert_eq!(s.log_in.ended(), None);
    }
    s.choose(Choice::Keep);
    assert_eq!(s.log_in.ended(), Some(Ended::Kept));

    s.log_in = LogIn::deleting(leaver);
    s.log_in.form.email = "ada@example.com".to_owned();
    s.log_in.form.password = "correct horse".to_owned();
    s.choose(Choice::Email);
    assert_eq!(s.turns(0.0), None);
    assert_eq!(s.log_in.ended(), Some(Ended::Deleted));
    // Nobody is there to log in to, and the address is free again.
    s.log_in = LogIn::new("");
    s.log_in.form.email = "ada@example.com".to_owned();
    s.log_in.form.password = "correct horse".to_owned();
    s.choose(Choice::Email);
    assert_eq!(s.turns(0.0), None);
    assert!(s.notice().contains("password is wrong"));
    assert_ne!(register(&mut s, "ada@example.com"), ada);
}

#[test]
fn a_login_is_kept_until_it_is_forgotten() {
    let kept = |entry: EnterAs, guest: bool| {
        let logins = Logins {
            guest,
            email: true,
            ..Logins::default()
        };
        let mut store = MemoryLoginStore::default();
        store.keep(&entry).unwrap();
        let pages = Box::new(StandIn(Rc::default()));
        let mut ways = Ways::new(Box::new(store), pages, None);
        ways.logins = logins;
        ways
    };
    let session = EnterAs::Session(SessionToken([3; 32]));
    let mut ways = kept(session.clone(), false);
    assert_eq!(ways.entry(), Some(session.clone()));
    assert_eq!(ways.forget(), Some(session));
    assert_eq!(ways.entry(), None);
    // A guest of a game that has guests no longer must log in.
    assert_eq!(kept(EnterAs::Guest, true).entry(), Some(EnterAs::Guest));
    assert_eq!(kept(EnterAs::Guest, false).entry(), None);
}

#[test]
fn a_google_account_picked_over_the_game_is_logged_in_with_no_page() {
    let (mut s, picking) = setup_picker();
    let mut users = Vec::new();
    for sub in ["one person", "another", "one person"] {
        assert_eq!(s.choose(Choice::Google), None);
        assert_eq!(s.turns(0.0), None);
        assert!(matches!(s.log_in.shown().0, Shown::Picking));
        let (client, nonce) = picking.borrow().asked.last().unwrap().clone();
        assert_eq!((client.as_str(), nonce.len()), ("web.example", 64));
        let token = id_token(&client, &nonce, sub);
        picking.borrow_mut().answers.push_back(Ok(token));
        let entry = s.turns(1.0);
        let Some(EnterAs::Session(token)) = entry.clone() else {
            panic!("{entry:?}");
        };
        s.log_in = LogIn::new("");
        s.link.enter_as(EnterAs::Session(token.clone()));
        s.link.ask_join(GAME, PLACE);
        users.push(s.link.poll_join().unwrap().unwrap().1.user);
        s.ways.keep(EnterAs::Session(token));
        // Logging off has the system forget who it was.
        s.ways.forget();
        assert_eq!(picking.borrow().forgot, users.len());
    }
    assert!(users[0] == users[2] && users[0] != users[1], "{users:?}");
    // Each was asked with a challenge of its own.
    let asked = &picking.borrow().asked;
    assert!(asked[0].1 != asked[1].1 && asked[1].1 != asked[2].1);
    assert!(s.browser.borrow().opened.is_empty());
}

#[test]
fn a_picker_that_gives_nobody_says_why_and_leaves_the_other_ways() {
    let (mut s, picking) = setup_picker();
    for why in [
        Why::Cancelled,
        Why::NoAccount,
        Why::NoServices,
        Why::NotRegistered,
        Why::Failed(Some(7)),
    ] {
        s.choose(Choice::Google);
        s.turns(0.0);
        picking.borrow_mut().answers.push_back(Err(why.clone()));
        assert_eq!(s.turns(1.0), None);
        assert_eq!(s.notice(), why.words());
    }
    // A token signed for another login is no good, nor is one for another game.
    for (client, nonce) in [("web.example", "00"), ("other.example", "")] {
        s.choose(Choice::Google);
        s.turns(0.0);
        let asked = picking.borrow().asked.last().unwrap().1.clone();
        let nonce = if nonce.is_empty() { &asked } else { nonce };
        let token = id_token(client, nonce, "one");
        picking.borrow_mut().answers.push_back(Ok(token));
        assert_eq!(s.turns(1.0), None);
        assert!(!s.notice().is_empty() && !s.notice().contains("example"));
    }
    // Given up on the login screen, and left open for too long.
    s.choose(Choice::Google);
    s.turns(10.0);
    assert!(picking.borrow().open);
    s.choose(Choice::Cancel);
    assert!(!picking.borrow().open);
    assert_eq!(s.notice(), "");
    s.choose(Choice::Google);
    s.turns(10.0);
    s.turns(311.0);
    assert_eq!(s.notice(), Why::Cancelled.words());
    assert!(!picking.borrow().open);
    assert_eq!(s.choose(Choice::Guest), Some(EnterAs::Guest));
}

#[test]
fn a_picker_needs_the_games_web_client() {
    let (mut s, _) = setup_picker();
    let told = |email| Logins {
        guest: false,
        google: true,
        email,
        google_client: Some("desktop.example".to_owned()),
        ..Logins::default()
    };
    s.ways.offer(told(true)).unwrap();
    assert!(!s.ways.logins.google && s.ways.logins.email);
    assert!(s.ways.offer(told(false)).unwrap_err().contains("developer"));
    // A page in the browser needs none.
    let mut without = setup();
    without.ways.offer(told(false)).unwrap();
    assert!(without.ways.logins.google);
}
