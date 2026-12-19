//! The browser client's way to its coordinator: the coordinator's API asked through
//! the page's `fetch`, logged in as the guest the page's key is.
//!
//! An ask returns at once and its answer is polled for, as the native client's is, so
//! no frame waits on the network. The two exchanges of a join, the challenge and then
//! the join with its proof, are `POST`s of the login's wire frames to `/v1/join`.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use placewright_login::GuestKey;
use placewright_roles::{CoordinatorLink, GameId, Joined, PlaceId, ServerId, UserId};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// The coordinator's join path, as `placewright_http::api::JOIN` names it.
const JOIN: &str = "/v1/join";

/// A coordinator reached through the page's `fetch`.
pub struct FetchCoordinator {
    /// The coordinator's address with no `/` at the end, or empty for the page's own
    /// origin.
    base: String,
    key: Rc<GuestKey>,
    answers: Rc<RefCell<VecDeque<Joined>>>,
    /// Whether the coordinator has answered the first exchange of the join under way.
    reached: Rc<Cell<bool>>,
}

impl FetchCoordinator {
    /// A link to the coordinator at `base`, `https://host:port`, or the empty string
    /// for the one that served the page.
    pub fn new(base: &str, key: GuestKey) -> FetchCoordinator {
        FetchCoordinator {
            base: base.trim_end_matches('/').to_owned(),
            key: Rc::new(key),
            answers: Rc::default(),
            reached: Rc::default(),
        }
    }

    /// Whether the coordinator has answered the join's first exchange, the challenge:
    /// it can be reached, and what is left is its answer to the join itself.
    pub fn reached(&self) -> bool {
        self.reached.get()
    }

    /// The coordinator's address, or the page's own origin.
    pub fn address(&self) -> String {
        if self.base.is_empty() {
            web_sys::window()
                .and_then(|window| window.location().origin().ok())
                .unwrap_or_default()
        } else {
            self.base.clone()
        }
    }
}

impl CoordinatorLink for FetchCoordinator {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        let url = format!("{}{JOIN}", self.base);
        let key = Rc::clone(&self.key);
        let answers = Rc::clone(&self.answers);
        let reached = Rc::clone(&self.reached);
        reached.set(false);
        wasm_bindgen_futures::spawn_local(async move {
            let joined = join(&url, &key, game, place, &reached).await;
            answers.borrow_mut().push_back(joined);
        });
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.answers.borrow_mut().pop_front()
    }

    /// The game server tells the coordinator of the leave itself: a client has
    /// nothing to wait for.
    fn poll_left(&mut self, _: GameId, _: ServerId, _: UserId) -> bool {
        true
    }
}

/// Logs in and asks to join: a challenge, then the join with the proof. An error is
/// words for the player.
async fn join(
    url: &str,
    key: &GuestKey,
    game: GameId,
    place: PlaceId,
    reached: &Cell<bool>,
) -> Joined {
    let unreachable = |why: String| placewright_client::limits::cannot_reach(&why);
    let answer = exchange(url, &placewright_login::challenge_request(game))
        .await
        .map_err(unreachable)?;
    reached.set(true);
    let challenge = placewright_login::read_challenge(&answer)?;
    let request = placewright_login::join_request(key, game, place, &challenge);
    let answer = exchange(url, &request).await.map_err(unreachable)?;
    placewright_login::read_joined(&answer)
}

/// Sends a frame to the coordinator and returns the frame it answers with.
async fn exchange(url: &str, request: &[u8]) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    let body = js_sys::Uint8Array::from(request);
    init.set_body(&body);
    let headers = web_sys::Headers::new().map_err(words)?;
    headers
        .set("Content-Type", "application/octet-stream")
        .map_err(words)?;
    init.set_headers(&headers);
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str_and_init(url, &init))
        .await
        .map_err(words)?
        .dyn_into()
        .map_err(words)?;
    let status = response.status();
    if status != 200 {
        return Err(format!(
            "the coordinator at {url} answered with status {status}"
        ));
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(words)?)
        .await
        .map_err(words)?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// A JavaScript error's message.
fn words(error: JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => format!("{error:?}"),
    }
}

/// Waits `milliseconds` on the page's timer.
pub async fn sleep(milliseconds: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(promise).await;
}
