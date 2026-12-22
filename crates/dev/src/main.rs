//! Commands for working on PlaceWright itself, run through cargo, so a command is one
//! line from any shell.

use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus};
use std::time::Duration;

const USAGE: &str = "\
usage: cargo web <place> [--dev] [--port N] [--no-open]
       (cargo run -p placewright-dev -- web <place> ...)

  web   build the browser client, serve the place on this machine and open it in
        the default browser. Ctrl+C stops the server. --dev builds the debug
        client, --port names a port other than 8080, and --no-open leaves the
        browser alone";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some("web") => web(arguments.collect()),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Builds the browser client with `scripts/play-web.sh`, then serves the place and
/// opens the page. The server is started here, not by the script, so that it shares
/// this terminal and Ctrl+C stops it.
fn web(arguments: Vec<String>) -> ExitCode {
    let mut place = None;
    let mut port = 8080_u16;
    let mut open = true;
    let mut build = vec!["--no-serve".to_owned()];
    let mut rest = arguments.into_iter();
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "--dev" => build.push(argument),
            "--no-open" => open = false,
            "--port" => match rest.next().and_then(|port| port.parse().ok()) {
                Some(given) => port = given,
                None => return usage(),
            },
            _ => place = Some(argument),
        }
    }
    let Some(place) = place else {
        return usage();
    };
    build.push(place.clone());

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let built = Command::new(bash())
        .arg(root.join("scripts/play-web.sh"))
        .args(build)
        .status();
    match built {
        Ok(status) if status.success() => {}
        Ok(status) => return code(status),
        Err(error) => {
            eprintln!("placewright-dev: cannot run bash: {error}");
            return ExitCode::FAILURE;
        }
    }

    // This program is <target>/<profile>/placewright-dev, and the script builds the
    // server for release into the same target folder.
    let target = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.parent()?.to_owned()));
    let Some(target) = target else {
        eprintln!("placewright-dev: cannot tell where the target folder is");
        return ExitCode::FAILURE;
    };
    let server = Command::new(target.join("release/placewright-server"))
        .arg("run")
        .arg(&place)
        .args(["--plain-http", "--listen", &format!("127.0.0.1:{port}")])
        .arg("--web-root")
        .arg(target.join("web"))
        .spawn();
    let mut server = match server {
        Ok(server) => server,
        Err(error) => {
            eprintln!("placewright-dev: cannot start the server: {error}");
            return ExitCode::FAILURE;
        }
    };

    // The page is opened once the server answers, and not at all if it stops first.
    let url = format!("http://localhost:{port}/?join");
    loop {
        if let Ok(Some(status)) = server.try_wait() {
            return code(status);
        }
        if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("placewright-dev: {url}  (Ctrl+C stops the server)");
    if open {
        browse(&url);
    }
    match server.wait() {
        Ok(status) => code(status),
        Err(_) => ExitCode::FAILURE,
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// Ends as the program that was run ended.
fn code(status: ExitStatus) -> ExitCode {
    if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
    }
}

/// Opens an address in the default browser.
fn browse(url: &str) {
    let opened = if cfg!(windows) {
        Command::new("cmd").args(["/c", "start", "", url]).status()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(url).status()
    } else {
        Command::new("xdg-open").arg(url).status()
    };
    if !opened.is_ok_and(|status| status.success()) {
        eprintln!("placewright-dev: could not open the browser; open {url} by hand");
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
