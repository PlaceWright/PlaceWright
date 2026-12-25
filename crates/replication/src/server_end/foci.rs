//! The points a client is streamed around: its player's focus, the further foci scripts
//! gave it, the places asked for, and those it is likely to be at soon.

use std::cell::Cell;
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::streaming::{ReplicationFoci, StreamRequest};
use placewright_core::{DataModel, InstanceId};

use crate::messages::terrain::Streaming;

/// How long, in seconds, a place a script asked for stays streamed once it is there, as
/// Studio keeps one.
pub const REQUEST_KEPT: f64 = 5.0;

/// How long, in seconds, a place asked for is waited for that does not get there.
/// **Proposed.**
const REQUEST_WAITS: f64 = 60.0;

/// The most places asked for at once of one client: the oldest gives way. **Proposed.**
const MOST_REQUESTS: usize = 32;

/// How long, in seconds, a place is streamed that the player is thought likely to be at
/// soon, and how many of the spawns are. **Proposed.**
const PREDICTED_KEPT: f64 = 10.0;
const MOST_SPAWNS: usize = 4;

/// How far, in studs, a focus goes between two turns when it was put elsewhere rather than
/// walked there. **Proposed.**
const PUT_ELSEWHERE: f32 = 100.0;

/// A point streamed around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Focus {
    pub(crate) at: [f32; 3],
    /// How much farther things count as from it: 1, or more where only what is very near
    /// is wanted.
    pub(crate) scale: f32,
}

impl Focus {
    fn new(at: [f32; 3]) -> Focus {
        Focus { at, scale: 1.0 }
    }
}

/// Who waits for a place to be there.
#[derive(Clone, Debug)]
enum Waits {
    Nobody,
    /// A script here.
    Here(Rc<Cell<bool>>),
    /// The client, by its own number for the question.
    Client(u32),
}

#[derive(Clone, Debug)]
struct Request {
    focus: Focus,
    until: f64,
    waits: Waits,
}

/// The points one client is streamed around.
#[derive(Debug, Default)]
pub(crate) struct Foci {
    /// The server's clock at this turn.
    now: f64,
    /// Where the player's own focus last was, kept while it has none.
    own: Option<[f32; 3]>,
    requests: Vec<Request>,
    /// Whether the player's character was dead when last looked at.
    dead: bool,
}

/// Where a focus instance is: a part's position, or a model's primary part's, or
/// for a character with none, its root part's.
fn position(model: &DataModel, id: InstanceId) -> Option<[f32; 3]> {
    let place = |id| Some(model.read(id).cframe("CFrame")?.position);
    if let Some(position) = place(id) {
        return Some(position);
    }
    let primary = model.read(id).instance("PrimaryPart");
    let part = primary
        .filter(|part| model.contains(*part))
        .or_else(|| model.find_first_child(id, ROOT_PART_NAME).ok().flatten());
    place(part?)
}

/// The focus of a player: its `ReplicationFocus` if that is set, else its
/// character.
fn player_focus(model: &DataModel, player: InstanceId) -> Option<[f32; 3]> {
    let named = |name: &str| {
        let named = model.read(player).instance(name);
        named.filter(|id| model.contains(*id))
    };
    let focus = named("ReplicationFocus").or_else(|| named("Character"))?;
    position(model, focus).filter(|at| at.iter().all(|axis| axis.is_finite()))
}

impl Foci {
    /// The points now, the player's own first. That is kept from before if it has none now.
    pub(crate) fn all(&mut self, model: &DataModel, player: Option<InstanceId>) -> Vec<Focus> {
        if let Some(focus) = player.and_then(|player| player_focus(model, player)) {
            self.own = Some(focus);
        }
        let mut foci: Vec<Focus> = self.own.into_iter().map(Focus::new).collect();
        let more = player.and_then(|player| model.attached::<ReplicationFoci>(player).ok());
        for part in more.map(|more| more.all()).unwrap_or_default() {
            foci.extend(
                Some(part)
                    .filter(|part| model.is_destroyed(*part) == Ok(false))
                    .and_then(|part| position(model, part))
                    .map(Focus::new),
            );
        }
        foci.extend(self.requests.iter().map(|request| request.focus));
        foci
    }

    /// Goes on to the server's clock `now`: forgets the places whose time is over and, where
    /// the place has it so, adds those the player may be at next.
    pub(crate) fn step(
        &mut self,
        model: &DataModel,
        player: Option<InstanceId>,
        streaming: &Streaming,
        now: f64,
    ) {
        self.now = now;
        self.requests.retain(|request| {
            let kept = request.until > now;
            if let (false, Waits::Here(done)) = (kept, &request.waits) {
                done.set(true);
            }
            kept
        });
        let Some(player) = player.filter(|_| streaming.predicts) else {
            return;
        };
        let own = player_focus(model, player);
        if let (Some(own), Some(before)) = (own, self.own) {
            let went =
                placewright_core::value::vector::length([0, 1, 2].map(|a| own[a] - before[a]));
            if went > PUT_ELSEWHERE {
                self.predict(before, streaming);
            }
        }
        let character = model.read(player).instance("Character");
        let humanoid = character
            .and_then(|character| model.find_first_child_of_class(character, HUMANOID).ok()?);
        let dead = humanoid.is_some_and(|id| humanoid::state(model, id) == HumanoidState::Dead);
        if dead && !std::mem::replace(&mut self.dead, dead) {
            let spawns = placewright_core::streaming::spawns(model, player);
            for spawn in spawns.into_iter().take(MOST_SPAWNS) {
                if let Some(at) = position(model, spawn) {
                    self.predict(at, streaming);
                }
            }
        }
        self.dead = dead;
    }

    /// Streams what is very near a place for a while, unless it is streamed already.
    fn predict(&mut self, at: [f32; 3], streaming: &Streaming) {
        let scale = streaming.target_radius / streaming.min_radius.max(1.0);
        let near = |focus: &Focus| {
            let by = [0, 1, 2].map(|axis| focus.at[axis] - at[axis]);
            placewright_core::value::vector::length(by) < streaming.min_radius
        };
        if self.requests.iter().any(|request| near(&request.focus)) {
            return;
        }
        self.requests.push(Request {
            focus: Focus { at, scale },
            until: self.now + PREDICTED_KEPT,
            waits: Waits::Nobody,
        });
    }

    fn ask(&mut self, at: [f32; 3], until: f64, waits: Waits) {
        if !at.iter().all(|axis| axis.is_finite()) {
            return;
        }
        if self.requests.len() >= MOST_REQUESTS {
            let oldest = self.requests.remove(0);
            if let Waits::Here(done) = oldest.waits {
                done.set(true);
            }
        }
        self.requests.push(Request {
            focus: Focus::new(at),
            until,
            waits,
        });
    }

    /// A script of the server asked for a place.
    pub(crate) fn request(&mut self, asked: StreamRequest) {
        let until = self.now + REQUEST_WAITS;
        self.ask(asked.position, until, Waits::Here(asked.done));
    }

    /// The client asked for a place, under a number of its own.
    pub(crate) fn request_for_client(&mut self, at: [f32; 3], number: u32) {
        self.ask(at, self.now + REQUEST_WAITS, Waits::Client(number));
    }

    /// The host asked for a place, until a time.
    pub(crate) fn request_until(&mut self, at: [f32; 3], until: f64) {
        self.ask(at, until, Waits::Nobody);
    }

    /// Answers those who wait for a place that is there now, which stays for a while.
    /// Gives the client's numbers of those it asked for.
    pub(crate) fn answer(&mut self, there: impl Fn([f32; 3]) -> bool) -> Vec<u32> {
        let mut numbers = Vec::new();
        for request in &mut self.requests {
            if matches!(request.waits, Waits::Nobody) || !there(request.focus.at) {
                continue;
            }
            match std::mem::replace(&mut request.waits, Waits::Nobody) {
                Waits::Here(done) => done.set(true),
                Waits::Client(number) => numbers.push(number),
                Waits::Nobody => {}
            }
            request.until = self.now + REQUEST_KEPT;
        }
        numbers
    }
}
