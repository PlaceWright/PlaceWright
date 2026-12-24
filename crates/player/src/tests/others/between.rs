//! What another player moves, on a display faster than the steps.

use super::*;

/// A step of the server and of Ada, and four frames of Bob's, a quarter of a step apart.
/// `look` is called after each of those.
fn quarters(game: &mut Game, steps: usize, mut look: impl FnMut(&DataModel)) {
    for _ in 0..steps {
        game.server.pump_steps(1);
        let [ada, bob] = &mut game.clients[..] else {
            panic!("two play");
        };
        ada.client.frame(1, Pace::step_length()).unwrap();
        for quarter in 0..4 {
            bob.client.set_into_next(f64::from(quarter) / 4.0);
            let steps = u32::from(quarter == 0);
            bob.client.frame(steps, Pace::step_length() / 4.0).unwrap();
            look(&bob.client.runtime.model().borrow());
        }
    }
}

fn at(model: &DataModel, path: &str) -> CFrame {
    let id = find(model, &format!("Workspace.{path}")).unwrap_or_else(|| panic!("no {path}"));
    model.read(id).cframe("CFrame").unwrap()
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    placewright_core::constraint::length([0, 1, 2].map(|axis| a[axis] - b[axis]))
}

/// The most and the least a thing moved from one picture to the next.
fn strides(places: &[[f32; 3]]) -> [f32; 2] {
    let strides = places.windows(2).map(|two| far(two[0], two[1]));
    let strides: Vec<f32> = strides.collect();
    let least = strides.iter().copied().fold(f32::MAX, f32::min);
    [least, strides.into_iter().fold(0.0, f32::max)]
}

#[test]
fn another_player_walks_evenly_between_steps_limbs_and_all() {
    let mut game = Game::new(place());
    game.join("Ada");
    game.join("Bob");
    game.push_input(0, InputEvent::KeyDown(Key::W));
    game.frames(40);
    quarters(&mut game, 10, |_| {});
    let (mut roots, mut heads) = (Vec::new(), Vec::new());
    quarters(&mut game, 30, |model| {
        roots.push(at(model, "Ada.HumanoidRootPart").position);
        heads.push(at(model, "Ada.Head").position);
    });
    // 16 studs a second, 240 pictures a second.
    let [least, most] = strides(&roots);
    assert!(least > 0.055 && most < 0.08, "{least} {most}");
    // The head bobs a little too.
    let [least, most] = strides(&heads);
    assert!(least > 0.045 && most < 0.09, "{least} {most}");
}

/// Ada drives and Bob sits beside her: his own client has the cart from the server, and
/// himself in it.
#[test]
fn a_passenger_goes_evenly_with_what_another_player_drives() {
    let mut game = Game::new(place());
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    game.server.run_source(
        "cart",
        r#"
        workspace.Gravity = 0
        local cart = Instance.new("VehicleSeat")
        cart.Name, cart.Size = "Cart", Vector3.new(4, 1, 4)
        cart.Position = Vector3.new(60, 20, 0)
        local other = Instance.new("Seat")
        other.Name, other.Size = "Other", Vector3.new(4, 1, 4)
        other.Position = Vector3.new(66, 20, 0)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = cart, other, cart
        cart.Parent, other.Parent = workspace, workspace
        cart:Sit(workspace.Ada.Humanoid)
        other:Sit(workspace.Bob.Humanoid)
        cart:SetNetworkOwner(game.Players.Ada)
        "#,
    );
    game.frames(60);
    game.clients[0].client.runtime.run_source(
        "go",
        "workspace.Cart.AssemblyLinearVelocity = Vector3.new(0, 0, 24)",
    );
    quarters(&mut game, 30, |_| {});
    let mut places = [Vec::new(), Vec::new(), Vec::new()];
    let paths = ["Other", "Bob.HumanoidRootPart", "Ada.Head"];
    quarters(&mut game, 30, |model| {
        for (places, path) in places.iter_mut().zip(paths) {
            places.push(at(model, path).position);
        }
    });
    for (places, path) in places.iter().zip(paths) {
        let [least, most] = strides(places);
        assert!(least > 0.08 && most < 0.12, "{path}: {least} {most}");
    }
    let held: Vec<f32> = (places[0].iter().zip(&places[1]))
        .map(|(seat, root)| far(*seat, *root))
        .collect();
    let [near, away] = [f32::min, f32::max].map(|pick| held.iter().copied().reduce(pick).unwrap());
    assert!(away - near < 0.01, "he stays in his seat: {near} {away}");
}
