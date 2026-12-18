//! Instances as scripts see them: creation, methods, identity and `WaitForChild`.

mod support;

use placewright_script::OutputLevel;
use support::World;

#[test]
fn instance_new_takes_a_parent_and_destroy_locks_it() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local folder = Instance.new("Folder", workspace)
            print(folder.Name, folder.ClassName, folder.Parent == workspace, typeof(folder))
            local part = Instance.new("Part")
            print(part.Parent, part.Transparency)
            part.Parent = folder
            print(part:GetFullName(), #workspace:GetChildren(), #folder:GetChildren())
            folder:Destroy()
            print(folder.Parent, part.Parent, #workspace:GetChildren())
            print(pcall(function() folder.Parent = workspace end))
            print(pcall(function() part.Parent = workspace end))
            folder:Destroy()
            print(pcall(Instance.new, "Nope"))
            print(pcall(Instance.new, "BasePart"))
            print(pcall(Instance.new, "Workspace"))
            print(pcall(Instance.new))
            print(pcall(Instance.new, "Part", 5))
            print(pcall(function() game:Destroy() end))
            "#,
        );
        w.steps(1);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "Folder Folder true Instance",
                "nil 0",
                "Workspace.Folder.Part 1 1",
                "nil nil 0",
                "false test:10: The Parent property of Folder is locked, current parent: NULL, new parent Workspace",
                "false test:11: The Parent property of Part is locked, current parent: NULL, new parent Workspace",
                "false Unable to create an Instance of type \"Nope\"",
                "false Unable to create an Instance of type \"BasePart\"",
                "false Unable to create an Instance of type \"Workspace\"",
                "false missing argument #1 to 'new' (string expected)",
                "false invalid argument #2 to 'new' (Instance expected, got number)",
                "false test:18: The Parent property of Game is locked, current parent: NULL, new parent NULL",
            ]
        );
    }
}

#[test]
fn two_references_to_one_instance_are_equal_and_work_as_table_keys() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local a, b = workspace.Part, workspace:FindFirstChild("Part")
        print(a == b, rawequal(a, b), a == workspace, a ~= b)
        print(game:GetService("Workspace") == workspace, game.Workspace == workspace)
        print(workspace.Parent == game, a.Parent == workspace)
        local seen = {}
        seen[a] = "first"
        print(seen[b], seen[workspace:GetChildren()[1]], seen[workspace])
        seen[workspace.Part] = "second"
        local count = 0
        for _ in seen do count += 1 end
        print(seen[a], count)
        collectgarbage("count")
        local made = Instance.new("Folder")
        seen[made] = true
        made.Parent = workspace
        print(seen[workspace.Folder], workspace.Folder == made)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "true true false false",
            "true true",
            "true true",
            "first first nil",
            "second 1",
            "true true",
        ]
    );
}

#[test]
fn methods_answer_about_the_tree() {
    let w = World::new();
    let workspace = w.service("Workspace");
    let folder = w.add("Folder", "Stuff", workspace);
    w.add("Part", "A", folder);
    let b = w.add("Part", "B", folder);
    w.add("Folder", "Deep", b);
    w.run(
        r#"
        local stuff = workspace.Stuff
        local names = {}
        for _, child in stuff:GetChildren() do table.insert(names, child.Name) end
        print(table.concat(names, ","))
        names = {}
        for _, d in workspace:GetDescendants() do table.insert(names, d.Name) end
        print(table.concat(names, ","))
        print(stuff:FindFirstChild("B") == stuff.B, stuff:FindFirstChild("Nope"), stuff:FindFirstChild("Deep"))
        print(stuff:FindFirstChild("Deep", true) == stuff.B.Deep)
        print(stuff:FindFirstChildOfClass("Part").Name, stuff:FindFirstChildOfClass("Folder"))
        print(stuff.A:IsA("Part"), stuff.A:IsA("BasePart"), stuff.A:IsA("Instance"), stuff.A:IsA("Folder"))
        print(stuff.B.Deep:IsDescendantOf(stuff), stuff:IsDescendantOf(stuff.B), stuff:IsDescendantOf(game), stuff:IsDescendantOf(nil))
        print(stuff.B.Deep:GetFullName(), game:GetFullName(), workspace:GetFullName())
        print(tostring(stuff), tostring(game), stuff.B.Deep)
        print(game:GetService("RunService").ClassName, game:FindFirstChildOfClass("RunService") ~= nil)
        print(pcall(function() return game:GetService("Nope") end))
        print(pcall(function() return stuff:GetService("Workspace") end))
        print(pcall(function() return stuff.Destroy() end))
        print(pcall(function() return stuff:FindFirstChild() end))
        print(game:GetService("Part"))
        print(pcall(function() return stuff.FindFirstChild("x") end))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "A,B",
            "Stuff,A,B,Deep",
            "true nil nil",
            "true",
            "A nil",
            "true true true false",
            "true false true false",
            "Workspace.Stuff.B.Deep Game Workspace",
            "Stuff Game Deep",
            "RunService true",
            "false test:17: 'Nope' is not a valid Service name",
            "false test:18: GetService is not a valid member of Folder \"Workspace.Stuff\"",
            "false test:19: Expected ':' not '.' calling member function Destroy",
            "false test:20: Argument 1 missing or nil",
            "nil",
            "false test:22: Expected ':' not '.' calling member function FindFirstChild",
        ]
    );
}

#[test]
fn indexing_tries_property_then_method_then_signal_then_child() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    for name in ["Transparency", "Destroy", "Changed", "Other"] {
        w.add("Folder", name, part);
    }
    w.run(
        r#"
        local part = workspace.Part
        print(typeof(part.Transparency), typeof(part.Destroy), typeof(part.Changed), typeof(part.Other))
        print(part:FindFirstChild("Changed").ClassName)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        ["number function RBXScriptSignal Instance", "Folder"]
    );
}

#[test]
fn wait_for_child_returns_at_once_or_when_the_child_appears() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Here", w.service("Workspace"));
        w.run(
            r#"
            print("here", workspace:WaitForChild("Here") == workspace.Here)
            task.spawn(function()
                print("waiting")
                local child = workspace:WaitForChild("Later")
                print("got", child.Name, child.Parent == workspace)
            end)
            print("spawned")
            task.wait(0.1)
            Instance.new("Folder", workspace)
            local later = Instance.new("Folder")
            later.Name = "Later"
            print("adding")
            later.Parent = workspace
            "#,
        );
        w.steps(10);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "here true",
                "waiting",
                "spawned",
                "adding",
                "got Later true"
            ]
        );
        // Nothing is left behind: no warning arrives later.
        w.steps(400);
        assert_eq!(w.of(OutputLevel::Warn), Vec::<String>::new());
        assert!(w.runtime.is_idle());
    }
}

#[test]
fn wait_for_child_with_a_timeout_gives_nil() {
    let w = World::new();
    w.run(
        r#"
        local child = workspace:WaitForChild("Never", 0.5)
        print("timed out", child, os.clock())
        Instance.new("Folder", workspace).Name = "Never"
        "#,
    );
    w.steps(29);
    assert_eq!(w.lines(), Vec::<String>::new());
    w.steps(1);
    assert_eq!(w.lines(), ["timed out nil 0.5"]);
    w.steps(5);
    assert_eq!(w.lines().len(), 1);
    w.assert_no_errors();
    assert!(w.runtime.is_idle());
}

#[test]
fn wait_for_child_without_a_timeout_warns_and_keeps_waiting() {
    let w = World::new();
    w.add("Folder", "Stuff", w.service("Workspace"));
    w.run(
        r#"
        local child = workspace.Stuff:WaitForChild("Never")
        print("got", child.Name)
        "#,
    );
    w.steps(299);
    assert_eq!(w.lines(), Vec::<String>::new());
    w.steps(1);
    assert_eq!(
        w.of(OutputLevel::Warn),
        ["Infinite yield possible on 'Workspace.Stuff:WaitForChild(\"Never\")'"]
    );
    w.steps(100);
    w.run(r#"Instance.new("Part", workspace.Stuff).Name = "Never""#);
    w.steps(1);
    assert_eq!(w.of(OutputLevel::Print), ["got Never"]);
    assert_eq!(w.of(OutputLevel::Warn).len(), 1);
    w.assert_no_errors();
}

#[test]
fn a_destroyed_instance_can_still_be_read_and_set() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        part:Destroy()
        print(part.Name, part.Parent, part.Transparency, #part:GetChildren())
        print(pcall(function() return workspace.Part end))
        part.Transparency = 0.5
        part.Name = "Gone"
        print(part.Transparency, part.Name, tostring(part))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "Part nil 0 0",
            "false test:5: Part is not a valid member of Workspace \"Workspace\"",
            "0.5 Gone Gone",
        ]
    );
}
