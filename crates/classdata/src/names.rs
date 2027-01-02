//! Maps the property names a file stores to the names scripts use.
//!
//! The database describes three ways a stored name differs from a script name:
//!
//! 1. **Aliases.** `size` is an alias for `Size`, `Color3uint8` for `Color`,
//!    `MaxPlayersInternal` for `MaxPlayers`. The core holds only the canonical name;
//!    [`script_name`] maps the alias to it.
//! 2. **Serialises-as.** A canonical property names the key it is stored under. Where
//!    the database lists no alias for that key, [`script_name`] still finds it.
//! 3. **Migrations.** An older property is replaced in files by a newer one: `Texture`
//!    (a content id) by `TextureContent` (a `Content`), `SkyboxBk` by
//!    `SkyboxBackContent`. Scripts can read both, and both are properties in the core.
//!    A current file stores only the newer one, and the older content-id property is a
//!    view of it, registered as a link by this crate. So are the font enum of the font
//!    face, a part's brick colour of its colour and `IgnoreGuiInset` of `ScreenInsets`.
//!    The others are not linked.

use rbx_reflection::{
    ClassDescriptor, DataType, PropertyDescriptor, PropertyKind, PropertyMigration,
    PropertySerialization, ReflectionDatabase,
};
use rbx_types::{ContentId, Variant, VariantType};

/// The database bundled in the build. Never the one a machine may override it with.
pub fn database() -> &'static ReflectionDatabase<'static> {
    rbx_reflection_database::get_bundled()
}

/// `class` and then its superclasses, nearest first.
fn chain(class: &str) -> impl Iterator<Item = &'static ClassDescriptor<'static>> {
    let db = database();
    // Bounded so that a superclass loop in bad data cannot hang a lookup.
    let mut left = db.classes.len();
    std::iter::successors(db.classes.get(class), move |current| {
        left = left.checked_sub(1)?;
        current.superclass.and_then(|name| db.classes.get(name))
    })
}

/// The descriptor of the property stored or named `name`, on `class` or a superclass.
pub(crate) fn descriptor(class: &str, name: &str) -> Option<&'static PropertyDescriptor<'static>> {
    chain(class).find_map(|c| c.properties.get(name))
}

/// The name scripts use for the property a file stores as `stored` on `class`.
///
/// A canonical name maps to itself. `None` means the database does not know the
/// property for this class.
pub fn script_name(class: &str, stored: &str) -> Option<&'static str> {
    if let Some(found) = descriptor(class, stored) {
        return Some(match &found.kind {
            PropertyKind::Alias { alias_for } => alias_for,
            _ => found.name,
        });
    }
    // A stored key with no alias entry: find the canonical property that names it.
    let mut matches: Vec<&'static str> = chain(class)
        .flat_map(|c| c.properties.values())
        .filter(|p| {
            matches!(
                &p.kind,
                PropertyKind::Canonical {
                    serialization: PropertySerialization::SerializesAs(key)
                } if *key == stored
            )
        })
        .map(|p| p.name)
        .collect();
    matches.sort_unstable();
    matches.first().copied()
}

/// The type of the property stored or named `name` on `class`, or none where the database
/// does not know it.
pub fn data_type(class: &str, name: &str) -> Option<&'static DataType<'static>> {
    descriptor(class, name).map(|property| &property.data_type)
}

/// The type a file stores the property `name` of `class` as, where that is another than
/// scripts see: a part's colour is stored in bytes.
pub fn stored_type(class: &str, name: &str) -> Option<VariantType> {
    let property = descriptor(class, script_name(class, name)?)?;
    let PropertyKind::Canonical {
        serialization: PropertySerialization::SerializesAs(key),
    } = &property.kind
    else {
        return None;
    };
    match data_type(class, key)? {
        DataType::Value(kind) => Some(*kind),
        _ => None,
    }
}

/// Whether files hold the property `name` of `class`, under this name or another. One the
/// database does not know is taken to be held.
pub fn is_saved(class: &str, name: &str) -> bool {
    let canonical = script_name(class, name).and_then(|name| descriptor(class, name));
    !canonical.is_some_and(|property| {
        matches!(
            property.kind,
            PropertyKind::Canonical {
                serialization: PropertySerialization::DoesNotSerialize
            }
        )
    })
}

/// The newer properties that files store in place of `name` on `class`: `TextureContent`
/// for a decal's `Texture`. Most properties have none.
pub fn replaced_by(class: &str, name: &str) -> Vec<&'static str> {
    match descriptor(class, name).map(|property| &property.kind) {
        Some(PropertyKind::Canonical {
            serialization: PropertySerialization::Migrate(migration),
        }) => migration.new_property_names().to_vec(),
        _ => Vec::new(),
    }
}

/// Whether the migration turns a content id into a `Content`. The database does not
/// expose which operation a migration is, so this asks it to migrate a content id.
fn is_content_id_migration(migration: &PropertyMigration<'_>) -> bool {
    const PROBE: &str = "probe";
    match migration.perform(&Variant::ContentId(ContentId::from(PROBE.to_owned()))) {
        Ok(Variant::Content(content)) => content.as_uri() == Some(PROBE),
        _ => false,
    }
}

/// The older content-id properties of `class` that files now store as the `Content`
/// property `name`, sorted. `Texture` for `TextureContent` on a `Decal`, for example.
pub(crate) fn content_ids(class: &str, name: &str) -> Vec<&'static str> {
    let is_content = descriptor(class, name)
        .is_some_and(|p| matches!(p.data_type, DataType::Value(VariantType::Content)));
    if !is_content {
        return Vec::new();
    }
    let mut found: Vec<&'static str> = chain(class)
        .flat_map(|c| c.properties.values())
        .filter(|p| matches!(p.data_type, DataType::Value(VariantType::ContentId)))
        .filter(|p| match &p.kind {
            PropertyKind::Canonical {
                serialization: PropertySerialization::Migrate(migration),
            } => {
                migration.new_property_names().contains(&name) && is_content_id_migration(migration)
            }
            _ => false,
        })
        .map(|p| p.name)
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}
