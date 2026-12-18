//! The identity role for guests: [`GuestIdentity`] gives out challenges, checks the
//! proof a guest signs with its key, and keeps each user's record with the key
//! attached as one credential, through a [`UserRecords`].
//!
//! This crate is not client-safe: it draws challenges from the operating system's
//! randomness. It reads no clock of its own; startup hands it a [`Clock`].
//!
//! The design is in `.claude/docs/core-design.md`, "Identity".

use std::collections::HashMap;

use placewright_roles::{
    Challenge, Credential, GameId, Identity, Login, LoginError, LoginRefusal, UserRecord,
    UserRecords, CHALLENGE_LEN,
};

/// How long a challenge may be answered, from the moment it is given out, in
/// milliseconds.
pub const CHALLENGE_LIFETIME_MS: u64 = 30_000;

/// The most challenges that wait to be answered at once. One more is refused as
/// [`LoginRefusal::Busy`], so that asking for challenges cannot fill the memory.
pub const MAX_WAITING: usize = 10_000;

/// The time, as milliseconds since the Unix epoch. Startup hands one in; a test hands
/// in one it moves itself.
pub type Clock = Box<dyn Fn() -> u64 + Send>;

/// Where fresh challenge bytes come from.
pub type Random = Box<dyn FnMut(&mut [u8; CHALLENGE_LEN]) -> Result<(), String> + Send>;

/// A challenge given out and not yet answered.
struct Waiting {
    game: GameId,
    expires_ms: u64,
}

/// The identity role for guests. A login is a guest's signature of a challenge this
/// gave out; the user is the one its key is attached to, made the first time the
/// key is seen. A local login is not taken: nobody is "whoever is at this machine"
/// to a coordinator others reach.
pub struct GuestIdentity {
    records: Box<dyn UserRecords>,
    clock: Clock,
    random: Random,
    waiting: HashMap<[u8; CHALLENGE_LEN], Waiting>,
}

impl GuestIdentity {
    /// An identity that keeps its users in `records`, with challenges from the
    /// operating system's randomness.
    pub fn new(records: Box<dyn UserRecords>, clock: Clock) -> GuestIdentity {
        let random: Random = Box::new(|bytes| {
            getrandom::fill(bytes).map_err(|error| format!("cannot make a challenge: {error}"))
        });
        GuestIdentity::with_random(records, clock, random)
    }

    /// As [`new`](Self::new), with the challenges' bytes from `random`.
    pub fn with_random(
        records: Box<dyn UserRecords>,
        clock: Clock,
        random: Random,
    ) -> GuestIdentity {
        GuestIdentity {
            records,
            clock,
            random,
            waiting: HashMap::new(),
        }
    }

    /// How many challenges wait to be answered.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

impl Identity for GuestIdentity {
    fn challenge(&mut self, game: GameId) -> Result<Challenge, LoginError> {
        let now = (self.clock)();
        self.waiting.retain(|_, waiting| now < waiting.expires_ms);
        if self.waiting.len() >= MAX_WAITING {
            return Err(LoginError::Refused(LoginRefusal::Busy));
        }
        let mut bytes = [0; CHALLENGE_LEN];
        (self.random)(&mut bytes).map_err(LoginError::Failed)?;
        if self.waiting.contains_key(&bytes) {
            // Fresh randomness does not repeat; a source that does is broken.
            return Err(LoginError::Failed(
                "the challenge's randomness repeated".to_owned(),
            ));
        }
        self.waiting.insert(
            bytes,
            Waiting {
                game,
                expires_ms: now.saturating_add(CHALLENGE_LIFETIME_MS),
            },
        );
        Ok(Challenge(bytes))
    }

    fn login(&mut self, login: &Login) -> Result<UserRecord, LoginError> {
        let Login::Guest(proof) = login else {
            return Err(LoginError::Unsupported);
        };
        let refused = |why| Err(LoginError::Refused(why));
        // A challenge answers one login, whether the answer is good or not.
        let Some(waiting) = self.waiting.remove(&proof.challenge.0) else {
            return refused(LoginRefusal::UnknownChallenge);
        };
        if (self.clock)() >= waiting.expires_ms {
            return refused(LoginRefusal::ChallengeExpired);
        }
        if proof.game != waiting.game {
            return refused(LoginRefusal::WrongGame);
        }
        placewright_login::verify(proof).map_err(LoginError::Refused)?;
        self.records
            .user_for(&Credential::GuestKey(proof.key))
            .map_err(LoginError::Failed)
    }
}
