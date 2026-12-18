//! Errors stop one thread, reach the sink with a traceback, and nothing else stops.

mod support;

use placewright_script::{Outcome, OutputLevel};
use support::World;

#[test]
fn a_script_error_reaches_the_sink_and_other_threads_go_on() {
    let w = World::new();
    w.runtime.run_source(
        "steady",
        r#"
        for i = 1, 3 do
            print("steady", i)
            task.wait()
        end
        "#,
    );
    let outcome = w.runtime.run_source(
        "broken",
        r#"
        local function inner()
            error("boom")
        end
        local function outer()
            inner()
        end
        task.wait()
        outer()
        print("never")
        "#,
    );
    assert_eq!(outcome, Outcome::Suspended);
    w.steps(3);
    assert_eq!(
        w.of(OutputLevel::Print),
        ["steady 1", "steady 2", "steady 3"]
    );
    assert_eq!(
        w.errors(),
        ["broken:3: boom\nstack traceback:\n\tbroken:3: in function 'inner'\n\tbroken:6: in function 'outer'\n\tbroken:9: in function <broken:1>"]
    );
    assert_eq!(w.run("print('later')"), Outcome::Finished);
    assert_eq!(w.lines().last().unwrap(), "later");
}

#[test]
fn an_error_at_once_and_a_syntax_error_are_reported() {
    let w = World::new();
    assert_eq!(
        w.runtime.run_source("first", "local x = nil\nx.y = 1"),
        Outcome::Failed
    );
    assert_eq!(w.runtime.run_source("second", "local = 5"), Outcome::Failed);
    assert_eq!(
        w.runtime.run_source("third", "workspace.Nope.Name = 1"),
        Outcome::Failed
    );
    assert_eq!(
        w.runtime.run_source("fourth", "error({ code = 1 })"),
        Outcome::Failed
    );
    assert_eq!(
        w.runtime.run_source("fifth", "error('plain', 0)"),
        Outcome::Failed
    );
    let errors = w.errors();
    assert_eq!(errors.len(), 5, "{errors:?}");
    assert!(
        errors[0].starts_with("first:2: attempt to index nil with 'y'"),
        "{errors:?}"
    );
    assert!(
        errors[0].contains("stack traceback:\n\tfirst:2:"),
        "{errors:?}"
    );
    assert!(errors[1].starts_with("second:1:"), "{errors:?}");
    assert!(
        errors[2].starts_with("third:1: Nope is not a valid member of Workspace \"Workspace\""),
        "{errors:?}"
    );
    // The traceback names the script's own lines, and nothing of the runtime.
    assert!(
        errors[2].ends_with("stack traceback:\n\tthird:1: in function <third:1>"),
        "{errors:?}"
    );
    assert!(errors[3].starts_with("table:"), "{errors:?}");
    assert!(errors[4].starts_with("plain\n"), "{errors:?}");
}

#[test]
fn a_listener_error_stops_only_that_listener() {
    for w in [World::new(), World::immediate()] {
        w.add("Part", "Part", w.service("Workspace"));
        w.run(
            r#"
            local part = workspace.Part
            part.Changed:Connect(function(property)
                error("listener failed on " .. property)
            end)
            part.Changed:Connect(function(property) print("second listener", property) end)
            part.Transparency = 0.5
            print("setter returned")
            task.wait()
            part.Anchored = true
            "#,
        );
        w.steps(2);
        let mut prints = w.of(OutputLevel::Print);
        prints.sort();
        assert_eq!(
            prints,
            [
                "second listener Anchored",
                "second listener Transparency",
                "setter returned",
            ]
        );
        let errors = w.errors();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(
            errors[0],
            "test:4: listener failed on Transparency\nstack traceback:\n\ttest:4: in function <test:3>"
        );
        assert!(errors[1].starts_with("test:4: listener failed on Anchored"));
    }
}

#[test]
fn errors_in_spawned_deferred_and_delayed_threads_are_reported() {
    let w = World::new();
    w.run(
        r#"
        task.spawn(function() error("in spawn") end)
        print("after spawn")
        task.defer(function() error("in defer") end)
        task.delay(0, function() error("in delay") end)
        game:GetService("RunService").Heartbeat:Once(function() error("in heartbeat") end)
        "#,
    );
    w.steps(2);
    assert_eq!(w.of(OutputLevel::Print), ["after spawn"]);
    let errors: Vec<String> = w
        .errors()
        .iter()
        .map(|e| e.lines().next().unwrap().to_owned())
        .collect();
    assert_eq!(
        errors,
        [
            "test:2: in spawn",
            "test:4: in defer",
            "test:5: in delay",
            "test:6: in heartbeat",
        ]
    );
}

#[test]
fn pcall_gives_errors_as_strings() {
    let w = World::new();
    w.run(
        r#"
        local ok, message = pcall(function() workspace.Gravity = "heavy" end)
        print(ok, type(message), "got: " .. message)
        local ok2, message2 = pcall(function() local t = setmetatable({}, { __tostring = function() error("no") end }) print(t) end)
        print(ok2, type(message2))
        print(pcall(error))
        warn("careful", 1, nil, workspace)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.of(OutputLevel::Print),
        [
            "false string got: test:2: Unable to assign property Gravity. number expected, got string",
            "false string",
            "false nil",
        ]
    );
    assert_eq!(w.of(OutputLevel::Warn), ["careful 1 nil Workspace"]);
}

#[test]
fn nesting_on_the_native_stack_is_bounded() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local depth = 0
            local function nest()
                depth += 1
                if depth < 500 then
                    task.spawn(nest)
                end
            end
            nest()
            print("at once", depth < 100)
            task.delay(0.1, function() print("spawned", depth) end)

            local printing = 0
            local loud = setmetatable({}, { __tostring = function(self)
                printing += 1
                print(self)
                return "loud"
            end })
            print(pcall(print, loud))
            print("printed", printing)
            "#,
        );
        w.steps(20);
        let prints = w.of(OutputLevel::Print);
        assert_eq!(prints[0], "at once true");
        assert!(
            prints[1].ends_with("print is nested too deeply"),
            "{prints:?}"
        );
        assert!(prints.contains(&"spawned 500".to_owned()), "{prints:?}");
    }
}
