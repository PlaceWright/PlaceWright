//! The memory store's hash maps in Redis.
//!
//! A key is the Redis hash `<prefix>:mem:<game>:<length of the map's name>:<map's
//! name>:<key>`, the length keeping a colon in a name from running two keys
//! together. The hash holds the value, `v`, and its version, `n`, and Redis expires
//! it. Versions come from one counter, `<prefix>:mem:versions`, so none is given
//! twice. Every write is a Lua script, which Redis runs whole with nothing between,
//! so a checked write's check and write are one step on any number of machines.
//! Both keys of a script must be on one server: a Redis Cluster is not supported.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

use placewright_roles::{
    check_expiry, DataError, DataReply, DataResult, Entry, MemoryKey, MemoryRequest, MemoryStore,
    RequestId, Version,
};
use redis::aio::MultiplexedConnection;
use redis::Value;

use crate::NETWORK_TIMEOUT;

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
    requests: Option<Sender<(RequestId, MemoryRequest)>>,
    replies: Receiver<(RequestId, DataResult)>,
    thread: Option<JoinHandle<()>>,
    waiting: VecDeque<RequestId>,
    last_request: u64,
}

impl RedisMemoryStore {
    /// Connects to the Redis server at a URL and waits for that. Every key starts
    /// with `prefix`.
    pub fn connect(url: &str, prefix: &str) -> Result<Self, String> {
        let client = redis::Client::open(url).map_err(|_| {
            "the Redis URL does not read as one: it is `redis://:password@host:port`".to_owned()
        })?;
        let place = format!(
            "the Redis server at {}",
            client.get_connection_info().addr()
        );
        let (requests, for_thread) = mpsc::channel();
        let (from_thread, replies) = mpsc::channel();
        let (opened, was_opened) = mpsc::channel();
        let prefix = prefix.to_owned();
        let thread = crate::start_thread("placewright-memory", move |runtime| {
            let connection = runtime.block_on(connect(&client));
            let mut connection = match connection {
                Ok(connection) => Some(connection),
                Err(why) => {
                    let _ = opened.send(Err(format!("cannot reach {place}: {why}")));
                    return;
                }
            };
            let _ = opened.send(Ok(()));
            while let Ok((id, request)) = for_thread.recv() {
                let reply = runtime.block_on(async {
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
                });
                let _ = from_thread.send((id, reply));
            }
        })?;
        match was_opened.recv() {
            Ok(result) => result?,
            Err(_) => return Err("cannot reach the Redis server: the thread stopped".to_owned()),
        }
        Ok(RedisMemoryStore {
            requests: Some(requests),
            replies,
            thread: Some(thread),
            waiting: VecDeque::new(),
            last_request: 0,
        })
    }
}

impl MemoryStore for RedisMemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.waiting.push_back(id);
        if let Some(requests) = &self.requests {
            let _ = requests.send((id, request));
        }
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        let mut arrived = Vec::new();
        loop {
            match self.replies.try_recv() {
                Ok((id, reply)) => {
                    self.waiting.retain(|waiting| *waiting != id);
                    arrived.push((id, reply));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    arrived.extend(self.waiting.drain(..).map(|id| {
                        let why = "the memory store's thread stopped".to_owned();
                        (id, Err(DataError::Failed(why)))
                    }));
                    break;
                }
            }
        }
        arrived
    }
}

impl Drop for RedisMemoryStore {
    fn drop(&mut self) {
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn connect(client: &redis::Client) -> Result<MultiplexedConnection, String> {
    match tokio::time::timeout(NETWORK_TIMEOUT, client.get_multiplexed_async_connection()).await {
        Ok(Ok(connection)) => Ok(connection),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err(format!(
            "no answer within {} seconds",
            NETWORK_TIMEOUT.as_secs()
        )),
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
