//! What a floor is, for what it costs to walk there: its material and the labels of the
//! modifiers over it.

use std::collections::HashMap;
use std::rc::Rc;

/// One kind of floor.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Area {
    pub(crate) material: Rc<str>,
    pub(crate) labels: Vec<Rc<str>>,
}

/// Every kind of floor met so far, by number.
#[derive(Debug, Default)]
pub struct Areas {
    all: Vec<Area>,
    numbers: HashMap<Area, u16>,
}

impl Areas {
    /// The number of a floor of that material with those labels.
    pub fn number(&mut self, material: &str, labels: &[Rc<str>]) -> u16 {
        self.keep(Area {
            material: material.into(),
            labels: labels.to_vec(),
        })
    }

    fn keep(&mut self, area: Area) -> u16 {
        if let Some(number) = self.numbers.get(&area) {
            return *number;
        }
        // Past what a number holds, a floor is as the last one: 65,000 kinds are not met.
        let number = self.all.len().min(usize::from(u16::MAX)) as u16;
        if number < u16::MAX {
            self.all.push(area.clone());
            self.numbers.insert(area, number);
        }
        number.min(u16::MAX - 1)
    }

    /// The same floor with one more label, or with another material.
    pub(crate) fn with(&mut self, number: u16, label: &Rc<str>) -> u16 {
        let mut area = self.get(number).clone();
        if area.labels.contains(label) {
            return number;
        }
        area.labels.push(Rc::clone(label));
        area.labels.sort();
        self.keep(area)
    }

    pub(crate) fn made_of(&mut self, number: u16, material: &str) -> u16 {
        let mut area = self.get(number).clone();
        area.material = material.into();
        self.keep(area)
    }

    pub(crate) fn get(&self, number: u16) -> &Area {
        &self.all[usize::from(number)]
    }
}

/// What crossing each kind of floor costs, by the name of a material or a label. One is
/// the cost of what is not named, and infinity is not to be crossed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Costs(HashMap<String, f32>);

/// The least a cost counts as, so that every step costs something.
const LEAST: f32 = 0.01;

impl Costs {
    /// Sets the cost of a material or a label.
    pub fn set(&mut self, name: &str, cost: f32) {
        let cost = if cost.is_nan() { 1.0 } else { cost.max(LEAST) };
        self.0.insert(name.to_owned(), cost);
    }

    /// The cost of a name; one if it has none.
    pub fn of(&self, name: &str) -> f32 {
        self.0.get(name).copied().unwrap_or(1.0)
    }

    /// The least that anything costs.
    pub(crate) fn least(&self) -> f32 {
        self.0.values().copied().fold(1.0, f32::min)
    }

    /// The label that decides what a floor costs, if one does: the dearest that has a
    /// cost.
    fn deciding<'a>(&self, area: &'a Area) -> Option<(&'a Rc<str>, f32)> {
        let priced = area
            .labels
            .iter()
            .filter_map(|label| Some((label, *self.0.get(&**label)?)));
        priced.max_by(|one, two| one.1.total_cmp(&two.1))
    }

    pub(crate) fn of_area(&self, area: &Area) -> f32 {
        self.deciding(area)
            .map_or_else(|| self.of(&area.material), |(_, cost)| cost)
    }

    /// The label a waypoint on that floor has.
    pub(crate) fn label(&self, area: &Area) -> Rc<str> {
        let label = self.deciding(area).map(|(label, _)| label);
        label
            .or(area.labels.first())
            .cloned()
            .unwrap_or_else(|| Rc::from(""))
    }
}
