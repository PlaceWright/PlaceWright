//! `ProximityPrompt`: which show to a player, and holding one's button down.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use placewright_core::value::vector::{direction, dot, length, sub};
use placewright_core::word::{say, Details, Word};
use placewright_core::world::Filter;
use placewright_core::{constraint, model, DataModel, InstanceId, Value};
use placewright_gui::View;

use crate::prompt_look::{Look, Pressed};
use crate::reach::{standing, SLACK};
use crate::{player_value, stage, words};

pub const CLASS: &str = "ProximityPrompt";
const SERVICE: &str = "ProximityPromptService";

/// How much sooner than its `HoldDuration` a prompt may be said to be triggered, for the
/// time words take.
const EARLY: f64 = 0.5;

/// The `ProximityPromptInputType` items.
pub const KEYBOARD: u32 = 0;
pub const GAMEPAD: u32 = 1;
pub const TOUCH: u32 = 2;

/// What this side keeps with a prompt.
#[derive(Default)]
struct Kept {
    /// What a script asked for, in turn: to begin holding, or to end.
    asked: RefCell<Vec<bool>>,
    /// Since when each player has held it, by this side's clock.
    held: RefCell<HashMap<InstanceId, f64>>,
}

/// The clock of a side, in seconds of its steps.
#[derive(Default)]
struct Clock(Cell<f64>);

fn clock(model: &DataModel) -> f64 {
    let clock = model.attached::<Clock>(model.root());
    clock.map_or(0.0, |clock| clock.0.get())
}

pub fn pass(model: &DataModel, dt: f32) {
    if let Ok(clock) = model.attached::<Clock>(model.root()) {
        clock.0.set(clock.0.get() + f64::from(dt));
    }
}

/// `ProximityPrompt:InputHoldBegin`.
pub fn input_hold_begin(model: &DataModel, prompt: InstanceId) {
    ask(model, prompt, true);
}

/// `ProximityPrompt:InputHoldEnd`.
pub fn input_hold_end(model: &DataModel, prompt: InstanceId) {
    ask(model, prompt, false);
}

fn ask(model: &DataModel, prompt: InstanceId, begin: bool) {
    if let Ok(kept) = model.attached::<Kept>(prompt) {
        kept.asked.borrow_mut().push(begin);
    }
}

/// Fires what a word stands for, on the prompt and on the service.
fn fire(model: &mut DataModel, prompt: InstanceId, what: u8, player: Option<InstanceId>) {
    let (signal, of_service) = match what {
        words::HOLD_BEGAN => ("PromptButtonHoldBegan", "PromptButtonHoldBegan"),
        words::HOLD_ENDED => ("PromptButtonHoldEnded", "PromptButtonHoldEnded"),
        words::TRIGGERED => ("Triggered", "PromptTriggered"),
        _ => ("TriggerEnded", "PromptTriggerEnded"),
    };
    let player = player_value(player);
    model.fire_named(prompt, signal, std::slice::from_ref(&player));
    if let Some(service) = model.service(SERVICE) {
        let args = [Value::Instance(Some(prompt)), player];
        model.fire_named(service, of_service, &args);
    }
}

/// The part or the like a prompt is in, and where it is.
fn holder(model: &DataModel, prompt: InstanceId) -> Option<(InstanceId, [f32; 3])> {
    let holder = model.parent(prompt).ok()??;
    let read = model.read(holder);
    let at = if read.is("BasePart") {
        read.cframe("CFrame")?
    } else if read.is("Attachment") {
        constraint::world_frame(model, holder)
    } else if read.is("Model") {
        let part = model::primary_part(model, holder)?;
        model.read(part).cframe("CFrame")?
    } else {
        return None;
    };
    Some((holder, at.position))
}

fn is_on(model: &DataModel, prompt: InstanceId) -> bool {
    let service = model.service(SERVICE);
    model.read(prompt).flag("Enabled", true)
        && service.is_none_or(|service| model.read(service).flag("Enabled", true))
}

/// Answers what a player's client says of a prompt, on the server: the player must be
/// near it, and have held it for as long as it asks.
pub fn answer(model: &mut DataModel, player: InstanceId, prompt: InstanceId, what: u8) {
    if !model.read(prompt).is(CLASS) {
        return;
    }
    let Ok(kept) = model.attached::<Kept>(prompt) else {
        return;
    };
    let now = clock(model);
    let read = model.read(prompt);
    let hold = read.wide_number("HoldDuration", 0.0);
    let most = read.number("MaxActivationDistance", 10.0) + SLACK;
    let near = || {
        let from = standing(model, Some(player));
        let at = holder(model, prompt);
        from.zip(at)
            .is_none_or(|(from, (_, at))| length(sub(from, at)) <= most)
    };
    let begun = kept.held.borrow().get(&player).copied();
    let fires = match what {
        words::HOLD_BEGAN => is_on(model, prompt) && near() && hold > 0.0,
        words::TRIGGERED => {
            let long = hold <= 0.0 || begun.is_some_and(|begun| now - begun >= hold - EARLY);
            is_on(model, prompt) && near() && long
        }
        _ => begun.is_some(),
    };
    if !fires {
        return;
    }
    let mut held = kept.held.borrow_mut();
    match what {
        words::HOLD_BEGAN => {
            held.insert(player, now);
        }
        words::TRIGGERED => {
            held.entry(player).or_insert(now);
        }
        // The end of what was triggered comes after that of the hold.
        words::TRIGGER_ENDED => {
            held.remove(&player);
        }
        _ => {}
    }
    drop(held);
    fire(model, prompt, what, Some(player));
}

// ----- On a client -----

/// What began to hold a prompt's button down, and must end to let it go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// A key, by its `KeyCode`.
    Key(u32),
    /// The mouse or a finger on the prompt itself.
    Pointer,
    Script,
}

struct Hold {
    by: By,
    long: f64,
    seconds: f64,
    triggered: bool,
}

struct Shown {
    prompt: InstanceId,
    look: Option<Look>,
    hold: Option<Hold>,
}

/// The prompts a client shows.
#[derive(Default)]
pub struct Prompts {
    kind: u32,
    shown: Vec<Shown>,
    hints: Vec<(InstanceId, Option<Look>)>,
    pressed: Pressed,
}

/// What a client sees of the world for its prompts.
pub struct Seen<'a> {
    pub view: &'a View,
    pub player: Option<InstanceId>,
    /// `ProximityPromptInputType`.
    pub kind: u32,
}

/// A prompt near enough to be shown.
struct Near {
    prompt: InstanceId,
    /// The greater the more it is before the camera.
    ahead: f32,
    exclusivity: u32,
    key: u32,
}

fn key_of(model: &DataModel, prompt: InstanceId, kind: u32) -> u32 {
    let read = model.read(prompt);
    match kind {
        GAMEPAD => read.item("GamepadKeyCode", 0),
        _ => read.item("KeyboardKeyCode", 0),
    }
}

/// Whether nothing stands between the camera and what a prompt is in.
fn in_sight(
    model: &DataModel,
    view: &View,
    prompt: InstanceId,
    of: InstanceId,
    to: [f32; 3],
    character: Option<InstanceId>,
) -> bool {
    let world = stage(model).world.borrow().clone();
    let (Some(camera), Some(world)) = (view.camera, world) else {
        return true;
    };
    let under =
        |id: InstanceId, top: InstanceId| id == top || model.is_descendant_of(id, top) == Ok(true);
    // An attachment's part is what it is in.
    let of = match model.read(of).is("Attachment") {
        true => constraint::seat(model, of)
            .and_then(|(part, _)| part)
            .unwrap_or(of),
        false => of,
    };
    let skip = |id: InstanceId| under(id, of) || character.is_some_and(|own| under(id, own));
    let group = model.read(prompt).text("CollisionGroup");
    let mut filter = Filter::past(&skip, true);
    filter.group = group.as_deref().filter(|group| !group.is_empty());
    let from = camera.cframe.position;
    world.cast(model, from, sub(to, from), &filter).is_none()
}

impl Prompts {
    /// Which prompts are to show, those most before the camera first, and which hints.
    fn choose(&self, model: &DataModel, seen: &Seen) -> (Vec<InstanceId>, Vec<InstanceId>) {
        let mut hints = Vec::new();
        let (Some(from), Some(camera)) = (standing(model, seen.player), seen.view.camera) else {
            return (Vec::new(), Vec::new());
        };
        let service = model.service(SERVICE);
        let limit = |name| {
            let most = service.map_or(16, |service| model.read(service).whole(name, 16));
            usize::try_from(most).unwrap_or(0)
        };
        let character = seen
            .player
            .and_then(|own| model.read(own).instance("Character"));
        let workspace = model.service("Workspace");
        let mut near = Vec::new();
        for prompt in model.instances_of(CLASS) {
            let inside =
                workspace.is_some_and(|top| model.is_descendant_of(prompt, top) == Ok(true));
            if !inside || !is_on(model, prompt) {
                continue;
            }
            let Some((of, at)) = holder(model, prompt) else {
                continue;
            };
            let read = model.read(prompt);
            let away = length(sub(at, from));
            let reach = read.number("MaxActivationDistance", 10.0);
            let hint = read.number("MaxIndicatorDistance", 0.0);
            let size = seen.view.size;
            let on_screen = seen
                .view
                .pixel(at)
                .is_some_and(|[x, y]| x >= 0.0 && y >= 0.0 && x <= size[0] && y <= size[1]);
            if away > reach.max(hint) || !on_screen {
                continue;
            }
            let blocked = read.flag("RequiresLineOfSight", true)
                && !in_sight(model, seen.view, prompt, of, at, character);
            if blocked {
                continue;
            }
            if away > reach {
                hints.push((away, prompt));
                continue;
            }
            let to = direction(sub(at, camera.cframe.position));
            near.push(Near {
                prompt,
                ahead: to.map_or(1.0, |to| dot(to, camera.cframe.look_vector())),
                exclusivity: read.item("Exclusivity", 0),
                key: key_of(model, prompt, seen.kind),
            });
        }
        near.sort_by(|a, b| b.ahead.total_cmp(&a.ahead));
        let shown = exclusive(&near, limit("MaxPromptsVisible"));
        hints.sort_by(|a, b| a.0.total_cmp(&b.0));
        hints.truncate(limit("MaxIndicatorsVisible"));
        (shown, hints.into_iter().map(|(_, prompt)| prompt).collect())
    }

    /// Shows what is to show and hides the rest, and goes on with what is held.
    pub fn frame(&mut self, model: &mut DataModel, seen: &Seen, passed: f64) {
        let (now, hints) = self.choose(model, seen);
        let changed = std::mem::replace(&mut self.kind, seen.kind) != seen.kind;
        let old = std::mem::take(&mut self.shown);
        for mut shown in old {
            if !changed && now.contains(&shown.prompt) {
                self.shown.push(shown);
                continue;
            }
            self.let_go(model, seen.player, &mut shown);
            if let Some(look) = shown.look {
                look.remove(model);
            }
            tell(model, shown.prompt, "PromptHidden", &[]);
        }
        for prompt in now {
            if self.shown.iter().any(|shown| shown.prompt == prompt) {
                continue;
            }
            let plain = model.read(prompt).item("Style", 0) == 0;
            let look = plain.then(|| Look::make(model, prompt, seen.kind, &self.pressed));
            self.shown.push(Shown {
                prompt,
                look: look.flatten(),
                hold: None,
            });
            let kind = Value::enum_item("ProximityPromptInputType", seen.kind);
            tell(model, prompt, "PromptShown", &[kind]);
        }
        self.hint(model, &hints);
        self.hear(model, seen.player);
        self.hold(model, seen.player, passed);
        for shown in &self.shown {
            if let Some(look) = &shown.look {
                let share = shown.hold.as_ref().map_or(0.0, |hold| {
                    if hold.long > 0.0 {
                        (hold.seconds / hold.long).min(1.0)
                    } else {
                        1.0
                    }
                });
                look.dress(
                    model,
                    shown.prompt,
                    seen.kind,
                    share as f32,
                    shown.hold.is_some(),
                );
            }
        }
    }

    fn hint(&mut self, model: &mut DataModel, hints: &[InstanceId]) {
        let old = std::mem::take(&mut self.hints);
        for (prompt, look) in old {
            if hints.contains(&prompt) {
                self.hints.push((prompt, look));
                continue;
            }
            if let Some(look) = look {
                look.remove(model);
            }
            tell(model, prompt, "IndicatorHidden", &[]);
        }
        for prompt in hints {
            if self.hints.iter().any(|(shown, _)| shown == prompt) {
                continue;
            }
            let plain = model.read(*prompt).item("Style", 0) == 0;
            let look = plain.then(|| Look::hint(model, *prompt)).flatten();
            self.hints.push((*prompt, look));
            tell(model, *prompt, "IndicatorShown", &[]);
        }
    }

    /// Takes what scripts and the prompts' own buttons asked for.
    fn hear(&mut self, model: &mut DataModel, player: Option<InstanceId>) {
        let mut asked: Vec<(InstanceId, By, bool)> = Vec::new();
        for (prompt, down) in self.pressed.take() {
            asked.push((prompt, By::Pointer, down));
        }
        for shown in &self.shown {
            if let Ok(kept) = model.attached::<Kept>(shown.prompt) {
                let all = kept.asked.take();
                asked.extend(
                    all.into_iter()
                        .map(|begin| (shown.prompt, By::Script, begin)),
                );
            }
        }
        for (prompt, by, begin) in asked {
            if begin {
                self.begin(model, player, prompt, by);
            } else {
                self.release(model, player, Some(prompt), by);
            }
        }
    }

    /// A key went down that nothing else took. Returns whether a prompt did.
    pub fn key_down(
        &mut self,
        model: &mut DataModel,
        player: Option<InstanceId>,
        key: u32,
    ) -> bool {
        let kind = self.kind;
        let mut its = self.shown.iter().map(|shown| shown.prompt);
        let Some(prompt) = its.find(|prompt| key_of(model, *prompt, kind) == key) else {
            return false;
        };
        self.begin(model, player, prompt, By::Key(key));
        true
    }

    pub fn key_up(&mut self, model: &mut DataModel, player: Option<InstanceId>, key: u32) {
        self.release(model, player, None, By::Key(key));
    }

    /// The mouse button or the finger was let go, wherever it is.
    pub fn pointer_up(&mut self, model: &mut DataModel, player: Option<InstanceId>) {
        self.release(model, player, None, By::Pointer);
    }

    fn begin(
        &mut self,
        model: &mut DataModel,
        player: Option<InstanceId>,
        prompt: InstanceId,
        by: By,
    ) {
        let mut all = self.shown.iter_mut();
        let Some(shown) = all.find(|shown| shown.prompt == prompt && shown.hold.is_none()) else {
            return;
        };
        let long = model.read(prompt).wide_number("HoldDuration", 0.0).max(0.0);
        shown.hold = Some(Hold {
            by,
            long,
            seconds: 0.0,
            triggered: false,
        });
        if long > 0.0 {
            both_sides(model, player, prompt, words::HOLD_BEGAN);
        }
    }

    fn release(
        &mut self,
        model: &mut DataModel,
        player: Option<InstanceId>,
        prompt: Option<InstanceId>,
        by: By,
    ) {
        // One that is let go in the frame it was pressed in is triggered first.
        self.hold(model, player, 0.0);
        let mut shown = std::mem::take(&mut self.shown);
        for each in &mut shown {
            let its = prompt.is_none_or(|prompt| prompt == each.prompt);
            if its && each.hold.as_ref().is_some_and(|hold| hold.by == by) {
                self.let_go(model, player, each);
            }
        }
        self.shown = shown;
    }

    fn let_go(&self, model: &mut DataModel, player: Option<InstanceId>, shown: &mut Shown) {
        let Some(hold) = shown.hold.take() else {
            return;
        };
        if hold.long > 0.0 {
            both_sides(model, player, shown.prompt, words::HOLD_ENDED);
        }
        if hold.triggered {
            both_sides(model, player, shown.prompt, words::TRIGGER_ENDED);
        }
    }

    fn hold(&mut self, model: &mut DataModel, player: Option<InstanceId>, passed: f64) {
        for shown in &mut self.shown {
            let Some(hold) = shown.hold.as_mut().filter(|hold| !hold.triggered) else {
                continue;
            };
            hold.seconds += passed;
            if hold.seconds >= hold.long {
                hold.triggered = true;
                both_sides(model, player, shown.prompt, words::TRIGGERED);
            }
        }
    }
}

/// Of prompts in order, those that may show at once: any number that always show; and of
/// the others one alone if the first is that kind, or else one for each button.
fn exclusive(near: &[Near], most: usize) -> Vec<InstanceId> {
    const ONE_GLOBALLY: u32 = 1;
    const ALWAYS: u32 = 2;
    let mut shown: Vec<&Near> = Vec::new();
    for each in near {
        let mut others = shown.iter().filter(|other| other.exclusivity != ALWAYS);
        let shut_out = match each.exclusivity {
            ALWAYS => false,
            ONE_GLOBALLY => others.next().is_some(),
            _ => others.any(|other| other.exclusivity == ONE_GLOBALLY || other.key == each.key),
        };
        if !shut_out && shown.len() < most {
            shown.push(each);
        }
    }
    shown.into_iter().map(|near| near.prompt).collect()
}

/// Fires what only a client hears of, on the prompt and on the service.
fn tell(model: &mut DataModel, prompt: InstanceId, signal: &str, args: &[Value]) {
    model.fire_named(prompt, signal, args);
    if let Some(service) = model.service(SERVICE) {
        let mut all = vec![Value::Instance(Some(prompt))];
        all.extend_from_slice(args);
        model.fire_named(service, signal, &all);
    }
}

/// Fires here, and says so to the server.
fn both_sides(model: &mut DataModel, player: Option<InstanceId>, prompt: InstanceId, what: u8) {
    fire(model, prompt, what, player);
    if let Some(player) = player {
        let word = Word {
            what,
            about: Some(prompt),
            details: Details::default(),
        };
        say(model, player, word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusivity_says_which_show_at_once() {
        let model = DataModel::new(std::rc::Rc::new(placewright_classdata::class_db()));
        let mut model = model;
        let ids: Vec<_> = (0..5).map(|_| model.create(CLASS).unwrap()).collect();
        let near = |of: &[(u32, u32)]| -> Vec<Near> {
            let all = ids.iter().zip(of);
            all.map(|(id, (exclusivity, key))| Near {
                prompt: *id,
                ahead: 1.0,
                exclusivity: *exclusivity,
                key: *key,
            })
            .collect()
        };
        let shown = |of: &[(u32, u32)], most| exclusive(&near(of), most);
        // One for each button.
        assert_eq!(shown(&[(0, 1), (0, 1), (0, 2)], 9), [ids[0], ids[2]]);
        // One alone, beside those that always show.
        assert_eq!(shown(&[(1, 1), (0, 2), (2, 3)], 9), [ids[0], ids[2]]);
        assert_eq!(shown(&[(0, 1), (1, 2)], 9), [ids[0]]);
        assert_eq!(shown(&[(2, 1), (2, 1), (2, 1)], 2), [ids[0], ids[1]]);
    }
}
