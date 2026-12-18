//! Identity: a login becomes a stable user id.
//!
//! A user id is a record the identity role keeps. What a user proves themselves with
//! is a [`Credential`] attached to that record: a guest key now, other kinds later.
//! Saved data is keyed on the user id, never on a credential, so another credential
//! can be attached to the same user later without moving any data.

use std::collections::HashMap;
use std::fmt;

use crate::{GameId, UserId};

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
}

impl Credential {
    /// The name of the credential's kind, as a store keeps it.
    pub fn kind(&self) -> &'static str {
        match self {
            Credential::GuestKey(_) => "guest-key",
        }
    }

    /// What names the credential among those of its kind.
    pub fn id(&self) -> &[u8] {
        match self {
            Credential::GuestKey(key) => &key.0,
        }
    }

    /// `Name` and `DisplayName` of a new user first seen with this credential.
    pub fn new_user_names(&self, user: UserId) -> (String, String) {
        match self {
            // As on Roblox, `DisplayName` is the `Name` until the user sets one.
            Credential::GuestKey(_) => {
                let name = format!("Guest{user}");
                (name.clone(), name)
            }
        }
    }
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

/// Turns a login into a user. The same login always gives the same user id.
pub trait Identity {
    /// A new challenge for a guest of the game to sign. A provider that takes no
    /// guest keys answers [`LoginError::Unsupported`].
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError> {
        let _ = game;
        Err(LoginError::Unsupported)
    }

    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError>;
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

/// The user records an identity provider keeps, each with its credentials. A store
/// that crosses a thread or a network waits behind this; it is asked only at login,
/// never in a game's frame.
pub trait UserRecords {
    /// The user the credential is attached to. A credential seen for the first time
    /// gets a new user, with an id never given before, in one step, so two logins
    /// with the same new credential at once still get one user.
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String>;
}

/// User records in a map, gone when it is dropped. Ids count up from 1.
#[derive(Debug, Default)]
pub struct MemoryUserRecords {
    users: Vec<UserRecord>,
    credentials: HashMap<Credential, UserId>,
}

impl MemoryUserRecords {
    pub fn new() -> Self {
        MemoryUserRecords::default()
    }
}

impl UserRecords for MemoryUserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        if let Some(user) = self.credentials.get(credential) {
            let index = (user.0 - 1) as usize;
            return Ok(self.users[index].clone());
        }
        let user = UserId(self.users.len() as i64 + 1);
        let (name, display_name) = credential.new_user_names(user);
        let record = UserRecord {
            user,
            name,
            display_name,
        };
        self.users.push(record.clone());
        self.credentials.insert(credential.clone(), user);
        Ok(record)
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
}
