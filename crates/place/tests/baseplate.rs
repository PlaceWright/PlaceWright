//! Loads the Baseplate and checks it against `.claude/docs/baseplate-contents.md`.
//!
//! Every test but one reads the XML fixture in `fixtures/places/01-baseplate`. The one
//! reads a binary file and the XML file Studio saved beside it, from `places/`, which
//! is kept out of git, and checks that the two load as the same tree; where they are
//! absent it prints a note and passes.

mod common;

use std::path::PathBuf;

use common::{at, classes, describe, differences, lines, lines_by_service};
use placewright_classdata::other_variant;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Value};
use placewright_place::{load, load_with_report, Format, Report, SkipReason};
use rbx_types::{BrickColor, Variant};

/// The bytes of the fixture.
fn fixture_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx");
    std::fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// The fixture, loaded.
fn fixture() -> (DataModel, Report) {
    load_with_report(&fixture_bytes(), &classes()).unwrap_or_else(|error| panic!("{error}"))
}

/// A file Studio saved, from `places/01-baseplate`, or `None` with a printed note if
/// it is not there.
fn saved(name: &str) -> Option<(DataModel, Report)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../places/01-baseplate")
        .join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Some(
            load_with_report(&bytes, &classes()).unwrap_or_else(|error| panic!("{name}: {error}")),
        ),
        Err(error) => {
            println!("SKIPPED: cannot read {}: {error}", path.display());
            None
        }
    }
}

/// The tree both files must give, in the XML file's order. It is the 85 instances the
/// document lists, less the one `PluginToolbar`: 55 services and the 29 instances
/// below them, 84 in all.
const EXPECTED: &str = "\
[Workspace] Workspace
  [Camera] Camera
  [Part] Baseplate
    [Texture] Texture
  [Terrain] Terrain
  [SpawnLocation] SpawnLocation
    [Decal] Decal
[TimerService] Instance
[CollectionService] CollectionService
[SoundService] SoundService
[VideoCaptureService] VideoCaptureService
[NonReplicatedCSGDictionaryService] NonReplicatedCSGDictionaryService
[CSGDictionaryService] CSGDictionaryService
[Chat] Chat
[Players] Players
[ReplicatedFirst] ReplicatedFirst
[TweenService] TweenService
[MaterialService] MaterialService
[TextChatService] TextChatService
  [ChatWindowConfiguration] ChatWindowConfiguration
  [ChatInputBarConfiguration] ChatInputBarConfiguration
  [BubbleChatConfiguration] BubbleChatConfiguration
    [UIGradient] UIGradient
    [ImageLabel] ImageLabel
    [UICorner] UICorner
    [UIPadding] UIPadding
  [ChannelTabsConfiguration] ChannelTabsConfiguration
[PermissionsService] PermissionsService
[PlayerEmulatorService] PlayerEmulatorService
[StudioData] StudioData
[StarterPlayer] StarterPlayer
  [StarterPlayerScripts] StarterPlayerScripts
  [StarterCharacterScripts] StarterCharacterScripts
[StarterPack] StarterPack
[StarterGui] StarterGui
[LocalizationService] LocalizationService
[TeleportService] Teleport Service
[PhysicsService] PhysicsService
[InsertService] InsertService
  [StringValue] InsertionHash
[GamePassService] GamePassService
[Debris] Debris
[CookiesService] CookiesService
[Selection] Selection
[VRService] VRService
[ContextActionService] ContextActionService
[ScriptService] Instance
[AssetService] AssetService
[TouchInputService] TouchInputService
[AvatarSettings] AvatarSettings
  [AvatarRules] DefaultAvatarRules
    [AvatarAbilityRules] AvatarAbilityRules
    [AvatarAccessoryRules] AvatarAccessoryRules
    [AvatarAnimationRules] AvatarAnimationRules
    [AvatarBodyRules] AvatarBodyRules
    [AvatarClothingRules] AvatarClothingRules
    [AvatarCollisionRules] AvatarCollisionRules
[Packages] Packages
[GuidRegistryService] GuidRegistryService
[LuaWebService] LuaWebService
[ProcessInstancePhysicsService] ProcessInstancePhysicsService
[ReplicatedStorage] ReplicatedStorage
[ServerScriptService] ServerScriptService
[ServerStorage] ServerStorage
[ServiceVisibilityService] ServiceVisibilityService
[VideoService] VideoService
[HttpService] HttpService
[DataStoreService] DataStoreService
[Lighting] Lighting
  [Sky] Sky
  [SunRaysEffect] SunRays
  [Atmosphere] Atmosphere
  [BloomEffect] Bloom
  [DepthOfFieldEffect] DepthOfField
[LodDataService] Instance
[ProximityPromptService] ProximityPromptService
[Teams] Teams
[TestService] TestService
[UGCAvatarService] UGCAvatarService
[VirtualInputManager] VirtualInputManager
[VoiceChatService] VoiceChatService
[VideoScreenCaptureService] VideoScreenCaptureService
[SerializationService] SerializationService
[AnimationFromVideoCreatorService] Instance
";

fn expected_lines() -> Vec<String> {
    EXPECTED.lines().map(str::to_owned).collect()
}

fn assert_same(what: &str, left: &[String], right: &[String]) {
    let found = differences(left, right);
    assert!(
        found.is_empty(),
        "{what}: {} against {} lines; first differences:\n{}",
        left.len(),
        right.len(),
        found.join("\n")
    );
}

#[test]
fn the_fixture_loads() {
    let (model, report) = fixture();
    assert_eq!(report.format, Format::Xml);
    assert_eq!(lines(&model, false).len(), 84);
    assert_eq!(model.children(model.root()).unwrap().len(), 55);
    assert_eq!(model.descendants(model.root()).unwrap().len(), 84);
    assert!(!model.has_pending());
}

#[test]
fn what_is_skipped() {
    let (_, xml) = fixture();
    let skipped = |report: &Report| -> Vec<(String, String)> {
        let mut list: Vec<_> = report
            .skipped
            .iter()
            .inspect(|skipped| assert_eq!(skipped.reason, SkipReason::NotAService))
            .map(|skipped| (skipped.class.clone(), skipped.name.clone()))
            .collect();
        list.sort();
        list
    };
    let toolbar = ("PluginToolbar".to_owned(), "Fireblade's Plugins".to_owned());
    assert_eq!(skipped(&xml), [toolbar]);
}

#[test]
fn the_tree_is_the_documented_one() {
    let (xml, _) = fixture();
    let expected = expected_lines();
    assert_eq!(expected.len(), 84);
    // Children keep file order, so the XML tree is the document's order exactly.
    assert_same("XML tree", &lines(&xml, false), &expected);
}

/// A binary file and the XML file saved beside it load as the same tree, whatever
/// the place holds.
#[test]
fn the_two_formats_give_the_same_tree() {
    let (Some((binary, binary_report)), Some((xml, xml_report))) =
        (saved("Baseplate.rbxl"), saved("Baseplate.rbxlx"))
    else {
        return;
    };
    assert_eq!(binary_report.format, Format::Binary);
    assert_eq!(xml_report.format, Format::Xml);
    // Class, name, structure and every explicitly set property of every instance.
    let (left, right) = (
        lines_by_service(&binary, true),
        lines_by_service(&xml, true),
    );
    assert!(left.len() > 200, "only {} lines", left.len());
    assert_same("binary against XML", &left, &right);

    // The one known difference: the files do not list the services in the same order.
    let services = |model: &DataModel| -> Vec<String> {
        let ids = model.children(model.root()).unwrap();
        ids.iter()
            .map(|id| model.class_name(*id).unwrap().to_string())
            .collect()
    };
    let (left, right) = (services(&binary), services(&xml));
    if left != right {
        let moved: Vec<&String> = left
            .iter()
            .zip(&right)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a)
            .collect();
        println!("NOTE: service order differs between the files around: {moved:?}");
    }
    let (mut left, mut right) = (left, right);
    left.sort();
    right.sort();
    assert_eq!(left, right);
}

#[test]
fn loading_twice_gives_the_same_tree() {
    {
        let (name, bytes) = ("Baseplate.rbxlx", fixture_bytes());
        let classes = classes();
        let first = load(&bytes, &classes).unwrap();
        let second = load(&bytes, &classes).unwrap();
        // Order included: nothing is sorted before comparing.
        assert_same(name, &lines(&first, true), &lines(&second, true));
        // The same instances get the same ids.
        assert_eq!(
            first.descendants(first.root()).unwrap(),
            second.descendants(second.root()).unwrap()
        );
    }
}

/// Collects every value that does not read back as documented.
struct Checker<'a> {
    model: &'a DataModel,
    format: &'a str,
    wrong: Vec<String>,
    checked: usize,
}

impl Checker<'_> {
    fn get(&mut self, path: &str, property: &str) -> Option<Value> {
        self.checked += 1;
        match self.model.get(at(self.model, path), property) {
            Ok(value) => Some(value),
            Err(error) => {
                self.wrong
                    .push(format!("{} {path}.{property}: {error}", self.format));
                None
            }
        }
    }

    fn check(&mut self, path: &str, property: &str, ok: impl Fn(&Value) -> bool, want: &str) {
        if let Some(value) = self.get(path, property) {
            if !ok(&value) {
                let got = describe(self.model, &value);
                self.wrong.push(format!(
                    "{} {path}.{property}: want {want}, got {got}",
                    self.format
                ));
            }
        }
    }

    fn is(&mut self, path: &str, property: &str, want: Value) {
        self.check(path, property, |value| *value == want, &format!("{want:?}"));
    }

    fn bool(&mut self, path: &str, property: &str, want: bool) {
        self.is(path, property, Value::Bool(want));
    }

    fn int(&mut self, path: &str, property: &str, want: i64) {
        self.is(path, property, Value::Int(want));
    }

    /// A 32-bit float property: it reads as the float widened, as it does to a script.
    fn number(&mut self, path: &str, property: &str, want: f32) {
        self.is(path, property, Value::Number(f64::from(want)));
    }

    fn string(&mut self, path: &str, property: &str, want: &str) {
        self.is(path, property, Value::string(want));
    }

    fn vector(&mut self, path: &str, property: &str, want: [f32; 3]) {
        self.is(path, property, Value::Vector3(want));
    }

    /// A colour given as bytes. Files hold some colours as floats; allow for rounding.
    fn rgb(&mut self, path: &str, property: &str, want: [u8; 3]) {
        let ok = |value: &Value| match value {
            Value::Color3(c) => (0..3).all(|i| (c[i] - f32::from(want[i]) / 255.0).abs() < 1e-6),
            _ => false,
        };
        self.check(path, property, ok, &format!("rgb{want:?}"));
    }

    /// An enum item given by name: the value must be of that enum, with the number the
    /// class data gives that name.
    fn item(&mut self, path: &str, property: &str, enum_name: &str, item: &str) {
        let classes = self.model.class_db().clone();
        let Some(number) = classes.enum_item(enum_name, item).map(|found| found.value) else {
            self.wrong
                .push(format!("no Enum.{enum_name}.{item} in the class data"));
            return;
        };
        self.is(path, property, Value::enum_item(enum_name, number));
    }
}

fn check_documented_values(c: &mut Checker<'_>) {
    // Workspace
    let ws = "Workspace";
    c.number(ws, "Gravity", 196.2);
    c.number(ws, "FallenPartsDestroyHeight", -500.0);
    let camera = at(c.model, "Workspace.Camera");
    c.is(ws, "CurrentCamera", Value::Instance(Some(camera)));
    c.bool(ws, "StreamingEnabled", true);
    c.int(ws, "StreamingMinRadius", 64);
    c.int(ws, "StreamingTargetRadius", 1024);
    c.item(
        ws,
        "StreamOutBehavior",
        "StreamOutBehavior",
        "Opportunistic",
    );
    c.item(
        ws,
        "StreamingIntegrityMode",
        "StreamingIntegrityMode",
        "PauseOutsideLoadedArea",
    );
    c.item(ws, "AuthorityMode", "AuthorityMode", "Automatic");
    c.is(ws, "SignalBehavior", Value::enum_item("SignalBehavior", 2));
    c.item(ws, "SignalBehavior", "SignalBehavior", "Deferred");
    let destroy = "PlayerCharacterDestroyBehavior";
    c.is(ws, destroy, Value::enum_item(destroy, 2));
    c.item(ws, destroy, destroy, "Enabled");
    let input = "PlayerScriptsUseInputActionSystem";
    c.is(ws, input, Value::enum_item("RolloutState", 2));
    c.item(ws, input, "RolloutState", "Enabled");
    // One collision group, `Default`: an opaque blob that holds its name.
    let one_group = |value: &Value| match value {
        Value::Bytes(bytes) => bytes.windows(7).filter(|w| w == b"Default").count() == 1,
        _ => false,
    };
    c.check(
        ws,
        "CollisionGroupData",
        one_group,
        "bytes naming one group, Default",
    );

    // Workspace.Camera
    let cam = "Workspace.Camera";
    c.item(cam, "CameraType", "CameraType", "Fixed");
    c.is(cam, "CameraSubject", Value::Instance(None));
    c.number(cam, "FieldOfView", 70.0);
    c.check(cam, "CFrame", |v| matches!(v, Value::CFrame(_)), "a CFrame");

    // Workspace.Baseplate
    let base = "Workspace.Baseplate";
    // The fixture's baseplate is 100 studs wide, where Studio's template is 2048.
    c.vector(base, "Size", [100.0, 16.0, 100.0]);
    c.is(
        base,
        "CFrame",
        Value::CFrame(CFrame::from_position([0.0, -8.0, 0.0])),
    );
    c.rgb(base, "Color", [91, 91, 91]);
    c.item(base, "Material", "Material", "Plastic");
    c.item(base, "Shape", "PartType", "Block");
    c.bool(base, "Anchored", true);
    c.bool(base, "Locked", true);
    c.item(base, "TopSurface", "SurfaceType", "Smooth");
    c.item(base, "BottomSurface", "SurfaceType", "Smooth");
    for property in ["CanCollide", "CanTouch", "CanQuery", "CastShadow"] {
        c.bool(base, property, true);
    }

    // Workspace.Baseplate.Texture
    let texture = "Workspace.Baseplate.Texture";
    c.string(texture, "Texture", "rbxassetid://6372755229");
    c.is(
        texture,
        "TextureContent",
        Value::Content(Some("rbxassetid://6372755229".into())),
    );
    c.item(texture, "Face", "NormalId", "Top");
    c.number(texture, "StudsPerTileU", 8.0);
    c.number(texture, "StudsPerTileV", 8.0);
    c.rgb(texture, "Color3", [0, 0, 0]);
    c.number(texture, "Transparency", 0.8);

    // Workspace.SpawnLocation
    let spawn = "Workspace.SpawnLocation";
    c.vector(spawn, "Size", [12.0, 1.0, 12.0]);
    c.is(
        spawn,
        "CFrame",
        Value::CFrame(CFrame::from_position([0.0, 0.5, 0.0])),
    );
    c.rgb(spawn, "Color", [163, 162, 165]);
    c.item(spawn, "Material", "Material", "Plastic");
    c.bool(spawn, "Anchored", true);
    c.item(spawn, "TopSurface", "SurfaceType", "Smooth");
    c.item(spawn, "BottomSurface", "SurfaceType", "Smooth");
    c.int(spawn, "Duration", 0);
    c.bool(spawn, "Neutral", true);
    c.bool(spawn, "Enabled", true);
    // The core has no brick colour: it is kept whole, and holds Medium stone grey.
    let grey = Variant::BrickColor(BrickColor::from_name("Medium stone grey").unwrap());
    let is_grey = |value: &Value| match value {
        Value::Other(other) => other_variant(other) == Some(&grey),
        _ => false,
    };
    c.check(
        spawn,
        "TeamColor",
        is_grey,
        "the brick colour Medium stone grey",
    );

    // Workspace.SpawnLocation.Decal
    let decal = "Workspace.SpawnLocation.Decal";
    c.string(decal, "Texture", "rbxasset://textures/SpawnLocation.png");
    c.item(decal, "Face", "NormalId", "Top");
    c.rgb(decal, "Color3", [255, 255, 255]);
    c.number(decal, "Transparency", 0.0);

    // Workspace.Terrain
    c.string("Workspace.Terrain", "ClassName", "Terrain");

    // Lighting
    let lighting = "Lighting";
    c.is(lighting, "Technology", Value::enum_item("Technology", 3));
    c.item(lighting, "LightingStyle", "LightingStyle", "Soft");
    c.bool(lighting, "PrioritizeLightingQuality", true);
    c.number(lighting, "Brightness", 3.0);
    c.rgb(lighting, "Ambient", [70, 70, 70]);
    c.rgb(lighting, "OutdoorAmbient", [70, 70, 70]);
    c.string(lighting, "TimeOfDay", "14:30:00");
    c.number(lighting, "GeographicLatitude", 0.0);
    c.bool(lighting, "GlobalShadows", true);
    c.number(lighting, "ShadowSoftness", 0.2);
    c.number(lighting, "EnvironmentDiffuseScale", 1.0);
    c.number(lighting, "EnvironmentSpecularScale", 1.0);
    c.number(lighting, "ExposureCompensation", 0.0);
    c.rgb(lighting, "ColorShift_Top", [0, 0, 0]);
    c.rgb(lighting, "ColorShift_Bottom", [0, 0, 0]);
    c.rgb(lighting, "FogColor", [192, 192, 192]);
    c.number(lighting, "FogStart", 0.0);
    c.number(lighting, "FogEnd", 100_000.0);

    // Lighting.Sky
    let sky = "Lighting.Sky";
    for side in ["SkyboxBk", "SkyboxFt", "SkyboxLf", "SkyboxRt"] {
        c.string(sky, side, "rbxassetid://6444884337");
    }
    c.string(sky, "SkyboxDn", "rbxassetid://6444884785");
    c.string(sky, "SkyboxUp", "rbxassetid://6412503613");
    c.string(sky, "SunTextureId", "rbxassetid://6196665106");
    c.string(sky, "MoonTextureId", "rbxassetid://6444320592");
    c.number(sky, "SunAngularSize", 11.0);
    c.number(sky, "MoonAngularSize", 11.0);
    c.int(sky, "StarCount", 3000);
    c.bool(sky, "CelestialBodiesShown", true);

    // Lighting effects
    let atmosphere = "Lighting.Atmosphere";
    c.rgb(atmosphere, "Color", [199, 199, 199]);
    c.rgb(atmosphere, "Decay", [106, 112, 125]);
    c.number(atmosphere, "Density", 0.3);
    c.number(atmosphere, "Offset", 0.25);
    c.number(atmosphere, "Glare", 0.0);
    c.number(atmosphere, "Haze", 0.0);
    let bloom = "Lighting.Bloom";
    c.number(bloom, "Intensity", 1.0);
    c.number(bloom, "Threshold", 2.0);
    c.number(bloom, "Size", 24.0);
    c.bool(bloom, "Enabled", true);
    let rays = "Lighting.SunRays";
    c.number(rays, "Intensity", 0.01);
    c.number(rays, "Spread", 0.1);
    c.bool(rays, "Enabled", true);
    let depth = "Lighting.DepthOfField";
    c.number(depth, "FarIntensity", 0.1);
    c.number(depth, "InFocusRadius", 30.0);
    c.bool(depth, "Enabled", false);

    // Players
    c.number("Players", "RespawnTime", 3.0);
    c.int("Players", "MaxPlayers", 30);
    c.bool("Players", "CharacterAutoLoads", true);

    // StarterPlayer
    let starter = "StarterPlayer";
    c.number(starter, "CharacterWalkSpeed", 16.0);
    c.number(starter, "CharacterJumpHeight", 7.2);
    c.bool(starter, "CharacterUseJumpPower", false);
    c.number(starter, "CharacterMaxSlopeAngle", 89.0);
    c.number(starter, "CameraMinZoomDistance", 0.5);
    c.number(starter, "CameraMaxZoomDistance", 128.0);
    c.item(starter, "CameraMode", "CameraMode", "Classic");
    c.item(
        starter,
        "DevComputerMovementMode",
        "DevComputerMovementMode",
        "UserChoice",
    );
    c.item(
        starter,
        "DevComputerCameraMovementMode",
        "DevComputerCameraMovementMode",
        "UserChoice",
    );
    c.item(
        starter,
        "DevCameraOcclusionMode",
        "DevCameraOcclusionMode",
        "Zoom",
    );
    c.bool(starter, "EnableMouseLockOption", true);
    c.bool(starter, "CreateDefaultPlayerModule", true);
    c.bool(starter, "AutoJumpEnabled", true);
    c.bool(starter, "LoadCharacterAppearance", true);
    c.is(
        starter,
        "GameSettingsAvatar",
        Value::enum_item("GameAvatarType", 1),
    );
    c.item(starter, "GameSettingsAvatar", "GameAvatarType", "R15");
    for child in ["StarterPlayerScripts", "StarterCharacterScripts"] {
        c.string(&format!("StarterPlayer.{child}"), "ClassName", child);
    }

    // Services saved with settings only
    c.item(
        "TextChatService",
        "ChatVersion",
        "ChatVersion",
        "TextChatService",
    );
    c.bool("HttpService", "HttpEnabled", false);
    let rules = "AvatarSettings.DefaultAvatarRules";
    c.is(rules, "AvatarType", Value::enum_item("GameAvatarType", 1));
}

#[test]
fn documented_values_read_back() {
    let (xml, _) = fixture();
    let mut wrong = Vec::new();
    {
        let (format, model) = ("XML", &xml);
        let mut checker = Checker {
            model,
            format,
            wrong: Vec::new(),
            checked: 0,
        };
        check_documented_values(&mut checker);
        println!("{format}: {} values checked", checker.checked);
        wrong.append(&mut checker.wrong);
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn bookkeeping_is_dropped() {
    let models = [fixture()];
    for (model, _) in &models {
        for id in model.descendants(model.root()).unwrap() {
            for (name, value) in model.properties(id).unwrap() {
                let path = model.full_name(id).unwrap();
                for dropped in [
                    "UniqueId",
                    "HistoryId",
                    "SourceAssetId",
                    "Capabilities",
                    "DefinesCapabilities",
                    "SerializedOverrides",
                    "Tags",
                ] {
                    assert_ne!(name, dropped, "{path} holds {dropped}");
                }
                // No stored name survives where a script name exists.
                for stored in [
                    "size",
                    "Color3uint8",
                    "MaxPlayersInternal",
                    "AttributesSerialize",
                ] {
                    assert_ne!(name, stored, "{path} holds {stored}");
                }
                // Attributes are kept only where there are some.
                if name == "Attributes" {
                    let Value::Other(other) = value else {
                        panic!("{path}.Attributes is not opaque");
                    };
                    let Some(Variant::Attributes(attributes)) = other_variant(other) else {
                        panic!("{path}.Attributes holds something else");
                    };
                    assert!(!attributes.is_empty(), "{path} holds empty Attributes");
                }
            }
        }
    }
}

/// The file stores `CFrame` and `TimeOfDay`; `Position` and `ClockTime` are views of them.
#[test]
fn views_read_from_what_the_file_stores() {
    {
        let (file, (model, _)) = ("Baseplate.rbxlx", fixture());
        let spawn = at(&model, "Workspace.SpawnLocation");
        assert_eq!(
            model.get(spawn, "Position").unwrap(),
            Value::Vector3([0.0, 0.5, 0.0]),
            "{file}"
        );
        assert_eq!(
            model.get(spawn, "Orientation").unwrap(),
            Value::Vector3([0.0; 3])
        );
        let baseplate = at(&model, "Workspace.Baseplate");
        assert_eq!(
            model.get(baseplate, "Position").unwrap(),
            Value::Vector3([0.0, -8.0, 0.0])
        );

        let lighting = at(&model, "Lighting");
        assert_eq!(
            model.get(lighting, "ClockTime").unwrap(),
            Value::Number(14.5),
            "{file}"
        );
        assert_eq!(
            model.get(lighting, "TimeOfDay").unwrap(),
            Value::string("14:30:00")
        );

        // Only the stored one of each is held.
        for (id, stored, views) in [
            (
                spawn,
                "CFrame",
                &["Position", "Orientation", "Rotation"][..],
            ),
            (lighting, "TimeOfDay", &["ClockTime"][..]),
            (
                at(&model, "Lighting.Sky"),
                "SkyboxBackContent",
                &["SkyboxBk"][..],
            ),
            (
                at(&model, "Workspace.Baseplate.Texture"),
                "TextureContent",
                &["Texture"][..],
            ),
        ] {
            let held: Vec<&str> = model.properties(id).unwrap().map(|(n, _)| n).collect();
            assert!(held.contains(&stored), "{file}: {stored} is not held");
            for view in views {
                assert!(!held.contains(view), "{file}: {view} is held");
            }
        }
    }
}
