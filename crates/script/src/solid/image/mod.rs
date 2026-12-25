//! `EditableImage`: where its pixels are kept, and what else is made of images.
//!
//! The pixels are a [`Canvas`] kept with the tree under a name of their own. That name
//! is the content `Content.fromObject` gives, so whatever takes an image takes one of
//! these, and the scene draws it as it is at each frame.

mod compose;
mod draw;
mod methods;
mod paint;
mod project;

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::made::{Came, Made, SCHEME};
use placewright_core::picture::{Canvas, MOST_SIDE};
use placewright_core::{InstanceId, Value};
use placewright_mesh::Transfer;
use placewright_pack::image::{decode, encode_png_with, Effort, Rgba};

pub(super) use compose::{compose, Layer, MAPS};
use draw::Source;
pub(super) use methods::pair_of;

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail};
use crate::runtime::Shared;

pub(super) const CLASS: &str = "EditableImage";

/// How large an image is made where a script gives no `Size`, as Roblox documents.
const USUAL_SIDE: u32 = 512;

pub(super) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    methods::METHODS.iter().map(|(name, _)| (*name, CLASS))
}

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    crate::runtime::call::add_methods(lua, shared, raw, CLASS, methods::METHODS)
}

/// What goes with one `EditableImage`.
#[derive(Default)]
struct Drawing {
    /// Its name as content.
    name: RefCell<Option<Rc<str>>>,
    /// Its pixels, until it is destroyed.
    canvas: RefCell<Option<Rc<Canvas>>>,
}

fn drawing(s: &Shared, id: InstanceId) -> mlua::Result<Rc<Drawing>> {
    let model = s.model.borrow();
    if model.is_a(id, CLASS) != Ok(true) {
        return fail("the content has to be of an EditableImage");
    }
    or_fail(model.attached(id))
}

/// The name an `EditableImage` has as content. `None` for any other instance.
pub(super) fn name_of(s: &Shared, id: InstanceId) -> Option<Rc<str>> {
    let drawing = drawing(s, id).ok()?;
    let name = drawing.name.borrow();
    name.clone()
}

fn canvas(s: &Shared, id: InstanceId) -> mlua::Result<Rc<Canvas>> {
    let canvas = drawing(s, id)?.canvas.borrow().clone();
    canvas.map_or_else(|| fail("the EditableImage has been destroyed"), Ok)
}

/// The image an argument is.
fn canvas_given(s: &Shared, given: &LuaValue, n: usize) -> mlua::Result<Rc<Canvas>> {
    let id = match instance_of(given) {
        None if given.is_nil() => return missing(n),
        Some(id) if s.model.borrow().is_a(id, CLASS) == Ok(true) => id,
        _ => return cannot_cast(given, CLASS),
    };
    canvas(s, id)
}

/// The `EditableImage` an argument is.
pub(super) fn given(s: &Shared, given: &LuaValue, n: usize) -> mlua::Result<InstanceId> {
    canvas_given(s, given, n)?;
    instance_of(given).map_or_else(|| missing(n), Ok)
}

/// A new `EditableImage` as large as another, with what that shows at `from` of the
/// corners of a mesh carried to `to`.
pub(super) fn carry(
    s: &Shared,
    image: InstanceId,
    mesh: &Transfer,
    from: &[[f32; 2]],
    to: &[[f32; 2]],
) -> mlua::Result<InstanceId> {
    let source = Source::of(&*canvas(s, image)?);
    let rgba = project::carry(&source, mesh, from, to);
    create(s, source.size, rgba)
}

/// A new `EditableImage` of these pixels.
pub(super) fn create(s: &Shared, size: [u32; 2], rgba: Vec<u8>) -> mlua::Result<InstanceId> {
    let Some(canvas) = Canvas::new(size, rgba).map(Rc::new) else {
        return fail(format!(
            "the Size of an EditableImage is from 1 to {MOST_SIDE} pixels each way"
        ));
    };
    let mut model = s.model.borrow_mut();
    let id = or_fail(model.create_unchecked(CLASS))?;
    let told = Value::Vector2(size.map(|side| side as f32));
    or_fail(model.set_unchecked(id, "Size", told))?;
    let name = Made::of(&model).keep_canvas(Rc::clone(&canvas), id);
    let drawing: Rc<Drawing> = or_fail(model.attached(id))?;
    drawing.name.replace(Some(name));
    drawing.canvas.replace(Some(canvas));
    Ok(id)
}

/// A new, clear `EditableImage` of the size a script gave, if it gave one.
pub(super) fn create_blank(s: &Shared, size: Option<[f32; 2]>) -> mlua::Result<InstanceId> {
    let size = size.map_or([USUAL_SIDE; 2], |size| size.map(|side| side as u32));
    // One too large is refused before any room is made for it.
    let pixels = if size.iter().all(|side| *side <= MOST_SIDE) {
        size[0] as usize * size[1] as usize
    } else {
        0
    };
    create(s, size, vec![0; pixels * 4])
}

/// Lets go of the pixels of one that was destroyed, and has nothing show it.
pub(super) fn destroyed(s: &Shared, id: InstanceId) {
    let Ok(drawing) = drawing(s, id) else {
        return;
    };
    drawing.canvas.take();
    if let Some(name) = name_of(s, id) {
        Made::of(&s.model.borrow()).remove(&name);
    }
}

/// Where the pixels of an image are.
#[derive(Clone)]
pub(super) enum From {
    /// A file of the game's pack, or one made as it runs.
    File(Rc<str>),
    /// An `EditableImage`.
    Drawn(InstanceId),
}

/// The file of this name, once it is here.
fn file(s: &Shared, name: &str) -> Option<Came> {
    let store = Made::of(&s.model.borrow());
    match store.file(name) {
        Some(bytes) => Some(Ok(bytes)),
        None if name.starts_with(SCHEME) => Some(Err("it is no longer kept".to_owned())),
        None => store.from_pack(name),
    }
}

/// Whether an image is here, or can never be. It is asked for if it is not.
fn is_here(s: &Shared, from: &From) -> bool {
    match from {
        From::Drawn(_) => true,
        From::File(name) => file(s, name).is_some(),
    }
}

/// The pixels of an image, or `None` while its file has still to come.
fn source(s: &Shared, from: &From) -> mlua::Result<Option<Source>> {
    let name = match from {
        From::Drawn(id) => return Ok(Some(Source::of(&*canvas(s, *id)?))),
        From::File(name) => name,
    };
    let bytes = match file(s, name) {
        None => return Ok(None),
        Some(Ok(bytes)) => bytes,
        Some(Err(why)) => return fail(format!("the image {name} is not here: {why}")),
    };
    match decode(&bytes) {
        Ok(image) => Ok(Some(small_enough(image))),
        Err(why) => fail(format!("the image {name} cannot be read: {why}")),
    }
}

/// An image no larger than an `EditableImage` may be: one that is, made smaller by a
/// whole number, each pixel the mean of those it covers.
fn small_enough(image: Rgba) -> Source {
    let by = image.width.max(image.height).div_ceil(MOST_SIDE).max(1);
    let whole = Source {
        size: [image.width, image.height],
        rgba: image.rgba,
    };
    if by == 1 {
        return whole;
    }
    let size = whole.size.map(|side| (side / by).max(1));
    let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (mut sum, mut plain) = ([0u32; 4], [0u32; 3]);
            let rows = y * by..((y + 1) * by).min(whole.size[1]);
            let mut count = 0;
            for row in rows {
                for column in x * by..((x + 1) * by).min(whole.size[0]) {
                    let pixel = whole.bytes(column as usize, row as usize);
                    let alpha = u32::from(pixel[3]);
                    for channel in 0..3 {
                        sum[channel] += u32::from(pixel[channel]) * alpha;
                        plain[channel] += u32::from(pixel[channel]);
                    }
                    sum[3] += alpha;
                    count += 1;
                }
            }
            for channel in 0..3 {
                let mean = sum[channel].checked_div(sum[3]);
                rgba.push(mean.unwrap_or(plain[channel] / count.max(1)) as u8);
            }
            rgba.push((sum[3] / count.max(1)) as u8);
        }
    }
    Source { size, rgba }
}

/// A new `EditableImage` with the pixels of an image, once they are here.
pub(super) fn copy(s: &Shared, from: &From) -> mlua::Result<Option<InstanceId>> {
    let Some(source) = source(s, from)? else {
        return Ok(None);
    };
    create(s, source.size, source.rgba).map(Some)
}

/// The image as it is now, as content of the running game that does not change.
pub(super) fn freeze(s: &Shared, id: InstanceId) -> mlua::Result<Rc<str>> {
    let canvas = canvas(s, id)?;
    {
        let model = s.model.borrow();
        Made::of(&model).tidy(&model);
    }
    let rgba = canvas.rgba();
    keep(s, canvas.size(), &rgba)
}

/// Keeps pixels as a file of the running game, and gives its name.
fn keep(s: &Shared, [width, height]: [u32; 2], rgba: &[u8]) -> mlua::Result<Rc<str>> {
    let bytes = or_fail(encode_png_with(width, height, rgba, Effort::Quick))?;
    Ok(Made::of(&s.model.borrow()).add(bytes))
}
