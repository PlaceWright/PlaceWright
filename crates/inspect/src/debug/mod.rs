//! Breakpoints: a script stopped at a line, what it holds read, and gone on with a step at a
//! time, as a code editor asks over the link of `placewright-cli dev`.
//!
//! This program connects to that link as the code editor does, so it listens nowhere. Each
//! [`Side`] of the game lives on the thread of its scripts, and does there what it is asked
//! between two turns. A script stops with all that wait for it, as at the end of a turn in a
//! browser, and the clock of the whole game stands still, so the window goes on answering.
//!
//! The design is in `.claude/docs/design/dev-runner.md`, under "Breakpoints".

mod luau;
mod side;
mod values;

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{json, Value as Json};

pub use side::{Game, Side};

/// How this program says what it is. It is in no program of a built game: see
/// `crates/inspect/tests/all/apart.rs`.
const MAGIC: &str = include_str!("magic.txt");

/// How long the link may take to say which lines are to stop, before the game starts.
const SAYS_IN: Duration = Duration::from_secs(3);

/// How a stopped script goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Until it is at a line that is set.
    On,
    /// To the next line of this function, or of one that called it.
    Over,
    /// To the next line wherever that is.
    Into,
    /// To the next line of the function that called this one.
    Out,
}

/// A line to stop at.
#[derive(Clone, Debug)]
pub struct Wanted {
    id: u64,
    line: i32,
    /// Stops only where this is true.
    condition: Option<String>,
    /// What the chunks of its file are called, with a `*` for a player's name.
    names: Vec<String>,
    /// The file's text, which a chunk of any name may have.
    text: Option<String>,
}

/// What a side is told.
enum Said {
    Wanted(Arc<[Wanted]>),
    Go(How),
    Pause,
    Ask(u64, Json),
}

#[derive(Default)]
struct Sides {
    last: u64,
    all: Vec<(u64, Sender<Said>)>,
    wanted: Arc<[Wanted]>,
}

struct Shared {
    to: Mutex<TcpStream>,
    sides: Mutex<Sides>,
}

/// This program's end of the link. Cheap to clone: each is the same one.
#[derive(Clone)]
pub struct Debugger(Arc<Shared>);

impl Debugger {
    /// Connects to the link that a file says where it is. Waits until the lines are told that
    /// scripts are to stop at, so that one which runs as the game starts does.
    pub fn connect(link: &Path) -> Result<Debugger, String> {
        let text = placewright_native::files::read_text(link)?;
        let said: Json = serde_json::from_str(&text).unwrap_or_default();
        let port = said["port"].as_u64().and_then(|it| u16::try_from(it).ok());
        let (Some(port), Some(secret)) = (port, said["secret"].as_str()) else {
            return Err(format!("`{}` names no link", link.display()));
        };
        let fails = |why: std::io::Error| format!("the link cannot be reached: {why}");
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map_err(fails)?;
        stream.set_nodelay(true).map_err(fails)?;
        let plays = json!({ "do": "plays", "as": MAGIC });
        stream
            .write_all(format!("{secret}\n{plays}\n").as_bytes())
            .map_err(fails)?;
        let reads = BufReader::new(stream.try_clone().map_err(fails)?);
        let debugger = Debugger(Arc::new(Shared {
            to: Mutex::new(stream),
            sides: Mutex::default(),
        }));
        let (ready, told) = mpsc::channel();
        let hears = debugger.clone();
        std::thread::Builder::new()
            .name("breakpoints".to_owned())
            .spawn(move || hears.hear(reads, &ready))
            .map_err(fails)?;
        told.recv_timeout(SAYS_IN)
            .map_err(|_| "the link does not say where to stop".to_owned())?;
        Ok(debugger)
    }

    fn sides(&self) -> MutexGuard<'_, Sides> {
        self.0.sides.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, what: &Json) {
        let mut to = self.0.to.lock().unwrap_or_else(PoisonError::into_inner);
        // With nobody there nobody is told.
        let _ = to.write_all(format!("{what}\n").as_bytes());
    }

    fn add(&self, name: &str) -> (u64, Receiver<Said>, Arc<[Wanted]>) {
        let (to, from) = mpsc::channel();
        let mut sides = self.sides();
        sides.last += 1;
        let number = sides.last;
        sides.all.push((number, to));
        let wanted = Arc::clone(&sides.wanted);
        drop(sides);
        self.tell(&json!({ "event": "side", "side": number, "name": name }));
        (number, from, wanted)
    }

    fn remove(&self, number: u64) {
        self.sides().all.retain(|(its, _)| *its != number);
        self.tell(&json!({ "event": "gone", "side": number }));
    }

    fn hear(&self, mut reads: BufReader<TcpStream>, ready: &Sender<()>) {
        let mut line = String::new();
        loop {
            line.clear();
            if !reads.read_line(&mut line).is_ok_and(|read| read > 0) {
                break;
            }
            let said: Json = serde_json::from_str(&line).unwrap_or_default();
            self.take(&said);
            if said["do"] == "breakpoints" {
                let _ = ready.send(());
            }
        }
        // Nobody is left who could have a script go on.
        self.want(Vec::new());
        self.say_to_all(|| Said::Go(How::On));
    }

    fn take(&self, said: &Json) {
        let to = |what: Said| {
            let sides = self.sides();
            let side = said["side"].as_u64();
            if let Some((_, to)) = sides.all.iter().find(|(its, _)| Some(*its) == side) {
                let _ = to.send(what);
            }
        };
        match said["do"].as_str() {
            Some("breakpoints") => self.want(wanted_of(&said["breakpoints"])),
            Some("go") => to(Said::Go(match said["how"].as_str() {
                Some("over") => How::Over,
                Some("into") => How::Into,
                Some("out") => How::Out,
                _ => How::On,
            })),
            Some("pause") => to(Said::Pause),
            Some("ask") => to(Said::Ask(
                said["number"].as_u64().unwrap_or(0),
                said["what"].clone(),
            )),
            _ => {}
        }
    }

    fn want(&self, wanted: Vec<Wanted>) {
        let wanted: Arc<[Wanted]> = wanted.into();
        self.sides().wanted = Arc::clone(&wanted);
        self.say_to_all(|| Said::Wanted(Arc::clone(&wanted)));
    }

    fn say_to_all(&self, what: impl Fn() -> Said) {
        for (_, to) in &self.sides().all {
            let _ = to.send(what());
        }
    }
}

fn wanted_of(said: &Json) -> Vec<Wanted> {
    let all = said.as_array().into_iter().flatten();
    all.filter_map(|it| {
        let names = it["names"].as_array().into_iter().flatten();
        let file = it["file"].as_str().map(std::fs::read_to_string);
        Some(Wanted {
            id: it["id"].as_u64()?,
            line: it["line"].as_u64()?.try_into().ok()?,
            condition: it["condition"].as_str().map(str::to_owned),
            names: names
                .filter_map(|it| Some(it.as_str()?.to_owned()))
                .collect(),
            text: file.and_then(Result::ok).filter(|text| !text.is_empty()),
        })
    })
    .collect()
}
