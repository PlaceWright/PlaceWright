//! `require`: ModuleScripts only, run once, cached.

mod support;

use support::World;

#[test]
fn a_module_runs_once_and_its_result_is_cached() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script(
        "ModuleScript",
        "Counter",
        workspace,
        r#"
        print("loading", script.Name, script:GetFullName())
        local Counter = { count = 0 }
        function Counter.bump()
            Counter.count += 1
            return Counter.count
        end
        return Counter
        "#,
    );
    w.runtime.run_source(
        "first",
        r#"
        local a = require(workspace.Counter)
        local b = require(workspace.Counter)
        print(a == b, a.bump(), b.bump())
        "#,
    );
    w.runtime.run_source(
        "second",
        r#"print(require(workspace:WaitForChild("Counter")).bump())"#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        ["loading Counter Workspace.Counter", "true 1 2", "3"]
    );
}

#[test]
fn a_module_may_return_any_one_value_and_require_others() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script("ModuleScript", "Nil", workspace, "return nil");
    w.add_script("ModuleScript", "Number", workspace, "return 42");
    w.add_script(
        "ModuleScript",
        "Outer",
        workspace,
        "return require(script.Parent.Number) + 1",
    );
    w.run(
        r#"
        print(require(workspace.Nil), require(workspace.Number), require(workspace.Outer))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(w.lines(), ["nil 42 43"]);
}

#[test]
fn require_refuses_anything_that_is_not_a_module_script() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script("Script", "Script", workspace, "return 1");
    w.run(
        r#"
        for _, target in { "module", 5, workspace, workspace.Script, {}, false } do
            print(pcall(require, target))
        end
        print(pcall(require))
        print(pcall(function() return require("./thing") end))
        "#,
    );
    w.assert_no_errors();
    let refused = "false Attempted to call require with invalid argument(s).";
    let mut expected = vec![refused.to_owned(); 7];
    expected.push(format!("false test:6: {}", &refused[6..]));
    assert_eq!(w.lines(), expected);
}

#[test]
fn a_module_that_errors_fails_every_require() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script(
        "ModuleScript",
        "Broken",
        workspace,
        "print('running')\nerror('boom')\nreturn 1",
    );
    w.add_script("ModuleScript", "Syntax", workspace, "return = 1");
    w.run(
        r#"
        print(pcall(require, workspace.Broken))
        print(pcall(require, workspace.Broken))
        print(pcall(require, workspace.Syntax))
        print("still running")
        "#,
    );
    let failed = "false Requested module experienced an error while loading";
    assert_eq!(
        w.of(placewright_script::OutputLevel::Print),
        ["running", failed, failed, failed, "still running"]
    );
    let errors = w.errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].starts_with("Workspace.Broken:2: boom"),
        "{errors:?}"
    );
    assert!(errors[1].starts_with("Workspace.Syntax:1:"), "{errors:?}");
}

#[test]
fn a_module_that_yields_is_an_error() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script(
        "ModuleScript",
        "Slow",
        workspace,
        "task.wait(0.1)\nprint('never')\nreturn 1",
    );
    w.run(
        r#"
        print(pcall(require, workspace.Slow))
        print(pcall(require, workspace.Slow))
        "#,
    );
    w.steps(20);
    assert_eq!(
        w.of(placewright_script::OutputLevel::Print),
        [
            "false Module code yielded while loading, which is not supported: Workspace.Slow",
            "false Requested module experienced an error while loading",
        ]
    );
    assert_eq!(w.errors().len(), 1);
    assert!(w.runtime.is_idle());
}

#[test]
fn a_module_must_return_exactly_one_value() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script("ModuleScript", "Nothing", workspace, "local x = 1");
    w.add_script("ModuleScript", "Two", workspace, "return 1, 2");
    w.run(
        r#"
        print(pcall(require, workspace.Nothing))
        print(pcall(require, workspace.Two))
        print(pcall(require, workspace.Nothing))
        "#,
    );
    assert_eq!(
        w.lines(),
        [
            "false Module code did not return exactly one value",
            "false Module code did not return exactly one value",
            "false Requested module experienced an error while loading",
        ]
    );
}

#[test]
fn modules_that_require_each_other_are_an_error() {
    let w = World::new();
    let workspace = w.service("Workspace");
    w.add_script(
        "ModuleScript",
        "A",
        workspace,
        "return require(script.Parent.B)",
    );
    w.add_script(
        "ModuleScript",
        "B",
        workspace,
        "return require(script.Parent.A)",
    );
    w.run("print(pcall(require, workspace.A))");
    assert_eq!(
        w.of(placewright_script::OutputLevel::Print),
        ["false Requested module experienced an error while loading"]
    );
    let errors = w.errors();
    assert!(
        errors[0].starts_with("Workspace.B:1: Requested module was required recursively"),
        "{errors:?}"
    );
}
