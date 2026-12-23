//! A Windows executable opened with `editpe`, and its resources changed.

use editpe::{Image, ResourceDirectory};

/// Reads an executable's bytes, or says they are not one.
pub fn parse(exe: &[u8]) -> Result<Image<'static>, String> {
    Image::parse(exe.to_vec()).map_err(|error| format!("it is not a Windows executable: {error}"))
}

/// An executable's bytes with its resources changed by `change`, everything else in
/// it kept. `what` names what is changed, for the error.
pub fn change_resources<E: std::fmt::Display>(
    mut image: Image<'_>,
    what: &str,
    change: impl FnOnce(&mut ResourceDirectory) -> Result<(), E>,
) -> Result<Vec<u8>, String> {
    let mut resources = image.resource_directory().cloned().unwrap_or_default();
    change(&mut resources).map_err(|error| format!("cannot set {what}: {error}"))?;
    image
        .set_resource_directory(resources)
        .map_err(|error| format!("cannot set {what}: {error}"))?;
    Ok(image.data().to_vec())
}
