//! The editor's end: a tree of its own, kept as the running game's is, in which a person
//! changes things as in any other.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;

use placewright_core::datamodel::Follower;
use placewright_core::{DataModel, InstanceId, TreeChange, Value};
use placewright_replication::{Applied, Change, Mirror, NetId, WireValue};

use crate::line::Line;
use crate::say::{self, about, Origin, ToEditor, ToGame, MADE_HERE};

/// What a turn did to the tree.
#[derive(Debug, Default, PartialEq)]
pub struct Turned {
    /// Whether anything in it is another.
    pub changed: bool,
    /// Whether anything may have another name.
    pub names: bool,
    /// What the person did that the game could not do, each in words.
    pub refused: Vec<String>,
}

/// Keeps a tree as that of a running game.
pub struct Watching {
    line: Line,
    mirror: Mirror,
    follower: Follower,
    waiting: VecDeque<ToEditor>,
    /// Whether the whole tree has come.
    ready: bool,
    gone: bool,
    /// The last list of changes that was sent.
    sent: u64,
    /// What was sent of each thing and in which list, until the game's word takes that in: what
    /// it says before then is of what was there first.
    ahead: HashMap<(NetId, Rc<str>), u64>,
    /// What was made here that the game has no name for yet.
    made: HashMap<InstanceId, NetId>,
    origins: HashMap<NetId, Origin>,
    /// What a person last gave each property of an instance, by the name it is stored under.
    by_hand: HashMap<InstanceId, BTreeMap<Rc<str>, Value>>,
}

impl Watching {
    /// Fills this tree, which is to be empty, by what the line's other end tells.
    pub fn new(line: Line, model: &DataModel) -> Watching {
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        Watching {
            line,
            mirror,
            follower: model.follow(),
            waiting: VecDeque::new(),
            ready: false,
            gone: false,
            sent: 0,
            ahead: HashMap::new(),
            made: HashMap::new(),
            origins: HashMap::new(),
            by_hand: HashMap::new(),
        }
    }

    /// Whether the whole tree has come.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Whether the game is there no more.
    pub fn is_gone(&self) -> bool {
        self.gone && self.waiting.is_empty()
    }

    /// Where an instance came from. `None` for what the engine made.
    pub fn origin(&self, id: InstanceId) -> Option<&Origin> {
        if self.made.contains_key(&id) {
            return Some(&Origin::Hand);
        }
        self.origins.get(&self.mirror.name(id)?)
    }

    /// The properties of an instance that a person gave a value as the game ran, by the names
    /// they are stored under.
    pub fn by_hand(&self, id: InstanceId) -> impl Iterator<Item = (&Rc<str>, &Value)> {
        self.by_hand.get(&id).into_iter().flatten()
    }

    /// Every instance that a person gave a property of a value as the game ran.
    pub fn changed_by_hand(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.by_hand.keys().copied()
    }

    /// What is in the tree of the place, by the number each had where that was copied.
    pub fn of_place(&self) -> HashMap<u64, InstanceId> {
        let all = self.origins.iter().filter_map(|(name, origin)| {
            let Origin::Place(number) = origin else {
                return None;
            };
            Some((*number, self.mirror.instance(*name)?))
        });
        all.collect()
    }

    /// Sends what was changed in the tree since the last time, and takes in what the game
    /// says for as long as there is `more` time.
    pub fn turn(&mut self, model: &mut DataModel, more: impl Fn() -> bool) -> Turned {
        let mut turned = Turned::default();
        if self.ready {
            self.send(model, &mut turned);
        }
        while let (false, heard) = (self.gone, self.line.hear()) {
            match heard {
                Ok(Some(bytes)) => self.waiting.extend(ToEditor::read(&bytes)),
                Ok(None) => break,
                Err(()) => self.gone = true,
            }
        }
        while let Some(said) = self.waiting.pop_front() {
            self.take(model, said, &mut turned);
            if !more() {
                break;
            }
        }
        // What the game did is not what a person did.
        let _ = model.changes_for(self.follower);
        model.take_pending();
        turned
    }

    fn take(&mut self, model: &mut DataModel, said: ToEditor, turned: &mut Turned) {
        match said {
            ToEditor::Changes {
                taken,
                ready,
                frame,
            } => {
                self.ahead.retain(|_, number| *number > taken);
                match say::changes(&frame) {
                    Ok(changes) => {
                        for change in changes {
                            self.apply(model, change, turned);
                        }
                    }
                    Err(why) => turned.refused.push(why),
                }
                self.ready |= ready;
            }
            ToEditor::Origins(all) => {
                let all = all.into_iter().map(|(name, origin)| (NetId(name), origin));
                self.origins.extend(all);
            }
            ToEditor::Named { here, name } => {
                let here = NetId(here);
                let made = self.made.iter().find(|(_, name)| **name == here);
                if let Some((id, _)) = made.map(|(id, name)| (*id, *name)) {
                    self.made.remove(&id);
                    self.mirror.know(model, NetId(name), id);
                    self.origins.insert(NetId(name), Origin::Hand);
                    let ahead = std::mem::take(&mut self.ahead).into_iter();
                    let ahead = ahead.map(|((of, property), number)| {
                        let of = if of == here { NetId(name) } else { of };
                        ((of, property), number)
                    });
                    self.ahead = ahead.collect();
                }
            }
            ToEditor::Over => self.line.send(ToGame::Heard.write()),
            ToEditor::Refused(why) => turned.refused.push(why),
        }
    }

    fn apply(&mut self, model: &mut DataModel, change: Change, turned: &mut Turned) {
        if let Some((id, property)) = about(&change) {
            if self.ahead.contains_key(&(id, property.into())) {
                return;
            }
        }
        match &change {
            // One that was made here, or taken out and put back.
            Change::Create { id, .. } => {
                let known = self.mirror.instance(*id);
                if known.is_some_and(|id| model.is_destroyed(id) == Ok(false)) {
                    return;
                }
            }
            // One that was taken out here is kept, to be put back.
            Change::Remove { id } => {
                let here = self.mirror.instance(*id);
                if here.is_none_or(|id| model.parent(id) == Ok(None)) {
                    return;
                }
            }
            Change::Parent { id, parent } => {
                let of = |id| self.mirror.instance(id);
                let is = of(*id).zip(of(*parent));
                if is.is_some_and(|(id, parent)| model.parent(id) == Ok(Some(parent))) {
                    return;
                }
            }
            _ => {}
        }
        turned.changed = true;
        match self.mirror.apply(model, change) {
            Ok(Applied::Set { property, .. }) => turned.names |= property == "Name",
            Ok(Applied::Removed(id)) => drop(self.by_hand.remove(&id)),
            Ok(_) => turned.names = true,
            // What it is of is gone, by a change that was told before.
            Err(_) => {}
        }
    }

    /// The name the game is told of an instance by, if it knows it.
    fn name(&self, id: InstanceId) -> Option<NetId> {
        let made = self.made.get(&id).copied();
        made.or_else(|| self.mirror.name(id))
    }

    /// Sends what a person changed: whatever was, since the game's own changes were last taken
    /// in.
    fn send(&mut self, model: &mut DataModel, turned: &mut Turned) {
        let Some(changes) = model.changes_for(self.follower) else {
            return;
        };
        if changes.is_empty() {
            return;
        }
        let (mut made, mut sets, mut moves) = (Vec::new(), Vec::new(), Vec::new());
        let mut seen = HashSet::new();
        let is_there = |id: InstanceId| model.is_descendant_of(id, model.root()) == Ok(true);
        for change in changes {
            match change {
                TreeChange::Property { id, property } => {
                    if seen.insert((id, Some(property.clone()))) {
                        self.note(model, id, &property);
                        if is_there(id) {
                            sets.push((id, property));
                        }
                    }
                }
                TreeChange::Parent { id, .. } => {
                    if !seen.insert((id, None)) {
                        continue;
                    }
                    if is_there(id) {
                        self.meet(model, id, &mut made, &mut sets);
                        moves.push((id, model.parent(id).ok().flatten()));
                    } else if self.name(id).is_some() && model.parent(id) == Ok(None) {
                        moves.push((id, None));
                    }
                }
            }
        }
        self.sent += 1;
        let mut all = made;
        for (id, property) in sets {
            let Some(name) = self.name(id) else { continue };
            let value = match &*property {
                "Name" => model.name(id).ok().map(Value::String),
                // One that was put back to what it usually is has that.
                _ => model.get(id, &property).ok(),
            };
            let stored = model.set_value(id, &property).ok().flatten().cloned();
            let encode = Some(placewright_classdata::wire::encode_other as _);
            let value = stored.or(value);
            let value =
                value.and_then(|value| WireValue::from_value(&value, |to| self.name(to), encode));
            let Some(value) = value else { continue };
            self.ahead.insert((name, property.clone()), self.sent);
            all.push(Change::Set {
                id: name,
                property: property.to_string(),
                value,
            });
        }
        for (id, parent) in moves {
            let Some(id) = self.name(id) else { continue };
            all.push(match parent {
                Some(parent) => match self.name(parent) {
                    Some(parent) => Change::Parent { id, parent },
                    None => continue,
                },
                None => Change::Remove { id },
            });
            self.ahead.insert((id, "Parent".into()), self.sent);
        }
        if all.is_empty() {
            return;
        }
        match say::frames(all) {
            Ok(frames) => self.line.send(
                ToGame::Changes {
                    number: self.sent,
                    frames: frames.concat(),
                }
                .write(),
            ),
            Err(why) => turned.refused.push(why),
        }
    }

    /// Names all that is made here, of an instance and what is in it, for the game to make too.
    fn meet(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        made: &mut Vec<Change>,
        sets: &mut Vec<(InstanceId, Rc<str>)>,
    ) {
        let mut left = vec![id];
        while let Some(id) = left.pop() {
            if self.name(id).is_some() {
                continue;
            }
            let Ok(class) = model.class_name(id) else {
                continue;
            };
            let name = NetId(MADE_HERE | id.number() as u64);
            self.made.insert(id, name);
            made.push(Change::Create {
                id: name,
                class: class.to_string(),
            });
            let stored = model.properties(id).into_iter().flatten();
            sets.extend(stored.map(|(property, _)| (id, property.into())));
            sets.push((id, "Name".into()));
            left.extend(model.children(id).unwrap_or_default());
        }
    }

    /// Writes down what a person gave a property.
    fn note(&mut self, model: &DataModel, id: InstanceId, property: &Rc<str>) {
        let value = match &**property {
            "Name" => model.name(id).ok().map(Value::String),
            _ => model.get(id, property).ok(),
        };
        let value = match model.set_value(id, property) {
            Ok(Some(stored)) => Some(stored.clone()),
            _ => value,
        };
        if let Some(value) = value {
            let all = self.by_hand.entry(id).or_default();
            all.insert(property.clone(), value);
        }
    }
}
