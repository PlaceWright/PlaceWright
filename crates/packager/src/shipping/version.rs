//! The game's version information in its Windows executables: the name Task Manager
//! and the file's properties show, and the game's version.
//!
//! It is written as the executable's version resource with `editpe`, in pure Rust,
//! as the icon is: one string table in US English, Unicode, holding the game's name
//! as the product's name and the file's description, and its version.

use editpe::types::VersionU32;
use editpe::{Image, VersionInfo, VersionStringTable};

use crate::project::parse_version;

/// The language and code page of the string table: US English, Unicode.
const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 0x04b0;

/// What an executable's version information says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExeVersion {
    /// The product's name, `ProductName`.
    pub product: String,
    /// The file's description, `FileDescription`: what Task Manager shows.
    pub description: String,
    /// The version, `ProductVersion`, as written.
    pub version: String,
    /// The version as numbers, from the fixed part.
    pub numbers: [u16; 4],
}

/// Whether the bytes are a Windows executable `editpe` can change.
pub fn is_exe(exe: &[u8]) -> bool {
    Image::parse(exe.to_vec()).is_ok()
}

/// A Windows executable's bytes with version information naming the game `name`,
/// at `version`. Any it had is replaced; everything else in it is kept.
pub fn set_exe_version(exe: &[u8], name: &str, version: &str) -> Result<Vec<u8>, String> {
    let numbers = parse_version(version)?;
    let mut image = Image::parse(exe.to_vec())
        .map_err(|error| format!("it is not a Windows executable: {error}"))?;
    let mut info = VersionInfo::default();
    let fixed = VersionU32 {
        major: u32::from(numbers[0]) << 16 | u32::from(numbers[1]),
        minor: u32::from(numbers[2]) << 16 | u32::from(numbers[3]),
    };
    info.info.file_version = fixed;
    info.info.product_version = fixed;
    let mut table = VersionStringTable {
        key: format!("{LANGUAGE:04X}{CODE_PAGE:04X}"),
        ..VersionStringTable::default()
    };
    for (key, value) in [
        ("FileDescription", name.to_owned()),
        ("FileVersion", version.to_owned()),
        ("InternalName", name.to_owned()),
        ("OriginalFilename", format!("{name}.exe")),
        ("ProductName", name.to_owned()),
        ("ProductVersion", version.to_owned()),
    ] {
        table.strings.insert(key.to_owned(), value);
    }
    info.strings.push(table);
    info.vars.push(editpe::types::VersionU16 {
        major: LANGUAGE,
        minor: CODE_PAGE,
    });
    let mut resources = image.resource_directory().cloned().unwrap_or_default();
    resources
        .set_version_info(&info)
        .map_err(|error| format!("cannot set its version information: {error}"))?;
    image
        .set_resource_directory(resources)
        .map_err(|error| format!("cannot set its version information: {error}"))?;
    Ok(image.data().to_vec())
}

/// The version information of a Windows executable, `None` if it has none.
pub fn exe_version(exe: &[u8]) -> Result<Option<ExeVersion>, String> {
    let image = Image::parse(exe.to_vec())
        .map_err(|error| format!("it is not a Windows executable: {error}"))?;
    let Some(resources) = image.resource_directory() else {
        return Ok(None);
    };
    let Some(info) = resources
        .get_version_info()
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let string = |key: &str| {
        info.strings
            .iter()
            .find_map(|table| table.strings.get(key).cloned())
            .unwrap_or_default()
    };
    let fixed = info.info.product_version;
    let (major, minor) = (fixed.major, fixed.minor);
    Ok(Some(ExeVersion {
        product: string("ProductName"),
        description: string("FileDescription"),
        version: string("ProductVersion"),
        numbers: [
            (major >> 16) as u16,
            major as u16,
            (minor >> 16) as u16,
            minor as u16,
        ],
    }))
}
