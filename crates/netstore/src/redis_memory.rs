//! The memory store's maps and queues in Redis.
//!
//! A structure is a few Redis keys that share a start: `<prefix>:mem:<game>:<kind>:
//! <length of its name>:<its name>:`, the length keeping a colon in a name from
//! running two names together. A map has
//!
//! - `v`, `n` and `p`: hashes from each key to its value, its version and its
//!   [`Position`];
//! - `o`: a sorted set of the positions, which Redis orders by their bytes;
//! - `x`: a sorted set of the keys by when they expire;
//! - `b`: how many bytes the keys and values take.
//!
//! A queue has `v` and `x` by item, `o` with what can be read by priority and then
//! age, `h` with what is hidden by when it is seen again, `r` with the read that hid
//! each, and `q` with every priority.
//!
//! Everything is a Lua script, which Redis runs whole with nothing between, so a
//! checked write's check and write are one step on any number of machines. Each
//! script first removes what has expired by Redis's own clock, and Redis itself
//! removes a structure whose last item has. Versions come from one counter,
//! `<prefix>:mem:versions`, so none is given twice. The keys of a script must be on
//! one server: a Redis Cluster is not supported.

use placewright_native::worker::StoreWorker;
use placewright_roles::{
    check_expiry, parse_read_id, read_id, MapKind, MapName, MemoryEntry, MemoryError, MemoryKey,
    MemoryReply, MemoryRequest, MemoryResult, MemoryStore, MemoryWrite, Position, QueueName, Range,
    RequestId, Version, MAX_BYTES, MAX_ITEMS,
};
use redis::aio::MultiplexedConnection;
use redis::Value;

use crate::redis_server::{connect, open_url, STOPPED};
use crate::{not_opened, with_runtime, NETWORK_TIMEOUT};

/// The name of the store's thread.
const THREAD: &str = "placewright-memory";

/// What every script of a map starts with. `KEYS` is the structure's start and the
/// counter.
const MAP: &str = "
local at = KEYS[1]
local v, n, p, o, x, b = at..'v', at..'n', at..'p', at..'o', at..'x', at..'b'
local time = redis.call('TIME')
local now = time[1] * 1000 + math.floor(time[2] / 1000)
local function take(key)
    local value = redis.call('HGET', v, key)
    if not value then return end
    redis.call('ZREM', o, redis.call('HGET', p, key))
    redis.call('HDEL', v, key)
    redis.call('HDEL', n, key)
    redis.call('HDEL', p, key)
    redis.call('ZREM', x, key)
    redis.call('DECRBY', b, #key + #value)
end
while true do
    local gone = redis.call('ZRANGEBYSCORE', x, '-inf', now, 'LIMIT', 0, 500)
    if #gone == 0 then break end
    for _, key in ipairs(gone) do take(key) end
end
local function entry(key)
    return {redis.call('HGET', v, key), redis.call('HGET', n, key), redis.call('HGET', p, key)}
end
local function keep(names)
    local last = redis.call('ZREVRANGE', x, 0, 0, 'WITHSCORES')
    if last[2] then
        for _, name in ipairs(names) do redis.call('PEXPIREAT', name, last[2]) end
    end
end
";

/// `ARGV`: the key.
const GET: &str = "return entry(ARGV[1])";

/// `ARGV`: the key. Returns what it held.
const REMOVE: &str = "
local old = entry(ARGV[1])
take(ARGV[1])
return old
";

/// `ARGV`: the key, the value, the position, the expiry in milliseconds, whether the
/// write is checked, the expected version or an empty string for none, and the most
/// items and bytes, or -1 for no end. Returns `{1, version, whether it existed}`,
/// `{0, what is there}`, or `{2}` or `{3}` for too many items or bytes.
const SET: &str = "
local key, value = ARGV[1], ARGV[2]
local old = entry(key)
if ARGV[5] == '1' and (old[2] or '') ~= ARGV[6] then
    return {0, old[1], old[2], old[3]}
end
local before = old[1] and #key + #old[1] or 0
local after = #key + #value
if tonumber(ARGV[7]) >= 0 and (after > before or not old[1]) then
    local items = redis.call('HLEN', v)
    if not old[1] then items = items + 1 end
    if items > tonumber(ARGV[7]) then return {2} end
    local bytes = tonumber(redis.call('GET', b) or 0)
    if bytes - before + after > tonumber(ARGV[8]) then return {3} end
end
take(key)
local version = redis.call('INCR', KEYS[2])
redis.call('HSET', v, key, value)
redis.call('HSET', n, key, version)
redis.call('HSET', p, key, ARGV[3])
redis.call('ZADD', o, 0, ARGV[3])
redis.call('ZADD', x, now + ARGV[4], key)
redis.call('INCRBY', b, after)
keep({v, n, p, o, x, b})
return {1, version, old[1] and 1 or 0}
";

/// `ARGV`: whether it goes up, the lower and the upper bound as Redis takes them, and
/// the limit. Returns each item's key, value, version and position in turn.
const RANGE: &str = "
local found
if ARGV[1] == '1' then
    found = redis.call('ZRANGEBYLEX', o, ARGV[2], ARGV[3], 'LIMIT', 0, ARGV[4])
else
    found = redis.call('ZREVRANGEBYLEX', o, ARGV[3], ARGV[2], 'LIMIT', 0, ARGV[4])
end
local items = {}
for _, place in ipairs(found) do
    local kind = string.byte(place, 1)
    local start = 2
    if kind == 1 then
        start = 10
    elseif kind == 2 then
        local _, last = string.find(place, '\\0\\0', 2, true)
        start = last + 1
    end
    local item = entry(string.sub(place, start))
    items[#items + 1] = item[1]
    items[#items + 1] = item[2]
    items[#items + 1] = item[3]
end
return items
";

const SIZE: &str = "return redis.call('HLEN', v)";

/// What every script of a queue starts with. An item's id is written with as many
/// digits as any, so that text orders ids as numbers.
const QUEUE: &str = "
local at = KEYS[1]
local v, x, o, h, r, q, b = at..'v', at..'x', at..'o', at..'h', at..'r', at..'q', at..'b'
local time = redis.call('TIME')
local now = time[1] * 1000 + math.floor(time[2] / 1000)
local function name(id) return string.format('%016.0f', id) end
local function take(id)
    local value = redis.call('HGET', v, id)
    if not value then return end
    redis.call('HDEL', v, id)
    redis.call('HDEL', r, id)
    redis.call('HDEL', q, id)
    redis.call('ZREM', x, id)
    redis.call('ZREM', o, id)
    redis.call('ZREM', h, id)
    redis.call('DECRBY', b, #value)
end
while true do
    local gone = redis.call('ZRANGEBYSCORE', x, '-inf', now, 'LIMIT', 0, 500)
    if #gone == 0 then break end
    for _, id in ipairs(gone) do take(id) end
end
while true do
    local seen = redis.call('ZRANGEBYSCORE', h, '-inf', now, 'LIMIT', 0, 500)
    if #seen == 0 then break end
    for _, id in ipairs(seen) do
        redis.call('ZREM', h, id)
        redis.call('HDEL', r, id)
        redis.call('ZADD', o, redis.call('HGET', q, id), id)
    end
end
local function keep(names)
    local last = redis.call('ZREVRANGE', x, 0, 0, 'WITHSCORES')
    if last[2] then
        for _, key in ipairs(names) do redis.call('PEXPIREAT', key, last[2]) end
    end
end
";

/// `ARGV`: the value, its place by priority, the expiry in milliseconds and the most
/// items and bytes. Returns 1, or 2 or 3 for too many items or bytes.
const ADD: &str = "
if redis.call('HLEN', v) + 1 > tonumber(ARGV[4]) then return 2 end
if tonumber(redis.call('GET', b) or 0) + #ARGV[1] > tonumber(ARGV[5]) then return 3 end
local id = name(redis.call('INCR', KEYS[2]))
redis.call('HSET', v, id, ARGV[1])
redis.call('HSET', q, id, ARGV[2])
redis.call('ZADD', o, ARGV[2], id)
redis.call('ZADD', x, now + ARGV[3], id)
redis.call('INCRBY', b, #ARGV[1])
keep({v, x, o, h, r, q, b})
return 1
";

/// `ARGV`: how many, whether all or nothing, and for how long they are hidden, in
/// milliseconds. Returns the read's number, then each item's id and value in turn.
const READ: &str = "
local found = redis.call('ZRANGE', o, 0, ARGV[1] - 1)
if #found == 0 or (ARGV[2] == '1' and #found < tonumber(ARGV[1])) then return {} end
local read = redis.call('INCR', KEYS[2])
local items = {read}
for _, id in ipairs(found) do
    redis.call('ZREM', o, id)
    redis.call('ZADD', h, now + ARGV[3], id)
    redis.call('HSET', r, id, read)
    items[#items + 1] = id
    items[#items + 1] = redis.call('HGET', v, id)
end
keep({o, h, r})
return items
";

/// `ARGV`: the read's number, then the items' ids.
const FINISH: &str = "
for i = 2, #ARGV do
    local id = name(ARGV[i])
    if redis.call('HGET', r, id) == ARGV[1] then take(id) end
end
return 1
";

const QUEUE_SIZE: &str = "
if ARGV[1] == '1' then return redis.call('ZCARD', o) end
return redis.call('HLEN', v)
";

/// One game server's handle on a memory store in a Redis server. It is `Send`.
/// Dropping it carries out the requests already made, then closes its connection.
pub struct RedisMemoryStore {
    worker: StoreWorker<MemoryRequest, MemoryResult>,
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
                                MemoryError::Failed(format!("cannot reach {place}: {why}"))
                            })?);
                        }
                        let Some(live) = &mut connection else {
                            return Err(MemoryError::Failed("no connection".to_owned()));
                        };
                        let reply = carry_out(live, &prefix, request).await;
                        if matches!(&reply, Err(MemoryError::Failed(_))) {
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

    fn poll(&mut self) -> Vec<(RequestId, MemoryResult)> {
        self.worker.poll()
    }
}

fn bad(what: &str) -> MemoryError {
    MemoryError::Failed(format!(
        "the Redis server answered {what} in a way not expected"
    ))
}

/// Reads a number Redis gave as one or as its digits.
fn number_of(value: &Value) -> Result<u64, MemoryError> {
    match value {
        Value::Int(n) => Ok(*n as u64),
        Value::BulkString(digits) => std::str::from_utf8(digits)
            .ok()
            .and_then(|digits| digits.parse().ok())
            .ok_or_else(|| bad("a number")),
        _ => Err(bad("a number")),
    }
}

/// A key's value, version and position, or nils for an absent key.
fn entry_of(found: &[Value]) -> Result<Option<(String, MemoryEntry)>, MemoryError> {
    match found {
        [] | [Value::Nil, ..] => Ok(None),
        [Value::BulkString(value), version, Value::BulkString(position)] => {
            let parts = Position(position.clone()).parts();
            let (sort_key, key) = parts.ok_or_else(|| bad("a position"))?;
            let entry = MemoryEntry {
                value: value.clone(),
                sort_key,
                version: Version(number_of(version)?),
            };
            Ok(Some((key, entry)))
        }
        _ => Err(bad("an entry")),
    }
}

fn items(value: &Value) -> Result<&[Value], MemoryError> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(bad("a list")),
    }
}

/// One request's way to the server.
struct Call<'a> {
    connection: &'a mut MultiplexedConnection,
    prefix: &'a str,
}

impl Call<'_> {
    /// Runs a script on a structure.
    async fn run(
        &mut self,
        (start, script): (&str, &str),
        structure: String,
        fill: impl FnOnce(&mut redis::Cmd),
    ) -> Result<Value, MemoryError> {
        let mut command = redis::cmd("EVAL");
        command
            .arg(format!("{start}{script}"))
            .arg(2)
            .arg(structure)
            .arg(format!("{}:mem:versions", self.prefix));
        fill(&mut command);
        command
            .query_async(self.connection)
            .await
            .map_err(|error| MemoryError::Failed(format!("the Redis server failed: {error}")))
    }

    fn map(&self, map: &MapName) -> String {
        let kind = match map.kind {
            MapKind::Hash => "hash",
            MapKind::Sorted => "sorted",
        };
        let (prefix, game, name) = (self.prefix, map.game.0, &map.name);
        format!("{prefix}:mem:{game}:{kind}:{}:{name}:", name.len())
    }

    fn queue(&self, queue: &QueueName) -> String {
        let (prefix, game, name) = (self.prefix, queue.game.0, &queue.name);
        format!("{prefix}:mem:{game}:queue:{}:{name}:", name.len())
    }

    async fn write(
        &mut self,
        key: MemoryKey,
        expected: Option<Option<Version>>,
        write: MemoryWrite,
    ) -> MemoryResult {
        check_expiry(write.expires)?;
        let most = match key.map.kind {
            MapKind::Hash => -1,
            MapKind::Sorted => MAX_ITEMS as i64,
        };
        let found = self
            .run((MAP, SET), self.map(&key.map), |command| {
                let Position(position) = Position::new(write.sort_key.as_ref(), &key.key);
                command
                    .arg(&key.key)
                    .arg(write.value)
                    .arg(position)
                    .arg(millis(write.expires))
                    .arg(u8::from(expected.is_some()))
                    .arg(match expected.flatten() {
                        Some(Version(version)) => version.to_string(),
                        None => String::new(),
                    })
                    .arg(most)
                    .arg(MAX_BYTES);
            })
            .await?;
        match items(&found)? {
            [Value::Int(1), version, existed] => Ok(MemoryReply::Stored {
                version: Version(number_of(version)?),
                existed: number_of(existed)? == 1,
            }),
            [Value::Int(0), rest @ ..] => {
                let there = entry_of(rest)?;
                Err(MemoryError::Conflict(there.map(|(_, entry)| entry)))
            }
            [Value::Int(2)] => Err(MemoryError::TooManyItems),
            [Value::Int(3)] => Err(MemoryError::TooManyBytes),
            _ => Err(bad("a write")),
        }
    }

    async fn range(&mut self, range: Range) -> MemoryResult {
        // Redis takes `(` before a bound that is left out itself, and `-` and `+` for
        // the ends.
        let bound = |position: Option<Position>, end: &[u8]| match position {
            Some(Position(bytes)) => [b"(", bytes.as_slice()].concat(),
            None => end.to_vec(),
        };
        let found = self
            .run((MAP, RANGE), self.map(&range.map), |command| {
                command
                    .arg(u8::from(range.ascending))
                    .arg(bound(range.lower.as_lower(), b"-"))
                    .arg(bound(range.upper.as_upper(), b"+"))
                    .arg(range.limit);
            })
            .await?;
        let found = items(&found)?.chunks(3).map(entry_of);
        let found: Result<Vec<_>, _> = found.collect();
        Ok(MemoryReply::Items(found?.into_iter().flatten().collect()))
    }

    async fn carry_out(&mut self, request: MemoryRequest) -> MemoryResult {
        Ok(match request {
            MemoryRequest::Get(key) => {
                let found = self
                    .run((MAP, GET), self.map(&key.map), |command| {
                        command.arg(&key.key);
                    })
                    .await?;
                MemoryReply::Got(entry_of(items(&found)?)?.map(|(_, entry)| entry))
            }
            MemoryRequest::Set(key, write) => return self.write(key, None, write).await,
            MemoryRequest::Remove(key) => {
                let old = self
                    .run((MAP, REMOVE), self.map(&key.map), |command| {
                        command.arg(&key.key);
                    })
                    .await?;
                MemoryReply::Removed(entry_of(items(&old)?)?.map(|(_, entry)| entry))
            }
            MemoryRequest::WriteIf {
                key,
                expected,
                write,
            } => return self.write(key, Some(expected), write).await,
            MemoryRequest::Range(range) => return self.range(range).await,
            MemoryRequest::Size(map) => {
                let size = self.run((MAP, SIZE), self.map(&map), |_| {}).await?;
                MemoryReply::Size(number_of(&size)?)
            }
            MemoryRequest::Add {
                queue,
                value,
                priority,
                expires,
            } => {
                check_expiry(expires)?;
                let added = self
                    .run((QUEUE, ADD), self.queue(&queue), |command| {
                        command
                            .arg(value)
                            .arg(score(priority))
                            .arg(millis(expires))
                            .arg(MAX_ITEMS)
                            .arg(MAX_BYTES);
                    })
                    .await?;
                match number_of(&added)? {
                    1 => MemoryReply::Added,
                    2 => return Err(MemoryError::TooManyItems),
                    3 => return Err(MemoryError::TooManyBytes),
                    _ => return Err(bad("an item added")),
                }
            }
            MemoryRequest::Read {
                queue,
                count,
                all_or_nothing,
                hidden_for,
            } => {
                let found = self
                    .run((QUEUE, READ), self.queue(&queue), |command| {
                        command
                            .arg(count)
                            .arg(u8::from(all_or_nothing))
                            .arg(millis(hidden_for));
                    })
                    .await?;
                let Some((read, found)) = items(&found)?.split_first() else {
                    return Ok(MemoryReply::Read {
                        id: String::new(),
                        values: Vec::new(),
                    });
                };
                let (mut ids, mut values) = (Vec::new(), Vec::new());
                for item in found.chunks(2) {
                    let [id, Value::BulkString(value)] = item else {
                        return Err(bad("an item"));
                    };
                    ids.push(number_of(id)?);
                    values.push(value.clone());
                }
                MemoryReply::Read {
                    id: read_id(number_of(read)?, ids),
                    values,
                }
            }
            MemoryRequest::Finish { queue, id } => {
                if let Some((read, ids)) = parse_read_id(&id) {
                    self.run((QUEUE, FINISH), self.queue(&queue), |command| {
                        command.arg(read).arg(ids);
                    })
                    .await?;
                }
                MemoryReply::Finished
            }
            MemoryRequest::QueueSize {
                queue,
                without_hidden,
            } => {
                let size = self
                    .run((QUEUE, QUEUE_SIZE), self.queue(&queue), |command| {
                        command.arg(u8::from(without_hidden));
                    })
                    .await?;
                MemoryReply::Size(number_of(&size)?)
            }
        })
    }
}

fn millis(time: std::time::Duration) -> u64 {
    (time.as_millis() as u64).max(1)
}

/// The score Redis sorts an item by: the highest priority comes first.
fn score(priority: f64) -> String {
    let score = 0.0 - priority;
    match score.is_infinite() {
        true if score > 0.0 => "+inf".to_owned(),
        true => "-inf".to_owned(),
        false => score.to_string(),
    }
}

async fn carry_out(
    connection: &mut MultiplexedConnection,
    prefix: &str,
    request: MemoryRequest,
) -> MemoryResult {
    let mut call = Call { connection, prefix };
    match tokio::time::timeout(NETWORK_TIMEOUT, call.carry_out(request)).await {
        Ok(reply) => reply,
        Err(_) => Err(MemoryError::Failed(
            "the Redis server did not answer in time".to_owned(),
        )),
    }
}
