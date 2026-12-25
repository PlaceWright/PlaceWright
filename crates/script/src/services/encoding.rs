//! `EncodingService`: Base64, hashes and Zstandard, over buffers.

use std::rc::Rc;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use blake2::Blake2b;
use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::InstanceId;
use sha2::digest::consts::U32;
use sha2::Digest;

use crate::runtime::call::{cannot_cast, fail, missing, Args};
use crate::runtime::services::{one, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::value_types::enum_number;

const SERVICE: &str = "EncodingService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "Base64Encode", Does::Answers(encode)),
    (SERVICE, "Base64Decode", Does::Answers(decode)),
    (SERVICE, "ComputeBufferHash", Does::Answers(hash_buffer)),
    (SERVICE, "ComputeStringHash", Does::Answers(hash_string)),
    (SERVICE, "CompressBuffer", Does::Answers(compress)),
    (SERVICE, "DecompressBuffer", Does::Answers(decompress)),
    (SERVICE, "GetDecompressedBufferSize", Does::Answers(size)),
];

/// The levels Zstandard takes, and the one unless the script says.
const LEVELS: std::ops::RangeInclusive<i32> = -7..=22;
const LEVEL: i32 = 1;
/// The most bytes compressed data may become: 1 GB.
const LARGEST: u64 = 1 << 30;

/// The bytes of a buffer. Anything else is told of as Studio does, which says of a text
/// too that the argument is missing.
fn bytes(args: &Args) -> mlua::Result<Vec<u8>> {
    match args.get(1) {
        LuaValue::Buffer(buffer) => Ok(buffer.to_vec()),
        _ => missing(1),
    }
}

fn item(shared: &Shared, args: &Args, enum_name: &str) -> mlua::Result<u32> {
    if args.get(2).is_nil() {
        return missing(2);
    }
    match enum_number(shared, args.get(2), enum_name) {
        Some(number) => Ok(number),
        None => cannot_cast(args.get(2), enum_name),
    }
}

fn encode(lua: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    one(lua, lua.create_buffer(STANDARD.encode(bytes(args)?))?)
}

fn decode(lua: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    match STANDARD.decode(bytes(args)?) {
        Ok(decoded) => one(lua, lua.create_buffer(decoded)?),
        Err(_) => fail("Input is not valid Base64 data"),
    }
}

/// The digest by an item of `Enum.HashAlgorithm`.
fn digest(shared: &Shared, args: &Args, bytes: &[u8]) -> mlua::Result<Vec<u8>> {
    Ok(match item(shared, args, "HashAlgorithm")? {
        0 => Blake2b::<U32>::digest(bytes).to_vec(),
        1 => blake3::hash(bytes).as_bytes().to_vec(),
        2 => md5::Md5::digest(bytes).to_vec(),
        3 => sha1::Sha1::digest(bytes).to_vec(),
        _ => sha2::Sha256::digest(bytes).to_vec(),
    })
}

fn hash_buffer(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let digest = digest(shared, args, &bytes(args)?)?;
    one(lua, lua.create_buffer(digest)?)
}

fn hash_string(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    // A text need not be UTF-8 here.
    let digest = match args.get(1) {
        LuaValue::String(text) => digest(shared, args, &text.as_bytes())?,
        _ => digest(shared, args, args.cast_string(1)?.as_bytes())?,
    };
    one(lua, lua.create_string(digest)?)
}

fn compress(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let bytes = bytes(args)?;
    item(shared, args, "CompressionAlgorithm")?;
    let level = match args.get(3) {
        LuaValue::Nil => LEVEL,
        _ => args.cast_number(3)? as i32,
    };
    if !LEVELS.contains(&level) {
        return fail(format!(
            "Compression level must be from {} to {}",
            LEVELS.start(),
            LEVELS.end()
        ));
    }
    match zstd::bulk::compress(&bytes, level) {
        Ok(compressed) => one(lua, lua.create_buffer(compressed)?),
        Err(error) => fail(format!("Unable to compress the buffer: {error}")),
    }
}

/// The size the data says it becomes. None if it says none, or one too large.
fn stated(bytes: &[u8]) -> Option<usize> {
    let size = zstd::zstd_safe::get_frame_content_size(bytes).ok()??;
    (size <= LARGEST).then(|| usize::try_from(size).ok())?
}

fn decompress(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let bytes = bytes(args)?;
    item(shared, args, "CompressionAlgorithm")?;
    let Some(size) = stated(&bytes) else {
        return fail("The compressed data has no valid size");
    };
    // Read as it comes, so that a size that is not true takes no memory.
    let mut out = Vec::new();
    let read = zstd::stream::read::Decoder::with_buffer(bytes.as_slice()).and_then(|decoder| {
        let mut decoder = std::io::Read::take(decoder.single_frame(), size as u64 + 1);
        std::io::Read::read_to_end(&mut decoder, &mut out)
    });
    match read {
        Ok(length) if length == size => one(lua, lua.create_buffer(out)?),
        _ => fail("The compressed data is not valid"),
    }
}

fn size(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let bytes = bytes(args)?;
    item(shared, args, "CompressionAlgorithm")?;
    match stated(&bytes) {
        Some(size) => one(lua, size as f64),
        None => one(lua, LuaValue::Nil),
    }
}
