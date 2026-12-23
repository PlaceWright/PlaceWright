//! The parts of `utf8` that need Unicode's own tables: grapheme clusters and the normal
//! forms.

use mlua::{Lua, Table};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::runtime::call::{fail, guard, Args};

/// A text argument that is valid UTF-8.
fn valid(args: &Args) -> mlua::Result<String> {
    let mlua::Value::String(text) = args.get(0) else {
        return args.string(0);
    };
    match text.to_str() {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => fail("invalid UTF-8 code"),
    }
}

/// A byte position as Luau counts it, from 1 or back from the end, as an offset.
fn position(given: f64, len: usize) -> usize {
    let at = if given < 0.0 {
        len as f64 + given
    } else {
        given - 1.0
    };
    at.clamp(0.0, len as f64) as usize
}

/// Adds the functions to the table the library file reads.
pub(crate) fn register(lua: &Lua, raw: &Table) -> mlua::Result<()> {
    raw.raw_set(
        "graphemes",
        guard(lua, "graphemes", |lua, args| {
            let text = valid(&args)?;
            let first = position(args.number_or(1, 1.0)?, text.len());
            let last = position(args.number_or(2, -1.0)?, text.len());
            let to = (last + 1).min(text.len());
            let found = lua.create_table()?;
            // Clusters are those of the whole text, so one cut by the range is left out.
            for (at, cluster) in text.grapheme_indices(true) {
                let end = at + cluster.len();
                if at >= first && end <= to {
                    found.raw_push(at + 1)?;
                    found.raw_push(end)?;
                }
            }
            Ok(found)
        })?,
    )?;
    let forms = lua.create_table()?;
    forms.raw_set(
        "nfcnormalize",
        guard(lua, "nfcnormalize", |lua, args| {
            lua.create_string(valid(&args)?.nfc().collect::<String>())
        })?,
    )?;
    forms.raw_set(
        "nfdnormalize",
        guard(lua, "nfdnormalize", |lua, args| {
            lua.create_string(valid(&args)?.nfd().collect::<String>())
        })?,
    )?;
    raw.raw_set("utf8", forms)
}
