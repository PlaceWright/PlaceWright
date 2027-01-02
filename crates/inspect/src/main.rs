//! `placewright-dev-player <place> [options of placewright-player] [--serve <file> |
//! --with <file> --player <n> --of <n>] [--lag <ms>] [--link <file>] [--editor <file>]
//! [--inspect] [--theme dark|light]`:
//! the player that `placewright-cli dev` runs. It is part of PlaceWright and of no game.
//!
//! By itself it is a game played in one window. With `--serve` it has the servers of a game
//! alone, and writes where they are to the file, which each window is then started `--with`.
//! `--link` names the file of `dev`'s link, over which a code editor stops scripts at a line,
//! and `--editor` that of PlaceWright's editor, which shows the tree of the place it plays.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use placewright_inspect::debug::Debugger;
use placewright_inspect::wire::{self, Meeting};
use placewright_inspect::{with_editor, Hub, Inspector, Options};
use placewright_native::clock::GameClock;
use placewright_player::tool::{ServerTool, Tile, Tools};

#[derive(Default)]
struct Asked {
    serve: Option<PathBuf>,
    with: Option<PathBuf>,
    player: Option<u32>,
    of: Option<u32>,
    lag: Duration,
    link: Option<PathBuf>,
    editor: Option<PathBuf>,
    inspector: Options,
    /// What is the player's own.
    rest: Vec<String>,
}

impl Asked {
    /// What is beside the servers, with the editor beside it if that is to see them.
    fn beside(&self, tool: ServerTool) -> ServerTool {
        match &self.editor {
            Some(file) => with_editor(tool, file.clone()),
            None => tool,
        }
    }
}

fn asked(args: impl Iterator<Item = String>) -> Result<Asked, String> {
    let mut asked = Asked::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("`{arg}` needs a value"));
        let number = |text: String| {
            let number = text.parse::<u32>().ok().filter(|n| *n > 0);
            number.ok_or(format!("`{text}` is not a number from 1"))
        };
        match arg.as_str() {
            "--serve" => asked.serve = Some(value()?.into()),
            "--with" => asked.with = Some(value()?.into()),
            "--player" => asked.player = Some(number(value()?)?),
            "--of" => asked.of = Some(number(value()?)?),
            "--lag" => {
                let lag = value()?;
                let lag = lag.parse().map_err(|_| "`--lag` needs milliseconds")?;
                asked.lag = Duration::from_millis(lag);
            }
            "--link" => asked.link = Some(value()?.into()),
            "--editor" => asked.editor = Some(value()?.into()),
            "--inspect" => asked.inspector.open = true,
            "--theme" => {
                asked.inspector.dark = Some(match value()?.as_str() {
                    "dark" => true,
                    "light" => false,
                    _ => return Err("`--theme` is `dark` or `light`".to_owned()),
                });
            }
            _ => asked.rest.push(arg),
        }
    }
    Ok(asked)
}

fn main() -> ExitCode {
    let asked = match asked(std::env::args().skip(1)) {
        Ok(asked) => asked,
        Err(error) => {
            eprintln!("placewright-dev-player: {error}");
            return ExitCode::from(2);
        }
    };
    let debugger = asked.link.as_deref().and_then(|link| {
        let connected = Debugger::connect(link);
        let note = |why: &String| {
            eprintln!("placewright-dev-player: note: no breakpoint stops this game: {why}");
        };
        connected.inspect_err(note).ok()
    });
    if let Some(file) = &asked.serve {
        let clock = GameClock::default();
        let hub = Hub::apart(clock.clone(), debugger);
        let tool = asked.beside(hub.server_tool());
        return placewright_player::serve_with(&asked.rest, tool, asked.lag, &clock, |join| {
            let (inspector, secret) = wire::listen(&hub)?;
            let meeting = Meeting {
                join,
                inspector,
                secret,
            };
            meeting.write(file)
        });
    }
    match tools(&asked, debugger) {
        Ok(tools) => placewright_player::main_with(asked.rest, tools),
        Err(error) => {
            eprintln!("placewright-dev-player: {error}");
            ExitCode::FAILURE
        }
    }
}

fn tools(asked: &Asked, debugger: Option<Debugger>) -> Result<Tools, String> {
    let Some(file) = &asked.with else {
        let (hub, servers) = Hub::here(debugger.clone());
        let window = Inspector::new(hub.link(1), 1, false, asked.inspector);
        let window = window.debugging(debugger);
        return Ok(Tools {
            servers: Some(asked.beside(servers)),
            window: Some(Box::new(window)),
            lag: asked.lag,
            ..Tools::default()
        });
    };
    let meeting = Meeting::read(file)?;
    let number = asked.player.unwrap_or(1);
    let link = wire::connect(&meeting, number)?;
    let window = Inspector::new(link, number, true, asked.inspector).debugging(debugger);
    Ok(Tools {
        window: Some(Box::new(window)),
        join: Some(meeting.join),
        player: Some(number),
        title: Some(format!("Player {number} - PlaceWright")),
        tile: asked.of.map(|of| Tile {
            number: number - 1,
            of,
        }),
        ..Tools::default()
    })
}
