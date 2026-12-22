//! Commands for working on PlaceWright itself, run through cargo. Each one runs a
//! script in `scripts/`, so a command is one line from any shell.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo web <place> [--dev] [--port N] [--no-open]
       (cargo run -p placewright-dev -- web <place> ...)

  web   build the browser client, serve the place on this machine and open it in
        the default browser; see scripts/play-web.sh";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some("web") => script("play-web.sh", arguments),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Runs one of the repo's scripts with the arguments given, and ends as it ends.
fn script(name: &str, arguments: impl Iterator<Item = String>) -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = Command::new(bash())
        .arg(root.join("scripts").join(name))
        .args(arguments)
        .status();
    match status {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1)),
        Err(error) => {
            eprintln!("placewright-dev: cannot run bash: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The shell the scripts are written for. On Windows that is Git's, found from where
/// git keeps its own programs: the `bash` found first there is often the one that
/// starts a Linux system instead.
fn bash() -> PathBuf {
    if cfg!(windows) {
        let git = Command::new("git").arg("--exec-path").output();
        if let Ok(git) = git {
            let programs = PathBuf::from(String::from_utf8_lossy(&git.stdout).trim());
            for folder in programs.ancestors() {
                let path = folder.join("bin").join("bash.exe");
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    PathBuf::from("bash")
}
