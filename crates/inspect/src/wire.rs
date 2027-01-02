//! The inspector between the processes of a game that several windows play.
//!
//! The servers' process listens on this computer alone, and tells where and with which secret
//! in a file that only its user may read. Whoever connects says the secret first; one that
//! does not is not answered. Then each side sends messages of JSON, each after its length.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::hub::{Hub, Link};
use crate::say::ToHub;

/// What is said before the secret. It is in no program of a built game: see
/// `crates/inspect/tests/all/apart.rs`.
const MAGIC: &str = include_str!("magic.txt");

/// How long one that connects may take to say the secret.
const GREETS_IN: Duration = Duration::from_secs(5);

/// The longest message that is taken.
const LONGEST: u32 = 64 << 20;

/// Where the servers of a game can be joined and looked at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meeting {
    /// The code a player joins with.
    pub join: String,
    pub inspector: SocketAddr,
    pub secret: String,
}

impl Meeting {
    /// Writes it whole where nobody else can read it.
    pub fn write(&self, file: &Path) -> Result<(), String> {
        let text = serde_json::to_vec(self).map_err(|why| why.to_string())?;
        let beside = file.with_extension("part");
        placewright_native::files::write_secret(&beside, &text)
            .and_then(|()| std::fs::rename(&beside, file))
            .map_err(|why| format!("cannot write `{}`: {why}", file.display()))
    }

    pub fn read(file: &Path) -> Result<Meeting, String> {
        let text = placewright_native::files::read_text(file)?;
        serde_json::from_str(&text).map_err(|why| format!("`{}`: {why}", file.display()))
    }
}

fn send(to: &mut TcpStream, what: &impl Serialize) -> io::Result<()> {
    let mut bytes = vec![0; 4];
    serde_json::to_writer(&mut bytes, what)?;
    let length = u32::try_from(bytes.len() - 4).unwrap_or(u32::MAX);
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    to.write_all(&bytes)
}

fn receive<T: DeserializeOwned>(from: &mut TcpStream) -> io::Result<T> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length as usize];
    from.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Listens for windows, until this process ends. Gives where, and the secret.
pub fn listen(hub: &Hub) -> Result<(SocketAddr, String), String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|why| format!("no secret can be made: {why}"))?;
    let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let fails = |why: io::Error| format!("the inspector cannot listen: {why}");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(fails)?;
    let address = listener.local_addr().map_err(fails)?;
    let (hub, greeting) = (hub.clone(), format!("{MAGIC}{secret}"));
    beside("inspector", move || {
        for stream in listener.incoming().flatten() {
            let (hub, greeting) = (hub.clone(), greeting.clone());
            // One that cannot be served is gone.
            let _ = beside("inspector", move || {
                let _ = serve(stream, &hub, greeting.as_bytes());
            });
        }
    })?;
    Ok((address, secret))
}

fn beside(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let thread = std::thread::Builder::new().name(name.to_owned());
    let started = thread.spawn(work).map(drop);
    started.map_err(|why| format!("the inspector's thread cannot be started: {why}"))
}

/// Whether two texts are the same, in a time that does not tell how far they are.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

fn serve(mut stream: TcpStream, hub: &Hub, greeting: &[u8]) -> io::Result<()> {
    stream.set_read_timeout(Some(GREETS_IN))?;
    let mut said = vec![0; greeting.len()];
    stream.read_exact(&mut said)?;
    if !same(&said, greeting) {
        return Ok(());
    }
    let ToHub::Player(player) = receive(&mut stream)? else {
        return Ok(());
    };
    stream.set_read_timeout(None)?;
    stream.set_nodelay(true)?;
    let Link {
        send: to_hub,
        from: to_window,
    } = hub.link(player);
    let mut out = stream.try_clone()?;
    beside("inspector", move || {
        while let Ok(said) = to_window.recv() {
            if send(&mut out, &said).is_err() {
                break;
            }
        }
        let _ = out.shutdown(std::net::Shutdown::Both);
    })
    .map_err(io::Error::other)?;
    while let Ok(said) = receive(&mut stream) {
        to_hub(said);
    }
    Ok(())
}

/// A window's end of the inspector in another process.
pub fn connect(meeting: &Meeting, player: u32) -> Result<Link, String> {
    let fails = |why: io::Error| format!("the inspector cannot be reached: {why}");
    let mut stream = TcpStream::connect(meeting.inspector).map_err(fails)?;
    stream.set_nodelay(true).map_err(fails)?;
    let greeting = format!("{MAGIC}{}", meeting.secret);
    stream.write_all(greeting.as_bytes()).map_err(fails)?;
    send(&mut stream, &ToHub::Player(player)).map_err(fails)?;
    let mut incoming = stream.try_clone().map_err(fails)?;
    let (heard, from) = mpsc::channel();
    beside("inspector", move || {
        while let Ok(said) = receive(&mut incoming) {
            if heard.send(said).is_err() {
                break;
            }
        }
    })?;
    // It is written on a thread of its own, so that no frame waits for the other process.
    let (to_hub, said) = mpsc::channel::<ToHub>();
    beside("inspector", move || {
        while let Ok(said) = said.recv() {
            if send(&mut stream, &said).is_err() {
                break;
            }
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
    })?;
    Ok(Link {
        send: Rc::new(move |said| {
            let _ = to_hub.send(said);
        }),
        from,
    })
}
