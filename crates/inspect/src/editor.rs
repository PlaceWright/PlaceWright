//! The editor's end beside each server of a game that it plays: what it is told of the running
//! tree, and what it changes there. See [`placewright_running`].

use std::path::PathBuf;
use std::sync::Arc;

use placewright_native::clock::GameClock;
use placewright_player::tool::{OfServers, ServerTool, Started};
use placewright_running::{Line, Telling};
use placewright_script::Runtime;
use placewright_server::host::Beside;
use placewright_server::server::GameServer;

/// What is beside the servers, and the editor beside that.
struct WithEditor {
    tool: ServerTool,
    /// The file that says where the editor is.
    file: PathBuf,
}

/// Has the editor that wrote `file` see the servers that `tool` is beside, of the place it
/// plays.
pub fn with_editor(tool: ServerTool, file: PathBuf) -> ServerTool {
    Arc::new(WithEditor { tool, file })
}

impl OfServers for WithEditor {
    fn before(&self, runtime: &Runtime, place: &str, clock: &GameClock) {
        runtime.note_makers();
        self.tool.before(runtime, place, clock);
    }

    fn started(&self, started: Started<'_>) -> Box<dyn Beside> {
        // The game's other places are not open in the editor.
        let is_shown = started.alone.copy.is_some();
        let numbers = is_shown.then(|| started.numbers.clone());
        let tool = self.tool.started(started);
        let Some(numbers) = numbers else {
            return tool;
        };
        match Line::connect(&self.file) {
            Ok(line) => Box::new(Shown {
                tool,
                start: Some((line, numbers)),
                telling: None,
            }),
            Err(why) => {
                eprintln!("placewright-dev-player: warning: {why}");
                tool
            }
        }
    }
}

type Numbers = std::collections::HashMap<placewright_core::InstanceId, u64>;

struct Shown {
    tool: Box<dyn Beside>,
    start: Option<(Line, Numbers)>,
    telling: Option<Telling>,
}

impl Beside for Shown {
    fn turn(&mut self, server: &GameServer) {
        self.tool.turn(server);
        let runtime = server.runtime();
        if let Some((line, numbers)) = self.start.take() {
            let model = runtime.model().borrow();
            self.telling = Some(Telling::new(line, &model, numbers));
        }
        if let Some(telling) = &mut self.telling {
            telling.turn(&mut runtime.model().borrow_mut(), |model, id| {
                runtime.maker_in(model, id)
            });
        }
    }
}
