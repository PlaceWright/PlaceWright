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
//!    A current file stores only the newer one, so [`mirrored`] gives the older
//!    property's value from the newer one's. Only the content-id migration can be run
//!    backwards without loss; the others (brick colour to colour, font enum to font
//!    face, and the rest) are not mirrored.

use rbx_reflection::{
    ClassDescriptor, PropertyDescriptor, PropertyKind, PropertyMigration, PropertySerialization,
    ReflectionDatabase,
};
use rbx_types::{ContentId, ContentType, Variant};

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
pub fn mirrors(class: &str, name: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = chain(class)
        .flat_map(|c| c.properties.values())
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

/// The values the older properties of `class` take when the property `name` holds
/// `value`: each name from [`mirrors`] with the content's URI as a content id (empty
/// for no content). Nothing if `value` is not a `Content`, or is one that is an object.
pub fn mirrored(class: &str, name: &str, value: &Variant) -> Vec<(&'static str, Variant)> {
    let Variant::Content(content) = value else {
        return Vec::new();
    };
    let uri = match content.value() {
        ContentType::None => "",
        ContentType::Uri(uri) => uri.as_str(),
        _ => return Vec::new(),
    };
    mirrors(class, name)
        .into_iter()
        .map(|older| (older, Variant::ContentId(ContentId::from(uri.to_owned()))))
        .collect()
}
