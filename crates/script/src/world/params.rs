//! `RaycastParams`, `OverlapParams` and `RaycastResult`: what a query is told and what
//! it gives, as script values.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods};
use mlua::{Value as LuaValue, Variadic};
use placewright_core::world::Filter;
use placewright_core::{DataModel, EnumKey, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, guard, instance_of, key_text, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, glue_meta, library, script_type_name};

const FILTER_ENUM: &str = "RaycastFilterType";
/// The number of `RaycastFilterType.Include`, once named `Whitelist`.
const INCLUDE: u32 = 1;

/// The most `OverlapParams.Tolerance` may be, in studs.
const MOST_TOLERANCE: f32 = 0.05;

/// Which of the two a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Raycast,
    Overlap,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Raycast => "RaycastParams",
            Kind::Overlap => "OverlapParams",
        }
    }
}

/// What a query is told.
#[derive(Clone, Debug)]
pub(crate) struct Params {
    kind: Kind,
    listed: Vec<InstanceId>,
    include: bool,
    /// The newer pair of lists, each nil until it is set.
    excluded: Option<Vec<InstanceId>>,
    included: Option<Vec<InstanceId>>,
    group: Rc<str>,
    by_can_collide: bool,
    /// Kept for the script that set it: every query here looks at what it must.
    brute: bool,
    ignore_water: bool,
    pub(crate) margin: f32,
    pub(crate) gradient: f32,
    most: usize,
    pub(crate) tolerance: f32,
}

impl Params {
    pub(crate) fn new(kind: Kind) -> Params {
        Params {
            kind,
            listed: Vec::new(),
            include: false,
            excluded: None,
            included: None,
            group: placewright_core::collision::DEFAULT.into(),
            by_can_collide: false,
            brute: false,
            ignore_water: false,
            margin: 0.0,
            gradient: 0.0,
            most: 0,
            tolerance: 0.0,
        }
    }

    /// Those of the older calls, which pass by a list or see only it.
    pub(crate) fn older(listed: Vec<InstanceId>, include: bool, ignore_water: bool) -> Params {
        Params {
            listed,
            include,
            ignore_water,
            ..Params::new(Kind::Raycast)
        }
    }

    /// The ones an argument gives, or the usual ones for nil.
    pub(crate) fn of(given: &LuaValue, kind: Kind) -> mlua::Result<Params> {
        if given.is_nil() {
            return Ok(Params::new(kind));
        }
        if let LuaValue::UserData(data) = given {
            if let Ok(params) = data.borrow::<ParamsRef>() {
                let params = params.0.borrow();
                if params.kind == kind {
                    return Ok(params.clone());
                }
            }
        }
        cannot_cast(given, kind.name())
    }

    /// Passes by one more part, whatever the lists say.
    pub(crate) fn pass_by(&mut self, part: InstanceId) {
        self.excluded.get_or_insert_default().push(part);
    }

    /// How many parts a query may give.
    pub(crate) fn most(&self) -> usize {
        if self.most == 0 {
            usize::MAX
        } else {
            self.most
        }
    }

    /// Asks something with these as the filter.
    pub(crate) fn filtered<R>(
        &self,
        model: &DataModel,
        root: InstanceId,
        ask: impl FnOnce(&Filter) -> R,
    ) -> R {
        let set = |list: &[InstanceId]| list.iter().copied().collect::<BTreeSet<_>>();
        let listed = set(&self.listed);
        let excluded = self.excluded.as_deref().map(set).unwrap_or_default();
        let included = self.included.as_deref().map(set);
        let under = |part: InstanceId, all: &BTreeSet<InstanceId>| {
            let mut at = Some(part);
            while let Some(id) = at.filter(|_| !all.is_empty()) {
                if all.contains(&id) {
                    return true;
                }
                at = model.parent(id).ok().flatten();
            }
            false
        };
        let skip = |part: InstanceId| {
            under(part, &listed) != self.include
                || under(part, &excluded)
                || included.as_ref().is_some_and(|all| !under(part, all))
        };
        ask(&Filter {
            world: (model.is_a(root, "WorldModel") == Ok(true)).then_some(root),
            skip: &skip,
            group: Some(&self.group),
            by_can_collide: self.by_can_collide,
            ignore_water: self.ignore_water,
        })
    }

    fn field(&self, lua: &Lua, shared: &Shared, key: &str) -> mlua::Result<Option<LuaValue>> {
        let flag = |b: bool| Ok(Some(LuaValue::Boolean(b)));
        let number = |n: f64| Ok(Some(LuaValue::Number(n)));
        let list = |ids: &[InstanceId]| {
            let all = crate::instance::instances(lua, shared, ids)?;
            Ok(Some(LuaValue::Table(all)))
        };
        let maybe = |ids: &Option<Vec<InstanceId>>| match ids {
            Some(ids) => list(ids),
            None => Ok(Some(LuaValue::Nil)),
        };
        match (self.kind, key) {
            (_, "FilterDescendantsInstances") => list(&self.listed),
            (_, "FilterType") => {
                let item = Value::enum_item(FILTER_ENUM, u32::from(self.include));
                shared.to_lua(lua, &item).map(Some)
            }
            (_, "ExcludeInstances") => maybe(&self.excluded),
            (_, "IncludeInstances") => maybe(&self.included),
            (_, "CollisionGroup") => Ok(Some(LuaValue::String(lua.create_string(&*self.group)?))),
            (_, "RespectCanCollide") => flag(self.by_can_collide),
            (_, "BruteForceAllSlow") => flag(self.brute),
            (Kind::Raycast, "IgnoreWater") => flag(self.ignore_water),
            (Kind::Raycast, "Margin") => number(self.margin.into()),
            (Kind::Raycast, "SizeGradient") => number(self.gradient.into()),
            (Kind::Overlap, "MaxParts") => number(self.most as f64),
            (Kind::Overlap, "Tolerance") => number(self.tolerance.into()),
            _ => Ok(None),
        }
    }

    fn set(&mut self, shared: &Shared, key: &str, value: &LuaValue) -> mlua::Result<()> {
        let flag = || match value {
            LuaValue::Boolean(b) => Ok(*b),
            _ => wrong(key, "boolean", value),
        };
        let number = |least: f32, most: f32| {
            let n = match value {
                LuaValue::Integer(n) => *n as f64,
                LuaValue::Number(n) => *n,
                _ => return wrong(key, "number", value),
            } as f32;
            if n.is_finite() && (least..=most).contains(&n) {
                Ok(n)
            } else {
                fail(format!("{key} is out of range"))
            }
        };
        let list = || match value {
            LuaValue::Table(_) => listed(value),
            _ => wrong(key, "Array", value),
        };
        let maybe = || {
            if value.is_nil() {
                Ok(None)
            } else {
                list().map(Some)
            }
        };
        match (self.kind, key) {
            (_, "FilterDescendantsInstances") => self.listed = list()?,
            (_, "FilterType") => {
                let model = shared.model.borrow();
                let classes = model.class_db();
                let item = match from_lua(value) {
                    Ok(Value::Enum(item)) if &*item.enum_name == FILTER_ENUM => Some(item.value),
                    Ok(Value::String(name)) => classes
                        .enum_item(FILTER_ENUM, EnumKey::Name(&name))
                        .map(|item| item.value),
                    Ok(Value::Number(n)) if n == 0.0 || n == 1.0 => Some(n as u32),
                    _ => None,
                };
                match item {
                    Some(item) => self.include = item == INCLUDE,
                    None => return wrong(key, FILTER_ENUM, value),
                }
            }
            (_, "ExcludeInstances") => self.excluded = maybe()?,
            (_, "IncludeInstances") => self.included = maybe()?,
            (_, "CollisionGroup") => match value {
                LuaValue::String(name) => self.group = name.to_string_lossy().into(),
                _ => return wrong(key, "string", value),
            },
            (_, "RespectCanCollide") => self.by_can_collide = flag()?,
            (_, "BruteForceAllSlow") => self.brute = flag()?,
            (Kind::Raycast, "IgnoreWater") => self.ignore_water = flag()?,
            (Kind::Raycast, "Margin") => self.margin = number(0.0, f32::MAX)?,
            (Kind::Raycast, "SizeGradient") => self.gradient = number(-1.0, f32::MAX)?,
            (Kind::Overlap, "MaxParts") => self.most = number(0.0, f32::MAX)? as usize,
            (Kind::Overlap, "Tolerance") => self.tolerance = number(0.0, MOST_TOLERANCE)?,
            _ => {
                let kind = self.kind.name();
                return fail(format!("{key} is not a valid member of {kind}"));
            }
        }
        Ok(())
    }

    /// `AddToFilter`: one instance, or an array of them, more in the list.
    fn add(&mut self, given: &LuaValue) -> mlua::Result<()> {
        match instance_of(given) {
            Some(id) => self.listed.push(id),
            None => self.listed.extend(listed(given)?),
        }
        Ok(())
    }

    fn text(&self) -> String {
        let shared = format!(
            "BruteForceAllSlow={}, RespectCanCollide={}, CollisionGroup={}, FilterDescendantsInstances={{{}}}",
            self.brute,
            self.by_can_collide,
            self.group,
            self.listed.len(),
        );
        match self.kind {
            Kind::Raycast => format!(
                "RaycastParams{{IgnoreWater={}, Margin={}, SizeGradient={}, {shared}}}",
                self.ignore_water, self.margin, self.gradient
            ),
            Kind::Overlap => format!(
                "OverlapParams{{MaxParts={}, Tolerance={}, {shared}}}",
                self.most, self.tolerance
            ),
        }
    }
}

/// Fails because a field cannot be given a value of that kind.
fn wrong<T>(key: &str, expected: &str, given: &LuaValue) -> mlua::Result<T> {
    let given = script_type_name(given);
    fail(format!(
        "Unable to assign property {key}. {expected} expected, got {given}"
    ))
}

/// The instances of an array.
pub(crate) fn listed(given: &LuaValue) -> mlua::Result<Vec<InstanceId>> {
    let LuaValue::Table(table) = given else {
        return cannot_cast(given, "Objects");
    };
    let mut all = Vec::new();
    for value in table.sequence_values::<LuaValue>() {
        let value = value?;
        match instance_of(&value) {
            Some(id) => all.push(id),
            None => return cannot_cast(&value, "Object"),
        }
    }
    Ok(all)
}

/// The params as a script holds them.
pub(crate) struct ParamsRef(RefCell<Params>);

/// New ones, as a script's `new` gives them.
pub(crate) fn blank(lua: &Lua, kind: Kind) -> mlua::Result<AnyUserData> {
    lua.create_userdata(ParamsRef(RefCell::new(Params::new(kind))))
}

/// What a cast hit, as a script holds it.
pub(crate) struct ResultRef {
    pub(crate) instance: InstanceId,
    pub(crate) distance: f32,
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    pub(crate) material: Option<Value>,
}

impl ResultRef {
    fn field(&self, lua: &Lua, shared: &Shared, key: &str) -> mlua::Result<Option<LuaValue>> {
        match key {
            "Instance" => shared.instance(lua, self.instance).map(Some),
            "Distance" => Ok(Some(LuaValue::Number(self.distance.into()))),
            "Position" => shared.to_lua(lua, &Value::Vector3(self.position)).map(Some),
            "Normal" => shared.to_lua(lua, &Value::Vector3(self.normal)).map(Some),
            "Material" => {
                let material = self.material.as_ref().unwrap_or(&Value::Nil);
                shared.to_lua(lua, material).map(Some)
            }
            _ => Ok(None),
        }
    }
}

impl UserData for ParamsRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "object", "userdata", &["__index", "__newindex"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, this, ()| Ok(this.0.borrow().text()));
    }
}

impl UserData for ResultRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "object", "userdata", &["__index", "__newindex"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_function("__tostring", |lua, this: AnyUserData| {
            let shared = lua.app_data_ref::<Rc<Shared>>().map(|s| s.clone());
            let (Some(shared), Ok(this)) = (shared, this.borrow::<ResultRef>()) else {
                return Ok("RaycastResult".to_owned());
            };
            let mut parts = Vec::new();
            for key in ["Distance", "Instance", "Material", "Position", "Normal"] {
                let value = this.field(lua, &shared, key)?.unwrap_or(LuaValue::Nil);
                let text: Variadic<LuaValue> = shared.tostring.call(value)?;
                let text = text.first().map(key_text).unwrap_or_default();
                parts.push(format!("{key} = {text}"));
            }
            Ok(format!("RaycastResult{{{}}}", parts.join(", ")))
        });
    }
}

/// What `typeof` gives for one of these.
pub(crate) fn type_name(data: &AnyUserData) -> Option<&'static str> {
    if let Ok(params) = data.borrow::<ParamsRef>() {
        return Some(params.0.borrow().kind.name());
    }
    data.is::<ResultRef>().then_some("RaycastResult")
}

/// Adds `RaycastParams.new`, `OverlapParams.new`, and what the glue indexes them with.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    for kind in [Kind::Raycast, Kind::Overlap] {
        let new = guard(lua, "new", move |lua, _| blank(lua, kind))?;
        libraries.raw_set(kind.name(), library(lua, vec![("new", new)])?)?;
    }

    let s = shared.clone();
    raw.raw_set(
        "object_index",
        guard(lua, "index", move |lua, args| {
            let key = key_text(args.get(1));
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value of another type");
            };
            let found = if let Ok(params) = data.borrow::<ParamsRef>() {
                if key == "AddToFilter" {
                    return Ok((LuaValue::Nil, true));
                }
                params.0.borrow().field(lua, &s, &key)?
            } else if let Ok(result) = data.borrow::<ResultRef>() {
                result.field(lua, &s, &key)?
            } else {
                None
            };
            match found {
                Some(value) => Ok((value, false)),
                None => {
                    let kind = type_name(data).unwrap_or("userdata");
                    fail(format!("{key} is not a valid member of {kind}"))
                }
            }
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "object_newindex",
        guard(lua, "newindex", move |_, args| {
            let key = key_text(args.get(1));
            let LuaValue::UserData(data) = args.get(0) else {
                return fail("attempt to index a value of another type");
            };
            match data.borrow::<ParamsRef>() {
                Ok(params) => params.0.borrow_mut().set(&s, &key, args.get(2)),
                Err(_) => fail(format!("{key} cannot be assigned to")),
            }
        })?,
    )?;

    let methods = lua.create_table()?;
    methods.raw_set(
        "AddToFilter",
        guard(lua, "AddToFilter", |_, args: Args| {
            if let LuaValue::UserData(data) = args.get(0) {
                if let Ok(params) = data.borrow::<ParamsRef>() {
                    return params.0.borrow_mut().add(args.get(1));
                }
            }
            crate::runtime::call::not_its_method("AddToFilter")
        })?,
    )?;
    raw.raw_set("object_methods", methods)
}
