//! Fills the core's class data from the bundled reflection database, and converts
//! `rbx_types` values to core values.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! The database is the one bundled in the build (`get_bundled`), never one found on
//! the machine, so the result is the same everywhere.
//!
//! How names are handled is described in [`names`].

pub mod api;
mod attributes;
mod bricks;
mod convert;
mod extras;
mod fonts;
pub mod kept;
mod links;
pub mod names;
mod people;
mod records;
pub mod serialized;
mod services;
mod sounds;
pub mod wire;

use std::collections::BTreeMap;

use placewright_core::{ClassDb, ClassTags, PropertyInfo, PropertyTags, Value};
use rbx_reflection::{
    ClassTag, PropertyDescriptor, PropertyKind, PropertySerialization, PropertyTag, Scriptability,
};

pub use attributes::{attribute_name_fault, attributes, set_attribute, to_variant};
pub use bricks::{
    brick_color_rgb, brick_name, brick_rgb, nearest_brick_color, palette_brick_color,
};
pub use convert::{attributes_of, convert, opaque, other_variant, value_type, variant_type};
pub use fonts::{font_family, font_of_item, item_of_font, UNKNOWN_FONT};
pub use names::script_name;
pub use records::{CurveKey, Record};

/// The core's tags for a database property.
///
/// `read_only`: tagged read-only, or scripts may only read it. `not_scriptable`:
/// tagged so, or scripts have no direct access (none, or only through methods).
/// `does_not_serialize`: the database says it is not stored, or that files store a
/// newer property in its place.
fn property_tags(property: &PropertyDescriptor<'_>) -> PropertyTags {
    let has = |tag| property.tags.contains(&tag);
    PropertyTags {
        read_only: has(PropertyTag::ReadOnly)
            || matches!(property.scriptability, Scriptability::Read),
        not_scriptable: has(PropertyTag::NotScriptable)
            || matches!(
                property.scriptability,
                Scriptability::None | Scriptability::Custom
            ),
        hidden: has(PropertyTag::Hidden),
        deprecated: has(PropertyTag::Deprecated),
        does_not_serialize: matches!(
            &property.kind,
            PropertyKind::Canonical {
                serialization: PropertySerialization::DoesNotSerialize
                    | PropertySerialization::Migrate(_)
            }
        ),
    }
}

/// Builds the class data from the bundled database.
///
/// - Every class, with its superclass and tags.
/// - Every canonical property, under the name scripts use, with its type, tags and
///   default. Aliases (`size`, `Color3uint8`) are not properties here; see
///   [`script_name`].
/// - Defaults are per class: a class may give its own default to an inherited property.
/// - Links for the properties that are views of another: an older content-id property
///   (`Texture`, `SkyboxBk`) of the `Content` property files store in its place,
///   `Position`, `Orientation` and `Rotation` of `CFrame`, `ClockTime` of `TimeOfDay`,
///   `BrickColor` of `Color`, `Font` of `FontFace`, and `IgnoreGuiInset` of `ScreenInsets`. A view has no
///   default of its own; it reads the stored property's.
/// - `UICorner.CornerRadius` as a spread over the four corners' radii.
/// - Every enum, its items ordered by number, and the older names of items scripts
///   still use (`Enum.KeyCode.Unknown`).
/// - The defaults of a few properties files do not store, such as
///   `UserInputService.MouseBehavior`; see `extras`.
///
/// The result is the same on every call.
pub fn class_db() -> ClassDb {
    let db = names::database();
    let mut builder = ClassDb::builder();
    let no_instances = |_| None;

    let mut classes: Vec<_> = db.classes.values().collect();
    classes.sort_unstable_by_key(|class| class.name);
    for class in classes {
        let has = |tag| class.tags.contains(&tag);
        builder.add_class(
            class.name,
            class.superclass,
            ClassTags {
                service: has(ClassTag::Service),
                not_creatable: has(ClassTag::NotCreatable),
                deprecated: has(ClassTag::Deprecated),
            },
        );

        // This class's defaults by script name.
        let mut stated: Vec<_> = class.default_properties.iter().collect();
        stated.sort_unstable_by_key(|(name, _)| **name);
        let mut defaults: BTreeMap<&str, Value> = BTreeMap::new();
        let mut convert_default = |name: &'static str, variant: &rbx_types::Variant| {
            let expected = names::descriptor(class.name, name).map(|p| value_type(&p.data_type));
            defaults
                .entry(name)
                .or_insert_with(|| convert(variant, expected.as_ref(), &no_instances));
        };
        for (stored, variant) in &stated {
            convert_default(script_name(class.name, stored).unwrap_or(stored), variant);
        }

        for property in class.properties.values() {
            if matches!(property.kind, PropertyKind::Alias { .. }) {
                continue;
            }
            builder.add_property(
                class.name,
                PropertyInfo {
                    name: property.name.into(),
                    value_type: value_type(&property.data_type),
                    default: defaults.remove(property.name),
                    tags: property_tags(property),
                },
            );
        }
        for (name, value) in defaults {
            builder.add_default(class.name, name, value);
        }
    }

    for descriptor in db.enums.values() {
        let mut items: Vec<(&str, u32)> = descriptor
            .items
            .iter()
            .map(|(name, value)| (*name, *value))
            .collect();
        items.sort_unstable_by_key(|(name, value)| (*value, *name));
        // An older name comes after the current one, so the number reads back as that.
        for (enum_name, older, value) in extras::OLDER_ITEM_NAMES {
            let known = items.iter().any(|(name, _)| *name == older);
            if enum_name == descriptor.name && !known {
                items.push((older, value));
            }
        }
        builder.add_enum(descriptor.name, items);
    }

    links::add_links(&mut builder);
    extras::add_defaults(&mut builder);
    builder.build()
}
