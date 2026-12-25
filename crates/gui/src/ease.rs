//! The transitions of styles: what a style says of a property changes over time instead
//! of at once.
//!
//! A change starts from what is shown at that moment, so one that turns back half way
//! does so from there. What a style says of something the first time is there at once, and
//! so is a change of a kind of value that has nothing in between.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::tween::{interpolate, TweenInfo};
use placewright_core::{DataModel, InstanceId, Styled, Value};

use crate::sheets::{Dress, Eases, Made, EVERY};
use crate::tree::Tree;

/// Which component that is there only in the style: its class and name, and before it
/// those it is in. None for the object itself.
type Path = Vec<Part>;

type Part = (Option<Rc<str>>, Option<Rc<str>>);

/// One property on its way.
#[derive(Clone, Debug)]
struct Move {
    path: Path,
    name: Rc<str>,
    from: Value,
    to: Value,
    info: TweenInfo,
    age: f64,
}

/// What the style says of one object, and what of it is still on its way there.
struct Moving {
    goal: Dress,
    moves: Vec<Move>,
}

/// Every object with something on its way.
#[derive(Default)]
pub(crate) struct Moves(BTreeMap<InstanceId, Moving>);

impl Move {
    fn is_done(&self) -> bool {
        self.age >= self.info.wait() + self.info.length()
    }

    fn now(&self) -> Value {
        let alpha = self.info.alpha((self.age - self.info.wait()).max(0.0));
        match interpolate(&self.from, &self.to, alpha) {
            Some(Value::Number(n)) if matches!(self.to, Value::Int(_)) => {
                Value::Int(n.round() as i64)
            }
            Some(value) => value,
            None => self.to.clone(),
        }
    }
}

impl Moving {
    /// The dress to show now.
    fn now(&self) -> Dress {
        let mut dress = self.goal.clone();
        for one in &self.moves {
            let own = match one.path.split_first() {
                None => Some(&mut dress.own),
                Some((first, rest)) => within(&mut dress.made, first, rest),
            };
            if let Some(own) = own {
                own.values.insert(one.name.clone(), one.now());
            }
        }
        dress
    }
}

fn within<'a>(made: &'a mut [Made], first: &Part, rest: &[Part]) -> Option<&'a mut Styled> {
    let one = made
        .iter_mut()
        .find(|made| (&made.own.class, &made.name) == (&first.0, &first.1))?;
    match rest.split_first() {
        None => Some(&mut one.own),
        Some((first, rest)) => within(&mut one.inner, first, rest),
    }
}

/// Every component of a list that is there only in the style.
fn walk<'a>(made: &'a [Made], path: &Path, found: &mut Vec<(Path, &'a Styled, &'a Eases)>) {
    for one in made {
        let mut path = path.clone();
        path.push((one.own.class.clone(), one.name.clone()));
        walk(&one.inner, &path, found);
        found.push((path, &one.own, &one.eases));
    }
}

fn all_of(dress: &Dress) -> Vec<(Path, &Styled, &Eases)> {
    let mut found = vec![(Path::new(), &dress.own, &dress.eases)];
    walk(&dress.made, &Path::new(), &mut found);
    found
}

/// A transition does not repeat and does not go back.
fn once(info: &TweenInfo) -> TweenInfo {
    TweenInfo {
        repeat_count: 0,
        reverses: false,
        ..*info
    }
}

/// Whether two values have others between them.
fn has_between(from: &Value, to: &Value) -> bool {
    !matches!(to, Value::Bool(_) | Value::Enum(_)) && interpolate(from, to, 0.0).is_some()
}

impl Moves {
    /// What the style last said of an object, if some of it is not shown yet.
    pub fn goal(&self, id: InstanceId) -> Option<&Dress> {
        self.0.get(&id).map(|moving| &moving.goal)
    }

    /// Turns what is shown of an object into what the style says now. Gives what to show
    /// first.
    pub fn turn(&mut self, model: &DataModel, id: InstanceId, shown: &Dress, goal: Dress) -> Dress {
        let old = self.0.remove(&id).map_or(Vec::new(), |moving| moving.moves);
        let classes = model.class_db();
        let before = all_of(shown);
        let mut moves = Vec::new();
        for (path, after, eases) in all_of(&goal) {
            if eases.is_empty() {
                continue;
            }
            let Some((_, before, _)) = before.iter().find(|(had, ..)| *had == path) else {
                continue;
            };
            let class = match &after.class {
                Some(class) => class.to_string(),
                None => model.class_name(id).unwrap_or_default().to_string(),
            };
            let mut names: Vec<&Rc<str>> = before.values.keys().collect();
            names.extend(after.values.keys());
            names.sort();
            names.dedup();
            for name in names {
                let Some(info) = eases.get(name).or_else(|| eases.get(EVERY)) else {
                    continue;
                };
                let usual = classes.default(&class, name);
                let own = model.set_value(id, name).ok().flatten();
                if path.is_empty() && own.is_some() && own != usual {
                    // What the object says of itself is what shows.
                    continue;
                }
                let told = |dress: &Styled| dress.values.get(name).or(usual).cloned();
                let (Some(from), Some(to)) = (told(before), told(after)) else {
                    continue;
                };
                let same = |one: &&Move| one.path == path && one.name == *name && one.to == to;
                if let Some(under_way) = old.iter().find(same) {
                    moves.push(under_way.clone());
                } else if from != to && has_between(&from, &to) {
                    moves.push(Move {
                        path: path.clone(),
                        name: name.clone(),
                        from,
                        to,
                        info: once(info),
                        age: 0.0,
                    });
                }
            }
        }
        moves.retain(|one| !one.is_done());
        if moves.is_empty() {
            return goal;
        }
        let moving = Moving { goal, moves };
        let now = moving.now();
        self.0.insert(id, moving);
        now
    }
}

impl Tree {
    /// Moves on what styles are changing.
    pub fn ease(&mut self, model: &DataModel, seconds: f32) {
        let mut moves = std::mem::take(&mut self.eases);
        moves.0.retain(|id, moving| {
            let Some(index) = self.find(*id) else {
                return false;
            };
            for one in &mut moving.moves {
                one.age += f64::from(seconds);
            }
            moving.moves.retain(|one| !one.is_done());
            self.wear(model, index, moving.now());
            !moving.moves.is_empty()
        });
        self.eases = moves;
    }
}
