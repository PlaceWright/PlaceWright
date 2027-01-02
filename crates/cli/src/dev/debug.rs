//! Breakpoints, between a code editor and the programs that play the game: all of them are at
//! the other end of the [`link`](super::link), and this hands on what one says to another.
//!
//! An editor speaks of files and a player of scripts by where they are in the tree, and this
//! knows both. It keeps the lines that are set, so that the next run of the game stops at them
//! too. Each side of the game, a server's scripts or a player's, has a number of its own here,
//! as several programs may play it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::names::Names;

/// How long the game's first start waits for an editor to say where to stop, where it was
/// asked to.
const WAITS: Duration = Duration::from_secs(10);

/// A line that an editor set.
struct Set {
    id: u64,
    file: PathBuf,
    line: usize,
    condition: Option<String>,
}

/// A line as the programs were told it.
struct Told {
    id: u64,
    /// The Luau.
    file: PathBuf,
    /// The line of the TypeScript, where that was set.
    typescript: Option<usize>,
}

struct Side {
    number: u64,
    name: String,
    /// The program it is in, and its number there.
    of: u64,
    there: u64,
}

#[derive(Default)]
struct Inner {
    last: u64,
    /// None until the game is first started.
    names: Option<Arc<Names>>,
    editor: Option<(u64, Sender<Value>)>,
    players: Vec<(u64, Sender<Value>)>,
    sides: Vec<Side>,
    set: Vec<Set>,
    told: Vec<Told>,
    /// Until when the game waits to be started.
    waits: Option<Instant>,
}

/// What all who are connected speak through.
#[derive(Clone, Default)]
pub(super) struct Relay(Arc<Mutex<Inner>>);

/// One who is connected. Dropped when they are not.
pub(super) struct Member {
    relay: Relay,
    number: u64,
    to: Sender<Value>,
}

impl Relay {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn member(&self, to: Sender<Value>) -> Member {
        let number = self.inner().next();
        Member {
            relay: self.clone(),
            number,
            to,
        }
    }

    /// The game is not to start before an editor says where to stop.
    pub fn wait(&self) {
        self.inner().waits = Some(Instant::now() + WAITS);
    }

    /// Whether the game is still to wait.
    pub fn waits(&self) -> bool {
        let mut inner = self.inner();
        inner.waits = inner.waits.filter(|until| Instant::now() < *until);
        inner.waits.is_some()
    }

    /// The next run of the game is of these scripts. Before its programs are started.
    pub fn plays(&self, names: &Arc<Names>) {
        let mut inner = self.inner();
        inner.names = Some(Arc::clone(names));
        inner.told.clear();
    }

    /// Has all that is stopped go on and stop no more, as the game is to close.
    pub fn let_go(&self) {
        self.inner().let_go();
    }
}

impl Inner {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn tell_editor(&self, what: Value) {
        if let Some((_, editor)) = &self.editor {
            let _ = editor.send(what);
        }
    }

    fn let_go(&self) {
        for (player, to) in &self.players {
            let _ = to.send(json!({ "do": "breakpoints", "breakpoints": [] }));
            for side in self.sides.iter().filter(|side| side.of == *player) {
                let _ = to.send(json!({ "do": "go", "side": side.there, "how": "on" }));
            }
        }
    }

    /// The lines that are set, as a program that plays the game is told them. Those at which
    /// none of its scripts can stop are told to the editor.
    fn lines(&mut self) -> Value {
        self.told.clear();
        let mut lines = Vec::new();
        let names = self.names.iter();
        for (names, set) in names.flat_map(|names| self.set.iter().map(move |set| (names, set))) {
            let stop = match names.stop(&set.file, set.line) {
                Ok(stop) => stop,
                Err(why) => {
                    self.tell_editor(json!({ "event": "line", "id": set.id, "problem": why }));
                    continue;
                }
            };
            lines.push(json!({
                "id": set.id,
                "file": stop.file,
                "line": stop.line,
                "names": stop.names,
                "condition": set.condition,
            }));
            self.told.push(Told {
                id: set.id,
                file: stop.file,
                typescript: stop.typescript,
            });
        }
        json!({ "do": "breakpoints", "breakpoints": lines })
    }

    fn shown(&self, luau: &Path, line: usize) -> (PathBuf, usize) {
        match &self.names {
            Some(names) => names.shown(luau, line),
            None => (luau.to_owned(), line),
        }
    }

    /// A line that a program told of, where the editor shows it.
    fn line(&self, said: &Value) -> Value {
        let id = said["id"].as_u64();
        let at = said["line"].as_u64().unwrap_or(0) as usize;
        let Some(told) = self.told.iter().find(|told| Some(told.id) == id && at > 0) else {
            let why = "there is no code at this line or after it";
            return json!({ "event": "line", "id": id, "problem": why });
        };
        let line = match told.typescript {
            None => at,
            // Luau moves one that has no code to the next, which may be of another line.
            Some(from) => match self.shown(&told.file, at) {
                (file, line) if file != told.file => line,
                _ => from,
            },
        };
        json!({ "event": "line", "id": id, "line": line })
    }

    /// A function that is stopped in, with its file.
    fn frame(&self, frame: &Value) -> Value {
        let script = frame["script"].as_str().unwrap_or_default();
        let line = frame["line"].as_u64().unwrap_or(0) as usize;
        let mut shown = json!({ "name": frame["name"], "script": script, "line": line });
        let found = self.names.as_ref();
        if let Some(found) = found.and_then(|names| names.first(&format!("{script}:{line}"))) {
            // A script inside a model has no file that shows its lines.
            if let Some(line) = found.line {
                shown["file"] = json!(found.file);
                shown["line"] = json!(line);
            }
            if let Some((file, line)) = found.compiled {
                shown["compiled"] = json!({ "file": file, "line": line });
            }
        } else if let Some(told) = self
            .told
            .iter()
            .find(|it| Some(it.id) == frame["of"].as_u64())
        {
            let (file, line) = self.shown(&told.file, line);
            shown["file"] = json!(file);
            shown["line"] = json!(line);
        }
        shown
    }
}

fn set_of(said: &Value) -> Vec<Set> {
    let all = said["breakpoints"].as_array().into_iter().flatten();
    all.filter_map(|it| {
        Some(Set {
            id: it["id"].as_u64()?,
            file: Path::new(it["file"].as_str()?).to_owned(),
            line: it["line"].as_u64()?.try_into().ok()?,
            condition: it["condition"].as_str().map(str::to_owned),
        })
    })
    .collect()
}

impl Member {
    /// Takes what they say. What is not for this is passed over.
    pub fn says(&self, said: &Value) {
        let mut inner = self.relay.inner();
        match said["do"].as_str() {
            Some("plays") => {
                let lines = inner.lines();
                let _ = self.to.send(lines);
                inner.players.push((self.number, self.to.clone()));
            }
            Some("debug") => self.edits(&mut inner),
            Some(what) if inner.editor.as_ref().is_some_and(|it| it.0 == self.number) => {
                self.asks(&mut inner, what, said);
            }
            Some(_) => {}
            None => self.tells(&mut inner, said),
        }
    }

    /// Makes them the editor that scripts are stopped for.
    fn edits(&self, inner: &mut Inner) {
        if inner.editor.is_some() {
            let why = "another code editor is debugging this game already";
            let _ = self
                .to
                .send(json!({ "event": "debugging", "problem": why }));
            return;
        }
        inner.editor = Some((self.number, self.to.clone()));
        inner.tell_editor(json!({ "event": "debugging" }));
        for side in &inner.sides {
            inner.tell_editor(json!({ "event": "side", "side": side.number, "name": side.name }));
        }
    }

    /// What the editor asks.
    fn asks(&self, inner: &mut Inner, what: &str, said: &Value) {
        if what == "breakpoints" {
            inner.set = set_of(said);
            inner.waits = None;
            let lines = inner.lines();
            for (_, to) in &inner.players {
                let _ = to.send(lines.clone());
            }
            return;
        }
        if !matches!(what, "go" | "pause" | "ask") {
            return;
        }
        let side = said["side"].as_u64();
        let side = inner.sides.iter().find(|it| Some(it.number) == side);
        let Some(side) = side else {
            if what == "ask" {
                inner.tell_editor(json!({
                    "event": "answer",
                    "number": said["number"],
                    "problem": "the game has ended",
                }));
            }
            return;
        };
        let mut said = said.clone();
        said["side"] = side.there.into();
        if let Some((_, to)) = inner.players.iter().find(|(number, _)| *number == side.of) {
            let _ = to.send(said);
        }
    }

    /// What a program that plays the game tells.
    fn tells(&self, inner: &mut Inner, said: &Value) {
        if !inner
            .players
            .iter()
            .any(|(number, _)| *number == self.number)
        {
            return;
        }
        let (event, there) = (said["event"].as_str(), said["side"].as_u64().unwrap_or(0));
        if event == Some("side") {
            let name = said["name"].as_str().unwrap_or_default().to_owned();
            let number = inner.next();
            inner.tell_editor(json!({ "event": "side", "side": number, "name": name }));
            inner.sides.push(Side {
                number,
                name,
                of: self.number,
                there,
            });
            return;
        }
        let mut sides = inner.sides.iter();
        let Some(at) = sides.position(|it| it.of == self.number && it.there == there) else {
            return;
        };
        let number = inner.sides[at].number;
        let mut told = match event {
            Some("line") => inner.line(said),
            Some("gone") => {
                inner.sides.remove(at);
                said.clone()
            }
            Some("stopped") => {
                let mut told = said.clone();
                let frames = said["frames"].as_array().into_iter().flatten();
                told["frames"] = frames.map(|frame| inner.frame(frame)).collect();
                told
            }
            _ => said.clone(),
        };
        told["side"] = number.into();
        inner.tell_editor(told);
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        let mut inner = self.relay.inner();
        inner.players.retain(|(number, _)| *number != self.number);
        let its = |side: &Side| side.of == self.number;
        for side in inner.sides.iter().filter(|side| its(side)) {
            inner.tell_editor(json!({ "event": "gone", "side": side.number }));
        }
        inner.sides.retain(|side| !its(side));
        if inner.editor.as_ref().is_some_and(|it| it.0 == self.number) {
            inner.editor = None;
            inner.set.clear();
            inner.told.clear();
            inner.let_go();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver};

    use super::*;

    struct One {
        member: Member,
        hears: Receiver<Value>,
    }

    impl One {
        fn of(relay: &Relay, says: Value) -> One {
            let (to, hears) = mpsc::channel();
            let member = relay.member(to);
            member.says(&says);
            One { member, hears }
        }

        fn hears(&self) -> Value {
            self.hears.try_recv().unwrap_or_default()
        }
    }

    fn set(line: u64) -> Value {
        json!({ "do": "breakpoints", "breakpoints": [
            { "id": 7, "file": "/g/Main.server.luau", "line": line, "condition": "n > 1" },
            { "id": 8, "file": "/g/other.luau", "line": 1 },
        ] })
    }

    fn relay() -> Relay {
        let relay = Relay::default();
        relay.plays(&Arc::new(Names::for_tests()));
        relay
    }

    #[test]
    fn lines_are_kept_for_every_run_and_sides_are_told_apart() {
        let relay = relay();
        relay.wait();
        let editor = One::of(&relay, json!({ "do": "debug" }));
        assert_eq!(editor.hears(), json!({ "event": "debugging" }));
        assert!(relay.waits());
        editor.member.says(&set(3));
        assert!(!relay.waits());
        assert_eq!(
            editor.hears()["problem"],
            "no script of this game comes from this file"
        );
        for _ in 0..2 {
            let player = One::of(&relay, json!({ "do": "plays" }));
            let lines = player.hears();
            assert_eq!(lines["breakpoints"][0]["line"], 3);
            assert_eq!(lines["breakpoints"][0]["condition"], "n > 1");
            assert_eq!(
                lines["breakpoints"][0]["names"],
                json!(["ServerScriptService.Main"])
            );
            assert!(lines["breakpoints"][1].is_null());
            assert_eq!(editor.hears()["id"], 8);
            let other = One::of(&relay, json!({ "do": "plays" }));
            other.hears();
            editor.hears();
            let mut numbers = Vec::new();
            for (program, name) in [(&player, "Server"), (&other, "Player 1")] {
                let side = json!({ "event": "side", "side": 1, "name": name });
                program.member.says(&side);
                let told = editor.hears();
                assert_eq!(told["name"], name);
                numbers.push(told["side"].clone());
            }
            assert_ne!(numbers[0], numbers[1]);
            editor
                .member
                .says(&json!({ "do": "go", "side": numbers[1], "how": "over" }));
            assert!(player.hears().is_null());
            assert_eq!(
                other.hears(),
                json!({ "do": "go", "side": 1, "how": "over" })
            );
            drop(player);
            assert_eq!(
                editor.hears(),
                json!({ "event": "gone", "side": numbers[0] })
            );
            drop(other);
            editor.hears();
        }
    }

    #[test]
    fn what_a_player_tells_is_given_its_file() {
        let relay = relay();
        let editor = One::of(&relay, json!({ "do": "debug" }));
        editor.member.says(&set(3));
        let player = One::of(&relay, json!({ "do": "plays" }));
        player
            .member
            .says(&json!({ "event": "side", "side": 1, "name": "Server" }));
        while !editor.hears().is_null() {}
        player
            .member
            .says(&json!({ "event": "line", "side": 1, "id": 7, "line": 4 }));
        assert_eq!(editor.hears()["line"], 4);
        player
            .member
            .says(&json!({ "event": "line", "side": 1, "id": 7, "line": 0 }));
        assert!(editor.hears()["problem"].is_string());
        player.member.says(
            &json!({ "event": "stopped", "side": 1, "why": "step", "frames": [
            { "script": "ServerScriptService.Main", "name": "go", "line": 4 },
            { "script": "Workspace.Copy.Main", "name": "", "line": 9, "of": 7 },
            { "script": "Workspace.Made", "name": "", "line": 2 },
        ] }),
        );
        let told = editor.hears();
        let file = json!("/g/Main.server.luau");
        assert_eq!(
            (&told["frames"][0]["file"], &told["frames"][0]["line"]),
            (&file, &json!(4))
        );
        assert_eq!(
            (&told["frames"][1]["file"], &told["frames"][1]["line"]),
            (&file, &json!(9))
        );
        assert!(told["frames"][2]["file"].is_null());
    }

    #[test]
    fn one_editor_debugs_and_all_goes_on_when_it_leaves() {
        let relay = relay();
        let editor = One::of(&relay, json!({ "do": "debug" }));
        let player = One::of(&relay, json!({ "do": "plays" }));
        player
            .member
            .says(&json!({ "event": "side", "side": 1, "name": "Server" }));
        let second = One::of(&relay, json!({ "do": "debug" }));
        assert!(second.hears()["problem"].is_string());
        second.member.says(&set(3));
        assert_eq!(player.hears()["breakpoints"], json!([]));
        assert!(player.hears().is_null());
        editor.member.says(&set(3));
        assert_eq!(player.hears()["breakpoints"][0]["id"], 7);
        drop(editor);
        assert_eq!(player.hears()["breakpoints"], json!([]));
        assert_eq!(
            player.hears(),
            json!({ "do": "go", "side": 1, "how": "on" })
        );
        let after = One::of(&relay, json!({ "do": "debug" }));
        assert_eq!(after.hears()["event"], "debugging");
        assert_eq!(after.hears()["name"], "Server");
    }
}
