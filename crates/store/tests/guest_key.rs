//! A native client's guest key in its save folder.

use std::path::PathBuf;

use placewright_login::{KeyStore, SEED_LEN};
use placewright_store::{guest_key, GuestKeyFile, KEY_FILE_NAME};

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("guest-key")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_key_is_made_on_the_first_run_and_the_same_after() {
    let save = folder("same");
    let first = guest_key(&save).unwrap();
    let file = save.join(KEY_FILE_NAME);
    let kept = std::fs::read_to_string(&file).unwrap();
    assert_eq!(kept.len(), SEED_LEN * 2 + 1, "{kept:?}");
    assert_eq!(guest_key(&save).unwrap().public(), first.public());
    // Another save folder is another guest.
    let other = guest_key(folder("other")).unwrap();
    assert_ne!(other.public(), first.public());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_key_that_cannot_be_read_is_an_error_and_is_left_alone() {
    let save = folder("damaged");
    std::fs::create_dir_all(&save).unwrap();
    let file = save.join(KEY_FILE_NAME);
    std::fs::write(&file, "not a key\n").unwrap();
    let error = guest_key(&save).unwrap_err();
    assert!(error.contains("cannot be read"), "{error}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not a key\n");
}

#[test]
fn keeping_a_seed_never_replaces_one_already_kept() {
    let save = folder("race");
    std::fs::create_dir_all(&save).unwrap();
    let mut first = GuestKeyFile::new(save.join(KEY_FILE_NAME));
    let mut second = first.clone();
    assert_eq!(first.load().unwrap(), None);
    assert_eq!(first.keep([1; SEED_LEN]).unwrap(), [1; SEED_LEN]);
    // Another run that also found no key keeps the one already there.
    assert_eq!(second.keep([2; SEED_LEN]).unwrap(), [1; SEED_LEN]);
    assert_eq!(second.load().unwrap(), Some([1; SEED_LEN]));
}
