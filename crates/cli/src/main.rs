//! The headless command.
//!
//! Arguments are parsed by hand: a few commands with a flag or two do not earn a
//! dependency. To add a command, write a module with a `command(&[String])` function
//! and add one arm to the match in [`run`].

mod flags;
mod folder;
mod pack;
mod project;
mod run;
mod store_page;
mod tree;
mod upload;

use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;
use std::rc::Rc;

use placewright_core::DataModel;
use placewright_place::{Report, SkipReason};

const USAGE: &str = "\
usage: placewright-cli <command> [arguments]

commands:
  tree <place> [--properties]   print the instance tree of a place file
  run <place> [--script <file.luau>]... [--steps N] [--timeout <seconds>]
      [--animation <id>=<file.rbxm>]...
                                load a place, start its scripts and the given
                                scripts, and step the scheduler N times (default 60).
                                A script that runs for longer than the timeout
                                without yielding is stopped (default 10, 0 for
                                no limit). Each --animation makes an animation
                                file loadable under an AnimationId
  pack <out> [--place <place>] [--side client|server] [--bundle]
                                write the engine's own images, rig and clips,
                                and the place as a client is first shown it, as
                                a pack: a folder, or one .pwpack file with
                                --bundle. --side keeps what one side carries
  import <place> <folder> [--group-loose-parts] [--over] [--list]
                                write a place file out as a project folder in
                                Rojo's format, which must be new or empty.
                                --over writes over the files of one that is not,
                                and removes none. --list names the files that
                                would be written and writes nothing.
                                --group-loose-parts puts the parts directly in
                                Workspace in one model
  export <placewright.toml | .project.json> [--place <id>] <file>
                                write a place that is a project folder as one
                                place file, over any file there: binary if its
                                name ends in .rbxl, XML if in .rbxlx. Of a game
                                with several places it is the start place, unless
                                --place gives another's id
  check <placewright.toml | place>
                                read a project file and its places, or a place
                                file alone, and say what they hold: services,
                                scripts, and each asset reference with what
                                stands for it in a pack
  build <placewright.toml> [--out <folder>] [--runtimes <folder>]
      [--free-number [--key <file>]]
                                bake the project's places and the engine's own
                                assets into packs, and make the outputs it asks
                                for from them and the prebuilt runtimes, under
                                <folder> (default: build beside the project).
                                The runtimes are looked for in runtimes beside
                                this program unless --runtimes names a folder;
                                an output whose runtime is missing is skipped.
                                --free-number asks Google Play for a build number
                                that is free, if it has the project's or a higher
                                one; the project file stays as it is
  upload <placewright.toml> [--key <file>] [--out <folder>] [--runtimes <folder>]
      [--notes <text>] [--public [--part <percent>]] [--anew]
                                send the built bundles to Google Play, each to
                                its own app, and release them to its internal
                                testers; --public releases to every player
                                instead, or with --part to so many in 100 of
                                them. --notes is what is new, for who gets it.
                                --anew sends it even while Google looks at an
                                earlier change, which then begins again. The key
                                is the JSON file of the account with Admin on
                                the app, or PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY
  store-page <placewright.toml> [--runtimes <folder>]
      [--send [--key <file>] [--replace] [--anew]]
                                make what the game's page in Google Play needs and
                                does not have: the privacy policy, screenshots from
                                the game, the icon and the banner, in store-page
                                beside the project, and say what is still missing.
                                --send sends the page to each app, by the key that
                                upload has. --replace lets it take the place of
                                what somebody put there in Play Console
  build-id                      print this build's id, which the runtimes and
                                every pack this packager makes must match
  serve <folder> [--port N]     serve a folder over HTTP on 127.0.0.1 until
                                stopped, for reading a pack from it
  help                          print this text

<place> is a binary (.rbxl) or XML (.rbxlx) place file.";

/// Why the command stopped.
#[derive(Debug)]
pub(crate) enum CliError {
    /// The arguments are wrong. The usage text is printed after the message.
    Usage(String),
    /// The arguments are fine and the work failed.
    Failed(String),
}

impl CliError {
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        CliError::Usage(message.into())
    }

    pub(crate) fn failed(message: impl Into<String>) -> Self {
        CliError::Failed(message.into())
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Usage(message) | CliError::Failed(message) => f.write_str(message),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright: {error}");
            match error {
                CliError::Usage(_) => {
                    eprintln!("{USAGE}");
                    ExitCode::from(2)
                }
                CliError::Failed(_) => ExitCode::from(1),
            }
        }
    }
}

/// Runs the command the arguments name.
fn run(args: &[String]) -> Result<(), CliError> {
    let Some((command, rest)) = args.split_first() else {
        return Err(CliError::usage("no command given"));
    };
    match command.as_str() {
        "run" => run::command(rest),
        "tree" => tree::command(rest),
        "pack" => pack::command(rest),
        "serve" => pack::serve(rest),
        "import" => folder::import(rest),
        "export" => folder::export(rest),
        "check" => project::check(rest),
        "build" => project::build(rest),
        "upload" => upload::command(rest),
        "store-page" => store_page::command(rest),
        "build-id" => print(&format!("{}\n", placewright_roles::BUILD_ID)),
        "help" | "--help" | "-h" => print(&format!("{USAGE}\n")),
        "--version" | "-V" => print(&format!("placewright {}\n", env!("CARGO_PKG_VERSION"))),
        other => Err(CliError::usage(format!("unknown command `{other}`"))),
    }
}

/// Writes to standard output. A reader that has gone away (`| head`) is not an error.
pub(crate) fn print(text: &str) -> Result<(), CliError> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(CliError::failed(format!("cannot write output: {error}"))),
    }
}

/// The bytes of a file the command line names.
pub(crate) fn read_file(path: &str) -> Result<Vec<u8>, CliError> {
    placewright_assets::disk::read(path).map_err(CliError::failed)
}

/// Reads and loads a place file. Every command that takes a place goes through here.
pub(crate) fn load_place(path: &str) -> Result<(DataModel, Report), CliError> {
    let bytes = read_file(path)?;
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load_with_report(&bytes, &classes)
        .map_err(|error| CliError::failed(format!("cannot load `{path}`: {error}")))
}

/// Says on standard error what the loader left out, in one line.
pub(crate) fn note_skipped(report: &Report) {
    if report.skipped.is_empty() {
        return;
    }
    let list: Vec<String> = report
        .skipped
        .iter()
        .map(|skipped| {
            let why = match skipped.reason {
                SkipReason::NotAService => "not a service",
                SkipReason::UnknownClass => "unknown class",
            };
            format!("[{}] {} ({why})", skipped.class, skipped.name)
        })
        .collect();
    eprintln!(
        "placewright: note: left out {} instance(s): {}",
        list.len(),
        list.join(", ")
    );
}
