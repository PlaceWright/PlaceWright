//! A mesh has no upload of its own: it is sent in an FBX or glTF file, which becomes a
//! model, and its id is read from that.

use placewright_packager::naming::meshes_of_model;

/// The id of the one mesh in a model file.
pub(crate) fn in_model(bytes: &[u8]) -> Result<u64, String> {
    let mut ids = meshes_of_model(bytes)
        .map_err(|why| format!("the model that it became cannot be read: {why}"))?;
    match (ids.pop_first(), ids.len()) {
        (Some(id), 0) => Ok(id),
        (None, _) => Err("the model that it became has no mesh in it".to_owned()),
        (Some(_), more) => Err(format!(
            "the file holds {} meshes, and a path names one. Keep each in a file of its own",
            more + 1
        )),
    }
}
