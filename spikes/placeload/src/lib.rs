//! Throwaway spike: can the rbx-dom crates load our place files?
//! The library is the part that must also build for wasm32-unknown-unknown.

use rbx_dom_weak::WeakDom;
use rbx_reflection::ReflectionDatabase;

/// The database bundled in the crate. `rbx_reflection_database::get()` (the
/// loaders' default) first looks for an override file on disk, which we do
/// not want: the result must not depend on the machine.
pub fn db() -> &'static ReflectionDatabase<'static> {
    rbx_reflection_database::get_bundled()
}

pub fn load_binary(bytes: &[u8]) -> Result<WeakDom, String> {
    rbx_binary::Deserializer::new()
        .reflection_database(db())
        .deserialize(bytes)
        .map_err(|e| e.to_string())
}

pub fn load_xml(bytes: &[u8], behavior: rbx_xml::DecodePropertyBehavior) -> Result<WeakDom, String> {
    let options = rbx_xml::DecodeOptions::new()
        .reflection_database(db())
        .property_behavior(behavior);
    rbx_xml::from_reader(bytes, options).map_err(|e| e.to_string())
}

/// Number of instances below the root, or -1 on error. Exported so the wasm
/// build keeps both loaders and the database.
#[no_mangle]
pub unsafe extern "C" fn placeload_count(ptr: *const u8, len: usize, xml: u32) -> i32 {
    let bytes = std::slice::from_raw_parts(ptr, len);
    let dom = if xml != 0 {
        load_xml(bytes, rbx_xml::DecodePropertyBehavior::IgnoreUnknown)
    } else {
        load_binary(bytes)
    };
    match dom {
        Ok(dom) => dom.descendants().count() as i32 - 1,
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn placeload_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}
