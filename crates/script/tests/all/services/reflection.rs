//! `ReflectionService`, against what Studio's own was seen to answer.

use super::world;

const PRELUDE: &str = r#"
    local R = game:GetService("ReflectionService")
    local C = Enum.SecurityCapability
    local every = SecurityCapabilities.new(table.unpack(C:GetEnumItems()))
    local none = SecurityCapabilities.new()
    local function names(all) local out = {} for i, x in all do out[i] = x.Name end return table.concat(out, " ") end
    local function find(all, name) for _, x in all do if x.Name == name then return x end end end
    local function keys(t) local out = {} for k in t do table.insert(out, k) end table.sort(out) return table.concat(out, " ") end
"#;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    let world = world();
    world.clear();
    assert_eq!(world.printed(&format!("{PRELUDE}{source}")), expected);
}

#[test]
fn a_class() {
    prints(
        r#"
        local part = R:GetClass("Part")
        print(keys(part), "|", keys(part.Display), "|", keys(part.Permits))
        print(part.Name, part.Superclass, part.Serialized, part.Display.Category, part.Permits.New)
        print(table.concat(part.Subclasses, " "))
        print(table.isfrozen(part), table.isfrozen(part.Permits), table.isfrozen(part.Subclasses))
        print(part == R:GetClass("Part"), R:GetClass("Part", { ExcludeDisplay = true }).Display)
        local players = R:GetClass("Players")
        print(players.Permits.GetService, players.Permits.New, players.Subclasses)
        print(R:GetClass("BodyVelocity").Display.DeprecationMessage, R:GetClass("BodyMover").Display.DeprecationMessage == "")
        local object = R:GetClass("Object")
        print(object.Superclass, object.Serialized, #object.Subclasses, keys(object.Permits) == "")
        print(R:GetClass("Nope"), R:GetClass("part"), R:GetClass(3), R:GetClass(true))
        "#,
        &[
            "Display Name Permits Serialized Subclasses Superclass | Category | New",
            "Part FormFactorPart true General Basic",
            "FlagStand Platform Seat SkateboardPlatform SpawnLocation",
            "true true true",
            "false nil",
            "Players nil nil",
            "Use `LinearVelocity` instead. true",
            "nil nil 37 true",
            "nil nil nil nil",
        ],
    );
}

#[test]
fn how_many_classes_each_filter_lets_through() {
    prints(
        r#"
        print(#R:GetClasses(), #R:GetClasses({ Security = none }), #R:GetClasses({ Security = every }))
        print(#R:GetClasses({ Security = SecurityCapabilities.new(C.Basic) }))
        print(#R:GetClasses({ IsA = "BasePart" }), #R:GetClasses({ IsA = "Nope" }))
        print(R:GetClass("Part", { IsA = "GuiObject" }), R:GetClass("Part", { IsA = "" }))
        local all, sorted = R:GetClasses(), true
        for i = 2, #all do sorted = sorted and all[i - 1].Name < all[i].Name end
        print(sorted, all[1].Name, all[#all].Name)
        "#,
        &[
            "666 160 969",
            "252",
            "19 0",
            "nil nil",
            "true Accessory WrapTextureTransfer",
        ],
    );
}

#[test]
fn how_many_members_each_filter_lets_through() {
    prints(
        r#"
        for _, class in { "Players", "Part", "Debris", "Instance", "DataModel" } do
            local line = { class }
            for _, method in { "GetPropertiesOfClass", "GetMethodsOfClass", "GetEventsOfClass" } do
                for _, security in { every, SecurityCapabilities.fromCurrent(), none } do
                    local all = R[method](R, class, { Security = security })
                    table.insert(line, all and #all or "-")
                end
            end
            print(table.unpack(line))
        end
        "#,
        &[
            "Players 39 21 - 79 79 - 29 29 -",
            "Part 110 94 - 77 77 - 16 16 -",
            "Debris 24 12 - 45 45 - 10 10 -",
            "Instance 23 11 9 42 42 42 10 10 10",
            "DataModel 48 29 27 87 87 87 25 25 25",
        ],
    );
}

#[test]
fn properties() {
    prints(
        r#"
        local all = R:GetPropertiesOfClass("Folder")
        print(names(all))
        print(names(R:GetPropertiesOfClass("Folder", { ExcludeInherited = true })))
        local icon, name, sandbox = all[1], find(all, "Name"), find(all, "IsInSandbox")
        print(keys(icon), "|", keys(icon.Permits))
        print(icon.ContentType, icon.Type.EngineType, icon.Type.ScriptType, icon.Owner, icon.Display.Category)
        print(name.Owner, name.Serialized, name.ContentType, tostring(name.Permits.Read) == "", keys(sandbox.Permits) == "")
        local parent, mode = find(all, "Parent").Type, find(all, "PredictionMode").Type
        print(parent.EngineType, parent.ScriptType, parent.InstanceType, mode.EngineType, mode.ScriptType, mode.EnumType)
        print(find(all, "archivable").Display.DeprecationMessage)
        print(find(R:GetPropertiesOfClass("GroundController"), "Friction").Permits.ReadParallel)
        local id = find(R:GetPropertiesOfClass("Animation"), "AnimationId")
        print(id.Type.EngineType, id.Type.ScriptType, id.Serialized, id.ContentType)
        print(R:GetPropertiesOfClass("Nope"))
        "#,
        &[
            "ExplorerIconContent IconTint Archivable Capabilities IsInSandbox Name Parent PredictionMode Sandboxed archivable numExpectedDirectChildren ClassName className",
            "ExplorerIconContent IconTint",
            "ContentType Display Name Owner Permits Serialized Type | Read Write",
            "Enum.AssetType.Image Content Content Folder Appearance",
            "Instance true nil true true",
            "RefType Instance Instance Enum EnumItem PredictionMode",
            "Use `Archivable` instead.",
            "Basic",
            "ContentId string false Enum.AssetType.Animation",
            "nil",
        ],
    );
}

#[test]
fn methods() {
    prints(
        r#"
        local all = R:GetMethodsOfClass("Debris", { ExcludeInherited = true })
        print(names(all))
        local add = all[1]
        print(keys(add), "|", keys(add.Display), "|", add.ReleaseState, add.ReturnType.EngineType, add.ReturnType.ScriptType)
        local item, lifetime = add.Parameters[1], add.Parameters[2]
        print(item.Name, item.Type.InstanceType, item.DefaultValue, lifetime.Name, lifetime.Type.EngineType, lifetime.DefaultValue)
        print(add.Permits.Call, add.Permits.CallParallel, all[2].Permits.Call)
        -- Those that yield come last, after a superclass's others.
        local owners, last = {}, nil
        for _, x in R:GetMethodsOfClass("Part") do
            if x.Owner ~= last then last = x.Owner table.insert(owners, last) end
        end
        print(table.concat(owners, " "))
        local cast = find(R:GetMethodsOfClass("WorldRoot"), "Raycast")
        print(typeof(cast.Parameters[3].DefaultValue), cast.Permits.CallParallel ~= nil)
        local union = find(R:GetMethodsOfClass("Part"), "UnionAsync")
        print(union.Parameters[2].DefaultValue, union.CanYield)
        print(#R:GetMethodsOfClass("StarterPlayer", { ExcludeInherited = true }), #R:GetMethodsOfClass("StarterPlayer", { ExcludeInherited = true, ExcludeEphemeral = true }))
        print(find(R:GetMethodsOfClass("Players"), "GetPlayers").ReturnType.InstanceType)
        "#,
        &[
            "AddItem SetLegacyMaxItems addItem",
            "Display Name Owner Parameters Permits ReleaseState ReturnType |  | Stable Void nil",
            "item Instance nil lifetime double 10",
            "Basic nil nil",
            "BasePart PVInstance Instance Object BasePart",
            "RaycastParams true",
            "Enum.CollisionFidelity.Default nil",
            "3 1",
            "Player",
        ],
    );
}

#[test]
fn events() {
    prints(
        r#"
        local all = R:GetEventsOfClass("Players", { ExcludeInherited = true })
        print(#all, all[1].Name, all[#all].Name)
        local gone = find(all, "PlayerRemoving")
        print(keys(gone), "|", gone.Owner, gone.Permits.Listen, #gone.Parameters)
        print(gone.Parameters[2].Name, gone.Parameters[2].Type.EnumType, gone.Parameters[1].Type.InstanceType)
        print(keys(all[1].Permits) == "", all[#all].Permits.Listen)
        print(R:GetEventsOfClass("Players", { ExcludeDisplay = true })[1].Display)
        "#,
        &[
            "19 AdPlayingChanged UserSubscriptionStatusChanged",
            "Display Name Owner Parameters Permits | Players Players 2",
            "reason PlayerExitReason Player",
            "true Players | Monetization",
            "nil",
        ],
    );
}

#[test]
fn what_it_refuses() {
    let world = world();
    for (call, message) in [
        ("GetClass()", "Argument 2 missing or nil"),
        ("GetMethodsOfClass(nil)", "Argument 2 missing or nil"),
        ("GetClass('Part', 3)", "Unable to cast double to Dictionary"),
        (
            "GetClass('Part', 'x')",
            "Unable to cast string to Dictionary",
        ),
        (
            "GetClass('Part', { 1 })",
            "Unable to cast Array to Dictionary",
        ),
        (
            "GetClass('Part', { ExcludeDisplay = 1 })",
            "ReflectionClassFilter's ExcludeDisplay field is expected to be type bool",
        ),
        (
            "GetClass('Part', { Security = 'x' })",
            "ReflectionClassFilter's Security field is expected to be type SecurityCapabilities",
        ),
        (
            "GetClasses({ IsA = 4 })",
            "ReflectionClassFilter's IsA field is expected to be type string",
        ),
        (
            "GetMethodsOfClass('Part', { Security = 4 })",
            "ReflectionMemberFilter's Security field is expected to be type SecurityCapabilities",
        ),
        (
            "GetMethodsOfClass('Part', { ExcludeEphemeral = 4 })",
            "ReflectionMemberFilter's ExcludeEphemeral field is expected to be type bool",
        ),
        (
            "GetCallbacksOfClass('BindableFunction')",
            "GetCallbacksOfClass is not a valid member of ReflectionService",
        ),
    ] {
        world.clear();
        let source = format!(
            "local ok, why = pcall(function() return game:GetService('ReflectionService'):{call} end) print(ok, why)"
        );
        let printed = world.printed(&source).join("\n");
        assert!(
            printed.starts_with("false") && printed.contains(message),
            "{call} gave {printed}"
        );
    }
    world.clear();
    let unknown = "print(game:GetService('ReflectionService'):GetClass('Part', { Foo = 1 }).Name)
        print(pcall(function() game:GetService('ReflectionService'):GetClass('Part').Name = 'x' end))";
    let printed = world.printed(unknown);
    assert_eq!(printed[0], "Part");
    assert!(printed[1].contains("attempt to modify a readonly table"));
}
