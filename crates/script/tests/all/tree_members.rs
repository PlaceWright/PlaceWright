//! The rest of what `Instance`, the root and the value objects have.
#![allow(clippy::unwrap_used)]

mod support;

use support::World;

#[test]
fn a_property_goes_back_to_its_default() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local part = Instance.new("Part")
        print(part:IsPropertyModified("Transparency"), part:IsPropertyModified("Name"))
        part.Transparency = 0.5
        part.Name = "Mine"
        print(part:IsPropertyModified("Transparency"), part:IsPropertyModified("Name"))
        part:ResetPropertyToDefault("Transparency")
        print(part.Transparency, part:IsPropertyModified("Transparency"))
        local value = Instance.new("ObjectValue")
        value.Value = part
        print(value:IsPropertyModified("Value"))
        value:ResetPropertyToDefault("Value")
        print(value.Value, value:IsPropertyModified("Value"))
        print(part:GetStyled("Transparency"), typeof(part:GetStyledPropertyChangedSignal("Color")))
        print(typeof(part.StyledPropertiesChanged))
        "#,
    );
    let expected = [
        "false false",
        "true true",
        "0 false",
        "true",
        "nil false",
        "0 RBXScriptSignal",
        "RBXScriptSignal",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn a_copy_of_one_instance_has_none_of_its_children() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local part = Instance.new("Part", workspace)
        part.Name, part.Transparency, part.Archivable = "Own", 0.5, false
        Instance.new("Decal", part)
        part:AddTag("T")
        local copy = Instance.fromExisting(part)
        print(copy.Name, copy.Transparency, #copy:GetChildren(), copy.Parent, copy:HasTag("T"))
        print(pcall(Instance.fromExisting, workspace))
        "#,
    );
    let expected = [
        "Own 0.5 0 nil true",
        "false Unable to create an Instance of type \"Workspace\"",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn older_names_and_ways_still_work() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local folder = Instance.new("Folder", workspace)
        local part = Instance.new("Part", folder)
        print(folder.className, #folder:children(), #folder:getChildren(), part:isA("BasePart"))
        print(folder:findFirstChild("Part") == part, part:isDescendantOf(workspace))
        print(part:clone().Name, part.archivable, typeof(folder.childAdded))
        folder:Remove()
        print(folder.Parent, part.Parent)
        folder.Parent = workspace
        folder:destroy()
        print(pcall(folder.FindFirstDescendant, folder, "x"))
        part.Name = string.rep("n", 150)
        print(#part.Name)
        local connection = part.changed:connect(function() end)
        print(connection.connected)
        connection:disconnect()
        print(connection.Connected, typeof(part.Changed.wait))
        local sound = Instance.new("Sound")
        sound.Pitch = 1.5
        print(sound.PlaybackSpeed, sound.Pitch)
        "#,
    );
    let expected = [
        "Folder 1 1 true",
        "true true",
        "Part true RBXScriptSignal",
        "nil nil",
        "false FindFirstDescendant is disabled. Use FindFirstChild(name, true) instead",
        "100",
        "true",
        "false function",
        "1.5 1.5",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn a_child_that_takes_the_name_ends_the_wait() {
    for behavior in ["Deferred", "Immediate"] {
        let world = World::real_with(behavior);
        world.run(
            r#"
            task.spawn(function() print(workspace:WaitForChild("Late").Name) end)
            local part = Instance.new("Part", workspace)
            task.wait()
            part.Name = "Late"
            "#,
        );
        world.steps(3);
        world.assert_no_errors();
        assert_eq!(world.lines(), ["Late"], "{behavior}");
    }
}

#[test]
fn the_root_says_what_a_game_no_website_hosts_is() {
    let world = World::real();
    world.runtime.set_here(&placewright_script::Here {
        job: "a-job".to_owned(),
        ..Default::default()
    });
    let printed = world.printed(
        r#"
        print(game.PlaceId, game.GameId, game.CreatorId, game.PlaceVersion, game.JobId)
        print(game.CreatorType, game.MatchmakingType, `[{game.PrivateServerId}]`)
        print(game.PrivateServerOwnerId, `[{game.ServerRegion}]`, `[{game.VIPServerId}]`)
        print(game.Workspace == workspace, game.workspace == workspace)
        print(game.lighting == game:GetService("Lighting"), game.RunService.ClassName)
        print(game:IsLoaded(), `[{game:GetMessage()}]`, game:FindService("Workspace") == workspace)
        print(game:FindService("Teams"), game:getService("Teams").ClassName, game:FindService("Teams"))
        print(pcall(game.FindService, game, "Part"))
        "#,
    );
    let expected = [
        "0 0 0 0 a-job",
        "Enum.CreatorType.User Enum.MatchmakingType.Default []",
        "0 [] []",
        "true true",
        "false RunService",
        "true [] true",
        "nil Teams Teams",
        "false 'Part' is not a valid Service name",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn the_root_tells_of_services_and_of_every_change() {
    let world = World::real();
    let printed = world.printed(
        r#"
        game.ServiceAdded:Connect(function(service) print("service", service.Name) end)
        game.ItemChanged:Connect(function(item, name) print("item", item.Name, name) end)
        game:GetService("Teams")
        local part = Instance.new("Part")
        part.Anchored = true
        part.Parent = workspace
        part.Anchored = false
        "#,
    );
    let expected = [
        "item Teams Parent",
        "service Teams",
        "item Part Parent",
        "item Part Anchored",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn bound_functions_run_when_the_game_closes() {
    let world = World::real();
    world.run(
        r#"
        game.Close:Connect(function() print("closing") end)
        game:BindToClose(function(reason) print(reason) task.wait(0.1) print("saved") end)
        game:BindToClose(function() print("quick") end)
        game.OnClose = function() print("older") end
        "#,
    );
    world.steps(5);
    assert!(world.lines().is_empty());
    world.runtime.begin_close();
    assert!(!world.runtime.is_closed());
    world.steps(20);
    assert!(world.runtime.is_closed());
    // A second time does nothing.
    world.runtime.begin_close();
    let expected = [
        "Enum.CloseReason.ServerEmpty",
        "quick",
        "older",
        "closing",
        "saved",
    ];
    assert_eq!(world.lines(), expected);
}

#[test]
fn a_value_object_tells_its_value() {
    let world = World::real();
    let printed = world.printed(
        r#"
        for class, value in {
            IntValue = 5, NumberValue = 1.5, StringValue = "s", BoolValue = true,
            Vector3Value = Vector3.one, CFrameValue = CFrame.new(1, 2, 3),
            Color3Value = Color3.new(1, 0, 0), BrickColorValue = BrickColor.Red(),
            RayValue = Ray.new(Vector3.zero, Vector3.one), ObjectValue = workspace,
        } do
            local object = Instance.new(class)
            local heard
            object.Changed:Connect(function(new) heard = new end)
            object.Value = value
            task.delay(0, function()
                if object.Value ~= value or heard ~= value then print("wrong", class, heard) end
            end)
        end
        local int = Instance.new("IntValue")
        int.Changed:Connect(function(new) print("new", new) end)
        int.changed:Connect(function(new) print("older", new) end)
        int:GetPropertyChangedSignal("Name"):Connect(function() print("named") end)
        int.Name = "Score"
        int.Value = 3
        "#,
    );
    assert_eq!(printed, ["named", "new 3", "older 3"]);
    world.steps(2);
    assert_eq!(world.lines().len(), 3);
}

#[test]
fn a_constrained_value_stays_between_its_limits() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local value = Instance.new("IntConstrainedValue")
        value.Changed:Connect(function(new) print("new", new) end)
        value.Value = 25
        print(value.Value, value.ConstrainedValue)
        value.MaxValue = 7
        print(value.Value)
        local number = Instance.new("DoubleConstrainedValue")
        number.ConstrainedValue = -3
        print(number.Value)
        number.Value = 0.25
        print(number.Value)
        "#,
    );
    assert_eq!(printed, ["10 10", "7", "0", "0.25", "new 10", "new 7"]);
}

#[test]
fn a_script_is_asked_for_the_actor_above_it() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local actor = Instance.new("Actor", workspace)
        local part = Instance.new("Part", actor)
        print(part:GetActor() == actor, actor:GetActor() == actor, workspace:GetActor())
        "#,
    );
    assert_eq!(printed, ["true true nil"]);
}

#[test]
fn the_older_name_of_a_torsion_springs_limits_still_works() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local spring = Instance.new("TorsionSpringConstraint")
        spring.LimitEnabled = true
        print(spring.LimitsEnabled, spring.LimitEnabled)
        "#,
    );
    assert_eq!(printed, ["true true"]);
}
