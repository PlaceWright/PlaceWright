//! A project as one place file.

use std::collections::BTreeMap;
use std::path::Path;

use placewright_classdata::convert;
use placewright_classdata::names::{data_type, is_saved};
use placewright_core::ClassDb;
use placewright_place::{write_dom, Format};
use rbx_dom_weak::Instance;
use rbx_reflection::DataType;
use rbx_types::{Ref, Variant, VariantType};

use super::disk;
use crate::views::hold;
use crate::{Problem, Project};

/// The item of `CollisionFidelity`.
const BOX: u32 = 2;

/// Whether the loader gives an instance this value though the file does not hold it: as
/// the default, or as how closely a part collides, which it tells by the part's shape.
fn is_told_anyway(instance: &Instance, name: &str, value: &Variant, classes: &ClassDb) -> bool {
    let class = instance.class.as_str();
    if name == "CollisionFidelity" {
        if instance
            .properties
            .contains_key(&"PhysicalConfigData".into())
        {
            return true;
        }
        if class == "MeshPart" {
            // One with no shape collides as its box.
            return matches!(value, Variant::Enum(item) if item.to_u32() == BOX);
        }
    }
    let kind = classes.property(class, name).map(|it| &it.value_type);
    let value = convert(value, kind, &|_: Ref| None);
    classes.default(class, name) == Some(&value)
}

/// A number of another type than the database's, as one of that: a model may state a type,
/// and the loader takes any.
fn of_its_type(class: &str, name: &str, value: &Variant) -> Option<Variant> {
    let Some(DataType::Value(kind)) = data_type(class, name) else {
        return None;
    };
    if value.ty() == *kind {
        return None;
    }
    let (number, whole) = match value {
        Variant::Float32(number) => (f64::from(*number), *number as i64),
        Variant::Float64(number) => (*number, *number as i64),
        Variant::Int32(number) => (f64::from(*number), i64::from(*number)),
        Variant::Int64(number) => (*number as f64, *number),
        _ => return None,
    };
    Some(match kind {
        VariantType::Float32 => (number as f32).into(),
        VariantType::Float64 => number.into(),
        VariantType::Int32 => (whole.clamp(i32::MIN.into(), i32::MAX.into()) as i32).into(),
        VariantType::Int64 => whole.into(),
        _ => return None,
    })
}

impl Project {
    /// The place as the bytes of a place file. The same project always gives the same.
    ///
    /// What files do not hold is written as what they do: the `CFrame` of a part whose
    /// `Position` a model states. What they hold in no way is left out of a binary file,
    /// with a warning in `warnings`.
    pub fn place_file(&mut self, classes: &ClassDb, format: Format) -> Result<Vec<u8>, Problem> {
        self.wants_place()?;
        let root = self.dom.get_by_ref(self.root);
        let services = root.map(|root| root.children().to_vec());
        let services = services.unwrap_or_default();
        self.make_ready(classes);
        if format == Format::Binary {
            self.warn_of_what_is_not_held(classes);
        }
        write_dom(&self.dom, &services, format).map_err(|why| {
            self.at_root(
                &format!("the project cannot be made a place file: {why}"),
                "Correct what it names in the project's files",
            )
        })
    }

    /// Writes the place as a place file, in the format that the file's ending says, in the
    /// place of any file there.
    pub fn write_place(&mut self, classes: &ClassDb, file: &Path) -> Result<(), Problem> {
        let ending = file.extension().unwrap_or_default();
        let format = if ending.eq_ignore_ascii_case("rbxl") {
            Format::Binary
        } else if ending.eq_ignore_ascii_case("rbxlx") {
            Format::Xml
        } else {
            return Err(Problem::new(
                file,
                None,
                "its name does not say what kind of place file to write",
                "End it in .rbxl, or in .rbxlx for one in XML",
            ));
        };
        disk::replace(file, &self.place_file(classes, format)?)
    }

    /// The properties that files do not hold, each with its instance, in order.
    fn not_held(&self) -> Vec<(Ref, String)> {
        let mut found = Vec::new();
        for instance in self.dom.descendants() {
            let names = instance.properties.keys();
            let mut names: Vec<&str> = names
                .map(|name| name.as_str())
                .filter(|name| *name != "Name" && !is_saved(&instance.class, name))
                .collect();
            names.sort_unstable();
            found.extend(
                names
                    .iter()
                    .map(|name| (instance.referent(), (*name).to_owned())),
            );
        }
        found
    }

    /// States each value as a file holds it: by the property that files have, and a number
    /// as one of its type.
    fn make_ready(&mut self, classes: &ClassDb) {
        let all: Vec<Ref> = self.dom.descendants().map(|it| it.referent()).collect();
        for id in all {
            if let Some(instance) = self.dom.get_by_ref_mut(id) {
                hold(instance, classes);
                for (name, value) in &mut instance.properties {
                    if let Some(right) = of_its_type(&instance.class, name, value) {
                        *value = right;
                    }
                }
            }
        }
    }

    fn warn_of_what_is_not_held(&mut self, classes: &ClassDb) {
        let mut all: BTreeMap<(String, String), (Ref, usize)> = BTreeMap::new();
        for (id, name) in self.not_held() {
            if let Some(instance) = self.dom.get_by_ref(id) {
                let Some(value) = instance.properties.get(&name.as_str().into()) else {
                    continue;
                };
                if is_told_anyway(instance, &name, value, classes) {
                    continue;
                }
                let key = (instance.class.to_string(), name);
                all.entry(key).or_insert((id, 0)).1 += 1;
            }
        }
        for ((class, name), (first, count)) in all {
            let others = match count {
                1 => String::new(),
                more => format!(", nor that of {} more", more - 1),
            };
            self.warnings.push(Problem::new(
                self.file_of(first),
                None,
                format!("the {name} of this {class} is not in the place file{others}: a .rbxl has no room for it"),
                "Write a .rbxlx, or set it from a script",
            ));
        }
    }
}
