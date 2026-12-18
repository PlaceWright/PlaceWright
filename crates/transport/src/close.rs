//! The codes a transport closes a connection with by itself, when no end asked to.
//! They sit at the top of the range so they never meet an application's own codes,
//! which count up from 1 (see `placewright_replication::close`). 0 is a normal close.

/// Nothing answered the connect in time, or the other end refused it.
pub const UNREACHABLE: u32 = 0xFFFF_FF01;
/// The two ends could not agree: a certificate that does not match, or another
/// protocol.
pub const HANDSHAKE_FAILED: u32 = 0xFFFF_FF02;
/// The other end stopped answering.
pub const TIMED_OUT: u32 = 0xFFFF_FF03;
/// The other end broke the transport's rules, such as a message over the size limit.
pub const PROTOCOL: u32 = 0xFFFF_FF04;
