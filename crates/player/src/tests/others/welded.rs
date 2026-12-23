//! What is welded to a character's limbs: hats, tools and what a game's scripts add,
//! wherever they are parented, as the server, their owner and another player have them.

use super::*;

/// Welds a part to the head or a hand of Ada's character in every way a game does.
/// Each part's name says how, to which limb and where it is parented.
const WELD_ALL: &str = r#"
    local character = workspace.Ada
    local offset = CFrame.new(0, 1, 0.5) * CFrame.Angles(0, 0.5, 0)
    local function part(name, limb, parent)
        local part = Instance.new("Part")
        part.Name = name
        part.Size = Vector3.new(1, 1, 1)
        part.CFrame = limb.CFrame * offset
        part.Parent = parent
        return part
    end
    local function accessory(name)
        local accessory = Instance.new("Accessory")
        accessory.Name = name
        accessory.Parent = character
        return accessory
    end
    local makes = {
        WeldConstraint = function(part, limb)
            local weld = Instance.new("WeldConstraint")
            weld.Part0 = limb
            weld.Part1 = part
            weld.Parent = part
        end,
        Weld = function(part, limb)
            local weld = Instance.new("Weld")
            weld.C0 = offset
            weld.Part0 = limb
            weld.Part1 = part
            weld.Parent = limb
        end,
        -- From the part to the limb, as the weld of a hat is.
        AccessoryWeld = function(part, limb)
            local weld = Instance.new("Weld")
            weld.Name = "AccessoryWeld"
            weld.C1 = offset
            weld.Part0 = part
            weld.Part1 = limb
            weld.Parent = part
        end,
        Motor6D = function(part, limb)
            local joint = Instance.new("Motor6D")
            joint.C0 = offset
            joint.Part0 = limb
            joint.Part1 = part
            joint.Parent = limb
        end,
    }
    for kind, make in makes do
        for _, limb in { character.Head, character.RightHand } do
            local name = kind .. limb.Name
            make(part(name .. "Inside", limb, character), limb)
            make(part(name .. "Accessory", limb, accessory(name)), limb)
            make(part(name .. "Outside", limb, workspace), limb)
        end
    end
"#;

/// How far each welded part is from where its limb should hold it, the farthest of its
/// middle and a corner, by name.
fn astray(model: &DataModel) -> Vec<(String, f32)> {
    let workspace = model.service("Workspace").unwrap();
    let (sin, cos) = 0.5f32.sin_cos();
    let offset = CFrame {
        position: [0.0, 1.0, 0.5],
        rotation: [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]],
    };
    let mut found = Vec::new();
    for id in model.descendants(workspace).unwrap() {
        let name = model.name(id).unwrap().to_string();
        let ways = ["Inside", "Accessory", "Outside"];
        if !model.read(id).is("BasePart") || !ways.iter().any(|way| name.ends_with(way)) {
            continue;
        }
        let limb = ["Head", "RightHand"]
            .into_iter()
            .find(|limb| name.contains(limb));
        let limb = find(model, &format!("Workspace.Ada.{}", limb.unwrap())).unwrap();
        let wanted = model.read(limb).cframe("CFrame").unwrap().times(&offset);
        let now = model.read(id).cframe("CFrame").unwrap();
        let corner = CFrame::from_position([0.5; 3]);
        let off = [(wanted, now), (wanted.times(&corner), now.times(&corner))].map(|(a, b)| {
            let [a, b] = [a.position, b.position];
            placewright_core::constraint::length([0, 1, 2].map(|axis| a[axis] - b[axis]))
        });
        found.push((name, off[0].max(off[1])));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Steps the game, and at each frame checks that every side holds all 24 parts.
fn follow(game: &mut Game, frames: usize) {
    for _ in 0..frames {
        game.frames(1);
        let mut wrong = Vec::new();
        let server = astray(&game.server.runtime().model().borrow());
        let sides = [
            ("server", server),
            ("Ada", astray(&game.model(0))),
            ("Bob", astray(&game.model(1))),
        ];
        for (side, parts) in sides {
            assert_eq!(parts.len(), 24, "{side}");
            wrong.extend(
                parts
                    .into_iter()
                    .filter(|(_, off)| *off > 0.01)
                    .map(|part| (side, part)),
            );
        }
        assert!(wrong.is_empty(), "{} astray: {wrong:?}", wrong.len());
    }
}

fn ada_and_bob() -> Game {
    let mut game = Game::new(place());
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    game
}

/// Ada walks, jumps as she walks, and stops, with her limbs swinging all the while.
fn walk_jump_and_stop(game: &mut Game) {
    let hand = |game: &Game| {
        let model = game.model(1);
        let [root, hand] = ["HumanoidRootPart", "RightHand"]
            .map(|name| find(&model, &format!("Workspace.Ada.{name}")).unwrap())
            .map(|id| model.read(id).cframe("CFrame").unwrap());
        (root.position, root.inverse().times(&hand).position)
    };
    let before = hand(game);
    game.push_input(0, InputEvent::KeyDown(Key::W));
    follow(game, 40);
    let after = hand(game);
    assert!(before.0[2] - after.0[2] > 5.0, "she walked");
    assert_ne!(before.1, after.1, "her arm swung");
    game.push_input(0, InputEvent::KeyDown(Key::Space));
    follow(game, 1);
    game.push_input(0, InputEvent::KeyUp(Key::Space));
    follow(game, 20);
    assert!(hand(game).0[1] > before.0[1] + 2.0, "she jumped");
    follow(game, 40);
    game.push_input(0, InputEvent::KeyUp(Key::W));
    follow(game, 40);
}

#[test]
fn what_is_welded_to_a_limb_follows_it_on_every_side() {
    let mut game = ada_and_bob();
    game.server.run_source("weld", WELD_ALL);
    // The parts cross to the clients.
    game.frames(3);
    follow(&mut game, 10);
    walk_jump_and_stop(&mut game);
    assert_eq!(
        game.server_printed()
            .iter()
            .filter(|line| line.contains("rror"))
            .count(),
        0
    );
}

/// A frame drawn between two steps shows her own character a little behind, with
/// everything it carries.
#[test]
fn what_is_welded_to_a_limb_is_drawn_with_it_between_steps() {
    let mut game = ada_and_bob();
    game.server.run_source("weld", WELD_ALL);
    game.frames(3);
    game.push_input(0, InputEvent::KeyDown(Key::W));
    game.frames(30);
    let client = &mut game.clients[0].client;
    let root = |client: &Client| {
        let model = client.runtime.model().borrow();
        root_cframe(&model, client.local_player().unwrap()).unwrap()
    };
    client.set_into_next(0.5);
    let before = root(client).position;
    client.frame(1, Pace::step_length()).unwrap();
    let walked = across(before, root(client).position);
    assert!((0.05..0.2).contains(&walked), "half a step: {walked}");
    let held = |game: &Game| {
        for index in [0, 1] {
            let mut parts = astray(&game.model(index));
            // Not one a `Motor6D` holds outside the character: only a step places it.
            parts.retain(|(name, _)| !(name.starts_with("Motor6D") && name.ends_with("Outside")));
            assert_eq!(parts.len(), 22);
            assert!(
                parts.iter().all(|(_, off)| *off < 0.01),
                "{index}: {parts:?}"
            );
        }
    };
    held(&game);
    // Nor does what the server says pull anything away in a frame with no step.
    for _ in 0..5 {
        game.server.pump_steps(1);
        for joined in &mut game.clients {
            joined.client.frame(0, Pace::step_length()).unwrap();
        }
        held(&game);
    }
}

/// Welded on while she walks, when no two sides have her in the same place.
#[test]
fn what_is_welded_to_a_walking_character_follows_it_on_every_side() {
    let mut game = ada_and_bob();
    game.push_input(0, InputEvent::KeyDown(Key::W));
    game.frames(30);
    game.server.run_source("weld", WELD_ALL);
    game.frames(3);
    follow(&mut game, 10);
    game.push_input(0, InputEvent::KeyUp(Key::W));
    follow(&mut game, 40);
}
