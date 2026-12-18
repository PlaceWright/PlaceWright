//! COPY of `spikes/transport` with a datagram echo added, on port 4435.
//! Spike: one quinn endpoint that serves a browser over WebTransport and a native
//! client over plain QUIC, told apart by ALPN. Throwaway code.
//!
//!   transport server          listen on 127.0.0.1:4435, write cert.der and cert-hash.json
//!   transport client          connect natively, send a message, print the echo

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;

use anyhow::Context;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use web_transport_quinn::crypto;

const NATIVE_ALPN: &[u8] = b"pw-spike";
const ADDR: &str = "127.0.0.1:4435";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("server") => server().await,
        Some("client") => client().await,
        _ => anyhow::bail!("usage: transport server|client"),
    }
}

async fn server() -> anyhow::Result<()> {
    // Browsers accept a self-signed certificate by hash only if it is ECDSA P-256
    // and valid for less than 14 days.
    let mut params = rcgen::CertificateParams::new(vec!["localhost".into(), "127.0.0.1".into()])?;
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::hours(1);
    params.not_after = now + time::Duration::days(10);
    let key = rcgen::KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    let cert_der: CertificateDer<'static> = cert.der().clone();
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));

    let hash: Vec<u8> = Sha256::digest(&cert_der).to_vec();
    std::fs::write("cert.der", &cert_der)?;
    std::fs::write("cert-hash.json", format!("{hash:?}"))?;

    let mut tls = rustls::ServerConfig::builder_with_provider(crypto::default_provider()?)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)?;
    tls.alpn_protocols = vec![web_transport_quinn::ALPN.as_bytes().to_vec(), NATIVE_ALPN.to_vec()];
    let tls: crypto::QuicServerConfig = tls.try_into()?;
    let config = crypto::server_config(Arc::new(tls))?;

    let endpoint = quinn::Endpoint::new(
        crypto::endpoint_config()?,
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
    let conn = incoming.await?;
    let alpn = conn
        .handshake_data()
        .and_then(|d| d.downcast::<crypto::HandshakeData>().ok())
        .and_then(|d| d.protocol)
        .unwrap_or_default();

    if alpn == NATIVE_ALPN {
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
        let request = web_transport_quinn::Request::accept(conn).await?;
        let session = request.ok().await?;
        println!("WebTransport client connected");
        loop {
            tokio::select! {
                stream = session.accept_bi() => {
                    let (mut send, mut recv) = stream?;
                    let msg = recv.read_to_end(64 * 1024).await?;
                    println!("webtransport: echoing stream {:?}", String::from_utf8_lossy(&msg));
                    send.write_all(&msg).await?;
                    send.finish()?;
                }
                dgram = session.read_datagram() => {
                    let dgram = dgram?;
                    println!("webtransport: echoing datagram {:?}", String::from_utf8_lossy(&dgram));
                    session.send_datagram(dgram)?;
                }
            }
        }
    }
}

async fn client() -> anyhow::Result<()> {
    // The native client trusts exactly the server's certificate.
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(std::fs::read("cert.der").context("run the server first")?))?;

    let mut tls = rustls::ClientConfig::builder_with_provider(crypto::default_provider()?)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![NATIVE_ALPN.to_vec()];
    let tls: crypto::QuicClientConfig = tls.try_into()?;

    let endpoint = quinn::Endpoint::new(
        crypto::endpoint_config()?,
        None,
        UdpSocket::bind("127.0.0.1:0".parse::<SocketAddr>()?)?,
        quinn::default_runtime().context("no runtime")?,
    )?;
    let conn = endpoint
        .connect_with(quinn::ClientConfig::new(Arc::new(tls)), ADDR.parse()?, "localhost")?
        .await?;

    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_all(b"hello from the native client").await?;
    send.finish()?;
    let echo = recv.read_to_end(64 * 1024).await?;
    println!("native client got echo: {:?}", String::from_utf8_lossy(&echo));
    conn.send_datagram("datagram from the native client".into())?;
    let dgram = tokio::time::timeout(std::time::Duration::from_secs(3), conn.read_datagram()).await??;
    println!("native client got datagram echo: {:?}", String::from_utf8_lossy(&dgram));
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok(())
}
