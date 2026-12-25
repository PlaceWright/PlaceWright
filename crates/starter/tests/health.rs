//! The default health bar: it shows while the character is hurt.

mod support;

use support::World;

const LOOK: &str = r#"
    local gui = game.Players.LocalPlayer.PlayerGui:FindFirstChild("DefaultHealth")
    if gui and gui.Enabled then
        print(math.round(gui.Bar.Fill.Size.X.Scale * 100), gui.Bar.Fill.BackgroundColor3.R > 0.9)
    else
        print("none")
    end
"#;

#[test]
fn the_bar_shows_while_the_character_is_hurt() {
    let world = World::new();
    world.frames(30);
    let look = || world.eval(LOOK).join("");
    let health = |health: f32| {
        let set = format!("game.Players.LocalPlayer.Character.Humanoid.Health = {health}");
        world.eval(&set);
        world.frames(40);
    };
    assert_eq!(look(), "none");
    health(25.0);
    // It heals a little meanwhile.
    let shown = look();
    let (share, red) = shown.split_once(' ').unwrap();
    let share: f32 = share.parse().unwrap();
    assert!((24.0..29.0).contains(&share) && red == "true", "{shown}");
    let switch = |on: bool| {
        world.eval(&format!(
            "game:GetService('StarterGui'):SetCoreGuiEnabled(Enum.CoreGuiType.Health, {on})"
        ));
        world.frames(2);
    };
    switch(false);
    assert_eq!(look(), "none");
    switch(true);
    assert_ne!(look(), "none");
    health(100.0);
    assert_eq!(look(), "none");
}
