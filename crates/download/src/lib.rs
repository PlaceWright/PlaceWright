//! Fetches the assets a project's places name, for the developer who runs it: their own
//! assets, with their own keys, from their own machine straight to the service that holds
//! them.
//!
//! [`fetch`] takes the ids a project has no file for. Each is copied from the
//! [`Cache`] where a good copy is there, and only then asked of a [`Downloader`]; what
//! comes is kept in the cache and put in the project's assets folder, so nothing is
//! asked for twice. [`OpenCloud`] is the downloader, over the documented asset delivery
//! endpoint. [`Fetching`] runs it all on a thread of its own. [`look_up`] asks what a game's
//! developer products and game passes are called and cost, of a [`Catalog`], which
//! [`OpenCloud`] is too. An [`Uploader`], which it is as well, sends files there, and [`keys`]
//! is where the developer's keys are remembered.

mod cache;
mod fetch;
mod key;
pub mod keys;
mod open_cloud;
mod owners;
mod sold;
mod upload;

pub use cache::Cache;
pub use fetch::{fetch, Event, Fetching, Job, Pace, AT_ONCE};
pub use key::{ApiKey, NamedKey};
pub use open_cloud::{OpenCloud, OWNER_SCOPE, SCOPE};
pub use owners::{Owner, OwnerId};
pub use sold::{
    look_up, look_up_here, scope_of, why_not, Answer, Catalog, Details, Lookup, PASS_SCOPE,
    PRODUCT_SCOPE, SUBSCRIPTION_SCOPE,
};
pub use upload::{OfUpload, Outcome, Parcel, Review, Unsent, UploadKind, Uploader, UPLOAD_SCOPES};

use std::fmt;
use std::time::Duration;

/// Where assets are fetched from: one asset's bytes for its id.
pub trait Downloader: Send + Sync {
    /// Fetches one asset with a key, waiting for it.
    fn download(&self, id: u64, key: &ApiKey) -> Result<Vec<u8>, Failure>;

    /// Whose an asset is, if the service says.
    fn owner(&self, _id: u64, _key: &ApiKey) -> Result<Option<OwnerId>, Failure> {
        Ok(None)
    }

    /// A group's name, if the service says.
    fn group_name(&self, _group: u64, _key: &ApiKey) -> Option<String> {
        None
    }
}

/// Why an asset could not be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing is given without a key, and there is none.
    NeedsKey,
    /// Every key was refused.
    KeyRefused,
    /// The keys are taken, and none has the scope downloads need.
    MissingScope,
    /// No key may have this asset, with whose it is, where that is known.
    NotPermitted(Option<Owner>),
    /// There is no such asset, or none a key can see.
    NotFound,
    /// The asset was moderated or archived.
    Moderated,
    /// Too many requests; the wait asked for, if one was.
    RateLimited(Option<Duration>),
    /// The connection or the service failed, in words.
    Network(String),
    /// Any other answer, in words.
    Refused(String),
    /// What came could not be written, in words.
    Disk(String),
}

impl Failure {
    /// Whether the answer would be the same however often it is asked, so that it is
    /// asked again only when the developer says so.
    pub fn is_definite(&self) -> bool {
        matches!(
            self,
            Failure::NotPermitted(_) | Failure::NotFound | Failure::Moderated | Failure::Refused(_)
        )
    }

    /// Whether every other of the same run would fail by it too.
    fn is_of_all(&self) -> bool {
        matches!(
            self,
            Failure::NeedsKey
                | Failure::KeyRefused
                | Failure::MissingScope
                | Failure::RateLimited(_)
                | Failure::Disk(_)
        )
    }

    /// Whether waiting a little may put it right.
    fn passes(&self) -> bool {
        matches!(self, Failure::RateLimited(_) | Failure::Network(_))
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::NeedsKey => f.write_str("needs an API key"),
            Failure::KeyRefused => write!(
                f,
                "every API key was refused: check that each is of an account and not of a \
                 group, has not expired, may be used from this address, and has the scope \
                 {SCOPE}"
            ),
            Failure::MissingScope => write!(
                f,
                "the API key lacks the permission {SCOPE}. A key made for a group cannot be \
                 given it: make a key on your own account at \
                 create.roblox.com/dashboard/credentials with that permission, add it here, \
                 then retry. It reaches your groups' assets too, where your role allows"
            ),
            Failure::NotPermitted(owner) => {
                f.write_str(
                    "not permitted: the service says no key's account is authorized to access it. ",
                )?;
                match owner {
                    Some(owner) if owner.is_roblox() => f.write_str(
                        "It is one of Roblox's own assets, and PlaceWright does not use \
                         Roblox's own assets: supply a file of your own for it",
                    ),
                    Some(owner) => write!(
                        f,
                        "It belongs to {owner}: add a key of an account that may download \
                         it, or supply a file of your own for it"
                    ),
                    None => f.write_str(
                        "It is not yours: it is either one of Roblox's own assets, which \
                         PlaceWright does not use, or another creator's. Supply a file of \
                         your own for it",
                    ),
                }
            }
            Failure::NotFound => write!(
                f,
                "not found: there is no such asset, or no key has the scope {SCOPE}"
            ),
            Failure::Moderated => f.write_str("moderated or archived"),
            Failure::RateLimited(_) => {
                f.write_str("too many requests for now: wait a while, then retry")
            }
            Failure::Network(why) => write!(f, "the connection failed: {why}"),
            Failure::Refused(why) => write!(f, "refused: {why}"),
            Failure::Disk(why) => f.write_str(why),
        }
    }
}
