//! Instance streaming: what of `Workspace` a client has by where its player is. What is
//! marked as Studio's is what Studio's client had of the same tree.

use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::streaming::{
    PersistentPlayers, ReplicationFoci, StreamRequest, StreamRequests,
};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{
    Applied, Area, Change, ClientView, Mirror, Replicator, ToClient, ToServer, INSTANCES_PER_TURN,
    STREAM_OUT_SLACK,
};
use placewright_transport::{decode, encode};

const TARGET: f32 = 1024.0;

struct World {
    server: DataModel,
    replicator: Replicator,
    view: ClientView,
    mirror: Mirror,
    client: DataModel,
    player: InstanceId,
    focus: InstanceId,
    now: f64,
    /// What came besides changes, and how many instances the last turn made.
    words: Vec<ToClient>,
    made: usize,
}

fn new_model() -> DataModel {
    DataModel::new(Rc::new(placewright_classdata::class_db()))
}

fn item(model: &mut DataModel, id: InstanceId, property: &str, item: &str) {
    let class = property;
    let number = model.class_db().enum_item(class, item).unwrap().value;
    model
        .set_unchecked(id, property, Value::enum_item(class, number))
        .unwrap();
}

impl World {
    /// A place that streams, and a player whose focus is a part far from everything until
    /// it is [put](Self::go).
    fn new() -> World {
        let mut server = new_model();
        let workspace = server.create_service("Workspace").unwrap();
        for (name, value) in [
            ("StreamingEnabled", Value::Bool(true)),
            ("StreamingMinRadius", Value::Int(64)),
            ("StreamingTargetRadius", Value::Int(1024)),
        ] {
            server.set_unchecked(workspace, name, value).unwrap();
        }
        item(&mut server, workspace, "StreamOutBehavior", "Opportunistic");
        let players = server.create_service("Players").unwrap();
        let player = server.create_unchecked("Player").unwrap();
        server.set_parent(player, Some(players)).unwrap();
        // Kept out of the tree the tests look at.
        let store = server.create_service("ReplicatedStorage").unwrap();
        let focus = server.create_unchecked("Part").unwrap();
        server.set_parent(focus, Some(store)).unwrap();
        server
            .set_unchecked(player, "ReplicationFocus", Value::Instance(Some(focus)))
            .unwrap();
        let mut replicator = Replicator::attach(&mut server);
        replicator.set_other_coder(placewright_classdata::wire::encode_other);
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        let mut view = ClientView::new();
        view.set_player(player);
        World {
            server,
            replicator,
            view,
            mirror,
            client: new_model(),
            player,
            focus,
            now: 0.0,
            words: Vec::new(),
            made: 0,
        }
    }

    fn workspace(&self) -> InstanceId {
        self.server.service("Workspace").unwrap()
    }

    fn add(&mut self, class: &str, name: &str, parent: InstanceId) -> InstanceId {
        let id = self.server.create_unchecked(class).unwrap();
        self.server.set(id, "Name", Value::string(name)).unwrap();
        self.server.set_parent(id, Some(parent)).unwrap();
        id
    }

    fn part(&mut self, name: &str, x: f32, parent: InstanceId) -> InstanceId {
        let id = self.server.create_unchecked("Part").unwrap();
        self.server.set(id, "Name", Value::string(name)).unwrap();
        for (property, value) in [
            ("Anchored", Value::Bool(true)),
            ("Size", Value::Vector3([4.0; 3])),
        ] {
            self.server.set_unchecked(id, property, value).unwrap();
        }
        self.put(id, x);
        self.server.set_parent(id, Some(parent)).unwrap();
        id
    }

    fn model(&mut self, name: &str, mode: &str, parent: InstanceId) -> InstanceId {
        let id = self.add("Model", name, parent);
        item(&mut self.server, id, "ModelStreamingMode", mode);
        id
    }

    fn put(&mut self, part: InstanceId, x: f32) {
        let at = Value::CFrame(CFrame::from_position([x, 0.0, 0.0]));
        self.server.set_unchecked(part, "CFrame", at).unwrap();
    }

    fn go(&mut self, x: f32) {
        self.put(self.focus, x);
    }

    /// One turn of the server, with all of it applied by the client.
    fn turn(&mut self) -> Vec<Applied> {
        self.now += 1.0 / 60.0;
        self.replicator.gather(&mut self.server, [&mut self.view]);
        self.replicator
            .stream(&self.server, &mut self.view, self.now);
        let changes = self.replicator.changes(&self.server, &mut self.view);
        let is_new = |change: &&Change| matches!(change, Change::Create { .. });
        self.made = changes.iter().filter(is_new).count();
        let mut applied = Vec::new();
        for message in ToClient::batches(changes) {
            let ToClient::Changes { changes, .. } = decode(&encode(&message).unwrap()).unwrap()
            else {
                panic!("not changes");
            };
            for change in changes {
                applied.push(self.mirror.apply(&mut self.client, change).unwrap());
            }
        }
        self.replicator.terrain(&self.server);
        self.replicator
            .terrain_for(&self.server, &mut self.view, self.now);
        let (words, persistent) = self.replicator.streamed(&self.server, &mut self.view);
        assert_eq!(persistent, words.contains(&ToClient::PersistentLoaded));
        for word in words {
            assert_eq!(decode::<ToClient>(&encode(&word).unwrap()).unwrap(), word);
            self.words.push(word);
        }
        self.client.take_pending();
        self.server.take_pending();
        applied
    }

    /// Runs turns until everything has come.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.turn();
        }
    }

    /// The names of what the client has under `Workspace`, but for the services' own.
    fn has(&self) -> BTreeSet<String> {
        let Some(workspace) = self.client.service("Workspace") else {
            return BTreeSet::new();
        };
        let all = self.client.descendants(workspace).unwrap();
        all.into_iter()
            .map(|id| self.client.name(id).unwrap().to_string())
            .collect()
    }

    fn assert_has(&self, names: &str) {
        let names: BTreeSet<String> = names.split_whitespace().map(str::to_owned).collect();
        assert_eq!(self.has(), names);
    }

    fn copy(&mut self, id: InstanceId) -> Option<InstanceId> {
        self.mirror.instance(self.replicator.name(id))
    }
}

/// The tree tried in Studio, with what is far at 3000 studs.
fn studio(world: &mut World) {
    let root = world.workspace();
    world.part("near", 30.0, root);
    world.part("far", 3000.0, root);
    let loose = world.model("Nonatomic", "Default", root);
    world.add("StringValue", "NValue", loose);
    world.part("NFar", 3000.0, loose);
    world.part("NNear", 40.0, loose);
    let atomic = world.model("Atomic", "Atomic", root);
    world.add("StringValue", "AValue", atomic);
    world.part("AFar", 3000.0, atomic);
    let half = world.model("AtomicHalf", "Atomic", root);
    world.part("A2Near", 50.0, half);
    world.part("A2Far", 3000.0, half);
    let empty = world.model("AtomicEmpty", "Atomic", root);
    world.add("StringValue", "EValue", empty);
    let kept = world.model("Persistent", "Persistent", root);
    world.part("PFar", 3000.0, kept);
    let players = world.model("PerPlayer", "PersistentPerPlayer", root);
    world.part("PPFar", 3000.0, players);
    let with = world.model("AtomicWithPersistent", "Atomic", root);
    world.part("APFar", 3000.0, with);
    let inner = world.model("InnerPersistent", "Persistent", with);
    world.part("IPFar", 3000.0, inner);
    let with = world.model("NonatomicWithPersistent", "Default", root);
    world.part("NPFar", 3000.0, with);
    let inner = world.model("InnerPersistent2", "Persistent", with);
    world.part("IP2Far", 3000.0, inner);
    let outer = world.part("Outer", 3000.0, root);
    world.add("StringValue", "UnderFar", outer);
    world.part("InnerNear", 60.0, outer);
    let outer = world.part("OuterNear", 70.0, root);
    world.part("InnerFar", 3000.0, outer);
    let long = world.part("Long", 1500.0, root);
    let size = Value::Vector3([2000.0, 4.0, 4.0]);
    world.server.set_unchecked(long, "Size", size).unwrap();
    for x in [1000, 1030, 1200] {
        world.part(&format!("R{x}"), x as f32, root);
    }
}

const STUDIO_NEAR: &str = "Nonatomic NValue NonatomicWithPersistent Long Outer UnderFar \
    InnerNear R1000 NNear near OuterNear InnerPersistent2 IP2Far AtomicWithPersistent APFar \
    InnerPersistent IPFar AtomicEmpty EValue AtomicHalf A2Far A2Near Persistent PFar";

#[test]
fn a_client_has_what_studios_has() {
    let mut world = World::new();
    studio(&mut world);
    world.go(0.0);
    world.settle();
    world.assert_has(STUDIO_NEAR);

    // The far ones come as the player goes there, and the near ones go.
    world.go(3000.0);
    world.settle();
    world.assert_has(
        "Nonatomic NValue NFar NonatomicWithPersistent NPFar InnerPersistent2 IP2Far far Atomic \
         AValue AFar AtomicHalf A2Near A2Far AtomicEmpty EValue Persistent PFar PerPlayer PPFar \
         AtomicWithPersistent APFar InnerPersistent IPFar Outer UnderFar OuterNear InnerFar Long",
    );
    world.go(0.0);
    world.settle();
    world.assert_has(STUDIO_NEAR);
}

#[test]
fn the_first_list_is_what_is_very_near_and_the_rest_follows() {
    let mut world = World::new();
    studio(&mut world);
    world.go(0.0);
    world.turn();
    // The loose models are told whole but for their parts, and nothing else beyond 64.
    world.assert_has(
        "Nonatomic NValue NonatomicWithPersistent near NNear AtomicHalf A2Near A2Far Outer \
         UnderFar InnerNear",
    );
    assert!(!world.words.contains(&ToClient::PersistentLoaded));
    world.turn();
    world.assert_has(STUDIO_NEAR);
    let said = |world: &World| {
        let words = world.words.iter();
        words.filter(|w| **w == ToClient::PersistentLoaded).count()
    };
    assert_eq!(said(&world), 1);
    world.settle();
    assert_eq!(said(&world), 1);
}

#[test]
fn a_place_that_does_not_stream_is_told_whole_and_persistent_at_once() {
    let mut world = World::new();
    studio(&mut world);
    let workspace = world.workspace();
    let off = Value::Bool(false);
    world
        .server
        .set_unchecked(workspace, "StreamingEnabled", off)
        .unwrap();
    world.turn();
    let all = world.server.descendants(workspace).unwrap().len();
    let copy = world.client.service("Workspace").unwrap();
    assert_eq!(world.client.descendants(copy).unwrap().len(), all);
    assert_eq!(world.words, [ToClient::PersistentLoaded]);
}

#[test]
fn what_streams_out_and_in_again_is_the_same_instance() {
    let mut world = World::new();
    let root = world.workspace();
    let near = world.part("near", 30.0, root);
    let value = world.add("StringValue", "Inside", near);
    let holder = world.add("ObjectValue", "Ref", root);
    world
        .server
        .set_unchecked(holder, "Value", Value::Instance(Some(near)))
        .unwrap();
    world.go(0.0);
    world.settle();
    let copy = world.copy(near).unwrap();
    let inside = world.copy(value).unwrap();
    let holder = world.copy(holder).unwrap();
    // The client's own changes: a child it made stays, a property it set does not.
    let mine = world.client.create("StringValue").unwrap();
    world.client.set_parent(mine, Some(copy)).unwrap();
    world
        .client
        .set(copy, "Transparency", Value::Number(0.5))
        .unwrap();
    world
        .server
        .set(near, "Transparency", Value::Number(0.0))
        .unwrap();
    world.settle();
    world
        .client
        .set(copy, "Transparency", Value::Number(0.5))
        .unwrap();

    world.go(5000.0);
    let applied: Vec<Applied> = (0..40).flat_map(|_| world.turn()).collect();
    assert!(applied.contains(&Applied::StreamedOut(copy)));
    assert_eq!(world.client.parent(copy), Ok(None));
    assert_eq!(world.client.parent(inside), Ok(Some(copy)));
    assert_eq!(world.client.is_destroyed(copy), Ok(false));
    assert_eq!(world.client.read(holder).instance("Value"), Some(copy));

    // What is done to it meanwhile is not told, and is so when it is back.
    let name = Value::string("later");
    world.server.set(value, "Value", name.clone()).unwrap();
    assert!(world.turn().is_empty());
    world.go(0.0);
    world.settle();
    let workspace = world.client.service("Workspace").unwrap();
    assert_eq!(world.client.parent(copy), Ok(Some(workspace)));
    assert_eq!(world.client.parent(mine), Ok(Some(copy)));
    assert_eq!(world.client.get(inside, "Value"), Ok(name));
    assert_eq!(world.client.read(copy).number("Transparency", 1.0), 0.0);
}

#[test]
fn one_let_go_of_comes_back_as_another_and_is_referred_to() {
    let mut world = World::new();
    let root = world.workspace();
    let near = world.part("near", 30.0, root);
    let holder = world.add("ObjectValue", "Ref", root);
    world
        .server
        .set_unchecked(holder, "Value", Value::Instance(Some(near)))
        .unwrap();
    world.go(0.0);
    world.settle();
    let old = world.copy(near).unwrap();
    world.go(5000.0);
    world.settle();
    world.client.destroy(old).unwrap();
    world.client.release(old).unwrap();
    world.go(0.0);
    world.settle();
    let new = world.copy(near).unwrap();
    assert_ne!(old, new);
    let holder = world.copy(holder).unwrap();
    assert_eq!(world.client.read(holder).instance("Value"), Some(new));
}

#[test]
fn one_destroyed_or_taken_away_while_out_is_gone_for_good() {
    let mut world = World::new();
    let root = world.workspace();
    let one = world.part("one", 30.0, root);
    let two = world.part("two", 40.0, root);
    let child = world.add("StringValue", "Child", two);
    let three = world.part("three", 50.0, root);
    world.go(0.0);
    world.settle();
    let copies = [one, two, child, three].map(|id| world.copy(id).unwrap());
    world.go(5000.0);
    world.settle();
    world.server.destroy(one).unwrap();
    world.server.destroy(child).unwrap();
    let storage = world.server.create_service("ServerStorage").unwrap();
    world.server.set_parent(three, Some(storage)).unwrap();
    world.settle();
    let gone = copies.map(|id| world.client.is_destroyed(id));
    assert_eq!(gone, [Ok(true), Ok(false), Ok(true), Ok(true)]);
    world.go(0.0);
    world.settle();
    world.assert_has("two");
    // One that goes where everything is told comes from there, wherever the player is.
    let storage = world.server.create_service("ReplicatedStorage").unwrap();
    world.go(5000.0);
    world.settle();
    world.server.set_parent(two, Some(storage)).unwrap();
    world.settle();
    let storage = world.client.service("ReplicatedStorage").unwrap();
    assert_eq!(world.client.parent(copies[1]), Ok(Some(storage)));
}

#[test]
fn loose_parts_that_move_together_come_together() {
    let mut world = World::new();
    let root = world.workspace();
    let mut pair = |names: [&str; 2], joint: &str, first_is_anchored: bool| {
        let one = world.part(names[0], 10.0, root);
        let two = world.part(names[1], 3000.0, root);
        for (part, anchored) in [(one, first_is_anchored), (two, false)] {
            let anchored = Value::Bool(anchored);
            world
                .server
                .set_unchecked(part, "Anchored", anchored)
                .unwrap();
        }
        let ends = if joint == "RopeConstraint" {
            let ends = [one, two].map(|part| world.add("Attachment", "At", part));
            [("Attachment0", ends[0]), ("Attachment1", ends[1])]
        } else {
            [("Part0", one), ("Part1", two)]
        };
        let joint = world.add(joint, "Joint", one);
        for (name, end) in ends {
            let end = Value::Instance(Some(end));
            world.server.set_unchecked(joint, name, end).unwrap();
        }
        two
    };
    let welded = pair(["W1", "W2"], "WeldConstraint", false);
    pair(["R1", "R2"], "RopeConstraint", false);
    pair(["A1", "A2"], "WeldConstraint", true);
    world.go(0.0);
    world.settle();
    // Studio's: a rope holds two together as a weld does, and nothing anchored does.
    world.assert_has("W1 W2 R1 R2 At A1 Joint");
    // It stays until all of it is out of range.
    world.go(3000.0);
    world.settle();
    world.assert_has("W1 W2 R1 R2 At A2 Joint");
    world.go(10_000.0);
    world.settle();
    world.assert_has("");
    // One that comes later comes with what it is welded to.
    let late = world.part("Late", 9_990.0, root);
    let loose = Value::Bool(false);
    world.server.set_unchecked(late, "Anchored", loose).unwrap();
    let weld = world.add("WeldConstraint", "Joint", late);
    for (name, end) in [("Part0", late), ("Part1", welded)] {
        let end = Value::Instance(Some(end));
        world.server.set_unchecked(weld, name, end).unwrap();
    }
    world.turn();
    world.assert_has("W1 W2 Late Joint");
}

#[test]
fn improved_models_come_with_their_first_part_and_go_with_the_last() {
    let mut world = World::new();
    let root = world.workspace();
    item(
        &mut world.server,
        root,
        "ModelStreamingBehavior",
        "Improved",
    );
    let outer = world.model("Outer", "Default", root);
    world.add("StringValue", "Text", outer);
    let inner = world.model("Inner", "Nonatomic", outer);
    let one = world.part("One", 3000.0, inner);
    world.part("Two", 4500.0, outer);
    let scripts = world.model("Scripts", "Default", root);
    world.add("StringValue", "Code", scripts);
    world.go(0.0);
    world.settle();
    world.assert_has("Scripts Code");
    world.go(3000.0);
    world.settle();
    world.assert_has("Scripts Code Outer Text Inner One");
    world.go(4500.0);
    world.settle();
    // The inner model has a part, and none here.
    world.assert_has("Scripts Code Outer Text Two");
    world.go(0.0);
    world.settle();
    world.assert_has("Scripts Code");
    // With its last part gone, a model is nowhere, and everybody has it.
    world.server.destroy(one).unwrap();
    world.settle();
    world.assert_has("Scripts Code");
    let two = world
        .server
        .find_first_child(outer, "Two")
        .unwrap()
        .unwrap();
    world.server.destroy(two).unwrap();
    world.settle();
    world.assert_has("Scripts Code Outer Text Inner");
    // And with a far one again, nobody.
    world.part("Three", 9000.0, inner);
    world.settle();
    world.assert_has("Scripts Code");
}

#[test]
fn a_model_is_persistent_for_the_players_it_was_given() {
    let mut world = World::new();
    let root = world.workspace();
    let model = world.model("Mine", "PersistentPerPlayer", root);
    world.part("Far", 3000.0, model);
    world.go(0.0);
    world.settle();
    world.assert_has("");
    let players = world.server.attached::<PersistentPlayers>(model).unwrap();
    players.add(world.player);
    world.settle();
    world.assert_has("Mine Far");
    players.remove(world.player);
    world.settle();
    world.assert_has("");
}

#[test]
fn a_change_of_mode_streams_a_model_anew() {
    let mut world = World::new();
    let root = world.workspace();
    let model = world.model("Model", "Atomic", root);
    world.part("Near", 10.0, model);
    world.part("Far", 3000.0, model);
    world.go(0.0);
    world.settle();
    world.assert_has("Model Near Far");
    // Studio's: the far part goes at once.
    item(&mut world.server, model, "ModelStreamingMode", "Default");
    world.settle();
    world.assert_has("Model Near");
    item(&mut world.server, model, "ModelStreamingMode", "Atomic");
    world.settle();
    world.assert_has("Model Near Far");
    world.go(8000.0);
    world.settle();
    world.assert_has("");
    item(&mut world.server, model, "ModelStreamingMode", "Persistent");
    world.settle();
    world.assert_has("Model Near Far");
}

#[test]
fn a_players_own_character_is_with_it_wherever_it_is() {
    let mut world = World::new();
    let root = world.workspace();
    let own = world.add("Model", "Own", root);
    world.part("OwnRoot", 6000.0, own);
    let other = world.add("Model", "Other", root);
    world.part("OtherRoot", 6000.0, other);
    world.part("OtherHand", 6900.0, other);
    let players = world.server.service("Players").unwrap();
    let second = world.add("Player", "Second", players);
    for (player, character) in [(world.player, own), (second, other)] {
        let character = Value::Instance(Some(character));
        world
            .server
            .set_unchecked(player, "Character", character)
            .unwrap();
    }
    world.go(0.0);
    world.turn();
    world.assert_has("Own OwnRoot");
    world.settle();
    world.assert_has("Own OwnRoot");
    // Another's comes whole.
    world.go(5000.0);
    world.settle();
    world.assert_has("Own OwnRoot Other OtherRoot OtherHand");
}

#[test]
fn further_foci_and_requests_stream_as_the_first_does() {
    let mut world = World::new();
    let root = world.workspace();
    world.part("Here", 0.0, root);
    world.part("There", 5000.0, root);
    let mark = world.part("Mark", 10_000.0, root);
    world.go(0.0);
    world.settle();
    world.assert_has("Here");
    let foci = world
        .server
        .attached::<ReplicationFoci>(world.player)
        .unwrap();
    foci.add(mark);
    world.settle();
    world.assert_has("Here Mark");
    foci.remove(mark);
    world.settle();
    world.assert_has("Here");

    // A request is answered when it is there, and it stays for 5 seconds, as in Studio.
    let requests = world
        .server
        .attached::<StreamRequests>(world.player)
        .unwrap();
    let done = requests.ask([5000.0, 0.0, 0.0]);
    let asked: Vec<StreamRequest> = requests.take();
    asked
        .into_iter()
        .for_each(|asked| world.view.stream_around(asked));
    assert!(!done.get());
    world.turn();
    assert!(done.get());
    world.assert_has("Here There");
    let from = world.now;
    while world.has().contains("There") {
        world.turn();
        assert!(world.now - from < 6.0);
    }
    assert!(world.now - from > 4.9, "{}", world.now - from);

    // One of the client's is answered by its number.
    let word = ToServer::StreamAround {
        number: 7,
        position: [5000.0, 0.0, 0.0],
    };
    assert_eq!(decode::<ToServer>(&encode(&word).unwrap()).unwrap(), word);
    world.view.stream_around_for_client([5000.0, 0.0, 0.0], 7);
    world.turn();
    assert!(world.words.contains(&ToClient::StreamedAround(7)));
    for word in [ToServer::Paused(true), ToServer::LowMemory(false)] {
        assert_eq!(decode::<ToServer>(&encode(&word).unwrap()).unwrap(), word);
    }
}

#[test]
fn a_turn_sends_so_much_nearest_first_and_says_how_far_it_is() {
    let mut world = World::new();
    let root = world.workspace();
    let count = INSTANCES_PER_TURN * 3;
    for index in 0..count {
        // From 100 studs to 868.
        world.part("Part", 100.0 + index as f32, root);
    }
    world.go(0.0);
    world.turn();
    assert_eq!(world.made, 1 + 1, "the player and its focus alone");
    let radius = |world: &World| match world.words.last() {
        Some(ToClient::Areas(areas)) => areas[0].radius,
        other => panic!("{other:?}"),
    };
    assert_eq!(radius(&world), 64.0);
    world.words.clear();
    world.turn();
    assert_eq!(world.made, INSTANCES_PER_TURN);
    let first = match &world.words[0] {
        ToClient::Areas(areas) => areas[0],
        other => panic!("{other:?}"),
    };
    // The nearest that waits: a part's side is 2 studs nearer than its middle.
    let nearest = 100.0 + INSTANCES_PER_TURN as f32 - 2.0;
    assert_eq!(
        first,
        Area {
            centre: [0.0; 3],
            radius: nearest
        }
    );
    world.turn();
    world.turn();
    assert_eq!(radius(&world), TARGET);
    assert_eq!(world.view.loaded_radius(), Some(TARGET));
    // Nothing more is said while nothing changes.
    world.words.clear();
    world.settle();
    assert_eq!(world.words, []);
}

#[test]
fn a_client_short_of_memory_gives_up_what_is_farthest() {
    let mut world = World::new();
    let root = world.workspace();
    item(&mut world.server, root, "StreamOutBehavior", "LowMemory");
    for x in [10, 300, 700, 1000] {
        world.part(&format!("P{x}"), x as f32, root);
    }
    world.go(0.0);
    world.settle();
    world.assert_has("P10 P300 P700 P1000");
    // What it has stays with it.
    world.go(-900.0);
    world.settle();
    world.assert_has("P10 P300 P700 P1000");
    world.go(0.0);
    world.view.set_low_memory(&world.server, true);
    world.settle();
    world.assert_has("P10 P300 P700");
    for _ in 0..12 {
        world.view.set_low_memory(&world.server, true);
    }
    world.settle();
    world.assert_has("P10");
    world.view.set_low_memory(&world.server, false);
    world.settle();
    world.assert_has("P10 P300 P700 P1000");
}

#[test]
fn a_place_can_stream_ahead_of_the_player() {
    let mut world = World::new();
    let root = world.workspace();
    item(
        &mut world.server,
        root,
        "PredictiveStreamingMode",
        "Enabled",
    );
    world.part("Left", 20.0, root);
    world.part("LeftFar", 500.0, root);
    let spawn = world.part("Plate", 20_000.0, root);
    let pad = world.add("SpawnLocation", "Pad", root);
    world.put(pad, 20_010.0);
    let _ = spawn;
    let character = world.add("Model", "Own", root);
    world.part("HumanoidRootPart", 0.0, character);
    let humanoid = world.add("Humanoid", "Humanoid", character);
    let is = Value::Instance(Some(character));
    let player = world.player;
    world.server.set_unchecked(player, "Character", is).unwrap();
    world.go(0.0);
    world.settle();
    let own = "Own HumanoidRootPart Humanoid";
    world.assert_has(&format!("Left LeftFar {own}"));
    // The place it left by a jump stays for a while, as far as what is very near goes.
    world.go(5000.0);
    world.settle();
    world.assert_has(&format!("Left {own}"));
    for _ in 0..620 {
        world.turn();
    }
    world.assert_has(own);
    // The spawns come as it dies.
    placewright_core::humanoid::set_state(
        &mut world.server,
        humanoid,
        placewright_core::humanoid::HumanoidState::Dead,
    );
    world.settle();
    world.assert_has(&format!("Plate Pad {own}"));
}

/// Numbers that look random and are the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// Whether a client must have an instance and whether it may, by the rules written out: the
/// nearest of the parts that decide of it to the focus at `x`, or none if every client has
/// it. All parts are anchored cubes 4 studs wide.
fn nearest(model: &DataModel, id: InstanceId, x: f32, improved: bool) -> Option<f32> {
    let read = |id| model.read(id);
    let is_part = |id| read(id).is("BasePart");
    let is_model = |id| read(id).is("Model") && !read(id).is("WorldRoot");
    let mode = |id| read(id).item_name("ModelStreamingMode");
    let whole = |id: InstanceId| {
        is_model(id) && matches!(mode(id).as_deref(), Some("Atomic" | "Persistent"))
    };
    let far = |id: InstanceId| {
        let at = read(id).cframe("CFrame").unwrap().position[0];
        ((at - x).abs() - 2.0).max(0.0)
    };
    // From the outermost inwards, whatever lets it through or not.
    let mut path = vec![id];
    while let Ok(Some(parent)) = model.parent(*path.last().unwrap()) {
        path.push(parent);
    }
    let mut decides: Option<InstanceId> = None;
    for at in path.iter().rev() {
        if whole(*at) {
            decides = Some(*at);
            break;
        }
        // A model with no part, nor a whole model, in it goes with what it is in.
        let decided = |id: &InstanceId| is_part(*id) || whole(*id);
        let has_units = || model.descendants(*at).unwrap().iter().any(decided);
        if is_part(*at) || (improved && is_model(*at) && has_units()) {
            decides = Some(*at);
        }
    }
    let decides = decides?;
    // How near the nearest unit in it is; none for one that is always there.
    fn of(
        model: &DataModel,
        id: InstanceId,
        whole: &dyn Fn(InstanceId) -> bool,
        far: &dyn Fn(InstanceId) -> f32,
    ) -> Vec<Option<f32>> {
        let is_part = |id| model.read(id).is("BasePart");
        if whole(id) {
            let under = model.descendants(id).unwrap();
            let always = std::iter::once(id).chain(under.iter().copied()).any(|id| {
                model.read(id).item_name("ModelStreamingMode").as_deref() == Some("Persistent")
            });
            let parts = under.into_iter().filter(|id| is_part(*id));
            let nearest = parts.map(far).fold(f32::INFINITY, f32::min);
            return vec![(!always && nearest.is_finite()).then_some(nearest)];
        }
        let mut all: Vec<Option<f32>> = is_part(id).then(|| Some(far(id))).into_iter().collect();
        for child in model.children(id).unwrap() {
            all.extend(of(model, child, whole, far));
        }
        all
    }
    let units = of(model, decides, &whole, &far);
    if units.is_empty() || units.contains(&None) {
        return None;
    }
    units.into_iter().flatten().reduce(f32::min)
}

#[test]
fn whatever_the_server_does_the_client_has_what_the_rules_say() {
    for improved in [false, true] {
        let mut dice = Dice(0x00c0_ffee);
        let mut world = World::new();
        let root = world.workspace();
        if improved {
            item(
                &mut world.server,
                root,
                "ModelStreamingBehavior",
                "Improved",
            );
        }
        let storage = world.server.create_service("ReplicatedStorage").unwrap();
        let hidden = world.server.create_service("ServerStorage").unwrap();
        let bin = world.add("Folder", "Bin", storage);
        let hidden = world.add("Folder", "Hidden", hidden);
        let mut all: Vec<InstanceId> = Vec::new();
        let mut x = 0.0;
        for round in 0..400 {
            for _ in 0..1 + dice.below(6) {
                all.retain(|id| world.server.is_destroyed(*id) == Ok(false));
                let parent = match dice.below(5) {
                    0 => root,
                    _ if all.is_empty() => root,
                    _ => all[dice.below(all.len())],
                };
                let place = dice.below(9000) as f32 - 4500.0;
                match dice.below(12) {
                    0..=3 => all.push(world.part("Part", place, parent)),
                    4 => all.push(world.add("Folder", "Folder", parent)),
                    5 | 6 => {
                        let mode = ["Default", "Atomic", "Persistent"][dice.below(3)];
                        all.push(world.model("Model", mode, parent));
                    }
                    7 if !all.is_empty() => {
                        let id = all[dice.below(all.len())];
                        if world.server.read(id).is("BasePart") {
                            world.put(id, place);
                        } else if world.server.read(id).is("Model") {
                            let mode = ["Default", "Atomic", "Persistent"][dice.below(3)];
                            item(&mut world.server, id, "ModelStreamingMode", mode);
                        }
                    }
                    8 if !all.is_empty() => {
                        world.server.destroy(all[dice.below(all.len())]).unwrap();
                    }
                    9 | 10 if !all.is_empty() => {
                        let id = all[dice.below(all.len())];
                        let to = match dice.below(6) {
                            0 => bin,
                            1 => hidden,
                            _ => parent,
                        };
                        // Refused if it would be under itself.
                        let _ = world.server.set_parent(id, Some(to));
                    }
                    _ => {
                        x = dice.below(9000) as f32 - 4500.0;
                        world.go(x);
                    }
                }
            }
            world.turn();
            if round % 5 != 0 {
                continue;
            }
            for _ in 0..14 {
                world.turn();
            }
            all.retain(|id| world.server.is_destroyed(*id) == Ok(false));
            for id in all.clone() {
                let within = |of| world.server.is_descendant_of(id, of) == Ok(true);
                let far = if within(hidden) {
                    Some(f32::INFINITY)
                } else if within(bin) {
                    None
                } else {
                    nearest(&world.server, id, x, improved)
                };
                let known = world.view.knows(id);
                let place = format!("round {round}, {}", world.server.full_name(id).unwrap());
                match far {
                    Some(far) if far > TARGET + STREAM_OUT_SLACK => {
                        assert!(!known, "{place} {far}")
                    }
                    Some(far) if far > TARGET => {}
                    _ => assert!(known, "{place} {far:?}"),
                }
                let copy = world.copy(id).filter(|copy| {
                    let root = world.client.root();
                    world.client.is_descendant_of(*copy, root) == Ok(true)
                });
                assert_eq!(copy.is_some(), known, "{place}");
                let Some(copy) = copy else { continue };
                let parent = world.server.parent(id).unwrap().unwrap();
                let parent = world.copy(parent);
                assert_eq!(world.client.parent(copy), Ok(parent), "{place}");
                let at = |model: &DataModel, id| model.read(id).cframe("CFrame");
                assert_eq!(at(&world.client, copy), at(&world.server, id), "{place}");
            }
        }
    }
}
