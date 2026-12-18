//! The SQLite store against the checks every data store must pass, and what only a
//! store kept in a file can show: a value outlives the store, and two stores on one
//! file see each other's writes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use placewright_roles::conformance::key;
use placewright_roles::{DataError, DataStore, GameId};
use placewright_store::SqliteDataStore;

/// A new, empty folder under `target/`, for one test.
fn fresh_folder() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "store-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn fresh_store() -> SqliteDataStore {
    SqliteDataStore::open_in(fresh_folder()).unwrap()
}

placewright_roles::data_store_conformance!(fresh_store());

#[test]
fn a_value_survives_closing_and_opening_the_file() {
    let folder = fresh_folder();
    let mut store = SqliteDataStore::open_in(&folder).unwrap();
    let version = store.set(&key(1), b"kept".to_vec()).unwrap();
    store.set(&key(2), b"other game".to_vec()).unwrap();
    drop(store);

    let mut store = SqliteDataStore::open_in(&folder).unwrap();
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!(
        (entry.value.as_slice(), entry.version),
        (&b"kept"[..], version)
    );
    // A version given before the restart is not given again after it.
    store.remove(&key(1)).unwrap();
    drop(store);
    let mut store = SqliteDataStore::open_in(&folder).unwrap();
    let new = store.set(&key(1), b"new".to_vec()).unwrap();
    assert!(new > version);
}

#[test]
fn a_value_of_one_game_is_not_read_under_another_after_a_restart() {
    let folder = fresh_folder();
    let mut store = SqliteDataStore::open_in(&folder).unwrap();
    store.set(&key(7), b"seven".to_vec()).unwrap();
    drop(store);

    let store = SqliteDataStore::open_in(&folder).unwrap();
    assert_eq!(store.get(&key(8)).unwrap(), None);
    assert_eq!(store.get(&key(0)).unwrap(), None);
    assert_eq!(store.get(&key(7)).unwrap().unwrap().value, b"seven");
    assert_eq!(key(7).game, GameId(7));
}

#[test]
fn a_write_by_another_store_on_the_file_is_a_conflict() {
    let folder = fresh_folder();
    let mut ours = SqliteDataStore::open_in(&folder).unwrap();
    let mut theirs = SqliteDataStore::open_in(&folder).unwrap();
    ours.set(&key(1), vec![1]).unwrap();

    // Both read the same version; they write after the other has.
    let seen = ours.get(&key(1)).unwrap().unwrap().version;
    assert_eq!(theirs.get(&key(1)).unwrap().unwrap().version, seen);
    let theirs_wrote = theirs.write_if(&key(1), Some(seen), Some(vec![2])).unwrap();
    let late = ours.write_if(&key(1), Some(seen), Some(vec![3]));
    assert!(matches!(
        late,
        Err(DataError::Conflict(Some(entry))) if entry.value == [2] && Some(entry.version) == theirs_wrote
    ));
    assert_eq!(ours.get(&key(1)).unwrap().unwrap().value, [2]);
}

#[test]
fn update_retries_until_its_write_lands() {
    let folder = fresh_folder();
    let mut ours = SqliteDataStore::open_in(&folder).unwrap();
    let mut theirs = SqliteDataStore::open_in(&folder).unwrap();
    ours.set(&key(1), vec![0]).unwrap();

    // Another store adds ten the first two times ours reads.
    let mut runs = 0;
    let entry = ours
        .update(&key(1), &mut |old| {
            runs += 1;
            if runs <= 2 {
                theirs
                    .update(&key(1), &mut |old| Some(vec![old.unwrap()[0] + 10]))
                    .unwrap();
            }
            Some(vec![old.unwrap()[0] + 1])
        })
        .unwrap()
        .unwrap();
    assert_eq!((runs, entry.value.as_slice()), (3, &[21][..]));
    assert_eq!(theirs.get(&key(1)).unwrap(), Some(entry));
}

#[test]
fn a_file_from_a_newer_schema_is_refused() {
    let folder = fresh_folder();
    drop(SqliteDataStore::open_in(&folder).unwrap());
    let path = folder.join(placewright_store::FILE_NAME);
    // Raise the schema version the way a newer program would.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        use sqlx::{ConnectOptions, Executor};
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        connection
            .execute("PRAGMA user_version = 99")
            .await
            .unwrap();
    });
    assert!(matches!(
        SqliteDataStore::open(&path),
        Err(DataError::Failed(why)) if why.contains("newer")
    ));
}
