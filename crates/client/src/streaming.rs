//! A place that streams, on the client: what it is told of how far round it has the place,
//! standing still where it has not, and letting go of what went out.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::streaming::{Distant, DistantPart, StreamRequests};
use placewright_core::value::{UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{Area, NetId, ToServer};
use placewright_transport::{Channel, MessageConnection};

use crate::Client;

/// The numbers of `Enum.StreamingIntegrityMode` that pause. `Default` pauses nothing, as
/// `Disabled` does. **Proposed.**
const MINIMUM_RADIUS_PAUSE: u32 = 2;
const PAUSE_OUTSIDE_LOADED_AREA: u32 = 3;

/// How far beyond what the client was last told it has it may be before the game stands
/// still, in studs: the server tells it a few times a second, and it goes on meanwhile.
/// **Proposed.**
const SLACK: f32 = 16.0;

/// How long after it went out an instance no script has anything to do with is let go of,
/// in seconds, and how often that is looked at. **Proposed.**
const LET_GO_AFTER: f64 = 10.0;
const LOOK_EVERY: f64 = 1.0;

/// How often a client that stays short of memory says so again, in seconds: each time the
/// server takes more from it. **Proposed.**
const SAY_LOW_EVERY: f64 = 5.0;

/// What of the client's simulation stands still.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    /// All of it.
    pub(crate) all: Rc<Cell<bool>>,
    /// The client's own character.
    pub(crate) own: Rc<Cell<bool>>,
}

/// What a client knows of a place that streams to it.
#[derive(Default)]
pub(crate) struct Streamed {
    pub(crate) held: Held,
    areas: Option<Vec<Area>>,
    /// Whether the persistent models came before the client knew its player.
    persistent: bool,
    /// What scripts asked for, by the number the server answers with.
    asked: Vec<(u32, Rc<Cell<bool>>)>,
    number: u32,
    said_paused: bool,
    /// Whether the player is shown that the game stands still.
    shown: bool,
    said_low: Option<f64>,
    /// What went out and when.
    out: Vec<(InstanceId, f64)>,
    looked: f64,
    /// What stands for each model that shows from afar, and whether what is drawn of it may
    /// differ from what was.
    distant: BTreeMap<NetId, Vec<(NetId, DistantPart)>>,
    drawn: usize,
    pub(crate) changed: bool,
}

fn apart(one: [f32; 3], two: [f32; 3]) -> f32 {
    let by = [0, 1, 2].map(|axis| one[axis] - two[axis]);
    by.iter().map(|by| by * by).sum::<f32>().sqrt()
}

impl Streamed {
    pub(crate) fn told(&mut self, areas: Vec<Area>) {
        self.areas = Some(areas);
        self.changed = true;
    }

    /// What stands for a model where the client does not have it.
    pub(crate) fn stand_in(&mut self, model: NetId, parts: Vec<(NetId, DistantPart)>) {
        if parts.is_empty() {
            self.distant.remove(&model);
        } else {
            self.distant.insert(model, parts);
        }
        self.changed = true;
    }

    pub(crate) fn answered(&mut self, number: u32) {
        self.asked.retain(|(asked, done)| {
            if *asked == number {
                done.set(true);
            }
            *asked != number
        });
    }

    /// Whether everything as near as `radius` to a point has come.
    fn has(&self, at: [f32; 3], radius: f32) -> bool {
        self.areas.as_ref().is_none_or(|areas| {
            let mut areas = areas.iter();
            areas.any(|area| apart(area.centre, at) + radius <= area.radius + SLACK)
        })
    }

    /// Whether all of the simulation is to stand still, and whether the player's character
    /// is.
    fn pauses(&self, model: &DataModel, player: InstanceId) -> (bool, bool) {
        let Some(workspace) = model.service("Workspace") else {
            return (false, false);
        };
        let place = model.read(workspace);
        if self.areas.is_none() || !place.flag("StreamingEnabled", false) {
            return (false, false);
        }
        let character = model.read(player).instance_of("Character", "Model");
        let character =
            character.filter(|id| model.parent(*id).is_ok_and(|parent| parent.is_some()));
        let mode = match place.value("StreamingIntegrityMode") {
            Some(Value::Enum(item)) => item.value,
            _ => 0,
        };
        match mode {
            MINIMUM_RADIUS_PAUSE => {
                let focus = model
                    .read(player)
                    .instance_of("ReplicationFocus", "BasePart");
                let root = || {
                    let name = placewright_core::humanoid::ROOT_PART_NAME;
                    model.find_first_child(character?, name).ok()?
                };
                let at = focus.or_else(root);
                let at = at.and_then(|part| model.read(part).cframe("CFrame"));
                let least = place.number("StreamingMinRadius", 64.0);
                (at.is_some_and(|at| !self.has(at.position, least)), false)
            }
            PAUSE_OUTSIDE_LOADED_AREA => {
                let outside = character.is_some_and(|character| {
                    let (middle, size) = placewright_core::model::bounding_box(model, character);
                    (0..8).any(|corner| {
                        let half = |axis: usize| {
                            let half = size[axis] / 2.0;
                            if corner >> axis & 1 == 0 {
                                half
                            } else {
                                -half
                            }
                        };
                        let corner = middle.point_to_world([half(0), half(1), half(2)]);
                        !self.has(corner, 0.0)
                    })
                });
                (false, outside)
            }
            _ => (false, false),
        }
    }
}

impl Client {
    /// The persistent models have come.
    pub(crate) fn persistent_came(&mut self) {
        match self.player {
            Some(player) => self.runtime.persistent_loaded(player),
            None => self.streamed.persistent = true,
        }
    }

    /// The client knows its player, whom the persistent models may have come for before.
    pub(crate) fn known_to_streaming(&mut self, player: InstanceId) {
        if std::mem::take(&mut self.streamed.persistent) {
            self.runtime.persistent_loaded(player);
        }
    }

    /// An instance went out of the tree, with what is under it: nothing moves it any more.
    pub(crate) fn went_out(&mut self, model: &mut DataModel, id: InstanceId) {
        let mut all = model.descendants(id).unwrap_or_default();
        all.push(id);
        for name in all.into_iter().filter_map(|id| self.mirror.name(id)) {
            self.smooth.arrive(model, &self.mirror, name);
            self.remotes.remove(&name);
        }
        self.streamed.out.push((id, self.runtime.time()));
    }

    /// Holds the simulation still where the place has not come yet, as
    /// `Workspace.StreamingIntegrityMode` says, and says so as `Player.GameplayPaused`.
    /// Returns whether that changed.
    pub(crate) fn look_at_streaming(&mut self) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        let (all, own) = self.streamed.pauses(&self.runtime.model().borrow(), player);
        self.streamed.held.all.set(all);
        self.streamed.held.own.set(own);
        let paused = all || own;
        let name = "GameplayPaused";
        let mut model = self.runtime.model().borrow_mut();
        if model.read(player).flag(name, false) == paused {
            return false;
        }
        model
            .set_unchecked(player, name, Value::Bool(paused))
            .is_ok()
    }

    /// Shows the player that the game stands still.
    pub(crate) fn tell_of_pause(&mut self) {
        let shows = self.shows_paused();
        if std::mem::replace(&mut self.streamed.shown, shows) != shows {
            show_notice(&mut self.runtime.model().borrow_mut(), shows);
        }
    }

    /// Whether the player is to be told that the game stands still for want of the place.
    pub fn shows_paused(&self) -> bool {
        let held = &self.streamed.held;
        (held.all.get() || held.own.get()) && self.runtime.tells_of_pauses()
    }

    /// Says that the machine runs short of memory, or no longer does. The server then has
    /// the client give up what is farthest from its player, in a place that streams.
    pub fn set_low_memory(&mut self, low: bool) {
        let now = (self.clock)();
        let said = self.streamed.said_low;
        let due = match (low, said) {
            (true, Some(at)) => now - at >= SAY_LOW_EVERY,
            (true, None) => true,
            (false, said) => said.is_some(),
        };
        if due && self.player.is_some() {
            self.streamed.said_low = low.then_some(now);
            // One that cannot be sent finds the connection closed, which is seen elsewhere.
            let message = ToServer::LowMemory(low);
            let _ = self.connection.send_message(Channel::Reliable, &message);
        }
    }

    /// Tells the server what scripts asked to have streamed, and whether the game stands
    /// still.
    pub(crate) fn send_streaming(&mut self) -> Result<(), String> {
        let Some(player) = self.player else {
            return Ok(());
        };
        let failed = |error| format!("cannot reach the game server: {error}");
        let (asked, paused) = {
            let model = self.runtime.model().borrow();
            let asked = model.attached::<StreamRequests>(player);
            let paused = model.read(player).flag("GameplayPaused", false);
            (asked.map(|asked| asked.take()).unwrap_or_default(), paused)
        };
        for asked in asked {
            self.streamed.number = self.streamed.number.wrapping_add(1);
            let number = self.streamed.number;
            self.streamed.asked.push((number, asked.done));
            let message = ToServer::StreamAround {
                number,
                position: asked.position,
            };
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(failed)?;
        }
        if paused != self.streamed.said_paused {
            self.streamed.said_paused = paused;
            self.connection
                .send_message(Channel::Reliable, &ToServer::Paused(paused))
                .map_err(failed)?;
        }
        Ok(())
    }

    /// Has what stands for a part drawn while the client does not have the part and it is
    /// farther off than where everything has come: one nearer is gone from the place.
    pub(crate) fn show_distant(&mut self) {
        let streamed = &mut self.streamed;
        let any = streamed.drawn > 0 || !streamed.distant.is_empty();
        if !std::mem::take(&mut streamed.changed) || !any {
            return;
        }
        let model = self.runtime.model().borrow();
        let Some(workspace) = model.service("Workspace") else {
            return;
        };
        let streams = model.read(workspace).flag("StreamingEnabled", false);
        let areas = streamed.areas.as_deref().unwrap_or_default();
        let shows = |name: NetId, part: &DistantPart| {
            let at = part.cframe.position;
            let here = self.mirror.instance(name);
            let here = here.is_some_and(|id| model.is_descendant_of(id, workspace) == Ok(true));
            streams
                && !here
                && !areas
                    .iter()
                    .any(|area| apart(area.centre, at) < area.radius)
        };
        let all = streamed.distant.values().flatten();
        let all: Vec<DistantPart> = all
            .filter(|(name, part)| shows(*name, part))
            .map(|(_, part)| *part)
            .collect();
        streamed.drawn = all.len();
        if let Ok(distant) = model.attached::<Distant>(workspace) {
            distant.0.replace(all);
        }
    }

    /// Lets go of what has been out for a while and no script has anything to do with. The
    /// server tells of it anew when it comes back.
    pub(crate) fn let_go(&mut self) {
        let now = self.runtime.time();
        if self.streamed.out.is_empty() || now - self.streamed.looked < LOOK_EVERY {
            return;
        }
        self.streamed.looked = now;
        let (runtime, mirror) = (&self.runtime, &mut self.mirror);
        self.streamed.out.retain(|(id, since)| {
            let all = {
                let model = runtime.model().borrow();
                if model.is_destroyed(*id) != Ok(false) || model.parent(*id) != Ok(None) {
                    return false;
                }
                if now - since < LET_GO_AFTER {
                    return true;
                }
                let mut all = vec![*id];
                all.extend(model.descendants(*id).unwrap_or_default());
                all
            };
            // What a script put under one is there again when it comes back.
            let kept = all.iter().any(|id| mirror.name(*id).is_none());
            if kept || !runtime.is_unused(&all) {
                return true;
            }
            let mut model = runtime.model().borrow_mut();
            let _ = model.destroy(*id);
            // Those under others come after them.
            for id in all.iter().rev() {
                mirror.forget(*id);
                let _ = model.release(*id);
            }
            false
        });
    }
}

const NOTICE: &str = "PauseNotice";

/// Shows or hides the words that the game stands still, which are instances in the
/// client's own `CoreGui`. How they look is ours.
fn show_notice(model: &mut DataModel, shows: bool) -> Option<()> {
    let core = model.service("CoreGui")?;
    if let Some(notice) = model.find_first_child(core, NOTICE).ok()? {
        return model.set(notice, "Enabled", Value::Bool(shows)).ok();
    }
    if !shows {
        return None;
    }
    let number = |n: f64| Value::Number(n);
    let place = |x: (f32, i32), y: (f32, i32)| {
        let [x, y] = [x, y].map(|(scale, offset)| UDim { scale, offset });
        Value::UDim2(UDim2 { x, y })
    };
    let screen = model.create("ScreenGui").ok()?;
    let label = model.create("TextLabel").ok()?;
    let round = model.create("UICorner").ok()?;
    for (id, name, value) in [
        (screen, "Name", Value::string(NOTICE)),
        (screen, "DisplayOrder", Value::Int(100)),
        (screen, "ResetOnSpawn", Value::Bool(false)),
        (label, "Name", Value::string("Words")),
        (label, "Text", Value::string("Gameplay paused")),
        (label, "AnchorPoint", Value::Vector2([0.5, 0.5])),
        (label, "Position", place((0.5, 0), (0.5, 0))),
        (label, "Size", place((0.0, 220), (0.0, 48))),
        (label, "TextSize", number(20.0)),
        (label, "TextColor3", Value::Color3([1.0; 3])),
        (label, "BackgroundColor3", Value::Color3([0.07; 3])),
        (label, "BackgroundTransparency", number(0.2)),
        (label, "BorderSizePixel", Value::Int(0)),
    ] {
        model.set(id, name, value).ok()?;
    }
    model.set_parent(round, Some(label)).ok()?;
    model.set_parent(label, Some(screen)).ok()?;
    model.set_parent(screen, Some(core)).ok()
}
