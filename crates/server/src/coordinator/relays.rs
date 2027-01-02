//! The relays: players whose connection to a game server goes through the coordinator,
//! over a WebSocket on its own port, because QUIC does not get through to them.
//!
//! Every answer to a join or a teleport carries a pass beside the server's address
//! ([`Relays::offer`]). It is random, is good once and for a short while, and is for one
//! user and one game server. The client opens a WebSocket to
//! [`PLAY_PATH`](placewright_transport::address::PLAY_PATH) with it, and the relay
//! reaches that server over QUIC, holding it to the certificate it was started with.
//! So nobody who was not given a seat opens a relay, and nobody names an address: the
//! relay goes only to a server the coordinator knows, by addresses the coordinator
//! chose, which the client is not told.
//!
//! The API's thread carries the relays, and takes no part of the coordinator's thread,
//! which may be busy starting a server.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use placewright_http::agent::{hex, random_bytes};
use placewright_http::cors::Origins;
use placewright_quic::{Dialer, GAVE_WAY};
use placewright_roles::{GameId, ServerAddress, ServerId, UserId};
use placewright_transport::address::{with_relay, PLAY_PATH};
use placewright_transport::close::UNREACHABLE;
use placewright_transport::inbox::LARGEST_FROM_CLIENT;
use placewright_transport::places::{network, Places};
use placewright_websocket::{carry, socket_config, FIRST_MESSAGE};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;
use tokio_tungstenite::WebSocketStream;

use crate::coordinator::face::{forwarded_for, Peer};
use crate::lock;
use crate::quiet::{Few, LeftOut};

/// How long a pass may be used after it was given: a client gives QUIC a second first.
const PASS_LIFE: Duration = Duration::from_secs(30);

/// The most passes outstanding. The oldest is dropped for a new one.
const MOST_PASSES: usize = 10_000;

/// The most relays at once, and the most of one user, who may have one that is closing
/// and one that was given up beside the one they play over. When there are so many, a
/// newcomer is given the place of one over which nobody has joined, by the rule of
/// [`Places`].
const MOST_RELAYS: usize = 1_000;
const MOST_OF_A_USER: usize = 4;

/// How many players who could not be carried to a game server have a line in the log in a
/// minute, for each server. **Proposed:** the lines are all alike but for the reason.
const UNREACHED_LINES: u32 = 5;

/// How long it is remembered that a user's join went through a relay, for the word that
/// the game server has let them in.
const CARRIED_LIFE: Duration = Duration::from_secs(60);

/// Whose seat a relay is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Seat {
    game: GameId,
    server: ServerId,
    user: UserId,
}

struct Offer {
    seat: Seat,
    /// The game server's address, and the hosts the relay may find it at.
    address: String,
    hosts: Vec<String>,
    given: Instant,
}

/// The places relays hold, each told by its channel to give way. One comes from a network,
/// or from nobody knows where: a proxy that does not say.
struct Held {
    of_users: HashMap<UserId, usize>,
    places: Places<Option<IpAddr>, oneshot::Sender<()>>,
}

/// The relays of one coordinator, shared by its thread, which offers them, and the
/// API's, which carries them.
pub struct Relays {
    offers: Mutex<HashMap<String, Offer>>,
    /// When each seat's first message went through, and the number of the relay's place.
    carried: Mutex<HashMap<Seat, (Instant, u64)>>,
    places: Mutex<Held>,
    lines: Mutex<Few<ServerId>>,
    began: Instant,
    origins: Origins,
    dialer: Arc<Dialer>,
}

impl Relays {
    /// Relays that pages served from `origins` may open, beside the coordinator's own.
    pub fn new(origins: Vec<String>) -> Arc<Relays> {
        Relays::of_at_most(MOST_RELAYS, origins)
    }

    fn of_at_most(most: usize, origins: Vec<String>) -> Arc<Relays> {
        Arc::new(Relays {
            offers: Mutex::default(),
            carried: Mutex::default(),
            places: Mutex::new(Held {
                of_users: HashMap::new(),
                places: Places::new(most),
            }),
            lines: Mutex::new(Few::new(UNREACHED_LINES)),
            began: Instant::now(),
            origins: Origins::new(origins),
            dialer: Arc::new(Dialer::default()),
        })
    }

    /// `address`, a game server's, with a pass for `user` to be carried to it by. The
    /// relay looks for the server at each of `hosts`, on the address's own port. The
    /// address alone if a pass cannot be made.
    pub fn offer(
        &self,
        game: GameId,
        server: ServerId,
        user: UserId,
        address: &ServerAddress,
        hosts: &[String],
    ) -> ServerAddress {
        let Ok(pass) = random_bytes(16) else {
            return address.clone();
        };
        let pass = hex(&pass);
        let Some(offered) = with_relay(&address.0, &pass) else {
            return address.clone();
        };
        let now = Instant::now();
        let mut offers = lock(&self.offers);
        offers.retain(|_, offer| now.duration_since(offer.given) < PASS_LIFE);
        if offers.len() >= MOST_PASSES {
            let oldest = offers.iter().min_by_key(|(_, offer)| offer.given);
            if let Some(oldest) = oldest.map(|(pass, _)| pass.clone()) {
                offers.remove(&oldest);
            }
        }
        let offer = Offer {
            seat: Seat { game, server, user },
            address: address.0.clone(),
            hosts: hosts.to_vec(),
            given: now,
        };
        offers.insert(pass, offer);
        ServerAddress(offered)
    }

    /// Whether the join of a user the game server has just let in came through a relay,
    /// which keeps its place from then on.
    pub fn carried(&self, game: GameId, server: ServerId, user: UserId) -> bool {
        let mut carried = lock(&self.carried);
        carried.retain(|_, (at, _)| at.elapsed() < CARRIED_LIFE);
        let relay = carried.remove(&Seat { game, server, user });
        if let Some((_, number)) = relay {
            lock(&self.places).places.settle(number);
        }
        relay.is_some()
    }

    /// Says what was left out of the log of players who could not be carried, every now and
    /// then.
    pub fn tell(&self) {
        let now = self.began.elapsed().as_secs_f64();
        for LeftOut { of, lines } in lock(&self.lines).left_out(now) {
            let server = of.map_or_else(String::new, |server| format!(" {server}"));
            eprintln!(
                "warning: {lines} more players whom game server{server} could not be reached \
                 for were left out here"
            );
        }
    }

    /// How many relays are open or opening.
    pub fn open(&self) -> usize {
        lock(&self.places).places.held()
    }

    /// Takes the offer a pass is for: once, and while it is fresh.
    fn take(&self, pass: &str) -> Option<Offer> {
        let offer = lock(&self.offers).remove(pass)?;
        (offer.given.elapsed() < PASS_LIFE).then_some(offer)
    }

    /// A place among the relays for `user`, who is at `from`, if there is one.
    fn enter(self: &Arc<Self>, user: UserId, from: Option<IpAddr>) -> Option<Place> {
        let mut held = lock(&self.places);
        if held
            .of_users
            .get(&user)
            .is_some_and(|of| *of >= MOST_OF_A_USER)
        {
            return None;
        }
        let (give_way, gives_way) = oneshot::channel();
        let given = held.places.take(from.map(network), give_way)?;
        *held.of_users.entry(user).or_default() += 1;
        if let Some(other) = given.gave_way {
            // An error is one that has just ended.
            let _ = other.send(());
        }
        Some(Place {
            relays: self.clone(),
            user,
            number: given.number,
            gives_way: Some(gives_way),
        })
    }

    /// Whether a page of `origin`, whose request came to `headers`' host, may open a
    /// relay: one the coordinator serves itself, by whatever name, or one it was told of.
    fn allows(&self, origin: &str, headers: &HeaderMap) -> bool {
        let host = origin.split_once("://").map_or("", |(_, host)| host);
        // A page cannot set either header.
        let ours = [header::HOST.as_str(), "x-forwarded-host"]
            .into_iter()
            .filter_map(|name| headers.get(name)?.to_str().ok())
            .any(|to| !host.is_empty() && to.eq_ignore_ascii_case(host));
        ours || self.origins.allows(origin)
    }

    /// The relays' path of the API. `behind_a_proxy` is whether a connection is a proxy's,
    /// not a client's.
    pub(super) fn routes<S>(self: &Arc<Self>, behind_a_proxy: bool) -> Router<S> {
        Router::new()
            .route(&format!("{PLAY_PATH}{{pass}}"), get(play))
            .with_state((Arc::clone(self), behind_a_proxy))
    }
}

/// A relay's place among the others, given back when it is dropped.
struct Place {
    relays: Arc<Relays>,
    user: UserId,
    number: u64,
    gives_way: Option<oneshot::Receiver<()>>,
}

impl Place {
    /// Waits until it has given way to another.
    async fn gave_way(&mut self) {
        if let Some(gives_way) = &mut self.gives_way {
            if gives_way.await.is_ok() {
                self.gives_way = None;
                return;
            }
        }
        std::future::pending().await
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut held = lock(&self.relays.places);
        held.places.leave(self.number);
        if let Some(of_user) = held.of_users.get_mut(&self.user) {
            *of_user -= 1;
            if *of_user == 0 {
                held.of_users.remove(&self.user);
            }
        }
    }
}

fn words(status: StatusCode, text: &str) -> Response {
    (status, format!("{text}\n")).into_response()
}

/// Whether a header is a list that has `word`, whatever its case.
fn has_word(headers: &HeaderMap, name: header::HeaderName, word: &str) -> bool {
    let mut lists = headers.get_all(name).iter().filter_map(|v| v.to_str().ok());
    lists.any(|list| {
        list.split(',')
            .any(|item| item.trim().eq_ignore_ascii_case(word))
    })
}

/// Turns the connection into a WebSocket to the game server its pass is for. The server
/// is reached first, so a socket that opens is one that can be played over.
async fn play(
    State((relays, behind_a_proxy)): State<(Arc<Relays>, bool)>,
    ConnectInfo(Peer(peer)): ConnectInfo<Peer>,
    Path(pass): Path<String>,
    mut request: Request,
) -> Response {
    let headers = request.headers();
    let is_socket = has_word(headers, header::CONNECTION, "upgrade")
        && has_word(headers, header::UPGRADE, "websocket")
        && has_word(headers, header::SEC_WEBSOCKET_VERSION, "13");
    let key = headers.get(header::SEC_WEBSOCKET_KEY).cloned();
    let (true, Some(key)) = (is_socket, key) else {
        return (
            StatusCode::UPGRADE_REQUIRED,
            [(header::UPGRADE, "websocket")],
            "only a WebSocket is served here\n",
        )
            .into_response();
    };
    // A browser says whose page asks; the game's own client says nothing.
    if let Some(origin) = headers.get(header::ORIGIN) {
        let allowed = (origin.to_str()).is_ok_and(|origin| relays.allows(origin, headers));
        if !allowed {
            return words(
                StatusCode::FORBIDDEN,
                "pages from this origin may not play here",
            );
        }
    }
    let from = match behind_a_proxy {
        true => forwarded_for(headers),
        false => Some(peer.ip()),
    };
    let Some(upgrade) = request.extensions_mut().remove::<OnUpgrade>() else {
        return words(StatusCode::BAD_REQUEST, "the connection cannot be upgraded");
    };
    let Some(offer) = relays.take(&pass) else {
        return words(
            StatusCode::FORBIDDEN,
            "the pass was not given, or has been used or has expired",
        );
    };
    let seat = offer.seat;
    let Some(mut place) = relays.enter(seat.user, from) else {
        return words(StatusCode::SERVICE_UNAVAILABLE, "too many are carried here");
    };
    let reached = tokio::select! {
        reached = relays.dialer.dial(&offer.address, &offer.hosts) => reached,
        () = place.gave_way() => return words(StatusCode::SERVICE_UNAVAILABLE, GAVE_WAY),
    };
    let server = match reached {
        Ok(server) => server,
        Err(why) => {
            // The addresses are the host's own business: the log has them, not the player.
            let now = relays.began.elapsed().as_secs_f64();
            if lock(&relays.lines).may(seat.server, now) {
                eprintln!(
                    "warning: game server {} cannot be reached for a player's WebSocket: {}",
                    seat.server, why.reason
                );
            }
            return words(
                StatusCode::BAD_GATEWAY,
                "the game server cannot be reached from here",
            );
        }
    };
    let accept = derive_accept_key(key.as_bytes());
    tokio::spawn(async move {
        let connection = tokio::select! {
            connection = upgrade => connection,
            () = place.gave_way() => return,
        };
        let Ok(connection) = connection else {
            return;
        };
        let config = Some(socket_config());
        let io = TokioIo::new(connection);
        let socket = WebSocketStream::from_raw_socket(io, Role::Server, config).await;
        let (relays, number) = (Arc::clone(&place.relays), place.number);
        let joined = move || {
            lock(&relays.carried).insert(seat, (Instant::now(), number));
        };
        let close = server.closer();
        let carried = carry(socket, server, FIRST_MESSAGE, LARGEST_FROM_CLIENT, joined);
        tokio::pin!(carried);
        tokio::select! {
            () = &mut carried => {}
            () = place.gave_way() => {
                // The client is told as it would be by the game server.
                close(UNREACHABLE, GAVE_WAY);
                carried.await;
            }
        }
        drop(place);
    });
    let accept = HeaderValue::from_str(&accept).expect("base64 is a header's value");
    (
        StatusCode::SWITCHING_PROTOCOLS,
        [
            (header::CONNECTION, HeaderValue::from_static("Upgrade")),
            (header::UPGRADE, HeaderValue::from_static("websocket")),
            (header::SEC_WEBSOCKET_ACCEPT, accept),
        ],
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: GameId = GameId(1);
    const SERVER: ServerId = ServerId(2);

    fn address() -> ServerAddress {
        ServerAddress(format!(
            "quic://play.example:50001/sha256:{}",
            "ab".repeat(32)
        ))
    }

    fn pass_of(given: &ServerAddress) -> String {
        let (direct, pass) = placewright_transport::address::split_relay(&given.0);
        assert_eq!(direct, address().0);
        pass.unwrap().to_owned()
    }

    #[test]
    fn a_pass_is_good_once_and_names_where_the_coordinator_chose() {
        let relays = Relays::new(Vec::new());
        let hosts = ["127.0.0.1".to_owned()];
        let given = relays.offer(GAME, SERVER, UserId(3), &address(), &hosts);
        let pass = pass_of(&given);
        assert_eq!(pass.len(), 32);
        assert!(relays.take("0123").is_none());
        let offer = relays.take(&pass).unwrap();
        let (server, user) = (offer.seat.server, offer.seat.user);
        assert_eq!((server, user), (SERVER, UserId(3)));
        assert_eq!((offer.address, offer.hosts), (address().0, hosts.to_vec()));
        assert!(relays.take(&pass).is_none());
        // What a player is told has nothing of where the relay looks.
        assert!(!given.0.contains("127.0.0.1"));
        let another = relays.offer(GAME, SERVER, UserId(3), &address(), &hosts);
        assert_ne!(pass_of(&another), pass);
        // An address that is not QUIC's has no relay.
        let local = ServerAddress("local:1".to_owned());
        assert_eq!(relays.offer(GAME, SERVER, UserId(3), &local, &hosts), local);
    }

    #[test]
    fn a_pass_expires() {
        let relays = Relays::new(Vec::new());
        let pass = pass_of(&relays.offer(GAME, SERVER, UserId(3), &address(), &[]));
        let old = Instant::now().checked_sub(PASS_LIFE).unwrap();
        lock(&relays.offers).get_mut(&pass).unwrap().given = old;
        assert!(relays.take(&pass).is_none());
    }

    #[test]
    fn a_user_has_only_so_many_relays() {
        let relays = Relays::new(Vec::new());
        let mut places: Vec<Place> = (0..MOST_OF_A_USER)
            .map(|_| relays.enter(UserId(1), None).unwrap())
            .collect();
        assert!(relays.enter(UserId(1), None).is_none());
        assert!(relays.enter(UserId(2), None).is_some());
        places.pop();
        assert!(relays.enter(UserId(1), None).is_some());
        drop(places);
        assert_eq!(relays.open(), 0);
        assert!(lock(&relays.places).of_users.is_empty());
    }

    #[test]
    fn whoever_takes_every_relay_keeps_nobody_out() {
        let relays = Relays::of_at_most(8, Vec::new());
        let greedy = Some("2001:db8::1".parse().unwrap());
        // One of the greedy one's has joined, and keeps its place.
        let player = relays.enter(UserId(1), greedy).unwrap();
        let seat = |user| Seat {
            game: GAME,
            server: SERVER,
            user,
        };
        let sent = (Instant::now(), player.number);
        lock(&relays.carried).insert(seat(UserId(1)), sent);
        assert!(relays.carried(GAME, SERVER, UserId(1)));
        let mut waiting: Vec<Place> = (2..9)
            .map(|user| relays.enter(UserId(user), greedy).unwrap())
            .collect();
        assert_eq!(relays.open(), 8);
        // Others come, each from an address of their own or all from one.
        let gone = |place: &mut Place| place.gives_way.as_mut().unwrap().try_recv().is_ok();
        let mut came: Vec<Place> = (10..13)
            .map(|user| {
                let from = Some("192.0.2.7".parse().unwrap());
                relays.enter(UserId(user), from).unwrap()
            })
            .collect();
        assert_eq!(relays.open(), 8);
        let gave_way: Vec<bool> = waiting.iter_mut().map(gone).collect();
        assert_eq!(gave_way, [true, true, true, false, false, false, false]);
        assert!(!came.iter_mut().any(gone));
        drop((player, waiting, came));
        assert_eq!(relays.open(), 0);
        assert!(lock(&relays.places).of_users.is_empty());
    }

    #[test]
    fn only_pages_of_ours_and_those_told_of_may_open_one() {
        let relays = Relays::new(vec!["https://store.example".to_owned()]);
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("Play.example:8443"));
        assert!(relays.allows("https://play.example:8443", &headers));
        assert!(relays.allows("https://store.example", &headers));
        for other in ["https://play.example", "https://evil.example", "null", ""] {
            assert!(!relays.allows(other, &headers), "{other}");
        }
        // A proxy that asks by another name says which name it was asked by.
        headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:80"));
        headers.insert("x-forwarded-host", HeaderValue::from_static("play.example"));
        assert!(relays.allows("https://play.example", &headers));
    }
}
