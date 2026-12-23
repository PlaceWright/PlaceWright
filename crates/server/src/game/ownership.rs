//! Who simulates each loose part: the server, or the client of a player near it, so that
//! what a player walks into moves at once for that player.
//!
//! It is decided for whole mechanisms, a few times a second and at once after a script
//! asks for something. Every number here is **Proposed**: Roblox documents that the
//! choice goes by nearness and not how near.

use std::collections::{BTreeSet, HashMap, HashSet};

use placewright_core::mechanism::{mechanisms, Mechanism};
use placewright_core::ownership::{Ownership, Wish};
use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId};
use placewright_replication::{PartLimits, PartReport};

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
    /// Each by the parts of its bodies.
    given: HashMap<Vec<Vec<InstanceId>>, Given>,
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

/// A player who may own parts.
struct Near {
    player: InstanceId,
    /// Which client is the player's.
    index: usize,
    /// Where the living character is.
    at: Option<[f32; 3]>,
    has: usize,
}

/// Whose character a part is in: a player's, or with no player that of a model with a
/// `Humanoid` which the server moves.
enum Body {
    Loose,
    Of(InstanceId),
    ServersOwn,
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
        let humanoid = model.find_first_child_of_class(parent, "Humanoid");
        if matches!(humanoid, Ok(Some(_))) {
            return Body::ServersOwn;
        }
        at = parent;
    }
    Body::Loose
}

fn distance(model: &DataModel, assemblies: &[Vec<InstanceId>], from: [f32; 3]) -> f32 {
    assemblies
        .iter()
        .filter_map(|parts| model.read(*parts.first()?).cframe("CFrame"))
        .map(|at| length([0, 1, 2].map(|axis| at.position[axis] - from[axis])))
        .fold(f32::INFINITY, f32::min)
}

/// The player nearest a mechanism, if one is near enough and has room for it.
fn nearest(
    model: &DataModel,
    assemblies: &[Vec<InstanceId>],
    now: Option<InstanceId>,
    players: &[Near],
) -> Option<InstanceId> {
    let reach = |near: &Near| {
        let far = distance(model, assemblies, near.at?);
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
        let now = self.runtime.time();
        let mut model = self.runtime.model().borrow_mut();
        for report in parts {
            if let Some(part) = self.replicator.instance(report.part) {
                let limits = &self.owners.limits;
                let view = &mut self.clients[index].view;
                view.accept_part(&mut model, part, report, sequence, limits, now);
            }
        }
    }

    /// Decides anew who simulates what, if it is time to: before the steps, whose physics
    /// leaves what clients simulate where they say it is.
    pub(super) fn decide_owners(&mut self) {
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
        for (index, client) in self.clients.iter().enumerate() {
            // One that has not been told of the place yet simulates nothing.
            let Some(player) = client.here().filter(|player| client.view.knows(*player)) else {
                continue;
            };
            let character = model.read(player).instance("Character");
            let root = character.and_then(|character| {
                characters.insert(character, player);
                let humanoid = model.find_first_child_of_class(character, "Humanoid");
                let alive = humanoid.ok()?.is_some_and(|humanoid| {
                    placewright_core::humanoid::state(&model, humanoid)
                        != placewright_core::humanoid::HumanoidState::Dead
                });
                let root = model.find_first_child(character, "HumanoidRootPart");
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
        let mut fresh = Vec::new();
        for Mechanism {
            assemblies,
            anchored,
        } in mechanisms(&model)
        {
            if anchored {
                let loose = |part: &InstanceId| !model.read(*part).flag("Anchored", false);
                held.extend(assemblies.into_iter().flatten().filter(loose));
                continue;
            }
            // What is one body with a character goes where that goes, and is no body here.
            let mut of = None;
            let mut servers = false;
            let mut bodies = Vec::new();
            for parts in assemblies {
                let mut loose = true;
                for part in &parts {
                    match body_of(&model, &characters, *part) {
                        Body::Loose => {}
                        Body::Of(player) => {
                            of = Some(player);
                            loose = false;
                        }
                        Body::ServersOwn => servers = true,
                    }
                }
                if loose {
                    bodies.push(parts);
                } else if let Some(player) = of {
                    owners.extend(parts.into_iter().map(|part| (part, player)));
                }
            }
            if servers || bodies.is_empty() {
                continue;
            }
            let now_with = ownership.owner(bodies[0][0]);
            let wish = ownership.wish(bodies.iter().flatten());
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
            if !bodies.iter().flatten().all(|part| view.knows(*part)) {
                continue;
            }
            near.has += 1;
            for part in bodies.iter().flatten() {
                owners.insert(*part, near.player);
                simulated.insert(*part);
            }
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
        ownership.settle(owners, held, |part| {
            model.is_destroyed(part) == Ok(false) && !model.read(part).flag("Anchored", false)
        });
        self.owners.world.borrow_mut().follow_only(simulated);
    }

    /// Looks for what the server did to parts its clients simulate, after its steps.
    pub(super) fn check_owners(&mut self) {
        let now = self.runtime.time();
        let model = self.runtime.model().borrow();
        for client in &mut self.clients {
            client.view.check_owned(&model, now);
        }
    }
}
