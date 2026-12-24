//! Meshes and images a running game makes: what solid modelling, `EditableMesh` and
//! `EditableImage` come to.
//!
//! A part names its mesh by a content id. One the game came with is in its pack; one
//! made as the game runs is kept here, with the tree it was made in, under a name of
//! this module's. A server's reach its clients by that name. Images are named so too.
//!
//! A name may end in where the middle of the mesh is in its part, as a share of the
//! part's size: solid modelling keeps the frame of the part it began with, so what it
//! makes need not lie about the middle of its own part.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::picture::Canvas;
use crate::tree::datamodel::{DataModel, InstanceId};
use crate::tree::read::Reader;
use crate::union;
use crate::value::Value;

/// What the name of everything made as the game runs begins with.
pub const SCHEME: &str = "placewright://made/";

/// What the name of an image a script draws on begins with.
pub const DRAWN: &str = "placewright://made/drawn/";

/// What the name of a mesh a script edits begins with.
pub const EDITED: &str = "placewright://made/edited/";

/// Whether what a content id names is an object a script works on, which stays on the
/// side it was made on.
pub fn is_object(content: &str) -> bool {
    content.starts_with(EDITED) || content.starts_with(DRAWN)
}

/// A mesh a script edits, as a part names it.
///
/// Such a part collides as the mesh was when it was made, and shows it as it is now at
/// the scale it had then. So its content names the mesh as it was, a file of its own
/// under the name of the one that changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edited<'a> {
    /// The name of the mesh as it is now.
    pub live: &'a str,
    /// The size and the middle of the mesh as it was.
    pub size: [f32; 3],
    pub middle: [f32; 3],
}

/// Reads the content of a part that shows a mesh a script edits.
pub fn edited(content: &str) -> Option<Edited<'_>> {
    let (object, was) = content.strip_prefix(EDITED)?.split_once('/')?;
    let (_, numbers) = was.split_once(':')?;
    let mut numbers = numbers.split(',').map(|n| n.parse::<f32>().ok());
    let mut three = || Some([numbers.next()??, numbers.next()??, numbers.next()??]);
    Some(Edited {
        live: &content[..EDITED.len() + object.len()],
        size: three()?,
        middle: three()?,
    })
}

/// Between the name of a mesh and where its middle is in the part.
const AT: char = '@';

/// How many bytes of files are made here before those nothing names are dropped.
const ROOM: usize = 32 * 1024 * 1024;

/// The name of a mesh whose middle is `middle` times the size of its part away from the
/// middle of the part.
pub fn off_centre(file: &str, middle: [f32; 3]) -> Rc<str> {
    if middle == [0.0; 3] {
        return file.into();
    }
    let [x, y, z] = middle;
    format!("{file}{AT}{x},{y},{z}").into()
}

/// The file a content id names, and where the middle of the mesh is in its part, as a
/// share of the part's size.
pub fn split(content: &str) -> (&str, [f32; 3]) {
    let parted = content.rsplit_once(AT).filter(|_| is_ours(content));
    let read = parted.and_then(|(file, at)| {
        let mut numbers = at.split(',').map(|n| n.parse::<f32>().ok());
        let mut next = || numbers.next().flatten().filter(|n| n.is_finite());
        Some((file, [next()?, next()?, next()?]))
    });
    read.unwrap_or((content, [0.0; 3]))
}

fn is_ours(content: &str) -> bool {
    content.starts_with(SCHEME)
}

/// The mesh a part that is made of one names: a `MeshPart` or a union.
pub fn mesh_of(part: Reader<'_>) -> Option<Rc<str>> {
    let property = if part.is(union::CLASS) {
        union::MESH
    } else if part.is("MeshPart") {
        "MeshContent"
    } else {
        return None;
    };
    part.content(property).filter(|name| !name.is_empty())
}

/// Where the middle of a part's solid is in the part, in studs. It is the part's own
/// middle for all but what solid modelling made off it.
pub fn middle_of(part: Reader<'_>) -> [f32; 3] {
    let Some(name) = mesh_of(part).filter(|name| is_ours(name)) else {
        return [0.0; 3];
    };
    let size = part.vector("Size").unwrap_or_default();
    let (_, middle) = split(&name);
    [0, 1, 2].map(|axis| middle[axis] * size[axis])
}

#[derive(Clone, Debug)]
struct File {
    bytes: Rc<[u8]>,
    /// Counts up by one for each that is put here.
    serial: u64,
    /// Whether it was made here, and did not come from the server.
    own: bool,
}

/// A file a script waits for, as it came from the game's pack.
pub type Came = Result<Rc<[u8]>, String>;

/// The meshes and images made in one tree, and those of the game's pack that scripts ask
/// for.
#[derive(Debug)]
pub struct Made {
    files: RefCell<BTreeMap<Rc<str>, File>>,
    serial: Cell<u64>,
    /// Counts up by one each time some are dropped.
    drops: Cell<u64>,
    /// How many bytes were made here since the last were dropped, and how many may be
    /// before the next are.
    since: Cell<usize>,
    room: Cell<usize>,
    wanted: RefCell<BTreeSet<Rc<str>>>,
    asked: RefCell<BTreeSet<Rc<str>>>,
    came: RefCell<BTreeMap<Rc<str>, Came>>,
    fed: Cell<bool>,
    /// The object that edits each mesh or image, by its name, and how many of them were
    /// kept.
    editors: RefCell<BTreeMap<Rc<str>, InstanceId>>,
    edits: Cell<u64>,
    /// The images scripts draw on.
    canvases: RefCell<BTreeMap<Rc<str>, Rc<Canvas>>>,
}

impl Default for Made {
    fn default() -> Made {
        Made {
            files: RefCell::default(),
            serial: Cell::new(0),
            drops: Cell::new(0),
            since: Cell::new(0),
            room: Cell::new(ROOM),
            wanted: RefCell::default(),
            asked: RefCell::default(),
            came: RefCell::default(),
            fed: Cell::new(false),
            editors: RefCell::default(),
            edits: Cell::new(0),
            canvases: RefCell::default(),
        }
    }
}

/// A 128-bit FNV-1a of some bytes, which names them.
fn sum(bytes: &[u8]) -> u128 {
    const START: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const TIMES: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mix = |sum: u128, byte: &u8| (sum ^ u128::from(*byte)).wrapping_mul(TIMES);
    bytes.iter().fold(START, mix)
}

impl Made {
    /// The meshes made in a tree.
    pub fn of(model: &DataModel) -> Rc<Made> {
        model.attached(model.root()).unwrap_or_default()
    }

    /// Keeps a mesh file made here and gives its name, which is the same for the same
    /// bytes.
    pub fn add(&self, bytes: Vec<u8>) -> Rc<str> {
        let name: Rc<str> = format!("{SCHEME}{:032x}", sum(&bytes)).into();
        if !self.files.borrow().contains_key(&name) {
            self.since.set(self.since.get() + bytes.len());
            self.put(&name, bytes.into(), true);
        }
        name
    }

    /// Keeps a mesh file under a name of its own, in place of what had that name.
    pub fn put(&self, name: &str, bytes: Rc<[u8]>, own: bool) {
        self.serial.set(self.serial.get() + 1);
        let serial = self.serial.get();
        let file = File { bytes, serial, own };
        self.files.borrow_mut().insert(name.into(), file);
    }

    /// A name for the mesh an object edits, which is not kept yet.
    pub fn name_edited(&self, editor: InstanceId) -> Rc<str> {
        self.edits.set(self.edits.get() + 1);
        let name: Rc<str> = format!("{EDITED}{}", self.edits.get()).into();
        self.editors.borrow_mut().insert(name.clone(), editor);
        name
    }

    /// Keeps a mesh that is edited as it is now, of this size about this middle, for a
    /// part to show and collide as. Gives the content the part is to name.
    pub fn keep_edited(
        &self,
        live: &str,
        bytes: Rc<[u8]>,
        size: [f32; 3],
        middle: [f32; 3],
    ) -> Rc<str> {
        self.edits.set(self.edits.get() + 1);
        let ([a, b, c], [x, y, z]) = (size, middle);
        let name: Rc<str> = format!("{live}/{}:{a},{b},{c},{x},{y},{z}", self.edits.get()).into();
        self.since.set(self.since.get() + bytes.len());
        self.put(live, bytes.clone(), true);
        self.put(&name, bytes, true);
        name
    }

    /// The object that edits the mesh or the image a content id names.
    pub fn editor_of(&self, content: &str) -> Option<InstanceId> {
        let name = if content.starts_with(DRAWN) {
            content
        } else {
            edited(content)?.live
        };
        self.editors.borrow().get(name).copied()
    }

    /// Keeps an image an object draws on, and gives the name content is to give it.
    pub fn keep_canvas(&self, canvas: Rc<Canvas>, editor: InstanceId) -> Rc<str> {
        self.edits.set(self.edits.get() + 1);
        let name: Rc<str> = format!("{DRAWN}{}", self.edits.get()).into();
        self.editors.borrow_mut().insert(name.clone(), editor);
        self.canvases.borrow_mut().insert(name.clone(), canvas);
        name
    }

    /// The image of this name, if a script draws on it.
    pub fn canvas(&self, name: &str) -> Option<Rc<Canvas>> {
        self.canvases.borrow().get(name).cloned()
    }

    /// Forgets a file, or an image that was drawn on.
    pub fn remove(&self, name: &str) {
        let had_file = self.files.borrow_mut().remove(name).is_some();
        if self.canvases.borrow_mut().remove(name).is_some() || had_file {
            self.drops.set(self.drops.get() + 1);
        }
    }

    /// Takes a file the server made, or lets go of one it sends no bytes of. One this
    /// side made too is the same and stays its own; so does one something here still
    /// names, until nothing does.
    pub fn told(&self, model: &DataModel, name: &str, bytes: Vec<u8>) {
        let is_own = self.files.borrow().get(name).is_some_and(|file| file.own);
        if is_own || !is_ours(name) {
            return;
        }
        if !bytes.is_empty() {
            self.put(name, bytes.into(), false);
        } else if !names_in(model).contains(name) {
            self.remove(name);
        } else if let Some(file) = self.files.borrow_mut().get_mut(name) {
            file.own = true;
            self.since.set(self.since.get() + file.bytes.len());
        }
    }

    /// The file a content id names, if it was made as the game ran.
    pub fn file(&self, content: &str) -> Option<Rc<[u8]>> {
        if !is_ours(content) {
            return None;
        }
        let files = self.files.borrow();
        files.get(split(content).0).map(|file| file.bytes.clone())
    }

    /// The same for a file other sides are to have too: not one a script edits, which
    /// has a name of its own.
    pub fn shared(&self, file: &str) -> Option<Rc<[u8]>> {
        self.file(file).filter(|_| !is_object(file))
    }

    /// Which putting of a file this is, so that one put anew is known from the last.
    pub fn serial(&self, file: &str) -> Option<u64> {
        self.files.borrow().get(file).map(|file| file.serial)
    }

    /// Whether what a content id names is here: a file, or an image a script draws on.
    pub fn has(&self, content: &str) -> bool {
        self.canvases.borrow().contains_key(content)
            || self.files.borrow().contains_key(split(content).0)
    }

    /// How many times files were dropped.
    pub fn drops(&self) -> u64 {
        self.drops.get()
    }

    /// Drops the files made here that nothing in the tree names, once enough were made
    /// that it matters. What makes meshes calls it before it makes more.
    pub fn tidy(&self, model: &DataModel) {
        if self.since.get() < self.room.get() {
            return;
        }
        let mut named = names_in(model);
        let live = named
            .iter()
            .filter_map(|name| Some(edited(name)?.live.to_owned()));
        named.extend(live.collect::<Vec<_>>());
        let mut files = self.files.borrow_mut();
        let before = files.len();
        files.retain(|name, file| !file.own || named.contains(&**name));
        let left: usize = files.values().map(|file| file.bytes.len()).sum();
        if files.len() < before {
            self.drops.set(self.drops.get() + 1);
        }
        self.since.set(0);
        self.room.set(ROOM.max(left));
    }

    // ----- Files of the game's pack -----

    /// A mesh or an image of the game's pack as it came, or `None` if it has still to: it
    /// is wanted from then on.
    pub fn from_pack(&self, content: &str) -> Option<Came> {
        let came = self.came.borrow().get(content).cloned();
        if came.is_none() && self.asked.borrow_mut().insert(content.into()) {
            self.wanted.borrow_mut().insert(content.into());
        }
        came
    }

    /// The files first wanted since this was last asked, for the host to fetch.
    pub fn take_wanted(&self) -> BTreeSet<Rc<str>> {
        self.fed.set(true);
        self.wanted.take()
    }

    /// Whether the host fetches files at all.
    pub fn is_fed(&self) -> bool {
        self.fed.get()
    }

    /// Whether a script waits for a file.
    pub fn is_awaited(&self, content: &str) -> bool {
        self.asked.borrow().contains(content) && !self.came.borrow().contains_key(content)
    }

    /// Takes a file the host fetched.
    pub fn give(&self, content: &str, came: Came) {
        self.came.borrow_mut().insert(content.into(), came);
    }
}

/// The files the instances of a tree name in any property, those in none included.
fn names_in(model: &DataModel) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let alive = |id: &InstanceId| model.is_destroyed(*id) == Ok(false);
    for id in model.instances().filter(alive) {
        for (_, value) in model.properties(id).into_iter().flatten() {
            if let Value::Content(Some(name)) = value {
                if is_ours(name) {
                    named.insert(split(name).0.to_owned());
                }
            }
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_where_the_middle_is() {
        let made = Made::default();
        let file = made.add(vec![1, 2, 3]);
        assert_eq!(made.add(vec![1, 2, 3]), file);
        assert_eq!(off_centre(&file, [0.0; 3]), file);
        let name = off_centre(&file, [0.25, -0.1, 1e-9]);
        assert_eq!(split(&name), (&*file, [0.25, -0.1, 1e-9]));
        assert_eq!(made.file(&name).as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(split("rbxassetid://1@2,3,4").1, [0.0; 3]);
        assert_eq!(
            split("placewright://made/a@b,c").0,
            "placewright://made/a@b,c"
        );
    }

    #[test]
    fn a_part_of_a_mesh_that_is_edited_names_it_as_it_was() {
        let made = Made::default();
        let live = format!("{EDITED}1");
        let name = made.keep_edited(&live, [1].into(), [1.0, 2.5, 3.0], [0.0, -1.0, 1e-9]);
        let read = edited(&name).unwrap();
        assert_eq!(read.live, live);
        assert_eq!(
            (read.size, read.middle),
            ([1.0, 2.5, 3.0], [0.0, -1.0, 1e-9])
        );
        made.put(&live, [2].into(), true);
        assert_eq!(made.file(&name).as_deref(), Some(&[1][..]));
        assert_eq!(made.file(&live).as_deref(), Some(&[2][..]));
        assert_eq!(made.shared(&name), None);
        assert_eq!((edited(&live), edited("rbxassetid://1/2:3")), (None, None));
    }

    #[test]
    fn an_image_is_named_with_what_draws_on_it() {
        let mut model = DataModel::new(Rc::default());
        let editor = model.create_service("AssetService").ok();
        let editor = editor.unwrap_or(model.root());
        let made = Made::default();
        let canvas = Rc::new(Canvas::new([1, 1], vec![9; 4]).unwrap());
        let name = made.keep_canvas(canvas, editor);
        assert!(is_object(&name) && made.has(&name));
        assert_eq!(made.editor_of(&name), Some(editor));
        assert_eq!(made.shared(&name), None);
        made.remove(&name);
        assert!(!made.has(&name) && made.canvas(&name).is_none());
        assert_eq!((made.drops(), made.editor_of(&name)), (1, Some(editor)));
    }

    #[test]
    fn a_mesh_of_the_pack_is_wanted_once() {
        let made = Made::default();
        assert_eq!(made.from_pack("a"), None);
        assert_eq!(made.take_wanted().len(), 1);
        assert_eq!(made.from_pack("a"), None);
        assert!(made.take_wanted().is_empty() && made.is_awaited("a"));
        made.give("a", Err("none".to_owned()));
        assert_eq!(made.from_pack("a"), Some(Err("none".to_owned())));
        assert!(!made.is_awaited("a"));
    }
}
