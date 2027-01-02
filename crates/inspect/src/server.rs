//! A game server's end of the inspector. It lives on the server's thread, and answers there
//! between two turns.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use placewright_core::InstanceId;
use placewright_player::tool::Started;
use placewright_project::{whole, Origin, Place, Source};
use placewright_script::Runtime;
use placewright_server::host::Beside;
use placewright_server::server::GameServer;

use crate::debug::Side as Scripts;
use crate::hub::{Asked, Hub};
use crate::look::Look;
use crate::remotes::Remotes;
use crate::say::{About, Answer, FromFile, What, Which};

/// How long after they were last asked for the remotes are still listened to.
const LISTENS: Duration = Duration::from_secs(10);

/// The containers whose contents are copied to each player, by where a copy is.
const COPIED: [(&str, &[&str]); 3] = [
    ("PlayerGui", &["StarterGui"]),
    ("Backpack", &["StarterPack"]),
    ("PlayerScripts", &["StarterPlayer", "StarterPlayerScripts"]),
];

pub(crate) struct ServerLook {
    hub: Hub,
    number: u64,
    asked: Receiver<Asked>,
    files: Files,
    /// Its scripts, if they may be stopped.
    scripts: Option<Rc<Scripts>>,
    /// While somebody looks at the remotes, and when they last did.
    remotes: Option<(Remotes, Instant)>,
}

struct Files {
    sources: HashMap<InstanceId, Source>,
    /// The file the whole place is in, and all that was in it.
    whole: Option<(PathBuf, HashSet<InstanceId>)>,
    /// As the paths of `sources` are: by its one true path, whatever it was opened by.
    folder: PathBuf,
}

impl ServerLook {
    pub fn new(hub: &Hub, started: Started<'_>, scripts: Option<Rc<Scripts>>) -> ServerLook {
        hub.set_clock(started.clock);
        let name = started.alone.name.clone();
        let (number, asked) = hub.add_server(started.place.0, name);
        ServerLook {
            hub: hub.clone(),
            number,
            asked,
            files: Files {
                sources: started.sources,
                whole: (started.file).map(|(file, all)| (whole(file), all)),
                folder: whole(&started.alone.folder),
            },
            scripts,
            remotes: None,
        }
    }

    fn answer(&mut self, server: &GameServer, what: &What) -> Answer {
        let runtime = server.runtime();
        if let What::Remotes { after } = what {
            let (remotes, last) =
                (self.remotes).get_or_insert_with(|| (Remotes::watch(runtime), Instant::now()));
            *last = Instant::now();
            return Answer::Remotes(remotes.after(*after));
        }
        let model = runtime.model().borrow();
        let look = Look {
            model: &model,
            net: &|id| server.net_name(id),
            named: &|name| server.named(name),
        };
        if let What::About(Which::Copy(path)) = what {
            let about = self.files.original(&look, path);
            let about = about.and_then(|id| self.with_file(&look, id));
            return Answer::About(about.map(Box::new));
        }
        match (what, look.answer(what)) {
            (What::About(which), Answer::About(Some(_))) => {
                let about = look.find(which).and_then(|id| self.with_file(&look, id));
                Answer::About(about.map(Box::new))
            }
            (_, answer) => answer,
        }
    }

    fn with_file(&self, look: &Look, id: InstanceId) -> Option<About> {
        let mut about = look.about(id)?;
        about.file = self.files.of(look, id).or_else(|| {
            let original = self.files.original(look, &about.path)?;
            self.files.of(look, original)
        });
        Some(about)
    }
}

impl Beside for ServerLook {
    fn turn(&mut self, server: &GameServer) {
        if let Some(scripts) = &self.scripts {
            scripts.turn(server.runtime());
        }
        while let Ok(asked) = self.asked.try_recv() {
            let answer = self.answer(server, &asked.what);
            self.hub.answer(asked.window, asked.number, answer);
        }
        let over = |(_, last): &(_, Instant)| last.elapsed() > LISTENS;
        if self.remotes.as_ref().is_some_and(over) {
            self.remotes = None;
            unwatch(server.runtime());
        }
    }
}

fn unwatch(runtime: &Runtime) {
    runtime.watch_remotes(None);
}

impl Drop for ServerLook {
    fn drop(&mut self) {
        self.hub.remove_server(self.number);
    }
}

impl Files {
    /// The file an instance came from, and where in it. A script is told by its text.
    fn of(&self, look: &Look, id: InstanceId) -> Option<FromFile> {
        let Some(source) = self.sources.get(&id) else {
            let whole = self.whole.as_ref().filter(|(_, all)| all.contains(&id));
            return whole.map(|(file, _)| FromFile {
                file: self.short(file),
                part: "part of it".to_owned(),
            });
        };
        let is_script = look.model.is_a(id, "LuaSourceContainer") == Ok(true);
        let text = source.of("Source").filter(|_| is_script);
        let origin = text.or_else(|| source.origins().last().cloned())?;
        Some(self.told(&origin))
    }

    fn told(&self, origin: &Origin) -> FromFile {
        let part = match &origin.place {
            Place::File | Place::FileName => "",
            Place::Model(_) => "part of it",
            Place::Json(_) | Place::JsonName(_) => "a node of it",
        };
        FromFile {
            file: self.short(&origin.file),
            part: part.to_owned(),
        }
    }

    /// A file by where it is in the game's folder.
    fn short(&self, file: &Path) -> String {
        let inside = file.strip_prefix(&self.folder);
        inside.unwrap_or(file).display().to_string()
    }

    /// What a player's own instance was copied from, by where it is.
    fn original(&self, look: &Look, path: &[String]) -> Option<InstanceId> {
        let (from, rest): (Vec<&str>, &[String]) = match path {
            [players, _, container, rest @ ..] if players == "Players" => {
                let (_, from) = COPIED.iter().find(|(copy, _)| copy == container)?;
                (from.to_vec(), rest)
            }
            [workspace, _, rest @ ..] if workspace == "Workspace" && !rest.is_empty() => {
                (vec!["StarterPlayer", "StarterCharacterScripts"], rest)
            }
            _ => return None,
        };
        let names = from[1..].iter().copied();
        let mut at = look.model.service(from[0])?;
        for name in names.chain(rest.iter().map(String::as_str)) {
            let children = look.model.children(at).ok()?;
            let is = |id: &&InstanceId| look.model.name(**id).is_ok_and(|it| *it == *name);
            at = *children.iter().find(is)?;
        }
        Some(at)
    }
}
