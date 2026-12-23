//! The loose parts the server gave this client to simulate: its physics moves them, and
//! the server is told where they are.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::ownership::Ownership;
use placewright_core::{DataModel, InstanceId};
use placewright_replication::{NetId, PartReport, ToServer, MAX_REPORTS};
use placewright_transport::{Channel, MessageConnection};

use crate::Client;

/// A group of parts, under the epoch it was last given.
struct Group {
    epoch: u32,
    parts: Vec<NetId>,
}

/// What a body was last said to be, and whether that has also gone on the reliable
/// channel, as it does once the body is at rest.
struct Told {
    report: PartReport,
    surely: bool,
}

#[derive(Default)]
pub(crate) struct Parts {
    groups: BTreeMap<u32, Group>,
    /// The parts of every group.
    own: HashSet<NetId>,
    told: HashMap<NetId, Told>,
    /// The characters among them, which are no player's: the root part and the
    /// `Humanoid` of each.
    led: Vec<(InstanceId, InstanceId)>,
    sequence: u32,
}

impl Parts {
    /// Whether the client simulates a part.
    pub(crate) fn owns(&self, part: NetId) -> bool {
        self.own.contains(&part)
    }
}

impl Client {
    /// The server gave the client a group of parts, or gave it anew.
    pub(crate) fn own(&mut self, group: u32, epoch: u32, parts: Vec<NetId>) {
        {
            let mut model = self.runtime.model().borrow_mut();
            for part in &parts {
                self.parts.told.remove(part);
                self.smooth.arrive(&mut model, &self.mirror, *part);
            }
        }
        self.parts.groups.insert(group, Group { epoch, parts });
        self.follow_the_rest();
    }

    /// The server took a group back.
    pub(crate) fn disown(&mut self, group: u32) {
        if let Some(group) = self.parts.groups.remove(&group) {
            for part in &group.parts {
                self.parts.told.remove(part);
            }
            self.follow_the_rest();
        }
    }

    /// Has the physics move the client's own parts, and leave every other where the
    /// server puts it.
    fn follow_the_rest(&mut self) {
        let parts = self.parts.groups.values().flat_map(|group| &group.parts);
        self.parts.own = parts.copied().collect();
        let own: BTreeSet<InstanceId> = (self.parts.own.iter())
            .filter_map(|part| self.mirror.instance(*part))
            .collect();
        let model = self.runtime.model().borrow();
        let mut characters = HashSet::new();
        self.parts.led.clear();
        for root in &own {
            if model.name(*root).is_ok_and(|name| &*name == ROOT_PART_NAME) {
                let character = model.parent(*root).ok().flatten();
                let humanoid = character.and_then(|character| {
                    let found = model.find_first_child_of_class(character, HUMANOID);
                    Some((character, found.ok()??))
                });
                if let Some((character, humanoid)) = humanoid {
                    characters.insert(character);
                    self.parts.led.push((*root, humanoid));
                }
            }
        }
        if let Some(owners) = Ownership::of(&model) {
            owners.give(characters);
        }
        self.world.borrow_mut().follow_all_but(own);
    }

    /// The `Humanoid`s of the living characters the client simulates that are no
    /// player's.
    pub(crate) fn led_humanoids<'a>(
        &'a self,
        model: &'a DataModel,
    ) -> impl Iterator<Item = InstanceId> + 'a {
        let all = self.parts.led.iter().map(|(_, humanoid)| *humanoid);
        all.filter(|humanoid| {
            model.contains(*humanoid) && humanoid::state(model, *humanoid) != HumanoidState::Dead
        })
    }

    /// Whether a part is the root part of a character the client walks: one that lives
    /// and is not where a seat has it.
    fn is_walked(&self, model: &DataModel, part: InstanceId) -> bool {
        self.parts.led.iter().any(|(root, humanoid)| {
            *root == part
                && humanoid::state(model, *humanoid) != HumanoidState::Dead
                && humanoid::seated_frame(model, *humanoid, *root).is_none()
        })
    }

    /// Tells the server where each body of the client's own is, if that changed since it
    /// was last told: as datagrams, and of a body that has come to rest once more where
    /// it cannot be lost.
    pub(crate) fn send_parts(&mut self) -> Result<(), String> {
        let (mut moving, mut resting) = (Vec::new(), Vec::new());
        {
            let model = self.runtime.model().borrow();
            let world = self.world.borrow();
            for group in self.parts.groups.values() {
                for part in &group.parts {
                    let Some(id) = self.mirror.instance(*part) else {
                        continue;
                    };
                    // Each body is told of by its root part.
                    if world.body_of(id) != Some(id) && !self.is_walked(&model, id) {
                        continue;
                    }
                    let read = model.read(id);
                    let Some(cframe) = read.cframe("CFrame") else {
                        continue;
                    };
                    let vector = |name: &str| read.vector(name).unwrap_or_default();
                    let report = PartReport {
                        epoch: group.epoch,
                        part: *part,
                        cframe,
                        linear: vector("AssemblyLinearVelocity"),
                        angular: vector("AssemblyAngularVelocity"),
                    };
                    match self.parts.told.get(part) {
                        Some(told) if told.report == report => {
                            if !told.surely {
                                resting.push(report);
                            }
                        }
                        _ => moving.push(report),
                    }
                }
            }
        }
        for (reports, surely) in [(moving, false), (resting, true)] {
            for reports in reports.chunks(MAX_REPORTS) {
                self.parts.sequence = self.parts.sequence.wrapping_add(1);
                let message = ToServer::Parts {
                    sequence: self.parts.sequence,
                    parts: reports.to_vec(),
                };
                let sent = if surely {
                    self.connection
                        .send_message(Channel::Reliable, &message)
                        .map(|()| Channel::Reliable)
                } else {
                    self.connection.send_datagram_message(&message)
                };
                let channel =
                    sent.map_err(|error| format!("cannot reach the game server: {error}"))?;
                let surely = channel == Channel::Reliable;
                for report in reports {
                    let report = *report;
                    self.parts.told.insert(report.part, Told { report, surely });
                }
            }
        }
        Ok(())
    }
}
