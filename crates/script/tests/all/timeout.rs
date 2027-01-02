//! The script timeout: code that runs too long without yielding is stopped.

use std::cell::Cell;
use std::rc::Rc;

use crate::support::World;
use placewright_script::{Outcome, OutputLevel, DEFAULT_SCRIPT_TIMEOUT};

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
fn where_a_script_was_stopped_is_known_though_another_thread_reports_it() {
    let w = timed_world();
    assert_eq!(w.runtime.last_stop(), None);
    w.runtime.run_source(
        "asks",
        r#"
        local thread = coroutine.create(function()
            while true do end
        end)
        coroutine.resume(thread)
        print("never")
        "#,
    );
    assert!(w.of(OutputLevel::Print).is_empty());
    let stopped = format!("{TIMEOUT}\nstack traceback:\n\tasks:3: in function <asks:2>");
    assert_eq!(w.runtime.last_stop(), Some(stopped));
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

#[test]
fn a_function_that_runs_much_goes_on_as_it_did() {
    // It is made into the processor's own code after some steps, and still yields where it
    // is, fails with its line and stops when it runs for ever.
    let w = World::new();
    let reads = Cell::new(0.0);
    w.runtime
        .set_clock(move || reads.replace(reads.get() + 0.001));
    w.run(
        r#"local function sum(n, wait)
            local total = 0
            for i = 1, n do
                total += i % 7
                if wait and i == n then task.wait() end
            end
            if n < 0 then error("below") end
            return total
        end
        local first, same = sum(5000), true
        for _ = 1, 60 do
            same = same and sum(5000, true) == first
        end
        print(first, same)
        print(select(2, pcall(sum, -1)))
        local made = 0
        for i = 1, 200 do made += sum(500) end
        print(made)
        print(pcall(sum, math.huge))"#,
    );
    w.steps(70);
    assert!(w.errors()[0].starts_with(TIMEOUT), "{:?}", w.errors());
    let lines = w.of(OutputLevel::Print);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0], "14997 true");
    assert!(lines[1].contains(":7: below"), "{lines:?}");
    assert_eq!(lines[2], "299400");
}

#[test]
#[allow(clippy::disallowed_types, clippy::disallowed_methods)] // It is the host, whose beats come in real time.
fn a_host_that_beats_has_a_script_that_never_yields_stopped() {
    let w = World::new();
    let started = std::time::Instant::now();
    w.runtime.set_clock(move || started.elapsed().as_secs_f64());
    w.runtime.set_script_timeout(0.05);
    let pulse = w.runtime.pulse().unwrap();
    let beats = std::thread::Builder::new().spawn(move || {
        while pulse.beat() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    });
    let outcome = w.run("while true do pcall(function() while true do end end) end");
    assert_eq!(outcome, Outcome::Failed);
    assert!(w.errors()[0].starts_with(TIMEOUT), "{:?}", w.errors());
    // The beats end with the runtime.
    drop(w);
    beats.unwrap().join().unwrap();
}

#[test]
fn two_worlds_on_one_thread_are_each_stopped_by_their_own_time() {
    let outer = timed_world();
    let inner = timed_world();
    // Both are run by turns on one thread, and each is stopped by its own time.
    assert_eq!(outer.run("for i = 1, 100 do end"), Outcome::Finished);
    assert_eq!(inner.run("while true do end"), Outcome::Failed);
    assert_eq!(outer.run("while true do end"), Outcome::Failed);
    assert_eq!(inner.run("print('later')"), Outcome::Finished);
    assert_eq!(inner.lines().last().map(String::as_str), Some("later"));
}

#[test]
fn a_world_with_no_limit_is_not_stopped() {
    let w = timed_world();
    w.runtime.set_script_timeout(0.0);
    assert_eq!(w.run("for i = 1, 100000 do end"), Outcome::Finished);
    w.runtime.set_script_timeout(5.0);
    assert_eq!(w.run("while true do end"), Outcome::Failed);
}
