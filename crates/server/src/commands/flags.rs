//! How every command reads its flags.

use std::slice::Iter;
use std::str::FromStr;

/// The argument after `flag`, which is `what` it needs.
pub fn value(rest: &mut Iter<'_, String>, flag: &str, what: &str) -> Result<String, String> {
    rest.next()
        .cloned()
        .ok_or_else(|| format!("`{flag}` needs {what}"))
}

/// The whole number given to `flag`.
pub fn number<T: FromStr>(flag: &str, text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("`{flag}` needs a whole number, not `{text}`"))
}

/// Takes an argument that is no flag the command knows: its place, if it has none yet.
pub fn place(place: &mut Option<String>, arg: &str) -> Result<(), String> {
    if arg.starts_with('-') {
        return Err(format!("unknown option `{arg}`"));
    }
    if place.is_some() {
        return Err(format!("unexpected argument `{arg}`"));
    }
    *place = Some(arg.to_owned());
    Ok(())
}
