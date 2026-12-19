//! Puts PlaceWright's mark and version on a release's Windows executables, with the
//! packager's own `editpe` functions, as the packager does a game's exes:
//!
//! `cargo run --release -p placewright-wizard --example stamp -- <version> <exe>... [--ico <file>]`
//!
//! Each exe is given the mark as its main icon and version information naming it by
//! its file name without `.exe`, at `version`. `--ico` also writes the mark as an icon
//! file, for the installer. `scripts/release.sh` runs it.

use std::path::Path;
use std::process::ExitCode;

use placewright_packager::{icon, version};

const ICON: &[u8] = include_bytes!("../icon/placewright.png");

fn stamp(exe: &Path, number: &str) -> Result<(), String> {
    let name = exe
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("the exe has no name")?;
    let bytes = std::fs::read(exe).map_err(|error| error.to_string())?;
    let bytes = icon::set_exe_icon(&bytes, ICON)?;
    let bytes = version::set_exe_version(&bytes, name, number)?;
    std::fs::write(exe, bytes).map_err(|error| error.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((number, rest)) = args.split_first() else {
        eprintln!("usage: stamp <version> <exe>... [--ico <file>]");
        return ExitCode::from(2);
    };
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        let result = if arg == "--ico" {
            match rest.next() {
                Some(file) => std::fs::write(file, icon::ico(ICON, 256))
                    .map_err(|error| format!("{file}: {error}")),
                None => Err("--ico needs a file".to_owned()),
            }
        } else {
            stamp(Path::new(arg), number).map_err(|error| format!("{arg}: {error}"))
        };
        if let Err(error) = result {
            eprintln!("stamp: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
