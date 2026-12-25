//! When a script starts after the game has, and when it is stopped.

mod support;

use placewright_core::Value;
use support::World;

/// A script that waits, listens and defers, and says so.
const BUSY: &str = r#"
    print("start")
    workspace.ChildAdded:Connect(function(child) print("heard", child.Name) end)
    task.delay(0.1, print, "delayed")
    coroutine.wrap(function() task.wait(0.1) print("coroutine") end)()
    task.spawn(function() workspace.ChildAdded:Wait() print("waited") end)
    while task.wait(0.05) do print("tick") end
"#;

/// Runs the busy script, then `change`, and then makes something for it to hear.
fn after(behavior: &str, change: &str) -> Vec<String> {
    let w = World::real_with(behavior);
    let server = w.service("ServerScriptService");
    w.add_script("Script", "Busy", server, BUSY);
    w.runtime.start_scripts();
    w.run(change);
    w.run("Instance.new('Folder', workspace).Name = 'Late'");
    w.steps(12);
    w.assert_no_errors();
    w.lines()
}

#[test]
fn a_script_left_alone_goes_on() {
    let lines = after("Deferred", "");
    for expected in ["heard Late", "waited", "delayed", "coroutine", "tick"] {
        assert!(lines.contains(&expected.to_owned()), "{lines:?}");
    }
    // One that is only taken out of the tree goes on too.
    let away = "game.ServerScriptService.Busy.Parent = nil";
    assert_eq!(after("Deferred", away), lines);
}

#[test]
fn a_script_that_is_destroyed_or_disabled_is_stopped() {
    for behavior in ["Deferred", "Immediate"] {
        for change in [
            "game.ServerScriptService.Busy:Destroy()",
            "game.ServerScriptService:ClearAllChildren()",
            "game.ServerScriptService.Busy.Enabled = false",
            "game.ServerScriptService.Busy.Disabled = true",
            "game.ServerScriptService.Busy.RunContext = Enum.RunContext.Client",
        ] {
            assert_eq!(after(behavior, change), ["start"], "{behavior}: {change}");
        }
    }
}

#[test]
fn a_script_disabled_and_enabled_again_starts_afresh() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    w.add_script(
        "Script",
        "Counter",
        server,
        "local n = 0 while true do n += 1 print(n) task.wait() end",
    );
    w.runtime.start_scripts();
    w.steps(1);
    w.run("local s = game.ServerScriptService.Counter s.Enabled = false s.Enabled = true");
    w.run("local s = game.ServerScriptService.Counter s.Enabled = true");
    w.steps(1);
    w.assert_no_errors();
    assert_eq!(w.lines(), ["1", "2", "1", "2"]);
}

#[test]
fn a_script_that_stops_itself_runs_on_until_it_yields() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    w.add_script(
        "Script",
        "Ends",
        server,
        r#"
        script.Destroying:Connect(function() print("never") end)
        script:Destroy()
        print("still here")
        task.defer(print, "never")
        task.wait()
        print("never")
        "#,
    );
    w.runtime.start_scripts();
    w.steps(3);
    w.assert_no_errors();
    assert_eq!(w.lines(), ["still here"]);
    assert!(w.runtime.is_idle());
}

#[test]
fn a_script_that_arrives_is_enabled_or_is_cloned_in_later_starts() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    let storage = w.service("ServerStorage");
    w.add_script(
        "Script",
        "Stored",
        storage,
        "print('ran', script.Parent.Name)",
    );
    let off = w.add_script("Script", "Off", server, "print('ran Off')");
    w.model
        .borrow_mut()
        .set(off, "Enabled", Value::Bool(false))
        .unwrap();
    assert_eq!(w.runtime.start_scripts(), 0);
    w.run("game.ServerStorage.Stored:Clone().Parent = workspace");
    assert_eq!(w.lines(), ["ran Workspace"]);
    w.run("game.ServerScriptService.Off.Enabled = true");
    assert_eq!(w.lines(), ["ran Workspace", "ran Off"]);
    // Moved from one place it runs in to another, it is the same run.
    w.run("workspace.Stored.Parent = game.ServerScriptService");
    assert_eq!(w.lines().len(), 2);
}

#[test]
fn the_run_context_says_where_a_script_runs() {
    let w = World::real();
    let shared = w.service("ReplicatedStorage");
    let context = |script, number| {
        w.model
            .borrow_mut()
            .set(script, "RunContext", Value::enum_item("RunContext", number))
            .unwrap();
    };
    w.add_script("Script", "Legacy", shared, "print('Legacy')");
    context(
        w.add_script("Script", "Server", shared, "print('Server')"),
        1,
    );
    context(
        w.add_script("Script", "Client", shared, "print('Client')"),
        2,
    );
    context(
        w.add_script("Script", "Plugin", shared, "print('Plugin')"),
        3,
    );
    w.runtime.start_scripts();
    assert_eq!(w.lines(), ["Server"]);
    w.run("game.ReplicatedStorage.Legacy.RunContext = 'Server'");
    assert_eq!(w.lines(), ["Server", "Legacy"]);
}

#[test]
fn what_a_module_started_outlives_the_script_that_required_it() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    w.add_script(
        "ModuleScript",
        "Shared",
        server,
        r#"
        local module = {}
        function module.start()
            workspace.ChildAdded:Connect(function(c) print("module heard", c.Name) end)
        end
        return module
        "#,
    );
    w.add_script(
        "Script",
        "User",
        server,
        "require(script.Parent.Shared).start() workspace.ChildAdded:Connect(print)",
    );
    w.runtime.start_scripts();
    w.run("game.ServerScriptService.User:Destroy()");
    w.run("Instance.new('Folder', workspace)");
    w.assert_no_errors();
    assert_eq!(w.lines(), ["module heard Folder"]);
}

#[test]
fn a_script_moved_to_where_it_does_not_run_is_stopped() {
    let away = "game.ServerScriptService.Busy.Parent = game:GetService('ServerStorage')";
    for behavior in ["Deferred", "Immediate"] {
        assert_eq!(after(behavior, away), ["start"], "{behavior}");
    }
    // It starts again where it runs, also with what it is in.
    let w = World::real();
    let storage = w.service("ServerStorage");
    w.add_script("Script", "Kept", storage, "print('ran')");
    w.runtime.start_scripts();
    w.run(
        "local f = Instance.new('Folder', game.ServerStorage) game.ServerStorage.Kept.Parent = f",
    );
    assert!(w.lines().is_empty());
    w.run("game.ServerStorage.Folder.Parent = workspace");
    assert_eq!(w.lines(), ["ran"]);
}

#[test]
fn a_stopped_script_leaves_its_tracks_playing_and_hears_no_more_of_them() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    let source = r#"
        local clip = Instance.new("KeyframeSequence")
        clip.Loop = false
        for time = 0, 1 do
            local keyframe = Instance.new("Keyframe")
            keyframe.Time = time / 5
            local marker = Instance.new("KeyframeMarker")
            marker.Name = "Step"
            marker.Parent = keyframe
            keyframe.Parent = clip
        end
        local animation = Instance.new("Animation")
        local provider = game:GetService("KeyframeSequenceProvider")
        animation.AnimationId = provider:RegisterKeyframeSequence(clip)
        local controller = Instance.new("AnimationController", workspace)
        local animator = Instance.new("Animator", controller)
        local track = animator:LoadAnimation(animation)
        track:GetMarkerReachedSignal("Step"):Connect(function() print("marker") end)
        track.Ended:Connect(function() print("ended") end)
        track:Play(0)
    "#;
    w.add_script("Script", "Dancer", server, source);
    w.runtime.start_scripts();
    w.steps(1);
    let playing = "local tracks = workspace.AnimationController:GetPlayingAnimationTracks()
        print(#tracks)";
    w.run("game.ServerScriptService.Dancer:Destroy()");
    w.run(playing);
    w.steps(30);
    w.run(playing);
    w.assert_no_errors();
    assert_eq!(w.lines(), ["marker", "1", "0"]);
}
