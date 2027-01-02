//! The downloader: the asset delivery endpoint of Roblox's Open Cloud, as its public
//! documentation gives it.
//!
//! `GET https://apis.roblox.com/asset-delivery-api/v1/assetId/{assetId}`, with the key
//! in `x-api-key` and the scope `legacy-asset:manage`, answers JSON whose `location` is a
//! short-lived address of the asset's content. The content is then fetched from there,
//! without the key. Nothing is given without a key.
//! A key reaches what the account that made it may, its groups' assets too where its
//! role allows.
//!
//! With the scope `asset:read` as well, which is not needed, `GET
//! /assets/v1/assets/{assetId}` says whose an asset is, so that the right key of several
//! is asked with first and a refusal can name the owner. `GET /cloud/v2/groups/{groupId}`
//! gives a group's name and asks for no scope.
//!
//! What a game sells is asked of two more, each with its experience's id and a scope of its
//! own, and answers JSON that holds the name, the description, the icon and the price:
//! `GET /developer-products/v2/universes/{universeId}/developer-products/{productId}/creator`
//! with `developer-product:read`, and
//! `GET /game-passes/v1/universes/{universeId}/game-passes/{gamePassId}/creator` with
//! `game-pass:read`. See
//! <https://create.roblox.com/docs/cloud/reference/features/developer-products> and
//! <https://create.roblox.com/docs/cloud/reference/features/game-passes>.
//!
//! A subscription is asked of `GET
//! /experience-subscriptions/v1/experiences/{experienceId}/experience-subscriptions/{subscriptionProductId}`
//! with `universe.subscription-product:read`, which its documentation calls experimental. It
//! gives a price in Robux, and of one in real money only the name of a price level. See
//! <https://create.roblox.com/docs/cloud/reference/features/universes>.
//!
//! See <https://create.roblox.com/docs/cloud/reference/features/assets>.

use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use placewright_roles::Goods;
use rustls::crypto::CryptoProvider;
use ureq::http::{Response, StatusCode};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

use crate::{ApiKey, Catalog, Details, Downloader, Failure, OwnerId};

/// The scope that lets a key say whose an asset is; a key works without it.
pub const OWNER_SCOPE: &str = "asset:read";

/// The one scope a key needs.
pub const SCOPE: &str = "legacy-asset:manage";

const SERVICE: &str = "https://apis.roblox.com";

/// The most an asset may hold.
const LARGEST: u64 = 512 * 1024 * 1024;

/// The most an answer that is not an asset may hold.
const LARGEST_ANSWER: u64 = 1024 * 1024;

/// The asset delivery endpoint.
pub struct OpenCloud {
    pub(crate) agent: Agent,
    pub(crate) service: String,
}

impl Default for OpenCloud {
    fn default() -> OpenCloud {
        OpenCloud::new()
    }
}

impl OpenCloud {
    pub fn new() -> OpenCloud {
        OpenCloud::with(SERVICE, true)
    }

    /// The endpoint on another service, over plain HTTP: a test's stand-in on this
    /// machine.
    pub fn at(service: &str) -> OpenCloud {
        OpenCloud::with(service, false)
    }

    fn with(service: &str, https_only: bool) -> OpenCloud {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(provider())
            .build();
        let agent = Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .user_agent(concat!("PlaceWright/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(300)))
            .tls_config(tls)
            .build()
            .new_agent();
        OpenCloud {
            agent,
            service: service.trim_end_matches('/').to_owned(),
        }
    }

    /// Asks the service itself, with the key, for a path's JSON.
    pub(crate) fn ask(&self, path: &str, key: &ApiKey) -> Result<serde_json::Value, Failure> {
        let mut answer = self
            .agent
            .get(format!("{}{path}", self.service))
            .header("x-api-key", key.expose())
            .config()
            // The key goes to this service alone, wherever an answer points.
            .max_redirects(0)
            .build()
            .call()
            .map_err(|error| network(&error))?;
        let status = answer.status();
        let wait = asked_wait(&answer);
        let json = self.json_of(&mut answer);
        // An answer that lists errors is a refusal, whatever its status.
        if status == StatusCode::OK && json["errors"].is_null() {
            return Ok(json);
        }
        Err(failure(status, wait, &said(&json, key)))
    }

    /// What an answer holds, where that is JSON.
    pub(crate) fn json_of(&self, answer: &mut Response<Body>) -> serde_json::Value {
        let text = answer
            .body_mut()
            .with_config()
            .limit(LARGEST_ANSWER)
            .read_to_string()
            .unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Where the asset's content is.
    fn locate(&self, id: u64, key: &ApiKey) -> Result<String, Failure> {
        let json = self.ask(&format!("/asset-delivery-api/v1/assetId/{id}"), key)?;
        match json["location"].as_str() {
            Some(location) if !location.is_empty() => Ok(location.to_owned()),
            _ => Err(Failure::Refused("the answer gives no content".to_owned())),
        }
    }

    fn content(&self, location: &str) -> Result<Vec<u8>, Failure> {
        let mut answer = self
            .agent
            .get(location)
            .call()
            .map_err(|error| network(&error))?;
        let status = answer.status();
        if status != StatusCode::OK {
            // The address is short-lived: a refusal is of the address and not of the
            // asset, so asking for a new one may pass.
            return Err(match failure(status, asked_wait(&answer), "") {
                limited @ Failure::RateLimited(_) => limited,
                _ => Failure::Network(format!("the asset's content answered {status}")),
            });
        }
        // A body shorter than its length is an error here, so no asset is cut short.
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(LARGEST)
            .read_to_vec()
            .map_err(|error| network(&error))?;
        if !bytes.starts_with(&[0x1f, 0x8b]) {
            return Ok(bytes);
        }
        // Content stored compressed, and sent with no word of it.
        let mut whole = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .take(LARGEST)
            .read_to_end(&mut whole)
            .map_err(|error| Failure::Network(format!("the content is damaged: {error}")))?;
        Ok(whole)
    }
}

/// An id in JSON, which the service writes as a number or as text.
pub(crate) fn id_in(json: &serde_json::Value) -> Option<u64> {
    json.as_u64()
        .or_else(|| json.as_str()?.parse().ok())
        .filter(|&id| id > 0)
}

impl Downloader for OpenCloud {
    fn download(&self, id: u64, key: &ApiKey) -> Result<Vec<u8>, Failure> {
        let location = self.locate(id, key)?;
        self.content(&location)
    }

    fn owner(&self, id: u64, key: &ApiKey) -> Result<Option<OwnerId>, Failure> {
        let json = self.ask(&format!("/assets/v1/assets/{id}"), key)?;
        let creator = &json["creationContext"]["creator"];
        Ok(id_in(&creator["groupId"])
            .map(OwnerId::Group)
            .or_else(|| id_in(&creator["userId"]).map(OwnerId::User)))
    }

    fn group_name(&self, group: u64, key: &ApiKey) -> Option<String> {
        let json = self.ask(&format!("/cloud/v2/groups/{group}"), key).ok()?;
        let name = json["displayName"].as_str()?;
        let line: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
        (!line.trim().is_empty()).then(|| line.trim().to_owned())
    }
}

/// What the answer calls what is sold.
fn name_in(json: &serde_json::Value) -> Result<String, Failure> {
    match json["name"].as_str() {
        Some(name) => Ok(name.trim().to_owned()),
        None => Err(Failure::Refused("the answer gives no name".to_owned())),
    }
}

impl Catalog for OpenCloud {
    fn details(
        &self,
        experience: u64,
        goods: Goods,
        id: u64,
        key: &ApiKey,
    ) -> Result<Details, Failure> {
        let (path, icon) = match goods {
            Goods::Subscription => {
                let id = goods.id_text(i64::try_from(id).unwrap_or(0));
                let path = format!(
                    "/experience-subscriptions/v1/experiences/{experience}/experience-subscriptions/{id}"
                );
                let json = self.ask(&path, key)?;
                return Ok(Details {
                    name: name_in(&json)?,
                    description: json["description"].as_str().unwrap_or_default().to_owned(),
                    robux: id_in(&json["priceInRobux"]),
                    icon: id_in(&json["imageAssetId"]),
                });
            }
            Goods::Product => (
                format!("/developer-products/v2/universes/{experience}/developer-products/{id}"),
                "iconImageAssetId",
            ),
            Goods::Pass => (
                format!("/game-passes/v1/universes/{experience}/game-passes/{id}"),
                "iconAssetId",
            ),
        };
        let json = self.ask(&format!("{path}/creator"), key)?;
        let name = name_in(&json)?;
        let price = &json["priceInformation"]["defaultPriceInRobux"];
        let for_sale = json["isForSale"].as_bool() != Some(false);
        Ok(Details {
            name,
            description: json["description"].as_str().unwrap_or_default().to_owned(),
            robux: id_in(price).filter(|_| for_sale),
            icon: id_in(&json[icon]),
        })
    }
}

/// The crypto the connection uses: `ring`, as the engine's own connections do.
#[expect(
    deprecated,
    reason = "ring is the provider the workspace links; post-quantum key exchange is a later choice"
)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(crate) fn network(error: &ureq::Error) -> Failure {
    Failure::Network(match error {
        ureq::Error::HostNotFound => "the service's address was not found".to_owned(),
        ureq::Error::Timeout(_) => "it took too long".to_owned(),
        // Never the address itself, which may carry a signature.
        ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => {
            "the content's address is not one that can be used".to_owned()
        }
        other => other.to_string(),
    })
}

/// How long the answer asks to be left alone: `retry-after`, or `x-ratelimit-reset`
/// where nothing remains, in seconds.
pub(crate) fn asked_wait(answer: &Response<Body>) -> Option<Duration> {
    let seconds = |name: &str| {
        let text = answer.headers().get(name)?.to_str().ok()?;
        text.trim().parse().ok().map(Duration::from_secs)
    };
    seconds("retry-after").or_else(|| seconds("x-ratelimit-reset"))
}

/// What a refusal says, in one short line, with nothing of the key in it.
pub(crate) fn said(json: &serde_json::Value, key: &ApiKey) -> String {
    // `errors` is a list of refusals, or what is wrong with each field of a form.
    let errors = &json["errors"];
    let field = errors.as_object().and_then(|of| of.values().next());
    let field = field.map_or(&serde_json::Value::Null, |why| &why[0]);
    let text = [
        &errors[0]["message"],
        field,
        &json["message"],
        &json["error"]["message"],
        &json["error"],
        &json["title"],
    ]
    .into_iter()
    .find_map(|text| text.as_str())
    .unwrap_or_default();
    // The code says what the words may not.
    let code = [&json["code"], &errors[0]["code"]].into_iter();
    let code = code.filter_map(|code| code.as_str()).next();
    let code = code.filter(|code| !text.contains(code));
    let text = match code {
        Some(code) => format!("{text} [{code}]"),
        None => text.to_owned(),
    };
    let text = text.replace(key.expose(), "(key)");
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

pub(crate) fn failure(status: StatusCode, wait: Option<Duration>, said: &str) -> Failure {
    let lower = said.to_ascii_lowercase();
    let code = status.as_u16();
    match code {
        429 => Failure::RateLimited(wait),
        401 => Failure::KeyRefused,
        // Creators report that the endpoint takes no key a group owns, and says so in
        // these words: it is the key that is refused and not the asset.
        _ if lower.contains("community api key") => Failure::KeyRefused,
        // The key is known and lacks the scope: every asset would be refused alike.
        _ if lower.contains("scope not authorized") || lower.contains("insufficient_scope") => {
            Failure::MissingScope
        }
        408 | 500..=599 => Failure::Network(format!("the service answered {status}")),
        _ if lower.contains("moderat") || lower.contains("archiv") => Failure::Moderated,
        403 => Failure::NotPermitted(None),
        // The service also says this of an asset with a good status.
        _ if lower.contains("not authorized to access") => Failure::NotPermitted(None),
        404 => Failure::NotFound,
        _ if said.is_empty() => Failure::Refused(format!("the service answered {status}")),
        _ => Failure::Refused(format!("{said} ({code})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_without_the_scope_is_told_apart_from_an_asset_that_is_not_permitted() {
        // The service's own words, as it answered a key with no such scope.
        let said = "Scope not authorized.";
        assert_eq!(
            failure(StatusCode::FORBIDDEN, None, said),
            Failure::MissingScope
        );
        assert_eq!(
            failure(StatusCode::FORBIDDEN, None, "User is not authorized"),
            Failure::NotPermitted(None)
        );
    }
}
