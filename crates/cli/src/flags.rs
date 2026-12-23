//! How every command reads its arguments. `command` is what its messages start with,
//! such as `pack: `, or nothing.

use std::slice::Iter;

use crate::CliError;

/// The argument after a flag; `needs` says what is wrong when there is none.
pub(crate) fn value<'a>(rest: &mut Iter<'a, String>, needs: &str) -> Result<&'a str, CliError> {
    rest.next()
        .map(String::as_str)
        .ok_or_else(|| CliError::usage(needs))
}

/// Takes an argument that is no flag the command knows: its one path, if it has none
/// yet.
pub(crate) fn path<'a>(
    command: &str,
    path: &mut Option<&'a str>,
    arg: &'a str,
) -> Result<(), CliError> {
    if arg.starts_with('-') {
        return Err(CliError::usage(format!("{command}unknown option `{arg}`")));
    }
    if path.is_some() {
        return Err(CliError::usage(format!(
            "{command}unexpected argument `{arg}`"
        )));
    }
    *path = Some(arg);
    Ok(())
}
