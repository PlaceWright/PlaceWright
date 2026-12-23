//! What a remote carries from the scripts of one side to the scripts of the other,
//! before it is bytes and after.

use std::rc::Rc;

use crate::value::Value;
use crate::InstanceId;

/// How deep the tables of one argument may nest.
pub const MOST_DEPTH: usize = 64;

/// How many values the arguments of one call may hold, those inside tables included.
pub const MOST_VALUES: usize = 1 << 18;

/// One argument, or what a table of one holds: a copy of what the script gave, with no
/// metatable and none of its identity. `L` is what is not a table.
#[derive(Clone, Debug, PartialEq)]
pub enum Carried<L> {
    /// Nothing, which is also what a value that cannot cross becomes.
    Nil,
    Leaf(L),
    /// A table with something at 1: what it held from there on.
    Array(Vec<Carried<L>>),
    /// Any other table, its keys as text.
    Map(Vec<(Rc<[u8]>, Carried<L>)>),
}

impl Argument {
    /// About how many bytes of memory the argument takes, for a queue that holds only
    /// so much.
    pub fn weight(&self) -> usize {
        let inside = match self {
            Carried::Nil => 0,
            Carried::Leaf(RemoteLeaf::Buffer(bytes)) => bytes.len(),
            Carried::Leaf(RemoteLeaf::Value(Value::String(text))) => text.len(),
            Carried::Leaf(RemoteLeaf::Value(Value::Bytes(bytes))) => bytes.len(),
            Carried::Leaf(_) => 0,
            Carried::Array(list) => list.iter().map(Carried::weight).sum(),
            Carried::Map(map) => map
                .iter()
                .map(|(key, value)| key.len() + value.weight())
                .sum(),
        };
        std::mem::size_of::<Self>() + inside
    }
}

/// A value of an [`Argument`] that is not a table.
#[derive(Clone, Debug, PartialEq)]
pub enum RemoteLeaf {
    Value(Value),
    /// A `buffer`.
    Buffer(Rc<[u8]>),
    /// An enum, such as `Enum.Material`, or with no name `Enum` itself.
    Enum(Option<Rc<str>>),
}

/// An argument that crosses between a client and its server.
pub type Argument = Carried<RemoteLeaf>;

/// What crosses for one use of a remote.
#[derive(Clone, Debug, PartialEq)]
pub enum RemoteMessage {
    /// A `RemoteEvent` was fired, or an `UnreliableRemoteEvent`, which is not `reliable`.
    Event {
        remote: InstanceId,
        reliable: bool,
        args: Vec<Argument>,
    },
    /// A `RemoteFunction` was invoked. `call` names the call to the side that made it.
    Invoke {
        remote: InstanceId,
        call: u32,
        args: Vec<Argument>,
    },
    /// The answer to the other side's `call`: what the callback returned, or the message
    /// of the error it raised.
    Return {
        call: u32,
        result: Result<Vec<Argument>, String>,
    },
}

/// Where a remote's message goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteTarget {
    Server,
    /// The client of one `Player`.
    Player(InstanceId),
    AllPlayers,
}
