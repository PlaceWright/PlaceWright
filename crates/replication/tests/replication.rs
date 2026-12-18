//! The wire form of values and messages, and a tree copied through them.

use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::{
    CFrame, ColorSequenceKeypoint, CustomPhysicalProperties, Font, FontStyle, NumberRange,
    NumberSequenceKeypoint, OtherValue, Rect, UDim, UDim2,
};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::{
    Applied, Change, ClientView, Mirror, NetId, Replicator, ToClient, ToServer, WireValue,
    MAX_CHANGES,
};
use placewright_transport::{decode, encode, FrameError};

fn model() -> DataModel {
    DataModel::new(Rc::new(placewright_classdata::class_db()))
}

fn child(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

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

/// One round: what the server would tell the client is applied to the copy.
fn sync(
    replicator: &mut Replicator,
    view: &mut ClientView,
    server: &DataModel,
    mirror: &mut Mirror,
    client: &mut DataModel,
) -> Vec<Applied> {
    let changes = across(replicator.changes(server, view));
    let applied = changes
        .into_iter()
        .map(|change| mirror.apply(client, change));
    applied.collect::<Result<_, _>>().unwrap()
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
        })),
    ];
    let mut changes: Vec<Change> = values
        .iter()
        .map(|value| Change::Set {
            id: NetId(9),
            property: "P".to_owned(),
            value: WireValue::from_value(value, |_| None).unwrap(),
        })
        .collect();
    for target in [None, Some(NetId(u64::MAX))] {
        changes.push(Change::Set {
            id: NetId(1),
            property: "Adornee".to_owned(),
            value: WireValue::Instance(target),
        });
    }
    assert_eq!(across(changes.clone()), changes);

    // A value the core does not decode cannot cross.
    let opaque = Value::Other(OtherValue {
        type_name: Rc::from("BrickColor"),
        payload: Rc::new(194u16),
    });
    assert_eq!(WireValue::from_value(&opaque, |_| None), None);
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
        ToClient::LocalPlayer { player: NetId(7) },
    ];
    for message in &to_client {
        assert_eq!(
            &decode::<ToClient>(&encode(message).unwrap()).unwrap(),
            message
        );
    }
    let to_server = [
        ToServer::Join {
            name: "Ada".to_owned(),
            display_name: "Ada L".to_owned(),
            user_id: -5,
        },
        ToServer::Moved {
            part: NetId(3),
            cframe: CFrame::from_position([1.0, 2.0, 3.0]),
        },
        ToServer::HumanoidState {
            humanoid: NetId(4),
            state: HumanoidState::Jumping.number(),
        },
    ];
    for message in &to_server {
        assert_eq!(
            &decode::<ToServer>(&encode(message).unwrap()).unwrap(),
            message
        );
    }

    let mut bytes = encode(&to_server[1]).unwrap();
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
    let crc = crc32(&bytes[..end]);
    bytes[end..].copy_from_slice(&crc.to_le_bytes());
    let short = decode::<ToClient>(&bytes);
    assert!(matches!(short, Err(FrameError::Payload(_))), "{short:?}");
}

/// CRC-32 (IEEE), bit by bit.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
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
    let folder = child(&mut server, "Model", "Thing", workspace);
    let part = child(&mut server, "Part", "Block", folder);
    server
        .set(part, "Size", Value::Vector3([4.0, 1.0, 2.0]))
        .unwrap();
    server.set(part, "Anchored", Value::Bool(true)).unwrap();
    server
        .set(folder, "PrimaryPart", Value::Instance(Some(part)))
        .unwrap();
    // The server's own: never told.
    let storage = server.create_service("ServerStorage").unwrap();
    let hidden = child(&mut server, "Part", "Hidden", storage);
    let scripts = server.create_service("ServerScriptService").unwrap();
    child(&mut server, "Script", "Secret", scripts);
    // A reference to an instance the client does not have crosses as none.
    let value = child(&mut server, "ObjectValue", "Pointer", workspace);
    server
        .set(value, "Value", Value::Instance(Some(hidden)))
        .unwrap();
    // The source of a server script stays; a client script's goes.
    for (name, class, context) in [
        ("Server", "Script", 0),
        ("Local", "LocalScript", 0),
        ("Client", "Script", 2),
    ] {
        let script = child(&mut server, class, name, workspace);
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

    let mut client = model();
    let (mut replicator, mut view, mut mirror) =
        (Replicator::new(), ClientView::new(), Mirror::new());
    sync(
        &mut replicator,
        &mut view,
        &server,
        &mut mirror,
        &mut client,
    );

    assert!(client.service("ServerStorage").is_none());
    assert!(client.service("ServerScriptService").is_none());
    assert_eq!(
        described(&client, "Lighting"),
        described(&server, "Lighting")
    );
    let as_told = |server: &DataModel| {
        described(server, "Workspace")
            .replace("Value=ServerStorage.Hidden", "Value=Instance(None)")
            .replace("Script Server Source=String(\"print(1)\")", "Script Server")
    };
    let expected = as_told(&server);
    assert_eq!(described(&client, "Workspace"), expected);

    // Nothing changed: nothing is told.
    assert!(replicator.changes(&server, &mut view).is_empty());

    // A property, a move, a new subtree and a removal.
    server
        .set(part, "Transparency", Value::Number(0.5))
        .unwrap();
    server.set_parent(value, Some(folder)).unwrap();
    let group = server.create("Model").unwrap();
    let inner = child(&mut server, "Part", "Inner", group);
    server
        .set(group, "PrimaryPart", Value::Instance(Some(inner)))
        .unwrap();
    server.set_parent(group, Some(workspace)).unwrap();
    let applied = sync(
        &mut replicator,
        &mut view,
        &server,
        &mut mirror,
        &mut client,
    );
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

    server.destroy(folder).unwrap();
    sync(
        &mut replicator,
        &mut view,
        &server,
        &mut mirror,
        &mut client,
    );
    let got = described(&client, "Workspace");
    assert!(!got.contains("Thing") && got.contains("Inner"), "{got}");
    assert_eq!(got, as_told(&server));
    assert!(replicator.changes(&server, &mut view).is_empty());
}

/// A server tree with one player and its character: the player, the root part, a
/// second part and the `Humanoid`.
fn with_character(server: &mut DataModel) -> (InstanceId, InstanceId, InstanceId, InstanceId) {
    let workspace = server.create_service("Workspace").unwrap();
    let players = server.create_service("Players").unwrap();
    let player = child(server, "Player", "Ada", players);
    let character = child(server, "Model", "Ada", workspace);
    let root = child(server, "Part", "HumanoidRootPart", character);
    let head = child(server, "Part", "Head", character);
    let humanoid = child(server, "Humanoid", "Humanoid", character);
    server
        .set(player, "Character", Value::Instance(Some(character)))
        .unwrap();
    (player, root, head, humanoid)
}

#[test]
fn a_client_moves_only_the_root_of_its_own_character() {
    let mut server = model();
    let (player, root, head, _) = with_character(&mut server);
    let workspace = server.service("Workspace").unwrap();
    let other = child(&mut server, "Part", "Other", workspace);
    let to = CFrame::from_position([1.0, 2.0, 3.0]);

    let mut view = ClientView::new();
    // Before it has a player, nothing is the client's.
    assert!(!view.accept_move(&mut server, root, to));
    view.set_player(player);
    assert!(!view.accept_move(&mut server, other, to));
    assert!(!view.accept_move(&mut server, head, to));
    let nowhere = CFrame::from_position([f32::NAN, 0.0, 0.0]);
    assert!(!view.accept_move(&mut server, root, nowhere));
    assert!(view.accept_move(&mut server, root, to));
    assert_eq!(server.get(root, "CFrame").unwrap(), Value::CFrame(to));
    assert_eq!(
        server.get(other, "CFrame").unwrap(),
        Value::CFrame(CFrame::IDENTITY)
    );
    assert!(!server.has_pending() || server.take_pending().is_empty());
}

#[test]
fn a_client_is_not_told_where_its_own_character_is_after_it_is_made() {
    let mut server = model();
    let (player, root, head, _) = with_character(&mut server);
    let workspace = server.service("Workspace").unwrap();
    let other = child(&mut server, "Part", "Other", workspace);
    let start = CFrame::from_position([0.0, 4.0, 0.0]);
    server.set(root, "CFrame", Value::CFrame(start)).unwrap();

    let mut client = model();
    let (mut replicator, mut mirror) = (Replicator::new(), Mirror::new());
    let mut owner = ClientView::new();
    owner.set_player(player);
    let mut watcher = ClientView::new();
    // When the character is made, where it stands is told.
    sync(
        &mut replicator,
        &mut owner,
        &server,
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
    // Anyone else is told that too.
    let changes = replicator.changes(&server, &mut watcher);
    assert_eq!(
        told(changes, root, &mut replicator),
        ["CFrame", "Transparency"]
    );
}

#[test]
fn death_is_the_servers_word_and_a_state_is_not_told_back() {
    let mut server = model();
    let (player, _, _, humanoid) = with_character(&mut server);
    let mut replicator = Replicator::new();
    let mut view = ClientView::new();
    view.set_player(player);
    replicator.changes(&server, &mut view);

    let number = |state: HumanoidState| state.number();
    assert!(view.accept_state(&mut server, humanoid, number(HumanoidState::Running)));
    assert_eq!(humanoid::state(&server, humanoid), HumanoidState::Running);
    assert!(replicator.changes(&server, &mut view).is_empty());

    assert!(!view.accept_state(&mut server, humanoid, number(HumanoidState::Dead)));
    assert!(!view.accept_state(&mut server, humanoid, 9999));
    assert_eq!(humanoid::state(&server, humanoid), HumanoidState::Running);

    // The server kills it: the client is told, and has no more say.
    humanoid::set_state(&mut server, humanoid, HumanoidState::Dead);
    let changes = replicator.changes(&server, &mut view);
    assert!(
        matches!(&changes[..], [Change::Set { property, .. }] if property == humanoid::STATE),
        "{changes:?}"
    );
    assert!(!view.accept_state(&mut server, humanoid, number(HumanoidState::Jumping)));
    assert_eq!(humanoid::state(&server, humanoid), HumanoidState::Dead);

    // Another client's word about it is refused.
    let mut stranger = ClientView::new();
    assert!(!stranger.accept_state(&mut server, humanoid, number(HumanoidState::Running)));
}
