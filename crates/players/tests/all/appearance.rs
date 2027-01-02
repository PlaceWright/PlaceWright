//! How a character looks: accessories, body colours, size, and descriptions of it all.

use crate::support::{baseplate, World};
use placewright_core::Value;
use placewright_script::Outcome;

const HELPERS: &str = r#"
function hat(name, attachment)
    local hat = Instance.new("Accessory")
    hat.Name = name
    local handle = Instance.new("Part")
    handle.Name, handle.Size = "Handle", Vector3.new(1, 1, 2)
    local at = Instance.new("Attachment")
    at.Name, at.Position = attachment, Vector3.new(0, -0.5, 0)
    at.Parent = handle
    handle.Parent = hat
    return hat
end
function near(a, b) return (a - b).Magnitude < 0.01 end
player = game.Players.LocalPlayer
character = player.Character
humanoid = character and character:FindFirstChild("Humanoid")
"#;

/// A world with a player standing in it, and what a test's chunk printed.
fn run(source: &str) -> (World, Vec<String>) {
    let world = World::joined();
    world.steps(30);
    let printed = eval(&world, source);
    (world, printed)
}

fn eval(world: &World, source: &str) -> Vec<String> {
    world.clear_output();
    // Each chunk has globals of its own.
    let source = format!("{HELPERS}\n{source}");
    let outcome = world.runtime.run_source("test", &source);
    world.steps(6);
    let output = world.output.borrow_mut().split_off(0);
    assert_ne!(outcome, Outcome::Failed, "{output:?}");
    output.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn an_accessory_hangs_on_the_attachment_of_its_name() {
    let (world, printed) = run(r#"
        humanoid:AddAccessory(hat("Cap", "HatAttachment"))
        hat("Cape", "BodyBackAttachment").Parent = character
        hat("Tail", "NoSuchAttachment").Parent = character
        task.wait()
        for _, worn in humanoid:GetAccessories() do
            local weld = worn.Handle:FindFirstChild("AccessoryWeld")
            print(worn, weld and weld.Part1)
        end
        local top = character.Head.HatAttachment.WorldPosition
        print(near(character.Cap.Handle.HatAttachment.WorldPosition, top))
        character.Cape.Parent = workspace
        task.wait()
        print(workspace.Cape.Handle:FindFirstChild("AccessoryWeld"))
        "#);
    assert_eq!(
        printed,
        ["Cap Head", "Cape UpperTorso", "Tail nil", "true", "nil"]
    );
    let printed = eval(
        &world,
        r#"
        humanoid:RemoveAccessories()
        print(#humanoid:GetAccessories(), workspace:FindFirstChild("Cape"))
        "#,
    );
    assert_eq!(printed, ["0 Cape"]);
}

#[test]
fn body_colors_colour_the_limbs_they_name() {
    let (world, printed) = run(r#"
        local colors = Instance.new("BodyColors")
        colors.HeadColor3 = Color3.new(1, 0, 0)
        colors.LeftArmColor3 = Color3.new(0, 1, 0)
        colors.TorsoColor3 = Color3.new(0, 0, 1)
        colors.Parent = character
        task.wait()
        print(character.Head.Color == Color3.new(1, 0, 0))
        print(character.LeftHand.Color == Color3.new(0, 1, 0))
        print(character.LowerTorso.Color == Color3.new(0, 0, 1))
        character.Head.Color = Color3.new(1, 1, 1)
        colors.LeftArmColor3 = Color3.new(1, 1, 0)
        task.wait()
        print(character.LeftUpperArm.Color == Color3.new(1, 1, 0))
        print(character.Head.Color == Color3.new(1, 1, 1))
        "#);
    assert_eq!(printed, ["true"; 5]);
    world.no_errors();
}

#[test]
fn what_is_drawn_of_our_clothes_never_lies_over_others_or_on_a_bare_arm() {
    let (world, printed) = run(r#"
        local function drawn(name)
            local count = 0
            for _, decal in character[name]:GetChildren() do
                if decal:IsA("Decal") then count += 1 end
            end
            return count
        end
        local humanoid = character.Humanoid
        print(drawn("UpperTorso") > 0, drawn("LowerTorso") > 0, drawn("LeftUpperArm") > 0)
        -- A shirt as dark as its sleeves is one shirt.
        local colors = Instance.new("HumanoidDescription")
        colors.TorsoColor, colors.LeftArmColor = Color3.new(0, 0, 1), Color3.new(0, 0, 1)
        colors.RightArmColor = Color3.new(1, 0, 0)
        humanoid:ApplyDescription(colors)
        print(drawn("UpperTorso") > 0, drawn("LeftUpperArm") > 0, drawn("RightUpperArm"))
        -- A shirt lies on the hips too, and leaves the shoes.
        local shirt = Instance.new("HumanoidDescription")
        shirt.Shirt = 5
        humanoid:ApplyDescription(shirt)
        print(drawn("UpperTorso"), drawn("LowerTorso"), drawn("LeftUpperArm"), drawn("LeftFoot") > 0, drawn("Head") > 0)
        "#);
    assert_eq!(
        printed,
        ["true true true", "true true 0", "0 0 0 true true"]
    );
    world.no_errors();
}

#[test]
fn a_body_takes_the_size_its_numbers_say_and_stands_on_its_feet() {
    let (world, printed) = run(r#"
        humanoid:AddAccessory(hat("Cap", "HatAttachment"))
        local d = humanoid:GetAppliedDescription()
        d.HeightScale, d.WidthScale, d.HeadScale = 2, 1.5, 3
        head, hip = character.Head.Size, humanoid.HipHeight
        humanoid:ApplyDescription(d)
        print(near(character.Head.Size, head * 3), math.abs(humanoid.HipHeight - hip * 2) < 0.01)
        print(near(character.UpperTorso.Size, Vector3.new(1.943 * 1.5, 1.698 * 2, 1.004)))
        print(near(character.Cap.Handle.Size, Vector3.new(3, 3, 6)))
        print(humanoid.BodyHeightScale.Value, humanoid.HeadScale.Value)
        "#);
    assert_eq!(printed, ["true true", "true", "true", "2 3"]);
    world.steps(60);
    let printed = eval(
        &world,
        r#"
        local foot = character.LeftFoot
        print(math.abs(foot.Position.Y - foot.Size.Y / 2 - 1) < 0.1, humanoid:GetState().Name)
        humanoid.BodyHeightScale.Value = 1
        task.wait()
        print(math.abs(humanoid.HipHeight - 2.191) < 0.01)
        humanoid.AutomaticScalingEnabled = false
        humanoid.BodyHeightScale.Value = 3
        task.wait()
        print(math.abs(humanoid.HipHeight - 2.191) < 0.01)
        local copy = character:Clone()
        copy.Humanoid.AutomaticScalingEnabled = true
        copy.Humanoid.BodyHeightScale.Value = 1
        copy.Parent = workspace
        task.wait()
        print(near(copy.UpperTorso.Size, character.UpperTorso.Size))
        "#,
    );
    assert_eq!(printed, ["true Running", "true", "true", "true"]);
}

#[test]
fn a_description_is_put_on_and_read_back() {
    let (world, printed) = run(r#"
        humanoid.ApplyDescriptionFinished:Connect(function(d) print("finished", d.Shirt) end)
        local shoulders = character.UpperTorso.Color
        local same = humanoid:GetAppliedDescription()
        humanoid:ApplyDescription(same)
        print(character.LeftUpperArm.Color == shoulders)
        local worn = Instance.new("AccessoryDescription")
        worn.Instance = hat("Cap", "HatAttachment")
        worn.Position = Vector3.new(0, 1, 0)
        worn.Parent = same
        same.Shirt, same.Pants, same.GraphicTShirt, same.Face = 11, 12, 13, 14
        same.HeadColor = Color3.new(1, 0, 0)
        humanoid:ApplyDescriptionAsync(same)
        print(character.Shirt.ShirtTemplate, character.Pants.PantsTemplate)
        print(character["Shirt Graphic"].Graphic, character.Head.face.Texture)
        print(character.Head.Color == Color3.new(1, 0, 0), character.UpperTorso:FindFirstChildOfClass("Decal"))
        local above = character.Head.HatAttachment.WorldPosition + Vector3.new(0, 1.5, 0)
        print(near(character.Cap.Handle.Position, above))
        local back = humanoid:GetAppliedDescription()
        print(back.Shirt, back:FindFirstChildOfClass("AccessoryDescription"):GetAppliedInstance())
        back:ClearAllChildren()
        back.Shirt = 0
        humanoid:ApplyDescription(back)
        print(character:FindFirstChild("Shirt"), character:FindFirstChild("Cap"), character.Pants)
        "#);
    assert_eq!(
        printed,
        [
            "finished 0",
            "true",
            "finished 11",
            "rbxassetid://11 rbxassetid://12",
            "rbxassetid://13 rbxassetid://14",
            "true nil",
            "true",
            "11 Cap",
            "finished 0",
            "nil nil Pants"
        ]
    );
    world.no_errors();
}

#[test]
fn an_asset_id_is_looked_for_among_the_games_own_models() {
    let world = World::over(baseplate());
    let hat = {
        let mut model = world.model.borrow_mut();
        let hat = model.create("Accessory").unwrap();
        let handle = model.create("Part").unwrap();
        for (id, name) in [(hat, "Crown"), (handle, "Handle")] {
            model.set(id, "Name", Value::string(name)).unwrap();
        }
        let at = model.create("Attachment").unwrap();
        model
            .set(at, "Name", Value::string("HatAttachment"))
            .unwrap();
        model.set_parent(at, Some(handle)).unwrap();
        model.set_parent(handle, Some(hat)).unwrap();
        hat
    };
    world.runtime.add_model(77, hat);
    world.join();
    world.steps(10);
    let printed = eval(
        &world,
        r#"
        local d = humanoid:GetAppliedDescription()
        d.HatAccessory = "77, 88"
        humanoid:ApplyDescription(d)
        print(#humanoid:GetAccessories(), character.Crown.Handle.AccessoryWeld.Part1)
        "#,
    );
    assert_eq!(printed.len(), 2, "{printed:?}");
    assert!(printed[0].contains("88"), "{printed:?}");
    assert_eq!(printed[1], "1 Head");
}

#[test]
fn what_a_player_chose_is_worn_at_every_spawn() {
    let world = World::over(baseplate());
    let look = [
        ("HeadColor".to_owned(), Value::Color3([1.0, 0.0, 0.0])),
        ("HeightScale".to_owned(), Value::Number(1.5)),
    ];
    world.runtime.set_appearance(1, &look).unwrap();
    assert!(world
        .runtime
        .set_appearance(1, &[("NoSuch".to_owned(), Value::Bool(true))])
        .is_err());
    world.run(
        r#"
        game.Players.PlayerAdded:Connect(function(player)
            player.CharacterAppearanceLoaded:Connect(function(character)
                if not character.Parent then return end
                print("loaded", character.Head.Color == Color3.new(1, 0, 0), character.Humanoid:FindFirstChild("BodyHeightScale") and character.Humanoid.BodyHeightScale.Value)
            end)
        end)
        "#,
    );
    world.join();
    world.run("game.Players.LocalPlayer:LoadCharacter()");
    world.steps(2);
    assert_eq!(world.printed(), ["loaded true 1.5", "loaded true 1.5"]);
    let printed = eval(
        &world,
        r#"
        local own = game.Players:GetHumanoidDescriptionFromUserId(1)
        local other = game.Players:GetHumanoidDescriptionFromUserIdAsync(999)
        print(own.HeightScale, other.HeightScale, player.CharacterAppearanceId)
        local starter = Instance.new("HumanoidDescription")
        starter.Name, starter.WidthScale = "StarterHumanoidDescription", 2
        starter.Parent = game:GetService("StarterPlayer")
        player:LoadCharacter()
        print(player.Character.Humanoid.BodyWidthScale.Value, player.Character.Humanoid.BodyHeightScale.Value)
        starter:Destroy()
        local d = Instance.new("HumanoidDescription")
        d.DepthScale = 3
        player:LoadCharacterWithHumanoidDescription(d)
        print(player.Character.Humanoid.BodyDepthScale.Value)
        player.CanLoadCharacterAppearance = false
        player:LoadCharacter()
        print(player.Character.Humanoid:FindFirstChild("BodyHeightScale"))
        "#,
    );
    let printed: Vec<_> = printed
        .iter()
        .filter(|p| !p.starts_with("loaded"))
        .collect();
    assert_eq!(printed, ["1.5 1 1", "2 1", "3", "nil"]);
}

#[test]
fn a_model_is_made_from_a_description_of_either_kind() {
    let (world, printed) = run(r#"
        local d = Instance.new("HumanoidDescription")
        d.TorsoColor = Color3.new(0, 0, 1)
        for _, kind in { "R15", "R6" } do
            local model = game.Players:CreateHumanoidModelFromDescription(d, Enum.HumanoidRigType[kind])
            local torso = model:FindFirstChild("UpperTorso") or model:FindFirstChild("Torso")
            print(model.Parent, model.Humanoid.RigType.Name, torso, torso.Color == Color3.new(0, 0, 1))
            model.Name = kind
            model.HumanoidRootPart.CFrame = CFrame.new(if kind == "R6" then 20 else 30, 5, 0)
            model.Parent = workspace
        end
        print(game.Players:CreateHumanoidModelFromUserId(5).Humanoid.RigType.Name)
        "#);
    assert_eq!(
        printed,
        ["nil R15 UpperTorso true", "nil R6 Torso true", "R15"]
    );
    world.steps(120);
    let printed = eval(
        &world,
        r#"
        local body = workspace.R6
        print(body.Humanoid:GetState().Name, body.Humanoid:GetLimb(body["Left Arm"]).Name)
        local leg = body["Left Leg"]
        print(math.abs(leg.Position.Y - 1) < 0.2, near(leg.Position - body.Torso.Position, Vector3.new(-0.5, -2, 0)))
        "#,
    );
    assert_eq!(printed, ["Running LeftArm", "true true"]);
}

#[test]
fn a_limb_is_replaced_and_a_rig_is_built_from_attachments() {
    let (world, printed) = run(r#"
        local hand = Instance.new("Part")
        hand.Size = Vector3.new(2, 2, 2)
        print(humanoid:GetBodyPartR15(character.RightHand).Name, humanoid:GetLimb(character.LeftFoot).Name)
        print(humanoid:ReplaceBodyPartR15(Enum.BodyPartR15.RightHand, hand))
        print(character.RightHand == hand, hand.RightWrist.Part1 == hand, hand.RightWrist.Part0)
        print(humanoid:GetBodyPartR15(workspace.SpawnLocation).Name, humanoid:GetCanCollideOnDeath(hand, true))
        print(pcall(humanoid.GetLimb, humanoid, workspace.SpawnLocation))

        local body = Instance.new("Model")
        for _, name in { "HumanoidRootPart", "LowerTorso", "UpperTorso" } do
            local part = Instance.new("Part")
            part.Name, part.Size, part.Parent = name, Vector3.new(2, 1, 1), body
        end
        local function at(part, name, y)
            local a = Instance.new("Attachment")
            a.Name, a.Position, a.Parent = name .. "RigAttachment", Vector3.new(0, y, 0), body[part]
        end
        at("HumanoidRootPart", "Root", -0.5) at("LowerTorso", "Root", 0)
        at("LowerTorso", "Waist", 0.5) at("UpperTorso", "Waist", -0.5)
        local h = Instance.new("Humanoid")
        h.Parent = body
        h:BuildRigFromAttachments()
        print(body.LowerTorso.Root.Part0, body.UpperTorso.Waist.Part0, near(body.UpperTorso.Position - body.LowerTorso.Position, Vector3.new(0, 1, 0)))
        "#);
    assert_eq!(
        printed[..4],
        [
            "RightHand LeftLeg",
            "true",
            "true true RightLowerArm",
            "Unknown true"
        ]
    );
    assert!(printed[4].starts_with("false"), "{printed:?}");
    assert_eq!(printed[5], "HumanoidRootPart LowerTorso true");
    world.no_errors();
}

#[test]
fn a_description_lists_accessories_and_emotes() {
    let (world, printed) = run(r#"
        local d = Instance.new("HumanoidDescription")
        d.EmotesChanged:Connect(function(emotes) print("changed", emotes.Wave and emotes.Wave[1]) end)
        d.EquippedEmotesChanged:Connect(function(list) print("equipped", list[1].Name, list[1].Slot) end)
        d.HatAccessory = "1,2"
        d:SetAccessories({ { AssetId = 5, AccessoryType = Enum.AccessoryType.Jacket, Order = 3 } }, false)
        print(#d:GetAccessories(false), #d:GetAccessories(true), d:GetAccessories(false)[1].Order)
        d:SetAccessories({ { AssetId = 9, AccessoryType = Enum.AccessoryType.Hair } }, true)
        print(d.HatAccessory == "", d.HairAccessory, #d:GetAccessories(true))
        d:AddEmote("Wave", 4)
        d:AddEmote("Wave", 5)
        d:SetEquippedEmotes({ "Wave" })
        local copy = d:Clone()
        print(#copy:GetEmotes().Wave, copy:GetEquippedEmotes()[1].Name)
        copy:RemoveEmote("Wave")
        print(next(copy:GetEmotes()))
        humanoid:ApplyDescription(d)
        print(humanoid:PlayEmoteAsync("Wave"), pcall(humanoid.PlayEmote, humanoid, "Bow"))
        print(#humanoid:GetPlayingAnimationTracks())
        "#);
    assert_eq!(
        printed,
        [
            "1 3 3",
            "true 9 1",
            "changed 4",
            "changed 4",
            "equipped Wave 1",
            "2 Wave",
            "nil",
            "the asset 9 of a HumanoidDescription is not among the game's own models",
            // Nothing here plays emotes: that is for the character's animation script.
            "false false No emote exists with name Bow",
            "0"
        ]
    );
    let _ = world;
}

#[test]
fn layered_clothing_is_laid_as_its_description_says() {
    let (_world, printed) = run(r#"
        local function dressed(given, layered)
            local jacket = hat("Jacket", "BodyFrontAttachment")
            if layered then
                local layer = Instance.new("WrapLayer")
                layer.Puffiness = 0.25
                layer.Parent = jacket.Handle
            end
            local d = Instance.new("HumanoidDescription")
            local said = Instance.new("AccessoryDescription")
            said.Instance = jacket
            for name, value in given do said[name] = value end
            said.Parent = d
            humanoid:ApplyDescription(d)
            local handle = character.Jacket.Handle
            local kept = humanoid.HumanoidDescription.AccessoryDescription.IsLayered
            return kept, handle.Size.Z, handle:FindFirstChild("WrapLayer"), handle
        end
        local big = Vector3.new(1, 1, 3)
        local kept, long, layer = dressed({ IsLayered = true, Order = 4, Puffiness = 0.5, Scale = big, Position = Vector3.one }, true)
        print(kept, math.round(long), layer.Order, layer.Puffiness)
        kept, long, layer = dressed({ Order = 2 }, true)
        print(kept, layer.Order, layer.Puffiness)
        kept, long, layer = dressed({ IsLayered = true, Scale = big }, false)
        print(kept, math.round(long), layer)
        local d = Instance.new("HumanoidDescription")
        d:SetAccessories({ { AssetId = 5, AccessoryType = Enum.AccessoryType.Jacket, Order = 3, Puffiness = 0.75 } }, false)
        local listed = d:GetAccessories(false)[1]
        print(listed.Order, listed.Puffiness, listed.IsLayered)
        "#);
    assert_eq!(
        printed,
        ["true 2 4 0.5", "true 2 0.25", "false 6 nil", "3 0.75 true"]
    );
}
