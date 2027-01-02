//! The game's end: beside its server, on that one's thread.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use placewright_core::{DataModel, InstanceId};
use placewright_replication::{Change, ClientView, NetId, Replicator};

use crate::line::Line;
use crate::say::{self, Origin, ToEditor, ToGame, MADE_HERE};

/// How often the editor is told of what changed, at most.
const EVERY: Duration = Duration::from_millis(100);

/// Tells the editor of a running game's tree, and does in it what a person does there.
pub struct Telling {
    line: Line,
    replicator: Replicator,
    view: ClientView,
    /// What of the place each instance is, by the number it has in the editor.
    numbers: HashMap<InstanceId, u64>,
    /// What the editor made, by the name it gave it.
    made: HashMap<NetId, InstanceId>,
    /// The editor's last list that was done.
    taken: u64,
    told: Option<Instant>,
    /// Whether the editor still takes in what it was told last.
    waits: bool,
    begun: bool,
    gone: bool,
}

impl Telling {
    /// `numbers` are those the place's instances had where it was copied.
    pub fn new(line: Line, model: &DataModel, numbers: HashMap<InstanceId, u64>) -> Telling {
        let mut replicator = Replicator::beside(model);
        replicator.set_other_coder(placewright_classdata::wire::encode_other);
        Telling {
            line,
            replicator,
            view: ClientView::whole(),
            numbers,
            made: HashMap::new(),
            taken: 0,
            told: None,
            waits: false,
            begun: false,
            gone: false,
        }
    }

    /// Does what the editor asked for, and tells it what changed if that is due. `maker` is
    /// the script that made an instance, where one did. It is called between two turns of the
    /// server.
    pub fn turn(
        &mut self,
        model: &mut DataModel,
        maker: impl Fn(&DataModel, InstanceId) -> Option<(String, usize)>,
    ) {
        while !self.gone {
            match self.line.hear() {
                Ok(Some(bytes)) => match ToGame::read(&bytes) {
                    Some(ToGame::Changes { number, frames }) => {
                        self.take(model, &frames);
                        self.taken = number;
                    }
                    Some(ToGame::Heard) => self.waits = false,
                    None => {}
                },
                Ok(None) => break,
                Err(()) => {
                    // Nobody reads on.
                    self.gone = true;
                    self.replicator.leave(model);
                }
            }
        }
        let is_due = self.told.is_none_or(|told| told.elapsed() >= EVERY);
        if self.gone || !is_due {
            return;
        }
        self.told = Some(Instant::now());
        self.replicator.gather(model, [&mut self.view]);
        if self.replicator.is_lost() {
            self.gone = true;
            self.replicator.leave(model);
            return self.say(&ToEditor::Refused(
                "the game changes faster than it can be shown here".to_owned(),
            ));
        }
        if !self.waits {
            self.tell(model, maker);
        }
    }

    fn say(&self, what: &ToEditor) {
        self.line.send(what.write());
    }

    fn tell(
        &mut self,
        model: &DataModel,
        maker: impl Fn(&DataModel, InstanceId) -> Option<(String, usize)>,
    ) {
        let changes = self.replicator.changes(model, &mut self.view);
        if changes.is_empty() && self.begun {
            return;
        }
        let new = changes.iter().filter_map(|change| match change {
            Change::Create { id, .. } | Change::Service { id, .. } => Some(*id),
            _ => None,
        });
        let origins = new.filter_map(|name| {
            let id = self.replicator.instance(name)?;
            let of_place = self.numbers.get(&id).map(|number| Origin::Place(*number));
            let origin = of_place.or_else(|| self.by_hand(model, id)).or_else(|| {
                let (script, line) = maker(model, id)?;
                Some(Origin::Script(script, line))
            });
            Some((name.0, origin?))
        });
        let origins: Vec<_> = origins.collect();
        if !origins.is_empty() {
            self.say(&ToEditor::Origins(origins));
        }
        match say::frames(changes) {
            Ok(frames) => {
                let last = frames.len().saturating_sub(1);
                for (n, frame) in frames.into_iter().enumerate() {
                    self.say(&ToEditor::Changes {
                        taken: self.taken,
                        ready: !self.begun && n == last,
                        frame,
                    });
                }
            }
            Err(why) => self.say(&ToEditor::Refused(why)),
        }
        self.begun = true;
        self.waits = true;
        self.say(&ToEditor::Over);
    }

    /// Whether the editor made it, or what it is in.
    fn by_hand(&self, model: &DataModel, id: InstanceId) -> Option<Origin> {
        let above = |id: &InstanceId| model.parent(*id).ok().flatten();
        let mut line = std::iter::successors(Some(id), above);
        let is = |id: InstanceId| self.made.values().any(|made| *made == id);
        line.any(is).then_some(Origin::Hand)
    }

    fn take(&mut self, model: &mut DataModel, frames: &[u8]) {
        let changes = match say::changes(frames) {
            Ok(changes) => changes,
            Err(why) => return self.say(&ToEditor::Refused(why)),
        };
        for change in changes {
            if let Err(why) = self.change(model, change) {
                self.say(&ToEditor::Refused(why));
            }
        }
    }

    fn find(&self, model: &DataModel, name: NetId) -> Option<InstanceId> {
        let made = self.made.get(&name).copied();
        let found = made.or_else(|| self.replicator.instance(name));
        found.filter(|id| model.is_destroyed(*id) == Ok(false))
    }

    fn change(&mut self, model: &mut DataModel, change: Change) -> Result<(), String> {
        let fails = |why: placewright_core::Error| why.to_string();
        let gone = || "what was changed is no longer in the game".to_owned();
        match change {
            Change::Create { id, class } if id.0 & MADE_HERE != 0 => {
                let new = model.create_unchecked(&class).map_err(fails)?;
                model.hold(new);
                self.made.insert(id, new);
                let name = self.replicator.name(new);
                self.say(&ToEditor::Named {
                    here: id.0,
                    name: name.0,
                });
            }
            Change::Set {
                id,
                property,
                value,
            } => {
                let id = self.find(model, id).ok_or_else(gone)?;
                let decode = Some(placewright_classdata::wire::decode_other as _);
                let value = value.into_value(|to| self.find(model, to), decode);
                let value = value.ok_or_else(|| format!("{property} has a value nobody reads"))?;
                model.set_unchecked(id, &property, value).map_err(fails)?;
            }
            Change::Parent { id, parent } => {
                let (id, parent) = (self.find(model, id), self.find(model, parent));
                let (id, parent) = id.zip(parent).ok_or_else(gone)?;
                model.set_parent(id, Some(parent)).map_err(fails)?;
            }
            // It is kept, for the person to put it back.
            Change::Remove { id } => {
                let id = self.find(model, id).ok_or_else(gone)?;
                model.hold(id);
                model.set_parent(id, None).map_err(fails)?;
            }
            _ => return Err("the game was asked for something it does not know".to_owned()),
        }
        Ok(())
    }
}
