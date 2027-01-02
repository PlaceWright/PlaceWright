//! The headless command.
//!
//! Arguments are parsed by hand: a few commands with a flag or two do not earn a
//! dependency. To add a command, write a module with a `command(&[String])` function
//! and add one arm to the match in [`run`].

mod assets;
mod dev;
mod flags;
mod folder;
mod headless;
mod merge;
mod pack;
mod project;
mod run;
mod sourcemap;
mod store_page;
mod stories;
mod subscriptions;
mod test;
mod tree;
mod upload;

use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;
use std::rc::Rc;

use placewright_core::DataModel;
use placewright_place::SkipReason;
use placewright_project::{Alone, Opened};

const USAGE: &str = "\
usage: placewright-cli <command> [arguments]

commands:
  tree <place> [--properties]   print the instance tree of a place
  run <place> [--script <file.luau>]... [--steps N] [--timeout <seconds>]
      [--animation <id>=<file.rbxm>]...
                                load a place, start its scripts and the given
                                scripts, and step the scheduler N times (default 60).
                                A script that runs for longer than the timeout
                                without yielding is stopped (default 10, 0 for
                                no limit). Each --animation makes an animation
                                file loadable under an AnimationId
  test [<placewright.toml | place | package>] [--place <id>]
      [--filter <text>]... [--test <Class.method>]... [--tag <tag>]...
      [--exclude-tag <tag>]... [--bail] [--list] [--json] [--junit <file>]
      [--test-timeout <seconds>] [--size <width>x<height>]
                                run the Lunit tests of a roblox-ts game, or of a
                                package by its package.json, and say how each
                                ended. With no path it is what the current folder
                                holds. Exits with 1 if one failed, and 2 if
                                nothing could be tested. --filter takes the tests
                                whose name has the text in it, --list names them
                                and runs none, --bail stops at the first that
                                fails. --json writes a line of JSON for each,
                                --junit a file for build servers. A test may take
                                30 seconds of the game's time unless
                                --test-timeout says otherwise
  dev [<placewright.toml | place>] [--place <id>] [--clients <n>]
      [--lag <ms>] [--player <file>] [--trust | --no-compile]
      [--wait-for-debugger] [-- <player options>]
                                play a game from its source in a window, and
                                start it again when a file it is made of is
                                saved (default: the placewright.toml here). F8
                                in the window opens the inspector. --clients
                                opens a window for each of up to 8 players, side
                                by side; --lag adds so many milliseconds to the
                                way to the server and back. A
                                roblox-ts project is compiled as it is saved, by
                                its own compiler, once you trust its folder:
                                --trust says so without being asked, and
                                --no-compile leaves it to a compiler that you run
                                yourself. --wait-for-debugger starts the game
                                once a code editor has said where its scripts
                                stop, or after 10 seconds. What comes
                                after -- is for placewright-player, {player} in
                                it being the player's number; --player names
                                another one to run
  sourcemap [<placewright.toml | place>] [--place <id>] [--output <file>]
      [--include-non-scripts]
                                write which file each script of a place came
                                from, for a Luau language server to complete
                                by. --include-non-scripts has the rest of the
                                place in it too
  stories [<placewright.toml | place | package>] [<story>] [--place <id>]
      [--size <width>x<height>]... [--set <control>=<value>]...
      [--list | --screenshot <folder>]
                                show the interface stories of a game in a window:
                                each module whose name ends in .story, at several
                                sizes, with its controls, and loaded again when
                                a file is saved. --set sets a control, one in a
                                group as Group.Name. --list names the stories.
                                --screenshot writes a picture of each size of the
                                story, or of every story, with no window, and
                                exits with 1 if one went wrong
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
  export <placewright.toml | .project.json> [--place <id>]
      [--user <id> | --group <id>] <file>
                                write a place that is a project folder as one
                                place file, over any file there: binary if its
                                name ends in .rbxl, XML if in .rbxlx. Of a game
                                with several places it is the start place, unless
                                --place gives another's id. The game's own assets
                                are named by the ids they were uploaded under, to
                                the user or group given if there are several
  merge-file [--path <name>] <common> <ours> <theirs>
                                join what two sides made of a world file, instance
                                by instance and property by property, and write it
                                over ours. Where both changed one thing, ours stays
                                as it was and what clashes is said. The kind of file
                                is told by the ending of ours, or by --path's, which
                                git gives: a .model.json, .meta.json, .project.json,
                                .rbxm or .rbxmx
  check <placewright.toml | place>
                                read a project file and its places, or a place
                                alone, and say what they hold: services,
                                scripts, and each asset reference with what
                                stands for it in a pack
  assets <placewright.toml>     list the project's assets, what uses each, and those
                                that are used nowhere
  assets rename <placewright.toml> <path> <new path>
                                give a file of the assets folder another path, in
                                every source file that names it too
  assets upload <placewright.toml> [--user <id> | --group <id>] [--place <id>]
      [--file <path>]... [--id <path>=<id>]... [--anew <path>]...
      [--key-name <name>] [--yes]
                                say which files that the game names by their paths
                                are not on Roblox as they are here, and with --yes
                                send them, to be owned by that user or group.
                                --place takes what one place names, and --file the
                                files named. --id gives the id of a file that is
                                there already, and --anew sends one that was
                                refused or may be there. The key is one the wizard
                                keeps, or PLACEWRIGHT_ROBLOX_API_KEY
  assets write-ids <placewright.toml> [--user <id> | --group <id>] [--yes]
                                say where the source files name an uploaded file by
                                its path, and with --yes write its id there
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
  cancel-subscriptions <placewright.toml> [--yes]
                                say how many subscriptions begun in the single-player
                                game may still be charged for, and with --yes cancel
                                them all at PayPal. Its secret is given as
                                PLACEWRIGHT_PAYPAL_SECRET. A hosted game's are
                                cancelled by its server's `subscriptions cancel-all`
  build-id                      print this build's id, which the runtimes and
                                every pack this packager makes must match
  serve <folder> [--port N]     serve a folder over HTTP on 127.0.0.1 until
                                stopped, for reading a pack from it
  help                          print this text

<place> is a binary (.rbxl) or XML (.rbxlx) place file, or a Rojo project: its
.project.json, or a folder with a default.project.json.";

/// Why the command stopped.
#[derive(Debug)]
pub(crate) enum CliError {
    /// The arguments are wrong. The usage text is printed after the message.
    Usage(String),
    /// The arguments are fine and the work failed.
    Failed(String),
    /// Nothing could be tested, which is not to be taken for a test that failed.
    Untested(String),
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
            CliError::Usage(message) | CliError::Failed(message) | CliError::Untested(message) => {
                f.write_str(message)
            }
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
                CliError::Untested(_) => ExitCode::from(2),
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
        "test" => test::command(rest),
        "dev" => dev::command(rest),
        "stories" => stories::command(rest),
        "tree" => tree::command(rest),
        "sourcemap" => sourcemap::command(rest),
        "pack" => pack::command(rest),
        "serve" => pack::serve(rest),
        "import" => folder::import(rest),
        "export" => folder::export(rest),
        "merge-file" => merge::command(rest),
        "assets" => assets::command(rest),
        "check" => project::check(rest),
        "build" => project::build(rest),
        "upload" => upload::command(rest),
        "cancel-subscriptions" => subscriptions::command(rest),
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

/// Opens a place, saying on standard error what is to be warned of. Every command that
/// takes a place goes through here.
pub(crate) fn load_place(alone: &Alone) -> Result<DataModel, CliError> {
    Ok(open_place(alone)?.model)
}

/// The same, with the files that its instances came from.
pub(crate) fn open_place(alone: &Alone) -> Result<Opened, CliError> {
    let classes = Rc::new(placewright_classdata::class_db());
    let opened = alone
        .open(&classes)
        .map_err(|problem| CliError::failed(problem.to_string()))?;
    for warning in &opened.warnings {
        eprintln!("placewright: warning: {warning}");
    }
    note_skipped(&opened);
    Ok(opened)
}

/// Says on standard error what the loader left out, in one line.
fn note_skipped(opened: &Opened) {
    if opened.skipped.is_empty() {
        return;
    }
    let list: Vec<String> = opened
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
