//! The server executable started with no command, as a double-click starts it. With
//! `server.toml` beside it, it does what that folder is for: the command the file's
//! `command` names, `run` without one, with the file's settings. Once it serves it
//! says in plain words where players join and how to stop it. If it cannot start it
//! says why and, when a person is at its window, waits for Enter, so the window stays
//! open to be read. With no `server.toml` it prints its usage, as before.

use std::io::{BufRead, IsTerminal};
use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Condvar, Mutex, OnceLock};

use crate::commands::run::{self, Command};

/// What the banner says, known once the start has read `server.toml`.
struct Started {
    command: Command,
    game: Option<String>,
    server_host: Option<String>,
}

static STARTED: OnceLock<Started> = OnceLock::new();

/// Starts the command `server.toml` beside this program names; with none there,
/// prints `usage`.
pub fn start(usage: &str) -> ExitCode {
    let config = std::env::current_exe()
        .ok()
        .map(|program| program.with_file_name(run::CONFIG_FILE))
        .filter(|config| config.is_file());
    let Some(config) = config else {
        eprintln!("placewright-server: no command given\n\n{usage}");
        return ExitCode::from(2);
    };
    match serve(&config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright-server: {error}");
            eprintln!(
                "\nThe server did not start. Its settings are in `{}`.",
                config.display()
            );
            wait_for_enter();
            ExitCode::from(1)
        }
    }
}

fn serve(config: &Path) -> Result<(), String> {
    let started = read(config)?;
    let command = started.command;
    let _ = STARTED.set(started);
    let options = run::parse(command, &[])?;
    match command {
        Command::Run => run::run(&options),
        Command::Coordinator => run::coordinator(&options),
        Command::Agent => run::agent(&options),
    }
}

/// The fields of `server.toml` the start and its banner need: `command`, and the
/// game's name from the pack `pack` names.
fn read(config: &Path) -> Result<Started, String> {
    let shown = config.display();
    let text = std::fs::read_to_string(config)
        .map_err(|error| format!("cannot read `{shown}`: {error}"))?;
    let document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            format!("`{shown}` is not TOML: {}", error.message())
        })?;
    let command = match document.get("command").map(|item| item.as_str()) {
        None => Command::Run,
        Some(Some("run")) => Command::Run,
        Some(Some("coordinator")) => Command::Coordinator,
        Some(Some("agent")) => Command::Agent,
        Some(_) => {
            return Err(format!(
                "`{shown}`: `command` must be \"run\", \"coordinator\" or \"agent\""
            ))
        }
    };
    let folder = config.parent().unwrap_or(Path::new(""));
    let game = document
        .get("pack")
        .and_then(|item| item.as_str())
        .and_then(|pack| crate::commands::pack::game_of(&folder.join(pack)));
    let server_host = document
        .get("server-host")
        .and_then(|item| item.as_str())
        .map(str::to_owned);
    Ok(Started {
        command,
        game,
        server_host,
    })
}

/// Says, once the coordinator serves at `url`, where players join and how to stop
/// it, if this process was started with no command.
pub fn serving(url: &str) {
    let Some(started) = STARTED.get() else {
        return;
    };
    let (scheme, bound) = url.split_once("://").unwrap_or(("https", url));
    let Ok(bound) = bound.parse::<SocketAddr>() else {
        return;
    };
    let port = bound.port();
    let mut lines = vec![match &started.game {
        Some(game) => format!("{game} is being served."),
        None => "The game is being served.".to_owned(),
    }];
    if bound.ip().is_loopback() {
        lines.push(format!("Players on this machine join at {url}."));
        lines.push(format!(
            "Only this machine can reach it: listen in server.toml is {bound}, which is this \
             machine's own address."
        ));
        let more = if started.command == Command::Run {
            ", server-bind to 0.0.0.0, and server-host to the host or address players reach \
             this machine by"
        } else {
            ""
        };
        lines.push(format!(
            "To host for players on other machines, set listen to 0.0.0.0:{port}{more}."
        ));
    } else {
        let host = match (&started.server_host, bound.ip().is_unspecified()) {
            (Some(host), true) => host.clone(),
            (None, true) => "<this machine's address>".to_owned(),
            (_, false) => bound.ip().to_string(),
        };
        lines.push(format!(
            "Players join at {scheme}://{host}:{port}, as the client's join.toml says."
        ));
        lines.push(format!(
            "The firewall must let in TCP to port {port}, and UDP to the game servers' ports."
        ));
    }
    banner(&lines);
}

/// Says, once an agent started with no command serves, what it is for and how to stop
/// it.
pub fn joining(coordinator: &str) {
    if STARTED.get().is_none() {
        return;
    }
    banner(&[format!(
        "This machine runs game servers for the coordinator at {coordinator}."
    )]);
}

fn banner(lines: &[String]) {
    let mut text = String::from("\n");
    for line in lines {
        text.push_str(&format!("  {line}\n"));
    }
    text.push_str("  Close this window or press Ctrl+C to stop.\n");
    eprintln!("{text}");
}

/// Whether the stop's thread reads standard input, and how many lines it has read
/// that were not `stop`: once it reads, the wait for Enter hears Enter through it.
struct Input {
    taken: bool,
    lines: u64,
}

static INPUT: Mutex<Input> = Mutex::new(Input {
    taken: false,
    lines: 0,
});
static HEARD: Condvar = Condvar::new();

/// Standard input is read by the stop's thread from now on.
pub fn input_taken() {
    INPUT.lock().unwrap_or_else(|p| p.into_inner()).taken = true;
}

/// The stop's thread read a line that was not `stop`.
pub fn line_heard() {
    INPUT.lock().unwrap_or_else(|p| p.into_inner()).lines += 1;
    HEARD.notify_all();
}

/// Waits for Enter when a person is at the window: standard input is a terminal.
/// Piped input, as tests, launchers and services give, is never waited on.
fn wait_for_enter() {
    if !std::io::stdin().is_terminal() {
        return;
    }
    eprintln!("Press Enter to close this window.");
    let mut input = INPUT.lock().unwrap_or_else(|p| p.into_inner());
    if input.taken {
        let seen = input.lines;
        while input.lines == seen {
            input = HEARD.wait(input).unwrap_or_else(|p| p.into_inner());
        }
    } else {
        drop(input);
        let _ = std::io::stdin().lock().read_line(&mut String::new());
    }
}
