//! Asks Android's font matcher, which the system's own text goes by.

use std::ffi::{CStr, CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::ptr::NonNull;

use super::{FontWish, Place};

pub struct Finder;

impl Finder {
    pub fn new() -> Option<Finder> {
        Some(Finder)
    }

    #[allow(unsafe_code)]
    pub fn find(&self, wish: &FontWish) -> Option<Place> {
        let text: Vec<u16> = wish.text.encode_utf16().collect();
        let length = u32::try_from(text.len())
            .ok()
            .filter(|length| *length > 0)?;
        let language = CString::new(wish.language.as_str()).ok()?;
        // SAFETY: both strings end in a zero and outlive the calls, the text is as long as
        // is said, and each object is given back once, after its last use.
        unsafe {
            let matcher = NonNull::new(ndk_sys::AFontMatcher_create())?;
            ndk_sys::AFontMatcher_setStyle(matcher.as_ptr(), wish.weight.min(1000), wish.italic);
            if !wish.language.is_empty() {
                ndk_sys::AFontMatcher_setLocales(matcher.as_ptr(), language.as_ptr());
            }
            let font = ndk_sys::AFontMatcher_match(
                matcher.as_ptr(),
                c"sans-serif".as_ptr(),
                text.as_ptr(),
                length,
                std::ptr::null_mut(),
            );
            ndk_sys::AFontMatcher_destroy(matcher.as_ptr());
            let font = NonNull::new(font)?;
            let path = ndk_sys::AFont_getFontFilePath(font.as_ptr());
            let place = (!path.is_null()).then(|| Place {
                file: OsStr::from_bytes(CStr::from_ptr(path).to_bytes()).into(),
                index: ndk_sys::AFont_getCollectionIndex(font.as_ptr()) as u32,
                weight: ndk_sys::AFont_getWeight(font.as_ptr()),
                italic: ndk_sys::AFont_isItalic(font.as_ptr()),
            });
            ndk_sys::AFont_close(font.as_ptr());
            place
        }
    }
}
