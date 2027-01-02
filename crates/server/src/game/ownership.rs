//! Who simulates each loose part: the server, or the client of a player near it, so that
//! what a player walks into moves at once for that player.
//!
//! It is decided for whole mechanisms, a few times a second and at once after a script
//! asks for something. Every number here is **Proposed**: Roblox documents that the
//! choice goes by nearness and not how near.

use std::collections::{BTreeSet, HashMap, HashSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::mechanism::{self, Mechanism};
use placewright_core::ownership::{Ownership, Wish};
use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId};
use placewright_replication::{OwnedBody, PartLimits, PartReport};

use super::server::GameServer;
use crate::simulation::World;

/// How often the owners are decided, in seconds.
const EVERY: f64 = 0.2;

/// A mechanism goes to the nearest player within this many studs, and stays with its
/// owner until that one is further than `STAYS`, or another is nearer by `NEARER`.
const REACH: f32 = 40.0;
const STAYS: f32 = 50.0;
const NEARER: f32 = 10.0;

/// The most mechanisms one player is given for being near.
const MOST_NEAR: usize = 128;

/// A mechanism a client simulates.
struct Given {
    player: InstanceId,
    group: u32,
}

/// The mechanisms the clients of a game server simulate.
pub(super) struct Owners {
    world: World,
    /// Each by its bodies.
    given: HashMap<Vec<OwnedBody>, Given>,
    groups: u32,
    decided: Option<f64>,
    limits: PartLimits,
}

impl Owners {
    pub(super) fn new(world: World) -> Owners {
        Owners {
            world,
            given: HashMap::new(),
            groups: 0,
            decided: None,
            limits: PartLimits::default(),
        }
    }
}

impl Owners {
    /// The physics world whose parts they own.
    pub(super) fn world(&self) -> &World {
        &self.world
    }
}

/// A player who may own parts.
struct Near {
    player: InstanceId,
    /// Which client is the player's.
    index: usize,
    /// Where the living character is.
    at: Option<[f32; 3]>,
    has: usize,
}

/// What a part is of: a player's character, or one that is no player's.
enum Body {
    Loose,
    Of(InstanceId),
    Npc(Npc),
}

/// A character that is no player's.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Npc {
    character: InstanceId,
    humanoid: InstanceId,
}

impl Npc {
    /// Its root part, if it lives and that is among `parts`: these are then the
    /// character's own body, which a client can be given.
    fn root_in(self, model: &DataModel, parts: &[InstanceId]) -> Option<InstanceId> {
        let root = model.find_first_child(self.character, ROOT_PART_NAME);
        let alive = humanoid::state(model, self.humanoid) != HumanoidState::Dead;
        root.ok()?.filter(|root| alive && parts.contains(root))
    }
}

fn body_of(
    model: &DataModel,
    characters: &HashMap<InstanceId, InstanceId>,
    part: InstanceId,
) -> Body {
    let mut at = part;
    while let Ok(Some(parent)) = model.parent(at) {
        if let Some(player) = characters.get(&parent) {
            return Body::Of(*player);
        }
        let humanoid = model.find_first_child_of_class(parent, HUMANOID);
        if let Ok(Some(humanoid)) = humanoid {
            let character = parent;
            return Body::Npc(Npc {
                character,
                humanoid,
            });
        }
        at = parent;
    }
    Body::Loose
}

fn distance(model: &DataModel, bodies: &[OwnedBody], from: [f32; 3]) -> f32 {
    bodies
        .iter()
        .filter_map(|body| model.read(*body.parts.first()?).cframe("CFrame"))
        .map(|at| length([0, 1, 2].map(|axis| at.position[axis] - from[axis])))
        .fold(f32::INFINITY, f32::min)
}

/// The player nearest a mechanism, if one is near enough and has room for it.
fn nearest(
    model: &DataModel,
    bodies: &[OwnedBody],
    now: Option<InstanceId>,
    players: &[Near],
) -> Option<InstanceId> {
    let reach = |near: &Near| {
        let far = distance(model, bodies, near.at?);
        let limit = if Some(near.player) == now {
            STAYS
        } else {
            REACH
        };
        (far <= limit && near.has < MOST_NEAR).then_some((near.player, far))
    };
    let near: Vec<(InstanceId, f32)> = players.iter().filter_map(reach).collect();
    let best = near.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
    let kept = near.iter().find(|(player, _)| Some(*player) == now);
    match kept {
        Some(kept) if kept.1 <= best.1 + NEARER => Some(kept.0),
        _ => Some(best.0),
    }
}

impl GameServer {
    /// Takes a client's word for where the bodies it simulates are.
    pub(super) fn parts_arrived(&mut self, index: usize, sequence: u32, parts: &[PartReport]) {
        // A script may have anchored one since.
        self.stop_anchored();
        let now = self.runtime.time();
        let mut model = self.runtime.model().borrow_mut();
        for report in parts {
            if let Some(part) = self.replicator.instance(report.part) {
                let limits = &self.owners.limits;
                let view = &mut self.clients[index].view;
                let moved = view.accept_part(&mut model, part, report, sequence, limits, now);
                if let Some(humanoid) = moved {
                    self.followers.moved(&mut model, humanoid, report.linear);
                }
            }
        }
    }

    /// Decides anew who simulates what, if it is time to: before the steps, whose physics
    /// leaves what clients simulate where they say it is.
    pub(super) fn decide_owners(&mut self) {
        self.stop_anchored();
        let now = self.runtime.time();
        let model = self.runtime.model().borrow();
        let Some(ownership) = Ownership::of(&model) else {
            return;
        };
        let due = self.owners.decided.is_none_or(|at| now - at >= EVERY);
        if !ownership.take_asked() && !due {
            return;
        }
        self.owners.decided = Some(now);

        let mut characters = HashMap::new();
        let mut players = Vec::new();
        let mut drivers = HashSet::new();
        for (index, client) in self.clients.iter().enumerate() {
            // One that has not been told of the place yet simulates nothing.
            let Some(player) = client.here().filter(|player| client.view.knows(*player)) else {
                continue;
            };
            let character = model.read(player).instance("Character");
            let root = character.and_then(|character| {
                characters.insert(character, player);
                let humanoid = model
                    .find_first_child_of_class(character, HUMANOID)
                    .ok()??;
                let seat = humanoid::seat_of(&model, humanoid);
                if seat.is_some_and(|seat| model.read(seat).is("VehicleSeat")) {
                    drivers.insert(player);
                }
                let alive = humanoid::state(&model, humanoid) != HumanoidState::Dead;
                let root = model.find_first_child(character, ROOT_PART_NAME);
                alive.then_some(root.ok()??)
            });
            let at = root.and_then(|root| model.read(root).cframe("CFrame"));
            players.push(Near {
                player,
                index,
                at: at.map(|at| at.position),
                has: 0,
            });
        }

        let mut before = std::mem::take(&mut self.owners.given);
        let mut owners = HashMap::new();
        let mut held = HashSet::new();
        let mut simulated = BTreeSet::new();
        let mut led = HashSet::new();
        let mut fresh = Vec::new();
        let Some(mechanisms) = mechanism::kept(&model) else {
            return;
        };
        for Mechanism {
            assemblies,
            anchored,
        } in mechanisms.borrow().iter()
        {
            if *anchored {
                let loose = |part: &&InstanceId| !model.read(**part).flag("Anchored", false);
                held.extend(assemblies.iter().flatten().filter(loose));
                continue;
            }
            // What is one body with a character goes where that goes, and is no body here.
            let mut of: Option<InstanceId> = None;
            let mut servers = false;
            let mut bodies = Vec::new();
            let mut npcs = Vec::new();
            for parts in assemblies {
                let mut players_own = None;
                let mut npc: Option<Npc> = None;
                for part in parts {
                    match body_of(&model, &characters, *part) {
                        Body::Loose => {}
                        Body::Of(player) => players_own = Some(player),
                        Body::Npc(found) => {
                            // Two that are one body are nobody's to walk.
                            servers |= npc.is_some_and(|npc| npc != found);
                            npc = Some(found);
                        }
                    }
                }
                if let Some(player) = players_own {
                    servers |= npc.is_some();
                    // Of more than one who sit in it, whoever drives has it.
                    if of.is_none_or(|of| !drivers.contains(&of) && drivers.contains(&player)) {
                        of = Some(player);
                    }
                    owners.extend(parts.iter().map(|part| (*part, player)));
                    continue;
                }
                let character = npc.and_then(|npc| {
                    let root = npc.root_in(&model, parts);
                    servers |= root.is_none();
                    npcs.push(npc);
                    Some((npc.humanoid, root?))
                });
                bodies.push(OwnedBody {
                    parts: parts.clone(),
                    character,
                });
            }
            if servers || bodies.is_empty() {
                continue;
            }
            let parts = || bodies.iter().flat_map(|body| &body.parts);
            let now_with = parts().next().and_then(|part| ownership.owner(*part));
            let wish = ownership.wish(parts());
            let owner = match (of, wish) {
                (Some(player), _) => Some(player),
                (None, Wish::Player(player)) => Some(player),
                (None, Wish::Server) => None,
                (None, Wish::Auto) => nearest(&model, &bodies, now_with, &players),
            };
            let Some(near) = players.iter_mut().find(|near| Some(near.player) == owner) else {
                continue;
            };
            let view = &self.clients[near.index].view;
            let humanoids = npcs.iter().map(|npc| &npc.humanoid);
            if !parts().chain(humanoids).all(|id| view.knows(*id)) {
                continue;
            }
            near.has += 1;
            owners.extend(parts().map(|part| (*part, near.player)));
            // The parts of a character are no bodies of the world's own.
            let of_world = bodies.iter().filter(|body| body.character.is_none());
            simulated.extend(of_world.flat_map(|body| &body.parts));
            led.extend(npcs.iter().map(|npc| npc.character));
            match before.remove(&bodies) {
                Some(given) if given.player == near.player => {
                    self.owners.given.insert(bodies, given);
                }
                other => {
                    if let Some(given) = other {
                        before.insert(bodies.clone(), given);
                    }
                    fresh.push((bodies, near.player, near.index));
                }
            }
        }

        // Given before it is taken, so a client that keeps a part in another group is not
        // told where the part is.
        for (bodies, player, index) in fresh {
            self.owners.groups = self.owners.groups.wrapping_add(1);
            let group = self.owners.groups;
            self.clients[index].view.own(&model, group, &bodies, now);
            self.owners.given.insert(bodies, Given { player, group });
        }
        for given in before.into_values() {
            let client = self.clients.iter_mut();
            if let Some(client) = client.into_iter().find(|c| c.here() == Some(given.player)) {
                client.view.disown(given.group);
            }
        }
        ownership.give(led);
        ownership.settle(owners, held, |part| {
            model.is_destroyed(part) == Ok(false) && !model.read(part).flag("Anchored", false)
        });
        self.owners.world.borrow_mut().follow_only(simulated);
    }

    /// Has what the server anchored lose the speed a client gave it.
    fn stop_anchored(&mut self) {
        let mut model = self.runtime.model().borrow_mut();
        for client in &mut self.clients {
            client.view.stop_anchored(&mut model);
        }
    }

    /// Looks for what the server did to parts its clients simulate, after its steps.
    pub(super) fn check_owners(&mut self) {
        self.stop_anchored();
        let now = self.runtime.time();
        let model = self.runtime.model().borrow();
        for client in &mut self.clients {
            client.view.check_owned(&model, now);
        }
    }
}
