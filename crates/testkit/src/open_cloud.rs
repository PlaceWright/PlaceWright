//! A stand-in on this computer for the part of Roblox's Open Cloud that files are uploaded
//! to, which answers as its public documentation says it does. What it is sent is kept, for
//! a test to look at.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The one key it takes.
pub const KEY: &str = "made-up-key-that-may-upload";

/// The user it takes files for.
pub const USER: u64 = 7;

/// A request it was sent.
#[derive(Clone, Debug)]
pub struct Request {
    /// `POST /assets/v1/assets`.
    pub line: String,
    /// The headers, each as `name: value`, the name in small letters.
    pub headers: Vec<String>,
}

/// An asset it was given.
#[derive(Clone, Debug)]
pub struct Given {
    pub id: u64,
    /// The `request` part of the form.
    pub request: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
    /// What an operation says of it: `Approved`, `Reviewing` or `Rejected`, or any other
    /// words, which are why there is no asset.
    pub becomes: String,
}

/// What it does with the next file instead of taking it.
#[derive(Clone, Debug)]
pub enum Instead {
    /// Answers with this status and body.
    Say(u16, &'static str),
    /// Takes the file and closes the connection with no answer.
    TakeAndCut,
    /// Takes the file, and has the operation say this of it.
    Become(&'static str),
}

#[derive(Default)]
pub struct State {
    pub requests: Vec<Request>,
    pub given: Vec<Given>,
    pub instead: VecDeque<Instead>,
    /// How many times an operation is asked about before it is done.
    pub waits: usize,
    /// How long it takes to take a file.
    pub slow: Duration,
}

pub struct OpenCloud {
    pub address: String,
    state: Arc<Mutex<State>>,
}

impl OpenCloud {
    /// Starts it, on a thread that ends with the test.
    pub fn start() -> OpenCloud {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let (here, kept) = (address.clone(), Arc::clone(&state));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let _ = answer(stream, &here, &kept);
            }
        });
        OpenCloud { address, state }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The names of the files it was given since the last call, in order.
    pub fn take_names(&self) -> Vec<String> {
        let given = std::mem::take(&mut self.state().given);
        given
            .iter()
            .map(|one| text_of(&one.request, "displayName"))
            .collect()
    }
}

/// The text a field of a piece of JSON has, which is written with no spaces.
fn text_of(json: &str, field: &str) -> String {
    let after = json.split_once(&format!("\"{field}\":\""));
    let text = after.and_then(|(_, rest)| rest.split_once('"'));
    text.map(|(text, _)| text.to_owned()).unwrap_or_default()
}

fn answer(mut stream: TcpStream, here: &str, state: &Mutex<State>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut headers = Vec::new();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.trim().split_once(": ") {
            let name = name.to_ascii_lowercase();
            if name == "content-length" {
                length = value.parse().unwrap_or(0);
            }
            headers.push(format!("{name}: {value}"));
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    if line.starts_with("POST") {
        let slow = state.lock().unwrap().slow;
        std::thread::sleep(slow);
    }
    let mut state = state.lock().unwrap();
    let has_key = headers.contains(&format!("x-api-key: {KEY}"));
    let line = line.trim().trim_end_matches(" HTTP/1.1").to_owned();
    state.requests.push(Request {
        line: line.clone(),
        headers,
    });
    let (status, said) = match line.split_once(' ') {
        Some(("GET", path)) if path.starts_with("/content/") => {
            let id = path.trim_start_matches("/content/").parse().unwrap_or(0);
            (200, model_of(id))
        }
        _ if !has_key => (
            401,
            r#"{"errors":[{"code":0,"message":"Invalid API Key"}]}"#.to_owned(),
        ),
        Some(("POST", "/assets/v1/assets")) => match take(&mut state, &body, None) {
            Some(said) => said,
            None => return Ok(()),
        },
        Some(("PATCH", path)) => {
            let id = path.trim_start_matches("/assets/v1/assets/").parse().ok();
            match take(&mut state, &body, id) {
                Some(said) => said,
                None => return Ok(()),
            }
        }
        Some(("GET", path)) => look(&mut state, path, here),
        _ => (404, "{}".to_owned()),
    };
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{said}",
        said.len()
    )
}

/// Takes a file. `None` is no answer.
fn take(state: &mut State, body: &[u8], over: Option<u64>) -> Option<(u16, String)> {
    let mut becomes = "Approved";
    let mut cut = false;
    match state.instead.pop_front() {
        Some(Instead::Say(status, said)) => return Some((status, said.to_owned())),
        Some(Instead::TakeAndCut) => cut = true,
        Some(Instead::Become(what)) => becomes = what,
        None => {}
    }
    let parts = parts(body);
    let [request, content] = &parts[..] else {
        return Some((
            400,
            r#"{"code":"INVALID_ARGUMENT","message":"two parts"}"#.to_owned(),
        ));
    };
    let request = String::from_utf8_lossy(&request.1).into_owned();
    if !request.contains(&format!("\"userId\":\"{USER}\"")) {
        let said = r#"{"code":"PERMISSION_DENIED","message":"The creator is not yours."}"#;
        return Some((403, said.to_owned()));
    }
    let id = over.unwrap_or(1000 + state.requests.len() as u64);
    let content_type = content.0.rsplit_once("Content-Type: ");
    state.given.push(Given {
        id,
        request,
        content_type: content_type
            .map(|(_, kind)| kind.to_owned())
            .unwrap_or_default(),
        bytes: content.1.clone(),
        becomes: becomes.to_owned(),
    });
    // The operation's name carries all that is told of it, so that it outlives what a test
    // takes away.
    let said: String = becomes
        .chars()
        .map(|c| if c == ' ' { '_' } else { c })
        .collect();
    let said = format!(r#"{{"path":"operations/{id}-0-{said}","done":false}}"#);
    (!cut).then_some((200, said))
}

/// The heads and contents of a form's parts.
fn parts(body: &[u8]) -> Vec<(String, Vec<u8>)> {
    let find = |within: &[u8], what: &[u8]| within.windows(what.len()).position(|at| at == what);
    let Some(end) = find(body, b"\r\n") else {
        return Vec::new();
    };
    let mark = [b"\r\n", &body[..end]].concat();
    let mut rest = &body[end..];
    let mut parts = Vec::new();
    while let Some(head) = find(rest, b"\r\n\r\n") {
        let after = &rest[head + 4..];
        let Some(len) = find(after, &mark) else {
            break;
        };
        let head = String::from_utf8_lossy(&rest[2..head]).into_owned();
        parts.push((head, after[..len].to_vec()));
        rest = &after[len + mark.len()..];
    }
    parts
}

fn look(state: &mut State, path: &str, here: &str) -> (u16, String) {
    let last = path.rsplit('/').next().unwrap_or_default();
    if path.starts_with("/assets/v1/operations/") {
        let asked = format!("GET {path}");
        let asked = state
            .requests
            .iter()
            .filter(|one| one.line == asked)
            .count();
        let mut said = last.splitn(3, '-');
        let (id, becomes) = (
            said.next().unwrap_or_default(),
            said.nth(1).unwrap_or_default(),
        );
        if asked <= state.waits {
            return (
                200,
                format!(r#"{{"path":"operations/{last}","done":false}}"#),
            );
        }
        let made = ["Approved", "Reviewing", "Rejected"].contains(&becomes);
        return match made {
            true => (
                200,
                format!(
                    r#"{{"path":"operations/{last}","done":true,"response":{{"assetId":"{id}","moderationResult":{{"moderationState":"{becomes}"}}}}}}"#
                ),
            ),
            false => {
                let why = becomes.replace('_', " ");
                (
                    200,
                    format!(
                        r#"{{"path":"operations/{last}","done":true,"error":{{"code":"INVALID","message":"{why}"}}}}"#
                    ),
                )
            }
        };
    }
    if path.starts_with("/asset-delivery-api/") {
        return (200, format!(r#"{{"location":"{here}/content/{last}"}}"#));
    }
    (
        200,
        format!(
            r#"{{"assetId":"{last}","creationContext":{{"creator":{{"userId":"{USER}"}}}},"moderationResult":{{"moderationState":"Approved"}}}}"#
        ),
    )
}

/// The model a mesh's file became: one mesh, whose id is the model's and 50000 more.
fn model_of(id: u64) -> String {
    format!(
        r#"<roblox version="4"><Item class="MeshPart" referent="M"><Properties><string name="Name">Mesh</string><Content name="MeshId"><url>rbxassetid://{}</url></Content></Properties></Item></roblox>"#,
        id + 50000
    )
}
