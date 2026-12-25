//! The utility services: `HttpService`, `ContentProvider`, `Debris`,
//! `EncodingService`, `SerializationService` and `ReflectionService`, and the text
//! services, over what the host hands in at startup.
//!
//! The design is in `.claude/docs/design/web-services.md`.

mod content;
mod debris;
mod encoding;
mod http;
mod reflection;
pub(crate) mod secret;
mod serialization;
mod text;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::Lua;
use placewright_roles::{RequestId, TextFilter, Web, WebAnswer, WebError, WebSecret};

use crate::runtime::services::ServiceMethod;
use crate::runtime::Shared;

pub(crate) const METHODS: [&[ServiceMethod]; 7] = [
    http::METHODS,
    content::METHODS,
    debris::METHODS,
    encoding::METHODS,
    reflection::METHODS,
    serialization::METHODS,
    text::METHODS,
];

/// The signals of the services here, by class.
pub(crate) const SIGNALS: (&str, &[&str]) = content::SIGNALS;

pub(crate) use content::{fed, fetched, queue, take_wanted};
pub(crate) use text::ask as ask_filter;

/// What a game server's scripts may reach outside the game, handed to its runtime at
/// startup. Each part is this server's own.
#[derive(Default)]
pub struct Outside {
    /// Makes the requests of `HttpService`. Without it they are refused.
    pub web: Option<Box<dyn Web>>,
    /// What `HttpService:GetSecret` gives.
    pub secrets: Vec<WebSecret>,
    /// Says how a text a player wrote may be shown. Without it every text is shown as it
    /// is.
    pub filter: Option<Box<dyn TextFilter>>,
}

/// What is to happen with the answer to a request.
pub(crate) type Then<R> = Box<dyn FnOnce(&Rc<Shared>, &Lua, R)>;

type WebResult = Result<WebAnswer, WebError>;

/// The services' state in one runtime.
#[derive(Default)]
pub(crate) struct ServiceState {
    outside: RefCell<Outside>,
    requests: RefCell<HashMap<RequestId, Then<WebResult>>>,
    filtering: RefCell<HashMap<RequestId, Then<Result<String, String>>>>,
    text: text::TextState,
    http: http::HttpState,
    content: content::ContentState,
    pub(crate) debris: debris::DebrisState,
}

impl ServiceState {
    pub(crate) fn set(&self, outside: Outside) {
        *self.outside.borrow_mut() = outside;
    }
}

/// Hands each answer that has come to what waits for it. The runtime calls this at the
/// start of each step.
pub(crate) fn poll(shared: &Rc<Shared>, lua: &Lua) {
    let state = &shared.services;
    // Taken whole before anything that may ask more runs.
    let answers = match &mut state.outside.borrow_mut().web {
        Some(web) => web.poll(),
        None => Vec::new(),
    };
    let filtered = match &mut state.outside.borrow_mut().filter {
        Some(filter) => filter.poll(),
        None => Vec::new(),
    };
    content::step(shared, lua);
    text::step(shared, lua);
    for (id, answer) in filtered {
        let then = state.filtering.borrow_mut().remove(&id);
        if let Some(then) = then {
            then(shared, lua, answer);
        }
    }
    for (id, answer) in answers {
        let then = state.requests.borrow_mut().remove(&id);
        if let Some(then) = then {
            then(shared, lua, answer);
        }
    }
}
