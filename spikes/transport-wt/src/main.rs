//! Spike: the same echo test as `spikes/transport`, on the `wtransport` crate.
//! We own the quinn endpoint; a browser (ALPN `h3`) is handed to wtransport and a
//! native client (our own ALPN) stays on plain QUIC. Streams and datagrams are echoed.
//! Throwaway code.
//!
//!   transport-wt server       listen on 127.0.0.1:4434, write cert.der and cert-hash.json
//!   transport-wt client       plain QUIC native client (our ALPN)
//!   transport-wt client-wt    native client speaking WebTransport through wtransport

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;

use anyhow::Context;
use quinn::crypto::rustls::{HandshakeData, QuicClientConfig, QuicServerConfig};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::AsyncReadExt;
use wtransport::endpoint::IncomingSessionFuture;
use wtransport::tls::{self_signed::SelfSignedIdentityBuilder, Sha256Digest};

const NATIVE_ALPN: &[u8] = b"pw-spike";
const ADDR: &str = "127.0.0.1:4434";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("server") => server().await,
        Some("client") => client().await,
        Some("client-wt") => client_wt().await,
        _ => anyhow::bail!("usage: transport-wt server|client|client-wt"),
    }
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

async fn server() -> anyhow::Result<()> {
    // ECDSA P-256, valid 10 days: what browsers need for serverCertificateHashes.
    let identity = SelfSignedIdentityBuilder::new()
        .subject_alt_names(["localhost", "127.0.0.1"])
        .from_now_utc()
        .validity_days(10)
        .build()?;
    let cert = &identity.certificate_chain().as_slice()[0];
    let cert_der = CertificateDer::from(cert.der().to_vec());
    let key_der =
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.private_key().secret_der().to_vec()));
    std::fs::write("cert.der", &cert_der)?;
    std::fs::write("cert-hash.json", format!("{:?}", cert.hash().as_ref()))?;

    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)?;
    tls.alpn_protocols = vec![wtransport::tls::WEBTRANSPORT_ALPN.to_vec(), NATIVE_ALPN.to_vec()];
    let config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));

    let endpoint = quinn::Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(config),
        UdpSocket::bind(ADDR.parse::<SocketAddr>()?)?,
        quinn::default_runtime().context("no runtime")?,
    )?;
    println!("listening on {ADDR}");

    while let Some(incoming) = endpoint.accept().await {
        tokio::spawn(async move {
            if let Err(e) = serve(incoming).await {
                println!("connection ended: {e:#}");
            }
        });
    }
    Ok(())
}

async fn serve(incoming: quinn::Incoming) -> anyhow::Result<()> {
    // The ALPN is known before the handshake finishes, so the choice is made on
    // the `Connecting`, which wtransport accepts as-is.
    let mut connecting = incoming.accept()?;
    let alpn = connecting
        .handshake_data()
        .await?
        .downcast::<HandshakeData>()
        .ok()
        .and_then(|d| d.protocol)
        .unwrap_or_default();

    if alpn == NATIVE_ALPN {
        let conn = connecting.await?;
        println!("native QUIC client connected");
        loop {
            tokio::select! {
                stream = conn.accept_bi() => {
                    let (mut send, mut recv) = stream?;
                    let msg = recv.read_to_end(64 * 1024).await?;
                    println!("native: echoing stream {:?}", String::from_utf8_lossy(&msg));
                    send.write_all(&msg).await?;
                    send.finish()?;
                }
                dgram = conn.read_datagram() => {
                    let dgram = dgram?;
                    println!("native: echoing datagram {:?}", String::from_utf8_lossy(&dgram));
                    conn.send_datagram(dgram)?;
                }
            }
        }
    } else {
        let request = IncomingSessionFuture::with_quic_connecting(connecting).await?;
        let session = request.accept().await?;
        println!("WebTransport client connected");
        loop {
            tokio::select! {
                stream = session.accept_bi() => {
                    let (mut send, mut recv) = stream?;
                    let mut msg = Vec::new();
                    recv.read_to_end(&mut msg).await?;
                    println!("webtransport: echoing stream {:?}", String::from_utf8_lossy(&msg));
                    send.write_all(&msg).await?;
                    send.finish().await?;
                }
                dgram = session.receive_datagram() => {
                    let dgram = dgram?;
                    println!("webtransport: echoing datagram {:?}", String::from_utf8_lossy(&dgram));
                    session.send_datagram(&*dgram)?;
                }
            }
        }
    }
}

/// Plain QUIC, no WebTransport: quinn only.
async fn client() -> anyhow::Result<()> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(std::fs::read("cert.der").context("run the server first")?))?;
    let mut tls = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![NATIVE_ALPN.to_vec()];

    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse()?)?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?)));
    let conn = endpoint.connect(ADDR.parse()?, "localhost")?.await?;

    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_all(b"hello from the native client").await?;
    send.finish()?;
    let echo = recv.read_to_end(64 * 1024).await?;
    println!("native client got stream echo: {:?}", String::from_utf8_lossy(&echo));

    conn.send_datagram("datagram from the native client".into())?;
    let dgram = tokio::time::timeout(std::time::Duration::from_secs(3), conn.read_datagram()).await??;
    println!("native client got datagram echo: {:?}", String::from_utf8_lossy(&dgram));

    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok(())
}

/// The same test with the native client speaking WebTransport, as a browser does.
async fn client_wt() -> anyhow::Result<()> {
    let der = std::fs::read("cert.der").context("run the server first")?;
    let hash: Sha256Digest = wtransport::tls::Certificate::from_der(der)?.hash();
    let config = wtransport::ClientConfig::builder()
        .with_bind_address("127.0.0.1:0".parse()?)
        .with_server_certificate_hashes([hash])
        .build();
    let conn = wtransport::Endpoint::client(config)?
        .connect(format!("https://{ADDR}/"))
        .await?;

    let (mut send, mut recv) = conn.open_bi().await?.await?;
    send.write_all(b"hello from the native WebTransport client").await?;
    send.finish().await?;
    let mut echo = Vec::new();
    recv.read_to_end(&mut echo).await?;
    println!("native WT client got stream echo: {:?}", String::from_utf8_lossy(&echo));

    conn.send_datagram(b"datagram from the native WebTransport client")?;
    let dgram = tokio::time::timeout(std::time::Duration::from_secs(3), conn.receive_datagram()).await??;
    println!("native WT client got datagram echo: {:?}", String::from_utf8_lossy(&dgram));
    println!("max datagram payload: {:?} (raw QUIC: {:?})", conn.max_datagram_size(), conn.quic_connection().max_datagram_size());
    conn.close(0u32.into(), b"done");
    Ok(())
}
