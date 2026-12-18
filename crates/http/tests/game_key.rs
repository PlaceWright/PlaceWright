//! The game key kept in a folder.

use placewright_http::{GameKey, GamePublicKey, PRIVATE_FILE, PUBLIC_FILE};

#[test]
fn a_key_is_made_once_and_kept() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("game-key");
    let _ = std::fs::remove_dir_all(&folder);
    let (first, made) = GameKey::load_or_make(&folder).unwrap();
    assert!(made);
    assert!(folder.join(PRIVATE_FILE).is_file());
    let (second, made) = GameKey::load_or_make(&folder).unwrap();
    assert!(!made);
    assert_eq!(first.public(), second.public());
    let written = std::fs::read_to_string(folder.join(PUBLIC_FILE)).unwrap();
    assert_eq!(written.trim(), first.public().to_string());
    let read = GamePublicKey::from_argument(folder.join(PUBLIC_FILE).to_str().unwrap());
    assert_eq!(read.as_ref(), Ok(first.public()));
    assert!(GamePublicKey::from_argument("no-such-file").is_err());
    // A key file that is not one is an error, not a new key.
    std::fs::write(folder.join(PRIVATE_FILE), "not a key").unwrap();
    assert!(GameKey::load_or_make(&folder).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}
