//! Sending a file to Roblox as an asset of the developer's own, by the assets endpoints of
//! its Open Cloud, as its public documentation gives them.
//!
//! `POST https://apis.roblox.com/assets/v1/assets`, with the key in `x-api-key` and the
//! scopes `asset:read` and `asset:write`, takes a form of two parts: `request`, JSON that
//! says what the asset is and whose it is to be, and `fileContent`, the file. It answers an
//! operation, `{"path": "operations/…"}`, and `GET /assets/v1/operations/{operationId}` says
//! when that is done and what came of it: the asset's id and what moderation makes of it, or
//! why there is none. `PATCH /assets/v1/assets/{assetId}` takes the same form and gives an
//! asset new content under the id it has; the documentation allows that of FBX files alone.
//!
//! An upload may cost Robux. The form's `expectedPrice` is the most that is agreed to, and
//! is always 0, so that one that costs anything fails.
//!
//! See <https://create.roblox.com/docs/cloud/guides/usage-assets> and
//! <https://create.roblox.com/docs/cloud/reference/features/assets>.

use std::fmt;

use serde_json::{json, Value};
use ureq::http::StatusCode;

use crate::open_cloud::{asked_wait, failure, id_in, network, said, OpenCloud};
use crate::{ApiKey, Failure, OwnerId};

/// The scopes a key needs to send files.
pub const UPLOAD_SCOPES: [&str; 2] = ["asset:read", "asset:write"];

/// What a file becomes there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UploadKind {
    Animation,
    Audio,
    Image,
    Model,
    Video,
}

impl UploadKind {
    /// Its name in the service.
    pub fn name(self) -> &'static str {
        match self {
            UploadKind::Animation => "Animation",
            UploadKind::Audio => "Audio",
            UploadKind::Image => "Image",
            UploadKind::Model => "Model",
            UploadKind::Video => "Video",
        }
    }
}

/// One file to send.
#[derive(Clone, Copy, Debug)]
pub struct Parcel<'a> {
    pub kind: UploadKind,
    /// What the asset is to be called there, and described as.
    pub name: &'a str,
    /// Who is to own it.
    pub to: OwnerId,
    /// The content's type, as `image/png`.
    pub content_type: &'a str,
    pub bytes: &'a [u8],
}

/// How far an upload is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The service is still at it.
    Waiting,
    Made {
        id: u64,
        review: Review,
    },
    /// Nothing came of it, with why.
    Refused(String),
}

/// What the service's moderation makes of an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    Reviewing,
    Approved,
    Rejected,
}

/// A file that was not sent, or may not have been.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsent {
    pub why: Failure,
    /// Whether the service may have it all the same: the connection was lost after the
    /// file was begun, or what came back says neither.
    pub may_have_arrived: bool,
}

/// Where files are sent to.
pub trait Uploader: Send + Sync {
    /// Sends a file, as a new asset or as the content of the asset `over`, and gives the
    /// name of the operation that tells what comes of it.
    fn send(&self, parcel: &Parcel<'_>, over: Option<u64>, key: &ApiKey) -> Result<String, Unsent>;

    /// What came of an operation.
    fn outcome(&self, operation: &str, key: &ApiKey) -> Result<Outcome, Failure>;

    /// What moderation makes of an asset now.
    fn review(&self, id: u64, key: &ApiKey) -> Result<Review, Failure>;
}

/// Why a file could not be sent or asked about, in words: what a [`Failure`] is of an upload.
pub struct OfUpload<'a>(pub &'a Failure);

impl fmt::Display for OfUpload<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scopes = UPLOAD_SCOPES.join(" and ");
        match self.0 {
            Failure::NeedsKey => write!(f, "uploading needs an API key with the scopes {scopes}"),
            Failure::KeyRefused => write!(
                f,
                "every API key was refused: check that each has not expired, may be used from \
                 this address, and has the scopes {scopes}"
            ),
            Failure::MissingScope => write!(f, "the API key lacks one of the scopes {scopes}"),
            Failure::NotPermitted(_) => write!(
                f,
                "no API key may upload for that owner. A key uploads for the account that made \
                 it, and for a group where that account's role allows, and needs the scopes \
                 {scopes}"
            ),
            Failure::NotFound => f.write_str("the service knows nothing of it"),
            Failure::Moderated => f.write_str("Roblox's moderation refused it"),
            other => other.fmt(f),
        }
    }
}

/// The form an upload is sent as, with its content type.
fn form(parcel: &Parcel<'_>, over: Option<u64>) -> (String, Vec<u8>) {
    let creator = match parcel.to {
        OwnerId::User(id) => json!({ "userId": id.to_string() }),
        OwnerId::Group(id) => json!({ "groupId": id.to_string() }),
    };
    let mut request = json!({
        "assetType": parcel.kind.name(),
        "creationContext": { "creator": creator, "expectedPrice": 0 },
    });
    match over {
        Some(id) => request["assetId"] = json!(id.to_string()),
        None => {
            request["displayName"] = json!(parcel.name);
            request["description"] = json!(parcel.name);
        }
    }
    let mut number = 0;
    let boundary = loop {
        let boundary = format!("placewright-form-{number}");
        let marks = format!("--{boundary}");
        let inside = |bytes: &[u8]| bytes.windows(marks.len()).any(|at| at == marks.as_bytes());
        if !inside(parcel.bytes) && !inside(request.to_string().as_bytes()) {
            break boundary;
        }
        number += 1;
    };
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\n{request}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"fileContent\"; \
         filename=\"asset\"\r\nContent-Type: {}\r\n\r\n",
        parcel.content_type
    )
    .into_bytes();
    body.extend_from_slice(parcel.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// The operation an answer names. What does not look like a name is none: it is kept in a
/// file, and goes in an address later.
fn operation_in(json: &Value) -> Option<&str> {
    let path = json["path"]
        .as_str()
        .map(|path| match path.rsplit_once('/') {
            Some((_, last)) => last,
            None => path,
        });
    path.or(json["operationId"].as_str())
        .filter(|name| is_operation(name))
}

fn is_operation(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
    (1..=200).contains(&name.len()) && name.bytes().all(plain)
}

/// What moderation makes of an asset the service describes. One it says nothing of may be
/// used, as far as it tells.
fn review_in(asset: &Value) -> Review {
    let state = asset["moderationResult"]["moderationState"].as_str();
    match state.unwrap_or_default().to_ascii_lowercase() {
        state if state.ends_with("rejected") => Review::Rejected,
        state if state.ends_with("reviewing") => Review::Reviewing,
        _ => Review::Approved,
    }
}

/// Whether nothing of a file can have reached the service, by what went wrong.
fn never_left(error: &ureq::Error) -> bool {
    use ureq::Timeout;
    matches!(
        error,
        ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed
            | ureq::Error::BadUri(_)
            | ureq::Error::RequireHttpsOnly(_)
            | ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect)
    ) || matches!(error, ureq::Error::Io(why) if why.kind() == std::io::ErrorKind::ConnectionRefused)
}

impl Uploader for OpenCloud {
    fn send(&self, parcel: &Parcel<'_>, over: Option<u64>, key: &ApiKey) -> Result<String, Unsent> {
        let (content_type, body) = form(parcel, over);
        let to = match over {
            None => format!("{}/assets/v1/assets", self.service),
            Some(id) => format!("{}/assets/v1/assets/{id}", self.service),
        };
        let request = match over {
            None => self.agent.post(to),
            Some(_) => self.agent.patch(to),
        };
        let sent = request
            .header("x-api-key", key.expose())
            .header("content-type", content_type)
            .config()
            .max_redirects(0)
            .build()
            .send(&body[..]);
        let mut answer = sent.map_err(|error| Unsent {
            may_have_arrived: !never_left(&error),
            why: network(&error),
        })?;
        let (status, wait) = (answer.status(), asked_wait(&answer));
        let json = self.json_of(&mut answer);
        if status.is_success() {
            return operation_in(&json).map(str::to_owned).ok_or(Unsent {
                why: Failure::Network("the answer names no operation".to_owned()),
                may_have_arrived: true,
            });
        }
        // An answer that says no was given before anything was made of the file. One that
        // says something broke may have been given after.
        let refused = status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT;
        Err(Unsent {
            why: failure(status, wait, &said(&json, key)),
            may_have_arrived: !refused,
        })
    }

    fn outcome(&self, operation: &str, key: &ApiKey) -> Result<Outcome, Failure> {
        if !is_operation(operation) {
            return Err(Failure::NotFound);
        }
        let json = self.ask(&format!("/assets/v1/operations/{operation}"), key)?;
        if json["done"].as_bool() != Some(true) {
            return Ok(Outcome::Waiting);
        }
        let asset = &json["response"];
        if let Some(id) = id_in(&asset["assetId"]) {
            let review = review_in(asset);
            return Ok(Outcome::Made { id, review });
        }
        let why = [&json["error"], &json["status"]]
            .into_iter()
            .find(|why| !why.is_null())
            .map(|why| said(why, key))
            .filter(|why| !why.is_empty());
        Ok(Outcome::Refused(why.unwrap_or_else(|| {
            "the service gives no reason".to_owned()
        })))
    }

    fn review(&self, id: u64, key: &ApiKey) -> Result<Review, Failure> {
        let json = self.ask(&format!("/assets/v1/assets/{id}"), key)?;
        Ok(review_in(&json))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_between_the_parts_is_nowhere_in_the_file() {
        let bytes = b"a --placewright-form-0 b";
        let parcel = Parcel {
            kind: UploadKind::Image,
            name: "door",
            to: OwnerId::User(7),
            content_type: "image/png",
            bytes,
        };
        let (content_type, body) = form(&parcel, None);
        assert!(content_type.ends_with("boundary=placewright-form-1"));
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("\"expectedPrice\":0"), "{text}");
        assert!(text.contains("\"userId\":\"7\""), "{text}");
    }

    #[test]
    fn a_file_is_known_not_to_have_left_only_where_nobody_was_reached() {
        let io = |kind: std::io::ErrorKind| never_left(&ureq::Error::Io(kind.into()));
        assert!(io(std::io::ErrorKind::ConnectionRefused));
        assert!(!io(std::io::ErrorKind::ConnectionReset));
        assert!(never_left(&ureq::Error::HostNotFound));
        assert!(!never_left(&ureq::Error::Timeout(
            ureq::Timeout::RecvResponse
        )));
    }

    #[test]
    fn only_a_plain_name_is_an_operation() {
        let named = |path: &str| operation_in(&json!({ "path": path })).map(str::to_owned);
        assert_eq!(named("operations/a1-b2"), Some("a1-b2".to_owned()));
        assert_eq!(named("operations/a?b=1"), None);
        assert_eq!(named(""), None);
        let bare = json!({ "operationId": "x" });
        assert_eq!(operation_in(&bare), Some("x"));
    }
}
