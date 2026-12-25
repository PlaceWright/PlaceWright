//! The mesh an `EditableMesh` edits: where it is kept, and how the parts that name it
//! come to show it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_core::made::Made;
use placewright_core::{InstanceId, Value};
use placewright_mesh::EditMesh;

use crate::runtime::call::{fail, or_fail};
use crate::runtime::task::Task;
use crate::runtime::Shared;

pub(super) const CLASS: &str = "EditableMesh";

/// What goes with one `EditableMesh`, for as long as there is one.
#[derive(Default)]
struct Editing {
    mesh: RefCell<EditMesh>,
    /// What the mesh is named, once a part shows it.
    live: RefCell<Option<Rc<str>>>,
    /// Whether it has changed since it was last given out to be shown.
    is_stale: Cell<bool>,
    /// How many times it was changed.
    edits: Cell<u64>,
}

fn editing(s: &Shared, id: InstanceId) -> mlua::Result<Rc<Editing>> {
    let model = s.model.borrow();
    if model.is_a(id, CLASS) != Ok(true) {
        return fail("the content has to be of an EditableMesh");
    }
    if model.is_destroyed(id) == Ok(true) {
        return fail("the EditableMesh has been destroyed");
    }
    or_fail(model.attached(id))
}

/// A new `EditableMesh` of a mesh.
pub(crate) fn create(s: &Shared, mesh: EditMesh) -> mlua::Result<InstanceId> {
    let id = {
        let mut model = s.model.borrow_mut();
        let id = or_fail(model.create_unchecked(CLASS))?;
        let is_fixed = Value::Bool(mesh.is_fixed());
        or_fail(model.set_unchecked(id, "FixedSize", is_fixed))?;
        id
    };
    editing(s, id)?.mesh.replace(mesh);
    Ok(id)
}

pub(crate) fn copy_of(s: &Shared, id: InstanceId) -> mlua::Result<EditMesh> {
    Ok(editing(s, id)?.mesh.borrow().clone())
}

/// How many times the mesh a content shows was changed, for one that a script edits.
pub(super) fn edits_of(s: &Shared, content: &str) -> Option<u64> {
    Some(editing(s, editor_of(s, content)?).ok()?.edits.get())
}

/// Asks something of the mesh.
pub(super) fn ask<T>(
    s: &Shared,
    id: InstanceId,
    of: impl FnOnce(&EditMesh) -> T,
) -> mlua::Result<T> {
    Ok(of(&editing(s, id)?.mesh.borrow()))
}

/// Changes the mesh. Parts that show it are drawn as it then is.
pub(super) fn change<T>(
    s: &Shared,
    id: InstanceId,
    of: impl FnOnce(&mut EditMesh) -> Result<T, String>,
) -> mlua::Result<T> {
    let editing = editing(s, id)?;
    let done = of(&mut editing.mesh.borrow_mut());
    editing.edits.set(editing.edits.get() + 1);
    if editing.live.borrow().is_some() && !editing.is_stale.replace(true) {
        // Once for all that is changed before this script and the rest have had their
        // turn.
        let task = Task::Host(Box::new(move |s| give_out(s, &editing)));
        s.schedule(task, |scheduler, task| scheduler.defer(task));
    }
    or_fail(done)
}

fn give_out(s: &Shared, editing: &Editing) {
    editing.is_stale.set(false);
    if let Some(live) = &*editing.live.borrow() {
        let bytes = editing.mesh.borrow().to_mesh().write();
        Made::of(&s.model.borrow()).put(live, bytes.into(), true);
    }
}

fn written(mesh: &EditMesh) -> mlua::Result<Vec<u8>> {
    let made = mesh.to_mesh();
    if made.triangles.is_empty() {
        return fail("the mesh has no faces");
    }
    Ok(made.write())
}

/// The content for a part that is to show the mesh, and to collide as it is now.
pub(crate) fn show(s: &Shared, id: InstanceId) -> mlua::Result<Rc<str>> {
    let editing = editing(s, id)?;
    let bytes = written(&editing.mesh.borrow())?;
    let model = s.model.borrow();
    let store = Made::of(&model);
    store.tidy(&model);
    let mut live = editing.live.borrow_mut();
    let live = live.get_or_insert_with(|| store.name_edited(id));
    // Of what is drawn: a vertex no face has counts for nothing.
    let drawn = or_fail(placewright_mesh::read(&bytes))?;
    let (low, high) = drawn.bounds();
    let size = [0, 1, 2].map(|axis| high[axis] - low[axis]);
    let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
    Ok(store.keep_edited(live, bytes.into(), size, middle))
}

/// The mesh as it is now, as content of the running game that does not change.
pub(super) fn freeze(s: &Shared, id: InstanceId) -> mlua::Result<Rc<str>> {
    let bytes = written(&editing(s, id)?.mesh.borrow())?;
    let model = s.model.borrow();
    let store = Made::of(&model);
    store.tidy(&model);
    Ok(store.add(bytes))
}

/// Lets go of the mesh of one that was destroyed: a part that shows it shows nothing,
/// and collides as it did.
pub(super) fn destroyed(s: &Shared, id: InstanceId) {
    let model = s.model.borrow();
    if model.is_a(id, CLASS) != Ok(true) {
        return;
    }
    let Ok(editing) = model.attached::<Editing>(id) else {
        return;
    };
    editing.mesh.take();
    if let Some(live) = editing.live.take() {
        Made::of(&model).remove(&live);
    }
}

/// The `EditableMesh` a part's content names, or the `EditableImage` one of an image
/// does, if there still is one.
pub(crate) fn editor_of(s: &Shared, content: &str) -> Option<InstanceId> {
    let model = s.model.borrow();
    let id = Made::of(&model).editor_of(content)?;
    let is_one = |class| model.is_a(id, class) == Ok(true);
    (is_one(CLASS) || is_one(super::image::CLASS)).then_some(id)
}

/// A field of the `Content` of what shows an `EditableMesh` or an `EditableImage`.
/// `None` for other values.
pub(crate) fn content_field(s: &Shared, value: &Value, key: &str) -> Option<Value> {
    /// `ContentSourceType.Object`.
    const OBJECT: u32 = 2;
    let Value::Content(Some(content)) = value else {
        return None;
    };
    if !placewright_core::made::is_object(content) {
        return None;
    }
    match key {
        "Uri" => Some(Value::Nil),
        "SourceType" => Some(Value::enum_item("ContentSourceType", OBJECT)),
        "Object" => Some(editor_of(s, content).map_or(Value::Nil, |id| Value::Instance(Some(id)))),
        _ => None,
    }
}
