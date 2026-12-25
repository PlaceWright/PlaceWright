//! The SQLite store against the checks every data store must pass, and what only a
//! store kept in a file can show: a value outlives the store, and two stores on one
//! file see each other's writes; and what only a store with a thread of its own can show: a
//! slow query holds nobody up, and a store that is dropped finishes its writes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use placewright_roles::conformance::{key, Blocking, START_MS};
use placewright_roles::{
    DataError, DataReply, DataRequest, DataStore, Entry, GameId, Write, KEPT_MS,
};
use placewright_store::SqliteDataStore;
use sqlx::{ConnectOptions, Executor, SqliteConnection};
use tokio::runtime::Runtime;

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

/// A store on a folder's file, with its replies waited for.
fn open(folder: &Path) -> Blocking<SqliteDataStore> {
    Blocking::new(SqliteDataStore::open_in(folder).unwrap())
}

/// Another program's connection to a folder's file, which runs plain SQL.
struct Other {
    runtime: Runtime,
    connection: SqliteConnection,
}

impl Other {
    fn open(folder: &Path) -> Other {
        Other::with(folder, false)
    }

    fn create(folder: &Path) -> Other {
        Other::with(folder, true)
    }

    fn with(folder: &Path, create: bool) -> Other {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(folder.join(placewright_store::FILE_NAME))
            .create_if_missing(create);
        let connection = runtime.block_on(options.connect()).unwrap();
        Other {
            runtime,
            connection,
        }
    }

    fn run(&mut self, sql: &'static str) {
        self.runtime.block_on(self.connection.execute(sql)).unwrap();
    }

    fn count(&mut self, sql: &'static str) -> i64 {
        let query = sqlx::query_scalar(sql).fetch_one(&mut self.connection);
        self.runtime.block_on(query).unwrap()
    }
}

placewright_roles::data_store_conformance!(fresh_store());

fn set(game: u64, value: u8) -> DataRequest {
    DataRequest::Set(key(game), Write::new([value], START_MS))
}

#[test]
fn the_values_of_an_older_file_are_kept() {
    let folder = fresh_folder();
    let mut old = Other::create(&folder);
    old.run(
        "CREATE TABLE entries (
            game INTEGER NOT NULL, store TEXT NOT NULL, scope TEXT NOT NULL, key TEXT NOT NULL,
            value BLOB NOT NULL, version INTEGER NOT NULL,
            PRIMARY KEY (game, store, scope, key)
        ) WITHOUT ROWID;
        CREATE TABLE versions (id INTEGER PRIMARY KEY CHECK (id = 0), last INTEGER NOT NULL);
        INSERT INTO versions VALUES (0, 7);
        INSERT INTO entries VALUES (1, 'coins', 'global', 'user_1', X'35', 7);
        PRAGMA user_version = 1;",
    );
    drop(old);
    let mut store = open(&folder);
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!((entry.value.as_slice(), entry.version.0), (&b"5"[..], 7));
    assert!(entry.info.created_ms > START_MS / 2);
    assert_eq!(store.set(&key(1), vec![6]).unwrap().0, 8);
    // The file is of the newer schema from then on.
    drop(store);
    assert_eq!(open(&folder).get(&key(1)).unwrap().unwrap().value, [6]);
}

#[test]
fn what_has_expired_is_removed_from_the_file() {
    let folder = fresh_folder();
    let mut store = open(&folder);
    let later = START_MS + KEPT_MS;
    store.set(&key(1), vec![1]).unwrap();
    store.write(&key(1), Write::new([2], later)).unwrap();
    store.set(&key(2), vec![1]).unwrap();
    store.remove(&key(2)).unwrap();
    let mut other = Other::open(&folder);
    assert_eq!(other.count("SELECT COUNT(*) FROM old_versions"), 2);
    let write = Write::new([3], later + KEPT_MS);
    store.write(&key(3), write).unwrap();
    assert_eq!(other.count("SELECT COUNT(*) FROM old_versions"), 0);
    assert_eq!(other.count("SELECT COUNT(*) FROM records"), 2);
}

#[test]
fn a_value_survives_closing_and_opening_the_file() {
    let folder = fresh_folder();
    let mut store = open(&folder);
    let version = store.set(&key(1), b"kept".to_vec()).unwrap();
    store.set(&key(2), b"other game".to_vec()).unwrap();
    drop(store);

    let mut store = open(&folder);
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!(
        (entry.value.as_slice(), entry.version),
        (&b"kept"[..], version)
    );
    // A version given before the restart is not given again after it.
    store.remove(&key(1)).unwrap();
    drop(store);
    let mut store = open(&folder);
    let new = store.set(&key(1), b"new".to_vec()).unwrap();
    assert!(new > version);
}

#[test]
fn a_value_of_one_game_is_not_read_under_another_after_a_restart() {
    let folder = fresh_folder();
    let mut store = open(&folder);
    store.set(&key(7), b"seven".to_vec()).unwrap();
    drop(store);

    let mut store = open(&folder);
    assert_eq!(store.get(&key(8)).unwrap(), None);
    assert_eq!(store.get(&key(0)).unwrap(), None);
    assert_eq!(store.get(&key(7)).unwrap().unwrap().value, b"seven");
    assert_eq!(key(7).game, GameId(7));
}

#[test]
fn a_write_by_another_store_on_the_file_is_a_conflict() {
    let folder = fresh_folder();
    let mut ours = open(&folder);
    let mut theirs = open(&folder);
    ours.set(&key(1), vec![1]).unwrap();

    // Both read the same version; they write after the other has.
    let seen = ours.get(&key(1)).unwrap().unwrap().version;
    assert_eq!(theirs.get(&key(1)).unwrap().unwrap().version, seen);
    let theirs_wrote = theirs.write_if(&key(1), Some(seen), vec![2]).unwrap();
    let late = ours.write_if(&key(1), Some(seen), vec![3]);
    assert!(matches!(
        late,
        Err(DataError::Conflict(Some(entry))) if entry.value == [2] && entry.version == theirs_wrote
    ));
    assert_eq!(ours.get(&key(1)).unwrap().unwrap().value, [2]);
}

#[test]
fn update_retries_until_its_write_lands() {
    let folder = fresh_folder();
    let mut ours = open(&folder);
    let mut theirs = open(&folder);
    ours.set(&key(1), vec![0]).unwrap();

    // Another store adds ten the first two times ours makes its value.
    let more = |old: Option<&Entry>, by| Some(Write::new([old.unwrap().value[0] + by], START_MS));
    let mut runs = 0;
    let entry = ours
        .update(&key(1), &mut |old| {
            runs += 1;
            if runs <= 2 {
                theirs.update(&key(1), &mut |old| more(old, 10)).unwrap();
            }
            more(old, 1)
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
    // Raise the schema version the way a newer program would.
    Other::open(&folder).run("PRAGMA user_version = 99");
    assert!(matches!(
        SqliteDataStore::open(folder.join(placewright_store::FILE_NAME)),
        Err(DataError::Failed(why)) if why.contains("newer")
    ));
}

#[test]
fn a_file_that_cannot_be_opened_is_an_error_of_open() {
    let missing = fresh_folder().join("no such folder").join("data.sqlite");
    assert!(matches!(
        SqliteDataStore::open(&missing),
        Err(DataError::Failed(why)) if why.contains("cannot open")
    ));
}

#[test]
fn a_write_asked_for_just_before_the_drop_is_in_the_file() {
    let folder = fresh_folder();
    let mut store = SqliteDataStore::open_in(&folder).unwrap();
    // Asked for and never polled: the drop must still carry every one out.
    for i in 0..50u8 {
        store.request(set(u64::from(i), i));
    }
    drop(store);

    let mut store = open(&folder);
    for i in 0..50u8 {
        assert_eq!(store.get(&key(u64::from(i))).unwrap().unwrap().value, [i]);
    }
}

/// How long a call that must not wait may take. The query it must not wait for is
/// held up for many times this.
const AT_ONCE: Duration = Duration::from_millis(100);

#[test]
fn a_slow_query_holds_up_neither_request_nor_poll() {
    let folder = fresh_folder();
    let mut store = open(&folder);
    store.set(&key(1), vec![1]).unwrap();
    // Another program takes the file's write lock, so a write of ours must wait.
    let mut other = Other::open(&folder);
    other.run("BEGIN IMMEDIATE");

    let held = Instant::now();
    let started = Instant::now();
    let write = store.store.request(set(1, 2));
    let read = store.store.request(DataRequest::Get(key(1)));
    assert!(started.elapsed() < AT_ONCE, "a request waited");
    while held.elapsed() < AT_ONCE * 5 {
        let started = Instant::now();
        let arrived = store.store.poll();
        assert!(started.elapsed() < AT_ONCE, "a poll waited");
        assert_eq!(arrived, [], "the write did not wait for the lock");
        std::thread::sleep(Duration::from_millis(10));
    }

    // Once the lock is let go the write lands, and the read behind it sees it.
    other.run("COMMIT");
    let DataReply::Stored(version, _) = store.wait(write).unwrap() else {
        panic!("a write was not answered as one");
    };
    let DataReply::Got(Some(entry)) = store.wait(read).unwrap() else {
        panic!("a read was not answered as one");
    };
    assert_eq!((entry.value.as_slice(), entry.version), (&[2][..], version));
}

#[test]
fn a_query_that_fails_is_an_error_reply_and_the_store_carries_on() {
    let folder = fresh_folder();
    let mut store = open(&folder);
    store.set(&key(1), vec![1]).unwrap();
    // Another program breaks the file under the store.
    let mut other = Other::open(&folder);
    other.run("ALTER TABLE records RENAME TO gone");

    let asked = [
        store.store.request(DataRequest::Get(key(1))),
        store.store.request(set(1, 2)),
        store.store.request(DataRequest::Remove {
            key: key(1),
            now_ms: START_MS,
        }),
        store.store.request(DataRequest::WriteIf {
            key: key(1),
            expected: None,
            write: Write::new([3], START_MS),
        }),
    ];
    for id in asked {
        assert!(matches!(store.wait(id), Err(DataError::Failed(_))));
    }

    // Mended, the same store answers again, and no failed write left a mark.
    other.run("ALTER TABLE gone RENAME TO records");
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, [1]);
    store.set(&key(1), vec![4]).unwrap();
    assert_eq!(store.get(&key(1)).unwrap().unwrap().value, [4]);
}

#[test]
fn the_store_is_used_from_inside_a_runtime() {
    let folder = fresh_folder();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut store = open(&folder);
        store.set(&key(1), vec![1]).unwrap();
        assert_eq!(store.get(&key(1)).unwrap().unwrap().value, [1]);
    });
}

#[test]
fn the_store_can_be_handed_to_another_thread() {
    let mut store = fresh_store();
    let asked = store.request(set(1, 1));
    let reply = std::thread::spawn(move || Blocking::new(store).wait(asked))
        .join()
        .unwrap();
    assert!(matches!(reply, Ok(DataReply::Stored(..))));
}
