//! Going about the interface without a pointer: what is selected next, pressing it and
//! scrolling it into view.

use placewright_core::value::vector::length;
use placewright_core::{DataModel, InstanceId};

use crate::input::fire;
use crate::style::Kind;
use crate::tree::{State, Where};
use crate::{Carries, Gui, Response, Step};

/// Which way the selection goes, with the name its properties end in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

impl Way {
    pub const ALL: [Way; 4] = [Way::Up, Way::Down, Way::Left, Way::Right];

    pub fn name(self) -> &'static str {
        match self {
            Way::Up => "Up",
            Way::Down => "Down",
            Way::Left => "Left",
            Way::Right => "Right",
        }
    }

    fn along(self) -> [f32; 2] {
        match self {
            Way::Up => [0.0, -1.0],
            Way::Down => [0.0, 1.0],
            Way::Left => [-1.0, 0.0],
            Way::Right => [1.0, 0.0],
        }
    }
}

/// Something that can be selected.
#[derive(Clone, Copy, Debug)]
struct Choice {
    index: usize,
    id: InstanceId,
    order: i64,
    /// Left, top, right, bottom in the window.
    edges: [f32; 4],
}

fn centre(edges: [f32; 4]) -> [f32; 2] {
    [(edges[0] + edges[2]) / 2.0, (edges[1] + edges[3]) / 2.0]
}

impl Gui {
    /// What shows over the picture and can be selected, in the order it is drawn.
    fn choices(&mut self, model: &DataModel) -> Vec<Choice> {
        let mut found = Vec::new();
        for layer in self.layers() {
            let Where::Screen { offset } = layer.place else {
                continue;
            };
            for step in self.steps(layer.index).iter() {
                let Step::Object(index) = *step else {
                    continue;
                };
                let node = self.tree.get(index);
                let read = model.read(node.id);
                let able = self.tree.object(index).is_some_and(|o| o.interactable);
                if !able || !read.flag("Selectable", false) {
                    continue;
                }
                let [x, y] = node.place.position;
                let [wide, high] = node.place.size;
                let edges = [
                    x + offset[0],
                    y + offset[1],
                    x + offset[0] + wide,
                    y + offset[1] + high,
                ];
                found.push(Choice {
                    index,
                    id: node.id,
                    order: read.whole("SelectionOrder", 0),
                    edges,
                });
            }
        }
        found
    }

    /// Whether something can still be selected: it shows and nothing forbids it.
    pub fn is_selectable(&mut self, model: &DataModel, id: InstanceId) -> bool {
        self.choices(model).iter().any(|choice| choice.id == id)
    }

    /// The first thing to select in `within`, or anywhere: the lowest `SelectionOrder`,
    /// then the uppermost, then the leftmost.
    pub fn first_choice(
        &mut self,
        model: &DataModel,
        within: Option<InstanceId>,
    ) -> Option<InstanceId> {
        let choices = self.choices(model);
        let inside = |choice: &&Choice| {
            within.is_none_or(|within| {
                choice.id == within || model.is_descendant_of(choice.id, within) == Ok(true)
            })
        };
        let first = choices.iter().filter(inside).min_by(|a, b| {
            let key = |choice: &Choice| (choice.edges[1], choice.edges[0]);
            let (a_top, a_left) = key(a);
            let (b_top, b_left) = key(b);
            a.order
                .cmp(&b.order)
                .then(a_top.total_cmp(&b_top))
                .then(a_left.total_cmp(&b_left))
        });
        first.map(|choice| choice.id)
    }

    /// The groups something is in, the innermost first.
    fn groups(&self, model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
        let mut found = Vec::new();
        let mut at = model.parent(id).ok().flatten();
        while let Some(id) = at {
            if model.read(id).flag("SelectionGroup", false) {
                found.push(id);
            }
            at = model.parent(id).ok().flatten();
        }
        found
    }

    /// What is selected after `from` when the player goes a way. None if there is
    /// nothing that way.
    pub fn next_choice(
        &mut self,
        model: &DataModel,
        from: InstanceId,
        way: Way,
    ) -> Option<InstanceId> {
        let choices = self.choices(model);
        let told = model
            .read(from)
            .instance(&format!("NextSelection{}", way.name()));
        if let Some(told) = told {
            // One that cannot be selected keeps the selection where it is.
            return choices.iter().find(|c| c.id == told).map(|c| c.id);
        }
        let here = choices.iter().find(|choice| choice.id == from)?;
        // Within the innermost group first; a group that stops the selection is where it
        // ends.
        for group in self.groups(model, from) {
            let inside = |choice: &&Choice| model.is_descendant_of(choice.id, group) == Ok(true);
            let own: Vec<Choice> = choices.iter().filter(inside).copied().collect();
            if let Some(next) = nearest(here, &own, way) {
                return Some(next);
            }
            let stops = format!("SelectionBehavior{}", way.name());
            if model.read(group).item(&stops, 0) == 1 {
                return None;
            }
        }
        nearest(here, &choices, way)
    }

    /// The middle of an object, as scripts are told places.
    fn middle_of(&self, index: usize) -> [f32; 2] {
        self.tree.get(index).place.centre()
    }

    /// The button something else than a pointer presses goes down or comes up.
    pub fn press_choice(&mut self, model: &mut DataModel, id: InstanceId, down: bool) -> Response {
        let mut fires = Vec::new();
        let Some(index) = self.tree.find(id) else {
            return Response::default();
        };
        let kind = self.tree.object(index).map(|object| object.kind);
        let active = self.tree.object(index).is_some_and(|object| object.active);
        let signal = if down { "InputBegan" } else { "InputEnded" };
        fires.push(fire(id, signal, Carries::Input));
        match (kind, down) {
            (Some(Kind::Button), true) => {
                self.input.chosen = Some(id);
                let middle = Carries::Point(self.middle_of(index));
                fires.push(fire(id, "MouseButton1Down", middle));
                self.set_state(id, State::Press);
            }
            (Some(Kind::Button), false) => {
                self.set_state(id, State::Idle);
                if self.input.chosen.take() == Some(id) {
                    let middle = Carries::Point(self.middle_of(index));
                    fires.push(fire(id, "MouseButton1Up", middle));
                    fires.push(fire(id, "MouseButton1Click", Carries::Nothing));
                    if active {
                        fires.push(fire(id, "Activated", Carries::Activated));
                    }
                }
            }
            (Some(Kind::Box), false) => fires.extend(self.capture(model, id)),
            _ => {}
        }
        Response { fires, sunk: true }
    }

    /// Scrolls whatever it is in so that it shows.
    pub fn show_choice(&mut self, model: &mut DataModel, id: InstanceId) {
        let Some(mut inner) = self.tree.find(id) else {
            return;
        };
        while let Some(owner) = self.tree.owner(inner) {
            if self.scroll_of(owner) {
                let (inside, frame) = (self.tree.get(inner).place, self.tree.get(owner));
                let mut to = frame.canvas.position;
                for (axis, to) in to.iter_mut().enumerate() {
                    let first = inside.position[axis] - frame.place.position[axis];
                    let last = first + inside.size[axis];
                    let room = frame.canvas.window[axis];
                    if first < 0.0 {
                        *to += first;
                    } else if last > room {
                        *to += (last - room).min(first);
                    }
                }
                self.scroll_to(model, owner, to);
                return;
            }
            inner = owner;
        }
    }

    fn scroll_of(&self, index: usize) -> bool {
        let scroll = self.tree.object(index).and_then(|o| o.scroll.as_deref());
        scroll.is_some_and(|scroll| scroll.enabled)
    }

    /// Scrolls the frame something is in, or is, by so many pixels. Says whether there
    /// was one.
    pub fn scroll_choice(&mut self, model: &mut DataModel, id: InstanceId, by: [f32; 2]) -> bool {
        let mut index = self.tree.find(id);
        while let Some(at) = index {
            if self.scroll_of(at) {
                let from = self.tree.get(at).canvas.position;
                self.scroll_to(model, at, [from[0] + by[0], from[1] + by[1]]);
                return true;
            }
            index = self.tree.owner(at);
        }
        false
    }

    /// How large the frame something is in shows its canvas, for a page of scrolling.
    pub fn page_of_choice(&self, id: InstanceId) -> Option<[f32; 2]> {
        let mut index = self.tree.find(id);
        while let Some(at) = index {
            if self.scroll_of(at) {
                return Some(self.tree.get(at).canvas.window);
            }
            index = self.tree.owner(at);
        }
        None
    }

    /// Leaves nothing pressed by what is no pointer.
    pub fn choice_gone(&mut self) {
        if let Some(id) = self.input.chosen.take() {
            self.set_state(id, State::Idle);
        }
    }
}

/// The nearest choice in a direction. What lies straight on is nearer than what lies
/// aside.
fn nearest(here: &Choice, choices: &[Choice], way: Way) -> Option<InstanceId> {
    let along = way.along();
    let from = centre(here.edges);
    let axis = usize::from(along[0] == 0.0);
    let score = |choice: &Choice| {
        if choice.index == here.index {
            return None;
        }
        let to = centre(choice.edges);
        let ahead = (to[axis] - from[axis]) * along[axis];
        if ahead <= 1.0 {
            return None;
        }
        // How far aside, nothing if the two overlap that way.
        let side = 1 - axis;
        let gap = (choice.edges[side] - here.edges[side + 2])
            .max(here.edges[side] - choice.edges[side + 2])
            .max(0.0);
        let slant = (to[side] - from[side]).abs() * 0.1;
        Some(length([ahead, gap * 2.0]) + slant)
    };
    let scored = choices.iter().filter_map(|c| Some((score(c)?, c.id)));
    scored.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id)
}
