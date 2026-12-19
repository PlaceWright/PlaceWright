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
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx")
        });
    if path.is_file() {
        Some(path)
    } else {
        println!("SKIPPED: no Baseplate at {}", path.display());
        None
    }
}

/// A runtimes folder of this program's build, as `scripts/fill-runtimes.sh` lays one
/// out. The servers and the browser client's files are a few bytes each: which are
/// there is what matters. The player is a few bytes too, or, with `real_player` on
/// Windows, this test program, a real executable the game's icon can be put on.
pub fn runtimes(folder: &Path, real_player: bool) -> PathBuf {
    use placewright_packager::outputs::{BUILD_FILE, LINUX, WINDOWS};
    let runtimes = folder.join("runtimes");
    std::fs::create_dir_all(runtimes.join(WINDOWS)).unwrap();
    std::fs::create_dir_all(runtimes.join(LINUX)).unwrap();
    std::fs::create_dir_all(runtimes.join("web/pkg")).unwrap();
    let player = runtimes.join(WINDOWS).join("placewright-player.exe");
    if real_player && cfg!(windows) {
        std::fs::copy(std::env::current_exe().unwrap(), &player).unwrap();
    } else {
        std::fs::write(&player, b"MZ a runtime").unwrap();
    }
    std::fs::write(
        runtimes.join(WINDOWS).join("placewright-server.exe"),
        b"MZ a server",
    )
    .unwrap();
    std::fs::write(
        runtimes.join(LINUX).join("placewright-server"),
        b"\x7fELF a server",
    )
    .unwrap();
    std::fs::write(runtimes.join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(runtimes.join("web/pkg/module.wasm"), b"\0asm").unwrap();
    std::fs::write(
        runtimes.join(BUILD_FILE),
        format!("{}\n", placewright_wizard::build::BUILD_ID),
    )
    .unwrap();
    runtimes
}

/// Every file under a folder, from it, with its bytes.
pub fn files(folder: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, into: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for item in std::fs::read_dir(at).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                into.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut all = std::collections::BTreeMap::new();
    walk(folder, folder, &mut all);
    all
}

/// Waits for a wizard's build to end, polling as the window does each frame.
pub fn wait_for_build(wizard: &mut placewright_wizard::Wizard) {
    let started = std::time::Instant::now();
    while wizard.poll_build() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(300),
            "the build did not end"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
