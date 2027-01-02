//! Holds the wire's revision to what crosses: a sample of every message between a
//! client, a game server and a coordinator, and a ticket, encoded and summed. A
//! change to any of their layouts changes the sum, and this fails until
//! `WIRE_REVISION` in `crates/roles/src/build.rs` is raised and the pair below is
//! updated, so that a build of the new layout has another build id than one of the
//! old and the two refuse each other with words for the player.

use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::remote::{Argument, RemoteLeaf, RemoteMessage};
use placewright_core::streaming::DistantPart;
use placewright_core::value::{CFrame, UDim, UDim2};
use placewright_core::word::Details;
use placewright_core::{ClassDbBuilder, DataModel, Value};
use placewright_login::servers::{Ask, Reply};
use placewright_login::{FromCoordinator, GuestKey, ToCoordinator};
use placewright_replication::{
    Area, Change, EffectWord, Movement, NetId, PartReport, RemoteMovement, ServerFacts,
    TeleportWish, ToClient, ToServer, TrackReport, WireRemote, WireValue,
};
use placewright_roles::build::WIRE_REVISION;
use placewright_roles::{
    Arrival, Challenge, Destination, GameId, HostSettings, JoinAnswer, Login, Logins, PlaceId,
    Seat, Secret, ServerAddress, ServerAsk, ServerId, ServerReply, SessionToken, SignIn, SignedIn,
    Teleport, Teleported, Ticket, TicketIssuer, UserId, UserRecord,
};
use placewright_terrain::{Grid, Material, Voxel};
use placewright_ticket::TicketSigner;
use placewright_transport::{encode, Control, Message};

/// The revision and the sum of the samples at that revision.
const RECORDED: (&str, u32) = ("23", 3_844_646_734);

/// The gist of a chunk of flat ground, as a server sends it.
fn far_chunks() -> Vec<u8> {
    let mut grid = Grid::new();
    grid.fill([0, 0, 0], [31, 11, 31], Voxel::full(Material::GRASS));
    let gist = placewright_terrain::far::gist(&grid, [0; 3]);
    placewright_terrain::far::message(true, [&gist[..]])
}

fn track() -> TrackReport {
    TrackReport {
        key: 3,
        animation: "placewright://animations/idle".to_owned(),
        playing: true,
        looped: true,
        priority: 2,
        time: 1.5,
        speed: 1.0,
        weight: 0.75,
        target: 1.0,
        fade_rate: 10.0,
        parameters: vec![("Speed".to_owned(), WireValue::Plain(Value::Number(12.0)))],
    }
}

fn values() -> Vec<WireValue> {
    let plain = [
        Value::Nil,
        Value::Bool(true),
        Value::Int(-7),
        Value::Number(2.5),
        Value::string("text"),
        Value::Bytes(Rc::from(&[1u8, 2, 3][..])),
        Value::Vector2([1.0, 2.0]),
        Value::Vector3([1.0, 2.0, 3.0]),
        Value::CFrame(CFrame::from_position([4.0, 5.0, 6.0])),
        Value::Color3([0.1, 0.2, 0.3]),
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
        Value::Content(Some(Rc::from("rbxassetid://1"))),
    ];
    let mut values: Vec<WireValue> = plain
        .iter()
        .map(|value| WireValue::from_value(value, |_| None, None).unwrap())
        .collect();
    values.push(WireValue::Instance(Some(NetId(5))));
    values.push(WireValue::Other {
        type_name: Rc::from("Faces"),
        bytes: Rc::from(&[9u8][..]),
    });
    values
}

/// Each way a remote is used, with each kind of argument.
fn remotes() -> Vec<WireRemote> {
    // Any instance does: it crosses as the name the receiver has for it.
    let remote = DataModel::new(Rc::new(ClassDbBuilder::default().build())).root();
    let leaves = [
        RemoteLeaf::Value(Value::Number(1.5)),
        RemoteLeaf::Buffer(Rc::from(&[1u8, 2][..])),
        RemoteLeaf::Enum(Some(Rc::from("Material"))),
        RemoteLeaf::Enum(None),
    ];
    let mut args = vec![Argument::Nil];
    args.extend(leaves.map(Argument::Leaf));
    args.push(Argument::Array(args.clone()));
    args.push(Argument::Map(vec![(Rc::from(&b"key"[..]), Argument::Nil)]));
    let event = |reliable| RemoteMessage::Event {
        remote,
        reliable,
        args: args.clone(),
    };
    [
        event(true),
        event(false),
        RemoteMessage::Invoke {
            remote,
            call: 1,
            args: args.clone(),
        },
        RemoteMessage::Return {
            call: 2,
            result: Ok(args.clone()),
        },
        RemoteMessage::Return {
            call: 3,
            result: Err("no".to_owned()),
        },
    ]
    .iter()
    .map(|message| WireRemote::from_message(message, &|_| Some(NetId(5)), None).unwrap())
    .collect()
}

/// Each way to sign in.
fn sign_ins(challenge: Challenge) -> impl Iterator<Item = SignIn> {
    let secret = |text: &str| Secret(text.to_owned());
    [
        SignIn::Email {
            email: "a@example.com".to_owned(),
            password: secret("password"),
        },
        SignIn::Register {
            email: "a@example.com".to_owned(),
            name: "Ada".to_owned(),
            password: secret("password"),
        },
        SignIn::Steam {
            challenge,
            fields: vec![("openid.mode".to_owned(), "id_res".to_owned())],
        },
        SignIn::GoogleCode {
            challenge,
            code: secret("code"),
            verifier: secret("verifier"),
            redirect: "http://127.0.0.1:1/".to_owned(),
        },
        SignIn::GoogleToken {
            challenge,
            token: secret("token"),
        },
    ]
    .into_iter()
}

fn frames() -> Vec<Vec<u8>> {
    fn frame(message: &impl Message) -> Vec<u8> {
        encode(message).unwrap()
    }
    let mut frames = Vec::new();
    let cframe = CFrame::from_position([1.0, 2.0, 3.0]);
    let mut changes = vec![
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
        Change::StreamOut { id: NetId(2) },
        Change::Own {
            id: NetId(3),
            parent: NetId(1),
            class: "LocalScript".to_owned(),
            name: "Animate".to_owned(),
        },
    ];
    for value in values() {
        changes.push(Change::Set {
            id: NetId(2),
            property: "P".to_owned(),
            value,
        });
    }
    for message in [
        ToClient::Changes {
            changes,
            last: true,
        },
        ToClient::LocalPlayer {
            player: NetId(7),
            server: ServerFacts {
                job: "job".to_owned(),
                game: 5,
                place: 6,
                private_server: "id".to_owned(),
                arrived: true,
            },
        },
        ToClient::Correct {
            correction: 3,
            root: NetId(8),
            cframe,
        },
        ToClient::Moved(RemoteMovement {
            sequence: 11,
            time: 12.25,
            root: NetId(9),
            cframe,
            velocity: [16.0, 0.0, -2.0],
            rest: true,
        }),
        ToClient::States {
            humanoid: NetId(10),
            states: vec![1, 2],
        },
        ToClient::Animation {
            animator: NetId(11),
            tracks: vec![track()],
        },
        ToClient::Terrain {
            terrain: NetId(12),
            chunks: vec![1, 2],
        },
        ToClient::Terrain {
            terrain: NetId(12),
            chunks: far_chunks(),
        },
        ToClient::Ping {
            seconds: 0.25,
            time: 1.5e9,
        },
        ToClient::Clock { time: 2.5 },
        ToClient::Areas(vec![Area {
            centre: [1.0, 2.0, 3.0],
            radius: 64.0,
        }]),
        ToClient::StreamedAround(3),
        ToClient::PersistentLoaded,
        ToClient::Distant {
            model: NetId(2),
            parts: vec![(
                NetId(3),
                DistantPart {
                    cframe,
                    size: [1.0, 2.0, 3.0],
                    shape: PartShape::Wedge,
                    color: [0.1, 0.2, 0.3],
                },
            )],
        },
        ToClient::Own {
            group: 4,
            epoch: 2,
            parts: vec![NetId(13)],
        },
        ToClient::Disown { group: 4 },
        ToClient::Made {
            name: "placewright://made/00".to_owned(),
            bytes: vec![1, 2, 3],
        },
        ToClient::Effect {
            effect: NetId(15),
            word: EffectWord::Emit(5),
        },
        ToClient::Effect {
            effect: NetId(15),
            word: EffectWord::Clear,
        },
        ToClient::Effect {
            effect: NetId(15),
            word: EffectWord::TextureOffset(0.5),
        },
    ] {
        frames.push(frame(&message));
    }
    for word in placewright_replication::teleport::samples() {
        frames.push(frame(&ToClient::Teleport(word)));
    }
    for used in remotes() {
        frames.push(frame(&ToClient::Remote(used.clone())));
        frames.push(frame(&ToServer::Remote(used)));
    }
    for message in [
        ToServer::Join {
            build_id: "build".to_owned(),
            ticket: vec![1, 2, 3],
            data: vec![4],
            locale: "de-at".to_owned(),
            platform: 2,
        },
        ToServer::Teleport(TeleportWish {
            place: 6,
            job: "job".to_owned(),
            spawn: "North".to_owned(),
            data: vec![4],
        }),
        ToServer::Moved(Movement {
            sequence: 9,
            correction: 2,
            root: NetId(3),
            cframe,
            velocity: [0.5, -1.0, 16.0],
            move_direction: [0.0, 0.0, -1.0],
        }),
        ToServer::StreamAround {
            number: 3,
            position: [1.0, 2.0, 3.0],
        },
        ToServer::Paused(true),
        ToServer::LowMemory(false),
        ToServer::Humanoid {
            humanoid: NetId(4),
            states: vec![3],
            floor_material: 256,
            jump: true,
        },
        ToServer::Animation {
            animator: NetId(5),
            tracks: vec![track()],
        },
        ToServer::Parts {
            sequence: 6,
            parts: vec![PartReport {
                epoch: 2,
                part: NetId(13),
                cframe,
                linear: [1.0, 2.0, 3.0],
                angular: [0.0, 0.5, 0.0],
            }],
        },
        ToServer::Sound {
            sound: NetId(14),
            playing: true,
            from_start: false,
        },
        ToServer::Ask {
            what: 1,
            about: Some(NetId(15)),
            numbers: [1.0, 2.0].into(),
        },
        ToServer::Ask {
            what: 64,
            about: None,
            numbers: Details {
                numbers: vec![1.0, 2.0, 3.0],
                texts: vec!["hi".to_owned()],
            },
        },
    ] {
        frames.push(frame(&message));
    }
    for message in [
        Control::Hello {
            build_id: "build".to_owned(),
        },
        Control::Ping { sequence: 1 },
        Control::Pong { sequence: 1 },
    ] {
        frames.push(frame(&message));
    }
    let key = GuestKey::from_seed(&[1; 32]);
    let challenge = Challenge([2; 32]);
    for message in [
        ToCoordinator::Challenge {
            build: "build".to_owned(),
            game: GameId(1),
        },
        ToCoordinator::Join {
            build: "build".to_owned(),
            game: GameId(1),
            place: PlaceId(2),
            login: key.login(GameId(1), &challenge),
        },
        ToCoordinator::Join {
            build: "build".to_owned(),
            game: GameId(1),
            place: PlaceId(2),
            login: Login::Session(SessionToken([7; 32])),
        },
        ToCoordinator::Delete {
            build: "build".to_owned(),
            game: GameId(1),
            login: key.delete(GameId(1), &challenge),
        },
        ToCoordinator::Delete {
            build: "build".to_owned(),
            game: GameId(1),
            login: Login::Session(SessionToken([7; 32])),
        },
        ToCoordinator::PageChallenge {
            build: "build".to_owned(),
        },
        ToCoordinator::SignOff {
            build: "build".to_owned(),
            token: SessionToken([7; 32]),
        },
        ToCoordinator::Ways {
            build: "build".to_owned(),
        },
    ]
    .into_iter()
    .chain(sign_ins(challenge).map(|sign_in| ToCoordinator::SignIn {
        build: "build".to_owned(),
        game: GameId(1),
        sign_in,
    })) {
        let bytes = frame(&message);
        assert_eq!(placewright_transport::decode(&bytes), Ok(message));
        frames.push(bytes);
    }
    for message in [
        FromCoordinator::SignedIn(SignedIn {
            token: SessionToken([7; 32]),
            user: UserRecord {
                user: UserId(6),
                name: "Ada".to_owned(),
                display_name: "Ada".to_owned(),
            },
        }),
        FromCoordinator::SignedOff,
        FromCoordinator::Deleted,
        FromCoordinator::Ways(
            Logins {
                email: true,
                google_client: Some("desktop.example".to_owned()),
                ..Logins::default()
            },
            HostSettings { chat: Some(true) },
        ),
    ] {
        let bytes = frame(&message);
        assert_eq!(placewright_transport::decode(&bytes), Ok(message));
        frames.push(bytes);
    }
    for message in [
        FromCoordinator::Challenge(challenge),
        FromCoordinator::Joined {
            answer: JoinAnswer {
                server: ServerId(3),
                address: ServerAddress("quic://127.0.0.1:1/sha256:00?relay=0a".to_owned()),
                ticket: Ticket(vec![4, 5]),
            },
            user: UserRecord {
                user: UserId(6),
                name: "Guest6".to_owned(),
                display_name: "Guest6".to_owned(),
            },
        },
        FromCoordinator::Refused {
            code: 1,
            message: "no".to_owned(),
        },
    ] {
        frames.push(frame(&message));
    }
    let user = UserRecord {
        user: UserId(6),
        name: "Ada".to_owned(),
        display_name: "Ada L".to_owned(),
    };
    let teleport = ServerAsk::Teleport(Teleport {
        place: PlaceId(5),
        to: Destination::Server("job".to_owned()),
        players: vec![user],
        spawn: "North".to_owned(),
        data: Some([8; 32]),
        by_server: true,
    });
    let answer = JoinAnswer {
        server: ServerId(3),
        address: ServerAddress("quic://127.0.0.1:1/sha256:00?relay=0a".to_owned()),
        ticket: Ticket(vec![4, 5]),
    };
    let went = ServerReply::Teleported(Teleported {
        place: PlaceId(5),
        job: "job".to_owned(),
        private_server: "id".to_owned(),
        access_code: "code".to_owned(),
        seats: vec![(UserId(6), answer)],
    });
    frames.push(frame(&Ask(teleport)));
    frames.push(frame(&Reply(went)));
    let mut signer = TicketSigner::from_seed([3; 32], Box::new(|| 1_000));
    let seat = Seat {
        game: GameId(1),
        place: PlaceId(2),
        server: ServerId(3),
        user: UserId(4),
        name: "Ada".to_owned(),
        display_name: "Ada L".to_owned(),
        arrival: None,
    };
    frames.push(signer.issue(&seat).0);
    let arrival = Some(Arrival {
        game: GameId(1),
        place: PlaceId(5),
        members: vec![UserId(4), UserId(7)],
        spawn: "North".to_owned(),
        data: Some([8; 32]),
        access_code: "code".to_owned(),
        by_server: true,
    });
    frames.push(signer.issue(&Seat { arrival, ..seat }).0);
    frames
}

#[test]
fn the_wire_revision_is_raised_when_the_wire_changes() {
    let mut sum = crc32fast::Hasher::new();
    for frame in frames() {
        sum.update(&(frame.len() as u32).to_le_bytes());
        sum.update(&frame);
    }
    let found = (WIRE_REVISION, sum.finalize());
    assert_eq!(
        found, RECORDED,
        "what crosses between client, server and coordinator has changed. Raise \
         WIRE_REVISION in crates/roles/src/build.rs by one and set RECORDED here to \
         the revision and the sum found"
    );
}
