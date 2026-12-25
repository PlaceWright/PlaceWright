//! The changes that bring one client's copy of the tree up to date, and what of a property
//! the client is told.

use std::collections::HashSet;
use std::rc::Rc;

use placewright_core::{humanoid, sound, video, word};
use placewright_core::{DataModel, InstanceId, Value};

use crate::messages::message::Change;
use crate::messages::terrain::{self, Streaming};
use crate::messages::told;
use crate::messages::wire::WireValue;
use crate::server_end::ownership::MOVED;
use crate::server_end::server::{class_is, replicates, Replicator, POSE, SIMULATED};
use crate::server_end::view::{ClientView, Told};

/// The number of `RunContext.Client`.
const RUN_CONTEXT_CLIENT: u32 = 2;

/// The changes of one list, in the groups they are sent in.
#[derive(Default)]
struct Lists {
    made: Vec<Change>,
    new_sets: Vec<Change>,
    assembled: Vec<Change>,
    attached: Vec<Change>,
    old_sets: Vec<Change>,
    removed: Vec<Change>,
    /// The instances made in this list, in the order made.
    fresh: Vec<InstanceId>,
    fresh_seen: HashSet<InstanceId>,
}

/// Whether the property is the source of a script that runs on the server only,
/// which a client has no use for and is not given.
fn is_server_source(model: &DataModel, id: InstanceId, property: &str) -> bool {
    if property != "Source" || model.class_name(id).ok().as_deref() != Some("Script") {
        return false;
    }
    !matches!(
        model.get(id, "RunContext"),
        Ok(Value::Enum(item)) if item.value == RUN_CONTEXT_CLIENT
    )
}

/// Whether the property says of a sound, a wire or a video what each side finds out for
/// itself.
fn is_of_this_side(model: &DataModel, id: InstanceId, property: &str, fresh: bool) -> bool {
    model.class_name(id).is_ok_and(|class| {
        sound::is_of_this_side(&class, property) || video::is_of_this_side(&class, property, fresh)
    })
}

impl Replicator {
    /// The changes that bring one client's copy up to date with the tree, in the
    /// order the client applies them:
    ///
    /// 1. every new instance is made;
    /// 2. the new instances get their properties;
    /// 3. new instances go under their new parents, so a new subtree is whole before
    ///    it is attached;
    /// 4. new subtrees go under the parents the client already has, and instances
    ///    that moved are moved;
    /// 5. the instances the client already has get their changed properties;
    /// 6. instances that are gone are removed.
    ///
    /// The first call for a client gives everything it is told of the tree; say
    /// which player is its own first, with [`ClientView::set_player`]. A later call
    /// gives what [`gather`](Self::gather) noted for it.
    pub fn changes(&mut self, model: &DataModel, view: &mut ClientView) -> Vec<Change> {
        let mut lists = Lists::default();
        let mut gone: Vec<InstanceId> = Vec::new();
        let mut gone_seen: HashSet<InstanceId> = HashSet::new();
        // Those of them that only stream out, so that the client keeps them aside.
        let mut aside: HashSet<InstanceId> = HashSet::new();
        let root = model.root();

        if view.joined {
            view.moved_seen.clear();
            for id in std::mem::take(&mut view.moved) {
                if self.visible(model, view, id) {
                    // From the topmost instance the client lacks, so that a new
                    // subtree is found whole whichever of its instances moved first.
                    let mut top = id;
                    while let Ok(Some(parent)) = model.parent(top) {
                        if parent == root || view.told.contains_key(&parent) {
                            break;
                        }
                        top = parent;
                    }
                    self.enter(model, view, top, &mut lists);
                    continue;
                }
                let told = view.told.contains_key(&id);
                if !told && !view.out.contains_key(&id) {
                    continue;
                }
                let streams = self.is_there(model, view, id, true);
                // One that is out already stays so, wherever it went in the meantime.
                if streams && !told {
                    continue;
                }
                let mut leaving = vec![id];
                leaving.extend(model.descendants(id).unwrap_or_default());
                for id in leaving {
                    let known = view.told.contains_key(&id);
                    if (known || (!streams && view.out.contains_key(&id))) && gone_seen.insert(id) {
                        gone.push(id);
                        if streams {
                            aside.insert(id);
                        }
                    }
                }
            }
        } else {
            view.joined = true;
            for service in model.children(root).unwrap_or_default() {
                if view.whole || replicates(model, service) {
                    self.enter(model, view, service, &mut lists);
                }
            }
        }

        // A property that was told as a reference to none, because the client did
        // not have the instance it refers to, is told again now that it has.
        for id in &lists.fresh {
            let holders = view.unresolved.remove(id).unwrap_or_default();
            for (holder, property) in holders {
                view.note_set(holder, &property);
            }
        }

        for index in 0..lists.fresh.len() {
            let id = lists.fresh[index];
            let net = self.name(id);
            let class = model.class_name(id).unwrap_or_else(|_| Rc::from(""));
            // The client names a new instance after its class, as the tree does.
            if let Some(name) = model.name(id).ok().filter(|name| *name != class) {
                lists.new_sets.push(Change::Set {
                    id: net,
                    property: "Name".to_owned(),
                    value: WireValue::Plain(Value::String(name)),
                });
            }
            let Ok(properties) = model.properties(id) else {
                continue;
            };
            for (property, value) in properties {
                if let Some(value) = self.wire(model, view, id, property, value, true) {
                    lists.new_sets.push(Change::Set {
                        id: net,
                        property: property.to_owned(),
                        value,
                    });
                }
            }
        }

        view.sets_seen.clear();
        for (id, property) in std::mem::take(&mut view.sets) {
            let Some(net) = view.told.get(&id).map(|told| told.net) else {
                continue;
            };
            if lists.fresh_seen.contains(&id) || gone_seen.contains(&id) {
                continue;
            }
            let value = if &*property == "Name" {
                model.name(id).ok().map(Value::String)
            } else {
                model.set_value(id, &property).ok().flatten().cloned()
            };
            let value =
                value.and_then(|value| self.wire(model, view, id, &property, &value, false));
            if let Some(value) = value {
                lists.old_sets.push(Change::Set {
                    id: net,
                    property: property.to_string(),
                    value,
                });
            }
        }

        // Removing an instance removes what the client has under it, so only the
        // top of what left is named.
        for id in &gone {
            let Some(told) = view.told.get(id).or_else(|| view.out.get(id)) else {
                continue;
            };
            let (id, out) = (told.net, aside.contains(id));
            let with_another = told.parent.is_some_and(|parent| {
                gone_seen.contains(&parent) && aside.contains(&parent) == out
            });
            if !with_another {
                lists.removed.push(match out {
                    true => Change::StreamOut { id },
                    false => Change::Remove { id },
                });
            }
        }
        for id in &gone {
            let told = view.told.remove(id);
            if let Some(told) = told.filter(|_| aside.contains(id)) {
                view.out.insert(*id, told);
                view.streams.out(*id);
                // What refers to it is told so again when it is back.
                if let Some(holders) = view.referring.remove(id) {
                    view.unresolved.entry(*id).or_default().extend(holders);
                }
            } else {
                view.out.remove(id);
                view.referring.remove(id);
            }
        }
        if !view.unresolved.is_empty() {
            view.unresolved
                .retain(|target, _| model.is_destroyed(*target) == Ok(false));
        }

        let mut changes = lists.made;
        changes.extend(lists.new_sets);
        changes.extend(lists.assembled);
        changes.extend(lists.attached);
        changes.extend(lists.old_sets);
        changes.extend(lists.removed);
        let own = view
            .player
            .and_then(|player| Some((player, view.name(player)?)));
        if let Some((player, net)) = own {
            let said = word::take_said(model, player);
            changes.extend(
                said.iter()
                    .map(|word| told::change(net, word, |id| view.name(id))),
            );
        }
        changes
    }

    /// Looks at an instance this client is told of and at everything under it:
    /// makes what the client lacks, and moves what it has under another parent.
    fn enter(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        top: InstanceId,
        lists: &mut Lists,
    ) {
        let root = model.root();
        let mut stack = vec![top];
        while let Some(id) = stack.pop() {
            let Ok(Some(parent)) = model.parent(id) else {
                continue;
            };
            let parent = Some(parent).filter(|parent| *parent != root);
            if let Some(told) = view.told.get_mut(&id) {
                // What is under an instance the client has did not change by this.
                if told.parent != parent {
                    told.parent = parent;
                    if let Some(parent) = parent {
                        lists.attached.push(Change::Parent {
                            id: told.net,
                            parent: self.name(parent),
                        });
                    }
                }
                continue;
            }
            if !view.whole && (self.hidden(model, view, id) || self.is_out(view, id)) {
                continue;
            }
            let net = self.name(id);
            let class = model
                .class_name(id)
                .map(|class| class.to_string())
                .unwrap_or_default();
            match parent {
                None => lists.made.push(Change::Service { id: net, class }),
                Some(parent) => {
                    lists.made.push(Change::Create { id: net, class });
                    let change = Change::Parent {
                        id: net,
                        parent: self.name(parent),
                    };
                    if lists.fresh_seen.contains(&parent) {
                        lists.assembled.push(change);
                    } else {
                        lists.attached.push(change);
                    }
                }
            }
            view.told.insert(id, Told { net, parent });
            view.out.remove(&id);
            lists.fresh.push(id);
            lists.fresh_seen.insert(id);
            let children = model.children(id).unwrap_or_default();
            stack.extend(children.into_iter().rev());
        }
    }

    /// The wire form of a property's value for this client, or `None` if the client
    /// is not told it. `fresh` says the instance is being made for the client.
    fn wire(
        &mut self,
        model: &DataModel,
        view: &mut ClientView,
        id: InstanceId,
        property: &str,
        value: &Value,
        fresh: bool,
    ) -> Option<WireValue> {
        // A running place writes its terrain to the live grid and leaves the property
        // as it was: once it has been written to, the grid as it is now is what
        // crosses.
        let grid;
        let value = match value {
            Value::Bytes(bytes) if property == terrain::GRID => {
                let unwritten = &mut self.unwritten;
                let mut whole = || unwritten.told(model, id, bytes);
                let told = match Streaming::of(model).filter(|_| view.player.is_some()) {
                    // A streaming place tells a player's client the grid near it alone.
                    // A view with no player, as a pack's snapshot, is told all of it.
                    Some(streaming) => self.terrain.told_near(
                        model,
                        id,
                        &mut view.terrain,
                        view.foci.all(model, view.player),
                        streaming,
                        whole,
                    ),
                    None => whole(),
                };
                grid = Value::Bytes(told);
                &grid
            }
            _ => value,
        };
        if view.whole {
            return WireValue::from_value(
                value,
                |target| view.told.get(&target).map(|told| told.net),
                self.encode_other,
            );
        }
        if is_server_source(model, id, property) {
            return None;
        }
        // Which camera is current is each client's own business.
        if property == "CurrentCamera" && class_is(model, id, "Workspace") {
            return None;
        }
        if property == POSE || is_of_this_side(model, id, property, fresh) {
            return None;
        }
        // The client moves the parts of its own character while it lives, so it is
        // told where they are only when they are made. A move the server makes of
        // the root part reaches it as a correction.
        if !fresh && SIMULATED.contains(&property) {
            let owned = view.alive_character(model);
            if owned.is_some_and(|owned| model.is_descendant_of(id, owned).unwrap_or(false)) {
                return None;
            }
        }
        // Nor where the loose parts are that it simulates, but for what the server did.
        if !fresh && MOVED.contains(&property) && view.simulates(id) {
            let again = view.owned.again.remove(&(id, Rc::from(property)));
            if !again {
                return None;
            }
        }
        // Nor which way a character walks that it simulates.
        if !fresh && property == "MoveDirection" && view.leads(id) {
            return None;
        }
        // The state of another player's living character crosses with its stream.
        if !fresh && property == humanoid::STATE {
            let owner = self.streams.humanoids.get(&id);
            if owner.is_some_and(|owner| Some(*owner) != view.player) {
                return None;
            }
        }
        if !view.echo.is_empty() {
            let said = view.echo.remove(&(id, Rc::from(property)));
            if said.as_ref() == Some(value) {
                return None;
            }
        }
        if let Value::Instance(Some(target)) = value {
            let known = view.told.contains_key(target);
            // Of a place that streams, what is known may go out and come back as another.
            if !known || view.units.is_on() {
                let holders = match known {
                    true => &mut view.referring,
                    false => &mut view.unresolved,
                };
                let holders = holders.entry(*target).or_default();
                holders.insert((id, Rc::from(property)));
            }
        }
        WireValue::from_value(
            value,
            |target| view.told.get(&target).map(|told| told.net),
            self.encode_other,
        )
    }
}
