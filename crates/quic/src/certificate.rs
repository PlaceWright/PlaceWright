//! The server's certificate and how a client decides to trust it.
//!
//! A server makes a self-signed certificate at startup and publishes its SHA-256 hash
//! in its address. A client accepts exactly the certificate with that hash: the name in
//! it and its dates are not checked, and the handshake's signature still proves the
//! server holds the certificate's key. Nothing is trusted without a hash.
//!
//! The certificate is an ECDSA P-256 key valid for [`CERTIFICATE_DAYS`] days, which is
//! what a browser asks of a certificate it is given by hash, so the same one can serve
//! WebTransport.

use std::fmt;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

/// How long a certificate made at startup is valid. A browser accepts a certificate by
/// hash only if it is valid for less than 14 days.
pub const CERTIFICATE_DAYS: i64 = 10;

/// The SHA-256 hash of a certificate, as DER.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CertificateHash(pub [u8; 32]);

impl CertificateHash {
    /// The hash of a certificate's bytes.
    pub fn of(der: &[u8]) -> CertificateHash {
        let digest = ring::digest::digest(&ring::digest::SHA256, der);
        let mut hash = [0; 32];
        hash.copy_from_slice(digest.as_ref());
        CertificateHash(hash)
    }

    /// Reads 64 hexadecimal digits, in either case.
    pub fn from_hex(text: &str) -> Option<CertificateHash> {
        if text.len() != 64 || !text.is_ascii() {
            return None;
        }
        let mut hash = [0; 32];
        for (byte, pair) in hash.iter_mut().zip(text.as_bytes().chunks(2)) {
            let pair = std::str::from_utf8(pair).ok()?;
            *byte = u8::from_str_radix(pair, 16).ok()?;
        }
        Some(CertificateHash(hash))
    }
}

impl fmt::Display for CertificateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for CertificateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertificateHash({self})")
    }
}

/// A server's certificate and its private key.
pub struct ServerIdentity {
    certificate: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

impl ServerIdentity {
    /// Makes a self-signed certificate, valid from an hour ago (for clocks a little
    /// behind) for [`CERTIFICATE_DAYS`] days.
    pub fn generate() -> Result<ServerIdentity, String> {
        let names = vec!["localhost".to_owned()];
        let mut params = rcgen::CertificateParams::new(names).map_err(|e| e.to_string())?;
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::hours(1);
        params.not_after = now + time::Duration::days(CERTIFICATE_DAYS);
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| e.to_string())?;
        let certificate = params.self_signed(&key).map_err(|e| e.to_string())?;
        Ok(ServerIdentity {
            certificate: certificate.der().clone(),
            key: PrivatePkcs8KeyDer::from(key.serialize_der()),
        })
    }

    /// The certificate's hash, which a client's address carries.
    pub fn hash(&self) -> CertificateHash {
        CertificateHash::of(&self.certificate)
    }

    pub(crate) fn certificate(&self) -> CertificateDer<'static> {
        self.certificate.clone()
    }

    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}

/// The crypto every endpoint uses: `ring`, as the spikes did. `rustls` marks it
/// deprecated because `ring` has no post-quantum key exchange; that needs `aws-lc-rs`,
/// which brings a C build of its own.
#[expect(
    deprecated,
    reason = "ring is the provider the spikes proved; post-quantum key exchange is a later choice"
)]
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Accepts the one certificate whose hash it holds, and checks the handshake's
/// signature with that certificate's key.
#[derive(Debug)]
pub(crate) struct PinnedCertificate {
    pub hash: CertificateHash,
    pub provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if CertificateHash::of(end_entity) == self.hash {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
