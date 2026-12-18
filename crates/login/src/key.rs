//! A guest's key, the proof made with it, and the check of that proof.

use std::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use placewright_roles::{Challenge, GameId, GuestProof, GuestPublicKey, Login, LoginRefusal};
use placewright_transport::Writer;

/// What a guest's signature at login is for. Signed with the game and the challenge,
/// so a signature made for one thing is no good for another: another purpose, another
/// game, another challenge.
pub const LOGIN_PURPOSE: &str = "placewright guest login 1";

/// The bytes of a guest key's seed, which is all of its private half.
pub const SEED_LEN: usize = 32;

/// The message a guest signs: the purpose, the game and the challenge.
pub fn proof_message(purpose: &str, game: GameId, challenge: &Challenge) -> Vec<u8> {
    let mut out = Writer::new();
    out.str(purpose);
    out.u64(game.0);
    for byte in challenge.0 {
        out.u8(byte);
    }
    out.into_bytes()
}

/// Checks a guest's proof of login: that its key is a usable Ed25519 public key and
/// that the signature is that key's, of [`proof_message`] for [`LOGIN_PURPOSE`], the
/// proof's game and its challenge. Whether the challenge was given out, and is still
/// good, is for whoever gave it out.
pub fn verify(proof: &GuestProof) -> Result<(), LoginRefusal> {
    let key = VerifyingKey::from_bytes(&proof.key.0).map_err(|_| LoginRefusal::BadKey)?;
    if key.is_weak() {
        return Err(LoginRefusal::BadKey);
    }
    let message = proof_message(LOGIN_PURPOSE, proof.game, &proof.challenge);
    key.verify_strict(&message, &Signature::from_bytes(&proof.signature))
        .map_err(|_| LoginRefusal::BadSignature)
}

/// Where a client keeps its guest key's seed: a file for a native client, the
/// browser's storage for a page. Nothing else of the key is kept.
pub trait KeyStore {
    /// The seed kept, or `None` if none is. A seed that is there but cannot be read
    /// is an error, never `None`, so that it is not replaced by a new one and the
    /// user it stands for lost.
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String>;

    /// Keeps the seed unless one is kept already, and returns the seed kept: this
    /// one, or the one another run kept first.
    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String>;
}

/// A key store in memory, for tests.
#[derive(Debug, Default)]
pub struct MemoryKeyStore {
    pub seed: Option<[u8; SEED_LEN]>,
}

impl KeyStore for MemoryKeyStore {
    fn load(&mut self) -> Result<Option<[u8; SEED_LEN]>, String> {
        Ok(self.seed)
    }

    fn keep(&mut self, seed: [u8; SEED_LEN]) -> Result<[u8; SEED_LEN], String> {
        Ok(*self.seed.get_or_insert(seed))
    }
}

/// A guest's key pair, made by the client on its first run and kept after. It
/// stands for one user: whoever holds it is that user.
pub struct GuestKey {
    key: SigningKey,
}

impl fmt::Debug for GuestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GuestKey({:?})", self.public())
    }
}

impl GuestKey {
    /// The key made from a seed: the same seed, the same key.
    pub fn from_seed(seed: &[u8; SEED_LEN]) -> GuestKey {
        GuestKey {
            key: SigningKey::from_bytes(seed),
        }
    }

    /// The key kept in `store`, or a new one made from `random` and kept there if
    /// none is. `random` gives fresh bytes from the platform's secure randomness.
    pub fn load_or_make(
        store: &mut dyn KeyStore,
        random: impl FnOnce() -> Result<[u8; SEED_LEN], String>,
    ) -> Result<GuestKey, String> {
        if let Some(seed) = store.load()? {
            return Ok(GuestKey::from_seed(&seed));
        }
        let seed = store.keep(random()?)?;
        Ok(GuestKey::from_seed(&seed))
    }

    /// The public half, which the identity role keeps as the user's credential.
    pub fn public(&self) -> GuestPublicKey {
        GuestPublicKey(self.key.verifying_key().to_bytes())
    }

    /// The proof that this key logs in to `game`, answering `challenge`.
    pub fn prove(&self, game: GameId, challenge: &Challenge) -> GuestProof {
        self.prove_for(LOGIN_PURPOSE, game, challenge)
    }

    /// [`prove`](Self::prove) as a login, for [`placewright_roles::Identity::login`].
    pub fn login(&self, game: GameId, challenge: &Challenge) -> Login {
        Login::Guest(self.prove(game, challenge))
    }

    /// A signature of the challenge for another purpose than login. Only a check that
    /// such a signature is refused needs it today.
    pub fn prove_for(&self, purpose: &str, game: GameId, challenge: &Challenge) -> GuestProof {
        let signature = self.key.sign(&proof_message(purpose, game, challenge));
        GuestProof {
            game,
            key: self.public(),
            challenge: *challenge,
            signature: signature.to_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: GameId = GameId(3);
    const CHALLENGE: Challenge = Challenge([5; 32]);

    #[test]
    fn a_proof_checks_and_anything_changed_in_it_does_not() {
        let key = GuestKey::from_seed(&[1; SEED_LEN]);
        let proof = key.prove(GAME, &CHALLENGE);
        assert_eq!(verify(&proof), Ok(()));
        let other_game = GuestProof {
            game: GameId(4),
            ..proof.clone()
        };
        assert_eq!(verify(&other_game), Err(LoginRefusal::BadSignature));
        let other_challenge = GuestProof {
            challenge: Challenge([6; 32]),
            ..proof.clone()
        };
        assert_eq!(verify(&other_challenge), Err(LoginRefusal::BadSignature));
        let other_purpose = key.prove_for("something else", GAME, &CHALLENGE);
        assert_eq!(verify(&other_purpose), Err(LoginRefusal::BadSignature));
        let other_key = GuestProof {
            key: GuestKey::from_seed(&[2; SEED_LEN]).public(),
            ..proof.clone()
        };
        assert_eq!(verify(&other_key), Err(LoginRefusal::BadSignature));
    }

    #[test]
    fn a_key_that_is_no_key_or_a_weak_one_is_refused_without_a_panic() {
        let proof = GuestKey::from_seed(&[1; SEED_LEN]).prove(GAME, &CHALLENGE);
        // The y coordinate 2 is on no Ed25519 point.
        let mut bad = [0; 32];
        bad[0] = 2;
        for key in [bad, [0; 32], [0xff; 32]] {
            let refused = verify(&GuestProof {
                key: GuestPublicKey(key),
                ..proof.clone()
            });
            assert!(
                matches!(
                    refused,
                    Err(LoginRefusal::BadKey | LoginRefusal::BadSignature)
                ),
                "{refused:?}"
            );
        }
        // The identity point: a weak key, which every signature would fit.
        let mut identity = [0; 32];
        identity[0] = 1;
        let weak = verify(&GuestProof {
            key: GuestPublicKey(identity),
            ..proof.clone()
        });
        assert_eq!(weak, Err(LoginRefusal::BadKey));
        for signature in [[0; 64], [0xff; 64]] {
            let refused = verify(&GuestProof {
                signature,
                ..proof.clone()
            });
            assert_eq!(refused, Err(LoginRefusal::BadSignature));
        }
    }

    #[test]
    fn a_key_is_made_once_and_loaded_after() {
        let mut store = MemoryKeyStore::default();
        let first = GuestKey::load_or_make(&mut store, || Ok([7; SEED_LEN])).unwrap();
        let again = GuestKey::load_or_make(&mut store, || panic!("no new key")).unwrap();
        assert_eq!(first.public(), again.public());
        let failed = GuestKey::load_or_make(&mut MemoryKeyStore::default(), || {
            Err("no randomness".to_owned())
        });
        assert!(failed.is_err());
    }

    #[test]
    fn the_debug_form_shows_no_secret() {
        let key = GuestKey::from_seed(&[1; SEED_LEN]);
        let shown = format!("{key:?}");
        assert!(shown.starts_with("GuestKey(GuestPublicKey("), "{shown}");
    }
}
