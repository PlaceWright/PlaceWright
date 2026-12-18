//! A native client's guest key in its save folder.

use std::path::{Path, PathBuf};

use placewright_login::{GuestKey, KeyStore, SEED_LEN};
use placewright_store::{guest_key, GuestKeyFile, KEY_FILE_NAME};

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("guest-key")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Every file in a folder, so a test can see that nothing was left beside the key.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The protection this platform writes a key with.
const WRITTEN: &str = if cfg!(windows) { "dpapi-user" } else { "plain" };

#[test]
fn a_key_is_made_on_the_first_run_and_the_same_after() {
    let save = folder("same");
    let first = guest_key(&save).unwrap();
    let file = save.join(KEY_FILE_NAME);
    let kept = std::fs::read_to_string(&file).unwrap();
    let header = format!("placewright guest key 1 {WRITTEN}\n");
    assert!(kept.starts_with(&header), "{kept:?}");
    assert!(kept.ends_with('\n'), "{kept:?}");
    assert_eq!(guest_key(&save).unwrap().public(), first.public());
    // Loading a key in the form this platform writes leaves the file as it is.
    assert_eq!(std::fs::read_to_string(&file).unwrap(), kept);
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
    assert!(error.contains("delete it"), "{error}");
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
    assert_eq!(names(&save), [KEY_FILE_NAME]);
}

#[test]
fn a_key_in_the_first_form_is_upgraded_once_and_stays_the_same_key() {
    let save = folder("upgrade");
    std::fs::create_dir_all(&save).unwrap();
    let file = save.join(KEY_FILE_NAME);
    let seed: [u8; SEED_LEN] = std::array::from_fn(|i| (i * 7 + 1) as u8);
    std::fs::write(&file, format!("{}\n", hex(&seed))).unwrap();
    let before = GuestKey::from_seed(&seed).public();

    assert_eq!(guest_key(&save).unwrap().public(), before);
    let upgraded = std::fs::read_to_string(&file).unwrap();
    assert!(
        upgraded.starts_with(&format!("placewright guest key 1 {WRITTEN}\n")),
        "{upgraded:?}"
    );
    assert_eq!(names(&save), [KEY_FILE_NAME]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // The upgraded file gives the same key and is not rewritten again. DPAPI wraps
    // with fresh randomness each time, so on Windows a rewrite would change the bytes.
    assert_eq!(guest_key(&save).unwrap().public(), before);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), upgraded);
}

#[cfg(windows)]
mod windows {
    use super::*;

    #[test]
    fn a_new_key_is_protected_and_the_file_holds_no_copy_of_the_seed() {
        let save = folder("protected");
        std::fs::create_dir_all(&save).unwrap();
        let file = save.join(KEY_FILE_NAME);
        let seed: [u8; SEED_LEN] = std::array::from_fn(|i| (i * 13 + 5) as u8);
        assert_eq!(GuestKeyFile::new(&file).keep(seed).unwrap(), seed);

        let bytes = std::fs::read(&file).unwrap();
        let text = String::from_utf8(bytes.clone())
            .unwrap()
            .to_ascii_lowercase();
        assert!(
            text.starts_with("placewright guest key 1 dpapi-user\n"),
            "{text}"
        );
        assert!(!text.contains(&hex(&seed)), "the seed in hex: {text}");
        assert!(!bytes.windows(SEED_LEN).any(|run| run == seed));
        let payload = text.lines().nth(1).unwrap();
        let unhexed: Vec<u8> = (0..payload.len() / 2)
            .map(|i| u8::from_str_radix(&payload[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        assert!(!unhexed.windows(SEED_LEN).any(|run| run == seed));

        assert_eq!(GuestKeyFile::new(&file).load().unwrap(), Some(seed));
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
    }

    #[test]
    fn a_protected_key_that_does_not_unwrap_is_an_error_and_is_left_alone() {
        let save = folder("flipped");
        guest_key(&save).unwrap();
        let file = save.join(KEY_FILE_NAME);
        let text = std::fs::read_to_string(&file).unwrap();
        // Flip a digit in the middle of the wrapped key.
        let (header, payload) = text.split_once('\n').unwrap();
        let mut payload: Vec<char> = payload.chars().collect();
        let middle = payload.len() / 2;
        payload[middle] = if payload[middle] == '0' { '1' } else { '0' };
        let flipped = format!("{header}\n{}", payload.iter().collect::<String>());
        std::fs::write(&file, &flipped).unwrap();

        let error = guest_key(&save).unwrap_err();
        assert!(error.contains("Windows protects it"), "{error}");
        assert!(error.contains("delete the file"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), flipped);
        assert_eq!(names(&save), [KEY_FILE_NAME]);
    }

    #[test]
    fn a_key_that_cannot_be_rewritten_is_used_as_it_is_and_upgraded_later() {
        use std::os::windows::fs::OpenOptionsExt;

        let save = folder("busy");
        std::fs::create_dir_all(&save).unwrap();
        let file = save.join(KEY_FILE_NAME);
        let seed = [9; SEED_LEN];
        let bare = format!("{}\n", hex(&seed));
        std::fs::write(&file, &bare).unwrap();
        let before = GuestKey::from_seed(&seed).public();

        // Open with only reading shared, so the file can be read but not renamed over.
        const FILE_SHARE_READ: u32 = 1;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&file)
            .unwrap();
        assert_eq!(guest_key(&save).unwrap().public(), before);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), bare);
        assert_eq!(names(&save), [KEY_FILE_NAME]);
        drop(held);

        assert_eq!(guest_key(&save).unwrap().public(), before);
        let upgraded = std::fs::read_to_string(&file).unwrap();
        assert!(upgraded.starts_with("placewright guest key 1 dpapi-user\n"));
    }

    #[test]
    fn a_plain_key_from_another_system_is_upgraded_too() {
        let save = folder("plain");
        std::fs::create_dir_all(&save).unwrap();
        let file = save.join(KEY_FILE_NAME);
        let seed = [4; SEED_LEN];
        std::fs::write(
            &file,
            format!("placewright guest key 1 plain\n{}\n", hex(&seed)),
        )
        .unwrap();
        assert_eq!(
            guest_key(&save).unwrap().public(),
            GuestKey::from_seed(&seed).public()
        );
        let upgraded = std::fs::read_to_string(&file).unwrap();
        assert!(upgraded.starts_with("placewright guest key 1 dpapi-user\n"));
    }
}

#[cfg(not(windows))]
#[test]
fn a_key_protected_on_windows_is_an_error_here_and_is_left_alone() {
    let save = folder("from-windows");
    std::fs::create_dir_all(&save).unwrap();
    let file = save.join(KEY_FILE_NAME);
    let text = "placewright guest key 1 dpapi-user\n01000000d08c9ddf\n";
    std::fs::write(&file, text).unwrap();
    let error = guest_key(&save).unwrap_err();
    assert!(error.contains("made on Windows"), "{error}");
    assert!(error.contains("delete the file"), "{error}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}
