//! `StarterGui:SetCore` and `GetCore`, the older top bar members, and what the host asks
//! of them.

mod support;

use placewright_core::Value;
use support::World;

const FAILS: &str = r#"
    _G.fails = function(words, f, ...)
        local ok, message = pcall(f, ...)
        assert(not ok and string.find(tostring(message), words, 1, true), tostring(message))
    end
    _G.gui = game:GetService("StarterGui")
"#;

/// Runs it, and fails the test if it does.
#[track_caller]
fn ok(world: &World, source: &str) {
    world.printed(source);
}

fn world() -> World {
    let world = World::played();
    ok(&world, FAILS);
    world
}

#[test]
fn a_switch_is_what_a_script_set_and_ignores_what_is_no_switch() {
    let world = world();
    ok(
        &world,
        r#"
        local gui = _G.gui
        local first = {
            TopbarEnabled = true, ChatActive = false, PointsNotificationsActive = true,
            BadgesNotificationsActive = true, AvatarContextMenuEnabled = false,
            DevConsoleVisible = false, ResetButtonCallback = true,
        }
        for name, value in first do
            assert(gui:GetCore(name) == value, name)
            gui:SetCore(name, not value)
            assert(gui:GetCore(name) == not value, name)
            gui:SetCore(name, "neither")
            assert(gui:GetCore(name) == not value, name)
        end
        assert(gui:GetCore("ChatWindowSize") == nil)
        gui:SetCore("ChatWindowSize", UDim2.fromScale(1, 1))
        assert(gui:GetCore("ChatWindowSize") == UDim2.fromScale(1, 1))
        assert(#gui:GetCore("GetBlockedUserIds") == 0)
        local blocked = gui:GetCore("PlayerBlockedEvent")
        assert(blocked:IsA("BindableEvent") and blocked == gui:GetCore("PlayerBlockedEvent"))
        assert(blocked ~= gui:GetCore("PlayerMutedEvent"))
        gui:SetCore("ChatMakeSystemMessage", { Text = "hello" })
        _G.fails("SetCore: Nope has not been registered by the CoreScripts",
            gui.SetCore, gui, "Nope", 1)
        _G.fails("GetCore: SendNotification has not been registered by the CoreScripts",
            gui.GetCore, gui, "SendNotification")
        _G.fails("Argument 1 missing or nil", gui.GetCore, gui)
        "#,
    );
    assert!(!world.runtime.has_top_bar());
}

#[test]
fn what_nobody_takes_is_kept_up_to_a_hundred() {
    let world = world();
    ok(
        &world,
        r#"
        for i = 1, 102 do _G.gui:SetCore("SendNotification", { Title = i }) end
        local all = _G.gui:GetCore("PlaceWrightNotifications")
        assert(#all == 100 and all[1].Title == 3 and all[100].Title == 102)
        assert(_G.gui:GetCore("PlaceWrightNotifications") == nil)
        "#,
    );
}

#[test]
fn a_reset_kills_the_character_or_tells_the_script_that_asked() {
    let world = world();
    assert!(world.runtime.can_reset());
    ok(&world, r#"_G.gui:SetCore("ResetButtonCallback", false)"#);
    assert!(!world.runtime.can_reset());
    world.runtime.reset_character();
    ok(
        &world,
        r#"
        local event = Instance.new("BindableEvent")
        event.Event:Connect(function() _G.asked = true end)
        _G.gui:SetCore("ResetButtonCallback", event)
        assert(_G.gui:GetCore("ResetButtonCallback") == event)
        "#,
    );
    assert!(world.runtime.can_reset());
    world.runtime.reset_character();
    let health = || {
        let model = world.model.borrow();
        let workspace = model.service("Workspace").unwrap();
        let all = model.descendants(workspace).unwrap();
        let person = all
            .into_iter()
            .find(|id| model.is_a(*id, "Humanoid") == Ok(true));
        model.get(person.unwrap(), "Health").unwrap()
    };
    assert_eq!(health(), Value::Number(100.0));
    ok(
        &world,
        r#"assert(_G.asked) _G.gui:SetCore("ResetButtonCallback", true)"#,
    );
    world.runtime.reset_character();
    assert_eq!(health(), Value::Number(0.0));
}

#[test]
fn the_older_top_bar_keeps_its_transparency() {
    let world = world();
    ok(
        &world,
        r#"
        local gui = game:GetService("Players").LocalPlayer:WaitForChild("PlayerGui")
        assert(gui:GetTopbarTransparency() == 0.5)
        local told
        gui.TopbarTransparencyChangedSignal:Connect(function(value) told = value end)
        gui:SetTopbarTransparency(3)
        assert(gui:GetTopbarTransparency() == 1)
        task.wait()
        assert(told == 1)
        "#,
    );
}
