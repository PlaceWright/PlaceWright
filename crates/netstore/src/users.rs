//! The identity role's user records in Postgres, so that coordinators and agents
//! on different machines share one set of users.
//!
//! Finding or making a credential's user is one transaction that first takes an
//! advisory lock named by the credential: two logins with the same new key, on any
//! machines, take turns, and the second finds the user the first made. Ids come from
//! a sequence, which never hands out a number twice.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use placewright_roles::{Credential, UserId, UserRecord, UserRecords};
use sqlx::postgres::PgPool;
use sqlx::{Connection, Row};

use crate::migrate::{describe, open_pool, parse_url, plain};

const STEPS: &[&str] = &["
CREATE SEQUENCE user_ids;
CREATE TABLE users (
    id bigint PRIMARY KEY,
    name text NOT NULL,
    display_name text NOT NULL
);
CREATE TABLE credentials (
    kind text NOT NULL,
    id bytea NOT NULL,
    user_id bigint NOT NULL REFERENCES users (id),
    PRIMARY KEY (kind, id)
);
"];

type Job = (Credential, Sender<Result<UserRecord, String>>);

/// User records in a Postgres database. Ids count up from 1 and are never given
/// twice. It is `Send`. A call waits for its answer, at most about
/// [`NETWORK_TIMEOUT`](crate::NETWORK_TIMEOUT) twice over when the database is down;
/// it is asked only at login.
pub struct PostgresUserRecords {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    place: String,
}

impl PostgresUserRecords {
    /// Connects to the database at a URL and makes or updates the schema, and waits
    /// for that.
    pub fn connect(url: &str) -> Result<Self, String> {
        let options = parse_url(url)?;
        let place = describe(&options);
        let (jobs, for_thread) = mpsc::channel();
        let (opened, was_opened) = mpsc::channel();
        let thread = crate::start_thread("placewright-users", move |runtime| {
            let pool = match runtime.block_on(open_pool(options, "users", STEPS)) {
                Ok(pool) => pool,
                Err(why) => {
                    let _ = opened.send(Err(why));
                    return;
                }
            };
            let _ = opened.send(Ok(()));
            serve(&runtime, &pool, &for_thread);
            runtime.block_on(pool.close());
        })?;
        match was_opened.recv() {
            Ok(result) => result?,
            Err(_) => return Err(format!("cannot open {place}: the thread stopped")),
        }
        Ok(PostgresUserRecords {
            jobs: Some(jobs),
            thread: Some(thread),
            place,
        })
    }

    /// Where the records are, without user or password.
    pub fn place(&self) -> &str {
        &self.place
    }
}

impl UserRecords for PostgresUserRecords {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        let gone = || "the user records' thread stopped".to_owned();
        let jobs = self.jobs.as_ref().ok_or_else(gone)?;
        let (reply, answer) = mpsc::channel();
        jobs.send((credential.clone(), reply)).map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

impl Drop for PostgresUserRecords {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(runtime: &tokio::runtime::Runtime, pool: &PgPool, jobs: &Receiver<Job>) {
    while let Ok((credential, reply)) = jobs.recv() {
        let answer = runtime.block_on(async {
            match tokio::time::timeout(crate::NETWORK_TIMEOUT * 2, user_for(pool, &credential))
                .await
            {
                Ok(Ok(record)) => Ok(record),
                Ok(Err(error)) => Err(format!("the user records failed: {}", plain(&error))),
                Err(_) => Err("the user records' database did not answer in time".to_owned()),
            }
        });
        let _ = reply.send(answer);
    }
}

/// The credential's name for its advisory lock: its kind and its bytes in hex.
fn lock_name(credential: &Credential) -> String {
    let mut name = format!("{}:", credential.kind());
    for byte in credential.id() {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

async fn user_for(pool: &PgPool, credential: &Credential) -> Result<UserRecord, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    let mut transaction = connection.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_name(credential))
        .execute(&mut *transaction)
        .await?;
    let found = sqlx::query(
        "SELECT users.id, users.name, users.display_name FROM credentials
         JOIN users ON users.id = credentials.user_id
         WHERE credentials.kind = $1 AND credentials.id = $2",
    )
    .bind(credential.kind())
    .bind(credential.id())
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(row) = found {
        let record = UserRecord {
            user: UserId(row.try_get("id")?),
            name: row.try_get("name")?,
            display_name: row.try_get("display_name")?,
        };
        transaction.commit().await?;
        return Ok(record);
    }
    let id: i64 = sqlx::query("SELECT nextval('user_ids')")
        .fetch_one(&mut *transaction)
        .await?
        .try_get(0)?;
    let user = UserId(id);
    let (name, display_name) = credential.new_user_names(user);
    sqlx::query("INSERT INTO users (id, name, display_name) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&name)
        .bind(&display_name)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("INSERT INTO credentials (kind, id, user_id) VALUES ($1, $2, $3)")
        .bind(credential.kind())
        .bind(credential.id())
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(UserRecord {
        user,
        name,
        display_name,
    })
}
