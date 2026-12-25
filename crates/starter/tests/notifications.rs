//! The default notifications: what a script sends shows, waits its turn, goes by itself,
//! and answers with the button pressed.

mod support;

use placewright_script::{InputEvent, MouseButton};
use support::World;

const SEND: &str = r#"
local function send(note) game:GetService("StarterGui"):SetCore("SendNotification", note) end
local function cards()
    local gui = game.Players.LocalPlayer.PlayerGui:FindFirstChild("DefaultNotifications")
    local all = if gui then gui:GetChildren() else {}
    table.sort(all, function(a, b) return a.Position.Y.Offset < b.Position.Y.Offset end)
    return all
end
local function titles()
    for _, card in cards() do print(card.Title.Text) end
end
"#;

fn eval(world: &World, source: &str) -> Vec<String> {
    let printed = world.eval(&format!("{SEND}{source}"));
    world.frames(3);
    printed
}

#[test]
fn a_notification_shows_what_it_was_given_and_goes_by_itself() {
    let world = World::new();
    eval(
        &world,
        r#"send({ Title = "Found", Text = "A key", Icon = "rbxasset://key.png", Duration = 1 })"#,
    );
    let shown = eval(
        &world,
        "local card = cards()[1]
        print(card.Title.Text, card.Text.Text, card.Icon.Image, card:FindFirstChild('Button1'))",
    );
    assert_eq!(shown, ["Found A key rbxasset://key.png nil"]);
    world.frames(70);
    assert!(eval(&world, "titles()").is_empty());
}

#[test]
fn three_show_at_once_and_the_rest_wait() {
    let world = World::new();
    eval(
        &world,
        r#"
        for i = 1, 5 do send({ Title = "Note " .. i, Text = "", Duration = i }) end
        "#,
    );
    world.frames(20);
    assert_eq!(eval(&world, "titles()"), ["Note 1", "Note 2", "Note 3"]);
    world.frames(45);
    assert_eq!(eval(&world, "titles()"), ["Note 2", "Note 3", "Note 4"]);
}

#[test]
fn a_button_tells_the_callback_its_name_and_closes_the_card() {
    let world = World::new();
    eval(
        &world,
        r#"
        local answer = Instance.new("BindableFunction")
        answer.OnInvoke = function(name) _G.answered = name end
        send({ Title = "Trade?", Text = "", Button1 = "Yes", Button2 = "No", Callback = answer })
        send("not a table")
        "#,
    );
    world.frames(60);
    let at = eval(
        &world,
        "local b = cards()[1].Button2
        local at = b.AbsolutePosition + b.AbsoluteSize / 2 + game:GetService('GuiService'):GetGuiInset()
        print(at.X) print(at.Y)",
    );
    let at: Vec<f32> = at.iter().map(|n| n.parse().unwrap()).collect();
    world.push(InputEvent::MouseMove {
        position: [at[0], at[1]],
        delta: [0.0; 2],
    });
    world.push(InputEvent::MouseButtonDown(MouseButton::Left));
    world.frames(1);
    world.push(InputEvent::MouseButtonUp(MouseButton::Left));
    world.frames(3);
    assert_eq!(eval(&world, "print(_G.answered, #cards())"), ["No 0"]);
}
