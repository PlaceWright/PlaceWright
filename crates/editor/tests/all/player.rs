//! The view is the picture the player draws: the same place from the same camera, once in
//! the editor's window and once as a client joined to a game server sees it.

use placewright_client::Client;
use placewright_core::{DataModel, Value};
use placewright_editor::selection::parts_of;
use placewright_editor::Editor;
use placewright_native::loose;
use placewright_pack::{MemoryFetch, Side};
use placewright_render::{Image, Renderer, WgpuRenderer};
use placewright_roles::{
    GameId, InProcessMemoryHub, InProcessMessageHub, MemoryDataStore, PlaceId, Seat, ServerId,
    TicketIssuer, UserId, BUILD_ID,
};
use placewright_scene::images::ImageFeed;
use placewright_script::Stores;
use placewright_server::server::{Door, GameServer};
use placewright_testkit::places;
use placewright_ticket::{TicketGate, TicketSigner};
use placewright_transport::LoopbackNetwork;
use placewright_view::work::Budget;
use placewright_view::{Shot, WorldView};

use crate::support::{graphics, keep, Screen};

const GAME: GameId = GameId(9);
const PLACE: PlaceId = PlaceId(8);
const SERVER: ServerId = ServerId(7);
const NOW: u64 = 1_000_000;

/// The place with no script in it, nothing that falls and nobody's character: what the editor
/// shows is the place before anything has run. All of it is sent, near or far.
fn at_rest(mut model: DataModel) -> DataModel {
    for class in ["Script", "LocalScript"] {
        for id in model.instances_of(class).collect::<Vec<_>>() {
            model.set_parent(id, None).unwrap();
        }
    }
    for part in parts_of(&model, model.root()) {
        model.set(part, "Anchored", Value::Bool(true)).unwrap();
    }
    let workspace = model.create_service("Workspace").unwrap();
    let streamed = model.set(workspace, "StreamingEnabled", Value::Bool(false));
    streamed.unwrap();
    let players = model.create_service("Players").unwrap();
    let no = Value::Bool(false);
    model.set(players, "CharacterAutoLoads", no).unwrap();
    model
}

/// The picture of a place that a client has of it, from `shot`.
fn of_player(file: &str, shot: Shot, size: [u32; 2]) -> Image {
    let classes = places::classes();
    let path = places::path(file);
    let alone = placewright_project::alone(&path);
    let mut place = alone.open(&classes).unwrap().model;
    let unions = loose::mesh_unions(&mut place, &alone.assets);
    let around = loose::Around {
        name: alone.name,
        assets: alone.assets,
        game: alone.game,
    };
    let mut signer = TicketSigner::from_seed([5; 32], Box::new(|| NOW));
    let door = Door {
        max_players: None,
        player_list: false,
        gate: TicketGate::new(&signer.key(), GAME, PLACE, SERVER, Box::new(|| NOW)).unwrap(),
        notices: Box::new(|_| {}),
        job: "job".to_owned(),
        private_server: String::new(),
        replies: None,
    };
    let stores = Stores {
        game: GAME,
        data: Box::new(MemoryDataStore::new()),
        messaging: Box::new(InProcessMessageHub::new().connect()),
        memory: Box::new(InProcessMemoryHub::new(Box::new(|| 0)).connect()),
        unix_ms: Box::new(|| NOW),
        outside: Default::default(),
    };
    let network = LoopbackNetwork::new();
    let listener = Box::new(network.listen("game").unwrap());
    let quiet = |_, _: &str| {};
    let start = GameServer::start(at_rest(place), listener, door, stores, quiet, || 0.0);
    let mut server = start.unwrap();
    let connection = Box::new(network.connect("game").unwrap());
    let mut client = Client::new(connection, quiet, || 0.0).unwrap();
    let seat = Seat {
        game: GAME,
        place: PLACE,
        server: SERVER,
        user: UserId(42),
        name: "Ada".to_owned(),
        display_name: "Ada".to_owned(),
        arrival: None,
    };
    client.join(&signer.issue(&seat)).unwrap();
    server.pump_steps(0);
    for _ in 0..1000 {
        client.receive().unwrap();
        if client.local_player().is_some() {
            break;
        }
    }
    assert!(client.local_player().is_some(), "{file}: nobody was let in");

    let files: MemoryFetch = placewright_assets::built_in_files(BUILD_ID, Side::Client, |to| {
        loose::add_place(to, &around, &unions)
    })
    .unwrap();
    let loader = || placewright_assets::built_in_over(BUILD_ID, Side::Client, files.clone());
    client
        .set_pack(|| Ok::<_, String>(loader()), None, None)
        .unwrap();
    let attached = graphics().unwrap().off_screen(size[0], size[1], true);
    let mut renderer = WgpuRenderer::attached(attached);
    let mut images = ImageFeed::new(loader());
    images.take_blocks(renderer.takes_blocks());
    let mut world = WorldView::new(Some(images));
    let clock = || 0.0;
    let whole = Budget::of(&clock, f64::INFINITY);
    let meter = &mut ();
    // What it is sent comes over some steps.
    for _ in 0..30 {
        server.pump_steps(1);
        client.receive().unwrap();
    }
    let frame = loop {
        world.step(&mut client, 0.0, &whole, meter).unwrap();
        let picture = world.picture(&client, &mut renderer, shot.clone(), &whole, meter);
        let frame = picture.unwrap().frame;
        if world.images_left() + world.graphics_left() + world.terrain_left(&client) == 0 {
            break frame;
        }
    };
    renderer.capture(&frame).unwrap()
}

/// How many pixels in a thousand are plainly not the same, and the most one channel differs.
fn apart(editor: &Image, [left, top, width, height]: [u32; 4], player: &Image) -> (f32, u8) {
    assert_eq!([width, height], [player.width(), player.height()]);
    let (mut plainly, mut most) = (0, 0);
    for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        let (a, b) = (editor.pixel(left + x, top + y), player.pixel(x, y));
        let by = (0..3).map(|n| a[n].abs_diff(b[n])).max().unwrap();
        most = most.max(by);
        plainly += u32::from(by > 8);
    }
    (plainly as f32 * 1000.0 / (width * height) as f32, most)
}

#[track_caller]
fn same(file: &str) {
    let Some(mut screen) = Screen::new(Editor::new(None), [900, 620], 1.0) else {
        return;
    };
    // The player has the interfaces of its own player, which scripts may have changed.
    screen.editor.state.preferences.interfaces = false;
    screen.editor.state.flown = true;
    screen.open(&places::path(file));
    let drawn = screen.picture();
    let part = screen.world();
    let shot = Shot {
        camera: screen.editor.state.shown.unwrap().camera,
        pointer: None,
    };
    let player = of_player(file, shot, [part[2], part[3]]);
    let name = places::path(file);
    let name = name.file_stem().unwrap().to_string_lossy();
    keep(&drawn, &format!("same-{name}-editor.png"));
    keep(&player, &format!("same-{name}-player.png"));
    let (plainly, most) = apart(&drawn, part, &player);
    println!("{file}: {plainly} in 1000 plainly apart, {most} at most");
    assert!(plainly < 0.5, "{file}: {plainly} pixels in 1000 differ");
}

#[test]
fn the_baseplate_is_as_the_player_draws_it() {
    same(places::BASEPLATE);
}

#[test]
fn parts_of_every_kind_are_as_the_player_draws_them() {
    same("02-parts/Parts.rbxlx");
}

#[test]
fn terrain_is_as_the_player_draws_it() {
    same(places::TERRAIN);
}

#[test]
fn meshes_are_as_the_player_draws_them() {
    same("05-meshes/Meshes.rbxlx");
}

#[test]
fn materials_are_as_the_player_draws_them() {
    same("14-materials/Materials.rbxlx");
}
