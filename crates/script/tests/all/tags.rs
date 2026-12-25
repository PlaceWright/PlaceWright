//! Tags: on an instance, through `CollectionService`, and its signals.
#![allow(clippy::unwrap_used)]

mod support;

use placewright_core::Value;
use support::World;

#[test]
fn an_instance_has_the_tags_it_was_given() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local service = game:GetService("CollectionService")
        local part = Instance.new("Part", workspace)
        part:AddTag("Lava")
        part:AddTag("Lava")
        service:AddTag(part, "Hot")
        print(table.concat(part:GetTags(), ","), table.concat(service:GetTags(part), ","))
        print(part:HasTag("Lava"), service:HasTag(part, "Hot"), part:HasTag("Cold"))
        print(#service:GetTagged("Lava"), service:GetTagged("Lava")[1] == part)
        print(table.concat(service:GetAllTags(), ","))
        local copy = part:Clone()
        print(copy:HasTag("Hot"), #service:GetTagged("Hot"))
        copy.Parent = workspace
        print(#service:GetTagged("Hot"))
        part:RemoveTag("Lava")
        service:RemoveTag(copy, "Lava")
        print(#service:GetTagged("Lava"), table.concat(service:GetAllTags(), ","))
        copy:Destroy()
        print(#service:GetTagged("Hot"), copy:HasTag("Hot"))
        "#,
    );
    let expected = [
        "Lava,Hot Lava,Hot",
        "true true false",
        "1 true",
        "Hot,Lava",
        "true 1",
        "2",
        "0 Hot",
        "1 true",
    ];
    assert_eq!(printed, expected);
}

#[test]
fn the_service_tells_of_tagged_instances_that_come_and_go() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local service = game:GetService("CollectionService")
        print(service:GetInstanceAddedSignal("A") == service:GetInstanceAddedSignal("A"))
        service.TagAdded:Connect(function(tag) print("used", tag) end)
        service.TagRemoved:Connect(function(tag) print("unused", tag) end)
        service:GetInstanceAddedSignal("A"):Connect(function(x) print("in", x.Name) end)
        service:GetInstanceRemovedSignal("A"):Connect(function(x) print("out", x.Name) end)
        local changed = 0
        local model = Instance.new("Model")
        model.Changed:Connect(function(name) if name == "Tags" then changed += 1 end end)
        model:AddTag("A")
        local part = Instance.new("Part", model)
        part:AddTag("A")
        task.wait()
        print("under nothing")
        model.Parent = workspace
        task.wait()
        part.Parent = game:GetService("ReplicatedStorage")
        task.wait()
        print("moved")
        part:RemoveTag("A")
        task.wait()
        model:Destroy()
        task.wait()
        print(changed)
        "#,
    );
    assert_eq!(printed, ["true"]);
    world.steps(10);
    world.assert_no_errors();
    let expected = [
        "true",
        "under nothing",
        "used A",
        "in Model",
        "in Part",
        "moved",
        "out Part",
        "out Model",
        "unused A",
        "0",
    ];
    assert_eq!(world.lines(), expected);
}

#[test]
fn a_tag_the_host_sets_is_told_too() {
    let world = World::real();
    let folder = world.add("Folder", "Marked", world.service("Workspace"));
    world.run(
        r#"game:GetService("CollectionService"):GetInstanceAddedSignal("B"):Connect(function(x)
            print("in", x.Name)
        end)"#,
    );
    let tags = placewright_core::tags::Tags::new(["B"]);
    let set = |value: Value| {
        let mut model = world.model.borrow_mut();
        model.set_unchecked(folder, "Tags", value).unwrap();
    };
    set(tags.into());
    world.runtime.deliver();
    assert_eq!(world.lines(), ["in Marked"]);
}

#[test]
fn a_selector_finds_descendants() {
    let world = World::real();
    let printed = world.printed(
        r##"
        local function new(class, name, parent, tag)
            local made = Instance.new(class, parent)
            made.Name = name
            if tag then made:AddTag(tag) end
            return made
        end
        local tree = new("Model", "Tree", workspace)
        local leaf = new("Part", "Leaf", tree, "Green")
        leaf.CanCollide = false
        leaf.Transparency = 0.5
        leaf:SetAttribute("Kind", "Oak")
        leaf:SetAttribute("Age", 4)
        local branch = new("Folder", "Branch", tree)
        local far = new("MeshPart", "Far", branch, "Green")
        far.Position = Vector3.new(100, 0, 0)
        new("PointLight", "Lamp", far)
        local function find(selector)
            local names = {}
            for _, found in workspace:QueryDescendants(selector) do
                if found.Name ~= "Camera" and found.Name ~= "Terrain" then
                    table.insert(names, found.Name)
                end
            end
            print(selector, "->", table.concat(names, " "))
        end
        for _, selector in {
            "BasePart", ".Green", "#Leaf", "[CanCollide = false]", "[$Kind]", "[$Kind = Oak]",
            "[$Kind = \"Oak\"][$Age >= 4]", "[$Age > 4]", "Model > Part", "Model > MeshPart",
            "Model >> MeshPart", "> Model", "Part, Folder", "BasePart:not(.Green)",
            "BasePart:not([$Kind])", ":has(PointLight)", ":has(> PointLight)",
            "BasePart:in-radius(5, #Leaf)", "[Transparency = 0.5]", "[Material = Plastic]",
            "Model:has(> .Green)>Folder",
        } do
            find(selector)
        end
        "##,
    );
    let expected = [
        "BasePart -> Leaf Far",
        ".Green -> Leaf Far",
        "#Leaf -> Leaf",
        "[CanCollide = false] -> Leaf",
        "[$Kind] -> Leaf",
        "[$Kind = Oak] -> Leaf",
        "[$Kind = \"Oak\"][$Age >= 4] -> Leaf",
        "[$Age > 4] -> ",
        "Model > Part -> Leaf",
        "Model > MeshPart -> ",
        "Model >> MeshPart -> Far",
        "> Model -> Tree",
        "Part, Folder -> Leaf Branch",
        "BasePart:not(.Green) -> ",
        "BasePart:not([$Kind]) -> Far",
        ":has(PointLight) -> Tree Branch Far",
        ":has(> PointLight) -> Far",
        "BasePart:in-radius(5, #Leaf) -> Leaf",
        "[Transparency = 0.5] -> Leaf",
        "[Material = Plastic] -> Leaf Far",
        "Model:has(> .Green)>Folder -> Branch",
    ];
    assert_eq!(printed, expected);
    world.refuses(&[
        (
            r#"workspace:QueryDescendants("Part >")"#,
            r#"Invalid selector "Part >": unexpected end at character 7"#,
        ),
        (
            r#"workspace:QueryDescendants("[A ~ 1]")"#,
            r#"Invalid selector "[A ~ 1]": unexpected '~' at character 4"#,
        ),
    ]);
}

#[test]
fn a_collection_follows_its_selector() {
    let world = World::real();
    world.run(
        r#"
        local service = game:GetService("CollectionService")
        local function new(name, tag)
            local made = Instance.new("Part")
            made.Name = name
            if tag then made:AddTag(tag) end
            made.Parent = workspace
            return made
        end
        local first = new("First", "Kill")
        local kills = service:CreateCollection("Part.Kill")
        print(typeof(kills), kills.Query, kills.Root == workspace, kills.Enabled, kills:GetCount())
        function kills.OnAdded(part) print("added", part.Name) end
        function kills.OnRemoved(part) print("removed", part.Name) end
        function kills.OnPropertyChanged.Transparency(part) print("seen", part.Transparency) end
        function kills.OnAttributeChanged.Heat(part) print("heat", part:GetAttribute("Heat")) end
        function kills.OnDestroying(part) print("never", part.Name) end
        local steps = 0
        function kills.OnHeartbeat(part, delta)
            steps += 1
            if steps == 1 then print("step", part.Name, delta > 0) end
        end
        local second = new("Second")
        task.wait()
        second:AddTag("Kill")
        task.wait()
        second.Transparency = 0.25
        second:SetAttribute("Heat", 9)
        task.wait()
        print(kills:GetCount(), #service:GetCollections(second), service:GetCollections(second)[1] == kills)
        first:RemoveTag("Kill")
        first.Transparency = 1
        task.wait()
        kills:ForEach(function(part) print("each", part.Name) end)
        kills.Enabled = false
        print(kills:GetCount())
        kills.Enabled = true
        task.wait()
        kills:Destroy()
        print(kills:GetCount(), pcall(kills.ForEach, kills, print))
        "#,
    );
    world.steps(12);
    world.assert_no_errors();
    let expected = [
        "Collection Part.Kill true true 1",
        "added First",
        "added Second",
        "step First true",
        "seen 0.25",
        "heat 9",
        "2 1 true",
        "removed First",
        "each Second",
        "removed Second",
        "0",
        "added Second",
        "removed Second",
        "0 false ForEach cannot be called on a destroyed collection",
    ];
    assert_eq!(world.lines(), expected);
}

#[test]
fn a_collection_refuses_what_it_does_not_know() {
    let world = World::real();
    world.run(
        r#"
        shared.parts = game:GetService("CollectionService"):CreateCollection("Part")
        shared.parts.OnAdded = print
        Instance.new("Part", workspace)
        "#,
    );
    world.refuses(&[
        (
            "(function() shared.parts.OnTuched = print end)()",
            "Tuched is not an event of any class",
        ),
        (
            "(function() shared.parts.OnAdded = print end)()",
            "Collection.OnAdded is already set and can be set only once",
        ),
        (
            "(function() shared.parts.OnPropertyChanged.Colr = print end)()",
            "Colr is not a valid property name",
        ),
        (
            "shared.parts.Nothing",
            "Nothing is not a valid member of Collection",
        ),
        (
            "(function() shared.parts.Enabled = 1 end)()",
            "Collection.Enabled must be a boolean, got number",
        ),
        (
            "shared.parts:ForEach(1)",
            "invalid argument #1 to 'ForEach' (function expected, got number)",
        ),
        (
            "(function() shared.parts:ForEach(function() task.wait() end) end)()",
            "The callback of ForEach cannot yield",
        ),
    ]);
}

/// A collection finds by what changed what a search of the whole tree finds.
#[test]
fn a_collection_follows_every_kind_of_selector() {
    let world = World::real();
    world.run(
        r##"
        local service = game:GetService("CollectionService")
        local random = Random.new(4)
        local selectors = {
            "Part", ".Hot", "Part.Hot, Model.Cold", "Model > Part", "Model.Hot >> Part",
            "Model:has(Part.Hot)", "Model:has(.Hot) > Part", "Part:not(.Hot)", "> Part",
            "Part:not(Model.Cold > Part)", "[$Heat > 2]", "#Named", "[Name = Named].Hot",
            "Part:in-radius(9, Part.Hot)", "Model:not(:has(Part))",
        }
        local all = {}
        for _, selector in selectors do
            all[selector] = service:CreateCollection(selector)
        end
        local made = { workspace }
        local function pick() return made[random:NextInteger(1, #made)] end
        for round = 1, 400 do
            for _ = 1, random:NextInteger(1, 3) do
                local one = if #made > 1 then made[random:NextInteger(2, #made)] else nil
                local act = random:NextInteger(1, 9)
                if act <= 2 or not one then
                    local new = Instance.new(if random:NextInteger(1, 2) == 1 then "Part" else "Model")
                    if new:IsA("Part") then new.Position = random:NextUnitVector() * 12 end
                    new.Parent = pick()
                    made[#made + 1] = new
                elseif act == 3 then one:AddTag("Hot")
                elseif act == 4 then one:RemoveTag("Hot")
                elseif act == 5 then one:AddTag("Cold")
                elseif act == 6 then pcall(function() one.Parent = pick() end)
                elseif act == 7 then one:SetAttribute("Heat", random:NextInteger(1, 4))
                elseif act == 8 then one.Name = if one.Name == "Named" then "Other" else "Named"
                elseif random:NextInteger(1, 4) == 1 then
                    one:Destroy()
                    for index = #made, 2, -1 do
                        if not made[index]:IsDescendantOf(game) then table.remove(made, index) end
                    end
                end
            end
            if round % 3 == 0 then task.wait() end
            for selector, collection in all do
                local want = workspace:QueryDescendants(selector)
                local has = {}
                collection:ForEach(function(member) has[member] = true end)
                local same = collection:GetCount() == #want
                for _, member in want do same = same and has[member] == true end
                if not same then
                    error(`{selector} in round {round}: {collection:GetCount()} for {#want}`)
                end
            end
        end
        print("same", #made > 20)
        "##,
    );
    world.steps(200);
    world.assert_no_errors();
    assert_eq!(world.lines(), ["same true"]);
}
