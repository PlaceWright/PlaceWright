//! The memory store's hash maps in Redis.
//!
//! A key is the Redis hash `<prefix>:mem:<game>:<length of the map's name>:<map's
//! name>:<key>`, the length keeping a colon in a name from running two keys
//! together. The hash holds the value, `v`, and its version, `n`, and Redis expires
//! it. Versions come from one counter, `<prefix>:mem:versions`, so none is given
//! twice. Every write is a Lua script, which Redis runs whole with nothing between,
//! so a checked write's check and write are one step on any number of machines.
//! Both keys of a script must be on one server: a Redis Cluster is not supported.

use placewright_roles::native::worker::StoreWorker;
use placewright_roles::{
    check_expiry, DataError, DataReply, DataResult, Entry, MemoryKey, MemoryRequest, MemoryStore,
    RequestId, Version,
};
use redis::aio::MultiplexedConnection;
use redis::Value;

use crate::redis_server::{connect, open_url, STOPPED};
use crate::{not_opened, with_runtime, NETWORK_TIMEOUT};

/// The name of the store's thread.
const THREAD: &str = "placewright-memory";

/// Stores a value with the next version: `KEYS` the hash and the counter, `ARGV`
/// the value and its expiry in milliseconds. Returns the version.
const SET: &str = "
local n = redis.call('INCR', KEYS[2])
redis.call('DEL', KEYS[1])
redis.call('HSET', KEYS[1], 'v', ARGV[1], 'n', n)
redis.call('PEXPIRE', KEYS[1], ARGV[2])
return n
";

/// Removes a key. Returns the value and version it had, or nils.
const REMOVE: &str = "
local old = redis.call('HMGET', KEYS[1], 'v', 'n')
redis.call('DEL', KEYS[1])
return old
";

/// The checked write: `ARGV` the expected version or an empty string for none,
/// `1` to store or `0` to remove, the value and its expiry. Returns `{1, version}`
/// or `{1}` once done, or `{0, value, version}` with what is there.
const WRITE_IF: &str = "
local old = redis.call('HMGET', KEYS[1], 'v', 'n')
local have = old[2]
if not have then have = '' end
if have ~= ARGV[1] then return {0, old[1], old[2]} end
if ARGV[2] == '0' then
    redis.call('DEL', KEYS[1])
    return {1}
end
local n = redis.call('INCR', KEYS[2])
redis.call('DEL', KEYS[1])
redis.call('HSET', KEYS[1], 'v', ARGV[3], 'n', n)
redis.call('PEXPIRE', KEYS[1], ARGV[4])
return {1, n}
";

/// One game server's handle on a memory store in a Redis server. It is `Send`.
/// Dropping it carries out the requests already made, then closes its connection.
pub struct RedisMemoryStore {
    worker: StoreWorker<MemoryRequest>,
}

impl RedisMemoryStore {
    /// Connects to the Redis server at a URL and waits for that. Every key starts
    /// with `prefix`.
    pub fn connect(url: &str, prefix: &str) -> Result<Self, String> {
        let (client, place) = open_url(url)?;
        let prefix = prefix.to_owned();
        let stopped = "the memory store's thread stopped";
        let worker = StoreWorker::open(THREAD, stopped, move |opened, requests| {
            with_runtime(THREAD, |runtime| {
                let mut connection = match runtime.block_on(connect(&client)) {
                    Ok(connection) => Some(connection),
                    Err(why) => return opened.tell(Err(format!("cannot reach {place}: {why}"))),
                };
                opened.tell(Ok(()));
                requests.answer_each(|request| {
                    runtime.block_on(async {
                        if connection.is_none() {
                            connection = Some(connect(&client).await.map_err(|why| {
                                DataError::Failed(format!("cannot reach {place}: {why}"))
                            })?);
                        }
                        let Some(live) = &mut connection else {
                            return Err(DataError::Failed("no connection".to_owned()));
                        };
                        let reply = carry_out(live, &prefix, request).await;
                        if matches!(&reply, Err(DataError::Failed(_))) {
                            // Whatever went wrong, the next request starts afresh.
                            connection = None;
                        }
                        reply
                    })
                });
            });
        })
        .map_err(|error| not_opened(THREAD, STOPPED.to_owned(), error))?;
        Ok(RedisMemoryStore { worker })
    }
}

impl MemoryStore for RedisMemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId {
        self.worker.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        self.worker.poll()
    }
}

fn hash_key(prefix: &str, key: &MemoryKey) -> Vec<u8> {
    let mut name =
        format!("{prefix}:mem:{}:{}:{}:", key.game.0, key.map.len(), key.map).into_bytes();
    name.extend_from_slice(key.key.as_bytes());
    name
}

fn bad(what: &str) -> DataError {
    DataError::Failed(format!(
        "the Redis server answered {what} in a way not expected"
    ))
}

/// Reads a version Redis gave as a number or as its digits.
fn version_of(value: &Value) -> Result<Version, DataError> {
    match value {
        Value::Int(n) => Ok(Version(*n as u64)),
        Value::BulkString(digits) => std::str::from_utf8(digits)
            .ok()
            .and_then(|digits| digits.parse().ok())
            .map(Version)
            .ok_or_else(|| bad("a version")),
        _ => Err(bad("a version")),
    }
}

/// A value and version as `HMGET` gives them, or nils for an absent key.
fn entry_of(value: Option<&Value>, version: Option<&Value>) -> Result<Option<Entry>, DataError> {
    match (value, version) {
        (None | Some(Value::Nil), _) | (_, None | Some(Value::Nil)) => Ok(None),
        (Some(Value::BulkString(value)), Some(version)) => Ok(Some(Entry {
            value: value.clone(),
            version: version_of(version)?,
        })),
        _ => Err(bad("an entry")),
    }
}

fn items(value: &Value) -> Result<&[Value], DataError> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(bad("a list")),
    }
}

async fn carry_out(
    connection: &mut MultiplexedConnection,
    prefix: &str,
    request: MemoryRequest,
) -> DataResult {
    let versions = format!("{prefix}:mem:versions");
    let eval = |script: &str, key: &MemoryKey| {
        let mut command = redis::cmd("EVAL");
        command
            .arg(script)
            .arg(2)
            .arg(hash_key(prefix, key))
            .arg(&versions);
        command
    };
    let call = async {
        match request {
            MemoryRequest::Get(key) => {
                let found: Value = redis::cmd("HMGET")
                    .arg(hash_key(prefix, &key))
                    .arg("v")
                    .arg("n")
                    .query_async(connection)
                    .await
                    .map_err(redis_failed)?;
                let found = items(&found)?;
                Ok(DataReply::Got(entry_of(found.first(), found.get(1))?))
            }
            MemoryRequest::Set {
                key,
                value,
                expires,
            } => {
                check_expiry(expires)?;
                let version: Value = eval(SET, &key)
                    .arg(value)
                    .arg(expires.as_millis() as u64)
                    .query_async(connection)
                    .await
                    .map_err(redis_failed)?;
                Ok(DataReply::Stored(version_of(&version)?))
            }
            MemoryRequest::Remove(key) => {
                let old: Value = eval(REMOVE, &key)
                    .query_async(connection)
                    .await
                    .map_err(redis_failed)?;
                let old = items(&old)?;
                Ok(DataReply::Removed(entry_of(old.first(), old.get(1))?))
            }
            MemoryRequest::WriteIf {
                key,
                expected,
                value,
            } => {
                if let Some((_, expires)) = &value {
                    check_expiry(*expires)?;
                }
                let expected = expected.map(|v| v.0.to_string()).unwrap_or_default();
                let mut command = eval(WRITE_IF, &key);
                command.arg(expected);
                match value {
                    Some((value, expires)) => {
                        command.arg("1").arg(value).arg(expires.as_millis() as u64)
                    }
                    None => command.arg("0").arg("").arg(0),
                };
                let outcome: Value = command
                    .query_async(connection)
                    .await
                    .map_err(redis_failed)?;
                match items(&outcome)? {
                    [Value::Int(1)] => Ok(DataReply::Written(None)),
                    [Value::Int(1), version] => Ok(DataReply::Written(Some(version_of(version)?))),
                    [Value::Int(0), rest @ ..] => {
                        Err(DataError::Conflict(entry_of(rest.first(), rest.get(1))?))
                    }
                    _ => Err(bad("a checked write")),
                }
            }
        }
    };
    match tokio::time::timeout(NETWORK_TIMEOUT, call).await {
        Ok(reply) => reply,
        Err(_) => Err(DataError::Failed(
            "the Redis server did not answer in time".to_owned(),
        )),
    }
}

fn redis_failed(error: redis::RedisError) -> DataError {
    DataError::Failed(format!("the Redis server failed: {error}"))
}
