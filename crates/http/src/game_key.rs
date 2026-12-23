//! The game key: one key pair per game, made once and kept. The client carries the
//! public half; the server side holds the private half, and the coordinator makes its
//! HTTPS certificate from it at startup. A client trusts a coordinator whose
//! certificate holds the game's public key and whose handshake that key signed.

use std::fmt;
use std::path::Path;

use placewright_roles::hex;
use placewright_roles::native::files::{keep_secret, make_folder};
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
        if let Some(key) = GameKey::read(folder)? {
            return Ok((key, false));
        }
        make_folder(folder)?;
        GameKey::generate()?.keep(folder)
    }

    /// The key kept in `folder`, if there is one. The public half is written again, in
    /// case it was lost.
    fn read(folder: &Path) -> Result<Option<GameKey>, String> {
        let private = folder.join(PRIVATE_FILE);
        let cannot = |error: String| format!("cannot read `{}`: {error}", private.display());
        let text = match std::fs::read_to_string(&private) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(cannot(error.to_string())),
        };
        let key = GameKey::from_pem(&text).map_err(cannot)?;
        write_public(folder, key.public())?;
        Ok(Some(key))
    }

    /// Keeps this new key in `folder`. If another start kept one there first, that one
    /// is the game's: returns it and `false`.
    fn keep(self, folder: &Path) -> Result<(GameKey, bool), String> {
        let private = folder.join(PRIVATE_FILE);
        let kept = keep_secret(&private, self.to_pem()?.as_bytes())
            .map_err(|error| format!("cannot write `{}`: {error}", private.display()))?;
        if !kept {
            let key = GameKey::read(folder)?.ok_or_else(|| {
                format!(
                    "cannot read `{}`: it vanished as it was made",
                    private.display()
                )
            })?;
            return Ok((key, false));
        }
        write_public(folder, self.public())?;
        Ok((self, true))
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
        hex::decode(text.trim())
            .filter(|bytes| !bytes.is_empty())
            .map(GamePublicKey)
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
        f.write_str(&hex::encode(&self.0))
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
        assert!(GamePublicKey::from_hex("+f").is_none());
        assert!(GamePublicKey::from_hex(" ").is_none());
    }

    #[test]
    fn a_key_another_start_kept_first_is_the_one_used() {
        let folder =
            std::env::temp_dir().join(format!("placewright-game-key-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (first, made) = GameKey::generate().unwrap().keep(&folder).unwrap();
        assert!(made);
        // The second start looked before the first had kept its key.
        let (second, made) = GameKey::generate().unwrap().keep(&folder).unwrap();
        assert!(!made);
        assert_eq!(second.public(), first.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let private = std::fs::metadata(folder.join(PRIVATE_FILE)).unwrap();
            assert_eq!(private.permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
