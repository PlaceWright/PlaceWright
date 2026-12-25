//! What a game's own pack answers by asset id: models for scripts and for what characters
//! wear, and what is said of assets, bundles, outfits and users.

mod support;

use std::rc::Rc;

use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_place::ModelFile;
use placewright_script::{Outcome, User};
use placewright_simulation::details::DetailFeed;
use placewright_simulation::models::ModelFeed;
use support::{baseplate, World};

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
        (11, HAT),
        (12, SHIRT),
        (13, ARM),
        (14, BLUSH),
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
            "false this game sells nothing: it has only details of its own assets and bundles",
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
