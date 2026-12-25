//! Loads place files into the core instance tree, and reads animations saved as model
//! files into clips (see [`read_animation`]).
//!
//! Takes bytes, not paths: reading the disk is the caller's job. Nothing here reads
//! the disk or the environment: both readers are given the bundled reflection
//! database, never one found on the machine.

mod animation;
mod fidelity;
mod model;
mod supply;
mod unions;

pub use animation::{
    animation_flag, pack_animation, read_animation, read_animation_file, read_animation_names,
    AnimationError, AnimationFile,
};

pub use model::{ModelFile, StandsFor};
pub use placewright_classdata::attributes;
pub use supply::{family_faces, supply, FamilyFace, FONT_FAMILY};
pub use unions::{make_unions, may_hold_unions, needed_by_union, needed_by_unions, Needed, Unions};

use std::collections::HashMap;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;

use placewright_classdata::kept::{split_attributes, MORE_ATTRIBUTES};
use placewright_classdata::{convert, names, opaque, other_variant, script_name};
use placewright_core::tags::Tags;
use placewright_core::{ClassDb, DataModel, InstanceId, Value, ValueType};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Ref, Variant};

/// Per-instance bookkeeping that is never loaded, by script name.
const DROPPED: [&str; 6] = [
    "UniqueId",
    "HistoryId",
    "SourceAssetId",
    "Capabilities",
    "DefinesCapabilities",
    "SerializedOverrides",
];

/// The two place file formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The binary format (`.rbxl`).
    Binary,
    /// The XML format (`.rbxlx`).
    Xml,
}

/// Why a place did not load.
#[derive(Debug)]
pub enum Error {
    /// The bytes are neither a binary nor an XML place file.
    UnknownFormat,
    /// The file is in the given format but could not be read.
    Malformed {
        /// The format the file claims.
        format: Format,
        /// What the reader reported.
        message: String,
    },
    /// The tree refused an instance or a value.
    Tree(placewright_core::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownFormat => write!(f, "not a place file: neither binary nor XML"),
            Error::Malformed { format, message } => {
                let format = match format {
                    Format::Binary => "binary",
                    Format::Xml => "XML",
                };
                write!(f, "malformed {format} place file: {message}")
            }
            Error::Tree(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<placewright_core::Error> for Error {
    fn from(error: placewright_core::Error) -> Self {
        Error::Tree(error)
    }
}

/// Why an instance in the file is not in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// A top-level instance whose class is not a service.
    NotAService,
    /// An instance below the top level whose class the class data does not know.
    UnknownClass,
}

/// An instance that was left out, with everything under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// Its class.
    pub class: String,
    /// Its name.
    pub name: String,
    /// Why it was left out.
    pub reason: SkipReason,
}

/// What a load did besides build the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The format the file was in.
    pub format: Format,
    /// The instances left out, in file order.
    pub skipped: Vec<Skipped>,
}

/// Which format the bytes are in, from how they start.
pub fn detect(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"<roblox!") {
        return Some(Format::Binary);
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let start = text.iter().position(|b| !b.is_ascii_whitespace())?;
    let text = &text[start..];
    (text.starts_with(b"<roblox") || text.starts_with(b"<?xml")).then_some(Format::Xml)
}

/// Loads a place file, binary or XML, into a new tree. See [`load_with_report`].
pub fn load(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<DataModel, Error> {
    load_with_report(bytes, classes).map(|(model, _)| model)
}

/// Loads a place file into a new tree, and says what was left out.
///
/// - Each top-level instance becomes the service of its class and keeps the name the
///   file gives it. One whose class is not a service in `classes` is skipped with
///   everything under it. Two of the same service class become one.
/// - Below the top level, an instance of a class `classes` does not know is skipped
///   with everything under it.
/// - Properties are stored under the names scripts use. A property the reflection
///   database does not know is kept under its stored name as `Value::Other`, whatever
///   its type, in both formats.
/// - A property that is a view of another (`Texture` of `TextureContent`, `Position` of
///   `CFrame`) sets the one it is a view of. Where a file states both, the stored one
///   wins.
/// - A `MeshPart` or a union whose file does not state its `CollisionFidelity`, as Studio's
///   do not, has the one its saved collision shape was cut for. A `MeshPart` with no shape
///   saved has `Box`.
/// - `UniqueId`, `HistoryId`, `SourceAssetId`, `Capabilities`, `DefinesCapabilities`,
///   `SerializedOverrides`, and empty `Tags` and `Attributes` are dropped.
/// - A reference becomes the `InstanceId` of the instance it names, or none if that
///   instance was skipped or is not in the file.
/// - Children keep file order. The same bytes always give the same tree.
///
/// A value equal to the class default is not stored, as with any property set.
///
/// A file that is cut short or is not a place gives an error. So does most other
/// damage, but not all: the binary reader takes sizes from inside compressed data on
/// trust, so a binary file built to do harm can still make it ask for more memory than
/// there is, which ends the process. Do not load binary places from strangers until
/// that is closed.
pub fn load_with_report(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<(DataModel, Report), Error> {
    let mut model = DataModel::new(classes.clone());
    let report = load_into(bytes, classes, &mut model, None)?;
    Ok((model, report))
}

/// Loads a model file, binary or XML, into a new tree, and says what was left out.
///
/// It is read as [`load_with_report`] reads a place, but that its top-level instances
/// need not be services: they are in the `Folder` this gives, which has no parent.
pub fn load_model(
    bytes: &[u8],
    classes: &Rc<ClassDb>,
) -> Result<(DataModel, InstanceId, Report), Error> {
    let mut model = DataModel::new(classes.clone());
    let holder = model.create("Folder")?;
    let report = load_into(bytes, classes, &mut model, Some(holder))?;
    Ok((model, holder, report))
}

/// Loads a file's instances into a tree: under `holder`, or as services where there is
/// none.
fn load_into(
    bytes: &[u8],
    classes: &Rc<ClassDb>,
    model: &mut DataModel,
    holder: Option<InstanceId>,
) -> Result<Report, Error> {
    let format = detect(bytes).ok_or(Error::UnknownFormat)?;
    let dom = read(bytes, format).map_err(|message| Error::Malformed { format, message })?;

    let mut report = Report {
        format,
        skipped: Vec::new(),
    };
    let created = create_instances(&dom, classes, model, holder, &mut report)?;
    let ids: HashMap<Ref, InstanceId> = created.iter().copied().collect();
    for (referent, id) in &created {
        if let Some(instance) = dom.get_by_ref(*referent) {
            set_properties(instance, *id, classes, &ids, model)?;
        }
    }
    // Nothing is connected yet, but leave no events behind for the first listener.
    model.take_pending();
    Ok(report)
}

/// Reads the file into the reader's own tree, or says why not.
///
/// Both readers are given the bundled database. (They also fetch a database of their
/// own choice when they are set up; the workspace builds the database crate so that
/// this too is the bundled one and nothing on the machine is consulted.)
fn read(bytes: &[u8], format: Format) -> Result<WeakDom, String> {
    let database = names::database();
    if format == Format::Binary {
        check_binary_framing(bytes)?;
    }
    // The readers can panic on a damaged file. That must not take the caller down.
    let result = panic::catch_unwind(AssertUnwindSafe(|| match format {
        Format::Binary => rbx_binary::Deserializer::new()
            .reflection_database(database)
            .deserialize(bytes)
            .map_err(|error| error.to_string()),
        Format::Xml => {
            // The XML reader drops unknown properties unless told otherwise; the binary
            // reader always keeps them.
            let options = rbx_xml::DecodeOptions::new()
                .reflection_database(database)
                .property_behavior(rbx_xml::DecodePropertyBehavior::ReadUnknown);
            rbx_xml::from_reader(bytes, options).map_err(|error| error.to_string())
        }
    }));
    match result {
        Ok(read) => read,
        Err(panic) => {
            let detail = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("no detail");
            Err(format!("the reader gave up on damaged data ({detail})"))
        }
    }
}

/// Checks that a binary file is whole and that its counts are believable: a full
/// header, then chunks that are each all there, ending with the `END` chunk. The binary
/// reader panics on a file cut short and sets memory aside for as many instances as the
/// header claims; this turns the common damage into a plain error first.
///
/// The layout is from the public description of the format: a 32-byte header holding
/// the class count and the instance count, then chunks of a 16-byte header (name,
/// compressed length, length, reserved) and data. There is one `INST` chunk per class,
/// and it spends four bytes on each of its instances.
///
/// It cannot see inside compressed data, so it is not proof against a file built to
/// do harm: see the note on [`load_with_report`].
fn check_binary_framing(bytes: &[u8]) -> Result<(), String> {
    const FILE_HEADER: usize = 32;
    const CHUNK_HEADER: usize = 16;
    /// More than any real chunk; the reader sets this much aside before it reads.
    const LARGEST_CHUNK: usize = 1 << 30;
    let truncated = |what: &str| format!("the file is cut short: {what}");
    let number = |bytes: &[u8], at: usize| {
        let bytes = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        u32::from_le_bytes(bytes) as usize
    };
    let Some((file_header, mut rest)) = bytes.split_at_checked(FILE_HEADER) else {
        return Err(truncated("the header is incomplete"));
    };
    let (classes, instances) = (number(file_header, 16), number(file_header, 20));
    let (mut class_chunks, mut instance_room) = (0_usize, 0_usize);
    loop {
        let Some((header, after)) = rest.split_at_checked(CHUNK_HEADER) else {
            return Err(truncated("it has no END chunk"));
        };
        let name = String::from_utf8_lossy(&header[..4]).into_owned();
        let name = name.trim_end_matches('\0');
        let (compressed, plain) = (number(header, 4), number(header, 8));
        let length = if compressed == 0 { plain } else { compressed };
        if compressed != 0 && compressed < 4 {
            return Err(format!(
                "the {name} chunk is too short to be compressed data"
            ));
        }
        if plain > LARGEST_CHUNK {
            return Err(format!("the {name} chunk claims to hold {plain} bytes"));
        }
        let Some((_, after)) = after.split_at_checked(length) else {
            return Err(truncated(&format!("the {name} chunk is incomplete")));
        };
        match &header[..4] {
            b"END\0" => break,
            b"INST" => {
                class_chunks += 1;
                instance_room = instance_room.saturating_add(plain / 4);
            }
            _ => {}
        }
        rest = after;
    }
    if classes > class_chunks {
        return Err(format!(
            "the header counts {classes} classes and the file describes {class_chunks}"
        ));
    }
    if instances > instance_room {
        return Err(format!(
            "the header counts {instances} instances and the file has room for {instance_room}"
        ));
    }
    Ok(())
}

/// Creates every instance that is kept, parents before children and in file order,
/// and returns each file reference with the instance made for it.
fn create_instances(
    dom: &WeakDom,
    classes: &ClassDb,
    model: &mut DataModel,
    holder: Option<InstanceId>,
    report: &mut Report,
) -> Result<Vec<(Ref, InstanceId)>, Error> {
    let mut skip = |instance: &Instance, reason| {
        report.skipped.push(Skipped {
            class: instance.class.to_string(),
            name: instance.name.clone(),
            reason,
        });
    };
    let mut created = Vec::new();
    // Instances still to make, each with its parent; `None` marks a service. A
    // stack, not recursion, so that a deep file cannot overflow ours.
    let mut pending: Vec<(Ref, Option<InstanceId>)> = dom
        .root()
        .children()
        .iter()
        .rev()
        .map(|child| (*child, holder))
        .collect();
    while let Some((referent, parent)) = pending.pop() {
        let Some(instance) = dom.get_by_ref(referent) else {
            continue;
        };
        let class = instance.class.as_str();
        let id = match parent {
            None => {
                if !classes.class(class).is_some_and(|info| info.tags().service) {
                    skip(instance, SkipReason::NotAService);
                    continue;
                }
                model.create_service(class)?
            }
            Some(parent) => {
                if classes.class(class).is_none() {
                    skip(instance, SkipReason::UnknownClass);
                    continue;
                }
                let id = model.create_unchecked(class)?;
                model.set_parent(id, Some(parent))?;
                id
            }
        };
        model.set_unchecked(id, "Name", Value::string(instance.name.as_str()))?;
        created.push((referent, id));
        pending.extend(
            instance
                .children()
                .iter()
                .rev()
                .map(|child| (*child, Some(id))),
        );
    }
    Ok(created)
}

/// Whether the value is an empty tag list or an empty attribute map.
fn is_empty_collection(value: &Value) -> bool {
    let Value::Other(other) = value else {
        return false;
    };
    match other_variant(other) {
        Some(Variant::Attributes(attributes)) => attributes.is_empty(),
        _ => Tags::of(value).is_some_and(|tags| tags.iter().next().is_none()),
    }
}

/// Sets the properties of one instance from the file's.
fn set_properties(
    instance: &Instance,
    id: InstanceId,
    classes: &ClassDb,
    ids: &HashMap<Ref, InstanceId>,
    model: &mut DataModel,
) -> Result<(), Error> {
    let class = instance.class.as_str();
    let resolve = |referent: Ref| ids.get(&referent).copied();
    let expected = |name: &str| classes.property(class, name).map(|p| p.value_type.clone());

    // The file's map has no order; sort so that the result never depends on it.
    let mut stored: Vec<(&str, Option<&'static str>, &Variant)> = instance
        .properties
        .iter()
        .map(|(key, variant)| (key.as_str(), script_name(class, key.as_str()), variant))
        .collect();
    // Views go first, so that the stored property wins where the file states both.
    let is_view = |name: Option<&str>| name.is_some_and(|name| classes.is_view(class, name));
    stored.sort_unstable_by_key(|(key, name, _)| (!is_view(*name), *key));

    for (key, name, variant) in &stored {
        let Some(name) = *name else {
            model.set_unchecked(id, key, opaque(variant))?;
            continue;
        };
        if DROPPED.contains(&name) {
            continue;
        }
        let kind = expected(name);
        // The file reader leaves attributes as bytes when one is of a type it lacks.
        if let (Some(ValueType::Other(kind)), Variant::BinaryString(bytes)) = (&kind, variant) {
            let parts = (**kind == *"Attributes").then(|| split_attributes(bytes.as_ref()));
            if let Some((known, more)) = parts.flatten() {
                model.set_unchecked(id, name, known)?;
                model.set_unchecked(id, MORE_ATTRIBUTES, Value::Bytes(more.into()))?;
                continue;
            }
        }
        let value = convert(variant, kind.as_ref(), &resolve);
        if is_empty_collection(&value) {
            continue;
        }
        model.set_unchecked(id, name, value)?;
    }
    if let Some(told) = fidelity::told_by_shape(instance, model.read(id)) {
        model.set_unchecked(id, fidelity::FIDELITY, told)?;
    }
    Ok(())
}
