//! Baking a project into packs: each place's scripts to Luau bytecode, the place to
//! the snapshot its game server reads and the view a client is first shown, the
//! engine's own originals in place of Roblox's defaults, and the client's and the
//! server's packs cut from one.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

use placewright_assets::content;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::image::Effort;
use placewright_pack::{Hash, Index, Kind, Pack, PackBuilder, Place, RelayAt, Side, Sides};
use placewright_text::{fallback_list, FALLBACK_LIST};

use crate::asset_refs::assets::{self, Asset, Files, Seen};
use crate::bake::{self, Baked, Wants};
use crate::project::{PlaceEntry, Project};
use crate::report::{self, PlaceReport};
use crate::shipping::icon;
use crate::translations;

/// How far a build has got: step `step` of `steps`, doing `what`. A step is told as it is
/// begun, and a long one again as its parts are done.
#[derive(Clone, Copy, Debug)]
pub struct Progress<'a> {
    pub step: usize,
    pub steps: usize,
    pub what: &'a str,
    /// How many of the step's parts are done, of how many: none as it is begun.
    pub part: (usize, usize),
    /// About how much of the build is done, from 0 to 1.
    pub done: f32,
}

impl Progress<'_> {
    /// Whether a step is begun, and not a part of one done.
    pub fn is_begun(&self) -> bool {
        self.part.0 == 0
    }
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
    /// Both sides' pack, which single player reads. It and the client's hold no file of an
    /// image they have in blocks: every device they are for reads the blocks, and what
    /// wants the file's pixels reads them from those.
    pub game: Pack,
    /// The pack a client reads: no server scripts and no baked place.
    pub client: Pack,
    /// The pack a browser's client reads.
    web: Pack,
    /// The pack a game server reads: no images and no sounds.
    pub server: Pack,
    /// The packs of the Android apps, in a project that has any.
    pub android: Option<ForAndroid>,
    /// What each place holds, in the project's order.
    pub places: Vec<PlaceReport>,
    /// The assets the places name and the files the project has for them.
    pub assets: Vec<Asset>,
    /// The unions left as their boxes: each one's place or model and full name, and why.
    pub boxes: Vec<String>,
    /// What may be wrong in the files of places that are folders.
    pub warnings: Vec<String>,
    /// How many images and meshes were made ready for the player.
    pub baked: Baked,
    /// The game's icon as the packs hold it, a PNG, if the project gives one.
    pub icon: Option<Vec<u8>>,
    /// That icon as the project's file has it, which may be larger: for Android.
    pub whole_icon: Option<Vec<u8>>,
    /// How hard the packs are compressed, and the outputs' zips are to be.
    pub effort: Effort,
}

/// The single-player game's pack and the client's with their images in the blocks a phone
/// reads. They are of the same build as the others.
#[derive(Clone, Debug)]
pub struct ForAndroid {
    pub game: Pack,
    pub client: Pack,
}

/// How much longer than all a build's other steps together the first making ready of the
/// images and meshes is taken to be.
const BAKE_WEIGHT: f32 = 4.0;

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

/// [`build`], compressing with the given effort.
pub fn build_with(
    project: &Project,
    build_id: &str,
    effort: Effort,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Built, String> {
    build_for(project, build_id, effort, &project.out_folder(), progress)
}

/// [`build_with`], for outputs that go in `out`, where what is [baked](bake) of the images
/// and meshes is kept for the next build. With [`Effort::Quick`] those go in as their files
/// alone, for the player to make ready as it does for a place that is in no pack: a test
/// bakes quickly.
pub fn build_for(
    project: &Project,
    build_id: &str,
    effort: Effort,
    out: &Path,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Built, String> {
    let icon_path = project.icon_path();
    let translations = project.translations_path();
    let mut seen = Seen::default();
    let mut files = Files::of(project, &mut seen)?;
    let bakes = effort == Effort::Small;
    let steps = 3
        + usize::from(bakes)
        + files.unconverted()
        + 2 * project.places.len()
        + usize::from(icon_path.is_some())
        + usize::from(translations.is_some());
    let kept = out.join(bake::FOLDER);
    // Making the images and meshes ready, the last step but one, takes longer than all the
    // others together, unless an earlier build kept them.
    let longest = match bakes && !kept.is_dir() {
        true => BAKE_WEIGHT * (steps - 1) as f32,
        false => 1.0,
    };
    let mut step = 0;
    let mut tell = |what: &str, part: (usize, usize)| {
        step += usize::from(part.0 == 0);
        let of_step = part.0 as f32 / part.1.max(1) as f32;
        let before = (step - 1) as f32;
        let done = match (step + 1).cmp(&steps) {
            Ordering::Less => before + of_step,
            Ordering::Equal => before + of_step * longest,
            Ordering::Greater => before - 1.0 + longest + of_step,
        } / ((steps - 1) as f32 + longest);
        progress(Progress {
            step,
            steps,
            what,
            part,
            done,
        });
    };
    let mut say = |what: &str| tell(what, (0, 1));

    say("the engine's own images, rig and animations");
    let mut builder = content::engine_with(effort)?;

    let (icon, whole_icon) = match &icon_path {
        Some(path) => {
            say("the game's icon");
            let (png, whole) = icon::read_both(path)?;
            builder.add(icon::ICON_ID, Kind::Image, png.clone());
            (Some(png), Some(whole))
        }
        None => (None, None),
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
    let mut wants = Wants::default();
    let mut places = Vec::new();
    let mut warnings = Vec::new();
    for entry in &project.places {
        let path = project.place_path(entry);
        say(&format!(
            "reading place {} from {}",
            entry.id,
            path.display()
        ));
        let (mut model, report) = report::inspect_entry(project, entry)?;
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
        wants.note_tree(&model);
        compile_scripts(&mut model, &report.script_files)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        warnings.extend(report.warnings.iter().cloned());
        content::add_place(&mut builder, entry.id, &mut model)?;
        content::add_place_view(&mut builder, entry.id, &mut model)?;
        places.push(report);
    }

    say("the project's own assets");
    let assets = assets::list(project, &assets::uses(project, &places), &files);
    boxes.extend(assets::pack(&mut builder, &assets, &files, &mut wants)?);
    let (mut baked, mut for_phones) = (Baked::default(), None);
    // The meshes wanted as their files, which no pack is then without.
    let mut kept_files = BTreeSet::new();
    if bakes {
        let what = "making the images and meshes ready to draw and to collide";
        tell(what, (0, 1));
        wants.note_scripts(assets.iter().flat_map(|asset| &asset.uses));
        let how = project.compression;
        kept_files.extend(
            (builder.named(Kind::Mesh))
                .filter(|(names, _)| wants.keeps_file(names))
                .map(|(names, _)| names[0].to_owned()),
        );
        let phones = project.outputs.for_android() != (false, false);
        let mut told = |done, of| tell(what, (done, of));
        let made = bake::add(&mut builder, &wants, how, phones, Some(&kept), &mut told);
        (baked, for_phones) = (made.0, phones.then_some(made.1));
    }
    placewright_native::sounds::list(&mut builder);
    add_fallback_fonts(&mut builder, project)?;
    let named = |entry: &PlaceEntry| (project.place_name(entry), entry.id);
    let details = placewright_native::details::Details {
        places: project.places.iter().map(named).collect(),
        everyone: project.avatar.everyone,
        choice: project.avatar.offer(),
        sales: project.purchases.sales.clone(),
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
    builder.set_logins(project.logins.clone());

    tell("making the client's and the server's packs", (0, 1));
    let mut game = builder
        .build(build_id, Sides::BOTH)
        .map_err(|error| error.to_string())?;
    // Where the game sells when it is played alone. The packs of one side do without.
    game.index.relay = project.purchases.relay_used().map(|at| RelayAt {
        address: at.address().to_owned(),
        key: at.key().to_owned(),
    });
    game.index.stores = project.purchases.stores_used();
    // Every pack of this build carries the game's build id: the runtime's, and the
    // start of the hash of the game's whole index, which names every piece by its
    // hash. Another build of the same game with any content changed has another id,
    // and its outputs refuse this one's.
    game.index.build = game_build(build_id, &game.index);
    // After the id, which these are no part of: the copies players have would be turned away
    // by the game's servers for them. An address that is none yet is the developer's to
    // finish, and stops no build.
    let policy = project.store_page.privacy_policy.as_deref();
    let policy = policy.filter(|text| crate::store_page::is_address(text, true));
    game.index.privacy_policy = policy.map(|address| address.trim().to_owned());
    let contact = project.store_page.contact.as_deref().map(str::trim);
    let contact = contact.filter(|text| !text.contains(char::is_control));
    game.index.contact = contact.map(str::to_owned);
    game.index.player_keys = crate::player_keys::of_project(project, &places).0;
    let client = game.subset(Side::Client);
    let server = game.subset(Side::Server);
    let web = client.subset_of(Side::Client, &|kind| kind != Kind::Texture);
    let ready_alone = |pack: &Pack| {
        pack.images_in_blocks_alone()
            .meshes_ready_alone(&kept_files)
    };
    // Made from the packs that still have each image's file, which one that is packed for a
    // computer alone then keeps.
    let android = for_phones.map(|textures| ForAndroid {
        game: ready_alone(&game.with_textures(&textures)),
        client: ready_alone(&client.with_textures(&textures)),
    });
    let (client, game) = (ready_alone(&client), ready_alone(&game));
    let phones = android.iter().flat_map(|made| [&made.game, &made.client]);
    for pack in [&game, &client, &web, &server].into_iter().chain(phones) {
        let wrong = check(&pack.index);
        if !wrong.is_empty() {
            return Err(wrong.join("\n"));
        }
    }
    Ok(Built {
        game,
        client,
        web,
        server,
        android,
        places,
        assets,
        boxes,
        warnings,
        baked,
        icon,
        whole_icon,
        effort,
    })
}

/// Puts in the project's own fonts for the characters others lack, and the list of what
/// each has.
fn add_fallback_fonts(builder: &mut PackBuilder, project: &Project) -> Result<(), String> {
    let mut fonts = Vec::new();
    for (at, file) in project.fallback_fonts.iter().enumerate() {
        let path = project.folder().join(file);
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("cannot read the font {}: {error}", path.display()))?;
        fonts.push((format!("{FALLBACK_LIST}/{}", at + 1), bytes));
    }
    if fonts.is_empty() {
        return Ok(());
    }
    let list = fallback_list(&fonts).map_err(|at| {
        format!(
            "the fallback font {} is not a font that can be read: give a .ttf or an .otf file",
            project.fallback_fonts[at].display()
        )
    })?;
    builder.add(FALLBACK_LIST, Kind::Font, list.into_bytes());
    for (id, bytes) in fonts {
        builder.add(&id, Kind::Font, bytes);
    }
    Ok(())
}

impl Built {
    /// The pack a browser's client reads: the client's, without what only a native one
    /// takes. A page is given each image as its file, as many devices with a browser read
    /// no blocks of the kinds these are packed in.
    pub fn browser(&self) -> &Pack {
        &self.web
    }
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

/// Whether a file is one that Studio saves, and no script's own.
fn is_model(file: &Path) -> bool {
    let ending = file.extension().and_then(|ending| ending.to_str());
    let models = ["rbxl", "rbxlx", "rbxm", "rbxmx"];
    ending.is_some_and(|ending| models.iter().any(|one| one.eq_ignore_ascii_case(ending)))
}

/// Compiles every script's source to bytecode in its place, so that the source
/// itself goes into no pack. Returns how many were compiled. A script that does
/// not compile is an error naming it, and its own file where `files` has one for it.
pub fn compile_scripts(
    model: &mut DataModel,
    files: &HashMap<InstanceId, PathBuf>,
) -> Result<usize, String> {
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
            let fix = match files.get(&id) {
                Some(file) if is_model(file) => {
                    format!("Fix it in Studio and save {} again", file.display())
                }
                Some(file) => format!("Fix it in {}", file.display()),
                None => "Fix it in Studio and save the place again".to_owned(),
            };
            format!(
                "the script {} does not compile: {error}. {fix}",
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
