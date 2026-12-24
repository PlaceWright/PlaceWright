//! What scripts put images on through `AssetService`: a `SurfaceAppearance`, a decal of
//! images they draw on, and a decal of layers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{IntoLua, IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use super::assets::{source, Source};
use super::image::{self, compose, pair_of, Layer};
use super::{add_waiting, single, Try, ASSETS};
use crate::runtime::call::{
    add_methods, cannot_cast, fail, instance_of, key_text, missing, or_fail, Args,
};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::OutputLevel;

pub(super) const METHODS: &[(&str, &str)] = &[
    ("CreateSurfaceAppearanceAsync", ASSETS),
    ("CreateDecalAsync", ASSETS),
    ("ComposeDecalAsync", ASSETS),
    ("GetComposedDecalLayers", ASSETS),
];

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let own = &[ASSETS];
    let (name, start) = ("CreateSurfaceAppearanceAsync", create_appearance);
    add_waiting(lua, shared, raw, name, own, start)?;
    add_waiting(lua, shared, raw, "CreateDecalAsync", own, create_decal)?;
    add_waiting(lua, shared, raw, "ComposeDecalAsync", own, compose_decal)?;
    add_methods(
        lua,
        shared,
        raw,
        ASSETS,
        &[("GetComposedDecalLayers", composed_layers)],
    )
}

fn dictionary(args: &Args, n: usize) -> mlua::Result<&Table> {
    match args.get(n) {
        LuaValue::Table(given) => Ok(given),
        LuaValue::Nil => missing(n),
        other => cannot_cast(other, "Dictionary"),
    }
}

/// The content that shows an image.
fn content(s: &Shared, from: &image::From) -> Value {
    Value::Content(match from {
        image::From::File(name) => Some(Rc::clone(name)),
        image::From::Drawn(id) => image::name_of(s, *id),
    })
}

/// Gives a new instance of a class these maps, by property.
fn with_maps(class: &'static str, maps: Vec<(&'static str, Value)>) -> Try {
    single(move |lua, s| {
        let made = {
            let mut model = s.model.borrow_mut();
            let made = or_fail(model.create(class))?;
            for (property, content) in &maps {
                or_fail(model.set_unchecked(made, property, content.clone()))?;
            }
            made
        };
        s.instance(lua, made).map(Some)
    })
}

fn create_appearance(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    /// The maps it is made with, and the property each is.
    const MAPS: [(&str, &str); 5] = [
        ("ColorMap", "ColorMapContent"),
        ("MetalnessMap", "MetalnessMapContent"),
        ("NormalMap", "NormalMapContent"),
        ("RoughnessMap", "RoughnessMapContent"),
        ("EmissiveMask", "EmissiveMaskContent"),
    ];
    let given = dictionary(args, 1)?;
    let mut maps = Vec::new();
    for (key, property) in MAPS {
        if let Some(source) = source(s, &given.raw_get(key)?)? {
            maps.push((property, content(s, &source.image()?)));
        }
    }
    Ok(with_maps("SurfaceAppearance", maps))
}

fn create_decal(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    /// Each key is the property it sets.
    const MAPS: [&str; 4] = [
        "TextureContent",
        "NormalMapContent",
        "MetalnessMapContent",
        "RoughnessMapContent",
    ];
    let given = dictionary(args, 1)?;
    let mut maps = Vec::new();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let key = key_text(&key);
        let Some(property) = MAPS.into_iter().find(|name| *name == key) else {
            let text = format!("CreateDecalAsync: {key} is not a map of a decal");
            s.emit(OutputLevel::Warn, &text);
            continue;
        };
        let Some(Source::Drawn(id)) = source(s, &value)? else {
            return fail(format!("{key} has to be content of an EditableImage"));
        };
        maps.push((property, content(s, &image::From::Drawn(id))));
    }
    if maps.is_empty() {
        return fail("at least one map has to be given");
    }
    Ok(with_maps("Decal", maps))
}

/// What goes with a decal that is, or is to be, composed.
#[derive(Default)]
struct Composed {
    is_busy: Cell<bool>,
    /// The layers it is of, and what each map came to.
    of: RefCell<Option<(Rc<[Layer]>, Maps)>>,
}

type Maps = [Option<Rc<str>>; image::MAPS.len()];

/// Keeps a decal busy until it is dropped, however the call ends.
struct Busy(Rc<Composed>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.is_busy.set(false);
    }
}

fn decal(s: &Shared, args: &Args) -> mlua::Result<(InstanceId, Rc<Composed>)> {
    let given = args.get(1);
    let model = s.model.borrow();
    match instance_of(given) {
        Some(id) if model.is_a(id, "Decal") == Ok(true) => Ok((id, or_fail(model.attached(id))?)),
        None if given.is_nil() => missing(1),
        _ => cannot_cast(given, "Decal"),
    }
}

fn layer(s: &Shared, given: &LuaValue) -> mlua::Result<Layer> {
    let LuaValue::Table(given) = given else {
        return cannot_cast(given, "Dictionary");
    };
    let mut layer = Layer {
        maps: [const { None }; image::MAPS.len()],
        scale: [1.0; 2],
        offset: [0.0; 2],
    };
    for (map, (key, ..)) in layer.maps.iter_mut().zip(image::MAPS) {
        let source = source(s, &given.raw_get(key)?)?;
        *map = source.map(Source::image).transpose()?;
    }
    if layer.maps[0].is_none() {
        return fail("every layer needs a ColorMap");
    }
    for (key, to) in [
        ("UVScale", &mut layer.scale),
        ("UVOffset", &mut layer.offset),
    ] {
        match given.raw_get(key)? {
            LuaValue::Nil => {}
            given => *to = pair_of(&given)?,
        }
    }
    Ok(layer)
}

fn compose_decal(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    const MOST: usize = 8;
    let (id, composed) = decal(s, args)?;
    let given = dictionary(args, 2)?;
    if given.raw_len() > MOST {
        return fail(format!("a decal has at most {MOST} layers"));
    }
    let layers = given.sequence_values::<LuaValue>();
    let layers: mlua::Result<Rc<[Layer]>> = layers.map(|given| layer(s, &given?)).collect();
    let layers = layers?;
    if layers.is_empty() {
        return fail("a decal needs at least one layer");
    }
    if composed.is_busy.replace(true) {
        return fail("ComposeDecalAsync is still at work on this decal");
    }
    let busy = Busy(composed);
    Ok(Box::new(move |_, s| {
        let Some(maps) = compose(s, &layers)? else {
            return Ok(None);
        };
        {
            let mut model = s.model.borrow_mut();
            for ((_, property, _), map) in image::MAPS.iter().zip(&maps) {
                or_fail(model.set(id, property, Value::Content(map.clone())))?;
            }
            or_fail(model.set(id, "ColorMapContent", Value::Content(None)))?;
        }
        busy.0.of.replace(Some((Rc::clone(&layers), maps)));
        flush_if_immediate(s);
        Ok(Some(MultiValue::new()))
    }))
}

fn composed_layers(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (id, composed) = decal(s, args)?;
    let told = lua.create_table()?;
    if let Some((layers, maps)) = &*composed.of.borrow() {
        // Setting any map undoes it.
        let is_so = {
            let of = s.model.borrow();
            let of = of.read(id);
            let mut maps = image::MAPS.iter().zip(maps);
            maps.all(|((_, property, _), map)| of.content(property) == *map)
                && of.content("ColorMapContent").is_none()
        };
        for layer in layers.iter().filter(|_| is_so) {
            let to = lua.create_table()?;
            for ((key, ..), map) in image::MAPS.iter().zip(&layer.maps) {
                if let Some(map) = map {
                    to.raw_set(*key, s.to_lua(lua, &content(s, map))?)?;
                }
            }
            if (layer.scale, layer.offset) != ([1.0; 2], [0.0; 2]) {
                to.raw_set("UVScale", s.to_lua(lua, &Value::Vector2(layer.scale))?)?;
                to.raw_set("UVOffset", s.to_lua(lua, &Value::Vector2(layer.offset))?)?;
            }
            told.raw_push(to)?;
        }
    }
    told.into_lua(lua)?.into_lua_multi(lua)
}
