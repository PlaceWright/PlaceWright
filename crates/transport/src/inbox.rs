//! What has arrived at one end of a connection and is still to be taken, held to a
//! limit, so that an end that reads slowly is not filled by one that sends fast.
//!
//! The two channels are held back in their own ways. Nothing reliable is ever dropped:
//! a transport looks at [`Inbox::has_room`] before it reads more, so that what the other
//! end sends stays with it. A datagram cannot be held back, so the oldest gives way to
//! the newest, which says more: a later movement is worth more than an earlier one.
//!
//! An inbox never waits and reads no clock. A transport that reads in a task waits with
//! [`Inbox::poll_room`].

use std::collections::VecDeque;
use std::task::{Context, Poll, Waker};

use crate::Channel;

/// The largest reliable message a game server takes from a client. The largest an honest
/// one sends is a remote's arguments or teleport data, a mebibyte, and a few words about
/// them. It is less than [`MAX_MESSAGE`](crate::stream::MAX_MESSAGE) because what has
/// come of a message is held until it is whole, for every client at once.
pub const LARGEST_FROM_CLIENT: usize = 2 * 1024 * 1024;

/// What a waiting message counts for besides its bytes: its place in the queue and its
/// allocation. Without it, empty messages would cost memory and count for nothing.
const MESSAGE_COST: usize = 64;

/// How much may wait in an [`Inbox`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// The bytes of reliable messages past which no more is read. What was read in one
    /// piece with the message that passed it still comes in.
    pub reliable: usize,
    /// The bytes of datagrams past which the oldest is dropped.
    pub unreliable: usize,
}

impl Room {
    /// At a game server, for each of its clients. A server takes what waits every turn, so
    /// this is what one client may send in a turn; more waits with the client and is late
    /// by a turn. The datagrams are about five seconds of the most a client's own
    /// movements and parts take.
    pub const AT_SERVER: Room = Room {
        reliable: 1024 * 1024,
        unreliable: 512 * 1024,
    };

    /// At a client, for what its server sends. A client takes only so much a frame, and a
    /// large place comes while it is busy building what came before, which must not slow
    /// what is on its way.
    pub const AT_CLIENT: Room = Room {
        reliable: 64 * 1024 * 1024,
        unreliable: 4 * 1024 * 1024,
    };

    /// At a relay, which passes everything on at once.
    pub const AT_RELAY: Room = Room {
        reliable: 1024 * 1024,
        unreliable: 512 * 1024,
    };
}

/// The messages that wait on both channels.
#[derive(Debug)]
pub struct Inbox {
    room: Room,
    reliable: VecDeque<Vec<u8>>,
    unreliable: VecDeque<Vec<u8>>,
    reliable_size: usize,
    unreliable_size: usize,
    dropped: u64,
    shut: bool,
    /// The task that waits for room.
    reader: Option<Waker>,
}

fn size(message: &[u8]) -> usize {
    message.len() + MESSAGE_COST
}

impl Inbox {
    pub fn new(room: Room) -> Inbox {
        Inbox {
            room,
            reliable: VecDeque::new(),
            unreliable: VecDeque::new(),
            reliable_size: 0,
            unreliable_size: 0,
            dropped: 0,
            shut: false,
            reader: None,
        }
    }

    /// Keeps a message that has arrived. A reliable one is kept whatever waits, unless this
    /// end has [shut](Self::shut) the inbox.
    pub fn push(&mut self, channel: Channel, message: Vec<u8>) {
        match channel {
            Channel::Reliable => {
                if self.shut && self.reliable_size >= self.room.reliable {
                    return;
                }
                self.reliable_size += size(&message);
                self.reliable.push_back(message);
            }
            Channel::Unreliable => {
                self.unreliable_size += size(&message);
                self.unreliable.push_back(message);
                while self.unreliable_size > self.room.unreliable {
                    let Some(oldest) = self.unreliable.pop_front() else {
                        break;
                    };
                    self.unreliable_size -= size(&oldest);
                    self.dropped += 1;
                }
            }
        }
    }

    /// Takes the next message of a channel, and wakes the task that waits for its room.
    pub fn pop(&mut self, channel: Channel) -> Option<Vec<u8>> {
        match channel {
            Channel::Reliable => {
                let message = self.reliable.pop_front()?;
                self.reliable_size -= size(&message);
                if self.has_room() {
                    self.wake();
                }
                Some(message)
            }
            Channel::Unreliable => {
                let message = self.unreliable.pop_front()?;
                self.unreliable_size -= size(&message);
                Some(message)
            }
        }
    }

    /// Whether more of the reliable channel may be read.
    pub fn has_room(&self) -> bool {
        self.shut || self.reliable_size < self.room.reliable
    }

    /// As [`has_room`](Self::has_room), for the one task that reads: it is woken once there
    /// is room.
    pub fn poll_room(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.has_room() {
            return Poll::Ready(());
        }
        self.reader = Some(context.waker().clone());
        Poll::Pending
    }

    /// This end has closed: what still arrives is read, so that the other end can finish,
    /// and is dropped once there is no room for it.
    pub fn shut(&mut self) {
        self.shut = true;
        self.wake();
    }

    fn wake(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.wake();
        }
    }

    /// Whether nothing waits on a channel.
    pub fn is_empty(&self, channel: Channel) -> bool {
        match channel {
            Channel::Reliable => self.reliable.is_empty(),
            Channel::Unreliable => self.unreliable.is_empty(),
        }
    }

    /// What waits on a channel, in bytes, with what each message costs besides its own.
    pub fn waiting(&self, channel: Channel) -> usize {
        match channel {
            Channel::Reliable => self.reliable_size,
            Channel::Unreliable => self.unreliable_size,
        }
    }

    /// How many datagrams gave way to newer ones.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        reliable: 1000,
        unreliable: 1000,
    };

    #[test]
    fn a_datagram_past_the_limit_takes_the_place_of_the_oldest() {
        let mut inbox = Inbox::new(ROOM);
        for number in 0..100u8 {
            inbox.push(Channel::Unreliable, vec![number; 36]);
            assert!(inbox.waiting(Channel::Unreliable) <= 1000);
        }
        assert_eq!(inbox.dropped(), 90);
        for number in 90..100 {
            assert_eq!(inbox.pop(Channel::Unreliable), Some(vec![number; 36]));
        }
        assert_eq!(inbox.waiting(Channel::Unreliable), 0);
        assert!(inbox.has_room(), "the other channel has its own room");
    }

    #[test]
    fn a_reliable_message_is_kept_and_leaves_no_room_until_it_is_taken() {
        let mut inbox = Inbox::new(ROOM);
        let mut context = Context::from_waker(Waker::noop());
        // Empty messages fill it too.
        while inbox.has_room() {
            inbox.push(Channel::Reliable, Vec::new());
        }
        assert_eq!(inbox.waiting(Channel::Reliable), 16 * MESSAGE_COST);
        assert!(inbox.poll_room(&mut context).is_pending());
        inbox.push(Channel::Reliable, vec![7; 5000]);
        for _ in 0..16 {
            assert_eq!(inbox.pop(Channel::Reliable), Some(Vec::new()));
            assert!(!inbox.has_room());
        }
        assert_eq!(inbox.pop(Channel::Reliable), Some(vec![7; 5000]));
        assert!(inbox.poll_room(&mut context).is_ready());
        assert_eq!(inbox.waiting(Channel::Reliable), 0);
    }

    #[test]
    fn one_that_is_shut_is_read_to_the_end_and_grows_no_more() {
        let mut inbox = Inbox::new(ROOM);
        inbox.push(Channel::Reliable, vec![1; 2000]);
        assert!(!inbox.has_room());
        inbox.shut();
        assert!(inbox.has_room());
        inbox.push(Channel::Reliable, vec![2; 2000]);
        assert_eq!(inbox.pop(Channel::Reliable), Some(vec![1; 2000]));
        assert_eq!(inbox.pop(Channel::Reliable), None);
    }
}
