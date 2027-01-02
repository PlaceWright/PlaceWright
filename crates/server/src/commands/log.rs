//! What goes to standard error, kept as well as shown: this process's own, which is taken
//! for as long as a [`Capture`] is held, and that of the game servers it starts, through a
//! [`Tap`]. All of it goes on to where standard error went, as it was written.
//!
//! The coordinator keeps it in the log of the save folder, and an agent in a queue that it
//! empties into its news. Whoever writes waits for neither the disk nor the terminal: each
//! has so much waiting for it at most, and what is more is left out and counted.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use placewright_admin::log::{Keeping, Level, Line, Log, Queue, Writer};
use placewright_native::stderr::{self, Taken, Terminal};
use placewright_script::OutputLevel;
use placewright_server::agents::Wrote;
use placewright_server::lock;
use placewright_ticket::unix_ms;

use crate::launcher::marked::{self, Mark, Unmark};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The most bytes that wait for the terminal.
const MOST_WAITING: usize = 4 * 1024 * 1024;
/// The most bytes of a line taken at once. A longer one is passed on in pieces.
const PIECE: usize = 64 * 1024;
/// The most bytes of a line that are kept.
const KEPT: usize = 16 * 1024;
/// How long the last of what was written is waited for.
const LAST_WITHIN: Duration = Duration::from_secs(2);

/// Standard error, taken until this is dropped.
pub struct Capture {
    /// Given back first, which ends what its reader reads.
    taken: Option<Taken>,
    own: Reading,
    tap: Tap,
    screen: Reading,
    /// Written out last.
    keeping: Option<Keeping>,
}

impl Capture {
    /// Keeps it in the log of a save folder. None, having warned, where it cannot be taken.
    pub fn keeping(save: &Path) -> Option<Capture> {
        let begun = Keeping::start(save).and_then(|keeping| {
            let book = Book::Log(keeping.log());
            Capture::start(book, Writer::Coordinator, Some(keeping))
        });
        begun.map_err(warn).ok()
    }

    /// Keeps it for an agent to send. None, having warned, where it cannot be taken.
    pub fn for_news() -> Option<Capture> {
        // The coordinator knows the machine's name.
        let machine = Writer::Machine(String::new());
        let book = Book::News(Arc::default());
        Capture::start(book, machine, None).map_err(warn).ok()
    }

    fn start(book: Book, own: Writer, keeping: Option<Keeping>) -> Result<Capture, String> {
        let failed = |error: std::io::Error| format!("standard error cannot be taken: {error}");
        let (taken, pipe, terminal) = stderr::take().map_err(failed)?;
        let waiting = Arc::new(Waiting::default());
        let screen = {
            let waiting = Arc::clone(&waiting);
            thread("terminal", move || waiting.show(terminal)).map_err(failed)?
        };
        let tap = Tap { book, waiting };
        let own = tap.read(own, pipe).map_err(failed)?;
        Ok(Capture {
            taken: Some(taken),
            own,
            tap,
            screen,
            keeping,
        })
    }

    /// For what game servers write.
    pub fn tap(&self) -> Tap {
        self.tap.clone()
    }

    /// The log, where it is kept here.
    pub fn log(&self) -> Option<Log> {
        self.keeping.as_ref().map(Keeping::log)
    }

    /// What waits to be sent, where it is not.
    pub fn news(&self) -> Option<Arc<Queue>> {
        match &self.tap.book {
            Book::News(queue) => Some(Arc::clone(queue)),
            Book::Log(_) => None,
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        drop(self.taken.take());
        self.own.wait(LAST_WITHIN);
        self.tap.waiting.close();
        self.screen.wait(LAST_WITHIN);
    }
}

fn warn(why: String) {
    eprintln!("warning: no log is kept: {why}");
}

/// Where lines are kept.
#[derive(Clone)]
enum Book {
    Log(Log),
    News(Arc<Queue>),
}

impl Book {
    fn write(&self, line: Line) {
        match self {
            Book::Log(log) => log.push(line),
            Book::News(queue) => queue.push(line, Instant::now()),
        }
    }
}

/// Writes in a log what agents send.
pub fn from_agents(log: Log) -> Wrote {
    Box::new(move |machine, lines| {
        let now = unix_ms() as i64;
        let lines = lines.into_iter().map(|line| {
            let writer = match line.server {
                Some(number) => Writer::Server(number),
                None => Writer::Machine(machine.to_owned()),
            };
            // No older than the files there are.
            let age = line.age_ms.min(DAY_MS) as i64;
            let level = Level::named(&line.level).unwrap_or_default();
            let script = line.script.as_deref();
            Line::new(now - age, level, writer, script, &line.text)
        });
        log.pass(lines.collect());
    })
}

/// Takes what others write.
#[derive(Clone)]
pub struct Tap {
    book: Book,
    waiting: Arc<Waiting>,
}

impl Tap {
    /// Reads what `writer` writes until it ends, on a thread of its own that waits for
    /// nothing else.
    pub fn read(
        &self,
        writer: Writer,
        from: impl Read + Send + 'static,
    ) -> std::io::Result<Reading> {
        let tap = self.clone();
        thread(&format!("{} output", writer.word()), move || {
            tap.read_on(writer, from);
        })
    }

    fn read_on(&self, writer: Writer, from: impl Read) {
        let mut from = BufReader::new(from);
        let mut current = Current::default();
        let mut panicked = false;
        loop {
            let mut piece = Vec::new();
            let read = (&mut from).take(PIECE as u64).read_until(b'\n', &mut piece);
            let ended = !matches!(read, Ok(1..));
            if !ended {
                self.waiting.push(&current.add(&piece));
            }
            if !ended && piece.last() != Some(&b'\n') {
                continue;
            }
            let (mark, text) = std::mem::take(&mut current).finish();
            if let Some(line) = line_of(&writer, mark, &text, &mut panicked) {
                self.book.write(line);
            }
            if ended {
                return;
            }
        }
    }
}

/// A line that is being read.
#[derive(Default)]
struct Current {
    begun: bool,
    mark: Option<Mark>,
    unmark: Unmark,
    /// Whether the next byte of a script's words begins another line of them.
    is_next: bool,
    kept: Vec<u8>,
}

impl Current {
    /// Takes the next piece, and gives what the terminal is shown of it.
    fn add(&mut self, piece: &[u8]) -> Vec<u8> {
        let mut shown = Vec::new();
        let mut text = piece;
        if !std::mem::replace(&mut self.begun, true) {
            if let Some((mark, rest)) = marked::read(piece) {
                (self.mark, text) = (Some(mark), rest);
                // As a script's words are shown where nothing marks them.
                shown.extend(match mark {
                    Mark::Script(OutputLevel::Warn) => &b"warning: "[..],
                    Mark::Script(OutputLevel::Error) => b"error: ",
                    _ => b"",
                });
            }
        }
        let text = match self.mark {
            None => text.to_vec(),
            Some(Mark::Script(_)) => self.unmark.piece(text),
            Some(Mark::Nothing) => return Vec::new(),
        };
        let room = KEPT.saturating_sub(self.kept.len()).min(text.len());
        self.kept.extend(&text[..room]);
        match self.mark {
            // Its further lines are set in, so that none is taken for one of the server's.
            Some(_) => {
                for byte in text {
                    if std::mem::replace(&mut self.is_next, byte == b'\n') {
                        shown.extend(b"    ");
                    }
                    shown.push(byte);
                }
            }
            None => shown.extend(text),
        }
        shown
    }

    fn finish(self) -> (Option<Mark>, String) {
        let text = String::from_utf8_lossy(&self.kept).into_owned();
        (self.mark, text)
    }
}

/// The line that is kept of what was written, if anything was. `panicked` is whether the
/// line before said that the program panicked, whose next line says why.
fn line_of(writer: &Writer, mark: Option<Mark>, text: &str, panicked: &mut bool) -> Option<Line> {
    let text = text.trim_end();
    if text.is_empty() || mark == Some(Mark::Nothing) {
        return None;
    }
    let (level, script, text) = match mark {
        Some(Mark::Script(written)) => {
            let level = match written {
                OutputLevel::Print => Level::Info,
                OutputLevel::Warn => Level::Warning,
                OutputLevel::Error => Level::Error,
            };
            let named = (level == Level::Error).then(|| script_of(text)).flatten();
            (level, Some(named.unwrap_or_default()), text)
        }
        _ => {
            let (level, text) = level_of(writer, text);
            let after = std::mem::replace(panicked, false);
            *panicked = text.starts_with("thread '") && text.contains(" panicked at ");
            let level = if after || *panicked {
                Level::Error
            } else {
                level
            };
            (level, None, text)
        }
    };
    let now = unix_ms() as i64;
    Some(Line::new(now, level, writer.clone(), script, text))
}

/// The script that an error of one is from, as its first line says: `Path.To.Script:12: why`.
fn script_of(error: &str) -> Option<&str> {
    let first = error.lines().next()?;
    first.match_indices(':').find_map(|(at, _)| {
        let (number, _) = first[at + 1..].split_once(':')?;
        let is_line = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        (is_line && at > 0).then(|| &first[..at])
    })
}

/// How a program's own line was meant, by the words it begins with, and the line without
/// them.
fn level_of<'a>(writer: &Writer, line: &'a str) -> (Level, &'a str) {
    let text = line.strip_prefix("placewright-server: ").unwrap_or(line);
    for (word, level) in [("error: ", Level::Error), ("warning: ", Level::Warning)] {
        if let Some(text) = text.strip_prefix(word) {
            return (level, text);
        }
    }
    // A server that crashed or did not start, as its launcher tells of it.
    let is_launcher = !matches!(writer, Writer::Server(_));
    let of_server = is_launcher && text.starts_with("game server ");
    let failed = of_server && (text.contains(" failed: ") || text.contains(" did not start"));
    let level = if failed { Level::Error } else { Level::Info };
    (level, text)
}

/// What waits for the terminal, which may be slow or stand still.
#[derive(Default)]
struct Waiting {
    held: Mutex<Held>,
    came: Condvar,
}

#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
    /// How many lines there was no room for.
    out: u64,
    closed: bool,
}

impl Waiting {
    fn push(&self, bytes: &[u8]) {
        let mut held = lock(&self.held);
        if held.bytes.len() + bytes.len() > MOST_WAITING {
            held.out += u64::from(bytes.ends_with(b"\n"));
            return;
        }
        held.bytes.extend(bytes);
        self.came.notify_one();
    }

    fn close(&self) {
        lock(&self.held).closed = true;
        self.came.notify_one();
    }

    /// Writes to the terminal what comes, until closed.
    fn show(&self, mut terminal: Terminal) {
        loop {
            let (bytes, out) = {
                let mut held = lock(&self.held);
                while held.bytes.is_empty() && !held.closed {
                    held = self.came.wait(held).unwrap_or_else(|p| p.into_inner());
                }
                if held.bytes.is_empty() {
                    return;
                }
                (
                    std::mem::take(&mut held.bytes),
                    std::mem::take(&mut held.out),
                )
            };
            // A terminal that is gone shows nothing, and the game runs on.
            let _ = terminal.write(&bytes);
            if out > 0 {
                let words = format!("warning: {out} lines were left out here\n");
                let _ = terminal.write(words.as_bytes());
            }
        }
    }
}

/// A thread whose end can be waited for, so long and no longer.
pub struct Reading(mpsc::Receiver<()>);

impl Reading {
    pub fn wait(&self, long: Duration) {
        // It is dropped, and not sent to, at the thread's end.
        let _ = self.0.recv_timeout(long);
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<Reading> {
    let (held, ended) = mpsc::channel();
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            work();
            drop(held);
        })?;
    Ok(Reading(ended))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is shown and what is kept of what a writer wrote.
    fn taken(writer: Writer, written: &[u8]) -> (String, Vec<Line>) {
        let queue = Arc::new(Queue::default());
        let tap = Tap {
            book: Book::News(Arc::clone(&queue)),
            waiting: Arc::default(),
        };
        tap.read_on(writer, written);
        let shown = std::mem::take(&mut lock(&tap.waiting.held).bytes);
        let lines = queue.take(usize::MAX, Instant::now());
        (String::from_utf8(shown).unwrap(), lines)
    }

    #[test]
    fn a_servers_own_lines_and_its_scripts_are_told_apart() {
        let mut written = b"placewright-server: serving\n\nwarning: slow\n".to_vec();
        let scripts = [
            (OutputLevel::Print, "warning: is what I print"),
            (OutputLevel::Warn, "low\nstock"),
            (
                OutputLevel::Error,
                "Workspace.My Shop:12: no stock\nstack traceback:\n\tx",
            ),
            (OutputLevel::Error, "odd"),
        ];
        for (level, text) in scripts {
            written.extend(marked::line(level, text));
        }
        written.extend(marked::NOTHING);
        written.extend(b"thread 'main' (4) panicked at src/x.rs:1:2:\nthe reason\nnote: more");
        let (shown, lines) = taken(Writer::Server(3), &written);
        assert_eq!(
            shown,
            "placewright-server: serving\n\nwarning: slow\nwarning: is what I print\n\
             warning: low\n    stock\nerror: Workspace.My Shop:12: no stock\n    \
             stack traceback:\n    \tx\n\
             error: odd\nthread 'main' (4) panicked at src/x.rs:1:2:\nthe reason\nnote: more"
        );
        let lines: Vec<_> = lines
            .iter()
            .map(|line| (line.level, line.script.as_deref(), line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (Level::Info, None, "serving"),
                (Level::Warning, None, "slow"),
                (Level::Info, Some(""), "warning: is what I print"),
                (Level::Warning, Some(""), "low\nstock"),
                (
                    Level::Error,
                    Some("Workspace.My Shop"),
                    "Workspace.My Shop:12: no stock\nstack traceback:\n\tx"
                ),
                (Level::Error, Some(""), "odd"),
                (
                    Level::Error,
                    None,
                    "thread 'main' (4) panicked at src/x.rs:1:2:"
                ),
                (Level::Error, None, "the reason"),
                (Level::Info, None, "note: more"),
            ]
        );
    }

    #[test]
    fn a_server_that_failed_is_an_error_of_its_launcher() {
        let written = b"placewright-server: game server 3 failed: it exited\n\
                        placewright-server: game server 4 did not start: x\n\
                        placewright-server: game server 5 exited\n";
        let (_, lines) = taken(Writer::Coordinator, written);
        let levels: Vec<_> = lines.iter().map(|line| line.level).collect();
        assert_eq!(levels, [Level::Error, Level::Error, Level::Info]);
    }

    #[test]
    fn a_line_without_end_is_shown_whole_and_kept_in_part() {
        let long = "\\\n".repeat(200_000);
        let written = marked::line(OutputLevel::Print, &long);
        let (shown, lines) = taken(Writer::Server(1), &written);
        let set_in = long.replace('\n', "\n    ");
        assert!(shown == format!("{set_in}\n"));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].text.len() < 2 * KEPT);
    }

    #[test]
    fn a_terminal_that_stands_still_holds_up_nobody() {
        let waiting = Waiting::default();
        let line = [b'x'; 1000];
        for _ in 0..10_000 {
            waiting.push(&line);
            waiting.push(b"\n");
        }
        let held = lock(&waiting.held);
        assert!(held.bytes.len() <= MOST_WAITING);
        assert!(held.out > 0);
    }
}
