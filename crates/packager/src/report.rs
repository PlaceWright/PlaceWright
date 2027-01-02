//! What a place holds: its services and what is in them, its scripts, and every
//! asset it refers to, with what stands for each in a pack.

use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{ModelFile, SkipReason};
use placewright_project::{Form, Opened, StatedId};
use placewright_roles::Goods;

use crate::asset_refs::ids::{self, Sure};
use crate::asset_refs::references::{self, AssetKind, Resolution};
use crate::place_ids::Evidence;
use crate::project::{PlaceEntry, Project};
use crate::scripts;

/// What a place holds.
#[derive(Clone, Debug)]
pub struct PlaceReport {
    /// The place file, or the project the place is a folder by.
    pub file: PathBuf,
    /// The place file that the project is laid over, if it is over one.
    pub world: Option<PathBuf>,
    pub form: Form,
    /// How many instances the tree holds, the services among them.
    pub instances: usize,
    /// Each service in tree order, with what is directly under it as `Name (Class)`.
    pub services: Vec<(String, Vec<String>)>,
    /// The scripts, by full name, with their class.
    pub scripts: Vec<(String, String)>,
    /// Every asset reference in a property, in order of the reference.
    pub references: Vec<Reference>,
    /// Every use of an asset, in properties and in scripts, in tree order.
    pub uses: Vec<Use>,
    /// Where a script makes a reference whose id, or some of whose ids, cannot be told
    /// from its source.
    pub made: Vec<MadeId>,
    /// The numbers looked at as ids and not taken for them, as `Full.Name:line: 12 is too
    /// small to be taken as an asset id`.
    pub refused: Vec<String>,
    /// What the scripts say of the ids of the game's places.
    pub place_ids: Evidence,
    /// What the scripts do with purchases.
    pub purchases: crate::purchases::Evidence,
    /// What the scripts keep of players, and send elsewhere.
    pub keeps: crate::store_page::Keeps,
    /// What the loader left out, as `Name (Class): why`.
    pub skipped: Vec<String>,
    /// What may be wrong in a project's files, each with its file and what to do.
    pub warnings: Vec<String>,
    /// The `placeId` a Rojo project states.
    pub stated_id: Option<StatedId>,
    /// Every file and folder it was read from.
    pub files: Vec<PathBuf>,
    /// The file of each script, in a place that is a folder.
    pub script_files: HashMap<InstanceId, PathBuf>,
    /// The properties a pack cannot carry, as `Full.Name.Property (type)`: values of
    /// a type the engine keeps undecoded and has no wire form for.
    pub not_carried: Vec<String>,
}

/// One asset a place refers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// The reference as the place writes it, as `rbxassetid://6444884337`.
    pub reference: String,
    /// Where it is used, as `Workspace.Baseplate.Texture.Texture`.
    pub used_by: Vec<String>,
    /// What stands for it in a pack.
    pub resolution: Resolution,
}

/// One use of an asset: a property that holds its reference, or a script that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// The reference as written.
    pub reference: String,
    /// The property, as `Workspace.Floor.Decal.TextureContent`, or the script's full
    /// name.
    pub at: String,
    /// The line, for a use in a script.
    pub line: Option<usize>,
    /// How a script comes to it, when that is not a whole reference: ``from table `Ids`,
    /// joined at line 9``.
    pub via: Option<String>,
    /// What it is, when the property or the words round it say.
    pub kind: Option<AssetKind>,
    /// Whether it is only a number in a script that may be an asset's id.
    pub possible: bool,
    /// The id of the place it is in, for a project of several.
    pub place: Option<u64>,
}

impl Use {
    /// A sure use at one place, that no script makes.
    pub(crate) fn at(reference: String, at: String, kind: Option<AssetKind>) -> Use {
        Use {
            reference,
            at,
            line: None,
            via: None,
            kind,
            possible: false,
            place: None,
        }
    }
}

impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(place) = self.place {
            write!(f, "place {place}: ")?;
        }
        match self.line {
            Some(line) => write!(f, "script {}:{line}", self.at)?,
            None => f.write_str(&self.at)?,
        }
        match &self.via {
            Some(via) => write!(f, " ({via})"),
            None => Ok(()),
        }
    }
}

/// A line of a script that makes a reference whose id cannot be told from its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeId {
    /// The line, as `Full.Name:line`.
    pub at: String,
    /// What stopped the id being told.
    pub why: String,
    /// Whether some of the ids it makes were found all the same.
    pub some: bool,
    /// Whether it makes the path of a file of the assets folder, which needs no id.
    pub path: bool,
}

impl MadeId {
    /// What is made, to come before where it is.
    pub fn what(&self) -> &'static str {
        match self.path {
            true => "asset path made as the script runs",
            false => "asset id made as the script runs",
        }
    }
}

impl fmt::Display for MadeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let some = if self.some {
            "some of its ids are found; "
        } else {
            ""
        };
        write!(f, "{}: {some}{}", self.at, self.why)
    }
}

impl PlaceReport {
    /// The references nothing stands for.
    pub fn unresolved(&self) -> impl Iterator<Item = &Reference> {
        self.references
            .iter()
            .filter(|reference| reference.resolution == Resolution::Unresolved)
    }
}

/// What reading a place is doing, in the order it does it. A large place takes long
/// enough to read that whoever waits is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Reading the file from disk.
    File,
    /// Making the tree of instances from it.
    Tree,
    /// Reading the scripts for the assets and the places they name.
    Scripts,
    /// Listing the assets the properties and the scripts name.
    Assets,
}

impl Stage {
    /// Every stage, in order.
    pub const ALL: [Stage; 4] = [Stage::File, Stage::Tree, Stage::Scripts, Stage::Assets];

    /// What is being done, to follow the name of the file: `Reading the scripts of`.
    pub fn words(self) -> &'static str {
        match self {
            Stage::File => "Opening",
            Stage::Tree => "Reading the instances of",
            Stage::Scripts => "Reading the scripts of",
            Stage::Assets => "Listing the assets of",
        }
    }
}

/// Reads a place, a place file or a project folder, into a tree and says what it holds.
pub fn inspect(path: &Path) -> Result<(DataModel, PlaceReport), String> {
    inspect_with(path, None, &mut |_| {})
}

/// [`inspect`], of one of a game's places.
pub fn inspect_entry(
    project: &Project,
    entry: &PlaceEntry,
) -> Result<(DataModel, PlaceReport), String> {
    let world = project.world_path(entry);
    inspect_with(&project.place_path(entry), world.as_deref(), &mut |_| {})
}

/// [`inspect`], of a place laid over a `world` if one is given, saying each stage as it
/// starts.
pub fn inspect_with(
    path: &Path,
    world: Option<&Path>,
    said: &mut dyn FnMut(Stage),
) -> Result<(DataModel, PlaceReport), String> {
    said(Stage::File);
    let classes = Rc::new(placewright_classdata::class_db());
    said(Stage::Tree);
    let opened =
        placewright_project::open_over(path, world, &classes).map_err(|why| why.to_string())?;
    let mut report = describe(path, &opened, said);
    report.world = world.map(Path::to_owned);
    Ok((opened.model, report))
}

fn describe(path: &Path, opened: &Opened, said: &mut dyn FnMut(Stage)) -> PlaceReport {
    let model = &opened.model;
    let root = model.root();
    let all = model.descendants(root).unwrap_or_default();
    let class_of = |id: InstanceId| {
        let class = model.class_name(id).map(|c| c.to_string());
        class.unwrap_or_default()
    };
    let named = |id: InstanceId| {
        let name = model.name(id).map(|n| n.to_string()).unwrap_or_default();
        format!("{name} ({})", class_of(id))
    };
    let services = model
        .children(root)
        .unwrap_or_default()
        .into_iter()
        .map(|service| {
            let under = model
                .children(service)
                .unwrap_or_default()
                .into_iter()
                .map(named)
                .collect();
            (class_of(service), under)
        })
        .collect();
    let script_ids: Vec<_> = all
        .iter()
        .filter(|&&id| scripts::is_script(model, id))
        .collect();
    let script_files = script_ids
        .iter()
        .filter_map(|&&id| {
            let source = opened.sources.get(&id)?.of("Source")?;
            Some((id, source.file.to_path_buf()))
        })
        .collect();
    let scripts = script_ids
        .iter()
        .map(|&&id| (model.full_name(id).unwrap_or_default(), class_of(id)))
        .collect();
    said(Stage::Scripts);
    let (scan, place_ids, purchases, keeps) = scripts::scan(model);
    said(Stage::Assets);
    let (uses, made, refused) =
        find_uses(model, scan, &|id| model.full_name(id).unwrap_or_default());
    PlaceReport {
        file: path.to_owned(),
        world: None,
        form: opened.form,
        instances: all.len(),
        services,
        scripts,
        references: group(&uses),
        uses,
        made,
        refused,
        place_ids,
        purchases,
        keeps,
        not_carried: not_carried(model),
        warnings: opened.warnings.iter().map(ToString::to_string).collect(),
        stated_id: opened.stated_id.clone(),
        files: opened.files.iter().cloned().collect(),
        script_files,
        skipped: opened
            .skipped
            .iter()
            .map(|s| {
                let why = match s.reason {
                    SkipReason::NotAService => "not a service",
                    SkipReason::UnknownClass => "a class this does not know",
                };
                format!("{} ({}): {why}", s.name, s.class)
            })
            .collect(),
    }
}

/// The properties holding a value a pack cannot carry.
fn not_carried(model: &DataModel) -> Vec<String> {
    let mut found = Vec::new();
    for id in model.descendants(model.root()).unwrap_or_default() {
        let Ok(properties) = model.properties(id) else {
            continue;
        };
        for (property, value) in properties {
            if let Value::Other(other) = value {
                if placewright_classdata::wire::encode_other(other).is_none() {
                    found.push(format!(
                        "{}.{property} ({})",
                        model.full_name(id).unwrap_or_default(),
                        other.type_name()
                    ));
                }
            }
        }
    }
    found
}

/// What a model file names, as [`find_uses`] finds it in a place. `called` is what the
/// file is, which starts where each use is.
pub(crate) fn uses_of_model(
    file: &ModelFile,
    called: &str,
) -> (Vec<Use>, Vec<MadeId>, Vec<String>) {
    let model = &file.model;
    let holder = model.full_name(file.holder).unwrap_or_default() + ".";
    let (scan, ..) = scripts::scan(model);
    find_uses(model, scan, &|id| {
        let name = model.full_name(id).unwrap_or_default();
        format!("{called}: {}", name.strip_prefix(&holder).unwrap_or(&name))
    })
}

/// The ids a property holds by their numbers, with what they are: an accessory's in a
/// `HumanoidDescription`, one or several with commas between.
fn ids_in(class: Option<&str>, property: &str, value: &Value) -> Vec<(u64, AssetKind)> {
    let all = |text: &str, kind| {
        let ids = text
            .split(',')
            .filter_map(|id| ids::check(id, Sure::Meant).ok());
        ids.map(|id| (id, kind)).collect()
    };
    match (property, value) {
        ("AccessoryBlob", Value::String(text)) => {
            let blob: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
            let entries = blob.as_array().into_iter().flatten();
            let ids = entries.filter_map(|entry| entry["AssetId"].as_u64());
            ids.map(|id| (id, AssetKind::Model)).collect()
        }
        ("EmoteList", Value::String(text)) => {
            let emotes: Vec<(String, Vec<u64>)> = serde_json::from_str(text).unwrap_or_default();
            let ids = emotes.into_iter().flat_map(|(_, ids)| ids);
            ids.map(|id| (id, AssetKind::Animation)).collect()
        }
        _ => match (references::id_kind_of(class, property), value) {
            (Some(kind), Value::Int(id)) => all(&id.to_string(), kind),
            (Some(kind), Value::Number(id)) => all(&id.to_string(), kind),
            (Some(kind), Value::String(text)) => all(text, kind),
            _ => Vec::new(),
        },
    }
}

/// Every use of an asset in a tree's properties and scripts, in tree order; where a
/// script makes a reference's id as it runs; and the numbers not taken for ids.
fn find_uses(
    model: &DataModel,
    scan: scripts::Scan,
    full_name: &dyn Fn(InstanceId) -> String,
) -> (Vec<Use>, Vec<MadeId>, Vec<String>) {
    let place = |spot: &scripts::Spot| match &spot.field {
        Some(field) => format!("{}.{field}", full_name(spot.object)),
        None => full_name(spot.object),
    };
    let graphs =
        placewright_rig::graph::clips_named(model, model.root(), &placewright_place::attributes);
    let mut in_graphs = graphs.into_iter().peekable();
    let mut in_scripts = scan.found.into_iter().peekable();
    let mut uses = Vec::new();
    for id in model.descendants(model.root()).unwrap_or_default() {
        let from = uses.len();
        let class = model.class_name(id).ok();
        let class = class.as_deref();
        let is_script = scripts::is_script(model, id);
        for (property, value) in model.properties(id).into_iter().flatten() {
            for (id_in, kind) in ids_in(class, property, value) {
                let at = format!("{}.{property}", full_name(id));
                uses.push(Use::at(references::reference_to(id_in), at, Some(kind)));
            }
            let text: &str = match value {
                Value::String(text) | Value::Content(Some(text)) => text,
                Value::Font(font) => &font.family,
                _ => continue,
            };
            if references::is_reference(text)
                && !(is_script && property == "Source")
                && !references::is_unused(property)
            {
                let at = format!("{}.{property}", full_name(id));
                let kind = references::kind_of(class, property);
                uses.push(Use::at(text.to_owned(), at, kind));
            }
        }
        let needed = placewright_place::needed_by_union(model, id);
        for (names, kind) in [
            (needed.parts, AssetKind::Union),
            (needed.meshes, AssetKind::Mesh),
        ] {
            uses.extend(names.into_iter().map(|reference| {
                let at = format!("the parts of {}", full_name(id));
                Use::at(reference, at, Some(kind))
            }));
        }
        while let Some((_, reference)) = in_graphs.next_if(|(node, _)| *node == id) {
            if references::is_reference(&reference) {
                let at = format!("{}.AnimationId", full_name(id));
                uses.push(Use::at(
                    reference.to_string(),
                    at,
                    Some(AssetKind::Animation),
                ));
            }
        }
        while let Some(found) = in_scripts.next_if(|found| found.spot.object == id) {
            // The animation of a graph is kept in an attribute, which is looked at too.
            let at = place(&found.spot);
            let told = |used: &Use| {
                (&used.at, &used.reference, used.line) == (&at, &found.reference, found.spot.line)
            };
            if found.spot.line.is_none() && uses[from..].iter().any(told) {
                continue;
            }
            uses.push(Use {
                at,
                reference: found.reference,
                line: found.spot.line,
                via: found.via,
                kind: found.kind,
                possible: found.possible,
                place: None,
            });
        }
    }
    let made = scan.made.into_iter().map(|made| MadeId {
        at: format!("{}:{}", full_name(made.script), made.line),
        why: made.why,
        some: made.some,
        path: made.path,
    });
    let refused = scan.refused.iter().map(|refused| {
        let line = refused.spot.line.map(|line| format!(":{line}"));
        format!(
            "{}{}: {} {}",
            place(&refused.spot),
            line.unwrap_or_default(),
            refused.number,
            refused.why
        )
    });
    (uses, made.collect(), refused.collect())
}

/// The references in properties, each once with everywhere it is used.
fn group(uses: &[Use]) -> Vec<Reference> {
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let in_property = |used: &&Use| used.line.is_none() && used.via.is_none();
    for used in uses.iter().filter(in_property) {
        found
            .entry(&used.reference)
            .or_default()
            .push(used.at.clone());
    }
    found
        .into_iter()
        .map(|(reference, used_by)| Reference {
            resolution: references::resolve(reference),
            reference: reference.to_owned(),
            used_by,
        })
        .collect()
}

impl fmt::Display for PlaceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let format = match self.form {
            Form::Binary => "binary",
            Form::Xml => "XML",
            Form::Project => "project folder",
        };
        writeln!(
            f,
            "{} ({format}): {} instances in {} services",
            self.file.display(),
            self.instances,
            self.services.len()
        )?;
        if let Some(world) = &self.world {
            writeln!(f, "  over the world in {}", world.display())?;
        }
        let mut empty = Vec::new();
        for (service, under) in &self.services {
            if under.is_empty() {
                empty.push(service.as_str());
            } else {
                writeln!(f, "  {service}: {}", under.join(", "))?;
            }
        }
        if !empty.is_empty() {
            writeln!(f, "  with nothing in them: {}", empty.join(", "))?;
        }
        if self.scripts.is_empty() {
            writeln!(f, "scripts: none")?;
        } else {
            writeln!(f, "scripts: {}", self.scripts.len())?;
            for (name, class) in &self.scripts {
                writeln!(f, "  {name} ({class})")?;
            }
        }
        writeln!(f, "asset references: {}", self.references.len())?;
        for reference in &self.references {
            let mut line = format!("  {} ", reference.reference);
            match &reference.resolution {
                Resolution::Replaced(id) => {
                    let _ = write!(line, "-> {id}");
                }
                Resolution::NotNeeded(why) => {
                    let _ = write!(line, "not packed: {why}");
                }
                Resolution::Unresolved => line.push_str("UNRESOLVED"),
            }
            let _ = write!(line, " (used by {})", reference.used_by.join(", "));
            writeln!(f, "{line}")?;
        }
        let unresolved = self.unresolved().count();
        if unresolved == 0 {
            writeln!(f, "unresolved: none")?;
        } else {
            writeln!(
                f,
                "unresolved: {unresolved}: nothing of the engine's own stands for these, so they \
                 show as missing unless the project has files for them"
            )?;
        }
        let in_scripts: Vec<_> = self
            .uses
            .iter()
            .filter(|used| used.line.is_some() || used.via.is_some())
            .collect();
        if !in_scripts.is_empty() {
            writeln!(f, "asset references in scripts: {}", in_scripts.len())?;
            for used in in_scripts {
                let possible = if used.possible { "possible: " } else { "" };
                writeln!(f, "  {possible}{} ({used})", used.reference)?;
            }
        }
        let purchases = &self.purchases;
        if purchases.sells() {
            writeln!(f, "purchases: {}", purchases.uses.len())?;
            for used in &purchases.uses {
                writeln!(f, "  {used}")?;
            }
            for (what, goods) in [
                ("developer products", Goods::Product),
                ("game passes", Goods::Pass),
                ("subscriptions", Goods::Subscription),
            ] {
                let ids = purchases.ids(goods);
                if !ids.is_empty() {
                    let ids = ids.keys().map(|id| crate::project::id_text(goods, *id));
                    let ids: Vec<_> = ids.collect();
                    writeln!(f, "  {what}: {}", ids.join(", "))?;
                }
            }
            for at in &purchases.untold {
                writeln!(f, "  an id that cannot be told: {at}")?;
            }
        }
        for keys in &self.keeps.player_keys {
            let keys = crate::player_keys::in_words(keys);
            writeln!(f, "erased with a player's account: {keys}")?;
        }
        for at in &self.keeps.untold_keys {
            writeln!(f, "saves under a key that cannot be told: {at}")?;
        }
        if !self.keeps.untold_keys.is_empty() {
            writeln!(f, "  {}", crate::player_keys::WHAT_TO_DO)?;
        }
        for at in &self.made {
            writeln!(f, "{}: {at}", at.what())?;
        }
        if self.made.iter().any(|made| !made.path) {
            writeln!(
                f,
                "  give the ids these make in the project file, as extra-ids = [123] under [assets]"
            )?;
        }
        for number in &self.refused {
            writeln!(f, "not taken as an asset id: {number}")?;
        }
        for property in &self.not_carried {
            writeln!(f, "not carried into a pack: {property}")?;
        }
        for skipped in &self.skipped {
            writeln!(f, "left out: {skipped}")?;
        }
        for warning in &self.warnings {
            writeln!(f, "warning: {warning}")?;
        }
        Ok(())
    }
}
