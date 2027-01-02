//! A copy of a place as an editor has it, in a file of its own, for a program that plays it.
//! What was changed and is not saved is in it, and nothing that is done to the copy, or to the
//! game it is played as, comes back to the place.
//!
//! The file is a text of JSON that says where each instance came from, the meshes its unions
//! were made into, and the tree as a baked place has it. The text of a script that has a file
//! of its own is read from that again each time, so that a script saved while the place is
//! played is played.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId, Value};
use placewright_place::Unions;
use placewright_replication::{snapshot, Change, Mirror, NetId, ToClient, WireValue, MAX_CHANGES};
use serde_json::{json, Value as Json};

use crate::open::{absolute, is_project};
use crate::source::{Place, Source};
use crate::{Form, Opened, Problem};

/// What the file begins with. Another form of it has another.
const BEGINS: &[u8] = b"PlaceWright copy 1\n";

/// Endings of files that are made into a script, and are none as they stand.
const MADE: [&str; 3] = [".json", ".jsonc", ".toml"];

/// A copy on its way to being written. The tree is read a little at a time, so that whoever
/// shows it goes on doing so.
pub struct Copying {
    ids: Vec<InstanceId>,
    /// How many of them are done, each of three times: they are made, then given what they
    /// have, which may name any other, and then put in one another.
    done: usize,
    changes: Vec<Change>,
    tree: Vec<u8>,
    place: PathBuf,
    /// The files things came from, each once.
    files: Vec<PathBuf>,
    numbers: HashMap<PathBuf, usize>,
    from: Vec<Json>,
}

/// A copy that has all of the tree, and is made into a file's bytes wherever there is time.
pub struct Copied {
    says: Json,
    tree: Vec<u8>,
}

impl Copying {
    /// Of the place at this path.
    pub fn new(model: &DataModel, place: &Path) -> Copying {
        Copying {
            ids: model.descendants(model.root()).unwrap_or_default(),
            done: 0,
            changes: Vec::new(),
            tree: Vec::new(),
            place: absolute(place),
            files: Vec::new(),
            numbers: HashMap::new(),
            from: Vec::new(),
        }
    }

    /// Reads on for as long as there is `more` time. Gives the copy once it has read all of
    /// the tree, which is to be the same all along.
    pub fn go_on<'s>(
        &mut self,
        model: &DataModel,
        source: impl Fn(InstanceId) -> Option<&'s Source>,
        more: impl Fn() -> bool,
    ) -> Result<Option<Copied>, String> {
        let all = self.ids.len();
        while self.done < 3 * all {
            let id = self.ids[self.done % all];
            self.read(model, self.done / all, id, &source)?;
            self.done += 1;
            if self.changes.len() >= MAX_CHANGES {
                self.pack()?;
                if !more() {
                    return Ok(None);
                }
            }
        }
        self.pack()?;
        let text = |path: &PathBuf| path.to_str().map(str::to_owned);
        let place = text(&self.place).ok_or("the place's path is not Unicode")?;
        let files: Vec<String> = self.files.iter().filter_map(text).collect();
        if files.len() != self.files.len() {
            return Err("the path of a file of the place is not Unicode".to_owned());
        }
        Ok(Some(Copied {
            says: json!({
                "place": place,
                "files": files,
                "from": std::mem::take(&mut self.from),
            }),
            tree: std::mem::take(&mut self.tree),
        }))
    }

    fn read<'s>(
        &mut self,
        model: &DataModel,
        turn: usize,
        id: InstanceId,
        source: &impl Fn(InstanceId) -> Option<&'s Source>,
    ) -> Result<(), String> {
        let fails = |why: placewright_core::Error| why.to_string();
        let parent = model.parent(id).map_err(fails)?;
        let parent = parent.filter(|parent| *parent != model.root());
        match turn {
            0 => {
                let class = model.class_name(id).map_err(fails)?.to_string();
                let id = net(id);
                self.changes.push(match parent {
                    None => Change::Service { id, class },
                    Some(_) => Change::Create { id, class },
                });
            }
            1 => {
                let name = Value::String(model.name(id).map_err(fails)?);
                let stored = model.properties(id).map_err(fails)?;
                for (property, value) in [("Name", &name)].into_iter().chain(stored) {
                    let encode = placewright_classdata::wire::encode_other;
                    // A reference to what is in no place is one to nothing.
                    let there = |to| {
                        let is = model.is_descendant_of(to, model.root()) == Ok(true);
                        is.then(|| net(to))
                    };
                    let value = WireValue::from_value(value, there, Some(encode));
                    self.changes.extend(value.map(|value| Change::Set {
                        id: net(id),
                        property: property.to_owned(),
                        value,
                    }));
                }
                if let Some(source) = source(id) {
                    self.tell(id, source);
                }
            }
            _ => self.changes.extend(parent.map(|parent| Change::Parent {
                id: net(id),
                parent: net(parent),
            })),
        }
        Ok(())
    }

    /// Writes down where an instance came from: for a script that has a file of its own, that
    /// one, and else the one the instance is in.
    fn tell(&mut self, id: InstanceId, source: &Source) {
        let text = source.of("Source").filter(|at| at.place == Place::File);
        let text = text.filter(|at| {
            let name = at.file.to_string_lossy();
            !MADE.iter().any(|ending| name.ends_with(ending))
        });
        let (file, place) = match &text {
            Some(at) => (&at.file, json!("text")),
            None => {
                let in_model = |at: &&crate::Origin| matches!(at.place, Place::Model(_));
                let origins = source.origins();
                let Some(at) = origins.iter().find(in_model).or(origins.first()) else {
                    return;
                };
                let place = match &at.place {
                    Place::Model(way) => json!(way),
                    _ => Json::Null,
                };
                (&at.file, place)
            }
        };
        let file = match self.numbers.get(&**file) {
            Some(number) => *number,
            None => {
                self.numbers.insert(file.to_path_buf(), self.files.len());
                self.files.push(file.to_path_buf());
                self.files.len() - 1
            }
        };
        self.from.push(json!([net(id).0, file, place]));
    }

    fn pack(&mut self) -> Result<(), String> {
        for message in ToClient::batches(std::mem::take(&mut self.changes)) {
            let bytes = placewright_transport::encode(&message);
            self.tree.extend(bytes.map_err(|why| why.to_string())?);
        }
        Ok(())
    }
}

/// The number of an instance, which is the same in the copy's file.
fn net(id: InstanceId) -> NetId {
    NetId(id.number() as u64)
}

impl Copied {
    /// The file's bytes. `unions` are the meshes that the place's unions were made into, whose
    /// parts the tree no longer has.
    pub fn bytes(mut self, unions: &Unions) -> Vec<u8> {
        let meshes = unions.meshes.iter();
        let meshes = meshes.map(|(name, bytes)| json!([name, bytes.len()]));
        self.says["unions"] = meshes.collect();
        let says = self.says.to_string();
        let mut bytes = BEGINS.to_vec();
        bytes.extend((says.len() as u64).to_le_bytes());
        bytes.extend(says.as_bytes());
        for (_, mesh) in &unions.meshes {
            bytes.extend(mesh);
        }
        bytes.extend(self.tree);
        bytes
    }
}

/// A copy's file, read as far as what it says.
struct Read {
    says: Json,
    bytes: Vec<u8>,
    /// Where in the bytes what is after that begins.
    after: usize,
}

fn read(file: &Path) -> Result<Read, Problem> {
    let wrong = |what: &str| {
        let fix = "Play the place from the editor again";
        Problem::new(file, None, what, fix)
    };
    let bytes = std::fs::read(file)
        .map_err(|why| wrong(&format!("the copy of a place cannot be read: {why}")))?;
    let begins = BEGINS.len() + 8;
    let length = bytes
        .get(BEGINS.len()..begins)
        .filter(|_| bytes.starts_with(BEGINS));
    let length = length.and_then(|length| length.try_into().ok());
    let length = length.map(|length| u64::from_le_bytes(length) as usize);
    let after = length.and_then(|length| begins.checked_add(length));
    let says = after.and_then(|after| bytes.get(begins..after));
    let says = says.and_then(|says| serde_json::from_slice(says).ok());
    match (says, after) {
        (Some(says), Some(after)) => Ok(Read { says, bytes, after }),
        _ => Err(wrong(
            "it is not the copy of a place that this version makes",
        )),
    }
}

/// Which place a file is the copy of.
pub fn place_copied(file: &Path) -> Result<PathBuf, Problem> {
    let says = read(file)?.says;
    Ok(says["place"].as_str().unwrap_or_default().into())
}

/// Opens the place as it is in the copy. `place` is its path.
pub(crate) fn open(file: &Path, place: &Path, classes: &Rc<ClassDb>) -> Result<Opened, Problem> {
    let read = read(file)?;
    let wrong = |what: String| Problem::new(file, None, what, "Play the place again");
    let mut rest = &read.bytes[read.after..];
    let mut unions = Unions::default();
    for union in read.says["unions"].as_array().into_iter().flatten() {
        let name = union[0].as_str().unwrap_or_default();
        let length = union[1].as_u64().unwrap_or_default() as usize;
        let Some((mesh, after)) = rest.split_at_checked(length) else {
            return Err(wrong("it ends too soon".to_owned()));
        };
        unions.meshes.push((name.to_owned(), mesh.to_vec()));
        rest = after;
    }
    let mut model = DataModel::new(Rc::clone(classes));
    let mut mirror = Mirror::new();
    mirror.set_other_coder(placewright_classdata::wire::decode_other);
    snapshot::apply(rest, &mut model, &mut mirror).map_err(wrong)?;
    let paths = read.says["files"].as_array().into_iter().flatten();
    let paths: Vec<Rc<Path>> = paths
        .map(|path| Path::new(path.as_str().unwrap_or_default()).into())
        .collect();
    let (mut sources, mut files) = (HashMap::new(), BTreeSet::new());
    let mut warnings = Vec::new();
    for from in read.says["from"].as_array().into_iter().flatten() {
        let id = mirror.instance(NetId(from[0].as_u64().unwrap_or_default()));
        let path = paths.get(from[1].as_u64().unwrap_or_default() as usize);
        let (Some(id), Some(path)) = (id, path) else {
            continue;
        };
        let mut source = Source::default();
        if from[2] == "text" {
            source.add(Rc::clone(path), Place::File);
            source.say_here("Source");
            files.insert(path.to_path_buf());
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    let text = Value::String(text.replace("\r\n", "\n").into());
                    model
                        .set_unchecked(id, "Source", text)
                        .map_err(|why| wrong(why.to_string()))?;
                }
                Err(why) => {
                    let what = format!("the script is played as it was, and cannot be read: {why}");
                    warnings.push(Problem::new(path, None, what, "Put it back"));
                }
            }
        } else {
            source.add(
                Rc::clone(path),
                match from[2].as_array() {
                    Some(way) => {
                        let way = way.iter().filter_map(Json::as_u64);
                        Place::Model(way.map(|at| at as usize).collect())
                    }
                    None => Place::File,
                },
            );
        }
        sources.insert(id, source);
    }
    model.take_pending();
    let numbers = model
        .instances()
        .filter_map(|id| Some((id, mirror.name(id)?.0)));
    let numbers = numbers.collect();
    let form = match place.extension() {
        _ if is_project(place) => Form::Project,
        Some(ending) if ending == "rbxlx" => Form::Xml,
        _ => Form::Binary,
    };
    Ok(Opened {
        model,
        form,
        skipped: Vec::new(),
        sources,
        warnings,
        files,
        stated_id: None,
        stated: None,
        unions,
        numbers,
    })
}
