//! Baking a project into packs: each place's scripts to Luau bytecode, the place to
//! the snapshot its game server reads and the view a client is first shown, the
//! engine's own originals in place of Roblox's defaults, and the client's and the
//! server's packs cut from one.

use std::path::{Path, PathBuf};

use placewright_assets::content;
use placewright_core::{DataModel, Value};
use placewright_pack::{Index, Pack, Side, Sides};

use crate::project::Project;
use crate::report::{self, PlaceReport};

/// How far a build has got: step `step` of `steps`, doing `what`.
#[derive(Clone, Copy, Debug)]
pub struct Progress<'a> {
    pub step: usize,
    pub steps: usize,
    pub what: &'a str,
}

/// What a build made.
#[derive(Clone, Debug)]
pub struct Built {
    /// Both sides' pack, which single player reads.
    pub game: Pack,
    /// The pack a client reads: no server scripts and no baked place.
    pub client: Pack,
    /// The pack a game server reads: no images and no sounds.
    pub server: Pack,
    /// What each place holds, in the project's order.
    pub places: Vec<PlaceReport>,
}

/// The id every content id the packager writes starts with. An asset under any
/// other would be someone else's.
pub const OWN_SCHEME: &str = "placewright://";

/// Bakes a project into packs, stamped with `build_id`, saying each step to
/// `progress` before it is taken.
pub fn build(
    project: &Project,
    build_id: &str,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Built, String> {
    let steps = 2 + 2 * project.places.len();
    let mut step = 0;
    let mut say = |what: &str| {
        step += 1;
        progress(Progress { step, steps, what });
    };

    say("the engine's own images, rig and animations");
    let mut builder = content::engine()?;

    let mut places = Vec::new();
    for entry in &project.places {
        let path = project.place_path(entry);
        say(&format!(
            "reading place {} from {}",
            entry.id,
            path.display()
        ));
        let (mut model, report) = report::inspect(&path)?;
        say(&format!("baking place {}", entry.id));
        compile_scripts(&mut model).map_err(|error| format!("{}: {error}", path.display()))?;
        content::add_place(&mut builder, entry.id, &mut model)?;
        content::add_place_view(&mut builder, entry.id, &mut model)?;
        places.push(report);
    }

    content::set_start(&mut builder, project.start_place().id);
    builder.set_game(&project.name);

    say("making the client's and the server's packs");
    let game = builder
        .build(build_id, Sides::BOTH)
        .map_err(|error| error.to_string())?;
    let client = game.subset(Side::Client);
    let server = game.subset(Side::Server);
    for pack in [&game, &client, &server] {
        let wrong = check(&pack.index);
        if !wrong.is_empty() {
            return Err(wrong.join("\n"));
        }
    }
    Ok(Built {
        game,
        client,
        server,
        places,
    })
}

/// What is wrong with a pack the packager made: an asset of a kind none of its
/// sides carries, or an asset that is not under the engine's own ids. Empty for a
/// pack that is right.
pub fn check(index: &Index) -> Vec<String> {
    let mut wrong = index.misplaced();
    for id in index.assets.keys() {
        if !id.starts_with(OWN_SCHEME) {
            wrong.push(format!(
                "`{id}` is not one of the engine's own assets, so the pack may not carry it"
            ));
        }
    }
    wrong
}

/// Compiles every script's source to bytecode in its place, so that the source
/// itself goes into no pack. Returns how many were compiled. A script that does
/// not compile is an error naming it.
pub fn compile_scripts(model: &mut DataModel) -> Result<usize, String> {
    let scripts: Vec<_> = model
        .descendants(model.root())
        .unwrap_or_default()
        .into_iter()
        .filter(|&id| {
            matches!(
                model.class_name(id).as_deref(),
                Ok("Script" | "LocalScript" | "ModuleScript")
            )
        })
        .collect();
    let mut compiled = 0;
    for id in scripts {
        let source = model.properties(id).ok().and_then(|mut properties| {
            properties.find_map(|(name, value)| (name == "Source").then(|| value.clone()))
        });
        let Some(Value::String(source)) = source else {
            continue;
        };
        let bytecode = placewright_script::compile(&source).map_err(|error| {
            format!(
                "the script {} does not compile: {error}. Fix it in Studio and save the place \
                 again",
                model.full_name(id).unwrap_or_default()
            )
        })?;
        model
            .set_unchecked(id, "Source", Value::Bytes(bytecode.into()))
            .map_err(|error| error.to_string())?;
        compiled += 1;
    }
    model.take_pending();
    Ok(compiled)
}

/// Writes the packs the project's outputs need under `out`: for single player
/// `<game name>.pwpack`, one file, which the runtime renamed to the game's name finds
/// beside itself; for the client and the browser the folder `client-pack`, and for
/// the server the folder `server-pack`, which a host serves piece by piece. Returns
/// each file or folder written with its pack.
pub fn write<'a>(
    project: &Project,
    built: &'a Built,
    out: &Path,
) -> Result<Vec<(PathBuf, &'a Pack)>, String> {
    let outputs = project.outputs;
    let mut written = Vec::new();
    if outputs.standalone {
        let file = out.join(format!(
            "{}.{}",
            project.name,
            placewright_assets::BUNDLE_EXTENSION
        ));
        placewright_assets::write_bundle(&built.game, &file)?;
        written.push((file, &built.game));
    }
    for (wanted, name, pack) in [
        (
            outputs.client || outputs.browser,
            "client-pack",
            &built.client,
        ),
        (outputs.server, "server-pack", &built.server),
    ] {
        if wanted {
            let folder = out.join(name);
            placewright_assets::write_folder(pack, &folder)?;
            written.push((folder, pack));
        }
    }
    Ok(written)
}
