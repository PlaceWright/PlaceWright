//! A tree as a client is first told of it, kept as bytes: the [`ToClient::Changes`]
//! messages a game server sends a client that joins, one frame after another. A pack
//! holds one for a place, so that a client can show the place before any server has
//! told it anything.

use std::rc::Rc;

use placewright_core::{ClassDb, DataModel};
use placewright_transport::{decode, encode, frame_len, FrameError};

use crate::client_end::client::{ApplyError, Mirror};
use crate::messages::message::{Change, ToClient};
use crate::messages::wire::{DecodeOther, EncodeOther};
use crate::server_end::server::{ClientView, Replicator};

/// Everything a client that joins with no player of its own is told of the tree, as
/// the frames that carry it. The tree is left as it was but for its journal of
/// changes, which a replicator takes.
pub fn write(
    model: &mut DataModel,
    encode_other: Option<EncodeOther>,
) -> Result<Vec<u8>, FrameError> {
    write_view(model, encode_other, ClientView::new())
}

/// The whole tree as the server holds it, as the same frames: every service, every
/// instance and every property, server scripts among them. This is a baked place;
/// read it back with [`read_place`]. The tree is left as it was but for
/// its journal of changes.
pub fn write_whole(
    model: &mut DataModel,
    encode_other: Option<EncodeOther>,
) -> Result<Vec<u8>, FrameError> {
    write_view(model, encode_other, ClientView::whole())
}

fn write_view(
    model: &mut DataModel,
    encode_other: Option<EncodeOther>,
    mut view: ClientView,
) -> Result<Vec<u8>, FrameError> {
    let mut replicator = Replicator::attach(model);
    if let Some(encode_other) = encode_other {
        replicator.set_other_coder(encode_other);
    }
    let changes = replicator.changes(model, &mut view);
    let _ = model.take_changes();
    let mut bytes = Vec::new();
    for message in ToClient::batches(changes) {
        bytes.extend(encode(&message)?);
    }
    Ok(bytes)
}

/// The changes the frames carry, in order.
pub fn read(mut bytes: &[u8]) -> Result<Vec<Change>, FrameError> {
    let mut changes = Vec::new();
    while !bytes.is_empty() {
        let len = frame_len(bytes)?.unwrap_or(bytes.len()).min(bytes.len());
        match decode::<ToClient>(&bytes[..len])? {
            ToClient::Changes { changes: more, .. } => changes.extend(more),
            _ => {
                return Err(FrameError::Payload(
                    "a snapshot holds changes only".to_owned(),
                ))
            }
        }
        bytes = &bytes[len..];
    }
    Ok(changes)
}

/// Fills a client's empty tree from a snapshot.
pub fn apply(bytes: &[u8], model: &mut DataModel, mirror: &mut Mirror) -> Result<(), String> {
    for change in read(bytes).map_err(|error| error.to_string())? {
        mirror
            .apply(model, change)
            .map_err(|error: ApplyError| error.to_string())?;
    }
    Ok(())
}

/// Reads a baked place, or a place view, into a new tree, as a place file is loaded.
/// Nothing is connected to the tree yet, and no event is left queued.
pub fn read_place(
    bytes: &[u8],
    classes: &Rc<ClassDb>,
    decode_other: Option<DecodeOther>,
) -> Result<DataModel, String> {
    let mut model = DataModel::new(Rc::clone(classes));
    let mut mirror = Mirror::new();
    if let Some(decode_other) = decode_other {
        mirror.set_other_coder(decode_other);
    }
    apply(bytes, &mut model, &mut mirror)
        .map_err(|error| format!("cannot read the place: {error}"))?;
    model.take_pending();
    Ok(model)
}
