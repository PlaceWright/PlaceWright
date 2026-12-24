//! Join tickets: the coordinator's [`TicketSigner`] makes them and the game server's
//! [`TicketGate`] checks them.
//!
//! A ticket is signed with Ed25519. The signer holds the private key; a game server is
//! given only the public key, as a [`TicketKey`], so a server can check tickets and
//! cannot make one, wherever it runs. The server checks a ticket by itself, with no
//! call back to the coordinator.
//!
//! Neither side reads the wall clock: each is handed a [`Clock`] at startup, so expiry
//! can be tested with a clock that does not move. A program hands in [`wall_clock`].
//!
//! The client links none of this. It carries a ticket as bytes it does not read.
//!
//! The design is in `.claude/docs/design/tickets-and-build-id.md`, "Tickets".

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey, SIGNATURE_LENGTH};
use placewright_roles::{
    Arrival, GameId, PlaceId, Seat, ServerId, Ticket, TicketIssuer, TicketKey, UserId,
};
use placewright_transport::{FrameError, Reader, Writer};

/// The first byte of every ticket: the layout it is written in.
pub const TICKET_VERSION: u8 = 2;

/// How long a ticket admits its holder, from the moment it is issued, in milliseconds.
pub const TICKET_LIFETIME_MS: u64 = 30_000;

/// The bytes of a ticket's nonce.
pub const NONCE_LEN: usize = 16;

/// The time, as milliseconds since the Unix epoch. Startup hands one in; a test hands
/// in one it moves itself.
pub type Clock = Box<dyn Fn() -> u64 + Send>;

/// The milliseconds since the Unix epoch on the machine's clock, or 0 before it.
pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// The machine's clock, as startup hands it in.
pub fn wall_clock() -> Clock {
    Box::new(unix_ms)
}

/// What a ticket says, as it is signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub seat: Seat,
    /// When it was issued, in milliseconds since the Unix epoch.
    pub issued_ms: u64,
    /// The first moment it no longer admits anyone.
    pub expires_ms: u64,
    /// Never the same in two tickets, so that one ticket admits one connection.
    pub nonce: [u8; NONCE_LEN],
}

impl Claims {
    /// The signed part of a ticket.
    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::new();
        out.u8(TICKET_VERSION);
        out.u64(self.seat.game.0);
        out.u64(self.seat.place.0);
        out.u64(self.seat.server.0);
        out.u64(self.seat.user.0 as u64);
        out.str(&self.seat.name);
        out.str(&self.seat.display_name);
        write_arrival(&mut out, self.seat.arrival.as_ref());
        out.u64(self.issued_ms);
        out.u64(self.expires_ms);
        for byte in self.nonce {
            out.u8(byte);
        }
        out.into_bytes()
    }

    fn decode(body: &[u8]) -> Result<Claims, FrameError> {
        let mut input = Reader::new(body);
        let version = input.u8()?;
        if version != TICKET_VERSION {
            return Err(FrameError::Version(version));
        }
        let claims = Claims {
            seat: Seat {
                game: GameId(input.u64()?),
                place: PlaceId(input.u64()?),
                server: ServerId(input.u64()?),
                user: UserId(input.u64()? as i64),
                name: input.str()?.to_owned(),
                display_name: input.str()?.to_owned(),
                arrival: read_arrival(&mut input)?,
            },
            issued_ms: input.u64()?,
            expires_ms: input.u64()?,
            nonce: input.fixed()?,
        };
        if input.remaining() != 0 {
            return Err(FrameError::Payload(
                "bytes left after the ticket".to_owned(),
            ));
        }
        Ok(claims)
    }
}

fn write_arrival(out: &mut Writer, arrival: Option<&Arrival>) {
    out.u8(u8::from(arrival.is_some()));
    let Some(arrival) = arrival else {
        return;
    };
    out.u64(arrival.game.0);
    out.u64(arrival.place.0);
    out.u32(arrival.members.len() as u32);
    for member in &arrival.members {
        out.u64(member.0 as u64);
    }
    out.str(&arrival.spawn);
    out.bytes(arrival.data.as_ref().map_or(&[], |hash| &hash[..]));
    out.str(&arrival.access_code);
    out.u8(u8::from(arrival.by_server));
}

fn read_arrival(input: &mut Reader<'_>) -> Result<Option<Arrival>, FrameError> {
    if input.u8()? == 0 {
        return Ok(None);
    }
    let game = GameId(input.u64()?);
    let place = PlaceId(input.u64()?);
    let count = input.u32()?;
    let members: Result<Vec<UserId>, FrameError> = (0..count)
        .map(|_| Ok(UserId(input.u64()? as i64)))
        .collect();
    Ok(Some(Arrival {
        game,
        place,
        members: members?,
        spawn: input.str()?.to_owned(),
        data: match input.bytes()? {
            [] => None,
            hash => Some(
                hash.try_into()
                    .map_err(|_| FrameError::Payload("a hash of another length".to_owned()))?,
            ),
        },
        access_code: input.str()?.to_owned(),
        by_server: input.u8()? != 0,
    }))
}

/// Makes tickets: the coordinator's half. It holds the private key.
pub struct TicketSigner {
    key: SigningKey,
    clock: Clock,
    /// The first half of every nonce, drawn at random when the signer is made; the
    /// second half counts. So no two tickets of any signer share a nonce.
    nonce_prefix: [u8; NONCE_LEN / 2],
    issued: u64,
}

impl TicketSigner {
    /// A signer with a new key drawn from the operating system's randomness. Fails
    /// only if there is none.
    pub fn generate(clock: Clock) -> Result<TicketSigner, String> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed)
            .map_err(|error| format!("cannot make a key for tickets: {error}"))?;
        let mut signer = TicketSigner::from_seed(seed, clock);
        getrandom::fill(&mut signer.nonce_prefix)
            .map_err(|error| format!("cannot make a key for tickets: {error}"))?;
        Ok(signer)
    }

    /// A signer whose key is made from the seed: the same seed, the same key.
    pub fn from_seed(seed: [u8; 32], clock: Clock) -> TicketSigner {
        TicketSigner {
            key: SigningKey::from_bytes(&seed),
            clock,
            nonce_prefix: [0; NONCE_LEN / 2],
            issued: 0,
        }
    }

    fn sign(&self, claims: &Claims) -> Ticket {
        let mut bytes = claims.encode();
        let signature = self.key.sign(&bytes);
        bytes.extend_from_slice(&signature.to_bytes());
        Ticket(bytes)
    }
}

impl TicketIssuer for TicketSigner {
    fn issue(&mut self, seat: &Seat) -> Ticket {
        self.issued += 1;
        let mut nonce = [0; NONCE_LEN];
        nonce[..NONCE_LEN / 2].copy_from_slice(&self.nonce_prefix);
        nonce[NONCE_LEN / 2..].copy_from_slice(&self.issued.to_le_bytes());
        let now = (self.clock)();
        self.sign(&Claims {
            seat: seat.clone(),
            issued_ms: now,
            expires_ms: now.saturating_add(TICKET_LIFETIME_MS),
            nonce,
        })
    }

    fn key(&self) -> TicketKey {
        TicketKey(self.key.verifying_key().to_bytes())
    }

    /// The start of a signature over a counter: nobody without the private key can make
    /// it, and no two are alike.
    fn random(&mut self) -> [u8; 16] {
        self.issued += 1;
        let mut drawn = b"placewright random\n".to_vec();
        drawn.extend_from_slice(&self.nonce_prefix);
        drawn.extend_from_slice(&self.issued.to_le_bytes());
        let signature = self.key.sign(&drawn).to_bytes();
        std::array::from_fn(|at| signature[at])
    }
}

/// Why a ticket did not admit its holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There was no ticket.
    Missing,
    /// The bytes are not a ticket of this version.
    Malformed,
    /// The signature does not match: the ticket was changed, or another key made it.
    Altered,
    /// Its time is up.
    Expired,
    /// It is for another game, place or server.
    Elsewhere,
    /// It has already admitted a connection.
    Used,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::Missing => "the join carried no ticket",
            Refusal::Malformed => "the ticket cannot be read",
            Refusal::Altered => "the ticket's signature does not match it",
            Refusal::Expired => "the ticket has expired",
            Refusal::Elsewhere => "the ticket is for another server",
            Refusal::Used => "the ticket has already been used",
        })
    }
}

/// Checks tickets: the game server's half. It holds the public key and knows which
/// server it guards.
pub struct TicketGate {
    key: VerifyingKey,
    game: GameId,
    place: PlaceId,
    server: ServerId,
    clock: Clock,
    /// The nonces of the tickets admitted, each with when its ticket expires. A nonce
    /// is forgotten once its ticket could no longer admit anyone anyway.
    used: Vec<([u8; NONCE_LEN], u64)>,
}

impl TicketGate {
    /// A gate for one server, checking with `key`. Fails if the key is no Ed25519
    /// public key.
    pub fn new(
        key: &TicketKey,
        game: GameId,
        place: PlaceId,
        server: ServerId,
        clock: Clock,
    ) -> Result<TicketGate, String> {
        let key = VerifyingKey::from_bytes(&key.0)
            .map_err(|error| format!("the key for tickets is not usable: {error}"))?;
        Ok(TicketGate {
            key,
            game,
            place,
            server,
            clock,
            used: Vec::new(),
        })
    }

    /// The game this gate's server belongs to.
    pub fn game(&self) -> GameId {
        self.game
    }

    /// The place this gate's server runs.
    pub fn place(&self) -> PlaceId {
        self.place
    }

    /// The server this gate guards.
    pub fn server(&self) -> ServerId {
        self.server
    }

    /// Checks a ticket and, if it admits its holder here, returns the seat it gives.
    /// A ticket admits once.
    pub fn admit(&mut self, ticket: &[u8]) -> Result<Seat, Refusal> {
        if ticket.is_empty() {
            return Err(Refusal::Missing);
        }
        let Some(split) = ticket.len().checked_sub(SIGNATURE_LENGTH) else {
            return Err(Refusal::Malformed);
        };
        let (body, signature) = ticket.split_at(split);
        let claims = Claims::decode(body).map_err(|_| Refusal::Malformed)?;
        let signature: [u8; SIGNATURE_LENGTH] =
            signature.try_into().map_err(|_| Refusal::Malformed)?;
        self.key
            .verify_strict(body, &Signature::from_bytes(&signature))
            .map_err(|_| Refusal::Altered)?;
        let now = (self.clock)();
        if now >= claims.expires_ms {
            return Err(Refusal::Expired);
        }
        let seat = &claims.seat;
        if (seat.game, seat.place, seat.server) != (self.game, self.place, self.server) {
            return Err(Refusal::Elsewhere);
        }
        self.used.retain(|&(_, expires)| now < expires);
        if self.used.iter().any(|(nonce, _)| *nonce == claims.nonce) {
            return Err(Refusal::Used);
        }
        self.used.push((claims.nonce, claims.expires_ms));
        Ok(claims.seat)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    use super::*;

    const GAME: GameId = GameId(3);
    const PLACE: PlaceId = PlaceId(4);
    const SERVER: ServerId = ServerId(5);

    /// A clock the test moves.
    fn clock() -> (Arc<AtomicU64>, impl Fn() -> Clock) {
        let time = Arc::new(AtomicU64::new(1_000_000));
        let reads = Arc::clone(&time);
        let make = move || -> Clock {
            let time = Arc::clone(&reads);
            Box::new(move || time.load(Ordering::Relaxed))
        };
        (time, make)
    }

    fn seat() -> Seat {
        Seat {
            game: GAME,
            place: PLACE,
            server: SERVER,
            user: UserId(-12),
            name: "Ada".to_owned(),
            display_name: "Ada L".to_owned(),
            arrival: None,
        }
    }

    /// A seat of somebody teleported here.
    fn arriving() -> Seat {
        Seat {
            arrival: Some(Arrival {
                game: GAME,
                place: PlaceId(9_876_543_210_123),
                members: vec![UserId(-12), UserId(4)],
                spawn: "North".to_owned(),
                data: Some([5; 32]),
                access_code: "code".to_owned(),
                by_server: true,
            }),
            ..seat()
        }
    }

    fn pair() -> (TicketSigner, TicketGate, Arc<AtomicU64>) {
        let (time, make) = clock();
        let signer = TicketSigner::from_seed([9; 32], make());
        let gate = TicketGate::new(&signer.key(), GAME, PLACE, SERVER, make()).unwrap();
        (signer, gate, time)
    }

    #[test]
    fn a_good_ticket_admits_once_with_its_seat() {
        let (mut signer, mut gate, _) = pair();
        let ticket = signer.issue(&seat());
        assert_eq!(gate.admit(&ticket.0), Ok(seat()));
        assert_eq!(gate.admit(&ticket.0), Err(Refusal::Used));
        let arrived = signer.issue(&arriving());
        assert_eq!(gate.admit(&arrived.0), Ok(arriving()));
        // A second ticket for the same seat is another ticket.
        assert_eq!(gate.admit(&signer.issue(&seat()).0), Ok(seat()));
    }

    #[test]
    fn the_layout_is_as_documented() {
        let (mut signer, _, _) = pair();
        let ticket = signer.issue(&seat()).0;
        // Version, four ids, two names, no arrival, two times, nonce, signature.
        let names = 4 + 3 + 4 + 5;
        assert_eq!(ticket.len(), 1 + 4 * 8 + names + 1 + 2 * 8 + NONCE_LEN + 64);
        assert_eq!(ticket[0], TICKET_VERSION);
        assert_eq!(&ticket[1..9], &3u64.to_le_bytes());
        let claims = Claims::decode(&ticket[..ticket.len() - 64]).unwrap();
        assert_eq!(claims.expires_ms - claims.issued_ms, TICKET_LIFETIME_MS);
    }

    #[test]
    fn random_bytes_are_never_the_same_twice() {
        let (mut signer, _, _) = pair();
        let drawn: std::collections::HashSet<_> = (0..100).map(|_| signer.random()).collect();
        assert_eq!(drawn.len(), 100);
        let mut stranger = TicketSigner::from_seed([1; 32], Box::new(|| 0));
        assert!(!drawn.contains(&stranger.random()));
    }

    #[test]
    fn a_missing_or_unreadable_ticket_is_refused() {
        let (mut signer, mut gate, _) = pair();
        assert_eq!(gate.admit(&[]), Err(Refusal::Missing));
        assert_eq!(gate.admit(&[1, 2, 3]), Err(Refusal::Malformed));
        let ticket = signer.issue(&seat()).0;
        assert_eq!(
            gate.admit(&ticket[..ticket.len() - 1]),
            Err(Refusal::Malformed)
        );
        let mut longer = ticket.clone();
        longer.push(0);
        assert_eq!(gate.admit(&longer), Err(Refusal::Malformed));
        let mut other_version = ticket;
        other_version[0] = TICKET_VERSION + 1;
        assert_eq!(gate.admit(&other_version), Err(Refusal::Malformed));
    }

    #[test]
    fn a_changed_byte_anywhere_is_refused() {
        let (mut signer, mut gate, _) = pair();
        let ticket = signer.issue(&seat()).0;
        for index in 1..ticket.len() {
            let mut altered = ticket.clone();
            altered[index] ^= 0x01;
            let refused = gate.admit(&altered);
            assert!(
                matches!(refused, Err(Refusal::Altered | Refusal::Malformed)),
                "byte {index}: {refused:?}"
            );
        }
        // The user id is a plain field: changing it is caught by the signature.
        let user_at = 1 + 3 * 8;
        let mut someone_else = ticket.clone();
        someone_else[user_at] = 1;
        assert_eq!(gate.admit(&someone_else), Err(Refusal::Altered));
        assert_eq!(gate.admit(&ticket), Ok(seat()));
    }

    #[test]
    fn a_ticket_from_another_key_is_refused() {
        let (_, make) = clock();
        let mut stranger = TicketSigner::from_seed([1; 32], make());
        let (_, mut gate, _) = pair();
        assert_eq!(
            gate.admit(&stranger.issue(&seat()).0),
            Err(Refusal::Altered)
        );
    }

    #[test]
    fn an_expired_ticket_is_refused() {
        let (mut signer, mut gate, time) = pair();
        let ticket = signer.issue(&seat());
        time.fetch_add(TICKET_LIFETIME_MS - 1, Ordering::Relaxed);
        let late = signer.issue(&seat());
        time.fetch_add(1, Ordering::Relaxed);
        assert_eq!(gate.admit(&ticket.0), Err(Refusal::Expired));
        assert_eq!(gate.admit(&late.0), Ok(seat()));
    }

    #[test]
    fn a_ticket_for_another_game_place_or_server_is_refused() {
        let (mut signer, mut gate, _) = pair();
        for elsewhere in [
            Seat {
                game: GameId(30),
                ..seat()
            },
            Seat {
                place: PlaceId(40),
                ..seat()
            },
            Seat {
                server: ServerId(50),
                ..seat()
            },
        ] {
            let ticket = signer.issue(&elsewhere);
            assert_eq!(gate.admit(&ticket.0), Err(Refusal::Elsewhere));
        }
    }

    #[test]
    fn a_used_nonce_is_forgotten_only_once_its_ticket_has_expired() {
        let (mut signer, mut gate, time) = pair();
        let ticket = signer.issue(&seat());
        assert!(gate.admit(&ticket.0).is_ok());
        assert_eq!(gate.used.len(), 1);
        time.fetch_add(TICKET_LIFETIME_MS, Ordering::Relaxed);
        assert_eq!(gate.admit(&ticket.0), Err(Refusal::Expired));
        assert!(gate.admit(&signer.issue(&seat()).0).is_ok());
        assert_eq!(gate.used.len(), 1);
    }

    #[test]
    fn generated_signers_differ_and_their_nonces_do_not_repeat() {
        let (_, make) = clock();
        let mut first = TicketSigner::generate(make()).unwrap();
        let second = TicketSigner::generate(make()).unwrap();
        assert_ne!(first.key(), second.key());
        let nonce = |ticket: Ticket| {
            let body = &ticket.0[..ticket.0.len() - 64];
            Claims::decode(body).unwrap().nonce
        };
        assert_ne!(nonce(first.issue(&seat())), nonce(first.issue(&seat())));
    }

    #[test]
    fn a_key_that_is_no_public_key_is_refused() {
        let (_, make) = clock();
        // The y coordinate 2 is on no Ed25519 point.
        let mut bad = [0; 32];
        bad[0] = 2;
        assert!(TicketGate::new(&TicketKey(bad), GAME, PLACE, SERVER, make()).is_err());
    }
}
