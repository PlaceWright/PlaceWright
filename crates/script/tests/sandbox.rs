//! What scripts must not find.

mod support;

use placewright_script::{Outcome, OutputLevel};
use support::World;

#[test]
fn nothing_of_the_host_is_reachable() {
    let w = World::new();
    w.run(
        r#"
        local function absent(name, value)
            if value ~= nil then
                print("PRESENT: " .. name)
            end
        end
        absent("io", io)
        absent("package", package)
        absent("loadstring", loadstring)
        absent("load", load)
        absent("loadfile", loadfile)
        absent("dofile", dofile)
        absent("os.execute", os.execute)
        absent("os.getenv", os.getenv)
        absent("os.exit", os.exit)
        absent("os.remove", os.remove)
        absent("os.rename", os.rename)
        absent("os.tmpname", os.tmpname)
        absent("os.setlocale", os.setlocale)
        for name in debug do
            if name ~= "info" and name ~= "traceback" then
                print("PRESENT: debug." .. name)
            end
        end
        for name in os do
            if name ~= "clock" and name ~= "time" and name ~= "date" and name ~= "difftime" then
                print("PRESENT: os." .. name)
            end
        end
        absent("debug.getinfo", debug.getinfo)
        absent("debug.sethook", debug.sethook)
        absent("debug.getregistry", debug.getregistry)
        absent("debug.getupvalue", debug.getupvalue)
        absent("debug.setmetatable", debug.setmetatable)
        absent("getfenv(0).loadstring", getfenv(0).loadstring)
        absent("_G.loadstring", _G.loadstring)
        absent("_G.io", _G.io)
        absent("raw", raw)
        print("checked")
        "#,
    );
    w.assert_no_errors();
    assert_eq!(w.lines(), ["checked"]);
}

#[test]
fn require_refuses_paths_and_names() {
    let w = World::new();
    w.run(
        r#"
        print(pcall(require, "os"))
        print(pcall(require, "./module"))
        print(pcall(require, "@self/module"))
        print(pcall(require, 12345))
        print(pcall(require, workspace))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        vec!["false Attempted to call require with invalid argument(s)."; 5]
    );
}

#[test]
fn the_shared_globals_and_libraries_are_read_only() {
    let w = World::new();
    w.run(
        r#"
        local function refused(name, f)
            local ok, message = pcall(f)
            if ok or not string.find(message, "readonly") then
                print("ALLOWED: " .. name, message)
            end
        end
        refused("string.format", function() string.format = nil end)
        refused("math.huge", function() math.huge = 1 end)
        refused("os.clock", function() os.clock = nil end)
        refused("task.wait", function() task.wait = nil end)
        refused("Instance.new", function() Instance.new = nil end)
        refused("Vector3.new", function() Vector3.new = nil end)
        refused("string metatable", function() getmetatable("").__index = {} end)
        print(getmetatable(getfenv()), pcall(setmetatable, getfenv(), {}))
        print(getmetatable(workspace), getmetatable(Vector3.zero), getmetatable(workspace.Changed), getmetatable(Enum))
        print(pcall(setmetatable, workspace, {}))
        print("checked")
        "#,
    );
    w.assert_no_errors();
    let lines = w.lines();
    assert_eq!(
        lines,
        [
            "The metatable is locked false cannot change a protected metatable",
            "The metatable is locked The metatable is locked The metatable is locked The metatable is locked",
            "false invalid argument #1 to 'setmetatable' (table expected, got Instance)",
            "checked",
        ]
    );
}

#[test]
fn each_chunk_has_its_own_globals_and_shares_underscore_g() {
    let w = World::new();
    w.runtime.run_source(
        "first",
        r#"
        mine = 1
        print = function() end
        _G.shared = "hello"
        print("silenced")
        "#,
    );
    w.runtime.run_source(
        "second",
        r#"print(mine, _G.shared, script, getfenv().mine)"#,
    );
    w.assert_no_errors();
    assert_eq!(w.lines(), ["nil hello nil nil"]);
}

#[test]
fn only_source_text_is_loaded() {
    let w = World::new();
    // Luau bytecode starts with a version byte; text that looks like it must not load.
    assert_eq!(
        w.runtime.run_source("bytes", "\u{6}\u{3}\u{1}\u{0}"),
        Outcome::Failed
    );
    assert_eq!(w.runtime.run_source("escape", "\u{1b}Lua"), Outcome::Failed);
    assert_eq!(w.errors().len(), 2);
}

#[test]
fn the_clock_is_the_schedulers() {
    let w = World::new();
    w.run(
        r#"
        print(os.clock(), os.time(), os.date("%Y-%m-%d %H:%M:%S"))
        task.wait(2)
        print(os.clock(), os.time(), os.date("%H:%M:%S"), os.date("*t").sec, os.difftime(5, 3))
        print(os.time({ year = 2000, month = 1, day = 1, hour = 0 }))
        print(math.random(1, 1000000))
        "#,
    );
    w.steps(120);
    w.assert_no_errors();
    let first = w.of(OutputLevel::Print);
    assert_eq!(first[0], "0 0 1970-01-01 00:00:00");
    assert_eq!(first[1], "2 2 00:00:02 2 2");
    assert_eq!(first[2], "946684800");

    // Random numbers do not depend on the machine either.
    let again = World::new();
    again.run("print(math.random(1, 1000000))");
    assert_eq!(again.lines()[0], first[3]);
}
