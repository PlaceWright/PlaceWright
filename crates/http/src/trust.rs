//! How each end of the coordinator's HTTPS is set up: the client trusts the game key,
//! and the server serves a certificate.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

use crate::{GamePublicKey, KeyPin};

/// The protocol named in the handshake: HTTP/1.1, the one both ends speak.
pub const HTTP1: &[u8] = b"http/1.1";

/// The crypto both ends use: `ring`, as the QUIC transport does.
#[expect(
    deprecated,
    reason = "ring is the provider the spikes proved; post-quantum key exchange is a later choice"
)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Accepts a coordinator whose certificate holds the game's public key, whatever
/// name and dates it carries, and checks the handshake's signature with that key, so
/// only the holder of the game key's private half can answer. Nothing else is
/// trusted.
#[derive(Debug)]
pub struct GameKeyVerifier {
    pin: KeyPin,
    provider: Arc<CryptoProvider>,
}

impl GameKeyVerifier {
    pub fn new(key: GamePublicKey) -> GameKeyVerifier {
        GameKeyVerifier::pinned(KeyPin::Key(key))
    }

    /// Accepts a coordinator whose key is the one pinned: the whole key, or a key
    /// with that fingerprint.
    pub fn pinned(pin: KeyPin) -> GameKeyVerifier {
        GameKeyVerifier {
            pin,
            provider: provider(),
        }
    }
}

impl ServerCertVerifier for GameKeyVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let certificate = webpki::EndEntityCert::try_from(end_entity)
            .map_err(|_| rustls::Error::InvalidCertificate(CertificateError::BadEncoding))?;
        if self
            .pin
            .holds(certificate.subject_public_key_info().as_ref())
        {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(CertificateError::Other(
                rustls::OtherError(Arc::new(NotTheGameKey)),
            )))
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

/// Why a coordinator is refused: its certificate holds another key than the game's.
#[derive(Debug)]
pub struct NotTheGameKey;

impl std::fmt::Display for NotTheGameKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "its certificate does not hold this game's key: it is not this game's server, \
             or the game key given is not the one this server keeps",
        )
    }
}

impl std::error::Error for NotTheGameKey {}

/// A client's TLS set-up that trusts the game key and nothing else.
pub fn client_config(key: GamePublicKey) -> Result<Arc<rustls::ClientConfig>, String> {
    pinned_client_config(KeyPin::Key(key))
}

/// A client's TLS set-up that trusts the key pinned and nothing else.
pub fn pinned_client_config(pin: KeyPin) -> Result<Arc<rustls::ClientConfig>, String> {
    let mut config = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(GameKeyVerifier::pinned(pin)))
        .with_no_client_auth();
    config.alpn_protocols = vec![HTTP1.to_vec()];
    Ok(Arc::new(config))
}

/// The coordinator's TLS set-up, serving `chain` (its certificate first) with `key`.
pub fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ServerConfig>, String> {
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|error| format!("cannot serve that certificate: {error}"))?;
    config.alpn_protocols = vec![HTTP1.to_vec()];
    Ok(Arc::new(config))
}

/// Reads a certificate chain and its private key from PEM files, as a public
/// authority gives them.
pub fn read_certificate_files(
    certificate: &str,
    key: &str,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    use rustls::pki_types::pem::PemObject;
    let bytes = std::fs::read(certificate)
        .map_err(|error| format!("cannot read `{certificate}`: {error}"))?;
    let chain = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot read `{certificate}`: {error}"))?;
    if chain.is_empty() {
        return Err(format!("`{certificate}` holds no certificate"));
    }
    let bytes = std::fs::read(key).map_err(|error| format!("cannot read `{key}`: {error}"))?;
    let key = PrivateKeyDer::from_pem_slice(&bytes)
        .map_err(|error| format!("cannot read the private key in `{key}`: {error}"))?;
    Ok((chain, key))
}
