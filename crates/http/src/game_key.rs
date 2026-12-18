//! The game key: one key pair per game, made once and kept. The client carries the
//! public half; the server side holds the private half, and the coordinator makes its
//! HTTPS certificate from it at startup. A client trusts a coordinator whose
//! certificate holds the game's public key and whose handshake that key signed.

use std::fmt;
use std::path::{Path, PathBuf};

use rcgen::PublicKeyData;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// The file of a game key's private half, PKCS#8 in PEM, in the folder it is kept in.
pub const PRIVATE_FILE: &str = "game-key.pem";
/// The file of its public half: the hex of the public key, a line.
pub const PUBLIC_FILE: &str = "game-key.pub";

/// The name the coordinator's certificate is made out to. A client does not check
/// it: it checks the key.
const CERTIFICATE_NAME: &str = "placewright-coordinator";

/// The private half of a game key: an ECDSA P-256 key.
pub struct GameKey {
    pkcs8: PrivatePkcs8KeyDer<'static>,
    public: GamePublicKey,
}

/// The public half of a game key: its `SubjectPublicKeyInfo`, as DER. Written as hex.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GamePublicKey(pub Vec<u8>);

impl GameKey {
    /// Makes a new key from the operating system's randomness.
    pub fn generate() -> Result<GameKey, String> {
        let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|error| format!("cannot make a game key: {error}"))?;
        Ok(GameKey::from_pair(&pair))
    }

    fn from_pair(pair: &rcgen::KeyPair) -> GameKey {
        GameKey {
            pkcs8: PrivatePkcs8KeyDer::from(pair.serialize_der()),
            public: GamePublicKey(pair.subject_public_key_info()),
        }
    }

    fn pair(&self) -> Result<rcgen::KeyPair, String> {
        rcgen::KeyPair::try_from(&self.pkcs8).map_err(|error| format!("a bad game key: {error}"))
    }

    /// Reads a private half written as PEM.
    pub fn from_pem(text: &str) -> Result<GameKey, String> {
        let key = PrivatePkcs8KeyDer::from_pem_slice(text.as_bytes())
            .map_err(|error| format!("not a PKCS#8 key in PEM: {error}"))?;
        let pair = rcgen::KeyPair::try_from(&key).map_err(|error| error.to_string())?;
        Ok(GameKey::from_pair(&pair))
    }

    /// The private half as PEM.
    pub fn to_pem(&self) -> Result<String, String> {
        Ok(self.pair()?.serialize_pem())
    }

    pub fn public(&self) -> &GamePublicKey {
        &self.public
    }

    /// Reads the key kept in `folder`, or makes one and keeps it there if there is
    /// none: the private half in [`PRIVATE_FILE`] and the public half in
    /// [`PUBLIC_FILE`]. Returns the key and whether it was made now.
    pub fn load_or_make(folder: &Path) -> Result<(GameKey, bool), String> {
        let private = folder.join(PRIVATE_FILE);
        let shown = |path: &PathBuf| path.display().to_string();
        match std::fs::read_to_string(&private) {
            Ok(text) => {
                let key = GameKey::from_pem(&text)
                    .map_err(|error| format!("cannot read `{}`: {error}", shown(&private)))?;
                // The public half is written again, in case it was lost.
                write_public(folder, key.public())?;
                return Ok((key, false));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot read `{}`: {error}", shown(&private))),
        }
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))?;
        let key = GameKey::generate()?;
        let pem = key.to_pem()?;
        // `create_new`, so two starts at once cannot each keep a different key.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&private)
            .map_err(|error| format!("cannot write `{}`: {error}", shown(&private)))?;
        std::io::Write::write_all(&mut file, pem.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("cannot write `{}`: {error}", shown(&private)))?;
        write_public(folder, key.public())?;
        Ok((key, true))
    }

    /// A certificate for the coordinator, signed by the game key itself and holding
    /// it, with the key to serve it with. Made at every start; a client checks the
    /// key in it, not its name or dates.
    pub fn certificate(&self) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>), String> {
        let pair = self.pair()?;
        let params = rcgen::CertificateParams::new(vec![CERTIFICATE_NAME.to_owned()])
            .map_err(|error| error.to_string())?;
        let certificate = params
            .self_signed(&pair)
            .map_err(|error| format!("cannot make the coordinator's certificate: {error}"))?;
        Ok((
            certificate.der().clone(),
            PrivateKeyDer::Pkcs8(self.pkcs8.clone_key()),
        ))
    }
}

fn write_public(folder: &Path, public: &GamePublicKey) -> Result<(), String> {
    let path = folder.join(PUBLIC_FILE);
    std::fs::write(&path, format!("{public}\n"))
        .map_err(|error| format!("cannot write `{}`: {error}", path.display()))
}

impl GamePublicKey {
    /// Reads the hex of a public key, in either case, with spaces round it allowed.
    pub fn from_hex(text: &str) -> Option<GamePublicKey> {
        let text = text.trim();
        if text.is_empty() || !text.len().is_multiple_of(2) || !text.is_ascii() {
            return None;
        }
        let bytes = text
            .as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
            .collect::<Option<Vec<u8>>>()?;
        Some(GamePublicKey(bytes))
    }

    /// Reads a public key given on a command line: its hex, or a file holding it.
    pub fn from_argument(text: &str) -> Result<GamePublicKey, String> {
        if let Some(key) = GamePublicKey::from_hex(text) {
            return Ok(key);
        }
        let contents = std::fs::read_to_string(text).map_err(|error| {
            format!("`{text}` is neither the hex of a game key nor a file to read: {error}")
        })?;
        GamePublicKey::from_hex(&contents)
            .ok_or_else(|| format!("`{text}` does not hold the hex of a game key"))
    }
}

impl fmt::Display for GamePublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for GamePublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GamePublicKey({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_back_from_its_pem_and_its_hex() {
        let key = GameKey::generate().unwrap();
        let again = GameKey::from_pem(&key.to_pem().unwrap()).unwrap();
        assert_eq!(again.public(), key.public());
        let hex = key.public().to_string();
        assert_eq!(GamePublicKey::from_hex(&hex).as_ref(), Some(key.public()));
        assert_eq!(
            GamePublicKey::from_hex(&format!(" {} \n", hex.to_uppercase())).as_ref(),
            Some(key.public())
        );
        assert!(GamePublicKey::from_hex("abc").is_none());
        assert!(GamePublicKey::from_hex("zz").is_none());
    }
}
