//! What a game's own pack answers by asset id: models for scripts and for what characters
//! wear, and what is said of assets, bundles, outfits and users.

use std::rc::Rc;

use crate::support::{baseplate, World};
use placewright_core::Value;
use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_place::ModelFile;
use placewright_script::{Outcome, User};
use placewright_simulation::details::DetailFeed;
use placewright_simulation::models::ModelFeed;

const CRATE: &str = r#"
<Item class="Model" referent="A"><Properties><string name="Name">Crate</string></Properties>
  <Item class="Part" referent="B"><Properties><string name="Name">Box</string></Properties></Item>
</Item>
<Item class="Folder" referent="C"><Properties><string name="Name">Notes</string></Properties></Item>"#;

const MODULE: &str = r#"
<Item class="ModuleScript" referent="A"><Properties><string name="Name">MainModule</string>
  <ProtectedString name="Source">print("loading")
    task.wait()
    return { sum = require(script.Inner) }</ProtectedString></Properties>
  <Item class="ModuleScript" referent="B"><Properties><string name="Name">Inner</string>
    <ProtectedString name="Source">return 40 + 2</ProtectedString></Properties></Item>
</Item>"#;

/// One that is done with itself once it has loaded.
const PASSING: &str = r#"
<Item class="ModuleScript" referent="A"><Properties><string name="Name">MainModule</string>
  <ProtectedString name="Source">script:Destroy() return 42</ProtectedString></Properties></Item>"#;

const HAT: &str = r#"
<Item class="Accessory" referent="A"><Properties><string name="Name">Crown</string></Properties>
  <Item class="Part" referent="B"><Properties><string name="Name">Handle</string></Properties>
    <Item class="Attachment" referent="C"><Properties>
      <string name="Name">HatAttachment</string></Properties></Item>
  </Item></Item>"#;

const SHIRT: &str = r#"
<Item class="Shirt" referent="A"><Properties><string name="Name">Shirt</string>
  <Content name="ShirtTemplate"><url>rbxassetid://500</url></Content></Properties></Item>"#;

/// An arm as a package has it: a folder for each kind of rig.
const ARM: &str = r#"
<Item class="Folder" referent="A"><Properties><string name="Name">R6</string></Properties>
  <Item class="CharacterMesh" referent="B"><Properties><string name="Name">Old</string></Properties></Item>
</Item>
<Item class="Folder" referent="C"><Properties><string name="Name">R15</string></Properties>
  <Item class="Part" referent="D"><Properties><string name="Name">LeftHand</string>
    <token name="Material">1040</token></Properties></Item>
</Item>"#;

const BLUSH: &str = r#"
<Item class="Decal" referent="A"><Properties><string name="Name">Blush</string>
  <Content name="Texture"><url>rbxassetid://600</url></Content></Properties></Item>"#;

/// A leg as a game's own body part has it: a surface for clothes that is its own, and the
/// attachments its joints are made at.
fn leg() -> String {
    let part = |name: &str, size: [f32; 3], ends: [(&str, f32); 2]| {
        let mut inside = String::from(
            "<Item class=\"WrapTarget\"><Properties><Content name=\"CageMeshId\">\
             <url>rbxassetid://900</url></Content></Properties></Item>",
        );
        for (joint, y) in ends.iter().filter(|(joint, _)| !joint.is_empty()) {
            inside += &format!(
                "<Item class=\"Attachment\"><Properties>\
                 <string name=\"Name\">Left{joint}RigAttachment</string>\
                 <CoordinateFrame name=\"CFrame\"><X>0</X><Y>{y}</Y><Z>0</Z>\
                 <R00>1</R00><R01>0</R01><R02>0</R02><R10>0</R10><R11>1</R11><R12>0</R12>\
                 <R20>0</R20><R21>0</R21><R22>1</R22></CoordinateFrame></Properties></Item>"
            );
        }
        let [x, y, z] = size;
        format!(
            "<Item class=\"MeshPart\"><Properties><string name=\"Name\">Left{name}</string>\
             <Vector3 name=\"size\"><X>{x}</X><Y>{y}</Y><Z>{z}</Z></Vector3></Properties>\
             {inside}</Item>"
        )
    };
    format!(
        "<Item class=\"Folder\"><Properties><string name=\"Name\">R15Fixed</string></Properties>\
         {}{}{}</Item>",
        part(
            "UpperLeg",
            [0.6, 1.4, 0.6],
            [("Hip", 0.45), ("Knee", -0.45)]
        ),
        part(
            "LowerLeg",
            [0.5, 1.3, 0.5],
            [("Knee", 0.42), ("Ankle", -0.6)]
        ),
        part("Foot", [0.6, 0.3, 1.1], [("Ankle", 0.1), ("", 0.0)]),
    )
}

const DETAILS: &str = r#"{
  "Assets": {
    "11": {"Name": "Crown", "AssetId": 11, "AssetTypeId": 8, "Creator": {"Name": "", "CreatorTargetId": 7}},
    "20": {"Name": "Tune", "AssetId": 20, "AssetTypeId": 3, "Duration": 2.5, "Artist": "Us", "AudioType": "Music"}
  },
  "Bundles": {"5": {"Id": 5, "Name": "Royal", "BundleType": "BodyParts",
    "Items": [{"Id": 11, "Name": "Crown", "Type": "Asset"}, {"Id": 7, "Name": "Look", "Type": "UserOutfit"}]}},
  "Places": [{"Name": "Start", "PlaceId": 1}, {"Name": "Cave", "PlaceId": 2}],
  "Outfits": {"7": {"HatAccessory": "11", "Shirt": 12, "HeightScale": 0.9, "HeadColor": [1, 0, 0]}},
  "Users": {"42": {"LeftArm": 13, "TorsoColor": [0, 0, 1]}},
  "Everyone": {"HatAccessory": "11"}
}"#;

/// A world whose pack has the models and the details, and its feeds.
struct Fed {
    world: World,
    models: ModelFeed,
    details: DetailFeed,
}

fn fed() -> Fed {
    let world = World::over(baseplate());
    let classes = Rc::new(placewright_classdata::class_db());
    let mut pack = PackBuilder::new();
    for (id, items) in [
        (1, CRATE),
        (2, MODULE),
        (3, PASSING),
        (11, HAT),
        (12, SHIRT),
        (13, ARM),
        (14, BLUSH),
        (15, &leg()),
    ] {
        let file = format!("<roblox version=\"4\">{items}</roblox>");
        let mut file = ModelFile::open(file.as_bytes(), &classes).unwrap();
        pack.add(&ids::model(id), Kind::Model, file.write().unwrap());
    }
    pack.add(ids::DETAILS, Kind::Details, DETAILS.as_bytes().to_vec());
    let pack = pack.build("test", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let loader = || Loader::new(Box::new(fetch.clone()), Location::Folder("pack".into()));
    world.runtime.feed_models();
    world.runtime.feed_details();
    Fed {
        models: ModelFeed::new(loader()),
        details: DetailFeed::new(loader()),
        world,
    }
}

impl Fed {
    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            let runtime = &self.world.runtime;
            self.details.run(runtime, runtime.time());
            self.models.run(runtime, runtime.time());
            self.world.steps(1);
        }
    }

    /// What a chunk printed, given time to end, with no error.
    fn run(&mut self, source: &str) -> Vec<String> {
        self.world.clear_output();
        let outcome = self.world.runtime.run_source("test", source);
        assert_ne!(outcome, Outcome::Failed, "{:?}", self.world.output.borrow());
        self.steps(20);
        self.world.no_errors();
        let output = self.world.output.borrow_mut().split_off(0);
        output.into_iter().map(|(_, text)| text).collect()
    }
}

#[test]
fn insert_service_gives_a_new_copy_of_a_model_each_time() {
    let mut fed = fed();
    let printed = fed.run(
        r#"
        local InsertService = game:GetService("InsertService")
        local AssetService = game:GetService("AssetService")
        local crate = InsertService:LoadAsset(1)
        print(crate.ClassName, crate.Name, crate.Parent, crate.Crate.Box, crate.Notes)
        local again = InsertService:LoadAsset(1)
        print(again ~= crate, again.Crate.Box ~= crate.Crate.Box, again.Sandboxed)
        print(InsertService:LoadAssetVersion(InsertService:GetLatestAssetVersionAsync(1)).Crate)
        print(AssetService:LoadAssetAsync(1).Sandboxed)
        print(pcall(InsertService.LoadAsset, InsertService, 99))
        print(pcall(InsertService.LoadAsset, InsertService, -4))
        InsertService:Insert(crate)
        print(crate.Parent, InsertService:ApproveAssetId(1))
        print(#InsertService:GetFreeModelsAsync("car", 0)[1].Results, #InsertService:GetBaseSets())
        "#,
    );
    assert_eq!(
        printed,
        [
            "Model Model nil Box Notes",
            "true true false",
            "Crate",
            "true",
            "false the asset 99 is not among the game's own models",
            "false the asset -4 is not among the game's own models",
            "Workspace",
            "0 0",
        ]
    );
}

#[test]
fn a_module_is_required_by_the_id_of_its_model() {
    let mut fed = fed();
    let printed = fed.run(
        r#"
        local first
        task.spawn(function() first = require(2) end)
        local own = require(2)
        print(own.sum, own == first, require(2) == own)
        print(pcall(require, 1))
        print(pcall(require, 99))
        "#,
    );
    assert_eq!(
        printed,
        [
            "loading",
            "42 true true",
            "false the asset 1 has no ModuleScript named MainModule at its top",
            "false the asset 99 is not among the game's own models",
        ]
    );
}

#[test]
fn a_module_that_destroyed_itself_is_still_required_by_its_id() {
    let mut fed = fed();
    assert_eq!(fed.run("print(require(3))"), ["42"]);
    // Enough is destroyed that Luau looks for what scripts let go of, and long enough goes
    // by that it has.
    for _ in 0..2 {
        fed.run("for i = 1, 300 do Instance.new('Part', workspace):Destroy() end");
        fed.steps(1500);
    }
    assert_eq!(fed.run("print(require(3))"), ["42"]);
}

#[test]
fn a_description_waits_for_the_models_it_names() {
    let mut fed = fed();
    fed.world.join();
    fed.steps(10);
    let printed = fed.run(
        r#"
        local character = game.Players.LocalPlayer.Character
        local humanoid = character.Humanoid
        local d = Instance.new("HumanoidDescription")
        d.HatAccessory, d.Shirt, d.LeftArm, d.Face = "11", 12, 13, 700
        local makeup = Instance.new("MakeupDescription")
        makeup.AssetId, makeup.Parent = 14, d
        humanoid:ApplyDescription(d)
        print(#humanoid:GetAccessories(), character.Shirt.ShirtTemplate, character.LeftHand.Material.Name)
        print(character:FindFirstChildOfClass("CharacterMesh"), character.Head.face.Texture)
        print(character.Head.Makeup.Texture, character.Head.Makeup.ZIndex)
        print(humanoid.HumanoidDescription.MakeupDescription:GetAppliedInstance())
        local model = game.Players:CreateHumanoidModelFromDescription(d, "R6")
        print(model:FindFirstChildOfClass("CharacterMesh"), model.Crown.Handle.AccessoryWeld.Part1)
        "#,
    );
    assert_eq!(
        printed,
        [
            "1 rbxassetid://500 CorrodedMetal",
            "nil rbxassetid://700",
            "rbxassetid://600 1",
            "Makeup",
            "Old Head",
        ]
    );
}

#[test]
fn a_character_first_spawns_dressed_as_the_pack_says() {
    let mut fed = fed();
    fed.world.run(
        r#"
        game.Players.PlayerAdded:Connect(function(player)
            player.CharacterAppearanceLoaded:Connect(function(character)
                print("loaded", character:FindFirstChild("Crown"), character:FindFirstChild("LeftHand").Material.Name)
            end)
        end)
        "#,
    );
    fed.world.join();
    assert_eq!(fed.world.character(), None);
    fed.steps(10);
    let first = fed.world.character().unwrap();
    // One user has a look of its own.
    let user = User {
        name: "Other".to_owned(),
        display_name: "Other".to_owned(),
        user_id: 42,
    };
    fed.world.runtime.add_player(&user).unwrap();
    let printed = fed.run(
        r#"
        local other = game.Players.Other.Character
        while not other do task.wait() other = game.Players.Other.Character end
        print(other:FindFirstChild("Crown"), other.LeftHand.Material.Name, other.UpperTorso.Color)
        game.Players.LocalPlayer:LoadCharacter()
        "#,
    );
    assert!(
        printed.contains(&"nil CorrodedMetal 0, 0, 1".to_owned()),
        "{printed:?}"
    );
    assert_eq!(printed.last().unwrap(), "loaded Crown SmoothPlastic");
    assert_ne!(fed.world.character().unwrap(), first);
}

#[test]
fn outfits_and_users_have_the_looks_the_pack_gives_them() {
    let mut fed = fed();
    let printed = fed.run(
        r#"
        local Players = game.Players
        local outfit = Players:GetHumanoidDescriptionFromOutfitId(7)
        print(outfit.HatAccessory, outfit.Shirt, outfit.HeadColor, math.round(outfit.HeightScale * 10))
        print(pcall(Players.GetHumanoidDescriptionFromOutfitIdAsync, Players, 8))
        print(Players:GetHumanoidDescriptionFromUserId(42).LeftArm)
        print(Players:GetHumanoidDescriptionFromUserIdAsync(1).HatAccessory)
        local info = Players:GetCharacterAppearanceInfoAsync(1)
        print(info.playerAvatarType, info.scales.height, info.defaultShirtApplied, #info.assets)
        print(info.assets[1].id, info.assets[1].name, info.assets[1].assetType.name)
        local worn = Players:GetCharacterAppearanceAsync(1)
        print(worn.ClassName, worn.Crown.Handle, worn:FindFirstChildOfClass("BodyColors"))
        print(Players:CreateHumanoidModelFromUserIdAsync(1).Crown)
        "#,
    );
    assert_eq!(
        printed,
        [
            "11 12 1, 0, 0 9",
            "false the outfit 8 is not among the game's own",
            "13",
            "11",
            "R15 1 true 1",
            "11 Crown Hat",
            "Model Handle BodyColors",
            "Crown",
        ]
    );
}

#[test]
fn what_the_pack_says_answers_for_the_platform() {
    let mut fed = fed();
    let printed = fed.run(
        r#"
        local Market = game:GetService("MarketplaceService")
        local Assets = game:GetService("AssetService")
        local info = Market:GetProductInfo(11)
        print(info.Name, info.AssetTypeId, Assets:GetCreatorAssetID(11))
        info.Name = "changed"
        print(Market:GetProductInfoAsync(11, Enum.InfoType.Asset).Name)
        print(Market:GetProductInfoAsync(5, Enum.InfoType.Bundle).Name)
        print(pcall(Market.GetProductInfoAsync, Market, 12))
        print(pcall(Market.GetProductInfoAsync, Market, 11, Enum.InfoType.GamePass))
        print(Assets:GetBundleDetailsAsync(5).Items[2].Type, #Assets:GetAssetIdsForPackageAsync(5))
        print(pcall(Assets.GetBundleDetailsAsync, Assets, 6))
        local pages = Assets:GetGamePlacesAsync()
        print(#pages:GetCurrentPage(), pages:GetCurrentPage()[2].Name, pages.IsFinished)
        local sounds = Assets:GetAudioMetadataAsync({20, "rbxassetid://21"})
        print(sounds[1].Title, sounds[1].Artist, sounds[1].Duration, sounds[1].AudioType.Name)
        print(sounds[2].AssetId, sounds[2].Title)
        print(#Assets:SearchAudioAsync(Instance.new("AudioSearchParams")):GetCurrentPage())
        print(pcall(Assets.SavePlaceAsync, Assets))
        "#,
    );
    assert_eq!(
        printed,
        [
            "Crown 8 7",
            "Crown",
            "Royal",
            "false the game's own files say nothing of the asset 12",
            "false the game's project says nothing of the game pass 11: it is to be in [[purchases.passes]]",
            "UserOutfit 1",
            "false HTTP 400 (Bad Request)",
            "2 Cave true",
            "Tune Us 2.5 Music",
            "21 nil",
            "0",
            "false this game has no platform to keep a place or an asset on",
        ]
    );
}

#[test]
fn a_client_has_the_details_and_not_the_models() {
    let mut fed = fed();
    fed.world.runtime.follow_server();
    let printed = fed.run(
        r#"
        print(game:GetService("MarketplaceService"):GetProductInfo(11).Name)
        local InsertService = game:GetService("InsertService")
        print(pcall(InsertService.LoadAsset, InsertService, 1))
        print(pcall(require, 2))
        "#,
    );
    assert_eq!(
        printed,
        [
            "Crown",
            "false LoadAsset can only be called by the server",
            "false require by asset id can only be called by the server",
        ]
    );
}

/// Puts the left foot of a character on a ring of places and prints how far ahead of the
/// line from hip to foot its knee is at the least.
const KNEE: &str = r#"
    local function knee(character)
        local root = character.HumanoidRootPart
        root.Anchored = true
        local animate = character:FindFirstChild("Animate")
        if animate then animate:Destroy() end
        for _, track in character.Humanoid.Animator:GetPlayingAnimationTracks() do
            track:Stop(0)
        end
        task.wait()
        local step = Instance.new("Attachment", root)
        local ik = Instance.new("IKControl")
        ik.ChainRoot, ik.EndEffector = character.LeftUpperLeg, character.LeftFoot
        ik.Target, ik.SmoothTime, ik.Parent = step, 0, character.Humanoid
        local least = math.huge
        for turn = 0, 330, 30 do
            local a = math.rad(turn)
            -- One with no limits stays on the side it is on.
            character.LeftLowerLeg.LeftKnee.Transform = CFrame.Angles(math.rad(40), 0, 0)
            step.CFrame = CFrame.new(-0.5, -2.1 + 0.3 * math.cos(a), 0.5 * math.sin(a))
            for _ = 1, 3 do task.wait() end
            local function at(part, name)
                local on = part:FindFirstChild(name)
                return root.CFrame:PointToObjectSpace(on.WorldPosition)
            end
            local hip = at(character.LeftUpperLeg, "LeftHipRigAttachment")
            local foot = at(character.LeftFoot, "LeftAnkleRigAttachment")
            local bend = at(character.LeftLowerLeg, "LeftKneeRigAttachment")
            local share = (hip.Y - bend.Y) / (hip.Y - foot.Y)
            least = math.min(least, hip.Z + (foot.Z - hip.Z) * share - bend.Z)
        end
        ik:Destroy()
        print(if least > 0.1 then "ahead" else string.format("behind by %.2f", -least))
    end
"#;

impl Fed {
    /// What is printed of the knees of some characters, in time for all of them.
    fn knees(&mut self, source: &str) -> Vec<String> {
        self.world.clear_output();
        let outcome = (self.world.runtime).run_source("knees", &format!("{KNEE} {source}"));
        assert_ne!(outcome, Outcome::Failed, "{:?}", self.world.output.borrow());
        self.steps(200);
        self.world.no_errors();
        let output = self.world.output.borrow_mut().split_off(0);
        output.into_iter().map(|(_, text)| text).collect()
    }
}

#[test]
fn a_knee_bends_forwards_whatever_leg_a_description_gives() {
    let mut fed = fed();
    fed.world.join();
    fed.steps(10);
    let said = fed.knees(
        r#"
        local player = game.Players.LocalPlayer
        knee(player.Character)
        local d = Instance.new("HumanoidDescription")
        d.LeftLeg = 15
        player.Character.Humanoid:ApplyDescription(d)
        assert(player.Character.LeftLowerLeg:IsA("MeshPart"))
        knee(player.Character)
        local other = game.Players:CreateHumanoidModelFromDescription(d, "R15")
        other.Parent = workspace
        knee(other)
        other = other:Clone()
        other.Parent = workspace
        knee(other)
        "#,
    );
    assert_eq!(said, ["ahead"; 4]);
}

/// Makes the joints of a standard body anew, as a game's own rig has them.
const REJOIN: &str = r#"
    local function rejoin(class)
        local rig = game.Players:CreateHumanoidModelFromDescription(
            Instance.new("HumanoidDescription"), "R15")
        for _, old in rig:GetDescendants() do
            if not old:IsA("Motor6D") then continue end
            local new = Instance.new(class)
            new.Name = old.Name
            if class == "Motor6D" then
                new.Part0, new.Part1, new.C0, new.C1 = old.Part0, old.Part1, old.C0, old.C1
            else
                local at = old.Name .. "RigAttachment"
                new.Attachment0, new.Attachment1 = old.Part0[at], old.Part1[at]
                new.IsKinematic = true
            end
            new.Parent = old.Parent
            old:Destroy()
        end
        return rig
    end
    -- As the one character of everyone.
    local function spawn(rig)
        local there = game.StarterPlayer:FindFirstChild("StarterCharacter")
        if there then there:Destroy() end
        rig.Name, rig.Parent = "StarterCharacter", game.StarterPlayer
        game.Players.LocalPlayer:LoadCharacter()
        task.wait()
        return game.Players.LocalPlayer.Character
    end
"#;

/// What Studio was seen to do with each.
#[test]
fn a_games_own_rig_has_the_limits_it_has_on_roblox() {
    let mut fed = fed();
    fed.world.join();
    fed.steps(10);
    let said = fed.knees(&format!(
        r#"{REJOIN}
        -- The older joints have none, until a description or a limb remakes them.
        local older = spawn(rejoin("Motor6D"))
        knee(older)
        older.Humanoid:ApplyDescription(Instance.new("HumanoidDescription"))
        knee(older)
        -- The newer have them as they come into the world, with constraints or without.
        knee(spawn(rejoin("AnimationConstraint")))
        local own = rejoin("AnimationConstraint")
        local ball = Instance.new("BallSocketConstraint")
        ball.Name = "LeftKneeBallSocket"
        ball.Attachment0 = own.LeftUpperLeg.LeftKneeRigAttachment
        ball.Attachment1 = own.LeftLowerLeg.LeftKneeRigAttachment
        ball.Parent = own.LeftLowerLeg
        own = spawn(own)
        knee(own)
        ball = own.LeftLowerLeg.LeftKneeBallSocket
        print(ball.UpperAngle, ball.TwistLowerAngle, ball.TwistUpperAngle)
        "#
    ));
    assert_eq!(said.len(), 5, "{said:?}");
    assert!(said[0].starts_with("behind"), "{said:?}");
    assert_eq!(said[1..], ["ahead", "ahead", "ahead", "5 -120 -5"]);

    // One whose body does not go by the numbers of its Humanoid is left as it is.
    let said = fed.knees(&format!(
        r#"{REJOIN}
        for _, leave in {{
            function(rig) rig.Humanoid.AutomaticScalingEnabled = false end,
            function(rig)
                for _, number in rig.Humanoid:GetChildren() do
                    if number:IsA("NumberValue") then number:Destroy() end
                end
            end,
        }} do
            local rig = rejoin("AnimationConstraint")
            leave(rig)
            knee(spawn(rig))
        end
        "#
    ));
    assert!(
        said.len() == 2 && said.iter().all(|said| said.starts_with("behind")),
        "{said:?}"
    );
}

#[test]
fn a_place_with_the_older_joints_has_no_limits() {
    let mut fed = fed();
    {
        let mut model = fed.world.model.borrow_mut();
        let starter = model.create_service("StarterPlayer").unwrap();
        let off = Value::enum_item("RolloutState", 1);
        let setting = "AvatarJointUpgrade";
        model.set_unchecked(starter, setting, off).unwrap();
    }
    fed.world.join();
    fed.steps(10);
    let said = fed.knees("knee(game.Players.LocalPlayer.Character)");
    assert!(said[0].starts_with("behind"), "{said:?}");
}
