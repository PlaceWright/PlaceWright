//! What the engine's own parts on a server say to one client: see
//! [`word`](placewright_core::word). Each crosses among the changes to the tree, after
//! those made before it, as a set of a property no `Player` has.

use placewright_core::word::{Details, Word};
use placewright_core::{InstanceId, Value};
use placewright_transport::{Reader, Writer};

use crate::messages::message::{read_details, write_details, Change};
use crate::messages::wire::{NetId, WireValue};

/// The name the word stands under.
const TOLD: &str = "\u{1}Told";

/// The change that carries a word to the client of a player. `net` names what the client
/// has.
pub(crate) fn change(
    player: NetId,
    word: &Word,
    net: impl Fn(InstanceId) -> Option<NetId>,
) -> Change {
    let mut out = Writer::new();
    out.u8(word.what);
    out.u64(word.about.and_then(net).map_or(0, |net| net.0));
    write_details(&mut out, &word.details, 0);
    Change::Set {
        id: player,
        property: TOLD.to_owned(),
        value: WireValue::Plain(Value::Bytes(out.into_bytes().into())),
    }
}

/// Whether a set of this property carries a word.
pub(crate) fn is_told(property: &str) -> bool {
    property == TOLD
}

/// The word of such a set, if it can be read.
pub(crate) fn read(
    value: &WireValue,
    instance: impl Fn(NetId) -> Option<InstanceId>,
) -> Option<Word> {
    let WireValue::Plain(Value::Bytes(bytes)) = value else {
        return None;
    };
    let mut payload = Reader::new(bytes);
    let what = payload.u8().ok()?;
    let about = instance(NetId(payload.u64().ok()?));
    let mut details = Details::default();
    read_details(&mut payload, &mut details).ok()?;
    Some(Word {
        what,
        about,
        details,
    })
}
