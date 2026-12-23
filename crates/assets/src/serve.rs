//! A small static file server on this machine, for development and tests: it serves
//! a folder over plain HTTP, with `Range`, to anything on 127.0.0.1. It is not for
//! serving players; a game's files go on a real file host.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// What a test makes the server do wrong, by the path asked for, from the folder.
#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// Paths whose body stops half way, though the head says all of it is coming.
    pub truncate: Vec<String>,
    /// Paths answered only after a wait.
    pub delay: HashMap<String, Duration>,
}

/// Serves a folder until dropped.
pub struct StaticServer {
    port: u16,
    stop: Arc<AtomicBool>,
    faults: Arc<Mutex<Faults>>,
    accepting: Option<JoinHandle<()>>,
}

impl StaticServer {
    /// Serves `root` on 127.0.0.1, on `port`, or one the system chooses if it is 0.
    pub fn start(root: &Path, port: u16) -> std::io::Result<StaticServer> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let faults = Arc::new(Mutex::new(Faults::default()));
        let accepting = {
            let (stop, faults, root) = (stop.clone(), faults.clone(), root.to_path_buf());
            std::thread::Builder::new()
                .name("static server".to_owned())
                .spawn(move || {
                    for stream in listener.incoming() {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let Ok(stream) = stream else { continue };
                        let (root, faults) = (root.clone(), faults.clone());
                        let _ = std::thread::Builder::new()
                            .name("static server connection".to_owned())
                            .spawn(move || {
                                let faults = faults
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                                    .clone();
                                let _ = answer(stream, &root, &faults);
                            });
                    }
                })?
        };
        Ok(StaticServer {
            port,
            stop,
            faults,
            accepting: Some(accepting),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The URL of the folder served.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Sets what goes wrong from now on.
    pub fn set_faults(&self, faults: Faults) {
        *self
            .faults
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = faults;
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the accepting thread so that it sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css",
        Some("png") => "image/png",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

/// The file a request's path names under the root, if it names one safely.
fn file_for(root: &Path, path: &str) -> Option<PathBuf> {
    let path = path.split(['?', '#']).next()?.trim_start_matches('/');
    let mut file = root.to_path_buf();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => file.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if file.is_dir() {
        file.push("index.html");
    }
    Some(file)
}

/// The span a `Range` header asks for, as a start and an end past it, in a file of
/// `len` bytes. `None` for a header this server does not serve as a range.
fn range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (first, last) = spec.split_once('-')?;
    let (start, end) = if first.is_empty() {
        let suffix: u64 = last.parse().ok()?;
        (len.saturating_sub(suffix), len)
    } else {
        let start: u64 = first.parse().ok()?;
        let end = if last.is_empty() {
            len
        } else {
            (last.parse::<u64>().ok()? + 1).min(len)
        };
        (start, end)
    };
    (start < end).then_some((start, end))
}

/// Lets a page from any origin read what is served.
const CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Range\r\n\
                    Access-Control-Expose-Headers: Content-Range, Content-Length\r\n";

/// Answers with no body: a status, and `extra` headers, each ended by its line break.
fn empty(mut stream: TcpStream, status: &str, extra: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{CORS}{extra}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn answer(stream: TcpStream, root: &Path, faults: &Faults) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            headers.push((key.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let mut words = request_line.split(' ');
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or("/"));
    let mut stream = stream;
    if method == "OPTIONS" {
        return empty(stream, "204 No Content", "");
    }
    let name = path
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches('/');
    if let Some(delay) = faults.delay.get(name) {
        std::thread::sleep(*delay);
    }
    let file = file_for(root, path).and_then(|file| File::open(&file).ok().map(|f| (file, f)));
    let Some((file_path, mut file)) = file.filter(|_| method == "GET" || method == "HEAD") else {
        return empty(stream, "404 Not Found", "");
    };
    let len = file.metadata()?.len();
    let asked = headers
        .iter()
        .find(|(key, _)| key == "range")
        .map(|(_, value)| value.as_str());
    let (status, start, end, extra) = match asked.map(|value| range(value, len)) {
        Some(Some((start, end))) => (
            "206 Partial Content",
            start,
            end,
            format!("Content-Range: bytes {start}-{}/{len}\r\n", end - 1),
        ),
        Some(None) => {
            let size = format!("Content-Range: bytes */{len}\r\n");
            return empty(stream, "416 Range Not Satisfiable", &size);
        }
        None => ("200 OK", 0, len, String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{CORS}{extra}Content-Type: {}\r\nContent-Length: {}\r\n\
         Accept-Ranges: bytes\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        content_type(&file_path),
        end - start
    )?;
    if method == "HEAD" {
        return Ok(());
    }
    let mut send = end - start;
    if faults.truncate.iter().any(|path| path == name) {
        send /= 2;
    }
    file.seek(SeekFrom::Start(start))?;
    std::io::copy(&mut (&mut file).take(send), &mut stream)?;
    stream.flush()?;
    let _ = stream.shutdown(Shutdown::Both);
    Ok(())
}
