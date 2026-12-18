//! What a place holds: its services and what is in them, its scripts, and every
//! asset it refers to, with what stands for each in a pack.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{Format, SkipReason};

use crate::references::{self, Resolution};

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
    /// Every asset reference, in order of the reference.
    pub references: Vec<Reference>,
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
    PlaceReport {
        file: path.to_owned(),
        format,
        instances: all.len(),
        services,
        scripts,
        references: find_references(model),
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

/// Every asset reference in a tree's properties, each with where it is used.
pub fn find_references(model: &DataModel) -> Vec<Reference> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in model.descendants(model.root()).unwrap_or_default() {
        let Ok(properties) = model.properties(id) else {
            continue;
        };
        for (property, value) in properties {
            let text = match value {
                Value::String(text) => Some(text.clone()),
                Value::Content(Some(text)) => Some(text.clone()),
                Value::Font(font) => Some(font.family.clone()),
                _ => None,
            };
            let Some(text) = text.filter(|text| references::is_reference(text)) else {
                continue;
            };
            let at = format!("{}.{property}", model.full_name(id).unwrap_or_default());
            found.entry(text.to_string()).or_default().push(at);
        }
    }
    found
        .into_iter()
        .map(|(reference, used_by)| Reference {
            resolution: references::resolve(&reference),
            reference,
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
                "unresolved: {unresolved}: nothing in the pack stands for these, so they show \
                 as missing. Asset downloads are not built yet"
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
