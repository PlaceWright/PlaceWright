//! The task library, the legacy `wait` and the per-step signals.

mod support;

use placewright_script::{Outcome, OutputLevel};
use support::{World, STEP};

fn number_after(line: &str, prefix: &str) -> f64 {
    line.strip_prefix(prefix)
        .unwrap_or_else(|| panic!("{line:?} does not start with {prefix:?}"))
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn task_wait_of_one_second_resumes_on_the_sixtieth_step() {
    let w = World::new();
    let outcome = w.run(r#"local waited = task.wait(1) print("done", waited)"#);
    assert_eq!(outcome, Outcome::Suspended);
    assert_eq!(w.runtime.scheduled_tasks(), 1);
    assert!(!w.runtime.is_idle());
    w.steps(59);
    assert_eq!(w.lines(), Vec::<String>::new());
    w.steps(1);
    let lines = w.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        (number_after(&lines[0], "done") - 1.0).abs() < 1e-9,
        "{lines:?}"
    );
    assert!((w.runtime.time() - 1.0).abs() < 1e-9);
    assert_eq!(w.runtime.step_count(), 60);
    assert!(w.runtime.is_idle());
    w.assert_no_errors();
}

#[test]
fn task_wait_without_a_time_waits_one_step() {
    let w = World::new();
    w.run(
        r#"
        print("start")
        print("one", task.wait())
        print("two", task.wait(0))
        print("three", task.wait(-5))
        "#,
    );
    assert_eq!(w.lines(), ["start"]);
    for (step, name) in ["one", "two", "three"].into_iter().enumerate() {
        w.steps(1);
        let lines = w.lines();
        assert_eq!(lines.len(), step + 2, "{lines:?}");
        assert!((number_after(&lines[step + 1], name) - STEP).abs() < 1e-9);
    }
    w.assert_no_errors();
}

#[test]
fn spawn_runs_at_once_and_defer_at_the_resumption_point() {
    let w = World::new();
    w.run(
        r#"
        print("a")
        task.defer(function(x, y) print("deferred", x, y) end, 1, 2)
        local thread = task.spawn(function(x, y)
            print("spawned", x, y)
            task.wait()
            print("spawned again")
        end, 3, 4)
        print("b", typeof(thread), coroutine.status(thread))
        task.defer(function()
            print("deferred second")
            task.defer(function() print("deferred from deferred") end)
        end)
        print("c")
        "#,
    );
    assert_eq!(
        w.lines(),
        [
            "a",
            "spawned 3 4",
            "b thread suspended",
            "c",
            "deferred 1 2",
            "deferred second",
            "deferred from deferred",
        ]
    );
    w.steps(1);
    assert_eq!(w.lines().last().unwrap(), "spawned again");
    w.assert_no_errors();
}

#[test]
fn defer_inside_a_step_runs_in_that_step_after_the_due_threads() {
    let w = World::new();
    w.run(
        r#"
        task.delay(0, function()
            task.defer(function() print("deferred") end)
            print("first due")
        end)
        task.delay(0, function() print("second due") end)
        "#,
    );
    assert_eq!(w.lines(), Vec::<String>::new());
    w.steps(1);
    assert_eq!(w.lines(), ["first due", "second due", "deferred"]);
}

#[test]
fn spawn_and_defer_take_threads() {
    let w = World::new();
    w.run(
        r#"
        local thread = coroutine.create(function(a)
            print("started", a)
            local b = coroutine.yield()
            print("resumed", b)
        end)
        task.spawn(thread, 1)
        task.defer(thread, 2)
        print("end")
        print(pcall(task.spawn, 5))
        "#,
    );
    assert_eq!(
        w.lines(),
        [
            "started 1",
            "end",
            "false invalid argument #1 to 'spawn' (function or thread expected, got number)",
            "resumed 2",
        ]
    );
    w.assert_no_errors();
}

#[test]
fn delay_runs_after_the_time_with_its_arguments() {
    let w = World::new();
    w.run(
        r#"
        task.delay(0.5, function(a, b) print("delayed", a, b, os.clock()) end, "x", "y")
        task.delay(0.25, function() print("earlier") end)
        print("scheduled")
        "#,
    );
    w.steps(14);
    assert_eq!(w.lines(), ["scheduled"]);
    w.steps(1);
    assert_eq!(w.lines(), ["scheduled", "earlier"]);
    w.steps(14);
    assert_eq!(w.lines().len(), 2);
    w.steps(1);
    let lines = w.lines();
    assert_eq!(lines.len(), 3);
    assert!((number_after(&lines[2], "delayed x y") - 0.5).abs() < 1e-9);
    w.assert_no_errors();
}

#[test]
fn cancel_stops_a_scheduled_thread() {
    let w = World::new();
    w.run(
        r#"
        local delayed = task.delay(0.1, function() print("delayed: never") end)
        local deferred = task.defer(function() print("deferred: never") end)
        local waiting = task.spawn(function()
            task.wait(0.1)
            print("waiting: never")
        end)
        local listening = task.spawn(function()
            workspace.Changed:Wait()
            print("listening: never")
        end)
        task.delay(0.1, function() print("kept") end)
        task.cancel(delayed)
        task.cancel(deferred)
        task.cancel(waiting)
        task.cancel(listening)
        task.cancel(listening)
        print(coroutine.status(waiting), coroutine.status(listening))
        workspace.Gravity = 10
        print(pcall(task.cancel, coroutine.running()))
        print(pcall(task.cancel, 1))
        "#,
    );
    w.steps(10);
    assert_eq!(
        w.lines(),
        [
            "dead dead",
            "false cannot cancel thread: it is running",
            "false invalid argument #1 to 'cancel' (thread expected, got number)",
            "kept",
        ]
    );
    w.assert_no_errors();
    assert!(w.runtime.is_idle());
}

#[test]
fn a_thread_can_cancel_one_due_in_the_same_step() {
    let w = World::new();
    w.run(
        r#"
        local second
        task.delay(0, function()
            print("first")
            task.cancel(second)
        end)
        second = task.delay(0, function() print("second: never") end)
        "#,
    );
    w.steps(2);
    assert_eq!(w.lines(), ["first"]);
}

#[test]
fn two_scripts_interleave() {
    let w = World::new();
    for name in ["a", "b"] {
        let source = format!(
            r#"
            for i = 1, 3 do
                print("{name}" .. i)
                task.wait()
            end
            "#
        );
        w.runtime.run_source(name, &source);
    }
    assert_eq!(w.lines(), ["a1", "b1"]);
    w.steps(1);
    assert_eq!(w.lines(), ["a1", "b1", "a2", "b2"]);
    w.steps(5);
    assert_eq!(w.lines(), ["a1", "b1", "a2", "b2", "a3", "b3"]);
    w.assert_no_errors();
}

#[test]
fn waits_of_different_lengths_resume_in_scheduling_order() {
    let w = World::new();
    w.run(
        r#"
        task.spawn(function() task.wait(0.05) print("long") end)
        task.spawn(function() task.wait(0.04) print("short") end)
        "#,
    );
    // Both are due on the third step; they run in the order they were scheduled.
    w.steps(3);
    assert_eq!(w.lines(), ["long", "short"]);
}

#[test]
fn heartbeat_receives_the_step_time_each_step() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local RunService = game:GetService("RunService")
            RunService.Heartbeat:Connect(function(dt) print("heartbeat", dt) end)
            "#,
        );
        w.steps(3);
        w.runtime.step(0.5);
        let lines = w.lines();
        assert_eq!(lines.len(), 4);
        for line in &lines[..3] {
            assert!((number_after(line, "heartbeat") - STEP).abs() < 1e-12);
        }
        assert_eq!(lines[3], "heartbeat 0.5");
        w.assert_no_errors();
        assert!(w.runtime.is_idle());
    }
}

#[test]
fn the_step_signals_fire_in_order_after_the_due_threads() {
    for w in [World::new(), World::immediate()] {
        w.run(
            r#"
            local RunService = game:GetService("RunService")
            RunService.Heartbeat:Connect(function(dt) print("Heartbeat", dt) end)
            RunService.PostSimulation:Connect(function(dt) print("PostSimulation", dt) end)
            RunService.Stepped:Connect(function(time, dt) print("Stepped", time, dt) end)
            RunService.PreSimulation:Connect(function(dt)
                print("PreSimulation", dt)
                task.defer(function() print("deferred in a listener") end)
            end)
            task.wait()
            print("due")
            task.defer(function() print("deferred") end)
            print(RunService.Heartbeat:Wait())
            "#,
        );
        w.runtime.step(0.25);
        assert_eq!(
            w.lines(),
            [
                "due",
                "deferred",
                "PreSimulation 0.25",
                "Stepped 0.25 0.25",
                "PostSimulation 0.25",
                "Heartbeat 0.25",
                "0.25",
                "deferred in a listener",
            ]
        );
        w.assert_no_errors();
    }
}

#[test]
fn legacy_wait_returns_the_time_waited_and_the_time() {
    let w = World::new();
    w.run(
        r#"
        local waited, now = wait(0.5)
        print("waited", waited)
        print("now", now)
        print("short", (wait()))
        "#,
    );
    w.steps(29);
    assert_eq!(w.lines(), Vec::<String>::new());
    w.steps(1);
    let lines = w.lines();
    assert!((number_after(&lines[0], "waited") - 0.5).abs() < 1e-9);
    assert!((number_after(&lines[1], "now") - 0.5).abs() < 1e-9);
    // The legacy wait never waits less than a thirtieth of a second: two steps.
    w.steps(1);
    assert_eq!(w.lines().len(), 2);
    w.steps(1);
    assert!((number_after(&w.lines()[2], "short") - 2.0 * STEP).abs() < 1e-9);
    w.assert_no_errors();
}

#[test]
fn a_wait_inside_a_coroutine_yields_that_coroutine() {
    let w = World::new();
    w.run(
        r#"
        local co = coroutine.create(function()
            task.wait()
            print("inner resumed")
        end)
        print(coroutine.resume(co))
        print("outer goes on", coroutine.status(co))
        print(pcall(task.wait, "soon"))
        "#,
    );
    w.steps(1);
    assert_eq!(
        w.lines(),
        [
            "true",
            "outer goes on suspended",
            "false invalid argument #1 to 'wait' (number expected, got string)",
            "inner resumed",
        ]
    );
    w.assert_no_errors();
}

#[test]
fn deferred_threads_that_keep_deferring_are_cut_off() {
    let w = World::new();
    w.run(
        r#"
        _G.count = 0
        local function again()
            _G.count += 1
            task.defer(again)
        end
        task.defer(again)
        task.delay(0, function() print("still running", _G.count > 80) end)
        print("at first", _G.count)
        task.defer(function() print("in the chain", _G.count) end)
        "#,
    );
    assert_eq!(
        w.errors(),
        ["Maximum re-entrancy depth (80) exceeded calling task.defer"]
    );
    w.run(r#"print("ran", _G.count)"#);
    assert_eq!(
        w.of(OutputLevel::Print),
        ["at first 0", "in the chain 1", "ran 80"]
    );
    w.clear();
    w.steps(1);
    assert_eq!(
        w.lines()
            .iter()
            .filter(|l| *l == "still running true")
            .count(),
        1
    );
}

#[test]
fn spawn_defer_delay_and_wait_run_in_the_observed_order() {
    let w = World::new();
    w.run(
        r##"
        task.defer(function() print("defer1") end)
        task.spawn(function() print("spawn") end)
        task.delay(0, function() print("delay0") end)
        task.defer(function() print("defer2") end)
        print("main")
        print("afterwait", select("#", task.wait()))
        "##,
    );
    w.steps(1);
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        ["spawn", "main", "defer1", "defer2", "delay0", "afterwait 1"]
    );
}

#[test]
fn the_simulation_runs_between_stepped_and_post_simulation() {
    use placewright_core::Value;
    use std::cell::RefCell;
    use std::rc::Rc;

    let w = World::immediate();
    let workspace = w.service("Workspace");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&seen);
    w.runtime.set_simulation(move |model, dt| {
        let gravity = model.borrow().get(workspace, "Gravity").unwrap();
        record.borrow_mut().push((gravity, dt));
    });
    w.run(
        r#"
        local RunService = game:GetService("RunService")
        RunService.Stepped:Connect(function() workspace.Gravity = 1 end)
        RunService.PostSimulation:Connect(function() workspace.Gravity = 2 end)
        "#,
    );
    w.steps(2);
    w.assert_no_errors();
    // Each time, `Stepped` had run and `PostSimulation` had not.
    let after_stepped = (Value::Number(1.0), STEP);
    assert_eq!(*seen.borrow(), [after_stepped.clone(), after_stepped]);
}
