//! A join code: what a player hosting a game on the local network shows a friend, so
//! the friend's client finds the host's coordinator and trusts it.
//!
//! A code is the coordinator's address and the fingerprint of the key it serves
//! HTTPS with, `192.168.1.20:51234/k3vq-9xme-2hdp-7wta`. The fingerprint is the first
//! 80 bits of the SHA-256 of the key's `SubjectPublicKeyInfo`, in Crockford's base
//! 32. A client given a code accepts only a coordinator whose certificate holds a key
//! with that fingerprint and whose handshake that key signed: finding another key
//! with the same fingerprint takes about 2^80 tries.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::{CoordinatorUrl, GamePublicKey};

/// How many bytes of the key's hash a fingerprint keeps.
pub const FINGERPRINT_LEN: usize = 10;

/// Crockford's base 32, in lower case: no `i`, `l`, `o` or `u`.
const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// The first [`FINGERPRINT_LEN`] bytes of the SHA-256 of a key's
/// `SubjectPublicKeyInfo`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyFingerprint(pub [u8; FINGERPRINT_LEN]);

impl KeyFingerprint {
    /// The fingerprint of a key's `SubjectPublicKeyInfo`, as DER.
    pub fn of(public_key_info: &[u8]) -> KeyFingerprint {
        let hash = Sha256::digest(public_key_info);
        let mut bytes = [0; FINGERPRINT_LEN];
        bytes.copy_from_slice(&hash[..FINGERPRINT_LEN]);
        KeyFingerprint(bytes)
    }

    /// Reads a fingerprint as it is written, in either case, with or without its
    /// hyphens; `i` and `l` are read as `1` and `o` as `0`, as people mistype them.
    pub fn parse(text: &str) -> Option<KeyFingerprint> {
        let mut bits = 0u128;
        let mut count = 0;
        for c in text.chars().filter(|&c| c != '-') {
            let c = match c.to_ascii_lowercase() {
                'i' | 'l' => '1',
                'o' => '0',
                c => c,
            };
            let digit = DIGITS.iter().position(|&d| char::from(d) == c)?;
            bits = (bits << 5) | digit as u128;
            count += 1;
        }
        if count != FINGERPRINT_LEN * 8 / 5 {
            return None;
        }
        let bytes = bits.to_be_bytes();
        let mut out = [0; FINGERPRINT_LEN];
        out.copy_from_slice(&bytes[16 - FINGERPRINT_LEN..]);
        Some(KeyFingerprint(out))
    }
}

impl fmt::Display for KeyFingerprint {
    /// Sixteen digits in four groups: `k3vq-9xme-2hdp-7wta`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = [0u8; 16];
        bytes[16 - FINGERPRINT_LEN..].copy_from_slice(&self.0);
        let bits = u128::from_be_bytes(bytes);
        let digits = FINGERPRINT_LEN * 8 / 5;
        for at in 0..digits {
            if at > 0 && at % 4 == 0 {
                f.write_str("-")?;
            }
            let digit = (bits >> (5 * (digits - 1 - at))) & 31;
            write!(f, "{}", char::from(DIGITS[digit as usize]))?;
        }
        Ok(())
    }
}

impl GamePublicKey {
    pub fn fingerprint(&self) -> KeyFingerprint {
        KeyFingerprint::of(&self.0)
    }
}

/// What a client trusts a coordinator by: the whole key, as a game's client carries
/// it, or a key's fingerprint, as a join code carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyPin {
    Key(GamePublicKey),
    Fingerprint(KeyFingerprint),
}

impl KeyPin {
    /// Whether a certificate's `SubjectPublicKeyInfo` is the key pinned.
    pub fn holds(&self, public_key_info: &[u8]) -> bool {
        match self {
            KeyPin::Key(key) => key.0 == public_key_info,
            KeyPin::Fingerprint(fingerprint) => KeyFingerprint::of(public_key_info) == *fingerprint,
        }
    }
}

impl From<GamePublicKey> for KeyPin {
    fn from(key: GamePublicKey) -> KeyPin {
        KeyPin::Key(key)
    }
}

/// A coordinator's address and its key's fingerprint, as a host shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinCode {
    pub url: CoordinatorUrl,
    pub fingerprint: KeyFingerprint,
}

impl JoinCode {
    /// Reads a code: an address with its port, a `/`, and a fingerprint. Spaces
    /// round it are ignored.
    pub fn parse(text: &str) -> Result<JoinCode, String> {
        let text = text.trim();
        let wrong = || {
            format!(
                "`{text}` is not a join code: a code is an address, its port, a `/` and \
                 sixteen letters and digits, as the host's game shows it"
            )
        };
        let (address, fingerprint) = text.rsplit_once('/').ok_or_else(wrong)?;
        let fingerprint = KeyFingerprint::parse(fingerprint).ok_or_else(wrong)?;
        let url = CoordinatorUrl::parse(&format!("https://{address}")).map_err(|_| wrong())?;
        if !address.contains("]:") && address.matches(':').count() != 1 {
            return Err(wrong());
        }
        Ok(JoinCode { url, fingerprint })
    }
}

impl fmt::Display for JoinCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.url.authority(), self.fingerprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameKey;

    #[test]
    fn a_code_reads_back_and_pins_only_its_key() {
        let key = GameKey::generate().unwrap();
        let fingerprint = key.public().fingerprint();
        let code = JoinCode {
            url: CoordinatorUrl::parse("https://192.168.1.20:51234").unwrap(),
            fingerprint,
        };
        let text = code.to_string();
        assert!(text.starts_with("192.168.1.20:51234/"), "{text}");
        assert_eq!(text.len(), "192.168.1.20:51234/".len() + 19);
        assert_eq!(JoinCode::parse(&text), Ok(code.clone()));
        assert_eq!(
            JoinCode::parse(&format!(" {} ", text.to_uppercase())),
            Ok(code)
        );
        let pin = KeyPin::Fingerprint(fingerprint);
        assert!(pin.holds(&key.public().0));
        assert!(!pin.holds(&GameKey::generate().unwrap().public().0));
        for wrong in [
            "192.168.1.20:51234",
            "192.168.1.20/abcd-efgh-jkmn-pqrs",
            "192.168.1.20:51234/abcd-efgh-jkmn",
            "192.168.1.20:51234/abcd-efgh-jkmn-pqru",
            "https://192.168.1.20:51234/abcd-efgh-jkmn-pqrs",
        ] {
            assert!(JoinCode::parse(wrong).is_err(), "{wrong}");
        }
        let six = JoinCode::parse("[::1]:4000/abcd-efgh-jkmn-pqrs").unwrap();
        assert_eq!(six.to_string(), "[::1]:4000/abcd-efgh-jkmn-pqrs");
    }
}
