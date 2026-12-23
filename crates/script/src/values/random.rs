//! `Random`, and the numbers everything else here that is random is drawn from.
//!
//! The public documentation names the generator behind `math.random`, a 32-bit PCG, and
//! not the one behind `Random`. `Random` here is a 32-bit PCG of our own, so a seed
//! gives the same numbers on every machine, and not those it gives in Studio.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{Lua, Table, UserData, UserDataFields, UserDataMethods, Value as LuaValue};
use placewright_core::Value;

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::{glue_meta, library};

/// The multiplier of the generator's steps, from the PCG paper.
const MULTIPLIER: u64 = 6_364_136_223_846_793_005;

/// A PCG-XSH-RR generator: 64 bits of state, 32 bits a draw.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Generator {
    state: u64,
    step: u64,
}

impl Generator {
    /// The generator that starts from a seed.
    pub(crate) fn new(seed: u64) -> Self {
        let mut made = Generator {
            state: 0,
            step: 105,
        };
        made.next_u32();
        made.state = made.state.wrapping_add(seed);
        made.next_u32();
        made
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(MULTIPLIER).wrapping_add(self.step | 1);
        let mixed = (((old >> 18) ^ old) >> 27) as u32;
        mixed.rotate_right((old >> 59) as u32)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        u64::from(self.next_u32()) << 32 | u64::from(self.next_u32())
    }

    /// A number from 0 up to and not with 1.
    fn unit(&mut self) -> f64 {
        // As many bits as a double holds.
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A whole number from 0 up to and not with `count`.
    pub(crate) fn below(&mut self, count: u64) -> u64 {
        ((u128::from(self.next_u64()) * u128::from(count)) >> 64) as u64
    }
}

/// One `Random`.
struct RandomRef(Cell<Generator>);

impl UserData for RandomRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(fields, "random", "Random", &["__index", "__newindex"]);
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, _, ()| Ok("Random"));
    }
}

/// Whether a script value is a `Random`.
pub(crate) fn is_random(data: &mlua::AnyUserData) -> bool {
    data.is::<RandomRef>()
}

/// Draws from the `Random` a method was called on.
fn draw<T>(args: &Args, with: impl FnOnce(&mut Generator) -> T) -> mlua::Result<T> {
    let LuaValue::UserData(data) = args.get(0) else {
        return fail("Expected ':' not '.' calling member function of Random");
    };
    let Ok(random) = data.borrow::<RandomRef>() else {
        return fail("Expected ':' not '.' calling member function of Random");
    };
    let mut generator = random.0.get();
    let drawn = with(&mut generator);
    random.0.set(generator);
    Ok(drawn)
}

/// A seed as a script gives it: its fraction dropped, and 0 for a number that does not
/// fit a 64-bit integer.
fn seed_of(number: f64) -> u64 {
    let whole = number.trunc();
    let fits = (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&whole);
    if fits {
        whole as i64 as u64
    } else {
        0
    }
}

/// A direction of length 1, every direction as likely as another.
fn unit_vector(generator: &mut Generator) -> [f32; 3] {
    let z = generator.unit() * 2.0 - 1.0;
    let turn = generator.unit() * std::f64::consts::TAU;
    let across = (1.0 - z * z).sqrt();
    [across * turn.cos(), across * turn.sin(), z].map(|n| n as f32)
}

fn next_integer(args: &Args) -> mlua::Result<f64> {
    let (a, b) = (
        args.number(1)?.trunc() as i64,
        args.number(2)?.trunc() as i64,
    );
    let (low, high) = (a.min(b), a.max(b));
    let more = high.wrapping_sub(low) as u64;
    let step = draw(args, |generator| match more.checked_add(1) {
        Some(count) => generator.below(count),
        None => generator.next_u64(),
    })?;
    Ok(low.wrapping_add(step as i64) as f64)
}

fn next_number(args: &Args) -> mlua::Result<f64> {
    if args.get(1).is_nil() && args.get(2).is_nil() {
        return draw(args, Generator::unit);
    }
    let (low, high) = (args.number(1)?, args.number(2)?);
    Ok(low + (high - low) * draw(args, Generator::unit)?)
}

/// Puts the items of an array in another order, each order as likely as another.
fn shuffle(args: &Args) -> mlua::Result<()> {
    let LuaValue::Table(list) = args.get(1) else {
        return args.bad(1, "table");
    };
    if list.is_readonly() {
        return fail("attempt to modify a readonly table");
    }
    let count = list.raw_len();
    for index in 1..=count {
        if list.raw_get::<LuaValue>(index)?.is_nil() {
            return fail("The table passed to Random:Shuffle must not have gaps");
        }
    }
    for last in (2..=count).rev() {
        let other = draw(args, |generator| generator.below(last as u64))? as usize + 1;
        let (a, b): (LuaValue, LuaValue) = (list.raw_get(last)?, list.raw_get(other)?);
        list.raw_set(last, b)?;
        list.raw_set(other, a)?;
    }
    Ok(())
}

/// Seeds what is drawn from when a script gives no seed: `math.random`, `Random.new()`,
/// `BrickColor.random` and the choice of a spawn.
pub(crate) fn seed(shared: &Shared, seed: u64) -> mlua::Result<()> {
    let mut generator = Generator::new(seed);
    let math: Table = shared.base_env.raw_get("math")?;
    let seeds: mlua::Function = math.raw_get("randomseed")?;
    seeds.call::<()>(f64::from(generator.next_u32() >> 1))?;
    let mut spawns = Generator::new(generator.next_u64());
    shared
        .players
        .borrow_mut()
        .set_random(move || spawns.next_u32());
    shared.random.set(generator);
    Ok(())
}

/// The next number of the runtime's own generator.
pub(crate) fn below(shared: &Shared, count: u64) -> u64 {
    let mut generator = shared.random.get();
    let drawn = generator.below(count);
    shared.random.set(generator);
    drawn
}

/// Adds `Random.new` to the libraries and the methods to the table the glue wraps.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let s = shared.clone();
    let new = guard(lua, "new", move |lua, args| {
        let seed = if args.get(0).is_nil() {
            let mut generator = s.random.get();
            let seed = generator.next_u64();
            s.random.set(generator);
            seed
        } else {
            seed_of(args.number(0)?)
        };
        lua.create_userdata(RandomRef(Cell::new(Generator::new(seed))))
    })?;
    libraries.raw_set("Random", library(lua, vec![("new", new)])?)?;

    let s = shared.clone();
    let methods = library(
        lua,
        vec![
            (
                "NextInteger",
                guard(lua, "NextInteger", |_, args| next_integer(&args))?,
            ),
            (
                "NextNumber",
                guard(lua, "NextNumber", |_, args| next_number(&args))?,
            ),
            (
                "NextUnitVector",
                guard(lua, "NextUnitVector", move |lua, args| {
                    s.to_lua(lua, &Value::Vector3(draw(&args, unit_vector)?))
                })?,
            ),
            ("Shuffle", guard(lua, "Shuffle", |_, args| shuffle(&args))?),
            (
                "Clone",
                guard(lua, "Clone", |lua, args| {
                    let generator = draw(&args, |generator| *generator)?;
                    lua.create_userdata(RandomRef(Cell::new(generator)))
                })?,
            ),
        ],
    )?;
    raw.raw_set("random_methods", methods)
}
