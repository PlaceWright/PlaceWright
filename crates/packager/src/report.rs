//! What a place holds: its services and what is in them, its scripts, and every
//! asset it refers to, with what stands for each in a pack.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{Format, SkipReason};

use crate::references::{self, AssetKind, Resolution};
use crate::scripts;

/// What a place holds.
#[derive(Clone, Debug)]
pub struct PlaceReport {
    /// The place file.
    pub file: PathBuf,
    pub format: Format,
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
    /// Where a script puts a reference's id together as it runs, which cannot be read
    /// from its source, as `Full.Name:line`.
    pub made: Vec<String>,
    /// What the loader left out, as `Name (Class): why`.
    pub skipped: Vec<String>,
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
    /// What it is, when the property or the words round it say.
    pub kind: Option<AssetKind>,
    /// Whether it is only a number in a script that may be an asset's id.
    pub possible: bool,
    /// The id of the place it is in, for a project of several.
    pub place: Option<u64>,
}

impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(place) = self.place {
            write!(f, "place {place}: ")?;
        }
        match self.line {
            Some(line) => write!(f, "script {}:{line}", self.at),
            None => f.write_str(&self.at),
        }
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

/// Reads a place file into a tree and says what it holds.
pub fn inspect(path: &Path) -> Result<(DataModel, PlaceReport), String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("cannot read the place file {}: {error}", path.display()))?;
    let classes = Rc::new(placewright_classdata::class_db());
    let (model, loaded) =
        placewright_place::load_with_report(&bytes, &classes).map_err(|error| {
            format!(
                "{} is not a place file this can read: {error}. Give a place saved from Studio, \
             .rbxl or .rbxlx",
                path.display()
            )
        })?;
    let report = describe(path, loaded.format, &model, &loaded.skipped);
    Ok((model, report))
}

fn describe(
    path: &Path,
    format: Format,
    model: &DataModel,
    skipped: &[placewright_place::Skipped],
) -> PlaceReport {
    let root = model.root();
    let all = model.descendants(root).unwrap_or_default();
    let named = |id: InstanceId| {
        let name = model.name(id).map(|n| n.to_string()).unwrap_or_default();
        let class = model
            .class_name(id)
            .map(|c| c.to_string())
            .unwrap_or_default();
        format!("{name} ({class})")
    };
    let services = model
        .children(root)
        .unwrap_or_default()
        .into_iter()
        .map(|service| {
            let name = model
                .class_name(service)
                .map(|c| c.to_string())
                .unwrap_or_default();
            let under = model
                .children(service)
                .unwrap_or_default()
                .into_iter()
                .map(named)
                .collect();
            (name, under)
        })
        .collect();
    let scripts = all
        .iter()
        .filter(|&&id| {
            matches!(
                model.class_name(id).as_deref(),
                Ok("Script" | "LocalScript" | "ModuleScript")
            )
        })
        .map(|&id| {
            (
                model.full_name(id).unwrap_or_default(),
                model
                    .class_name(id)
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
            )
        })
        .collect();
    let (uses, made) = find_uses(model);
    PlaceReport {
        file: path.to_owned(),
        format,
        instances: all.len(),
        services,
        scripts,
        references: group(&uses),
        uses,
        made,
        not_carried: not_carried(model),
        skipped: skipped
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
                        other.type_name
                    ));
                }
            }
        }
    }
    found
}

/// Every use of an asset in a tree's properties and scripts, in tree order, and where a
/// script makes a reference's id as it runs.
fn find_uses(model: &DataModel) -> (Vec<Use>, Vec<String>) {
    let mut uses = Vec::new();
    let mut made = Vec::new();
    for id in model.descendants(model.root()).unwrap_or_default() {
        let Ok(properties) = model.properties(id) else {
            continue;
        };
        let class = model.class_name(id).ok();
        let class = class.as_deref();
        let is_script = matches!(class, Some("Script" | "LocalScript" | "ModuleScript"));
        for (property, value) in properties {
            let text: &str = match value {
                Value::String(text) | Value::Content(Some(text)) => text,
                Value::Font(font) => &font.family,
                _ => continue,
            };
            let full_name = || model.full_name(id).unwrap_or_default();
            if is_script && property == "Source" {
                let scan = scripts::scan(text);
                uses.extend(scan.found.into_iter().map(|found| Use {
                    reference: found.reference,
                    at: full_name(),
                    line: Some(found.line),
                    kind: found.kind,
                    possible: found.possible,
                    place: None,
                }));
                made.extend(
                    scan.made
                        .iter()
                        .map(|line| format!("{}:{line}", full_name())),
                );
            } else if references::is_reference(text) {
                uses.push(Use {
                    reference: text.to_owned(),
                    at: format!("{}.{property}", full_name()),
                    line: None,
                    kind: references::kind_of(class, property),
                    possible: false,
                    place: None,
                });
            }
        }
    }
    (uses, made)
}

/// The references in properties, each once with everywhere it is used.
fn group(uses: &[Use]) -> Vec<Reference> {
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for used in uses.iter().filter(|used| used.line.is_none()) {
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
        let format = match self.format {
            Format::Binary => "binary",
            Format::Xml => "XML",
        };
        writeln!(
            f,
            "{} ({format}): {} instances in {} services",
            self.file.display(),
            self.instances,
            self.services.len()
        )?;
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
        let in_scripts: Vec<_> = self.uses.iter().filter(|u| u.line.is_some()).collect();
        if !in_scripts.is_empty() {
            writeln!(f, "asset references in scripts: {}", in_scripts.len())?;
            for used in in_scripts {
                let possible = if used.possible { ", possible" } else { "" };
                writeln!(f, "  {} ({used}{possible})", used.reference)?;
            }
        }
        for at in &self.made {
            writeln!(
                f,
                "asset id made as the script runs, which cannot be listed: {at}"
            )?;
        }
        for property in &self.not_carried {
            writeln!(f, "not carried into a pack: {property}")?;
        }
        for skipped in &self.skipped {
            writeln!(f, "left out: {skipped}")?;
        }
        Ok(())
    }
}
