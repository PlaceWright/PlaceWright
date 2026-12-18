//! What the wizard's tests share: a folder of their own, a small place of our own,
//! and the Baseplate where it is present.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// A small place file of our own: a workspace with one part.
pub const SMALL_PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="RBX1">
      <Properties><string name="Name">Floor</string></Properties>
    </Item>
  </Item>
</roblox>
"#;

/// An empty folder for one test, under the build folder.
pub fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("wizard")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Writes the small place into a folder.
pub fn small_place(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, SMALL_PLACE).unwrap();
    path
}

/// The Baseplate, from `PLACEWRIGHT_BASEPLATE` or the repository's `places` folder.
pub fn baseplate() -> Option<PathBuf> {
    let path = std::env::var_os("PLACEWRIGHT_BASEPLATE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../places/01-baseplate/Baseplate.rbxl")
        });
    if path.is_file() {
        Some(path)
    } else {
        println!("SKIPPED: no Baseplate at {}", path.display());
        None
    }
}
