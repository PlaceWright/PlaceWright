//! `placewright-cli pack <out> [--place <file>] [--side client|server] [--bundle]`: writes
//! the engine's own assets, and a place as a client is first told of it, as a pack.
//!
//! `placewright-cli serve <folder> [--port N]`: serves a folder on this machine over HTTP,
//! for reading a pack or a page from it during development.

use std::fmt::Write as _;
use std::path::Path;

use placewright_assets::{content, serve::StaticServer, write_bundle, write_folder};
use placewright_pack::{Pack, Sides};
use placewright_roles::BUILD_ID;

use crate::CliError;

/// The id the place is packed under: the game's one place, as the player and the
/// server number it until a project file names places.
const PLACE: u64 = 0;

/// Runs the command with the arguments after `pack`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let mut out = None;
    let mut place = None;
    let mut sides = Sides::BOTH;
    let mut bundle = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--place" => {
                place = Some(
                    rest.next()
                        .ok_or_else(|| CliError::usage("pack: `--place` needs a place file"))?,
                );
            }
            "--side" => {
                sides = match rest.next().map(String::as_str) {
                    Some("client") => Sides::CLIENT,
                    Some("server") => Sides::SERVER,
                    _ => return Err(CliError::usage("pack: `--side` is client or server")),
                }
            }
            "--bundle" => bundle = true,
            flag if flag.starts_with('-') => {
                return Err(CliError::usage(format!("pack: unknown option `{flag}`")));
            }
            path if out.is_none() => out = Some(path),
            extra => {
                return Err(CliError::usage(format!(
                    "pack: unexpected argument `{extra}`"
                )));
            }
        }
    }
    let Some(out) = out else {
        return Err(CliError::usage("pack: no folder or file to write to"));
    };
    let mut builder = content::engine().map_err(CliError::failed)?;
    if let Some(place) = place {
        let (mut model, report) = crate::load_place(place)?;
        crate::note_skipped(&report);
        content::add_place_view(&mut builder, PLACE, &mut model).map_err(CliError::failed)?;
        // Its view is the start place's, as the packager makes it.
        builder.alias(content::START_VIEW, &content::place_view_id(PLACE));
    }
    let pack = builder
        .build(BUILD_ID, sides)
        .map_err(|error| CliError::failed(error.to_string()))?;
    let misplaced = pack.index.misplaced();
    if !misplaced.is_empty() {
        return Err(CliError::failed(misplaced.join("\n")));
    }
    let path = Path::new(out);
    if bundle {
        write_bundle(&pack, path).map_err(CliError::failed)?;
    } else {
        write_folder(&pack, path).map_err(CliError::failed)?;
    }
    crate::print(&summary(out, &pack))
}

/// What the pack holds, one asset a line.
fn summary(out: &str, pack: &Pack) -> String {
    let sides = match (pack.index.sides.client, pack.index.sides.server) {
        (true, true) => "client and server",
        (true, false) => "client",
        _ => "server",
    };
    let stored: u64 = pack
        .index
        .pieces
        .values()
        .map(|piece| piece.stored_size)
        .sum();
    let mut text = format!(
        "{out}: build {}, for {sides}: {} assets in {} pieces, {stored} bytes\n",
        pack.index.build,
        pack.index.assets.len(),
        pack.index.pieces.len()
    );
    for (id, asset) in &pack.index.assets {
        let piece = &pack.index.pieces[&asset.piece];
        let _ = writeln!(
            text,
            "  {:<12} {:>8} bytes ({:>8} decoded)  {id}",
            asset.kind.name(),
            piece.stored_size,
            piece.size
        );
    }
    for (reference, id) in &pack.index.aliases {
        let _ = writeln!(text, "  {reference} stands for {id}");
    }
    text
}

/// Runs the command with the arguments after `serve`.
pub(crate) fn serve(args: &[String]) -> Result<(), CliError> {
    let mut folder = None;
    let mut port = 0;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--port" => {
                port = rest
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or_else(|| CliError::usage("serve: `--port` needs a number"))?;
            }
            flag if flag.starts_with('-') => {
                return Err(CliError::usage(format!("serve: unknown option `{flag}`")));
            }
            path if folder.is_none() => folder = Some(path),
            extra => {
                return Err(CliError::usage(format!(
                    "serve: unexpected argument `{extra}`"
                )));
            }
        }
    }
    let Some(folder) = folder else {
        return Err(CliError::usage("serve: no folder given"));
    };
    let server = StaticServer::start(Path::new(folder), port)
        .map_err(|error| CliError::failed(format!("cannot serve `{folder}`: {error}")))?;
    crate::print(&format!(
        "serving `{folder}` at {} until stopped\n",
        server.url()
    ))?;
    loop {
        std::thread::park();
    }
}
