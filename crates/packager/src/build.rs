//! Baking a project into packs: each place's scripts to Luau bytecode, the place to
//! the snapshot its game server reads and the view a client is first shown, the
//! engine's own originals in place of Roblox's defaults, and the client's and the
//! server's packs cut from one.

use std::fmt;

use placewright_assets::content;
use placewright_core::{DataModel, Value};
use placewright_pack::image::Effort;
use placewright_pack::{Hash, Index, Kind, Pack, Place, Side, Sides};

use crate::asset_refs::assets::{self, Asset, Files, Seen};
use crate::project::{PlaceEntry, Project};
use crate::report::{self, PlaceReport};
use crate::shipping::icon;
use crate::translations;

/// How far a build has got: step `step` of `steps`, doing `what`.
#[derive(Clone, Copy, Debug)]
pub struct Progress<'a> {
    pub step: usize,
    pub steps: usize,
    pub what: &'a str,
}

/// The line a build's log says it with.
impl fmt::Display for Progress<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}/{}] {}", self.step, self.steps, self.what)
    }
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
    /// The assets the places name and the files the project has for them.
    pub assets: Vec<Asset>,
    /// The unions left as their boxes: each one's place or model and full name, and why.
    pub boxes: Vec<String>,
    /// The game's icon as the packs hold it, a PNG, if the project gives one.
    pub icon: Option<Vec<u8>>,
    /// How hard the packs are compressed, and the outputs' zips are to be.
    pub effort: Effort,
}

/// The id every content id the packager writes starts with. An asset under any
/// other would be someone else's.
pub const OWN_SCHEME: &str = placewright_pack::ids::SCHEME;

/// Bakes a project into packs, stamped with `build_id`, saying each step to
/// `progress` before it is taken. The packs are compressed as small as they go.
pub fn build(
    project: &Project,
    build_id: &str,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Built, String> {
    build_with(project, build_id, Effort::Small, progress)
}

/// [`build`], compressing with the given effort: a test bakes quickly.
pub fn build_with(
    project: &Project,
    build_id: &str,
    effort: Effort,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Built, String> {
    let icon_path = project.icon_path();
    let translations = project.translations_path();
    let mut seen = Seen::default();
    let mut files = Files::of(project, &mut seen)?;
    let steps = 3
        + files.unconverted()
        + 2 * project.places.len()
        + usize::from(icon_path.is_some())
        + usize::from(translations.is_some());
    let mut step = 0;
    let mut say = |what: &str| {
        step += 1;
        progress(Progress { step, steps, what });
    };

    say("the engine's own images, rig and animations");
    let mut builder = content::engine_with(effort)?;

    let icon = match &icon_path {
        Some(path) => {
            say("the game's icon");
            let png = icon::read(path)?;
            builder.add(icon::ICON_ID, Kind::Image, png.clone());
            Some(png)
        }
        None => None,
    };

    let translations = match &translations {
        Some(path) => {
            say("the game's translations");
            Some(translations::read(path)?)
        }
        None => None,
    };

    files.convert(project, &mut seen, &mut say);
    let mut boxes = Vec::new();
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
        let unions =
            placewright_place::make_unions(&mut model, &|reference| files.bytes_of(reference));
        for (id, mesh) in unions.meshes {
            builder.add(&id, Kind::Mesh, mesh);
        }
        boxes.extend(unions.boxes.into_iter().map(|(name, why)| {
            format!(
                "place {}: {name} is drawn and collides as its box: {why}",
                entry.id
            )
        }));
        if let Some(contents) = &translations {
            translations::add(&mut model, contents)?;
        }
        compile_scripts(&mut model).map_err(|error| format!("{}: {error}", path.display()))?;
        content::add_place(&mut builder, entry.id, &mut model)?;
        content::add_place_view(&mut builder, entry.id, &mut model)?;
        places.push(report);
    }

    say("the project's own assets");
    let assets = assets::list(project, &assets::uses(project, &places), &files);
    boxes.extend(assets::pack(&mut builder, &assets, &files)?);
    placewright_native::sounds::list(&mut builder);
    let named = |entry: &PlaceEntry| {
        let stem = entry.file.file_stem().unwrap_or_default();
        (stem.to_string_lossy().into_owned(), entry.id)
    };
    let details = placewright_native::details::Details {
        places: project.places.iter().map(named).collect(),
        everyone: project.avatar.everyone,
        choice: project.avatar.offer(),
    };
    details.add(&mut builder, &project.assets_folder())?;

    content::set_start(&mut builder, project.start_place().id);
    builder.set_game(&project.name);
    let start = project.start_place().id;
    let place = |entry: &PlaceEntry| Place {
        id: entry.id,
        max_players: entry.max_players,
        start: entry.id == start,
    };
    builder.set_places(project.game_id, project.places.iter().map(place).collect());
    if let Some(saves) = &project.player_saves {
        builder.set_saves(saves.clone());
    }
    builder.set_options(project.options);

    say("making the client's and the server's packs");
    let mut game = builder
        .build(build_id, Sides::BOTH)
        .map_err(|error| error.to_string())?;
    // Every pack of this build carries the game's build id: the runtime's, and the
    // start of the hash of the game's whole index, which names every piece by its
    // hash. Another build of the same game with any content changed has another id,
    // and its outputs refuse this one's.
    game.index.build = game_build(build_id, &game.index);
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
        assets,
        boxes,
        icon,
        effort,
    })
}

/// How many hex digits of the content's hash a game's build id carries.
pub const GAME_BUILD_DIGITS: usize = 12;

/// The game's build id for a pack of the runtime build `runtime` whose index is
/// `index`: `<runtime>-game-<the first 12 hex digits of the SHA-256 of the index>`.
pub fn game_build(runtime: &str, index: &Index) -> String {
    let hash = Hash::of(index.write().as_bytes()).to_string();
    format!(
        "{runtime}{}{}",
        placewright_pack::GAME_MARK,
        &hash[..GAME_BUILD_DIGITS]
    )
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
        .filter(|&id| crate::scripts::is_script(model, id))
        .collect();
    let mut compiled = 0;
    for id in scripts {
        let Some(Value::String(source)) = model.read(id).stored("Source") else {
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
