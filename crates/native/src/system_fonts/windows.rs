//! Asks DirectWrite which font it falls back to, as the system's own text does.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory2, IDWriteFont, IDWriteFontCollection, IDWriteFontFallback,
    IDWriteLocalFontFileLoader, IDWriteNumberSubstitution, IDWriteTextAnalysisSource,
    IDWriteTextAnalysisSource_Impl, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_READING_DIRECTION, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
};
use windows_core::{implement, Interface, OutRef, Result};

use super::{FontWish, Place};

pub struct Finder {
    fallback: IDWriteFontFallback,
    /// All of its fonts, where its fallback knows none.
    fonts: Option<IDWriteFontCollection>,
}

impl Finder {
    pub fn new() -> Option<Finder> {
        // SAFETY: plain calls that give objects which count their own uses.
        unsafe {
            let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let fallback = factory.GetSystemFontFallback().ok()?;
            let mut fonts = None;
            let _ = factory.GetSystemFontCollection(&mut fonts, false);
            Some(Finder { fallback, fonts })
        }
    }

    pub fn find(&self, wish: &FontWish) -> Option<Place> {
        let style = if wish.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let weight = DWRITE_FONT_WEIGHT(i32::from(wish.weight));
        let character = wish.text.chars().next()?;
        let has = |font: &IDWriteFont| {
            // SAFETY: the font is a live object.
            unsafe { font.HasCharacter(u32::from(character)) }.is_ok_and(|has| has.as_bool())
        };
        let font = self
            .fall_back(wish, weight, style)
            .filter(has)
            .or_else(|| self.any(weight, style, has))?;
        place(&font).ok()
    }

    fn fall_back(
        &self,
        wish: &FontWish,
        weight: DWRITE_FONT_WEIGHT,
        style: DWRITE_FONT_STYLE,
    ) -> Option<IDWriteFont> {
        let text: Vec<u16> = wish.text.encode_utf16().collect();
        let length = u32::try_from(text.len()).ok()?;
        let source: IDWriteTextAnalysisSource = Asked {
            text,
            language: wish.language.encode_utf16().chain([0]).collect(),
        }
        .into();
        let (mut mapped, mut font, mut scale) = (0, None, 0.0);
        // SAFETY: what is written to outlives the call, and the source holds its text.
        unsafe {
            self.fallback.MapCharacters(
                &source,
                0,
                length,
                None,
                None,
                weight,
                style,
                DWRITE_FONT_STRETCH_NORMAL,
                &mut mapped,
                &mut font,
                &mut scale,
            )
        }
        .ok()?;
        font
    }

    /// The first font installed that has what is looked for.
    fn any(
        &self,
        weight: DWRITE_FONT_WEIGHT,
        style: DWRITE_FONT_STYLE,
        has: impl Fn(&IDWriteFont) -> bool,
    ) -> Option<IDWriteFont> {
        let fonts = self.fonts.as_ref()?;
        // SAFETY: the collection is a live object, and a place past its end is an error.
        unsafe {
            (0..fonts.GetFontFamilyCount()).find_map(|at| {
                let family = fonts.GetFontFamily(at).ok()?;
                let font = family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style);
                font.ok().filter(&has)
            })
        }
    }
}

/// Where a font's file is. One that is in no file of this machine's has no place.
fn place(font: &IDWriteFont) -> Result<Place> {
    // SAFETY: every pointer is to something that outlives the call it is given to. The key
    // belongs to the file object, which lives to the end.
    unsafe {
        let face = font.CreateFontFace()?;
        let mut count = 1;
        let mut file = None;
        face.GetFiles(&mut count, Some(&mut file))?;
        let file = file.ok_or(E_INVALIDARG)?;
        let loader: IDWriteLocalFontFileLoader = file.GetLoader()?.cast()?;
        let (mut key, mut size) = (ptr::null_mut::<c_void>(), 0);
        file.GetReferenceKey(&mut key, &mut size)?;
        let length = loader.GetFilePathLengthFromKey(key, size)?;
        let mut path = vec![0u16; length as usize + 1];
        loader.GetFilePathFromKey(key, size, &mut path)?;
        path.truncate(length as usize);
        Ok(Place {
            file: PathBuf::from(String::from_utf16_lossy(&path)),
            index: face.GetIndex(),
            weight: u16::try_from(font.GetWeight().0).unwrap_or(400),
            italic: font.GetStyle() != DWRITE_FONT_STYLE_NORMAL,
        })
    }
}

/// The text that is asked about, as DirectWrite reads it.
#[implement(IDWriteTextAnalysisSource)]
struct Asked {
    text: Vec<u16>,
    /// Ends in a zero.
    language: Vec<u16>,
}

impl IDWriteTextAnalysisSource_Impl for Asked_Impl {
    fn GetTextAtPosition(&self, at: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        let rest = self.text.get(at as usize..).filter(|rest| !rest.is_empty());
        // SAFETY: the caller gives two places to write to. The text lives as long as this
        // object, and DirectWrite does not write to it.
        unsafe {
            *text = rest.map_or(ptr::null_mut(), |rest| rest.as_ptr().cast_mut());
            *length = rest.map_or(0, |rest| rest.len() as u32);
        }
        Ok(())
    }

    fn GetTextBeforePosition(&self, at: u32, text: *mut *mut u16, length: *mut u32) -> Result<()> {
        let before = self.text.get(..at as usize).filter(|text| !text.is_empty());
        // SAFETY: as above.
        unsafe {
            *text = before.map_or(ptr::null_mut(), |before| before.as_ptr().cast_mut());
            *length = before.map_or(0, |before| before.len() as u32);
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(&self, at: u32, length: *mut u32, name: *mut *mut u16) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *length = (self.text.len() as u32).saturating_sub(at);
            *name = self.language.as_ptr().cast_mut();
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        at: u32,
        length: *mut u32,
        substitution: OutRef<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        // SAFETY: as above.
        unsafe { *length = (self.text.len() as u32).saturating_sub(at) };
        substitution.write(None)
    }
}
