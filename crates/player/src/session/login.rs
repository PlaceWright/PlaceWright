//! The player logging in: what the login screen asks of the coordinator, the trip to a
//! provider's page in the player's browser, or Google's picker where the system has one, and
//! the login that comes of it. A player who deletes their account shows in the same ways
//! that it is theirs. Nothing here waits: each frame takes it a turn on.

use placewright_login::pages::{Provider, Trip};
use placewright_login::LoginStore;
use placewright_roles::{
    hex, Challenge, CoordinatorLink, EnterAs, GameId, LoginAsk, LoginReply, Logins, Secret, SignIn,
    UserId,
};

use crate::machine::google::{Picker, Why};
use crate::machine::pages::Pages;
use crate::screens::login::{Choice, Form, Shown};

/// How long the player has to come back from a provider's page, in seconds. **Proposed.**
const AWAY_LIMIT: f64 = 300.0;

/// What the player logs in with.
pub struct Ways {
    /// The ways the coordinator said there are; guests alone until it has.
    pub logins: Logins,
    /// The login kept from an earlier run.
    pub store: Box<dyn LoginStore>,
    pub pages: Box<dyn Pages>,
    /// The system's own picker of a Google account, which takes the place of Google's page.
    pub picker: Option<Box<dyn Picker>>,
    /// The login of this run, once there is one.
    pub entry: Option<EnterAs>,
}

impl Ways {
    pub fn new(
        store: Box<dyn LoginStore>,
        pages: Box<dyn Pages>,
        picker: Option<Box<dyn Picker>>,
    ) -> Ways {
        Ways {
            logins: Logins::default(),
            store,
            pages,
            picker,
            entry: None,
        }
    }

    /// Takes the ways the coordinator said there are. The picker knows a game by its web
    /// client, as a page does, so without one Google is no way here. An error is words for a
    /// player who has none left.
    pub fn offer(&mut self, told: Logins) -> Result<(), String> {
        if self.picker.is_none() {
            self.logins = told;
            return Ok(());
        }
        self.logins = told.on_a_page();
        match self.logins.words().is_empty() {
            true => Err(
                "You cannot log in to this game on this device. It has Google Login \
                         alone, which its developer has not set up for this app."
                    .to_owned(),
            ),
            false => Ok(()),
        }
    }

    /// The login there is, of this run or kept from one before; `None` if the player must
    /// log in. A guest is let in only while the game has guests.
    pub fn entry(&mut self) -> Option<EnterAs> {
        if self.entry.is_none() {
            self.entry = self.store.load();
        }
        let entry = self.entry.clone();
        entry.filter(|entry| self.logins.guest || *entry != EnterAs::Guest)
    }

    /// Keeps a login for this run and the next.
    pub fn keep(&mut self, entry: EnterAs) {
        if let Err(error) = self.store.keep(&entry) {
            eprintln!("placewright-player: {error}");
        }
        self.entry = Some(entry);
    }

    /// Forgets the login, and gives what it was.
    pub fn forget(&mut self) -> Option<EnterAs> {
        self.store.forget();
        let was = self.entry.take();
        if let (Some(EnterAs::Session(_)), Some(picker)) = (&was, &mut self.picker) {
            picker.forget();
        }
        was
    }
}

/// Where a login is.
enum Stage {
    /// The player is choosing.
    Choosing,
    /// A challenge is awaited, to go to a provider's page with.
    Leaving(Provider),
    /// The player is at a provider's page, since this moment.
    Away(Box<Trip>, f64),
    /// The player is at the system's picker, since this moment, with this challenge.
    Picking(Challenge, f64),
    /// The identity role is deciding.
    Proving,
    /// The account is being deleted.
    Deleting,
    /// The login of another account than the one to delete is being ended.
    SigningOff,
}

/// Whose account is to be deleted: who played until now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leaver {
    pub user: UserId,
    /// Whether they are a guest, whom this machine's key proves.
    pub guest: bool,
    /// Whether all there is of the game is on this machine, so that nobody goes on with what is
    /// to be done for them once it is closed.
    pub alone: bool,
}

/// How a deletion ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Deleted,
    /// The player kept the account.
    Kept,
}

/// The login screen's state.
pub struct LogIn {
    stage: Stage,
    pub form: Form,
    notice: String,
    /// Whose account the player is deleting, if they are not logging in to play.
    leaver: Option<Leaver>,
    ended: Option<Ended>,
}

impl LogIn {
    /// With words that say why the player must log in, if there is anything to say.
    pub fn new(notice: impl Into<String>) -> LogIn {
        LogIn {
            stage: Stage::Choosing,
            form: Form::default(),
            notice: notice.into(),
            leaver: None,
            ended: None,
        }
    }

    /// For a player who deletes their account.
    pub fn deleting(leaver: Leaver) -> LogIn {
        LogIn {
            leaver: Some(leaver),
            ..LogIn::new("")
        }
    }

    /// How the deletion ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        self.ended
    }

    /// What the screen shows, and the form it is typed in.
    pub fn shown(&mut self) -> (Shown<'_>, &mut Form) {
        let shown = match &self.stage {
            Stage::Choosing => match &self.leaver {
                Some(leaver) => Shown::Deleting {
                    notice: &self.notice,
                    guest: leaver.guest,
                    alone: leaver.alone,
                },
                None => Shown::Choosing(&self.notice),
            },
            Stage::Away(trip, _) if trip.provider == Provider::Steam => Shown::Away("Steam"),
            Stage::Away(..) => Shown::Away("Google"),
            Stage::Picking(..) => Shown::Picking,
            Stage::Deleting => Shown::Busy("Deleting your account…"),
            Stage::Leaving(_) | Stage::Proving | Stage::SigningOff => Shown::Busy("Logging in…"),
        };
        (shown, &mut self.form)
    }

    /// Whether it is the player who is waited for.
    pub fn waits_for_player(&self) -> bool {
        matches!(
            self.stage,
            Stage::Choosing | Stage::Away(..) | Stage::Picking(..)
        )
    }

    fn back(&mut self, notice: impl Into<String>) {
        self.stage = Stage::Choosing;
        self.notice = notice.into();
    }

    /// Acts on what the player chose. Returns the login, if that was all it took.
    pub fn chosen(
        &mut self,
        choice: Choice,
        ways: &mut Ways,
        link: &mut dyn CoordinatorLink,
        game: GameId,
    ) -> Option<EnterAs> {
        let mut sign_in = |sign_in| {
            link.ask_login(LoginAsk::SignIn(game, sign_in));
            Stage::Proving
        };
        let form = &self.form;
        let password = Secret(form.password.clone());
        self.stage = match choice {
            Choice::Guest => return Some(EnterAs::Guest),
            Choice::Keep => {
                self.ended = Some(Ended::Kept);
                return None;
            }
            Choice::Delete => {
                link.ask_login(LoginAsk::Delete(game, EnterAs::Guest));
                Stage::Deleting
            }
            Choice::Cancel => {
                ways.pages.stop();
                if let Some(picker) = &mut ways.picker {
                    picker.stop();
                }
                Stage::Choosing
            }
            Choice::Email if form.email.trim().is_empty() || form.password.is_empty() => {
                self.back("Enter your email and your password.");
                return None;
            }
            Choice::Email if form.registering => sign_in(SignIn::Register {
                email: form.email.clone(),
                name: form.name.trim().to_owned(),
                password,
            }),
            Choice::Email => sign_in(SignIn::Email {
                email: form.email.clone(),
                password,
            }),
            Choice::Steam | Choice::Google => {
                link.ask_login(LoginAsk::Challenge);
                Stage::Leaving(match choice {
                    Choice::Steam => Provider::Steam,
                    _ if ways.picker.is_some() => Provider::GoogleToken,
                    _ => Provider::GoogleCode,
                })
            }
        };
        self.notice.clear();
        None
    }

    /// Takes the login a turn on at `now` seconds. Returns the login once there is one.
    pub fn turn(
        &mut self,
        ways: &mut Ways,
        link: &mut dyn CoordinatorLink,
        game: GameId,
        now: f64,
    ) -> Option<EnterAs> {
        if let Stage::Away(trip, since) = &self.stage {
            // Anything on this machine can ask for the address: only the answer that
            // brings the challenge back is the page's.
            let answer = std::iter::from_fn(|| ways.pages.poll()).find(|came| trip.is_of(came));
            let result = match answer {
                Some(fields) => trip.sign_in(&fields),
                None if now > since + AWAY_LIMIT => Err("The sign-in was not finished.".to_owned()),
                None => return None,
            };
            // While it listens the system lets the app run, and so come back.
            ways.pages.come_back();
            ways.pages.stop();
            match result {
                Ok(sign_in) => {
                    link.ask_login(LoginAsk::SignIn(game, sign_in));
                    self.stage = Stage::Proving;
                }
                Err(why) => self.back(why),
            }
        }
        if let Stage::Picking(challenge, since) = &self.stage {
            let picker = ways.picker.as_mut()?;
            let picked = match picker.poll() {
                Some(picked) => picked,
                None if now > since + AWAY_LIMIT => {
                    picker.stop();
                    Err(Why::Cancelled)
                }
                None => return None,
            };
            match picked {
                Ok(token) => {
                    let challenge = *challenge;
                    let sign_in = SignIn::GoogleToken { challenge, token };
                    link.ask_login(LoginAsk::SignIn(game, sign_in));
                    self.stage = Stage::Proving;
                }
                Err(why) => self.back(why.words()),
            }
        }
        match (link.poll_login()?, &self.stage) {
            (Err(why), Stage::Leaving(_) | Stage::Proving | Stage::Deleting) => self.back(why),
            (Ok(LoginReply::Challenge(challenge)), Stage::Leaving(provider)) => {
                if let (Provider::GoogleToken, Some(picker)) = (provider, &mut ways.picker) {
                    let client = ways.logins.google_web_client.as_deref();
                    picker.ask(client.unwrap_or_default(), &hex::encode(&challenge.0));
                    self.stage = Stage::Picking(challenge, now);
                    return None;
                }
                match leave(*provider, challenge, ways) {
                    Ok(trip) => self.stage = Stage::Away(Box::new(trip), now),
                    Err(why) => self.back(why),
                }
            }
            (Ok(LoginReply::SignedIn(signed_in)), Stage::Proving) => {
                let session = EnterAs::Session(signed_in.token.clone());
                match &self.leaver {
                    None => return Some(session),
                    Some(leaver) if leaver.user == signed_in.user.user => {
                        link.ask_login(LoginAsk::Delete(game, session));
                        self.stage = Stage::Deleting;
                    }
                    // They proved who they are, and it is not who played.
                    Some(_) => {
                        link.ask_login(LoginAsk::SignOff(signed_in.token));
                        self.stage = Stage::SigningOff;
                    }
                }
            }
            (Ok(LoginReply::Deleted), Stage::Deleting) => self.ended = Some(Ended::Deleted),
            (_, Stage::SigningOff) => self.back(
                "That is another account than the one you played with. Log in to the one you \
                 want to delete.",
            ),
            // An answer to something given up since.
            _ => {}
        }
        None
    }
}

/// Opens a provider's page with a challenge.
fn leave(provider: Provider, challenge: Challenge, ways: &mut Ways) -> Result<Trip, String> {
    let mut verifier = [0; 32];
    getrandom::fill(&mut verifier).map_err(|error| error.to_string())?;
    let trip = Trip {
        provider,
        challenge,
        client: ways.logins.google_client.clone().unwrap_or_default(),
        verifier: Secret(hex::encode(&verifier)),
        back_to: ways.pages.listen()?,
    };
    let opened = ways.pages.open(&trip.address());
    if opened.is_err() {
        ways.pages.stop();
    }
    opened.map(|()| trip)
}
