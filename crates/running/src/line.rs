//! The way between the editor and the game it plays: messages of bytes, each after its length,
//! over a connection on this computer.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

use placewright_native::files;
use serde::{Deserialize, Serialize};

/// What is said before the secret.
const MAGIC: &str = "placewright-running-1";

/// How long one that connects may take to say the secret.
const GREETS_IN: Duration = Duration::from_secs(5);

/// The longest message that is taken.
const LONGEST: u32 = 64 << 20;

/// Where the editor listens, as its file says.
#[derive(Serialize, Deserialize)]
struct Found {
    address: SocketAddr,
    secret: String,
}

/// One end of a connection. Dropping it ends that.
pub struct Line {
    out: Option<Sender<Vec<u8>>>,
    heard: Receiver<Vec<u8>>,
    stream: Option<TcpStream>,
}

impl Line {
    /// Connects to the editor that wrote this file.
    pub fn connect(file: &Path) -> Result<Line, String> {
        let fails = |why: String| format!("the editor cannot be reached: {why}");
        let text = files::read_text(file)?;
        let found: Found = serde_json::from_str(&text).map_err(|why| fails(why.to_string()))?;
        let connect = || {
            let mut stream = TcpStream::connect(found.address)?;
            stream.write_all(format!("{MAGIC}{}", found.secret).as_bytes())?;
            Line::over(stream)
        };
        connect().map_err(|why: io::Error| fails(why.to_string()))
    }

    fn over(stream: TcpStream) -> io::Result<Line> {
        stream.set_nodelay(true)?;
        let (mut from, mut to) = (stream.try_clone()?, stream.try_clone()?);
        let (out, sends) = mpsc::channel::<Vec<u8>>();
        let (hears, heard) = mpsc::channel();
        beside(move || {
            while let Ok(bytes) = sends.recv() {
                let length = (bytes.len() as u32).to_le_bytes();
                if to.write_all(&length).is_err() || to.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = to.shutdown(Shutdown::Both);
        })?;
        beside(move || {
            while let Ok(bytes) = receive(&mut from) {
                if hears.send(bytes).is_err() {
                    break;
                }
            }
            let _ = from.shutdown(Shutdown::Both);
        })?;
        Ok(Line {
            out: Some(out),
            heard,
            stream: Some(stream),
        })
    }

    /// Two ends of one line within a program, for a test.
    pub fn pair() -> (Line, Line) {
        let ((one, to_two), (two, to_one)) = (mpsc::channel(), mpsc::channel());
        let end = |out, heard| Line {
            out: Some(out),
            heard,
            stream: None,
        };
        (end(one, to_one), end(two, to_two))
    }

    pub(crate) fn send(&self, bytes: Vec<u8>) {
        if let Some(out) = &self.out {
            // One that is gone is found to be as it is next heard.
            let _ = out.send(bytes);
        }
    }

    /// What has come, if anything has. An error once the other end is gone.
    pub(crate) fn hear(&self) -> Result<Option<Vec<u8>>, ()> {
        match self.heard.try_recv() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.out = None;
        if let Some(stream) = &self.stream {
            let _ = stream.shutdown(Shutdown::Read);
        }
    }
}

fn beside(work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let thread = std::thread::Builder::new().name("running game".to_owned());
    thread.spawn(work).map(drop)
}

fn receive(from: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length as usize];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The editor's end, which games connect to: each time the game is started again, another.
pub struct Listens {
    lines: Receiver<Line>,
    address: SocketAddr,
    over: Arc<AtomicBool>,
}

impl Listens {
    /// Listens, and writes where to this file, which is not to be there yet.
    pub fn open(file: &Path) -> Result<Listens, String> {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|why| format!("no secret can be made: {why}"))?;
        let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let fails = |why: io::Error| format!("the editor cannot listen for the game: {why}");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(fails)?;
        let address = listener.local_addr().map_err(fails)?;
        let greeting = format!("{MAGIC}{secret}");
        let text = serde_json::json!(Found { address, secret }).to_string();
        files::write_secret(file, text.as_bytes())
            .map_err(|why| files::cannot_write(file, &why))?;
        let (sends, lines) = mpsc::channel();
        let over = Arc::new(AtomicBool::new(false));
        let ends = Arc::clone(&over);
        beside(move || {
            for stream in listener.incoming().flatten() {
                if ends.load(Ordering::Relaxed) {
                    break;
                }
                let (sends, greeting) = (sends.clone(), greeting.clone());
                let _ = beside(move || {
                    if let Ok(Some(line)) = greet(stream, greeting.as_bytes()) {
                        let _ = sends.send(line);
                    }
                });
            }
        })
        .map_err(fails)?;
        Ok(Listens {
            lines,
            address,
            over,
        })
    }

    /// A game that has connected, if one has.
    pub fn take(&self) -> Option<Line> {
        self.lines.try_recv().ok()
    }
}

impl Drop for Listens {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        // So that the listener wakes, and ends.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(200));
    }
}

/// Whether two texts are the same, in a time that does not tell how far they are.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

fn greet(mut stream: TcpStream, greeting: &[u8]) -> io::Result<Option<Line>> {
    stream.set_read_timeout(Some(GREETS_IN))?;
    let mut said = vec![0; greeting.len()];
    stream.read_exact(&mut said)?;
    if !same(&said, greeting) {
        return Ok(None);
    }
    stream.set_read_timeout(None)?;
    Line::over(stream).map(Some)
}
