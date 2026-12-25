//! `HttpService`: requests to web services, JSON, web addresses and random ids.
//!
//! Only a game server makes requests, and only if the place's `HttpEnabled` says so. The
//! rules are Roblox's.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::InstanceId;
use placewright_roles::{may_reach, uuid, WebAnswer, WebHeader, WebMethod, WebRequest};

use super::{secret, Then, WebResult};
use crate::runtime::call::{cannot_cast, fail, missing, number_of, Args};
use crate::runtime::services::{one, settle, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::stores::budget::Bucket;
use crate::values::value_types::enum_number;
use crate::values::{from_lua, json, script_type_name};

const SERVICE: &str = "HttpService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "GetAsync", Does::Waits(get)),
    (SERVICE, "PostAsync", Does::Waits(post)),
    (SERVICE, "RequestAsync", Does::Waits(request)),
    (SERVICE, "GetSecret", Does::Answers(get_secret)),
    (SERVICE, "JSONEncode", Does::Answers(encode)),
    (SERVICE, "JSONDecode", Does::Answers(decode)),
    (SERVICE, "UrlEncode", Does::Answers(url_encode)),
    (SERVICE, "GenerateGUID", Does::Answers(guid)),
    (SERVICE, "CreateWebStreamClient", Does::Answers(stream)),
];

/// Requests a minute this server may make.
const PER_MINUTE: f64 = 500.0;

/// How long a request may take, in seconds, unless a script asks for less.
const TIMEOUT: f64 = 60.0;

/// How long `GetAsync` gives an answer again without asking, in seconds, and how many
/// answers it keeps.
const KEPT: f64 = 60.0;
const MOST_KEPT: usize = 64;

/// The largest body kept.
const LARGEST_KEPT: usize = 1024 * 1024;

/// The types of `HttpContentType`, by number.
const CONTENT_TYPES: [&str; 5] = [
    "application/json",
    "application/xml",
    "application/x-www-form-urlencoded",
    "text/plain",
    "text/xml",
];

/// The address and the headers of a request.
type Asked = (String, Vec<(String, String)>);

#[derive(Default)]
pub(super) struct HttpState {
    allowance: Cell<Option<Bucket>>,
    /// What `GetAsync` was answered, by the address and headers it sent, and when.
    kept: RefCell<HashMap<Asked, (f64, Vec<u8>)>>,
}

/// Fails unless this runtime's scripts may make requests.
fn allowed(shared: &Shared, service: InstanceId) -> mlua::Result<()> {
    if shared.players.borrow().follows() {
        return fail("Http requests can only be executed by game server");
    }
    if !shared
        .model
        .borrow()
        .read(service)
        .flag("HttpEnabled", false)
    {
        return fail("Http requests are not enabled. Enable via game settings");
    }
    if shared.services.outside.borrow().web.is_none() {
        return fail(
            "Http requests are not available: this game was started with no way to the web",
        );
    }
    Ok(())
}

/// An address with nothing secret in it, or with a secret and the domain it is for.
struct Address {
    url: String,
    secret: Option<String>,
}

fn address(given: &LuaValue) -> mlua::Result<Address> {
    let address = match given {
        LuaValue::String(text) => Address {
            url: text.to_string_lossy(),
            secret: None,
        },
        LuaValue::UserData(_) => match from_lua(given).ok().as_ref().and_then(secret::of) {
            Some(secret) => Address {
                url: secret.text(),
                secret: Some(secret.domain().to_owned()),
            },
            None => return cannot_cast(given, "string"),
        },
        other => match number_of(other) {
            Some(number) => Address {
                url: number.to_string(),
                secret: None,
            },
            None => return cannot_cast(given, "string"),
        },
    };
    if address.url.is_empty() {
        return fail("Empty URL");
    }
    let scheme = address.url.split(':').next().unwrap_or_default();
    let is_web = ["http", "https"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known));
    if !is_web || !address.url[scheme.len()..].starts_with("://") {
        return fail("URL must be http");
    }
    if let Some(domain) = &address.secret {
        check_domain(domain, &address.url)?;
    }
    Ok(address)
}

/// The host a web address names, as whatever connects to it reads it: anything unusual
/// around it is no host at all.
fn host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let host = host.split_once(':').map_or(host, |(host, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            host
        } else {
            ""
        }
    });
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    (!host.is_empty() && host.bytes().all(plain)).then_some(host)
}

fn check_domain(domain: &str, url: &str) -> mlua::Result<()> {
    if domain == "*" || host(url).is_some_and(|host| may_reach(domain, host)) {
        return Ok(());
    }
    fail(format!(
        "The secret can only be sent to the domain it is for: {domain}"
    ))
}

/// The headers of a dictionary, by name so that they are the same each time.
fn headers(given: &LuaValue, url: &str) -> mlua::Result<Vec<WebHeader>> {
    let given = match given {
        LuaValue::Nil => return Ok(Vec::new()),
        LuaValue::Table(given) => given,
        _ => return fail("Invalid request options, Headers should be a dictionary"),
    };
    let mut headers = Vec::new();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (name, value) = pair?;
        let LuaValue::String(name) = name else {
            return fail("Invalid request options, Headers should be a dictionary");
        };
        let name = name.to_string_lossy();
        let lower = name.to_ascii_lowercase();
        let is_token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if name.is_empty() || !name.bytes().all(is_token) {
            return fail(format!("Header \"{name}\" has a name that cannot be sent"));
        }
        // What the connection says for itself, besides what the documentation bars.
        let barred = [
            "content-length",
            "user-agent",
            "roblox-id",
            "transfer-encoding",
            "connection",
            "upgrade",
            "te",
            "trailer",
        ];
        if barred.contains(&&*lower) {
            return fail(format!("Header \"{name}\" is not allowed!"));
        }
        let (value, secret) = match &value {
            LuaValue::String(text) => (text.to_string_lossy(), false),
            LuaValue::Integer(_) | LuaValue::Number(_) => {
                (crate::runtime::call::key_text(&value), false)
            }
            other => match from_lua(other).ok().as_ref().and_then(secret::of) {
                Some(secret) => {
                    check_domain(secret.domain(), url)?;
                    (secret.text(), true)
                }
                None => {
                    return fail(format!(
                        "Header \"{name}\" should be a string, not {}",
                        script_type_name(other)
                    ))
                }
            },
        };
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return fail(format!("Header \"{name}\" has a value that cannot be sent"));
        }
        headers.push(WebHeader {
            name,
            value,
            secret,
        });
    }
    headers.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(headers)
}

/// Makes a request, whose answer `then` hears in a later step.
fn send(shared: &Shared, request: WebRequest, then: Then<WebResult>) -> mlua::Result<()> {
    let now = shared.scheduler.borrow().time();
    let allowance = &shared.services.http.allowance;
    let mut bucket = allowance.get().unwrap_or(Bucket::new(PER_MINUTE, now));
    bucket.fill(PER_MINUTE, now);
    let enough = bucket.take(1.0);
    allowance.set(Some(bucket));
    if !enough {
        return fail("Number of requests exceeded limit");
    }
    let mut outside = shared.services.outside.borrow_mut();
    if let Some(web) = &mut outside.web {
        let id = web.request(request);
        shared.services.requests.borrow_mut().insert(id, then);
    }
    Ok(())
}

/// The body of an answer that says it went well, or an error that says what it said.
fn body_of(answer: WebResult) -> mlua::Result<WebAnswer> {
    let answer = answer.map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    if !(200..300).contains(&answer.status) {
        return fail(format!("HTTP {} ({})", answer.status, answer.message));
    }
    Ok(answer)
}

/// How long an answer may be given again, in seconds, by what it says of itself.
fn lasts(answer: &WebAnswer) -> f64 {
    let said = answer
        .headers
        .iter()
        .find(|(name, _)| name == "cache-control");
    let said = said.map_or("", |(_, value)| value);
    let mut lasts = KEPT;
    for word in said.split(',').map(str::trim) {
        if word.eq_ignore_ascii_case("no-store") || word.eq_ignore_ascii_case("no-cache") {
            return 0.0;
        }
        if let Some(age) = word.strip_prefix("max-age=").and_then(|n| n.parse().ok()) {
            lasts = KEPT.min(age);
        }
    }
    lasts
}

fn get(
    lua: &Lua,
    shared: &Rc<Shared>,
    service: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    allowed(shared, service)?;
    let address = address(args.get(1))?;
    let headers = headers(args.get(3), &address.url)?;
    let is_secret = address.secret.is_some() || headers.iter().any(|header| header.secret);
    // An answer to a secret is never kept, nor is one a script asks anew for given again.
    let keeps = !matches!(args.get(2), LuaValue::Boolean(true)) && !is_secret;
    let sent = headers.iter().map(|h| (h.name.clone(), h.value.clone()));
    let key = (address.url.clone(), sent.collect::<Vec<_>>());
    let now = shared.scheduler.borrow().time();
    if keeps {
        let mut kept = shared.services.http.kept.borrow_mut();
        kept.retain(|_, (until, _)| *until > now);
        if let Some((_, body)) = kept.get(&key) {
            let body = LuaValue::String(lua.create_string(body)?);
            drop(kept);
            settle(shared, lua, thread, Ok(vec![body]));
            return Ok(());
        }
    }
    let request = WebRequest {
        method: WebMethod::Get,
        url: address.url,
        headers,
        body: Vec::new(),
        gzip: false,
        timeout_ms: (TIMEOUT * 1000.0) as u64,
    };
    let then: Then<_> = Box::new(move |shared, lua, answer| {
        let body = body_of(answer).and_then(|answer| {
            let until = shared.scheduler.borrow().time() + lasts(&answer);
            let body = lua.create_string(&answer.body)?;
            let mut kept = shared.services.http.kept.borrow_mut();
            if keeps && answer.body.len() <= LARGEST_KEPT && kept.len() < MOST_KEPT {
                kept.insert(key, (until, answer.body));
            }
            Ok(vec![LuaValue::String(body)])
        });
        settle(shared, lua, thread, body);
    });
    send(shared, request, then)
}

fn post(
    _: &Lua,
    shared: &Rc<Shared>,
    service: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    for n in [1, 2] {
        if args.get(n).is_nil() {
            return missing(n);
        }
    }
    allowed(shared, service)?;
    let address = address(args.get(1))?;
    let body = match args.get(2) {
        LuaValue::String(body) => body.as_bytes().to_vec(),
        _ => args.cast_string(2)?.into_bytes(),
    };
    let kind = match args.get(3) {
        LuaValue::Nil => Some(0),
        given => enum_number(shared, given, "HttpContentType"),
    };
    let Some(kind) = kind.and_then(|kind| CONTENT_TYPES.get(kind as usize)) else {
        return cannot_cast(args.get(3), "HttpContentType");
    };
    let mut headers = headers(args.get(5), &address.url)?;
    if !headers
        .iter()
        .any(|header| header.name.eq_ignore_ascii_case("content-type"))
    {
        headers.push(WebHeader {
            name: "Content-Type".to_owned(),
            value: (*kind).to_owned(),
            secret: false,
        });
    }
    let request = WebRequest {
        method: WebMethod::Post,
        url: address.url,
        headers,
        body,
        gzip: matches!(args.get(4), LuaValue::Boolean(true)),
        timeout_ms: (TIMEOUT * 1000.0) as u64,
    };
    let then: Then<_> = Box::new(move |shared, lua, answer| {
        let body = body_of(answer)
            .and_then(|answer| Ok(vec![LuaValue::String(lua.create_string(answer.body)?)]));
        settle(shared, lua, thread, body);
    });
    send(shared, request, then)
}

/// The request of a dictionary of options.
fn options(shared: &Shared, given: &Table) -> mlua::Result<WebRequest> {
    const KNOWN: [&str; 6] = ["Url", "Method", "Headers", "Body", "Compress", "Timeout"];
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let key = crate::runtime::call::key_text(&pair?.0);
        if !KNOWN.contains(&&*key) {
            return fail(format!("Unrecognized request option {key}"));
        }
    }
    let wrong = |what: &str| fail(format!("Invalid request options, {what}"));
    let url: LuaValue = given.raw_get("Url")?;
    if url.is_nil() {
        return wrong("Url is missing");
    }
    let address = address(&url)?;
    let method = match given.raw_get("Method")? {
        LuaValue::Nil => WebMethod::Get,
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            match WebMethod::named(&name.to_ascii_uppercase()) {
                Some(method) => method,
                None => return wrong(&format!("\"{name}\" is not a method that can be sent")),
            }
        }
        _ => return wrong("Method should be a string"),
    };
    let headers = headers(&given.raw_get("Headers")?, &address.url)?;
    let body = match given.raw_get("Body")? {
        LuaValue::Nil => Vec::new(),
        LuaValue::String(body) => body.as_bytes().to_vec(),
        _ => return wrong("Body should be a string"),
    };
    if method.is_bare() && !body.is_empty() {
        return wrong("Body should be empty for 'GET' or 'HEAD' method");
    }
    let compress: LuaValue = given.raw_get("Compress")?;
    let gzip = match &compress {
        LuaValue::Nil => false,
        given => match enum_number(shared, given, "HttpCompression") {
            Some(kind) => kind == 1,
            None => return wrong("Compress should be an Enum.HttpCompression"),
        },
    };
    let timeout: LuaValue = given.raw_get("Timeout")?;
    let timeout = match (&timeout, number_of(&timeout)) {
        (LuaValue::Nil, _) => TIMEOUT,
        (_, Some(seconds)) if seconds > 0.0 && seconds <= TIMEOUT => seconds,
        _ => {
            return wrong(&format!(
                "Timeout should be more than 0 and no more than {TIMEOUT} seconds"
            ))
        }
    };
    Ok(WebRequest {
        method,
        url: address.url,
        headers,
        body,
        gzip,
        timeout_ms: (timeout * 1000.0).ceil() as u64,
    })
}

fn request(
    _: &Lua,
    shared: &Rc<Shared>,
    service: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        LuaValue::Nil => return missing(1),
        _ => return fail("Invalid request options"),
    };
    allowed(shared, service)?;
    let request = options(shared, given)?;
    let then: Then<_> = Box::new(move |shared, lua, answer: WebResult| {
        let table = answer
            .map_err(|error| mlua::Error::RuntimeError(error.to_string()))
            .and_then(|answer| {
                let headers = lua.create_table()?;
                for (name, value) in &answer.headers {
                    headers.raw_set(name.as_str(), value.as_str())?;
                }
                let table = lua.create_table()?;
                table.raw_set("Success", (200..300).contains(&answer.status))?;
                table.raw_set("StatusCode", answer.status)?;
                table.raw_set("StatusMessage", answer.message)?;
                table.raw_set("Headers", headers)?;
                table.raw_set("Body", lua.create_string(&answer.body)?)?;
                Ok(vec![LuaValue::Table(table)])
            });
        settle(shared, lua, thread, table);
    });
    send(shared, request, then)
}

fn get_secret(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let key = args.cast_string(1)?;
    let found = {
        let outside = shared.services.outside.borrow();
        let found = outside.secrets.iter().find(|secret| secret.name == key);
        found.map(secret::value)
    };
    match found {
        Some(secret) => one(lua, shared.to_lua(lua, &secret)?),
        None => fail("Can't find secret with given key"),
    }
}

fn encode(lua: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    match json::encode(args.get(1)) {
        Ok(text) => one(lua, text),
        Err(json::Refused::Type(kind)) => fail(format!("Can't convert {kind} to JSON")),
        Err(json::Refused::Why(why)) => fail(why),
    }
}

fn decode(lua: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let read = match args.get(1) {
        LuaValue::String(text) => json::decode(lua, &text.as_bytes())?,
        _ => json::decode(lua, args.cast_string(1)?.as_bytes())?,
    };
    match read {
        Some(value) => one(lua, value),
        None => fail("Can't parse JSON"),
    }
}

fn url_encode(lua: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let bytes = match args.get(1) {
        LuaValue::String(text) => text.as_bytes().to_vec(),
        _ => args.cast_string(1)?.into_bytes(),
    };
    let mut encoded = String::with_capacity(bytes.len());
    for byte in bytes {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    one(lua, encoded)
}

fn guid(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut generator = shared.random.get();
    let halves = [generator.next_u64(), generator.next_u64()];
    shared.random.set(generator);
    let bits = u128::from(halves[0]) << 64 | u128::from(halves[1]);
    let id = uuid(bits.to_be_bytes());
    match args.get(1) {
        LuaValue::Boolean(false) => one(lua, id),
        _ => one(lua, format!("{{{id}}}")),
    }
}

fn stream(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    fail("CreateWebStreamClient is only available in Studio")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_read_only_where_it_is_plain() {
        for (url, found) in [
            ("https://a.example/x?y", Some("a.example")),
            ("https://a.example", Some("a.example")),
            ("https://a.example:8443/", Some("a.example")),
            ("https://a.example?x", Some("a.example")),
            ("https://a.example#x", Some("a.example")),
            ("https://a.example@evil.net/", None),
            ("https://a.example:x@evil.net/", None),
            ("https://evil.net\\.a.example/", None),
            ("https://evil.net\t.a.example/", None),
            ("https:///a.example", None),
            ("https://[::1]/", None),
        ] {
            assert_eq!(host(url), found, "{url}");
        }
    }
}
