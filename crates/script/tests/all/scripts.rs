//! Starting the scripts of a tree.

use crate::support::World;
use placewright_core::Value;
use placewright_script::OutputLevel;

#[test]
fn start_scripts_runs_enabled_scripts_only() {
    let w = World::new();
    let workspace = w.service("Workspace");
    let server = w.service("ServerScriptService");
    let folder = w.add("Folder", "Folder", workspace);
    let root = w.model.borrow().root();

    w.add_script(
        "Script",
        "InWorkspace",
        folder,
        r#"print("ran", script:GetFullName(), script.ClassName)"#,
    );
    w.add_script(
        "Script",
        "InServer",
        server,
        r#"print("ran", script.Name, script.Parent == game:GetService("ServerScriptService"))"#,
    );
    let off = w.add_script("Script", "Off", server, r#"print("ran Off")"#);
    let old_off = w.add_script("Script", "OldOff", server, r#"print("ran OldOff")"#);
    w.add_script("LocalScript", "Local", workspace, r#"print("ran Local")"#);
    w.add_script(
        "ModuleScript",
        "Module",
        server,
        r#"print("ran Module") return 1"#,
    );
    let elsewhere = w.add("Folder", "Elsewhere", root);
    w.add_script("Script", "Outside", elsewhere, r#"print("ran Outside")"#);
    {
        let mut model = w.model.borrow_mut();
        model.set(off, "Enabled", Value::Bool(false)).unwrap();
        // Older files say `Disabled`; the class data here does not know it.
        model
            .set_unchecked(old_off, "Disabled", Value::Bool(true))
            .unwrap();
        model.take_pending();
    }

    assert_eq!(w.runtime.start_scripts(), 2);
    w.steps(2);
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "ran Workspace.Folder.InWorkspace Script",
            "ran InServer true"
        ]
    );
}

#[test]
fn started_scripts_wait_and_fail_on_their_own() {
    let w = World::new();
    let server = w.service("ServerScriptService");
    w.add_script(
        "Script",
        "Waits",
        server,
        "task.wait(0.05)\nprint('waited', script.Name)",
    );
    w.add_script(
        "Script",
        "Fails",
        server,
        "local x = 1\nerror('broken script')",
    );
    w.add_script("Script", "Wrong", server, "this is not Luau");
    w.add_script(
        "Script",
        "Defers",
        server,
        "task.defer(print, 'deferred') print('started')",
    );
    assert_eq!(w.runtime.start_scripts(), 4);
    assert_eq!(w.of(OutputLevel::Print), ["started", "deferred"]);
    w.steps(3);
    assert_eq!(
        w.of(OutputLevel::Print),
        ["started", "deferred", "waited Waits"]
    );
    let errors = w.errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].starts_with("ServerScriptService.Fails:2: broken script\nstack traceback:\n\tServerScriptService.Fails:2:"),
        "{errors:?}"
    );
    assert!(
        errors[1].starts_with("ServerScriptService.Wrong:1:"),
        "{errors:?}"
    );
}

#[test]
fn a_script_destroyed_by_an_earlier_one_does_not_start() {
    let w = World::new();
    let server = w.service("ServerScriptService");
    w.add_script(
        "Script",
        "First",
        server,
        "script.Parent.Second:Destroy() print('first')",
    );
    w.add_script("Script", "Second", server, "print('second')");
    assert_eq!(w.runtime.start_scripts(), 1);
    assert_eq!(w.lines(), ["first"]);
}

#[test]
fn the_runtime_can_be_dropped_while_the_tree_lives_on() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        workspace.Part.Changed:Connect(function() print("changed") end)
        task.spawn(function() workspace.Part.Changed:Wait() print("waited") end)
        task.delay(1, print, "delayed")
        "#,
    );
    let crate::support::World {
        model,
        runtime,
        output,
    } = w;
    drop(runtime);
    model
        .borrow_mut()
        .set(part, "Transparency", Value::Number(0.5))
        .unwrap();
    // The listeners of the dropped runtime are still connected, and do nothing.
    placewright_core::flush(&model).unwrap();
    assert!(output.borrow().is_empty());
}

#[test]
fn a_script_baked_to_bytecode_runs_as_its_source_does() {
    let w = World::new();
    let workspace = w.service("Workspace");
    let module = w.add("ModuleScript", "Shared", workspace);
    let script = w.add("Script", "Baked", workspace);
    let bake = |id, source: &str| {
        let bytecode = placewright_script::compile(source).unwrap();
        let mut model = w.model.borrow_mut();
        model
            .set_unchecked(id, "Source", Value::Bytes(bytecode.into()))
            .unwrap();
        model.take_pending();
    };
    bake(module, "return { greeting = 'hello' }");
    bake(
        script,
        "print(require(workspace.Shared).greeting, script.Name)\nerror('stop')",
    );
    assert_eq!(w.runtime.start_scripts(), 1);
    assert_eq!(w.of(OutputLevel::Print), ["hello Baked"]);
    // Bytecode keeps the script's name and line for an error.
    let errors = w.errors();
    assert!(errors[0].contains("Workspace.Baked:2: stop"), "{errors:?}");
}

#[test]
fn a_syntax_error_is_found_when_compiling() {
    let error = placewright_script::compile("local = 1").unwrap_err();
    assert!(error.contains("Expected identifier"), "{error}");
}
