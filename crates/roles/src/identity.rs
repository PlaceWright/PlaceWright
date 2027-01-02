//! Identity: a login becomes a stable user id.
//!
//! A user id is a record the identity role keeps. What a user proves themselves with
//! is a [`Credential`] attached to that record: a guest key, a Steam or Google account,
//! or an email with a password.
//! Saved data is keyed on the user id, never on a credential, so another credential
//! can be attached to the same user later without moving any data.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::net::IpAddr;

use sha2::{Digest, Sha256};

use crate::{
    Ban, Barred, Counted, Erased, Erasure, FindPeople, GameId, KeptBan, ListBans, Logins, Network,
    NewBan, Person, RequestId, SessionToken, SignIn, SignedIn, UserId, DELETION_KEPT_MS, MOST_DUE,
};

/// The bytes of a [`Challenge`].
pub const CHALLENGE_LEN: usize = 32;

/// Fresh random bytes the identity role hands out for a guest to sign. Each is good
/// for one login, for a short time.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Challenge(pub [u8; CHALLENGE_LEN]);

impl fmt::Debug for Challenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Challenge({:02x}{:02x}..)", self.0[0], self.0[1])
    }
}

/// The public half of a guest's key: an Ed25519 public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GuestPublicKey(pub [u8; 32]);

/// A guest's proof that it holds the key: its signature of a challenge, for one game.
/// `placewright-login` makes and checks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestProof {
    /// The game the guest is logging in to. The signature covers it.
    pub game: GameId,
    pub key: GuestPublicKey,
    pub challenge: Challenge,
    /// Ed25519, of the message `placewright_login::proof_message` makes.
    pub signature: [u8; 64],
}

/// What a user shows to prove who they are.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Login {
    /// Whoever is at this machine, with nothing to prove.
    Local,
    /// A guest key, proved by signing a challenge.
    Guest(GuestProof),
    /// A session given at an earlier sign-in.
    Session(SessionToken),
}

/// Who a login turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub user: UserId,
    /// `Player.Name`.
    pub name: String,
    /// `Player.DisplayName`.
    pub display_name: String,
}

/// Something a user proves themselves with, attached to one user record.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Credential {
    /// A guest's key pair, made by the client on its first run.
    GuestKey(GuestPublicKey),
    /// A Steam account, by its SteamID64 in decimal digits.
    Steam(String),
    /// A Google account, by the `sub` of its ID token.
    Google(String),
    /// An email, as it is looked up, with a password kept beside it.
    Email(String),
}

impl Credential {
    /// The name of the credential's kind, as a store keeps it.
    pub fn kind(&self) -> &'static str {
        match self {
            Credential::GuestKey(_) => "guest-key",
            Credential::Steam(_) => "steam",
            Credential::Google(_) => "google",
            Credential::Email(_) => "email",
        }
    }

    /// What names the credential among those of its kind.
    pub fn id(&self) -> &[u8] {
        match self {
            Credential::GuestKey(key) => &key.0,
            Credential::Steam(id) | Credential::Google(id) | Credential::Email(id) => id.as_bytes(),
        }
    }

    /// What is kept of the credential when its user is deleted while a ban of them holds: a
    /// hash, which tells it again and does not say what it was.
    pub fn trace(&self) -> String {
        Credential::trace_of(self.kind(), self.id())
    }

    /// The [`trace`](Self::trace) of a credential by its kind and its id.
    pub fn trace_of(kind: &str, id: &[u8]) -> String {
        let hash = Sha256::new().chain_update(kind).chain_update([0]);
        crate::hex::encode(&hash.chain_update(id).finalize())
    }

    /// `Name` and `DisplayName` of a new user first seen with this credential, whose
    /// provider calls it `given`, if it said. As on Roblox, `DisplayName` is the `Name`
    /// until the user sets one.
    pub fn new_user_names(&self, user: UserId, given: Option<&str>) -> (String, String) {
        let name = match (self, given) {
            (_, Some(given)) => given.to_owned(),
            (Credential::GuestKey(_), None) => format!("Guest{user}"),
            (_, None) => format!("Player{user}"),
        };
        (name.clone(), name)
    }
}

/// Whether the name is the one a guest is given, by
/// [`new_user_names`](Credential::new_user_names): a user has one way to log in, and a guest
/// is not asked for a name.
pub fn is_guest_name(user: UserId, name: &str) -> bool {
    name.strip_prefix("Guest")
        .is_some_and(|number| *number == user.to_string())
}

/// Why a login was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginRefusal {
    /// The challenge was not given out here, or has already been used.
    UnknownChallenge,
    /// The challenge's time is up.
    ChallengeExpired,
    /// The proof is for another game than the challenge or the join.
    WrongGame,
    /// The public key is no Ed25519 public key that may sign.
    BadKey,
    /// The signature is not the key's signature of the challenge.
    BadSignature,
    /// Too many challenges are waiting to be answered; try again shortly.
    Busy,
    /// The email is not registered or the password is not its: never which.
    WrongPassword,
    /// Too many logins were tried for the email, or from the address.
    TooManyAttempts,
    /// An account with the email to register is there already.
    EmailTaken,
    /// What was given as an email is none.
    BadEmail,
    /// The password to register is too short.
    ShortPassword,
    /// The password to register is too long.
    LongPassword,
    /// The user name to register is not one.
    BadName,
    /// The provider's answer does not prove who signed in.
    Unproven,
    /// The session has run out or was logged off.
    SessionEnded,
    /// The login was made too long ago for what is asked, which needs a fresh one.
    NotFresh,
}

impl fmt::Display for LoginRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LoginRefusal::UnknownChallenge => "the login's challenge is unknown or already used",
            LoginRefusal::ChallengeExpired => "the login's challenge has expired",
            LoginRefusal::WrongGame => "the login is for another game",
            LoginRefusal::BadKey => "the guest key is not a usable key",
            LoginRefusal::BadSignature => "the guest key's signature does not match",
            LoginRefusal::Busy => "the server is busy with other logins",
            LoginRefusal::WrongPassword => "the email or the password is wrong",
            LoginRefusal::TooManyAttempts => {
                "there were too many attempts; wait some minutes and try again"
            }
            LoginRefusal::EmailTaken => "an account with this email is registered already",
            LoginRefusal::BadEmail => "that is not an email address",
            LoginRefusal::ShortPassword => "a password needs at least 8 characters",
            LoginRefusal::LongPassword => "a password has at most 128 characters",
            LoginRefusal::BadName => "a user name is 3 to 20 letters, digits and underscores",
            LoginRefusal::Unproven => "the sign-in page's answer could not be verified",
            LoginRefusal::SessionEnded => "the login has ended",
            LoginRefusal::NotFresh => "log in again first, to show that the account is yours",
        })
    }
}

/// A login was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginError {
    /// This provider does not take this kind of login.
    Unsupported,
    /// The provider could not answer.
    Failed(String),
    /// The login did not prove what it claimed.
    Refused(LoginRefusal),
}

impl fmt::Display for LoginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoginError::Unsupported => f.write_str("this kind of login is not accepted here"),
            LoginError::Failed(why) => write!(f, "the login failed: {why}"),
            LoginError::Refused(why) => write!(f, "the login was refused: {why}"),
        }
    }
}

impl std::error::Error for LoginError {}

impl LoginError {
    /// The error as a sentence for the login screen.
    pub fn sentence(&self) -> String {
        let words = match self {
            LoginError::Refused(why) => why.to_string(),
            other => other.to_string(),
        };
        let mut letters = words.chars();
        let first = letters.next().map(char::to_uppercase);
        let first = first.into_iter().flatten().collect::<String>();
        format!("{first}{}.", letters.as_str())
    }
}

/// Turns a login into a user. The same login always gives the same user id.
pub trait Identity {
    /// The ways it lets players log in, with no secret, for a client to offer them. By
    /// default guests alone, for whom a client shows no login screen.
    fn ways(&self) -> Logins {
        Logins::default()
    }

    /// A new challenge for a guest of the game to sign. A provider that takes no
    /// guest keys answers [`LoginError::Unsupported`].
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError> {
        let _ = game;
        Err(LoginError::Unsupported)
    }

    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;

    /// A new challenge to go with a player to a provider's sign-in page and come back
    /// with its answer. It is good for one sign-in, for long enough to make it.
    fn page_challenge(&mut self) -> Result<Challenge, LoginError> {
        Err(LoginError::Unsupported)
    }

    /// Begins a sign-in from the network address `from`, if there is one. Nothing here
    /// waits on a provider or on a password's hash: the answer comes from
    /// [`poll_sign_ins`](Identity::poll_sign_ins), unless it is refused at once.
    fn sign_in(&mut self, sign_in: SignIn, from: Option<IpAddr>) -> Result<RequestId, LoginError> {
        let _ = (sign_in, from);
        Err(LoginError::Unsupported)
    }

    /// The sign-ins answered since the last call.
    fn poll_sign_ins(&mut self) -> Vec<(RequestId, Result<SignedIn, LoginError>)> {
        Vec::new()
    }

    /// Ends a session. One that is not there is ended already.
    fn sign_off(&mut self, token: &SessionToken) -> Result<(), LoginError> {
        let _ = token;
        Err(LoginError::Unsupported)
    }

    /// Deletes the user a login proves, with all that is kept of them. The login is made for
    /// this: a guest's proof is one for deleting, and a session's sign-in was made in the
    /// last minutes. A guest no user is kept of is deleted already.
    fn delete(&mut self, login: &Login) -> Result<(), LoginError> {
        let _ = login;
        Err(LoginError::Unsupported)
    }

    /// What a user who has logged in is told if they may not come in from the address `from`,
    /// if there is one: they are banned, or that address is. By default nobody is.
    fn barred(&mut self, user: UserId, from: Option<IpAddr>) -> Result<Option<Barred>, LoginError> {
        let _ = (user, from);
        Ok(None)
    }

    /// A user was given a game server, and came from `from`. Nothing waits for it to be
    /// noted.
    fn came(&mut self, user: UserId, from: Option<IpAddr>) {
        let _ = (user, from);
    }
}

/// One fixed user, for a game played alone: every local login is that user.
#[derive(Clone, Debug)]
pub struct LocalIdentity {
    user: UserRecord,
}

impl LocalIdentity {
    pub fn new(user: UserRecord) -> Self {
        LocalIdentity { user }
    }
}

impl Default for LocalIdentity {
    /// The user named `Player`, with the id 1.
    fn default() -> Self {
        LocalIdentity::new(UserRecord {
            user: UserId(1),
            name: "Player".to_owned(),
            display_name: "Player".to_owned(),
        })
    }
}

impl Identity for LocalIdentity {
    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError> {
        match login {
            Login::Local => Ok(self.user.clone()),
            _ => Err(LoginError::Unsupported),
        }
    }
}

/// The hash of a session's token, which is all a store keeps of it.
pub type SessionHash = [u8; 32];

/// One thing asked of [`UserRecords`].
#[derive(Clone, PartialEq, Eq)]
pub enum UserAsk {
    /// The user a credential is attached to, or a new one with it. A user already there
    /// takes the name `given`, if there is one: a provider's names change.
    Find {
        credential: Credential,
        given: Option<String>,
    },
    /// A new user with an email and its password's hash. Answered with no user if the
    /// email has one.
    Register {
        email: String,
        hash: String,
        name: String,
    },
    /// The user an email is attached to, with its password's hash.
    Password { email: String },
    /// Keeps a session until `expires_ms`, and drops those that have run out by `now_ms`.
    Keep {
        session: SessionHash,
        user: UserId,
        now_ms: u64,
        expires_ms: u64,
    },
    /// The user of a session that has not run out by `now_ms`, which then lasts until
    /// `expires_ms`.
    Renew {
        session: SessionHash,
        now_ms: u64,
        expires_ms: u64,
    },
    /// Forgets a session.
    End { session: SessionHash },
    /// Bans a user, in place of any ban they have, and drops the bans that are over. Answered
    /// with the ban, or with none if there is no such user.
    Ban(NewBan),
    /// Ends a user's ban. Answered with it, if it still held.
    Lift { user: UserId, now_ms: u64 },
    /// The ban that holds for a user, or for everyone at the network `from`; their own before
    /// another's.
    Barred {
        user: UserId,
        from: Option<Network>,
        now_ms: u64,
    },
    /// Lists the bans that hold.
    Bans(ListBans),
    /// Notes that a user was given a game server, and where they came from if that is known.
    Came {
        user: UserId,
        from: Option<Network>,
        now_ms: u64,
    },
    /// Notes that a user has left a game server, and how much longer they have now played.
    Played {
        user: UserId,
        now_ms: u64,
        played_ms: u64,
    },
    /// One user as the admin sees them.
    Person(UserId),
    /// Lists users.
    People(FindPeople),
    /// How many users there are, and how many of them were here since a time.
    Count { since_ms: u64 },
    /// The user a credential is attached to, if it is to one.
    Holder(Credential),
    /// The user of a session that has not run out by `now_ms` and was begun at `since_ms` or
    /// later.
    Fresh {
        session: SessionHash,
        since_ms: u64,
        now_ms: u64,
    },
    /// Deletes a user with what they log in with, their sessions and their ban, and notes that
    /// every game's stores are to be [erased](Erasure) of them. A ban that holds is kept apart,
    /// by the [`trace`](Credential::trace) of each credential, and is the ban of whoever next
    /// becomes a new user with it. Answered with the user there was.
    Delete { user: UserId, now_ms: u64 },
    /// The deleted users a game's stores are to be erased of now, the first asked first, some
    /// at a time.
    Due { game: GameId, now_ms: u64 },
    /// Notes that a game's stores were erased of a deleted user. What is kept of deletions
    /// done with is dropped after [`DELETION_KEPT_MS`](crate::DELETION_KEPT_MS).
    Erased(Erased),
    /// The deleted users still known of and how far a game is with each, the last first.
    Deleted { game: GameId, limit: u32 },
}

/// The answer to a [`UserAsk`].
#[derive(Clone, PartialEq, Eq)]
pub enum UserReply {
    /// A user, or none.
    User(Option<UserRecord>),
    /// A user and its password's hash.
    Password(UserRecord, String),
    /// A ban, or none.
    Ban(Option<Ban>),
    /// Bans, each with its user.
    Bans(Vec<(UserRecord, Ban)>),
    People(Vec<Person>),
    Counted(Counted),
    Erasures(Vec<Erasure>),
    Done,
}

/// The user records an identity provider keeps, each with its credentials, and the
/// sessions of those signed in. A store that crosses a thread or a network waits behind
/// this; it is asked at login and by the admin's panel, never in a game's frame.
pub trait UserRecords {
    /// Does one thing asked, in one step: two logins with the same new credential at
    /// once still get one user, and two registrations of one email one account.
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String>;

    /// The user the credential is attached to. A credential seen for the first time
    /// gets a new user, with an id never given before.
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        self.user_named(credential, None)
    }

    /// As [`user_for`](UserRecords::user_for), the user taking the name `given`.
    fn user_named(
        &mut self,
        credential: &Credential,
        given: Option<&str>,
    ) -> Result<UserRecord, String> {
        let ask = UserAsk::Find {
            credential: credential.clone(),
            given: given.map(str::to_owned),
        };
        match self.ask(ask)? {
            UserReply::User(Some(user)) => Ok(user),
            _ => Err("the user records gave no user".to_owned()),
        }
    }

    /// Does one thing asked whose answer nobody needs. Records with a thread of their own do
    /// not hold up the caller for it.
    fn note(&mut self, ask: UserAsk) {
        let _ = self.ask(ask);
    }

    /// Bans a user. Gives the ban, or none if there is no such user.
    fn ban(&mut self, ban: NewBan) -> Result<Option<Ban>, String> {
        ban.check()?;
        self.ask(UserAsk::Ban(ban)).and_then(a_ban)
    }

    /// Ends a user's ban, and gives it if it still held.
    fn lift(&mut self, user: UserId, now_ms: u64) -> Result<Option<Ban>, String> {
        self.ask(UserAsk::Lift { user, now_ms }).and_then(a_ban)
    }

    /// The ban that holds for a user, or for everyone at the network `from`.
    fn barred(
        &mut self,
        user: UserId,
        from: Option<Network>,
        now_ms: u64,
    ) -> Result<Option<Ban>, String> {
        let ask = UserAsk::Barred { user, from, now_ms };
        self.ask(ask).and_then(a_ban)
    }

    /// The bans that hold, each with its user.
    fn bans(&mut self, list: ListBans) -> Result<Vec<(UserRecord, Ban)>, String> {
        match self.ask(UserAsk::Bans(list))? {
            UserReply::Bans(bans) => Ok(bans),
            _ => Err(ANOTHER.to_owned()),
        }
    }

    /// One user as the admin sees them, if there is such a user.
    fn person(&mut self, user: UserId) -> Result<Option<Person>, String> {
        match self.ask(UserAsk::Person(user))? {
            UserReply::People(people) => Ok(people.into_iter().next()),
            _ => Err(ANOTHER.to_owned()),
        }
    }

    /// The users a search finds.
    fn people(&mut self, find: FindPeople) -> Result<Vec<Person>, String> {
        match self.ask(UserAsk::People(find))? {
            UserReply::People(people) => Ok(people),
            _ => Err(ANOTHER.to_owned()),
        }
    }

    /// Deletes a user: see [`UserAsk::Delete`]. Gives who it was, or none if there is no such
    /// user.
    fn delete(&mut self, user: UserId, now_ms: u64) -> Result<Option<UserRecord>, String> {
        self.ask(UserAsk::Delete { user, now_ms }).and_then(a_user)
    }

    /// The deleted users a game's stores are to be erased of now.
    fn due(&mut self, game: GameId, now_ms: u64) -> Result<Vec<Erasure>, String> {
        self.ask(UserAsk::Due { game, now_ms }).and_then(erasures)
    }

    /// Notes that a game's stores were erased of a deleted user.
    fn erased(&mut self, erased: Erased) -> Result<(), String> {
        self.ask(UserAsk::Erased(erased)).map(|_| ())
    }

    /// The deleted users still known of, the last first.
    fn deleted(&mut self, game: GameId, limit: u32) -> Result<Vec<Erasure>, String> {
        self.ask(UserAsk::Deleted { game, limit })
            .and_then(erasures)
    }

    /// How many users there are, and how many of them were here since a time.
    fn count(&mut self, since_ms: u64) -> Result<Counted, String> {
        match self.ask(UserAsk::Count { since_ms })? {
            UserReply::Counted(counted) => Ok(counted),
            _ => Err(ANOTHER.to_owned()),
        }
    }
}

const ANOTHER: &str = "the user records gave another answer";

fn a_ban(reply: UserReply) -> Result<Option<Ban>, String> {
    match reply {
        UserReply::Ban(ban) => Ok(ban),
        _ => Err(ANOTHER.to_owned()),
    }
}

fn a_user(reply: UserReply) -> Result<Option<UserRecord>, String> {
    match reply {
        UserReply::User(user) => Ok(user),
        _ => Err(ANOTHER.to_owned()),
    }
}

fn erasures(reply: UserReply) -> Result<Vec<Erasure>, String> {
    match reply {
        UserReply::Erasures(erasures) => Ok(erasures),
        _ => Err(ANOTHER.to_owned()),
    }
}

/// What is kept of a user beside their name.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    first_ms: Option<u64>,
    last_ms: Option<u64>,
    address: Option<Network>,
    played_ms: u64,
}

/// User records in a map, gone when it is dropped. Ids count up from 1.
#[derive(Debug, Default)]
pub struct MemoryUserRecords {
    users: Vec<UserRecord>,
    /// The last id given to a user, who may be deleted.
    last: i64,
    credentials: HashMap<Credential, UserId>,
    passwords: HashMap<String, String>,
    sessions: HashMap<SessionHash, Session>,
    seen: HashMap<UserId, Seen>,
    bans: HashMap<UserId, Ban>,
    /// The bans of deleted users, by the trace of what they logged in with.
    kept_bans: HashMap<String, KeptBan>,
    /// When each deleted user was deleted.
    deletions: BTreeMap<UserId, u64>,
    erasures: HashMap<(UserId, GameId), Erased>,
}

#[derive(Clone, Copy, Debug)]
struct Session {
    user: UserId,
    begun_ms: u64,
    until_ms: u64,
}

impl MemoryUserRecords {
    pub fn new() -> Self {
        MemoryUserRecords::default()
    }

    fn user(&mut self, user: UserId) -> &mut UserRecord {
        let mut users = self.users.iter_mut();
        let found = users.find(|record| record.user == user);
        found.expect("what is attached to a user goes with them")
    }

    fn add(&mut self, credential: Credential, given: Option<&str>) -> UserRecord {
        self.last += 1;
        let user = UserId(self.last);
        if let Some(ban) = self.kept_bans.remove(&credential.trace()) {
            self.bans.insert(user, ban.of(user));
        }
        let (name, display_name) = credential.new_user_names(user, given);
        let record = UserRecord {
            user,
            name,
            display_name,
        };
        self.users.push(record.clone());
        self.credentials.insert(credential, user);
        record
    }

    fn known(&self, user: UserId) -> Option<&UserRecord> {
        self.users.iter().find(|record| record.user == user)
    }

    fn as_seen(&self, user: &UserRecord) -> Person {
        let seen = self.seen.get(&user.user).copied().unwrap_or_default();
        let own = self.credentials.iter().filter(|(_, of)| **of == user.user);
        let mut ways: Vec<_> = own.map(|(one, _)| one.kind().to_owned()).collect();
        ways.sort();
        Person {
            user: user.clone(),
            first_ms: seen.first_ms,
            last_ms: seen.last_ms,
            address: seen.address,
            ways,
            played_ms: seen.played_ms,
        }
    }

    fn found(&self, find: &FindPeople) -> Vec<Person> {
        let text = find.text.to_ascii_lowercase();
        let has = |name: &str| name.to_ascii_lowercase().contains(&text);
        let found = self.users.iter().filter(|user| {
            has(&user.name) || has(&user.display_name) || find.id() == Some(user.user.0)
        });
        let mut found: Vec<_> = found.map(|user| self.as_seen(user)).collect();
        found.retain(|one| find.after.is_none_or(|after| one.place() < after));
        found.sort_by_key(|one| std::cmp::Reverse(one.place()));
        found.truncate(find.limit as usize);
        found
    }

    fn delete(&mut self, user: UserId, now_ms: u64) -> Option<UserRecord> {
        let at = self.users.iter().position(|one| one.user == user)?;
        let ban = self.bans.remove(&user).filter(|ban| ban.holds(now_ms));
        self.kept_bans.retain(|_, ban| ban.holds(now_ms));
        for credential in self.credentials.iter().filter(|(_, of)| **of == user) {
            if let Credential::Email(email) = credential.0 {
                self.passwords.remove(email);
            }
            if let Some(ban) = &ban {
                self.kept_bans
                    .insert(credential.0.trace(), KeptBan::of_ban(ban));
            }
        }
        self.credentials.retain(|_, of| *of != user);
        self.sessions.retain(|_, session| session.user != user);
        self.seen.remove(&user);
        self.deletions.insert(user, now_ms);
        Some(self.users.remove(at))
    }

    /// How far a game is with each deleted user.
    fn erasures(&self, game: GameId) -> impl DoubleEndedIterator<Item = Erasure> + '_ {
        self.deletions.iter().map(move |(user, asked_ms)| {
            let done = self.erasures.get(&(*user, game));
            Erasure {
                user: *user,
                asked_ms: *asked_ms,
                passes: done.map_or(0, |done| done.passes),
                next_ms: done.map_or(Some(0), |done| done.next_ms),
                left: done.map_or(0, |done| done.left),
            }
        })
    }

    fn held(&self, list: &ListBans) -> Vec<(UserRecord, Ban)> {
        let place = |ban: &Ban| (ban.made_ms, ban.user);
        let held = self.bans.values().filter(|ban| {
            ban.holds(list.now_ms) && list.after.is_none_or(|after| place(ban) < after)
        });
        let mut held: Vec<_> = held.cloned().collect();
        held.sort_by_key(|ban| std::cmp::Reverse(place(ban)));
        held.truncate(list.limit as usize);
        held.into_iter()
            .filter_map(|ban| Some((self.known(ban.user)?.clone(), ban)))
            .collect()
    }
}

impl UserRecords for MemoryUserRecords {
    fn ask(&mut self, ask: UserAsk) -> Result<UserReply, String> {
        Ok(match ask {
            UserAsk::Find { credential, given } => {
                let found = self.credentials.get(&credential).copied();
                UserReply::User(Some(match found {
                    None => self.add(credential, given.as_deref()),
                    Some(user) => {
                        let record = self.user(user);
                        if let Some(given) = given {
                            record.name.clone_from(&given);
                            record.display_name = given;
                        }
                        record.clone()
                    }
                }))
            }
            UserAsk::Register { email, hash, name } => {
                let credential = Credential::Email(email.clone());
                if self.credentials.contains_key(&credential) {
                    return Ok(UserReply::User(None));
                }
                self.passwords.insert(email, hash);
                UserReply::User(Some(self.add(credential, Some(&name))))
            }
            UserAsk::Password { email } => {
                let user = self.credentials.get(&Credential::Email(email.clone()));
                match (user.copied(), self.passwords.get(&email).cloned()) {
                    (Some(user), Some(hash)) => UserReply::Password(self.user(user).clone(), hash),
                    _ => UserReply::User(None),
                }
            }
            UserAsk::Keep {
                session,
                user,
                now_ms,
                expires_ms,
            } => {
                self.sessions.retain(|_, kept| kept.until_ms > now_ms);
                if self.known(user).is_none() {
                    return Err("there is no such user".to_owned());
                }
                let kept = Session {
                    user,
                    begun_ms: now_ms,
                    until_ms: expires_ms,
                };
                self.sessions.insert(session, kept);
                UserReply::Done
            }
            UserAsk::Renew {
                session,
                now_ms,
                expires_ms,
            } => match self.sessions.get_mut(&session) {
                Some(kept) if kept.until_ms > now_ms => {
                    kept.until_ms = expires_ms;
                    let user = kept.user;
                    UserReply::User(Some(self.user(user).clone()))
                }
                _ => UserReply::User(None),
            },
            UserAsk::End { session } => {
                self.sessions.remove(&session);
                UserReply::Done
            }
            UserAsk::Ban(ban) => {
                self.bans.retain(|_, old| old.holds(ban.now_ms));
                if self.known(ban.user).is_none() {
                    return Ok(UserReply::Ban(None));
                }
                let address = self.seen.get(&ban.user).and_then(|seen| seen.address);
                let ban = ban.made(address);
                self.bans.insert(ban.user, ban.clone());
                UserReply::Ban(Some(ban))
            }
            UserAsk::Lift { user, now_ms } => {
                let lifted = self.bans.remove(&user);
                UserReply::Ban(lifted.filter(|ban| ban.holds(now_ms)))
            }
            UserAsk::Barred { user, from, now_ms } => {
                let own = self.bans.get(&user).filter(|ban| ban.holds(now_ms));
                let at = |from| {
                    let held = self.bans.values().filter(|ban| ban.holds_at(from, now_ms));
                    held.max_by_key(|ban| ban.address_until_ms()).cloned()
                };
                let kept = |from| {
                    let kept = self.kept_bans.values().map(|ban| ban.clone().of(UserId(0)));
                    let held = kept.filter(|ban| ban.holds_at(from, now_ms));
                    held.max_by_key(Ban::address_until_ms)
                };
                let own = own.cloned().or_else(|| from.and_then(at));
                UserReply::Ban(own.or_else(|| from.and_then(kept)))
            }
            UserAsk::Bans(list) => UserReply::Bans(self.held(&list)),
            UserAsk::Came { user, from, now_ms } => {
                if self.known(user).is_some() {
                    let seen = self.seen.entry(user).or_default();
                    seen.first_ms.get_or_insert(now_ms);
                    seen.last_ms = seen.last_ms.max(Some(now_ms));
                    seen.address = from.or(seen.address);
                }
                UserReply::Done
            }
            UserAsk::Played {
                user,
                now_ms,
                played_ms,
            } => {
                if self.known(user).is_some() {
                    let seen = self.seen.entry(user).or_default();
                    seen.first_ms.get_or_insert(now_ms);
                    seen.last_ms = seen.last_ms.max(Some(now_ms));
                    seen.played_ms = seen.played_ms.saturating_add(played_ms);
                }
                UserReply::Done
            }
            UserAsk::Person(user) => {
                let found = self.known(user).map(|user| self.as_seen(user));
                UserReply::People(found.into_iter().collect())
            }
            UserAsk::People(find) => UserReply::People(self.found(&find)),
            UserAsk::Count { since_ms } => {
                let since = |at: Option<u64>| at.is_some_and(|at| at >= since_ms);
                let seen = self.seen.values();
                UserReply::Counted(Counted {
                    all: self.users.len() as u64,
                    here: seen.clone().filter(|seen| since(seen.last_ms)).count() as u64,
                    new: seen.filter(|seen| since(seen.first_ms)).count() as u64,
                })
            }
            UserAsk::Holder(credential) => {
                let user = self.credentials.get(&credential).copied();
                UserReply::User(user.map(|user| self.user(user).clone()))
            }
            UserAsk::Fresh {
                session,
                since_ms,
                now_ms,
            } => {
                let kept = self.sessions.get(&session).copied();
                let fresh = kept.filter(|kept| kept.until_ms > now_ms && kept.begun_ms >= since_ms);
                UserReply::User(fresh.map(|kept| self.user(kept.user).clone()))
            }
            UserAsk::Delete { user, now_ms } => UserReply::User(self.delete(user, now_ms)),
            UserAsk::Due { game, now_ms } => {
                let mut due: Vec<_> = self.erasures(game).collect();
                due.retain(|one| one.next_ms.is_some_and(|next| next <= now_ms));
                due.sort_by_key(|one| (one.asked_ms, one.user));
                due.truncate(MOST_DUE as usize);
                UserReply::Erasures(due)
            }
            UserAsk::Erased(erased) => {
                let (game, since) = (erased.game, erased.now_ms);
                if self.deletions.contains_key(&erased.user) {
                    self.erasures.insert((erased.user, game), erased);
                }
                for ban in self.kept_bans.values_mut() {
                    ban.forget_address(since);
                }
                self.kept_bans.retain(|_, ban| ban.holds(since));
                let erasures = &self.erasures;
                self.deletions.retain(|user, asked_ms| {
                    let done = erasures.get(&(*user, game));
                    asked_ms.saturating_add(DELETION_KEPT_MS) > since
                        || done.is_none_or(|done| done.next_ms.is_some())
                });
                let deletions = &self.deletions;
                self.erasures
                    .retain(|(user, _), _| deletions.contains_key(user));
                UserReply::Done
            }
            UserAsk::Deleted { game, limit } => {
                let mut all: Vec<_> = self.erasures(game).collect();
                all.sort_by_key(|one| std::cmp::Reverse((one.asked_ms, one.user)));
                all.truncate(limit as usize);
                UserReply::Erasures(all)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_login_is_always_the_same_user() {
        let mut identity = LocalIdentity::default();
        let first = identity.login(&Login::Local).unwrap();
        let second = identity.login(&Login::Local).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.user, UserId(1));
        assert_eq!(first.name, "Player");
        assert_eq!(identity.challenge(GameId(1)), Err(LoginError::Unsupported));
    }

    #[test]
    fn records_give_one_user_a_credential_and_new_ones_new_ids() {
        let mut records = MemoryUserRecords::new();
        let key = |byte| Credential::GuestKey(GuestPublicKey([byte; 32]));
        let first = records.user_for(&key(1)).unwrap();
        assert_eq!(first.user, UserId(1));
        assert_eq!(
            (first.name.as_str(), first.display_name.as_str()),
            ("Guest1", "Guest1")
        );
        assert_eq!(records.user_for(&key(2)).unwrap().user, UserId(2));
        assert_eq!(records.user_for(&key(1)).unwrap(), first);
    }

    #[test]
    fn records_in_memory_pass_the_checks_of_every_store() {
        crate::conformance::user_records(&mut MemoryUserRecords::new());
    }
}
