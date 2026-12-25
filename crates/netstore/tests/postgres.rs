//! The Postgres data store against the checks every data store must pass, and what
//! only a shared database shows: two stores racing, a restart, a dropped connection;
//! and the Postgres user records with two callers racing on one new credential.
//!
//! The tests need a Postgres server whose URL is in `PLACEWRIGHT_TEST_POSTGRES`;
//! without it each passes at once, saying it was skipped. `scripts/db-check.sh`
//! starts a throwaway server and runs them. Each test works in a schema of its own.

use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use placewright_netstore::{PostgresDataStore, PostgresUserRecords};
use placewright_roles::conformance::{key, Blocking, START_MS};
use placewright_roles::{
    Credential, DataError, DataRequest, DataStore, GuestPublicKey, UserRecords, Write,
};
use sqlx::{Connection, Executor, PgConnection};

/// The test server's URL, if there is one.
fn server() -> Option<String> {
    std::env::var("PLACEWRIGHT_TEST_POSTGRES")
        .ok()
        .filter(|url| !url.is_empty())
}

/// Runs plain SQL on the test server.
fn admin(url: &str, sql: &str) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut connection = PgConnection::connect(url).await.unwrap();
        connection
            .execute(sqlx::AssertSqlSafe(sql.to_owned()))
            .await
            .unwrap();
        connection.close().await.unwrap();
    });
}

/// A URL on a new, empty schema of the test server, named for this test.
fn fresh_url() -> Option<String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let url = server()?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let schema = format!(
        "t_{}_{}_{nanos}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    admin(&url, &format!("CREATE SCHEMA {schema}"));
    let join = if url.contains('?') { '&' } else { '?' };
    Some(format!(
        "{url}{join}options[search_path]={schema}&application_name={schema}"
    ))
}

fn fresh_store() -> Option<PostgresDataStore> {
    fresh_url().map(|url| PostgresDataStore::connect(&url).unwrap())
}

fn open(url: &str) -> Blocking<PostgresDataStore> {
    Blocking::new(PostgresDataStore::connect(url).unwrap())
}

placewright_roles::data_store_conformance!(maybe fresh_store());

#[test]
fn a_database_that_cannot_be_reached_is_an_error_of_connect_that_hides_the_password() {
    // Nothing listens there, and the pool tries again until its time is up.
    let nothing = "postgres://someone:hunter2@127.0.0.1:1/game";
    let wait = Duration::from_millis(200);
    let Err(DataError::Failed(why)) = PostgresDataStore::connect_within(nothing, wait) else {
        panic!("a store connected to nothing");
    };
    assert!(why.contains("cannot reach"), "{why}");
    assert!(why.contains("127.0.0.1:1"), "{why}");
    assert!(!why.contains("hunter2"), "{why}");
    let Err(why) = PostgresUserRecords::connect_within(nothing, wait) else {
        panic!("records connected to nothing");
    };
    assert!(
        why.contains("cannot reach") && !why.contains("hunter2"),
        "{why}"
    );
    let Err(DataError::Failed(why)) = PostgresDataStore::connect("not a url hunter2") else {
        panic!("a bad URL was taken");
    };
    assert!(!why.contains("hunter2"), "{why}");
}

#[test]
fn of_two_stores_writing_from_the_same_version_one_wins() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    let mut ours = open(&url);
    let mut theirs = open(&url);
    for round in 0..50u8 {
        let seen = ours.set(&key(1), vec![round]).unwrap();
        let write = |value: u8| DataRequest::WriteIf {
            key: key(1),
            expected: Some(seen),
            write: Write::new([value], START_MS),
        };
        // Both are asked before either reply is waited for.
        let our_id = ours.store.request(write(1));
        let their_id = theirs.store.request(write(2));
        let outcomes = [ours.wait(our_id), theirs.wait(their_id)];
        assert_eq!(
            outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
            1,
            "{outcomes:?}"
        );
        assert!(outcomes
            .iter()
            .any(|outcome| matches!(outcome, Err(DataError::Conflict(Some(_))))));
    }
}

#[test]
fn updates_from_two_stores_on_two_threads_all_land() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    const EACH: u32 = 40;
    let writers: Vec<_> = (0..2)
        .map(|_| {
            let url = url.clone();
            thread::spawn(move || {
                let mut store = open(&url);
                for _ in 0..EACH {
                    store
                        .update(&key(1), &mut |old| {
                            let old = old.map_or(0, |old| {
                                u32::from_le_bytes(old.value.as_slice().try_into().unwrap())
                            });
                            Some(Write::new((old + 1).to_le_bytes(), START_MS))
                        })
                        .unwrap();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    let value = open(&url).get(&key(1)).unwrap().unwrap().value;
    assert_eq!(u32::from_le_bytes(value.try_into().unwrap()), 2 * EACH);
}

#[test]
fn a_value_and_the_versions_outlive_the_store() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    let mut store = open(&url);
    let version = store.set(&key(1), b"kept".to_vec()).unwrap();
    store.set(&key(u64::MAX), b"far".to_vec()).unwrap();
    drop(store);
    let mut store = open(&url);
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!(
        (entry.value.as_slice(), entry.version),
        (&b"kept"[..], version)
    );
    assert_eq!(store.get(&key(u64::MAX)).unwrap().unwrap().value, b"far");
    store.remove(&key(1)).unwrap();
    drop(store);
    assert!(open(&url).set(&key(1), b"new".to_vec()).unwrap() > version);
}

#[test]
fn the_values_of_an_older_database_are_kept() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    admin(
        &url,
        "CREATE TABLE placewright_schema (part text PRIMARY KEY, version integer NOT NULL);
         INSERT INTO placewright_schema VALUES ('data', 1);
         CREATE TABLE entries (
             game bigint NOT NULL, store text NOT NULL, scope text NOT NULL, key text NOT NULL,
             value bytea NOT NULL, version bigint NOT NULL,
             PRIMARY KEY (game, store, scope, key)
         );
         CREATE SEQUENCE entry_versions START 8;
         INSERT INTO entries VALUES (1, 'coins', 'global', 'user_1', '5', 7);",
    );
    let mut store = open(&url);
    let entry = store.get(&key(1)).unwrap().unwrap();
    assert_eq!((entry.value.as_slice(), entry.version.0), (&b"5"[..], 7));
    assert!(entry.info.created_ms > START_MS / 2);
    assert_eq!(store.set(&key(1), vec![6]).unwrap().0, 8);
}

#[test]
fn a_database_from_a_newer_schema_is_refused() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    drop(open(&url));
    admin(
        &url,
        "UPDATE placewright_schema SET version = 99 WHERE part = 'data'",
    );
    let Err(DataError::Failed(why)) = PostgresDataStore::connect(&url) else {
        panic!("a newer schema was taken");
    };
    assert!(why.contains("newer"), "{why}");
}

#[test]
fn a_dropped_connection_fails_at_most_one_request_and_the_store_carries_on() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    let mut store = open(&url);
    store.set(&key(1), b"before".to_vec()).unwrap();
    // Another session ends every connection of this test, as a restart would.
    let name = url.rsplit("application_name=").next().unwrap().to_owned();
    admin(
        &server().unwrap(),
        &format!(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity
             WHERE application_name = '{name}' AND pid <> pg_backend_pid()"
        ),
    );
    let mut failures = 0;
    let value = loop {
        match store.get(&key(1)) {
            Ok(entry) => break entry.unwrap().value,
            Err(DataError::Failed(_)) if failures < 1 => failures += 1,
            Err(error) => panic!("the store did not carry on: {error}"),
        }
    };
    assert_eq!(value, b"before");
    store.set(&key(1), b"after".to_vec()).unwrap();
}

fn guest(byte: u8) -> Credential {
    Credential::GuestKey(GuestPublicKey([byte; 32]))
}

#[test]
fn two_callers_with_one_new_credential_get_one_user() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    // Make the schema before the race, so the race is on the user alone.
    drop(PostgresUserRecords::connect(&url).unwrap());
    for byte in 0..10u8 {
        let callers: Vec<_> = (0..4)
            .map(|_| {
                let url = url.clone();
                thread::spawn(move || {
                    let mut records = PostgresUserRecords::connect(&url).unwrap();
                    records.user_for(&guest(byte)).unwrap()
                })
            })
            .collect();
        let users: Vec<_> = callers.into_iter().map(|c| c.join().unwrap()).collect();
        assert!(users.iter().all(|user| *user == users[0]), "{users:?}");
    }
    let mut records = PostgresUserRecords::connect(&url).unwrap();
    let ids: Vec<i64> = (0..10)
        .map(|byte| records.user_for(&guest(byte)).unwrap().user.0)
        .collect();
    assert_eq!(ids, (1..=10).collect::<Vec<i64>>());
    let first = records.user_for(&guest(0)).unwrap();
    assert_eq!(
        (first.name.as_str(), first.display_name.as_str()),
        ("Guest1", "Guest1")
    );
}

#[test]
fn an_id_is_never_given_twice_even_after_a_user_is_removed() {
    let Some(url) = fresh_url() else {
        return eprintln!("skipped: no Postgres to test against");
    };
    let mut records = PostgresUserRecords::connect(&url).unwrap();
    let first = records.user_for(&guest(1)).unwrap();
    let second = records.user_for(&guest(2)).unwrap();
    drop(records);
    admin(
        &url,
        &format!(
            "DELETE FROM credentials WHERE user_id = {0}; DELETE FROM users WHERE id = {0}",
            second.user.0
        ),
    );
    let mut records = PostgresUserRecords::connect(&url).unwrap();
    assert_eq!(records.user_for(&guest(1)).unwrap(), first);
    let third = records.user_for(&guest(3)).unwrap();
    assert!(third.user.0 > second.user.0);
    assert_eq!(records.user_for(&guest(3)).unwrap(), third);
}
