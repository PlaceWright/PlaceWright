//! The script timeout: code that runs too long without yielding is stopped.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use placewright_script::{Outcome, OutputLevel, DEFAULT_SCRIPT_TIMEOUT};
use support::World;

const TIMEOUT: &str = "Script timeout: exhausted allowed execution time";

/// A world whose clock moves on one second every time the runtime reads it.
fn timed_world() -> World {
    let w = World::new();
    let now = Rc::new(Cell::new(0.0));
    w.runtime.set_clock(move || {
        now.set(now.get() + 1.0);
        now.get()
    });
    w
}

#[test]
fn a_loop_that_never_yields_is_stopped_and_other_scripts_go_on() {
    assert_eq!(DEFAULT_SCRIPT_TIMEOUT, 10.0);
    let w = timed_world();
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
        "stuck",
        r#"
        print("before")
        while true do end
        print("never")
        "#,
    );
    assert_eq!(outcome, Outcome::Failed);
    let errors = w.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0],
        format!("{TIMEOUT}\nstack traceback:\n\tstuck:3: in function <stuck:1>")
    );
    w.steps(3);
    assert_eq!(
        w.of(OutputLevel::Print),
        ["steady 1", "before", "steady 2", "steady 3"]
    );
    assert_eq!(w.run("print('later')"), Outcome::Finished);
    assert_eq!(w.errors().len(), 1);
}

#[test]
fn pcall_cannot_keep_a_timed_out_thread_alive() {
    let w = timed_world();
    let outcome = w.run(
        r#"
        while true do
            pcall(function() end)
        end
        "#,
    );
    assert_eq!(outcome, Outcome::Failed);
    let outcome = w.run(
        r#"
        while true do
            pcall(function()
                while true do end
            end)
        end
        "#,
    );
    assert_eq!(outcome, Outcome::Failed);
    let outcome = w.run(
        r#"
        local co = coroutine.wrap(function()
            while true do
                pcall(function() while true do end end)
                coroutine.yield()
            end
        end)
        while true do
            pcall(co)
        end
        "#,
    );
    assert_eq!(outcome, Outcome::Failed);
    let errors = w.errors();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors.iter().all(|e| e.starts_with(TIMEOUT)), "{errors:?}");
}

#[test]
fn the_time_is_counted_for_each_run_and_not_for_the_whole_script() {
    let w = timed_world();
    // Each run is far under the limit; all the runs together are far over it.
    w.run(
        r#"
        for step = 1, 50 do
            for i = 1, 200 do end
            task.wait()
        end
        print("done")
        "#,
    );
    w.steps(50);
    w.assert_no_errors();
    assert_eq!(w.lines(), ["done"]);
}

#[test]
fn a_listener_and_a_deferred_thread_are_stopped_too() {
    let w = timed_world();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        workspace.Part.Changed:Connect(function() while true do end end)
        task.defer(function() while true do end end)
        task.delay(0, function() while true do end end)
        workspace.Part.Transparency = 1
        print("main goes on")
        "#,
    );
    w.steps(1);
    let errors = w.errors();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors.iter().all(|e| e.starts_with(TIMEOUT)), "{errors:?}");
    assert_eq!(w.of(OutputLevel::Print), ["main goes on"]);
}

#[test]
fn the_limit_can_be_changed_or_turned_off() {
    let w = timed_world();
    let long = "for i = 1, 100000 do end print('finished')";
    assert_eq!(w.run(long), Outcome::Failed);
    w.runtime.set_script_timeout(1e9);
    assert_eq!(w.run(long), Outcome::Finished);
    w.runtime.set_script_timeout(0.0);
    assert_eq!(w.run(long), Outcome::Finished);
    w.runtime.set_script_timeout(2.0);
    assert_eq!(w.run(long), Outcome::Failed);
    assert_eq!(w.of(OutputLevel::Print), ["finished", "finished"]);
    assert_eq!(w.errors().len(), 2);
}

#[test]
fn without_a_clock_there_is_no_limit() {
    let w = World::new();
    assert_eq!(
        w.run("for i = 1, 100000 do end print('finished')"),
        Outcome::Finished
    );
    w.assert_no_errors();
}
