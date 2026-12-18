//! Signals, connections and the two delivery modes.

mod support;

use placewright_script::OutputLevel;
use support::World;

const LISTEN: &str = r#"
    local part = workspace.Part
    part.Changed:Connect(function(property)
        print("changed", property, part.Transparency)
    end)
    part:GetPropertyChangedSignal("Transparency"):Connect(function(...)
        print("signal", select('#', ...), part.Transparency)
    end)
    print("before")
    part.Transparency = 0.5
    print("after")
"#;

#[test]
fn deferred_listeners_run_at_the_resumption_point() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    // Connect the listeners; the rest of this test watches when they run.
    w.run(
        LISTEN
            .replace("part.Transparency = 0.5", "part.Transparency = 0.25")
            .as_str(),
    );
    w.clear();
    w.run(
        r#"
        task.spawn(function()
            print("before")
            workspace.Part.Transparency = 0.5
            print("after")
            task.wait()
            print("next step")
        end)
        print("end of chunk")
        "#,
    );
    // The listeners ran at the resumption point after the chunk, not inside the set.
    assert_eq!(
        w.lines(),
        [
            "before",
            "after",
            "end of chunk",
            "changed Transparency 0.5",
            "signal 0 0.5"
        ]
    );
    w.steps(1);
    assert_eq!(w.lines().len(), 6);
    w.steps(3);
    assert_eq!(w.lines().len(), 6);
    w.clear();
    // Inside a step: a set in phase 2 is delivered in the same step, after the
    // threads that were due.
    w.run(
        r#"
        task.delay(0, function()
            workspace.Part.Transparency = 0.75
            print("set")
        end)
        task.delay(0, function() print("also due") end)
        "#,
    );
    w.steps(1);
    assert_eq!(
        w.lines(),
        [
            "set",
            "also due",
            "changed Transparency 0.75",
            "signal 0 0.75"
        ]
    );
    assert_eq!(w.lines().len(), 4);
    w.assert_no_errors();
}

#[test]
fn default_and_ancestry_deferred_are_deferred() {
    for behavior in ["Default", "AncestryDeferred"] {
        let w = World::with_behavior(behavior);
        w.add("Part", "Part", w.service("Workspace"));
        w.run(LISTEN);
        assert_eq!(
            w.lines(),
            [
                "before",
                "after",
                "changed Transparency 0.5",
                "signal 0 0.5"
            ],
            "{behavior}"
        );
    }
}

#[test]
fn immediate_listeners_run_before_the_setter_returns() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(LISTEN);
    assert_eq!(
        w.lines(),
        [
            "before",
            "changed Transparency 0.5",
            "signal 0 0.5",
            "after"
        ]
    );
    w.steps(2);
    assert_eq!(w.lines().len(), 4);
    w.assert_no_errors();
}

#[test]
fn setting_an_equal_value_fires_nothing() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        part.Changed:Connect(function(property) print("changed", property) end)
        part.Transparency = 0
        part.Name = "Part"
        part.Parent = workspace
        print("done")
        "#,
    );
    assert_eq!(w.lines(), ["done"]);
}

#[test]
fn child_added_passes_the_instance() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local made
            workspace.ChildAdded:Connect(function(child)
                print("added", child.Name, child == made, typeof(child))
            end)
            workspace.DescendantAdded:Connect(function(child) print("descendant", child.Name) end)
            workspace.ChildRemoved:Connect(function(child) print("removed", child.Name) end)
            made = Instance.new("Folder")
            made.Name = "Made"
            made.Parent = workspace
            task.wait()
            made.Parent = nil
            "#,
        );
        w.steps(2);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "descendant Made",
                "added Made true Instance",
                "removed Made"
            ]
        );
    }
}

#[test]
fn once_fires_once() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Once(function(property) print("once", property) end)
            print(connection.Connected)
            part.Transparency = 0.1
            part.Transparency = 0.2
            task.wait()
            part.Transparency = 0.3
            task.wait()
            print(connection.Connected)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(w.lines(), ["true", "once Transparency", "false"]);
    }
}

#[test]
fn disconnect_stops_delivery() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Connect(function() print("first") end)
            part.Changed:Connect(function() print("second") end)
            print(connection.Connected, typeof(connection))
            part.Transparency = 0.1
            task.wait()
            connection:Disconnect()
            connection:Disconnect()
            print(connection.Connected)
            part.Transparency = 0.2
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "true RBXScriptConnection",
                "first",
                "second",
                "false",
                "second"
            ]
        );
    }
}

#[test]
fn a_disconnect_before_the_resumption_point_drops_the_queued_call() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        local connection = part.Changed:Connect(function() print("never") end)
        part.Transparency = 0.1
        connection:Disconnect()
        "#,
    );
    w.steps(2);
    assert_eq!(w.lines(), Vec::<String>::new());
}

#[test]
fn a_listener_can_disconnect_itself_and_others() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local own, other
            own = part.Changed:Connect(function(property)
                print("own", property)
                own:Disconnect()
                other:Disconnect()
            end)
            other = part.Changed:Connect(function() print("other") end)
            part.Transparency = 0.1
            task.wait()
            part.Transparency = 0.2
            task.wait()
            print(own.Connected, other.Connected)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        // The second listener was queued for the same event, but it was disconnected
        // before its turn came.
        assert_eq!(w.lines(), ["own Transparency", "false false"]);
    }
}

#[test]
fn wait_resumes_with_the_arguments() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            task.spawn(function()
                print("waiting")
                print("resumed", part.Changed:Wait())
                local child = part.ChildAdded:Wait()
                print("child", child.Name, child.Parent == part)
            end)
            print("setting")
            part.Transparency = 0.5
            task.wait()
            part.Transparency = 0.6
            Instance.new("Folder", part)
            "#,
        );
        w.steps(3);
        w.assert_no_errors();
        assert_eq!(
            w.lines(),
            [
                "waiting",
                "setting",
                "resumed Transparency",
                "child Folder true"
            ]
        );
    }
}

#[test]
fn signals_are_values() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(typeof(part.Changed), part.Changed == part.Changed, part.Changed == part.ChildAdded)
        print(part.Changed == workspace.Changed)
        print(pcall(function() return part.Changed.Fire end))
        print(pcall(function() return part:GetPropertyChangedSignal("Nope") end))
        print(pcall(function() return part.Changed:Connect(5) end))
        print(pcall(function() return part.Heartbeat end))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "RBXScriptSignal true false",
            "false",
            "false test:5: Fire is not a valid member of RBXScriptSignal",
            "false test:6: Nope is not a valid property name.",
            "false test:7: invalid argument #2 to 'Connect' (function expected, got number)",
            "false test:8: Heartbeat is not a valid member of Part \"Workspace.Part\"",
        ]
    );
}

#[test]
fn destroy_fires_destroying_and_ends_connections() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            local connection = part.Changed:Connect(function(property) print("changed", property) end)
            part.Destroying:Connect(function() print("destroying") end)
            part:Destroy()
            task.wait()
            print(connection.Connected, part.Parent)
            "#,
        );
        w.steps(2);
        w.assert_no_errors();
        assert_eq!(w.lines(), ["destroying", "changed Parent", "false nil"]);
    }
}

#[test]
fn a_listener_can_yield() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        workspace.Part.Changed:Connect(function(property)
            print("start", property)
            task.wait()
            print("end", property)
        end)
        workspace.Part.Transparency = 1
        workspace.Part.Anchored = true
        "#,
    );
    w.steps(2);
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "start Transparency",
            "start Anchored",
            "end Transparency",
            "end Anchored"
        ]
    );
}

const PING_PONG: &str = r#"
    local part = workspace.Part
    local count = 0
    part.Changed:Connect(function()
        count += 1
        part.Transparency = count
    end)
    part.Transparency = -1
    task.wait()
    print("survived", count)
"#;

#[test]
fn deferred_listeners_that_keep_firing_are_cut_off() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(PING_PONG);
    // The listener runs 80 times; the event it fires then is dropped.
    assert_eq!(
        w.errors(),
        ["Maximum event re-entrancy depth exceeded for Part.Changed when calling anonymous function on line 4 in test"]
    );
    w.steps(1);
    assert_eq!(w.of(OutputLevel::Print), ["survived 80"]);
    w.steps(5);
    assert_eq!(w.errors().len(), 1);
}

#[test]
fn immediate_listeners_that_keep_firing_are_cut_off() {
    let w = World::immediate();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(PING_PONG);
    w.steps(2);
    let errors = w.errors();
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .all(|e| e.starts_with("Maximum event re-entrancy depth exceeded for Part.Changed")),
        "{errors:?}"
    );
    let prints = w.of(OutputLevel::Print);
    assert_eq!(prints.len(), 1);
    assert!(prints[0].starts_with("survived "), "{prints:?}");
}

#[test]
fn a_named_listener_dropped_at_the_limit_is_named_in_the_error() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        local count = 0
        local function again()
            count += 1
            part.Transparency = count
        end
        part:GetPropertyChangedSignal("Transparency"):Connect(again)
        part.Transparency = -1
        "#,
    );
    assert_eq!(
        w.errors(),
        ["Maximum event re-entrancy depth exceeded for Part.TransparencyChanged when calling again in test"]
    );
}
