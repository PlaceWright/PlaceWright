//! Tools: held in a character's hand, dropped, and picked up.
//!
//! A tool is held when it is a child of the character. [`Tools::refresh`] sees that one
//! has come or gone, welds its handle to the hand or takes the weld away, and fires
//! `Equipped` and `Unequipped`. A copy of another side's tree does the same for its
//! own, at once, and its weld gives way to the one that side sends.

use std::collections::BTreeMap;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use crate::teams::player_of;
use crate::touch::{Solid, Toucher};

/// The class of what can be held.
pub const CLASS: &str = "Tool";

/// The name of the part of a tool that is held.
pub const HANDLE: &str = "Handle";

/// The name of the weld that holds it.
pub const GRIP: &str = "RightGrip";

/// How long a tool that was dropped is not picked up again, in seconds.
const DROP_SECONDS: f64 = 1.0;

/// How far before the character a dropped tool lands, in studs.
const DROP_AHEAD: f32 = 5.0;

/// The tool one character holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    tool: InstanceId,
    /// What holds it to the hand, if it has a handle.
    weld: Option<InstanceId>,
}

/// What each character holds.
#[derive(Debug, Default)]
pub(crate) struct Tools {
    held: BTreeMap<InstanceId, Held>,
    /// The tools just dropped, and when each may be picked up.
    dropped: BTreeMap<InstanceId, f64>,
    /// The server's time.
    pub(crate) now: f64,
    /// What `Equipped` hands to the scripts of whoever plays here.
    pub(crate) mouse: Option<InstanceId>,
}

/// The tools a character has among its children.
fn tools_in(model: &DataModel, holder: InstanceId) -> Vec<InstanceId> {
    let mut tools = model.children(holder).unwrap_or_default();
    tools.retain(|tool| model.is_a(*tool, CLASS) == Ok(true));
    tools
}

/// The part of a tool that is held.
fn handle_of(model: &DataModel, tool: InstanceId) -> Option<InstanceId> {
    let handle = model.find_first_child(tool, HANDLE).ok()??;
    (model.is_a(handle, "BasePart") == Ok(true)).then_some(handle)
}

/// The hand of a character, and where in it a tool is held.
fn grip_of(model: &DataModel, character: InstanceId) -> Option<(InstanceId, CFrame)> {
    let named = |name| model.find_first_child(character, name).ok()?;
    if let Some(hand) = named("RightHand") {
        let grip = model.find_first_child(hand, "RightGripAttachment").ok()?;
        let at = grip.and_then(|grip| model.read(grip).cframe("CFrame"));
        // A hand with no attachment holds by its middle, the tool upright and ahead.
        let level = CFrame::from_euler_xyz([-90.0, 0.0, 0.0]);
        return Some((hand, at.unwrap_or(level)));
    }
    let arm = named("Right Arm")?;
    let down = model.read(arm).vector("Size").map_or(1.0, |s| s[1] / 2.0);
    let turned = CFrame::from_euler_xyz([-90.0, 0.0, 0.0]);
    Some((arm, turned.with_position([0.0, -down, 0.0])))
}

/// Whether the tool can be held: it has its handle, or needs none.
fn can_hold(model: &DataModel, tool: InstanceId) -> bool {
    !model.read(tool).flag("RequiresHandle", true) || handle_of(model, tool).is_some()
}

fn weld_grip(
    model: &mut DataModel,
    character: InstanceId,
    tool: InstanceId,
) -> Result<Option<InstanceId>, Error> {
    let (Some(handle), Some((hand, at))) = (handle_of(model, tool), grip_of(model, character))
    else {
        return Ok(None);
    };
    let grip = model.read(tool).cframe("Grip").unwrap_or(CFrame::IDENTITY);
    let weld = model.create("Weld")?;
    for (name, value) in [
        ("Name", Value::string(GRIP)),
        ("Part0", Value::Instance(Some(hand))),
        ("Part1", Value::Instance(Some(handle))),
        ("C0", Value::CFrame(at)),
        ("C1", Value::CFrame(grip)),
    ] {
        model.set(weld, name, value)?;
    }
    model.set_parent(weld, Some(hand))?;
    Ok(Some(weld))
}

impl Tools {
    /// The tool a character holds.
    pub(crate) fn held_by(&self, character: InstanceId) -> Option<InstanceId> {
        self.held.get(&character).map(|held| held.tool)
    }

    /// Whether a character holds the tool.
    pub(crate) fn is_held(&self, tool: InstanceId) -> bool {
        self.held.values().any(|held| held.tool == tool)
    }

    /// Looks at what every character holds. `follows` says another side decides: then a
    /// tool that gives way to another is left for that side to put away.
    pub(crate) fn refresh(&mut self, model: &mut DataModel, follows: bool) {
        let mut holding: BTreeMap<InstanceId, Vec<InstanceId>> = BTreeMap::new();
        let all: Vec<InstanceId> = model.instances_of(CLASS).collect();
        for tool in all {
            let Ok(Some(holder)) = model.parent(tool) else {
                continue;
            };
            let humanoid = model.find_first_child_of_class(holder, humanoid::CLASS);
            if matches!(humanoid, Ok(Some(_))) && can_hold(model, tool) {
                holding
                    .entry(holder)
                    .or_insert_with(|| tools_in(model, holder));
            }
        }
        let gone: Vec<InstanceId> = self
            .held
            .iter()
            .filter(|(holder, held)| {
                !holding
                    .get(holder)
                    .is_some_and(|tools| tools.contains(&held.tool))
            })
            .map(|(holder, _)| *holder)
            .collect();
        for holder in gone {
            self.put_down(model, holder, follows);
        }
        for (holder, tools) in holding {
            let now = self.held_by(holder);
            let Some(newest) = tools
                .iter()
                .rev()
                .copied()
                .find(|tool| Some(*tool) != now && can_hold(model, *tool))
            else {
                self.mend(model, holder);
                continue;
            };
            if now.is_some() {
                self.put_down(model, holder, follows);
            }
            if !follows {
                for other in tools.into_iter().filter(|tool| *tool != newest) {
                    put_away(model, holder, other);
                }
            }
            let weld = weld_grip(model, holder, newest).ok().flatten();
            self.held.insert(holder, Held { tool: newest, weld });
            let mouse = self.mouse.filter(|_| {
                let players = model.service("Players");
                let local = players.and_then(|id| model.read(id).instance("LocalPlayer"));
                local.is_some() && player_of(model, holder) == local
            });
            let args: Vec<Value> = mouse
                .map(|id| Value::Instance(Some(id)))
                .into_iter()
                .collect();
            model.fire_named(newest, "Equipped", &args);
        }
    }

    /// Lets the weld another side sent hold the tool in place of this side's own.
    fn mend(&mut self, model: &mut DataModel, holder: InstanceId) {
        let Some(held) = self.held.get_mut(&holder) else {
            return;
        };
        let Some(own) = held.weld else {
            return;
        };
        let Some((hand, _)) = grip_of(model, holder) else {
            return;
        };
        let handle = handle_of(model, held.tool);
        let other = model.children(hand).unwrap_or_default().into_iter();
        let mut other = other.filter(|weld| {
            *weld != own
                && model.name(*weld).is_ok_and(|name| &*name == GRIP)
                && model.read(*weld).instance("Part1") == handle
        });
        if let Some(other) = other.next() {
            let _ = model.destroy(own);
            held.weld = Some(other);
        } else if let Some(grip) = model.read(held.tool).cframe("Grip") {
            // `Grip` may change while the tool is held.
            if model.read(own).cframe("C1") != Some(grip) {
                let _ = model.set(own, "C1", Value::CFrame(grip));
            }
        }
    }

    /// Takes a tool that is no longer held from the hand. One that is let go into
    /// `Workspace` lies before the character, where it is not picked up again at once.
    fn put_down(&mut self, model: &mut DataModel, holder: InstanceId, follows: bool) {
        let Some(held) = self.held.remove(&holder) else {
            return;
        };
        if let Some(weld) = held.weld {
            let _ = model.destroy(weld);
        }
        model.fire_named(held.tool, "Unequipped", &[]);
        let workspace = model.service("Workspace");
        if follows || workspace.is_none() || model.parent(held.tool) != Ok(workspace) {
            return;
        }
        self.dropped.insert(held.tool, self.now + DROP_SECONDS);
        let root = model.find_first_child(holder, humanoid::ROOT_PART_NAME);
        let root = root.ok().flatten();
        let at = root.and_then(|root| model.read(root).cframe("CFrame"));
        if let Some((handle, at)) = handle_of(model, held.tool).zip(at) {
            let to = at.times(&CFrame::from_position([0.0, 0.5, -DROP_AHEAD]));
            move_tool(model, held.tool, handle, &to);
        }
    }

    /// `Humanoid:EquipTool`: puts away what the character holds and takes the tool.
    pub(crate) fn equip(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
        tool: InstanceId,
        follows: bool,
    ) -> Result<(), Error> {
        if model.parent(tool)? == Some(character) {
            return Ok(());
        }
        for other in tools_in(model, character) {
            put_away(model, character, other);
        }
        self.dropped.remove(&tool);
        model.set_parent(tool, Some(character))?;
        self.refresh(model, follows);
        Ok(())
    }

    /// `Humanoid:UnequipTools`: every tool of the character goes to its backpack.
    pub(crate) fn unequip(&mut self, model: &mut DataModel, character: InstanceId, follows: bool) {
        for tool in tools_in(model, character) {
            put_away(model, character, tool);
        }
        self.refresh(model, follows);
    }

    /// Drops what the character holds, if it can be dropped.
    pub(crate) fn drop_held(&mut self, model: &mut DataModel, character: InstanceId) {
        let tool = self.held_by(character);
        let tool = tool.filter(|tool| model.read(*tool).flag("CanBeDropped", true));
        if let (Some(tool), Some(workspace)) = (tool, model.service("Workspace")) {
            let _ = model.set_parent(tool, Some(workspace));
            self.refresh(model, false);
        }
    }

    /// Hands each tool that lies about to the player whose character touches its
    /// handle: into the hand if that is empty, or else into the backpack.
    pub(crate) fn pick_up(&mut self, model: &mut DataModel, touchers: &[Toucher]) {
        let now = self.now;
        self.dropped.retain(|_, until| *until > now);
        let Some(workspace) = model.service("Workspace") else {
            return;
        };
        let lying: Vec<(InstanceId, Solid)> = model
            .instances_of(CLASS)
            .filter(|tool| {
                model.parent(*tool) == Ok(Some(workspace)) && !self.dropped.contains_key(tool)
            })
            .filter_map(|tool| {
                let handle = handle_of(model, tool)?;
                let can = model.read(handle).flag("CanTouch", true);
                can.then(|| Some((tool, Solid::of(model, handle)?)))?
            })
            .collect();
        for (tool, solid) in lying {
            let touching = touchers.iter().filter(|t| t.solid.touches(&solid));
            for toucher in touching {
                let Some(player) = player_of(model, toucher.character) else {
                    continue;
                };
                if self.held_by(toucher.character).is_none() {
                    let _ = self.equip(model, toucher.character, tool, false);
                } else if let Ok(Some(pack)) = model.find_first_child_of_class(player, "Backpack") {
                    let _ = model.set_parent(tool, Some(pack));
                }
                break;
            }
        }
    }

    /// Puts away what the dead hold.
    pub(crate) fn step(&mut self, model: &mut DataModel, follows: bool) {
        if !follows {
            let holders: Vec<InstanceId> = self.held.keys().copied().collect();
            for holder in holders {
                let humanoid = model.find_first_child_of_class(holder, humanoid::CLASS);
                let dead = matches!(humanoid, Ok(Some(humanoid))
                    if humanoid::state(model, humanoid) == HumanoidState::Dead);
                if dead {
                    for tool in tools_in(model, holder) {
                        put_away(model, holder, tool);
                    }
                }
            }
        }
        self.refresh(model, follows);
    }
}

/// Moves a tool whole, so that its handle is there and at rest.
fn move_tool(model: &mut DataModel, tool: InstanceId, handle: InstanceId, to: &CFrame) {
    let Some(from) = model.read(handle).cframe("CFrame") else {
        return;
    };
    let shift = to.times(&from.inverse());
    for part in model.descendants(tool).unwrap_or_default() {
        if model.is_a(part, "BasePart") != Ok(true) {
            continue;
        }
        if let Some(at) = model.read(part).cframe("CFrame") {
            let _ = model.set(part, "CFrame", Value::CFrame(shift.times(&at)));
            let _ = model.set(part, "AssemblyLinearVelocity", Value::Vector3([0.0; 3]));
        }
    }
}

/// Puts a tool into the backpack of the player whose character that is, or, for a
/// character no player has, takes it out of the tree.
fn put_away(model: &mut DataModel, character: InstanceId, tool: InstanceId) {
    let pack = player_of(model, character)
        .and_then(|player| model.find_first_child_of_class(player, "Backpack").ok()?);
    let _ = model.set_parent(tool, pack);
}
