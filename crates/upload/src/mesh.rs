//! A mesh has no upload of its own: it is sent in an FBX or glTF file, which becomes a
//! model, and its id is read from that.

use std::collections::BTreeSet;

use placewright_core::value::asset::asset_id;
use placewright_project::each_text;

/// The id of the one mesh in a model file.
pub(crate) fn in_model(bytes: &[u8]) -> Result<u64, String> {
    let mut dom = placewright_place::read_dom(bytes)
        .map_err(|why| format!("the model that it became cannot be read: {why}"))?;
    let mut ids = BTreeSet::new();
    each_text(&mut dom, &mut |at, text| {
        if ["MeshId", "MeshContent"].contains(&at.property) {
            ids.extend(asset_id(text));
        }
        None
    });
    match (ids.pop_first(), ids.len()) {
        (Some(id), 0) => Ok(id),
        (None, _) => Err("the model that it became has no mesh in it".to_owned()),
        (Some(_), more) => Err(format!(
            "the file holds {} meshes, and a path names one. Keep each in a file of its own",
            more + 1
        )),
    }
}
