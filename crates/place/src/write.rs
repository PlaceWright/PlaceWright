//! Writes instances as a place or model file.

use placewright_classdata::names;
use rbx_dom_weak::WeakDom;
use rbx_types::Ref;

use crate::Format;

/// Writes the instances of `top`, and all that is under them, as a place or model file.
/// The same instances always give the same bytes.
///
/// What a file does not hold by the reflection database is left out, such as a part's
/// `CollisionFidelity`, and a property that the database does not know is written as it is.
pub fn write_dom(dom: &WeakDom, top: &[Ref], format: Format) -> Result<Vec<u8>, String> {
    let database = names::database();
    let mut bytes = Vec::new();
    match format {
        Format::Binary => rbx_binary::Serializer::new()
            .reflection_database(database)
            .serialize(&mut bytes, dom, top)
            .map_err(|why| why.to_string())?,
        Format::Xml => {
            let options = rbx_xml::EncodeOptions::new()
                .reflection_database(database)
                .property_behavior(rbx_xml::EncodePropertyBehavior::WriteUnknown);
            rbx_xml::to_writer(&mut bytes, dom, top, options).map_err(|why| why.to_string())?;
        }
    }
    Ok(bytes)
}
