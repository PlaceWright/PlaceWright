//! The chat: `TextChatService`, its channels, messages and commands, and what a client
//! shows of them. See `.claude/docs/design/chat.md`.
//!
//! A server that [`serve`]s the chat makes the channels and the commands a place has by
//! default, and [`step`] answers what players say: it asks the filter and the place, and
//! tells the players who may read it. A client's scripts and its [`Chat`] say things with
//! [`send`]; what comes back is run by the place's own functions, told by signals and
//! shown. What a script gives the chat is a function in [`Hooks`], called with nothing
//! borrowed.

mod bubbles;
mod client;
mod commands;
mod pane;
mod server;
mod shown;
mod tree;
mod window;

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use placewright_core::word::CHAT;
use placewright_core::{DataModel, InstanceId};

pub use client::{display_bubble, display_system_message, send, speak, system};
pub use server::{add_user, announce, serve, set_direct_requester, step};
pub use shown::derive_message_properties;
pub use tree::plain;
pub use window::{starts_open, Asks, Chat, Seen};

/// The kinds of [`Word`](placewright_core::word::Word) said between the sides: first
/// what a client says, then what a server does.
mod words {
    use super::CHAT;

    pub const SEND: u8 = CHAT;
    pub const WHISPER: u8 = CHAT + 1;
    pub const DELIVER: u8 = CHAT + 16;
    pub const REFUSED: u8 = CHAT + 17;
    pub const SPOKEN: u8 = CHAT + 18;
    pub const ANNOUNCED: u8 = CHAT + 19;

    pub fn is_clients(what: u8) -> bool {
        (CHAT..DELIVER).contains(&what)
    }

    pub fn is_servers(what: u8) -> bool {
        (DELIVER..DELIVER + 16).contains(&what)
    }
}

/// The numbers of `Enum.TextChatMessageStatus`.
pub mod status {
    pub const UNKNOWN: u32 = 1;
    pub const SUCCESS: u32 = 2;
    pub const SENDING: u32 = 3;
    pub const FILTER_FAILED: u32 = 4;
    pub const FLOODCHECKED: u32 = 5;
    pub const NO_PERMISSION: u32 = 7;
    pub const TOO_LONG: u32 = 8;
}

/// The most characters of a message, and of what is sent along with it.
pub const LONGEST: usize = 200;

/// A tree that anything may borrow.
pub type Model = Rc<RefCell<DataModel>>;

/// Called with a message; gives a `TextChatMessageProperties`, or one of the classes
/// that derive from it.
pub type Decorate = Rc<dyn Fn(InstanceId) -> Option<InstanceId>>;
/// Called with a message and what its bubble is over, if no player said it; gives a
/// `BubbleChatMessageProperties`.
pub type DecorateBubble = Rc<dyn Fn(InstanceId, Option<InstanceId>) -> Option<InstanceId>>;
/// Called with a message and the `TextSource` of who may receive it.
pub type ShouldDeliver = Rc<dyn Fn(InstanceId, InstanceId) -> bool>;

/// The functions a script gave the service or a channel. Those of the older kind are
/// replaced when another is set.
#[derive(Default)]
pub struct Hooks {
    incoming: RefCell<Option<Decorate>>,
    window: RefCell<Option<Decorate>>,
    bubble: RefCell<Option<DecorateBubble>>,
    deliver: RefCell<Option<ShouldDeliver>>,
}

impl Hooks {
    /// Those of a `TextChatService` or a `TextChannel`.
    pub fn of(model: &DataModel, id: InstanceId) -> Rc<Hooks> {
        model.attached(id).unwrap_or_default()
    }

    /// `OnIncomingMessage`, of either.
    pub fn set_incoming(&self, call: Option<Decorate>) {
        *self.incoming.borrow_mut() = call;
    }

    /// `TextChatService.OnChatWindowAdded`.
    pub fn set_window_added(&self, call: Option<Decorate>) {
        *self.window.borrow_mut() = call;
    }

    /// `TextChatService.OnBubbleAdded`.
    pub fn set_bubble_added(&self, call: Option<DecorateBubble>) {
        *self.bubble.borrow_mut() = call;
    }

    /// `TextChannel.ShouldDeliverCallback`.
    pub fn set_should_deliver(&self, call: Option<ShouldDeliver>) {
        *self.deliver.borrow_mut() = call;
    }
}

/// A text to be filtered.
#[derive(Clone, Copy, Debug)]
pub struct Unfiltered<'a> {
    pub text: &'a str,
    /// The `UserId` of who wrote it.
    pub from: i64,
    /// The `UserId` of the one who reads it, or none for more than one.
    pub to: Option<i64>,
}

/// Takes how a text may be shown, or why that is not known.
pub type Answer = Box<dyn FnOnce(Result<String, String>)>;
/// Asks how a text may be shown. It may answer at once or later.
pub type Filter = Rc<dyn Fn(Unfiltered<'_>, Answer)>;
/// Why an emote is not played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoEmote {
    /// No name was given, or there is no character to play one.
    Unknown,
    /// None of that name.
    NotOwned,
    /// None of that name for a body of six parts.
    NotOfSixParts,
    /// The character's animation script plays no emotes.
    NotSupported,
    /// The character does something else just now.
    AnimationPlaying,
}

/// Takes why an emote is not played, if the player is to be told.
pub type EmoteAnswer = Box<dyn FnOnce(Option<NoEmote>)>;
/// Plays an emote on the local player's character. It may answer at once or later.
pub type Emote = Rc<dyn Fn(&str, EmoteAnswer)>;

/// What scripts do to the chat of their own client, beside its instances.
#[derive(Default)]
pub struct Switches {
    /// Whether the game's developer left the chat out of the game. Messages still go
    /// from script to script, and nothing is ever shown.
    pub left_out: Cell<bool>,
    /// Whether `StarterGui:SetCoreGuiEnabled` turned the chat off.
    pub off: Cell<bool>,
    /// `StarterGui:SetCore("ChatActive")`: whether the window is open. None until a
    /// script or the player says: see [`starts_open`].
    pub active: Cell<Option<bool>>,
}

impl Switches {
    pub fn of(model: &DataModel) -> Rc<Switches> {
        model.attached(model.root()).unwrap_or_default()
    }
}

/// Something for a client to show.
#[derive(Clone, Copy, Debug)]
enum Event {
    /// A message is new, or says something else now.
    Line(InstanceId),
    /// The same of its bubble: over a part or a character, or over who said it. `again`
    /// for a message that had one.
    Bubble {
        message: InstanceId,
        over: Option<InstanceId>,
        again: bool,
    },
    /// The player cleared the window.
    Clear,
    /// The player speaks in this channel from now on, or in the usual one.
    Target(Option<InstanceId>),
    /// The same of the channel with one other player, by `UserId`, once there is one.
    Whisper(i64),
}

/// What this side keeps with the service.
#[derive(Default)]
struct Room {
    serves: Cell<bool>,
    filter: RefCell<Option<Filter>>,
    emote: RefCell<Option<Emote>>,
    clock: RefCell<Option<Rc<dyn Fn() -> f64>>>,
    /// Seconds of steps.
    time: Cell<f64>,
    next: Cell<u64>,
    answering: RefCell<server::Answering>,
    /// What this client sent and has no answer to: the number it was sent under.
    waiting: RefCell<Vec<(u64, InstanceId)>>,
    events: RefCell<Vec<Event>>,
    muted: RefCell<HashSet<i64>>,
    /// What the game's host announced to a player who sees no chat.
    announced: RefCell<Vec<String>>,
    /// Messages that are of no more use here.
    done: RefCell<VecDeque<InstanceId>>,
}

impl Room {
    fn of(model: &DataModel) -> Rc<Room> {
        let service = tree::service(model);
        service
            .and_then(|service| model.attached(service).ok())
            .unwrap_or_default()
    }

    /// Milliseconds since the start of 1970, or of the simulation without a clock.
    fn now(&self) -> i64 {
        let clock = self.clock.borrow().clone();
        let seconds = clock.map_or(self.time.get(), |clock| clock());
        (seconds * 1000.0) as i64
    }

    fn number(&self) -> u64 {
        let next = self.next.get() + 1;
        self.next.set(next);
        next
    }

    fn tell(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }
}

/// Gives this side the developer's text filter. Without one a text is shown as it is.
pub fn set_filter(model: &DataModel, filter: Filter) {
    *Room::of(model).filter.borrow_mut() = Some(filter);
}

/// Gives this client what plays an emote for `/emote`. Without it there are none.
pub fn set_emote(model: &DataModel, emote: Emote) {
    *Room::of(model).emote.borrow_mut() = Some(emote);
}

/// Gives this side the time of day, in seconds since the start of 1970, for a message's
/// `Timestamp`. Without it the time is that of the simulation.
pub fn set_clock(model: &DataModel, clock: Rc<dyn Fn() -> f64>) {
    *Room::of(model).clock.borrow_mut() = Some(clock);
}

/// What the game's host announced since this was last called that no chat shows: the game
/// has none, or has it off or without its usual channels. The client shows it otherwise.
pub fn take_announced(model: &DataModel) -> Vec<String> {
    Room::of(model).announced.take()
}

/// The messages the chat needs no more since this was last called. They stay in the tree's
/// keeping until whoever knows that no script holds them releases them.
pub fn take_done(model: &DataModel) -> Vec<InstanceId> {
    Room::of(model).done.take().into()
}
