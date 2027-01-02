//! What remotes carry, in bytes.
//!
//! The arguments of one call are encoded for one receiver, since an instance it does
//! not have becomes nil, and cross inside their message as bytes of their own: whoever
//! takes the message knows its size, and may refuse it, before anything is made of it.

use placewright_core::remote::{
    Argument, Carried, RemoteLeaf, RemoteMessage, MOST_DEPTH, MOST_VALUES,
};
use placewright_core::{InstanceId, Value};
use placewright_transport::{FrameError, Reader, Writer};

use crate::messages::wire::{read_value, write_value, DecodeOther, EncodeOther, NetId, WireValue};

/// The most bytes the arguments of an `UnreliableRemoteEvent` take. More is not sent.
pub const MOST_UNRELIABLE: usize = 1000;

/// The most bytes the arguments of one call from a client take. **Proposed:** the limit
/// is our own, so that one client cannot make its server hold what it likes.
pub const MOST_FROM_CLIENT: usize = 1024 * 1024;

// A game server takes no larger message from a client, and the largest are these: a
// remote's arguments, and a join's teleport data and ticket.
const _: () = {
    let words = 64 * 1024;
    let largest = placewright_transport::inbox::LARGEST_FROM_CLIENT;
    assert!(MOST_FROM_CLIENT + words < largest);
    assert!(super::teleport::MOST_TELEPORT_DATA + words < largest);
};

/// The most bytes the arguments of one call from a server take, which leaves room in the
/// frame for the rest of the message.
pub const MOST_FROM_SERVER: usize = placewright_transport::frame::MAX_PAYLOAD - 1024;

/// What the output says of an unreliable event that was not sent for its size.
pub fn too_large_for_a_datagram(size: usize) -> String {
    format!(
        "an UnreliableRemoteEvent was dropped: its arguments take {} bytes more than the {MOST_UNRELIABLE} it may send",
        size - MOST_UNRELIABLE
    )
}

/// One use of a remote as it crosses.
#[derive(Clone, Debug, PartialEq)]
pub enum WireRemote {
    Event {
        remote: NetId,
        reliable: bool,
        args: Vec<u8>,
    },
    Invoke {
        remote: NetId,
        call: u32,
        args: Vec<u8>,
    },
    Return {
        call: u32,
        result: Result<Vec<u8>, String>,
    },
}

const EVENT: u8 = 1;
const UNRELIABLE_EVENT: u8 = 2;
const INVOKE: u8 = 3;
const RETURN: u8 = 4;
const FAILURE: u8 = 5;

const NIL: u8 = 0;
const VALUE: u8 = 1;
const BUFFER: u8 = 2;
const ENUM: u8 = 3;
const ENUMS: u8 = 4;
const ARRAY: u8 = 5;
const MAP: u8 = 6;

impl WireRemote {
    /// How many bytes its arguments take, or its error.
    pub fn size(&self) -> usize {
        match self {
            WireRemote::Event { args, .. } | WireRemote::Invoke { args, .. } => args.len(),
            WireRemote::Return { result, .. } => match result {
                Ok(args) => args.len(),
                Err(message) => message.len(),
            },
        }
    }

    pub(crate) fn write(&self, out: &mut Writer) {
        match self {
            WireRemote::Event {
                remote,
                reliable,
                args,
            } => {
                out.u8(if *reliable { EVENT } else { UNRELIABLE_EVENT });
                out.varint(remote.0);
                out.bytes(args);
            }
            WireRemote::Invoke { remote, call, args } => {
                out.u8(INVOKE);
                out.varint(remote.0);
                out.u32(*call);
                out.bytes(args);
            }
            WireRemote::Return { call, result } => {
                out.u8(if result.is_ok() { RETURN } else { FAILURE });
                out.u32(*call);
                match result {
                    Ok(args) => out.bytes(args),
                    Err(message) => out.str(message),
                }
            }
        }
    }

    pub(crate) fn read(payload: &mut Reader<'_>) -> Result<WireRemote, FrameError> {
        Ok(match payload.u8()? {
            kind @ (EVENT | UNRELIABLE_EVENT) => WireRemote::Event {
                remote: NetId(payload.varint()?),
                reliable: kind == EVENT,
                args: payload.bytes()?.to_vec(),
            },
            INVOKE => WireRemote::Invoke {
                remote: NetId(payload.varint()?),
                call: payload.u32()?,
                args: payload.bytes()?.to_vec(),
            },
            RETURN => WireRemote::Return {
                call: payload.u32()?,
                result: Ok(payload.bytes()?.to_vec()),
            },
            FAILURE => WireRemote::Return {
                call: payload.u32()?,
                result: Err(payload.str()?.to_owned()),
            },
            other => return Err(FrameError::Payload(format!("a remote's use {other}"))),
        })
    }

    /// The wire form of a message for one receiver. `net` gives the name the receiver
    /// knows an instance by. `None` if it does not have the remote.
    pub fn from_message(
        message: &RemoteMessage,
        net: &dyn Fn(InstanceId) -> Option<NetId>,
        other: Option<EncodeOther>,
    ) -> Option<WireRemote> {
        let bytes = |args: &[Argument]| encode_arguments(args, net, other);
        Some(match message {
            RemoteMessage::Event {
                remote,
                reliable,
                args,
            } => WireRemote::Event {
                remote: net(*remote)?,
                reliable: *reliable,
                args: bytes(args),
            },
            RemoteMessage::Invoke { remote, call, args } => WireRemote::Invoke {
                remote: net(*remote)?,
                call: *call,
                args: bytes(args),
            },
            RemoteMessage::Return { call, result } => WireRemote::Return {
                call: *call,
                result: match result {
                    Ok(args) => Ok(bytes(args)),
                    Err(message) => Err(message.clone()),
                },
            },
        })
    }

    /// The message for this side's scripts. `local` gives the instance a wire name
    /// stands for, or `None` if this side does not have it or would not say so to the
    /// sender. `None` for a remote that is not here.
    pub fn into_message(
        self,
        local: &dyn Fn(NetId) -> Option<InstanceId>,
        other: Option<DecodeOther>,
    ) -> Result<Option<RemoteMessage>, FrameError> {
        let read = |args: &[u8]| decode_arguments(args, local, other);
        Ok(Some(match self {
            WireRemote::Event {
                remote,
                reliable,
                args,
            } => {
                let Some(remote) = local(remote) else {
                    return Ok(None);
                };
                RemoteMessage::Event {
                    remote,
                    reliable,
                    args: read(&args)?,
                }
            }
            WireRemote::Invoke { remote, call, args } => {
                let Some(remote) = local(remote) else {
                    return Ok(None);
                };
                RemoteMessage::Invoke {
                    remote,
                    call,
                    args: read(&args)?,
                }
            }
            WireRemote::Return { call, result } => RemoteMessage::Return {
                call,
                result: match result {
                    Ok(args) => Ok(read(&args)?),
                    Err(message) => Err(message),
                },
            },
        }))
    }
}

/// The arguments of one call as bytes for one receiver.
pub fn encode_arguments(
    args: &[Argument],
    net: &dyn Fn(InstanceId) -> Option<NetId>,
    other: Option<EncodeOther>,
) -> Vec<u8> {
    let mut out = Writer::new();
    out.u32(args.len() as u32);
    for arg in args {
        write_argument(&mut out, arg, net, other);
    }
    out.into_bytes()
}

fn write_argument(
    out: &mut Writer,
    arg: &Argument,
    net: &dyn Fn(InstanceId) -> Option<NetId>,
    other: Option<EncodeOther>,
) {
    match arg {
        Carried::Nil => out.u8(NIL),
        Carried::Leaf(RemoteLeaf::Buffer(bytes)) => {
            out.u8(BUFFER);
            out.bytes(bytes);
        }
        Carried::Leaf(RemoteLeaf::Enum(Some(name))) => {
            out.u8(ENUM);
            out.str(name);
        }
        Carried::Leaf(RemoteLeaf::Enum(None)) => out.u8(ENUMS),
        Carried::Leaf(RemoteLeaf::Value(value)) => match WireValue::from_value(value, net, other) {
            None | Some(WireValue::Instance(None)) => out.u8(NIL),
            Some(value) => {
                out.u8(VALUE);
                write_value(out, &value);
            }
        },
        Carried::Array(list) => {
            out.u8(ARRAY);
            out.u32(list.len() as u32);
            for value in list {
                write_argument(out, value, net, other);
            }
        }
        Carried::Map(map) => {
            out.u8(MAP);
            out.u32(map.len() as u32);
            for (key, value) in map {
                out.bytes(key);
                write_argument(out, value, net, other);
            }
        }
    }
}

/// The arguments [`encode_arguments`] wrote. The bytes are another machine's word: more
/// values or deeper tables than a script may send are refused.
pub fn decode_arguments(
    bytes: &[u8],
    local: &dyn Fn(NetId) -> Option<InstanceId>,
    other: Option<DecodeOther>,
) -> Result<Vec<Argument>, FrameError> {
    let mut reading = Reading {
        payload: Reader::new(bytes),
        local,
        other,
        values: 0,
    };
    let count = reading.payload.u32()?;
    let args = (0..count).map(|_| reading.argument(0)).collect();
    if reading.payload.remaining() > 0 {
        return Err(FrameError::Payload("bytes after the arguments".into()));
    }
    args
}

struct Reading<'a> {
    payload: Reader<'a>,
    local: &'a dyn Fn(NetId) -> Option<InstanceId>,
    other: Option<DecodeOther>,
    values: usize,
}

impl Reading<'_> {
    fn argument(&mut self, depth: usize) -> Result<Argument, FrameError> {
        self.values += 1;
        if self.values > MOST_VALUES || depth > MOST_DEPTH {
            return Err(FrameError::Payload("arguments that hold too much".into()));
        }
        Ok(match self.payload.u8()? {
            NIL => Carried::Nil,
            VALUE => {
                let value = read_value(&mut self.payload)?.into_value(self.local, self.other);
                match value {
                    None | Some(Value::Nil | Value::Instance(None)) => Carried::Nil,
                    Some(value) => Carried::Leaf(RemoteLeaf::Value(value)),
                }
            }
            BUFFER => Carried::Leaf(RemoteLeaf::Buffer(self.payload.bytes()?.into())),
            ENUM => Carried::Leaf(RemoteLeaf::Enum(Some(self.payload.str()?.into()))),
            ENUMS => Carried::Leaf(RemoteLeaf::Enum(None)),
            ARRAY => {
                let count = self.payload.u32()?;
                let list: Result<_, _> = (0..count).map(|_| self.argument(depth + 1)).collect();
                Carried::Array(list?)
            }
            MAP => {
                let count = self.payload.u32()?;
                let mut map = Vec::new();
                for _ in 0..count {
                    let key = self.payload.bytes()?.into();
                    match self.argument(depth + 1)? {
                        Carried::Nil => {}
                        value => map.push((key, value)),
                    }
                }
                Carried::Map(map)
            }
            other => return Err(FrameError::Payload(format!("an argument of kind {other}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use placewright_core::value::{ColorSequenceKeypoint, NumberSequenceKeypoint};

    fn nobody(_: InstanceId) -> Option<NetId> {
        None
    }

    fn cross(args: &[Argument]) -> Vec<Argument> {
        decode_arguments(&encode_arguments(args, &nobody, None), &|_| None, None).unwrap()
    }

    fn number(value: f64) -> Argument {
        Carried::Leaf(RemoteLeaf::Value(Value::Number(value)))
    }

    #[test]
    fn arguments_cross_as_they_are() {
        let args = vec![
            number(1.5),
            Carried::Nil,
            Carried::Array(vec![number(1.0), Carried::Nil, number(3.0)]),
            Carried::Map(vec![(Rc::from(&b"\xff"[..]), Carried::Map(Vec::new()))]),
            Carried::Leaf(RemoteLeaf::Buffer(Rc::from(&b"\0\x01"[..]))),
            Carried::Leaf(RemoteLeaf::Enum(Some("Material".into()))),
            Carried::Leaf(RemoteLeaf::Enum(None)),
            Carried::Leaf(RemoteLeaf::Value(Value::NumberSequenceKeypoint(
                NumberSequenceKeypoint {
                    time: 0.5,
                    value: 1.0,
                    envelope: 0.25,
                },
            ))),
            Carried::Leaf(RemoteLeaf::Value(Value::ColorSequenceKeypoint(
                ColorSequenceKeypoint {
                    time: 0.5,
                    color: [1.0, 0.5, 0.0],
                },
            ))),
            Carried::Nil,
        ];
        assert_eq!(cross(&args), args);
    }

    #[test]
    fn what_claims_too_much_is_refused() {
        let decode = |bytes: &[u8]| decode_arguments(bytes, &|_| None, None);
        // A count with nothing behind it, and tables without end.
        assert!(decode(&[255, 255, 255, 255]).is_err());
        let mut deep = vec![1, 0, 0, 0];
        for _ in 0..=MOST_DEPTH {
            deep.extend([ARRAY, 1, 0, 0, 0]);
        }
        deep.push(NIL);
        assert!(decode(&deep).is_err());
        let mut many = ((MOST_VALUES + 1) as u32).to_le_bytes().to_vec();
        many.resize(4 + MOST_VALUES + 1, NIL);
        assert!(decode(&many).is_err());
        assert!(decode(&[0, 0, 0, 0, 7]).is_err());
    }
}
