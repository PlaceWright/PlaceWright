//! The wire form of values and messages, and a tree copied through them.

use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::{
    CFrame, ColorSequenceKeypoint, CustomPhysicalProperties, Font, FontStyle, NumberRange,
    NumberSequenceKeypoint, OtherValue, Rect, UDim, UDim2,
};
use placewright_core::word::{self, Details, Word};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{
    Applied, Change, ClientView, EffectWord, EncodeOther, Mirror, Movement, MovementLimits, NetId,
    RemoteMovement, Replicator, ServerFacts, TeleportWish, ToClient, ToServer, TrackReport,
    Verdict, WireValue, MAX_CHANGES,
};
use placewright_testkit::tree::{model, named};
use placewright_transport::{decode, encode, Channel, FrameError, LOOPBACK_MAX_DATAGRAM};

/// Sends changes as a client receives them: encoded, and decoded again.
fn across(changes: Vec<Change>) -> Vec<Change> {
    let mut arrived = Vec::new();
    for message in ToClient::batches(changes) {
        let bytes = encode(&message).unwrap();
        match decode::<ToClient>(&bytes).unwrap() {
            ToClient::Changes { changes, .. } => arrived.extend(changes),
            other => panic!("{other:?}"),
        }
    }
    arrived
}

/// What the server would tell one client now.
fn told(replicator: &mut Replicator, view: &mut ClientView, server: &mut DataModel) -> Vec<Change> {
    replicator.gather(server, [&mut *view]);
    replicator.changes(server, view)
}

/// One round: what the server would tell the client is applied to the copy.
fn sync(
    replicator: &mut Replicator,
    view: &mut ClientView,
    server: &mut DataModel,
    mirror: &mut Mirror,
    client: &mut DataModel,
) -> Vec<Applied> {
    let changes = across(told(replicator, view, server));
    let applied = changes
        .into_iter()
        .map(|change| mirror.apply(client, change));
    applied.collect::<Result<_, _>>().unwrap()
}

/// A server tree's replicator and one client: its view, its mirror and its tree.
struct Link {
    replicator: Replicator,
    view: ClientView,
    mirror: Mirror,
    client: DataModel,
}

impl Link {
    fn new(server: &mut DataModel) -> Link {
        let mut replicator = Replicator::attach(server);
        replicator.set_other_coder(placewright_classdata::wire::encode_other);
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        Link {
            replicator,
            view: ClientView::new(),
            mirror,
            client: model(),
        }
    }

    fn sync(&mut self, server: &mut DataModel) -> Vec<Applied> {
        sync(
            &mut self.replicator,
            &mut self.view,
            server,
            &mut self.mirror,
            &mut self.client,
        )
    }

    /// The client's instance for one of the server's.
    fn copy(&mut self, id: InstanceId) -> Option<InstanceId> {
        self.mirror.instance(self.replicator.name(id))
    }
}

/// The tree under an instance as text: class, name and every stored property.
fn describe(model: &DataModel, id: InstanceId, depth: usize, out: &mut String) {
    let class = model.class_name(id).unwrap();
    let name = model.name(id).unwrap();
    out.push_str(&format!("{}{class} {name}", "  ".repeat(depth)));
    let mut properties: Vec<_> = model.properties(id).unwrap().collect();
    properties.sort_by_key(|(name, _)| name.to_owned());
    for (name, value) in properties {
        let shown = match value {
            // An instance is named, since its id means nothing in the other tree.
            Value::Instance(Some(target)) => model.full_name(*target).unwrap(),
            other => format!("{other:?}"),
        };
        out.push_str(&format!(" {name}={shown}"));
    }
    out.push('\n');
    for child in model.children(id).unwrap() {
        describe(model, child, depth + 1, out);
    }
}

fn described(model: &DataModel, service: &str) -> String {
    let mut out = String::new();
    describe(model, model.service(service).unwrap(), 0, &mut out);
    out
}

#[test]
fn every_kind_of_value_crosses_unchanged() {
    let values = vec![
        Value::Nil,
        Value::Bool(true),
        Value::Int(-7_000_000_000),
        Value::Number(0.1),
        Value::string("héllo"),
        Value::Bytes(Rc::from(&[0u8, 255, 3][..])),
        Value::Vector2([1.5, -2.0]),
        Value::Vector3([1.0, 2.0, 3.0]),
        Value::CFrame(CFrame::from_orientation([10.0, 20.0, 30.0]).with_position([4.0, 5.0, 6.0])),
        Value::Color3([0.25, 0.5, 1.0]),
        Value::enum_item("Material", 256),
        Value::UDim(UDim {
            scale: 0.5,
            offset: -3,
        }),
        Value::UDim2(UDim2 {
            x: UDim {
                scale: 1.0,
                offset: 2,
            },
            y: UDim {
                scale: 0.0,
                offset: -40,
            },
        }),
        Value::NumberRange(NumberRange { min: 1.0, max: 2.0 }),
        Value::Rect(Rect {
            min: [0.0, 1.0],
            max: [2.0, 3.0],
        }),
        Value::NumberSequence(Rc::from(vec![NumberSequenceKeypoint {
            time: 0.0,
            value: 1.0,
            envelope: 0.5,
        }])),
        Value::ColorSequence(Rc::from(vec![ColorSequenceKeypoint {
            time: 1.0,
            color: [0.1, 0.2, 0.3],
        }])),
        Value::Content(None),
        Value::Content(Some(Rc::from("rbxassetid://1"))),
        Value::Font(Font {
            family: Rc::from("rbxasset://fonts/families/Arial.json"),
            weight: 700,
            style: FontStyle::Italic,
        }),
        Value::PhysicalProperties(None),
        Value::PhysicalProperties(Some(CustomPhysicalProperties {
            density: 1.0,
            friction: 0.3,
            elasticity: 0.5,
            friction_weight: 1.0,
            elasticity_weight: 2.0,
            acoustic_absorption: 0.25,
        })),
    ];
    let mut changes: Vec<Change> = values
        .iter()
        .map(|value| Change::Set {
            id: NetId(9),
            property: "P".to_owned(),
            value: WireValue::from_value(value, |_| None, None).unwrap(),
        })
        .collect();
    for target in [None, Some(NetId(u64::MAX))] {
        changes.push(Change::Set {
            id: NetId(1),
            property: "Adornee".to_owned(),
            value: WireValue::Instance(target),
        });
    }
    // The properties told most often cross by number, and the last of them has one too.
    for property in ["CFrame", "AssemblyLinearVelocity", "Health"] {
        changes.push(Change::Set {
            id: NetId(300),
            property: property.to_owned(),
            value: WireValue::Plain(Value::Bool(true)),
        });
    }
    assert_eq!(across(changes.clone()), changes);

    // A value the core does not decode cannot cross without a coder, nor with one
    // that does not know what is in it.
    let opaque = Value::Other(OtherValue::new("BrickColor", 194u16));
    assert_eq!(WireValue::from_value(&opaque, |_| None, None), None);
    let coder = Some(placewright_classdata::wire::encode_other as EncodeOther);
    assert_eq!(WireValue::from_value(&opaque, |_| None, coder), None);
}

#[test]
fn every_message_crosses_unchanged_and_a_damaged_one_is_rejected() {
    let to_client = [
        ToClient::Changes {
            changes: vec![
                Change::Service {
                    id: NetId(1),
                    class: "Workspace".to_owned(),
                },
                Change::Create {
                    id: NetId(2),
                    class: "Part".to_owned(),
                },
                Change::Parent {
                    id: NetId(2),
                    parent: NetId(1),
                },
                Change::Remove { id: NetId(2) },
            ],
            last: true,
        },
        ToClient::LocalPlayer {
            player: NetId(7),
            server: ServerFacts {
                job: "job".to_owned(),
                game: 5,
                place: 9_876_543_210_123,
                private_server: "id".to_owned(),
                arrived: true,
            },
        },
        ToClient::Correct {
            correction: 3,
            root: NetId(8),
            cframe: CFrame::from_position([4.0, 5.0, 6.0]),
        },
        ToClient::Moved(RemoteMovement {
            sequence: 11,
            time: 12.25,
            root: NetId(9),
            cframe: CFrame::from_position([7.0, 8.0, 9.0]),
            velocity: [16.0, 0.0, -2.0],
            rest: false,
        }),
        ToClient::States {
            humanoid: NetId(10),
            states: vec![HumanoidState::Landed.number()],
        },
        ToClient::Animation {
            animator: NetId(11),
            tracks: vec![TrackReport {
                key: 3,
                animation: "placewright://animations/idle".to_owned(),
                playing: false,
                looped: true,
                priority: 0,
                time: 1.0,
                speed: 1.0,
                weight: 0.25,
                target: 0.0,
                fade_rate: 10.0,
                parameters: vec![("Speed".into(), WireValue::Plain(Value::Number(4.0)))],
            }],
        },
    ];
    let asked = [
        EffectWord::Emit(16),
        EffectWord::Clear,
        EffectWord::TextureOffset(-0.5),
    ];
    let asked = asked.map(|word| ToClient::Effect {
        effect: NetId(12),
        word,
    });
    let owned = [
        ToClient::Own {
            group: 4,
            epoch: 2,
            parts: vec![NetId(5), NetId(500), NetId(u64::MAX)],
        },
        ToClient::Disown { group: 4 },
    ];
    let to_client = [&to_client[..], &asked, &owned].concat();
    let words = placewright_replication::teleport::samples();
    let words = words.into_iter().map(ToClient::Teleport);
    for message in to_client.iter().chain(&words.collect::<Vec<_>>()) {
        assert_eq!(
            &decode::<ToClient>(&encode(message).unwrap()).unwrap(),
            message
        );
    }
    let to_server = [
        ToServer::Join {
            build_id: "build-7".to_owned(),
            ticket: vec![1, 2, 3, 250],
            data: vec![7],
            locale: "de-at".to_owned(),
            platform: 2,
        },
        ToServer::Teleport(TeleportWish {
            place: 9_876_543_210_123,
            job: "job".to_owned(),
            spawn: "North".to_owned(),
            data: vec![7],
        }),
        ToServer::Moved(Movement {
            sequence: 9,
            correction: 2,
            root: NetId(3),
            cframe: CFrame::from_position([1.0, 2.0, 3.0]),
            velocity: [0.5, -1.0, 16.0],
            move_direction: [0.0, 0.0, -1.0],
        }),
        ToServer::Humanoid {
            humanoid: NetId(4),
            states: vec![
                HumanoidState::Jumping.number(),
                HumanoidState::Freefall.number(),
            ],
            floor_material: 256,
            jump: true,
        },
        ToServer::Animation {
            animator: NetId(5),
            tracks: vec![TrackReport {
                key: 1,
                animation: "placewright://animations/walk".to_owned(),
                playing: true,
                looped: true,
                priority: 2,
                time: 0.25,
                speed: 1.5,
                weight: 0.5,
                target: 1.0,
                fade_rate: 6.5,
                parameters: Vec::new(),
            }],
        },
    ];
    for message in &to_server {
        assert_eq!(
            &decode::<ToServer>(&encode(message).unwrap()).unwrap(),
            message
        );
    }

    // The movement a client says every frame is a small datagram.
    let moved = |message: &&ToServer| matches!(message, ToServer::Moved { .. });
    let movement = encode(to_server.iter().find(moved).unwrap()).unwrap();
    assert_eq!(movement.len(), 64);
    assert!(movement.len() <= LOOPBACK_MAX_DATAGRAM);
    // So is the movement of another player's character the server tells.
    let remote = encode(&to_client[3]).unwrap();
    assert_eq!(remote.len(), 57);
    assert_eq!(to_client[3].channel(), Channel::Unreliable);

    let mut bytes = movement;
    bytes[10] ^= 0x40;
    let damaged = decode::<ToServer>(&bytes);
    assert!(
        matches!(damaged, Err(FrameError::Checksum { .. })),
        "{damaged:?}"
    );
    // A message cut short inside its payload, with a checksum that fits.
    let cut = ToClient::Changes {
        changes: Vec::new(),
        last: true,
    };
    let mut bytes = encode(&cut).unwrap();
    bytes[7] = 1;
    let end = bytes.len() - 4;
    let crc = crc32fast::hash(&bytes[..end]);
    bytes[end..].copy_from_slice(&crc.to_le_bytes());
    let short = decode::<ToClient>(&bytes);
    assert!(matches!(short, Err(FrameError::Payload(_))), "{short:?}");
}

#[test]
fn a_long_list_crosses_in_several_messages_and_only_the_last_is_marked() {
    let changes: Vec<Change> = (0..MAX_CHANGES as u64 * 2 + 5)
        .map(|id| Change::Remove { id: NetId(id) })
        .collect();
    let batches = ToClient::batches(changes.clone());
    let marks: Vec<bool> = batches
        .iter()
        .map(|batch| matches!(batch, ToClient::Changes { last: true, .. }))
        .collect();
    assert_eq!(marks, [false, false, true]);
    assert_eq!(across(changes.clone()), changes);
    assert!(ToClient::batches(Vec::new()).is_empty());
}

#[test]
fn a_tree_is_copied_and_then_kept_up_to_date() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let lighting = server.create_service("Lighting").unwrap();
    server
        .set(lighting, "ClockTime", Value::Number(14.5))
        .unwrap();
    let folder = named(&mut server, "Model", "Thing", workspace);
    let part = named(&mut server, "Part", "Block", folder);
    server
        .set(part, "Size", Value::Vector3([4.0, 1.0, 2.0]))
        .unwrap();
    server.set(part, "Anchored", Value::Bool(true)).unwrap();
    server
        .set(folder, "PrimaryPart", Value::Instance(Some(part)))
        .unwrap();
    // The server's own: never told.
    let storage = server.create_service("ServerStorage").unwrap();
    let hidden = named(&mut server, "Part", "Hidden", storage);
    let scripts = server.create_service("ServerScriptService").unwrap();
    named(&mut server, "Script", "Secret", scripts);
    // A reference to an instance the client does not have crosses as none.
    let value = named(&mut server, "ObjectValue", "Pointer", workspace);
    server
        .set(value, "Value", Value::Instance(Some(hidden)))
        .unwrap();
    // The source of a server script stays; a client script's goes.
    for (name, class, context) in [
        ("Server", "Script", 0),
        ("Local", "LocalScript", 0),
        ("Client", "Script", 2),
    ] {
        let script = named(&mut server, class, name, workspace);
        server
            .set_unchecked(script, "Source", Value::string("print(1)"))
            .unwrap();
        server
            .set_unchecked(
                script,
                "RunContext",
                Value::enum_item("RunContext", context),
            )
            .unwrap();
    }

    let mut link = Link::new(&mut server);
    link.sync(&mut server);
    let client = &link.client;

    assert!(client.service("ServerStorage").is_none());
    assert!(client.service("ServerScriptService").is_none());
    assert_eq!(
        described(client, "Lighting"),
        described(&server, "Lighting")
    );
    let as_told = |server: &DataModel| {
        described(server, "Workspace")
            .replace("Value=ServerStorage.Hidden", "Value=Instance(None)")
            .replace("Script Server Source=String(\"print(1)\")", "Script Server")
    };
    let expected = as_told(&server);
    assert_eq!(described(client, "Workspace"), expected);

    // Nothing changed: nothing is told.
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());

    // A property, a move, a new subtree and a removal.
    server
        .set(part, "Transparency", Value::Number(0.5))
        .unwrap();
    server.set_parent(value, Some(folder)).unwrap();
    let group = server.create("Model").unwrap();
    let inner = named(&mut server, "Part", "Inner", group);
    server
        .set(group, "PrimaryPart", Value::Instance(Some(inner)))
        .unwrap();
    server.set_parent(group, Some(workspace)).unwrap();
    let applied = link.sync(&mut server);
    let client = &link.client;
    // The new subtree was whole before it went under `Workspace`.
    let client_workspace = client.service("Workspace").unwrap();
    let attached = applied.iter().position(|applied| {
        matches!(applied, Applied::Parented { parent, .. } if *parent == client_workspace)
    });
    let last_new = applied
        .iter()
        .rposition(|applied| matches!(applied, Applied::Created(_)));
    assert!(attached > last_new);
    let inner_at = applied.iter().position(|applied| {
        matches!(applied, Applied::Parented { parent, .. } if *parent != client_workspace
            && client.name(*parent).unwrap().as_ref() == "Model")
    });
    assert!(inner_at < attached);
    assert_eq!(described(client, "Workspace"), as_told(&server));

    // Destroying a subtree is told as one removal, and the copy forgets all of it.
    let before = link.mirror.len();
    server.destroy(folder).unwrap();
    let changes = told(&mut link.replicator, &mut link.view, &mut server);
    assert!(
        matches!(&changes[..], [Change::Remove { .. }]),
        "{changes:?}"
    );
    for change in changes {
        link.mirror.apply(&mut link.client, change).unwrap();
    }
    assert_eq!(link.mirror.len(), before - 3);
    assert_eq!(link.view.len(), link.mirror.len());
    let got = described(&link.client, "Workspace");
    assert!(!got.contains("Thing") && got.contains("Inner"), "{got}");
    assert_eq!(got, as_told(&server));
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());
}

#[test]
fn a_change_is_told_however_it_was_made_and_only_as_it_ended() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let part = named(&mut server, "Part", "Block", workspace);
    let mut link = Link::new(&mut server);
    link.sync(&mut server);
    let name = link.replicator.name(part);

    // A quiet set, as a simulation makes, queues no event and is told all the same.
    let there = Value::CFrame(CFrame::from_position([1.0, 2.0, 3.0]));
    server.set_quietly(part, "CFrame", there.clone()).unwrap();
    assert!(!server.has_pending());
    // Set many times in a turn, a property is told once, as it is at the end.
    for step in 0..5 {
        let value = Value::Number(f64::from(step) / 10.0);
        server.set(part, "Transparency", value).unwrap();
    }
    server.set(part, "Name", Value::string("Renamed")).unwrap();
    let changes = told(&mut link.replicator, &mut link.view, &mut server);
    let set = |property: &str, value: Value| Change::Set {
        id: name,
        property: property.to_owned(),
        value: WireValue::Plain(value),
    };
    let expected = [
        set("CFrame", there),
        set("Transparency", Value::Number(0.4)),
        set("Name", Value::string("Renamed")),
    ];
    assert_eq!(changes, expected);

    // Moved away and back within a turn, an instance has not moved; one made and
    // destroyed within a turn was never there.
    let folder = named(&mut server, "Folder", "Short", workspace);
    server.set_parent(part, Some(folder)).unwrap();
    server.set_parent(part, Some(workspace)).unwrap();
    server.destroy(folder).unwrap();
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());

    // Out of what clients are told of and back: removed, and then made again.
    let storage = server.create_service("ServerStorage").unwrap();
    server.set_parent(part, Some(storage)).unwrap();
    link.sync(&mut server);
    assert_eq!(link.copy(part), None);
    assert!(!described(&link.client, "Workspace").contains("Renamed"));
    server
        .set(part, "Transparency", Value::Number(0.9))
        .unwrap();
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());
    server.set_parent(part, Some(workspace)).unwrap();
    link.sync(&mut server);
    assert_eq!(
        described(&link.client, "Workspace"),
        described(&server, "Workspace")
    );
}

#[test]
fn a_subtree_built_from_the_bottom_up_arrives_whole() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let mut link = Link::new(&mut server);
    link.sync(&mut server);

    // The child goes under its parent before the parent goes under `Workspace`,
    // and the grandparent last: the journal has the deepest first.
    let (top, middle) = (
        server.create("Model").unwrap(),
        server.create("Model").unwrap(),
    );
    let leaf = named(&mut server, "Part", "Leaf", middle);
    server.set_parent(middle, Some(top)).unwrap();
    server
        .set(top, "PrimaryPart", Value::Instance(Some(leaf)))
        .unwrap();
    server.set_parent(top, Some(workspace)).unwrap();

    let applied = link.sync(&mut server);
    let kinds: Vec<&str> = applied
        .iter()
        .map(|applied| match applied {
            Applied::Created(_) => "made",
            Applied::Set { .. } => "set",
            Applied::Parented { .. } => "parent",
            Applied::Removed(_) => "removed",
            Applied::StreamedOut(_) => "out",
            Applied::Heard => "heard",
        })
        .collect();
    // Three made, the leaf's name and the reference to it, and then the parents:
    // the two inside first, `Workspace` last.
    let expected = [
        "made", "made", "made", "set", "set", "parent", "parent", "parent",
    ];
    assert_eq!(kinds, expected);
    let client_workspace = link.client.service("Workspace").unwrap();
    let last = applied.last().unwrap();
    assert!(
        matches!(last, Applied::Parented { parent, .. } if *parent == client_workspace),
        "{last:?}"
    );
    assert_eq!(
        described(&link.client, "Workspace"),
        described(&server, "Workspace")
    );
}

#[test]
fn a_reference_to_an_instance_that_is_told_later_is_told_again() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let storage = server.create_service("ServerStorage").unwrap();
    let hidden = named(&mut server, "Part", "Hidden", storage);
    let pointer = named(&mut server, "ObjectValue", "Pointer", workspace);
    let value = Value::Instance(Some(hidden));
    server.set(pointer, "Value", value).unwrap();

    let mut link = Link::new(&mut server);
    link.sync(&mut server);
    let copy = link.copy(pointer).unwrap();
    let none = Value::Instance(None);
    assert_eq!(link.client.get(copy, "Value").unwrap(), none);

    // The instance comes into what the client is told of. The property was not
    // set again, and the client hears what it refers to all the same.
    server.set_parent(hidden, Some(workspace)).unwrap();
    link.sync(&mut server);
    let target = link.copy(hidden);
    assert!(target.is_some());
    let now = link.client.get(copy, "Value").unwrap();
    assert_eq!(now, Value::Instance(target));
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());
}

#[test]
fn each_client_has_its_own_camera() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let camera = named(&mut server, "Camera", "Camera", workspace);
    named(&mut server, "Part", "UnderTheCamera", camera);
    let current = Value::Instance(Some(camera));
    server.set(workspace, "CurrentCamera", current).unwrap();
    server
        .set(workspace, "Gravity", Value::Number(50.0))
        .unwrap();
    // A camera anywhere else is an instance like any other.
    let gui = server.create_service("StarterGui").unwrap();
    let frame = named(&mut server, "ViewportFrame", "View", gui);
    let inner = named(&mut server, "Camera", "ViewCamera", frame);
    let value = Value::Instance(Some(inner));
    server.set(frame, "CurrentCamera", value).unwrap();

    let mut link = Link::new(&mut server);
    // The client has made its own before anything arrives.
    let client_workspace = link.client.create_service("Workspace").unwrap();
    let own = named(&mut link.client, "Camera", "Camera", client_workspace);
    let own_value = Value::Instance(Some(own));
    let set = link
        .client
        .set(client_workspace, "CurrentCamera", own_value.clone());
    set.unwrap();

    link.sync(&mut server);
    assert_eq!(link.copy(camera), None);
    let children = link.client.children(client_workspace).unwrap();
    assert_eq!(children, [own]);
    let current = link.client.get(client_workspace, "CurrentCamera").unwrap();
    assert_eq!(current, own_value);
    let gravity = link.client.get(client_workspace, "Gravity").unwrap();
    assert_eq!(gravity, Value::Number(50.0));
    assert_eq!(
        described(&link.client, "StarterGui"),
        described(&server, "StarterGui")
    );

    // Whatever the server does with its camera stays there.
    let moved = Value::CFrame(CFrame::from_position([5.0, 5.0, 5.0]));
    server.set(camera, "CFrame", moved).unwrap();
    let second = named(&mut server, "Camera", "Second", workspace);
    let value = Value::Instance(Some(second));
    server.set(workspace, "CurrentCamera", value).unwrap();
    server.destroy(camera).unwrap();
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());
}

#[test]
fn what_is_one_players_alone_is_told_to_that_player_alone() {
    let mut server = model();
    let players = server.create_service("Players").unwrap();
    let workspace = server.create_service("Workspace").unwrap();
    let mut made = Vec::new();
    for name in ["Ada", "Bob"] {
        let player = named(&mut server, "Player", name, players);
        for class in ["PlayerGui", "PlayerScripts", "Backpack"] {
            let container = named(&mut server, class, class, player);
            named(&mut server, "Folder", "Inside", container);
        }
        made.push(player);
    }
    let (ada, bob) = (made[0], made[1]);
    let backpack = server.find_first_child(ada, "Backpack").unwrap().unwrap();

    let mut replicator = Replicator::attach(&mut server);
    let (mut hers, mut his) = (ClientView::new(), ClientView::new());
    hers.set_player(ada);
    his.set_player(bob);
    let (mut her_mirror, mut his_mirror) = (Mirror::new(), Mirror::new());
    let (mut her_tree, mut his_tree) = (model(), model());
    let mut round = |server: &mut DataModel, replicator: &mut Replicator| {
        replicator.gather(server, [&mut hers, &mut his]);
        let mut counts = Vec::new();
        for (view, mirror, tree) in [
            (&mut hers, &mut her_mirror, &mut her_tree),
            (&mut his, &mut his_mirror, &mut his_tree),
        ] {
            let changes = across(replicator.changes(server, view));
            counts.push(changes.len());
            for change in changes {
                mirror.apply(tree, change).unwrap();
            }
        }
        (
            counts,
            described(&her_tree, "Players"),
            described(&his_tree, "Players"),
        )
    };

    let (_, her_players, his_players) = round(&mut server, &mut replicator);
    let whole = "  Player Ada\n    PlayerGui PlayerGui\n      Folder Inside\n    \
                 PlayerScripts PlayerScripts\n      Folder Inside\n    Backpack Backpack\n      \
                 Folder Inside\n";
    let her_expected = format!("Players Players\n{whole}  Player Bob\n");
    assert_eq!(her_players, her_expected);
    let his_expected = format!(
        "Players Players\n  Player Ada\n{}",
        whole.replace("Ada", "Bob")
    );
    assert_eq!(his_players, his_expected);

    // A tool comes into her backpack, is changed there, and leaves for `Workspace`:
    // he hears of it only once it is out.
    let tool = named(&mut server, "Tool", "Sword", backpack);
    let (counts, hers_now, his_now) = round(&mut server, &mut replicator);
    assert!(counts[0] > 0 && counts[1] == 0, "{counts:?}");
    assert!(hers_now.contains("Tool Sword") && his_now == his_expected);
    server.set(tool, "Enabled", Value::Bool(false)).unwrap();
    let (counts, _, _) = round(&mut server, &mut replicator);
    assert_eq!(counts, [1, 0]);
    server.set_parent(tool, Some(workspace)).unwrap();
    let (counts, hers_now, his_now) = round(&mut server, &mut replicator);
    // One move for her; for him the tool is made: created, named, set and put.
    assert_eq!(counts, [1, 4]);
    assert!(!hers_now.contains("Sword") && his_now == his_expected);
    assert_eq!(
        described(&his_tree, "Workspace"),
        described(&her_tree, "Workspace")
    );
    assert_eq!(
        described(&his_tree, "Workspace"),
        described(&server, "Workspace")
    );
}

#[test]
fn what_the_host_skips_is_told_to_nobody() {
    fn skipped(model: &DataModel, id: InstanceId) -> bool {
        model.name(id).is_ok_and(|name| &*name == "Skipped")
    }
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let skip = named(&mut server, "Folder", "Skipped", workspace);
    let under = named(&mut server, "Part", "Under", skip);
    named(&mut server, "Folder", "Kept", workspace);

    let mut link = Link::new(&mut server);
    link.replicator.set_skip(skipped);
    link.sync(&mut server);
    let expected = "Workspace Workspace\n  Folder Kept\n";
    assert_eq!(described(&link.client, "Workspace"), expected);

    // Nothing done to it or under it is told, and a later one is not either.
    server.set(under, "Anchored", Value::Bool(true)).unwrap();
    named(&mut server, "Part", "More", skip);
    let later = named(&mut server, "Folder", "Skipped", workspace);
    named(&mut server, "Part", "Under", later);
    server.destroy(skip).unwrap();
    assert!(told(&mut link.replicator, &mut link.view, &mut server).is_empty());
}

#[test]
fn a_value_the_core_does_not_decode_crosses_through_the_hosts_coder() {
    use rbx_types::{BrickColor, Variant, Vector3int16};
    let mut server = model();
    let teams = server.create_service("Teams").unwrap();
    let team = named(&mut server, "Team", "Red", teams);
    let colour = Variant::BrickColor(BrickColor::from_number(21).unwrap());
    let values = [
        ("TeamColor", colour),
        (
            "NotAProperty",
            Variant::Vector3int16(Vector3int16::new(1, -2, 3)),
        ),
    ];
    for (property, variant) in &values {
        let value = placewright_classdata::opaque(variant);
        assert!(matches!(value, Value::Other(_)));
        server.set_unchecked(team, property, value).unwrap();
    }
    // One no coder writes: a reference kept undecoded, which names an instance of
    // the file it came from.
    let lost = placewright_classdata::opaque(&Variant::Ref(rbx_types::Ref::new()));
    server.set_unchecked(team, "AlsoNot", lost).unwrap();

    let mut link = Link::new(&mut server);
    link.sync(&mut server);
    let copy = link.copy(team).unwrap();
    let arrived: Vec<(&str, Variant)> = link
        .client
        .properties(copy)
        .unwrap()
        .map(|(name, value)| {
            let Value::Other(other) = value else {
                panic!("{name} is {value:?}");
            };
            let variant = placewright_classdata::other_variant(other).unwrap();
            (name, variant.clone())
        })
        .collect();
    let mut expected = values.to_vec();
    expected.sort_by_key(|(name, _)| *name);
    assert_eq!(arrived, expected);

    // Without a coder none of them is told, and the rest of the instance still is.
    let mut bare = Replicator::attach(&mut server);
    let changes = bare.changes(&server, &mut ClientView::new());
    let sets = changes
        .iter()
        .filter(|change| matches!(change, Change::Set { .. }));
    assert_eq!(sets.count(), 1);
}

/// A server tree with one player and its character: the player, the root part, a
/// second part and the `Humanoid`.
fn with_character(server: &mut DataModel) -> (InstanceId, InstanceId, InstanceId, InstanceId) {
    let workspace = server.create_service("Workspace").unwrap();
    let players = server.create_service("Players").unwrap();
    let player = named(server, "Player", "Ada", players);
    let character = named(server, "Model", "Ada", workspace);
    let root = named(server, "Part", "HumanoidRootPart", character);
    let head = named(server, "Part", "Head", character);
    let humanoid = named(server, "Humanoid", "Humanoid", character);
    server
        .set(player, "Character", Value::Instance(Some(character)))
        .unwrap();
    (player, root, head, humanoid)
}

/// A movement of the root part to `at`, said as the client's `sequence`th, after
/// `correction` corrections.
fn movement(root: NetId, sequence: u32, correction: u32, at: [f32; 3]) -> Movement {
    Movement {
        sequence,
        correction,
        root,
        cframe: CFrame::from_position(at),
        velocity: [0.0, 0.0, -16.0],
        move_direction: [0.0, 0.0, -1.0],
    }
}

#[test]
fn a_client_moves_only_the_root_of_its_own_character() {
    let mut server = model();
    let (player, root, head, humanoid) = with_character(&mut server);
    let workspace = server.service("Workspace").unwrap();
    let other = named(&mut server, "Part", "Other", workspace);
    let limits = MovementLimits::default();
    let to = [1.0, 2.0, 3.0];
    let said = |sequence| movement(NetId(1), sequence, 0, to);

    let mut view = ClientView::new();
    // Before it has a player, nothing is the client's.
    let verdict = view.accept_movement(&mut server, root, &said(1), &limits, 0.0);
    assert_eq!(verdict, Verdict::NotOwned);
    view.set_player(player);
    for part in [other, head] {
        let verdict = view.accept_movement(&mut server, part, &said(1), &limits, 0.0);
        assert_eq!(verdict, Verdict::NotOwned);
    }
    let mut nowhere = said(1);
    nowhere.cframe.position[0] = f32::NAN;
    let verdict = view.accept_movement(&mut server, root, &nowhere, &limits, 0.0);
    assert_eq!(verdict, Verdict::Refused);
    let mut spinning = said(2);
    spinning.velocity[1] = f32::INFINITY;
    let verdict = view.accept_movement(&mut server, root, &spinning, &limits, 0.0);
    assert_eq!(verdict, Verdict::Refused);

    let verdict = view.accept_movement(&mut server, root, &said(3), &limits, 0.0);
    assert_eq!(verdict, Verdict::Taken(Some(humanoid)));
    assert_eq!(
        server.get(root, "CFrame").unwrap(),
        Value::CFrame(CFrame::from_position(to))
    );
    assert_eq!(
        server.get(root, humanoid::ROOT_VELOCITY).unwrap(),
        Value::Vector3([0.0, 0.0, -16.0])
    );
    assert_eq!(
        server.get(humanoid, "MoveDirection").unwrap(),
        Value::Vector3([0.0, 0.0, -1.0])
    );
    assert_eq!(
        server.get(other, "CFrame").unwrap(),
        Value::CFrame(CFrame::IDENTITY)
    );
    // Nothing listens, so nothing is queued.
    assert!(!server.has_pending() || server.take_pending().is_empty());

    // A late or repeated one is dropped, and so is one of a dead character.
    for sequence in [3, 2] {
        let late = movement(NetId(1), sequence, 0, [1.0, 2.0, 2.5]);
        let verdict = view.accept_movement(&mut server, root, &late, &limits, 0.0);
        assert_eq!(verdict, Verdict::Stale);
    }
    humanoid::set_state(&mut server, humanoid, HumanoidState::Dead);
    let verdict = view.accept_movement(&mut server, root, &said(4), &limits, 0.0);
    assert_eq!(verdict, Verdict::Stale);
}

#[test]
fn a_movement_beyond_the_limits_is_refused_and_the_client_put_back() {
    let mut server = model();
    let (player, root, _, humanoid) = with_character(&mut server);
    let start = CFrame::from_position([0.0, 3.0, 0.0]);
    server.set(root, "CFrame", Value::CFrame(start)).unwrap();
    server
        .set(humanoid, "WalkSpeed", Value::Number(16.0))
        .unwrap();
    let mut replicator = Replicator::attach(&mut server);
    let mut view = ClientView::new();
    view.set_player(player);
    replicator.changes(&server, &mut view);
    // A character the client has just been told of is where it was told it is.
    assert_eq!(view.correction(&server), None);

    let limits = MovementLimits::default();
    let name = replicator.name(root);
    let mut sequence = 0;
    let mut say = |view: &mut ClientView, server: &mut DataModel, at, time, correction| {
        sequence += 1;
        let said = movement(name, sequence, correction, at);
        view.accept_movement(server, root, &said, &limits, time)
    };
    // The first is allowed a second at most, and the time slack: at walk speed 16
    // that is (16 * 2 + 10) * 1.25 + 4 = 56.5 studs over the ground.
    let taken = Verdict::Taken(Some(humanoid));
    assert_eq!(
        say(&mut view, &mut server, [0.0, 3.0, -56.0], 0.0, 0),
        taken
    );
    // A sixtieth of a second later: (32 + 10) * (1/60 + 0.25) + 4 = 15.2 studs.
    let at = 1.0 / 60.0;
    assert_eq!(say(&mut view, &mut server, [0.0, 3.0, -71.0], at, 0), taken);
    assert_eq!(view.correction(&server), None);
    let far = say(&mut view, &mut server, [0.0, 3.0, -87.0], 2.0 * at, 0);
    assert_eq!(far, Verdict::Refused);
    // Up: a jump at 50 gives (50 * 1.5 + 10) * (1/60 + 0.25) + 4 = 26.7 studs; down:
    // 196.2 * 3 * (1/60 + 0.25) + 4 = 161 studs.
    let up = say(&mut view, &mut server, [0.0, 30.0, -71.0], 2.0 * at, 0);
    assert_eq!(up, Verdict::Refused);
    let down = say(&mut view, &mut server, [0.0, -150.0, -71.0], 2.0 * at, 0);
    assert_eq!(down, taken);
    let deeper = say(&mut view, &mut server, [0.0, -330.0, -71.0], 3.0 * at, 0);
    assert_eq!(deeper, Verdict::Refused);

    // A refusal puts the client back where the server has the character, and what
    // the client says before it has taken that is stale.
    let back = CFrame::from_position([0.0, -150.0, -71.0]);
    assert_eq!(view.correction(&server), Some((root, back, 1)));
    assert_eq!(view.correction(&server), None);
    let stale = say(&mut view, &mut server, [0.0, -150.0, -71.5], 4.0 * at, 0);
    assert_eq!(stale, Verdict::Stale);
    let after = say(&mut view, &mut server, [0.0, -150.0, -71.5], 4.0 * at, 1);
    assert_eq!(after, taken);

    // The server moves it: the owner is put there, and is not told it as a change.
    let teleport = CFrame::from_position([50.0, 20.0, 50.0]);
    server.set(root, "CFrame", Value::CFrame(teleport)).unwrap();
    let changes = told(&mut replicator, &mut view, &mut server);
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(view.correction(&server), Some((root, teleport, 2)));
    let old = say(&mut view, &mut server, [0.0, -150.0, -72.0], 5.0 * at, 1);
    assert_eq!(old, Verdict::Stale);
    let there = say(&mut view, &mut server, [50.0, 19.9, 50.0], 5.0 * at, 2);
    assert_eq!(there, taken);
    assert_eq!(view.correction(&server), None);

    // A faster character is allowed farther.
    server
        .set(humanoid, "WalkSpeed", Value::Number(100.0))
        .unwrap();
    let fast = say(&mut view, &mut server, [50.0, 19.9, 100.0], 6.0 * at, 2);
    assert_eq!(fast, taken);
}

#[test]
fn a_client_is_not_told_where_its_own_character_is_after_it_is_made() {
    let mut server = model();
    let (player, root, head, _) = with_character(&mut server);
    let workspace = server.service("Workspace").unwrap();
    let other = named(&mut server, "Part", "Other", workspace);
    let start = CFrame::from_position([0.0, 4.0, 0.0]);
    server.set(root, "CFrame", Value::CFrame(start)).unwrap();

    let mut client = model();
    let (mut replicator, mut mirror) = (Replicator::attach(&mut server), Mirror::new());
    let mut owner = ClientView::new();
    owner.set_player(player);
    let mut watcher = ClientView::new();
    // When the character is made, where it stands is told.
    sync(
        &mut replicator,
        &mut owner,
        &mut server,
        &mut mirror,
        &mut client,
    );
    replicator.changes(&server, &mut watcher);
    let client_root = mirror.instance(replicator.name(root)).unwrap();
    assert_eq!(
        client.get(client_root, "CFrame").unwrap(),
        Value::CFrame(start)
    );

    for part in [root, head, other] {
        let moved = Value::CFrame(CFrame::from_position([9.0, 9.0, 9.0]));
        server.set(part, "CFrame", moved).unwrap();
        server
            .set(part, "Transparency", Value::Number(1.0))
            .unwrap();
    }
    replicator.gather(&mut server, [&mut owner, &mut watcher]);
    let told = |changes: Vec<Change>, part: InstanceId, replicator: &mut Replicator| {
        let name = replicator.name(part);
        let mut properties: Vec<String> = changes
            .into_iter()
            .filter_map(|change| match change {
                Change::Set { id, property, .. } if id == name => Some(property),
                _ => None,
            })
            .collect();
        properties.sort();
        properties
    };
    // Its owner is told everything of the character but where its parts are.
    let changes = replicator.changes(&server, &mut owner);
    assert_eq!(
        told(changes.clone(), root, &mut replicator),
        ["Transparency"]
    );
    assert_eq!(
        told(changes.clone(), head, &mut replicator),
        ["Transparency"]
    );
    assert_eq!(
        told(changes, other, &mut replicator),
        ["CFrame", "Transparency"]
    );
    assert!(replicator.changes(&server, &mut owner).is_empty());
    // Anyone else is not told either: they are told of the root part alone, in a
    // stream of its own.
    let changes = replicator.changes(&server, &mut watcher);
    assert_eq!(
        told(changes.clone(), root, &mut replicator),
        ["Transparency"]
    );
    assert_eq!(told(changes, head, &mut replicator), ["Transparency"]);
    let streamed = replicator.remote(&server, &mut watcher, 2.5);
    let root_name = replicator.name(root);
    assert!(
        matches!(
            &streamed[..],
            [ToClient::Moved(movement)] if movement.root == root_name
                && movement.time == 2.5
                && movement.cframe.position == [9.0, 9.0, 9.0]
                && movement.rest
        ),
        "{streamed:?}"
    );
    // The owner is told nothing of its own.
    assert!(replicator.remote(&server, &mut owner, 2.5).is_empty());
    // Nothing more while it stands; a datagram when it moves; the same again,
    // reliably, once it has stood still for a quarter of a second.
    assert!(replicator.remote(&server, &mut watcher, 2.6).is_empty());
    let moved = Value::CFrame(CFrame::from_position([10.0, 9.0, 9.0]));
    server.set(root, "CFrame", moved).unwrap();
    let streamed = replicator.remote(&server, &mut watcher, 2.7);
    let [ToClient::Moved(walking)] = &streamed[..] else {
        panic!("{streamed:?}");
    };
    assert_eq!((walking.sequence, walking.rest), (2, false));
    assert_eq!(streamed[0].channel(), Channel::Unreliable);
    assert!(replicator.remote(&server, &mut watcher, 2.8).is_empty());
    let streamed = replicator.remote(&server, &mut watcher, 2.95);
    assert_eq!(
        streamed,
        [ToClient::Moved(RemoteMovement {
            rest: true,
            ..*walking
        })]
    );
    assert_eq!(streamed[0].channel(), Channel::Reliable);
}

#[test]
fn death_is_the_servers_word_and_a_state_is_not_told_back() {
    let mut server = model();
    let (player, _, _, humanoid) = with_character(&mut server);
    let mut replicator = Replicator::attach(&mut server);
    let mut view = ClientView::new();
    view.set_player(player);
    let mut watcher = ClientView::new();
    replicator.changes(&server, &mut view);
    replicator.changes(&server, &mut watcher);

    use HumanoidState::{Dead, Freefall, Jumping, Landed, Running};
    let numbers = |states: &[HumanoidState]| -> Vec<u32> {
        states.iter().map(|state| state.number()).collect()
    };
    let changes = view.accept_states(&mut server, humanoid, &numbers(&[Running]));
    assert_eq!(changes, [(HumanoidState::None, Running)]);
    assert_eq!(humanoid::state(&server, humanoid), Running);
    // The client that said so is not told back; another is told, in the stream of
    // the character.
    replicator.states_entered(humanoid, &[Running]);
    replicator.gather(&mut server, [&mut view, &mut watcher]);
    assert!(replicator.changes(&server, &mut view).is_empty());
    assert!(replicator.changes(&server, &mut watcher).is_empty());
    let heard = replicator.remote(&server, &mut watcher, 0.0);
    let name = replicator.name(humanoid);
    assert!(
        heard.contains(&ToClient::States {
            humanoid: name,
            states: numbers(&[Running])
        }),
        "{heard:?}"
    );
    assert!(replicator.remote(&server, &mut view, 0.0).is_empty());

    // Every state entered is taken, in order; death and what is no state are not.
    let said = [Jumping.number(), Dead.number(), 9999, Freefall.number()];
    let changes = view.accept_states(&mut server, humanoid, &said);
    assert_eq!(changes, [(Running, Jumping), (Jumping, Freefall)]);
    let changes = view.accept_states(&mut server, humanoid, &numbers(&[Landed, Running]));
    assert_eq!(changes, [(Freefall, Landed), (Landed, Running)]);
    assert!(view.accept_humanoid(&mut server, humanoid, 816, true));
    assert_eq!(
        server.get(humanoid, "FloorMaterial").unwrap(),
        Value::enum_item("Material", 816)
    );
    assert_eq!(server.get(humanoid, "Jump").unwrap(), Value::Bool(true));
    let told_view = told(&mut replicator, &mut view, &mut server);
    assert!(told_view.is_empty(), "{told_view:?}");

    // The server kills it: the client is told, and has no more say.
    humanoid::set_state(&mut server, humanoid, Dead);
    let changes = told(&mut replicator, &mut view, &mut server);
    assert!(
        matches!(&changes[..], [Change::Set { property, .. }] if property == humanoid::STATE),
        "{changes:?}"
    );
    assert!(view
        .accept_states(&mut server, humanoid, &numbers(&[Jumping]))
        .is_empty());
    assert!(!view.accept_humanoid(&mut server, humanoid, 256, false));
    assert_eq!(humanoid::state(&server, humanoid), Dead);

    // Another client's word about it is refused.
    let mut stranger = ClientView::new();
    assert!(stranger
        .accept_states(&mut server, humanoid, &numbers(&[Running]))
        .is_empty());
    assert!(!stranger.accept_humanoid(&mut server, humanoid, 256, false));
}

#[test]
fn a_joints_pose_is_never_told() {
    let mut server = model();
    let (player, root, head, _) = with_character(&mut server);
    let joint = named(&mut server, "Motor6D", "Neck", head);
    let mut replicator = Replicator::attach(&mut server);
    let mut view = ClientView::new();
    view.set_player(player);
    replicator.changes(&server, &mut view);
    let pose = Value::CFrame(CFrame::from_position([0.0, 1.0, 0.0]));
    server.set(joint, "Transform", pose).unwrap();
    server
        .set(joint, "C0", Value::CFrame(CFrame::IDENTITY))
        .unwrap();
    let _ = root;
    let changes = told(&mut replicator, &mut view, &mut server);
    let properties: Vec<&str> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Set { property, .. } => Some(property.as_str()),
            _ => None,
        })
        .collect();
    assert!(!properties.contains(&"Transform"), "{properties:?}");
}

#[test]
fn tags_pivots_and_scales_cross() {
    let mut server = model();
    let workspace = server.create_service("Workspace").unwrap();
    let whole = named(&mut server, "Model", "Whole", workspace);
    named(&mut server, "Part", "Piece", whole);
    server.add_tag(whole, "Lava").unwrap();
    let mut link = Link::new(&mut server);
    link.sync(&mut server);
    let copy = link.client.tagged("Lava");
    assert_eq!(copy.len(), 1);
    let copy = copy[0];

    // Changed once the client has them.
    server.add_tag(whole, "Hot stuff").unwrap();
    server.remove_tag(whole, "Lava").unwrap();
    let pivot = CFrame::from_position([1.0, 2.0, 3.0]);
    placewright_core::model::pivot_to(&mut server, whole, pivot).unwrap();
    placewright_core::scale::scale_to(&mut server, whole, 2.0).unwrap();
    link.sync(&mut server);
    assert!(link.client.tagged("Lava").is_empty());
    assert_eq!(link.client.tagged("Hot stuff"), [copy]);
    assert_eq!(placewright_core::model::pivot(&link.client, copy), pivot);
    assert_eq!(placewright_core::scale::scale(&link.client, copy), 2.0);
}

#[test]
fn what_the_engine_says_crosses_both_ways_and_to_its_player_alone() {
    let mut server = model();
    let players = server.create_service("Players").unwrap();
    let one = named(&mut server, "Player", "One", players);
    let two = named(&mut server, "Player", "Two", players);
    let workspace = server.create_service("Workspace").unwrap();
    let mut replicator = Replicator::attach(&mut server);
    let (mut view, mut other) = (ClientView::new(), ClientView::new());
    view.set_player(one);
    other.set_player(two);
    let about = named(&mut server, "Part", "New", workspace);
    let details = Details {
        numbers: vec![1.0, -2.5, 3.0],
        texts: vec!["Hello, wörld".to_owned(), String::new()],
    };
    let word = Word {
        what: 70,
        about: Some(about),
        details: details.clone(),
    };
    word::say(&server, one, word);
    let mut client = model();
    let mut mirror = Mirror::new();
    for change in across(told(&mut replicator, &mut view, &mut server)) {
        mirror.apply(&mut client, change).unwrap();
    }
    assert!(word::take_heard(&client, |what| what < 70).is_empty());
    let heard = word::take_heard(&client, |what| what == 70);
    let here = client.service("Workspace").unwrap();
    let here = client.find_first_child(here, "New").unwrap();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, None);
    assert_eq!((heard[0].1.about, &heard[0].1.details), (here, &details));
    let mut stranger = model();
    let mut mirror = Mirror::new();
    for change in across(told(&mut replicator, &mut other, &mut server)) {
        mirror.apply(&mut stranger, change).unwrap();
    }
    assert!(word::take_heard(&stranger, |_| true).is_empty());

    for about in [None, Some(NetId(9))] {
        let ask = ToServer::Ask {
            what: 70,
            about,
            numbers: details.clone(),
        };
        let bytes = encode(&ask).unwrap();
        assert_eq!(decode::<ToServer>(&bytes).unwrap(), ask);
    }
}

/// A game with a script every client has of its own in a character, and how many times that
/// was asked for of the client.
fn with_own_script() -> (DataModel, InstanceId, InstanceId, Link) {
    fn is_own(model: &DataModel, id: InstanceId) -> bool {
        model
            .class_name(id)
            .is_ok_and(|class| &*class == "LocalScript")
    }
    let mut server = model();
    let players = server.create_service("Players").unwrap();
    let player = named(&mut server, "Player", "Ada", players);
    let workspace = server.create_service("Workspace").unwrap();
    let character = named(&mut server, "Model", "Ada", workspace);
    let value = Value::Instance(Some(character));
    server.set_unchecked(player, "Character", value).unwrap();
    let original = own_script(&mut server);

    let mut link = Link::new(&mut server);
    link.replicator.set_skip(is_own);
    link.replicator.share(&server, original);
    link.mirror.set_put_own(|model, parent, _| {
        let own = own_script(model);
        model.set_parent(own, Some(parent)).ok()?;
        Some(own)
    });
    link.view.set_player(player);
    (server, character, original, link)
}

fn own_script(model: &mut DataModel) -> InstanceId {
    let own = model.create_unchecked("LocalScript").unwrap();
    model.set(own, "Name", Value::string("Animate")).unwrap();
    let source = Value::string("a long source");
    model.set_unchecked(own, "Source", source).unwrap();
    for state in ["run", "walk"] {
        let holder = named(model, "StringValue", state, own);
        let animation = named(model, "Animation", "Anim", holder);
        let id = Value::string("placewright://animations/walk");
        model.set(animation, "AnimationId", id).unwrap();
    }
    own
}

#[test]
fn a_script_each_client_has_is_told_of_only_once_the_server_changes_it() {
    let (mut server, character, original, mut link) = with_own_script();
    link.sync(&mut server);
    let copy = server.clone_tree(original).unwrap();
    server.set_parent(copy, Some(character)).unwrap();
    let mut tell = |server: &mut DataModel| told(&mut link.replicator, &mut link.view, server);
    assert_eq!(tell(&mut server), [], "as it came");
    let run = server.find_first_child(copy, "run").unwrap().unwrap();
    let anim = server.find_first_child(run, "Anim").unwrap().unwrap();
    let walk = Value::string("placewright://animations/walk");
    server.set(anim, "AnimationId", walk).unwrap();
    assert_eq!(tell(&mut server), [], "set to what it was");

    server
        .set(anim, "AnimationId", Value::string("rbxassetid://1"))
        .unwrap();
    let changes = tell(&mut server);
    let own = changes.iter().filter(|c| matches!(c, Change::Own { .. }));
    assert_eq!(own.count(), 5);
    let sets: Vec<_> = (changes.iter())
        .filter(|change| !matches!(change, Change::Own { .. }))
        .collect();
    let [Change::Set { property, .. }] = sets[..] else {
        panic!("{sets:?}");
    };
    assert_eq!(property, "AnimationContent");
    let bytes: usize = ToClient::batches(changes)
        .into_iter()
        .map(|message| encode(&message).unwrap().len())
        .sum();
    assert!(bytes < 200, "{bytes}");
}

#[test]
fn what_the_server_changes_before_the_client_has_its_own_script_is_in_it_all_the_same() {
    let (mut server, character, original, mut link) = with_own_script();
    let copy = server.clone_tree(original).unwrap();
    server.set_parent(copy, Some(character)).unwrap();
    let run = server.find_first_child(copy, "run").unwrap().unwrap();
    server.destroy(run).unwrap();
    let walk = server.find_first_child(copy, "walk").unwrap().unwrap();
    named(&mut server, "Animation", "More", walk);
    link.sync(&mut server);
    let theirs = link.copy(copy).expect("it is told of");
    let (mut ours, mut told) = (String::new(), String::new());
    describe(&server, copy, 0, &mut ours);
    describe(&link.client, theirs, 0, &mut told);
    assert_eq!(ours, told);
    // And is taken out again like any other.
    server.destroy(copy).unwrap();
    link.sync(&mut server);
    assert!(link.client.is_destroyed(theirs) != Ok(false));
}
