//! `ContentProvider`.

use super::{check, world};
use placewright_script::OutputLevel;

#[test]
fn a_preload_ends_when_each_asset_has_come_or_failed() {
    let world = world();
    world.runtime.feed_content();
    world.run(
        r#"
        local provider = game:GetService("ContentProvider")
        local model = Instance.new("Model")
        local label = Instance.new("ImageLabel", model)
        label.Image = "rbxassetid://1"
        local sound = Instance.new("Sound", label)
        sound.SoundId = "rbxassetid://2"
        local value = Instance.new("StringValue", model)
        value.Value = "rbxassetid://9"
        Instance.new("Decal", model).Texture = "rbxassetid://1"
        Instance.new("SurfaceAppearance", model)
        provider.AssetFetchFailed:Connect(function(id) print("failed", id) end)
        provider:GetAssetFetchStatusChangedSignal("rbxassetid://2"):Connect(function(status)
            print("two is", status.Name)
        end)
        assert(tostring(provider:GetAssetFetchStatusChangedSignal("a"))
            == "Signal aAssetFetchStatusChanged")
        assert(provider:GetAssetFetchStatus("rbxassetid://1") == Enum.AssetFetchStatus.None)
        assert(provider:GetAssetFetchStatus("") == Enum.AssetFetchStatus.Failure)
        provider:PreloadAsync({model, "rbxassetid://3", ""}, function(id, status)
            print("ended", id, status.Name)
        end)
        print("done")
        "#,
    );
    let runtime = &world.runtime;
    let wanted: Vec<String> = (1..4).map(|n| format!("rbxassetid://{n}")).collect();
    assert_eq!(runtime.take_preloads(), wanted);
    assert_eq!(runtime.take_preloads(), Vec::<String>::new());
    for id in &wanted {
        runtime.content_fetched(id, None);
    }
    runtime.set_content_queue(3);
    world.steps(1);
    runtime.content_fetched("rbxassetid://3", Some(true));
    runtime.content_fetched("rbxassetid://2", Some(false));
    world.steps(1);
    assert!(!world.of(OutputLevel::Print).contains(&"done".to_owned()));
    runtime.content_fetched("rbxassetid://1", Some(true));
    world.steps(1);
    assert_eq!(world.errors(), Vec::<String>::new());
    assert_eq!(
        world.of(OutputLevel::Print),
        [
            "ended  Failure",
            "two is Loading",
            "ended rbxassetid://3 Success",
            "ended rbxassetid://2 Failure",
            "two is Failure",
            "failed rbxassetid://2",
            "ended rbxassetid://1 Success",
            "done",
        ]
    );
    check(
        &world,
        r#"
        local provider = game:GetService("ContentProvider")
        assert(provider.RequestQueueSize == 3)
        assert(provider:GetAssetFetchStatus("rbxassetid://2").Name == "Failure")
        -- One that has come is not asked for again, and one that failed is.
        provider:PreloadAsync({"rbxassetid://1"})
        provider:Preload("rbxassetid://2")
        provider:Preload("rbxassetid://2")
        "#,
    );
    assert_eq!(runtime.take_preloads(), ["rbxassetid://2"]);
}

#[test]
fn a_side_that_shows_nothing_has_every_asset_at_once() {
    check(
        &world(),
        r#"
        local provider = game:GetService("ContentProvider")
        local told = {}
        provider:PreloadAsync({"rbxassetid://1", "rbxassetid://1"}, function(id, status)
            table.insert(told, id .. status.Name)
        end)
        task.wait()
        assert(#told == 1 and told[1] == "rbxassetid://1Success")
        provider:PreloadAsync({})
        fails("Unable to cast double to Array", function() provider:PreloadAsync(5) end)
        fails("Unable to cast double to ContentId", function() provider:PreloadAsync({5}) end)
        fails("Argument 1 missing or nil", function() provider:PreloadAsync() end)
        fails("to Function", function() provider:PreloadAsync({}, 5) end)
        "#,
    );
}

#[test]
fn nothing_is_fetched_from_a_site() {
    check(
        &world(),
        r#"
        local provider = game:GetService("ContentProvider")
        assert(provider.BaseUrl == "" and provider.RequestQueueSize == 0)
        print("done")
        "#,
    );
}

#[test]
fn keys_are_noted() {
    check(
        &world(),
        r#"
        local provider = game:GetService("ContentProvider")
        assert(#provider:ListEncryptedAssets() == 0)
        provider:RegisterEncryptedAsset("rbxassetid://5", "key")
        provider:RegisterSessionEncryptedAsset("rbxassetid://5", "key")
        provider:RegisterDefaultEncryptionKey("key")
        provider:RegisterDefaultSessionKey("key")
        provider:UnregisterDefaultEncryptionKey()
        assert(#provider:ListEncryptedAssets() == 1)
        fails("not a valid asset ID", function() provider:RegisterEncryptedAsset("abc", "key") end)
        provider:UnregisterEncryptedAsset("rbxassetid://5")
        assert(#provider:ListEncryptedAssets() == 0)
        "#,
    );
}
