//! Key pairs of RSA, such as Google gives a developer. No key is kept in the repo: each test
//! makes its own.

use base64::prelude::{Engine, BASE64_STANDARD};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rsa::Pkcs1v15Sign;

/// The start of what a signature of a SHA-1 is of: the hash's name in DER.
const SHA1: [u8; 15] = [
    0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
];

pub struct RsaKey(rsa::PrivateKey);

impl RsaKey {
    /// A new key of 2048 bits.
    pub fn make() -> RsaKey {
        let mut random = rsa::rand_core::UnwrapErr(getrandom::SysRng);
        RsaKey(rsa::PrivateKey::new(&mut random, 2048).unwrap())
    }

    /// The private half in PEM, as a service account's key file has it.
    pub fn pem(&self) -> String {
        let der = self.0.to_pkcs8_der().unwrap();
        let text = BASE64_STANDARD.encode(der.as_bytes());
        let lines: Vec<_> = text
            .as_bytes()
            .chunks(64)
            .map(String::from_utf8_lossy)
            .collect();
        let name = "PRIVATE KEY";
        format!(
            "-----BEGIN {name}-----\n{}\n-----END {name}-----\n",
            lines.join("\n")
        )
    }

    /// The public half in base64, as Play Console shows an app's.
    pub fn public(&self) -> String {
        let der = self.0.to_public_key().to_public_key_der().unwrap();
        BASE64_STANDARD.encode(der.as_bytes())
    }

    /// A signature as Google puts on a purchase, in base64.
    pub fn sign_sha1(&self, text: &[u8]) -> String {
        let hash = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, text);
        let of = [&SHA1[..], hash.as_ref()].concat();
        let signature = self.0.sign(Pkcs1v15Sign::new_unprefixed(), &of).unwrap();
        BASE64_STANDARD.encode(signature)
    }
}
