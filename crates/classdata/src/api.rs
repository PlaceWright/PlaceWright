//! What the script API has: every class and its members with their types and what a script
//! needs to use them. `ReflectionService` answers from it.
//!
//! The table is `data/api.txt`, written by `scripts/api-table.py` from the public API dump
//! and what Studio's own `ReflectionService` was seen to say. It is read once, when first
//! asked for.

use std::collections::BTreeMap;
use std::sync::OnceLock;

const TABLE: &str = include_str!("../data/api.txt");

/// The capabilities with the bit each is in a set of them, as place files keep a set and as
/// `SerializationService` was seen to write one. A set is written as text in this order.
const WRITTEN: [(&str, u32); 51] = [
    ("Plugin", 0),
    ("LocalUser", 1),
    ("WritePlayer", 2),
    ("RobloxScript", 3),
    ("RobloxEngine", 4),
    ("RunClientScript", 8),
    ("RunServerScript", 9),
    ("AccessOutsideWrite", 11),
    ("Unassigned", 15),
    ("LoadUnownedAsset", 16),
    ("LoadString", 17),
    ("ScriptGlobals", 18),
    ("CreateInstances", 19),
    ("Basic", 20),
    ("Audio", 21),
    ("DataStore", 22),
    ("Network", 23),
    ("Physics", 24),
    ("UI", 25),
    ("CSG", 26),
    ("Chat", 27),
    ("Animation", 28),
    ("AvatarAppearance", 29),
    ("Input", 30),
    ("Environment", 31),
    ("RemoteEvent", 32),
    ("LegacySound", 33),
    ("Players", 34),
    ("CapabilityControl", 35),
    ("AssetRead", 36),
    ("AssetManagement", 37),
    ("DynamicGeneration", 38),
    ("PlatformAvatarEditing", 39),
    ("AssetCreateUpdate", 40),
    ("Capture", 41),
    ("SensitiveInput", 42),
    ("Monetization", 43),
    ("LoadOwnedAsset", 44),
    ("Social", 45),
    ("ServerCommunication", 46),
    ("Logging", 47),
    ("PromptExternalPurchase", 48),
    ("Groups", 49),
    ("Teleport", 50),
    ("Consequences", 51),
    ("Material", 52),
    ("AvatarBehavior", 53),
    ("RemoteCommand", 59),
    ("InternalTest", 60),
    ("PluginOrOpenCloud", 61),
    ("Assistant", 62),
];

/// The capabilities no script of a game has.
const WITHHELD: [&str; 9] = [
    "Plugin",
    "LocalUser",
    "WritePlayer",
    "RobloxScript",
    "RobloxEngine",
    "RemoteCommand",
    "InternalTest",
    "PluginOrOpenCloud",
    "Assistant",
];

/// The bit of each item of `Enum.SecurityCapability`, by its number. Two items are older
/// names of others.
const BITS: [u8; 53] = [
    8, 9, 11, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 0, 1,
    2, 3, 4, 15, 60, 61, 62, 59, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51,
    52, 53, 29, 16,
];

/// The bit of the capability with an item's number, in a set of them.
pub fn capability_bit(number: u32) -> u64 {
    BITS.get(number as usize).map_or(0, |bit| 1 << bit)
}

/// The capabilities of a game's script that no sandbox holds back.
pub fn game_capabilities() -> u64 {
    let given = WRITTEN.iter().filter(|(name, _)| !WITHHELD.contains(name));
    given.fold(0, |bits, (_, bit)| bits | 1 << bit)
}

/// A set of capabilities as text, such as `Basic | UI`.
pub fn capabilities_text(bits: u64) -> String {
    let held = WRITTEN.iter().filter(|(_, bit)| bits & 1 << bit != 0);
    held.map(|(name, _)| *name).collect::<Vec<_>>().join(" | ")
}

/// How a script comes by an instance of a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obtained {
    /// With `Instance.new`.
    New,
    /// With `GetService`.
    Service,
    /// In neither way.
    Neither,
}

/// A type of a value, as the engine names it and as a script sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApiType {
    pub engine: &'static str,
    /// None for a type no script sees.
    pub script: Option<&'static str>,
    /// The enum, or the class of the instance.
    pub detail: Option<&'static str>,
}

/// One parameter of a method or an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiParameter {
    pub name: &'static str,
    pub kind: ApiType,
    /// What it is when it is left out, as text.
    pub default: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiProperty {
    pub name: &'static str,
    pub kind: ApiType,
    pub serialized: bool,
    pub category: &'static str,
    /// The kind of asset it names: an item of `Enum.AssetType`.
    pub content: Option<&'static str>,
    /// The capabilities without which the property is not told of. None if nothing has them.
    pub needs: Option<u64>,
    pub read: Option<u64>,
    pub read_parallel: Option<u64>,
    pub write: Option<u64>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiMethod {
    pub name: &'static str,
    pub gives: ApiType,
    pub parameters: Vec<ApiParameter>,
    pub call: Option<u64>,
    pub call_parallel: Option<u64>,
    /// Whether it may change or go at any time.
    pub ephemeral: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiEvent {
    pub name: &'static str,
    pub parameters: Vec<ApiParameter>,
    pub listen: Option<u64>,
    pub message: Option<String>,
}

/// A class, with the members that are its own and not its superclass's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiClass {
    pub name: &'static str,
    pub superclass: Option<&'static str>,
    /// The classes straight below it, by name.
    pub subclasses: Vec<&'static str>,
    pub serialized: bool,
    pub obtained: Obtained,
    /// The capabilities without which the class is not told of, and which it takes to make
    /// or get one.
    pub needs: u64,
    pub message: Option<String>,
    pub properties: Vec<ApiProperty>,
    /// The methods that answer at once.
    pub methods: Vec<ApiMethod>,
    /// The methods that yield.
    pub waiting: Vec<ApiMethod>,
    pub events: Vec<ApiEvent>,
}

/// Every class of the script API, by name.
#[derive(Debug)]
pub struct Api {
    classes: BTreeMap<&'static str, ApiClass>,
}

/// The script API, of the version the reflection database is of.
pub fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| Api {
        classes: read(TABLE),
    })
}

impl Api {
    pub fn class(&self, name: &str) -> Option<&ApiClass> {
        self.classes.get(name)
    }

    /// Every class, by name.
    pub fn classes(&self) -> impl Iterator<Item = &ApiClass> {
        self.classes.values()
    }

    /// A class and then its superclasses, nearest first.
    pub fn chain(&self, name: &str) -> impl Iterator<Item = &ApiClass> {
        std::iter::successors(self.class(name), |class| self.class(class.superclass?))
    }
}

fn given(text: &'static str) -> Option<&'static str> {
    (text != "-").then_some(text)
}

fn mask(text: &str) -> Option<u64> {
    u64::from_str_radix(text, 16).ok()
}

fn message(text: &str) -> Option<String> {
    match text.strip_prefix('=') {
        Some(newer) => Some(format!("Use `{newer}` instead.")),
        None => (text != "-").then(|| text.to_owned()),
    }
}

fn kind(text: &'static str) -> Option<ApiType> {
    let mut parts = text.split(' ');
    Some(ApiType {
        engine: parts.next()?,
        script: given(parts.next()?),
        detail: parts.next(),
    })
}

fn parameters(cells: &[&'static str]) -> Option<Vec<ApiParameter>> {
    let one = |cell: &&'static str| {
        let (name, rest) = cell.split_once(' ')?;
        let (of, default) = match rest.split_once('=') {
            Some((of, default)) => (of, Some(default)),
            None => (rest, None),
        };
        Some(ApiParameter {
            name,
            kind: kind(of)?,
            default,
        })
    };
    cells.iter().map(one).collect()
}

fn read(table: &'static str) -> BTreeMap<&'static str, ApiClass> {
    let mut classes: BTreeMap<&'static str, ApiClass> = BTreeMap::new();
    let mut current: Option<ApiClass> = None;
    for line in table.lines() {
        let cells: Vec<&'static str> = line.split('\t').collect();
        if cells[0] == "C" {
            if let Some(done) = current.take() {
                classes.insert(done.name, done);
            }
            current = class(&cells);
        } else if let Some(class) = &mut current {
            // The table is ours and whole: the tests read every line of it.
            let _ = add_member(class, &cells);
        }
    }
    if let Some(done) = current {
        classes.insert(done.name, done);
    }
    let below: Vec<_> = classes
        .values()
        .filter_map(|class| Some((class.superclass?, class.name)))
        .collect();
    for (above, name) in below {
        if let Some(class) = classes.get_mut(above) {
            class.subclasses.push(name);
        }
    }
    classes
}

fn class(cells: &[&'static str]) -> Option<ApiClass> {
    let &[_, name, superclass, flags, needs, said] = cells else {
        return None;
    };
    Some(ApiClass {
        name,
        superclass: given(superclass),
        subclasses: Vec::new(),
        serialized: flags.starts_with('s'),
        obtained: match flags.get(1..) {
            Some("n") => Obtained::New,
            Some("g") => Obtained::Service,
            _ => Obtained::Neither,
        },
        needs: mask(needs)?,
        message: message(said),
        properties: Vec::new(),
        methods: Vec::new(),
        waiting: Vec::new(),
        events: Vec::new(),
    })
}

fn add_member(class: &mut ApiClass, cells: &[&'static str]) -> Option<()> {
    match cells {
        &["P", name, flags, of, read, write, category, content, said] => {
            let needs = mask(read);
            let has = |flag| flags.contains(flag);
            class.properties.push(ApiProperty {
                name,
                kind: kind(of)?,
                serialized: has('s'),
                category,
                content: given(content),
                needs,
                read: needs.filter(|_| has('r')),
                read_parallel: needs.filter(|_| has('p')),
                write: mask(write).filter(|_| has('w')),
                message: message(said),
            });
        }
        ["M", name, flags, of, call, said, rest @ ..] => {
            let call = mask(call);
            let method = ApiMethod {
                name,
                gives: kind(of)?,
                parameters: parameters(rest)?,
                call,
                call_parallel: call.filter(|_| flags.contains('p')),
                ephemeral: flags.contains('e'),
                message: message(said),
            };
            if flags.contains('y') {
                class.waiting.push(method);
            } else {
                class.methods.push(method);
            }
        }
        ["E", name, listen, said, rest @ ..] => class.events.push(ApiEvent {
            name,
            parameters: parameters(rest)?,
            listen: mask(listen),
            message: message(said),
        }),
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::database;

    #[test]
    fn every_line_of_the_table_is_read() {
        let api = api();
        let members = |class: &ApiClass| {
            class.properties.len() + class.methods.len() + class.waiting.len() + class.events.len()
        };
        let read: usize = api.classes().map(|class| 1 + members(class)).sum();
        let [_, minor, patch, _] = database().version;
        let version = format!("V\t0.{minor}.{patch}");
        assert_eq!(TABLE.lines().next(), Some(version.as_str()));
        assert_eq!(read, TABLE.lines().count() - 1);
        for class in api.classes() {
            assert!(class
                .superclass
                .is_none_or(|above| api.class(above).is_some()));
        }
    }

    #[test]
    fn the_table_has_the_classes_of_the_database() {
        // Objects with no class a script may ask of.
        let left_out = [
            "AuroraScript",
            "DebugSettings",
            "GameSettings",
            "GenericSettings",
            "GlobalSettings",
            "LuaSettings",
            "NetworkSettings",
            "PhysicsSettings",
            "RenderSettings",
            "RomarkRbxAnalyticsService",
            "Studio",
            "TaskScheduler",
            "UserGameSettings",
            "UserSettings",
        ];
        let mut missing: Vec<_> = database()
            .classes
            .keys()
            .copied()
            .filter(|name| api().class(name).is_none() && !left_out.contains(name))
            .collect();
        missing.sort_unstable();
        assert_eq!(missing, [""; 0]);
    }

    #[test]
    fn capabilities_are_written_in_order() {
        let ui = capability_bit(12);
        assert_eq!(capabilities_text(ui | capability_bit(7)), "Basic | UI");
        assert_eq!(capabilities_text(0), "");
        // The older names of two.
        assert_eq!(capabilities_text(capability_bit(16)), "AvatarAppearance");
        assert_eq!(capabilities_text(capability_bit(3)), "LoadUnownedAsset");
        assert_eq!(game_capabilities() & capability_bit(23), 0);
        assert_eq!(game_capabilities() & ui, ui);
    }
}
