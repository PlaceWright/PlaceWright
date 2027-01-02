//! `placewright-cli test`, on a small game whose compiler's library and whose Lunit are
//! stand-ins of ours: see `fixtures/lunit`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const SUMS: &str = "ReplicatedStorage.TS.sums.test";

fn fixture(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lunit");
    folder.join(name).to_str().unwrap().to_owned()
}

/// An empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

fn ran(output: Output) -> Ran {
    Ran {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn run(args: &[&str]) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_placewright-cli"));
    ran(command.arg("test").args(args).output().unwrap())
}

/// Runs the game with `--json`, and gives the events of these kinds.
fn events(args: &[&str], kinds: &[&str]) -> (Option<i32>, Vec<Value>) {
    let ran = run(&[args, &["--json"]].concat());
    let all = ran.out.lines();
    let all = all.map(|line| serde_json::from_str::<Value>(line).expect(line));
    let of_kind = all.filter(|event| kinds.iter().any(|kind| event["event"] == *kind));
    (ran.code, of_kind.collect())
}

/// `Class.label status` for each test that ended, sorted: classes of one rank run in any order.
fn results(args: &[&str]) -> (Option<i32>, Vec<String>) {
    let (code, results) = events(args, &["result"]);
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let line = |it: &Value| {
        let (class, label) = (text(&it["class"]), text(&it["label"]));
        format!("{class}.{label} {}", text(&it["status"]))
    };
    let mut results: Vec<String> = results.iter().map(line).collect();
    results.sort_unstable();
    (code, results)
}

#[test]
fn a_person_reads_how_each_test_ended_and_where_it_failed() {
    let ran = run(&[&fixture("")]);
    assert_eq!(ran.code, Some(1), "{}", ran.err);
    for part in [
        "the game started\n",
        "  ✓ adds (1, 2, 3) (0 ms)\n  ✗ adds (1, 1, 3) (0 ms)\n      not the sum\n      at ",
        "      too large\n      at ",
        "    | about to add 101\n    | warning: it is much\n",
        "  ↓ off skipped: not now\n",
        "  ↓ one skipped: the whole class\n",
        "  ✓ waits (500 ms)\n",
        "\nFailed:\n  Sums.adds (1, 1, 3)  ",
        "\n8 passed, 3 failed, 2 skipped\n",
    ] {
        assert!(ran.out.contains(part), "no {part:?} in {}", ran.out);
    }
    // The module that failed, its line, and the TypeScript it is from.
    let at = ran.out.lines().find(|line| line.contains("sum.luau:3"));
    assert!(at.is_some_and(|at| at.contains("sum.ts)")), "{}", ran.out);
    assert!(ran.err.contains("not all of the tests passed"));
}

#[test]
fn a_program_reads_a_line_of_json_for_each_thing() {
    let (code, all) = events(
        &[&fixture("")],
        &["plan", "start", "result", "load-failed", "stuck", "done"],
    );
    assert_eq!(code, Some(1));
    let of = |kind: &str, method: &str| -> Vec<&Value> {
        let is = |it: &&Value| it["event"] == kind && it["method"] == method;
        all.iter().filter(is).collect()
    };
    let plan = of("plan", "adds")[0];
    assert_eq!(plan["class"], "Sums");
    assert_eq!(plan["module"], SUMS);
    assert_eq!(plan["tags"], serde_json::json!(["Maths"]));
    assert_eq!(
        plan["rows"],
        serde_json::json!(["adds (1, 2, 3)", "adds (1, 1, 3)"])
    );
    let ends = |value: &Value, end: &str| Path::new(value.as_str().unwrap()).ends_with(end);
    assert!(ends(&plan["file"], "compiled/shared/sums.test.luau"));
    assert!(ends(&plan["source"], "src/shared/sums.test.ts"));
    assert_eq!(of("plan", "off")[0]["skip"], "not now");

    // Each try of a test is not told, only the test.
    assert_eq!(of("start", "retried").len(), 1);
    assert_eq!(of("result", "retried").len(), 1);
    assert_eq!(of("result", "repeated")[0]["status"], "failed");

    let failed = of("result", "adds")[1];
    assert_eq!(failed["row"], 1);
    assert_eq!(failed["message"], "not the sum");
    assert_eq!(failed["at"]["script"], SUMS);
    assert_eq!(failed["at"]["line"], 14);
    let refused = of("result", "refuses")[0];
    assert!(ends(&refused["at"]["file"], "compiled/shared/sum.luau"));
    assert!(ends(&refused["at"]["source"], "src/shared/sum.ts"));
    assert_eq!(
        refused["output"],
        serde_json::json!([
            { "level": "print", "text": "about to add 101" },
            { "level": "warn", "text": "it is much" },
        ])
    );
    let done = all.last().unwrap();
    assert_eq!(done["event"], "done");
    assert_eq!(
        [
            &done["passed"],
            &done["failed"],
            &done["skipped"],
            &done["problems"]
        ],
        [8, 3, 2, 0]
    );
}

#[test]
fn tests_are_chosen_by_text_name_and_tag() {
    let game = &fixture("");
    let chosen = |args: &[&str]| results(&[&[game.as_str()], args].concat());
    let some = |names: &[&str]| names.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        chosen(&["--filter", "World.wai", "--filter", "Sums.nam"]),
        (
            Some(0),
            some(&["Sums.A <nice> & \"good\" name passed", "World.waits passed"])
        )
    );
    assert_eq!(
        chosen(&["--tag", "Smoke"]),
        (Some(1), some(&["Sums.refuses failed"]))
    );
    let (code, without) = chosen(&["--exclude-tag", "Maths"]);
    assert_eq!((code, without.len()), (Some(0), 6));
    assert_eq!(
        chosen(&["--test", "World.saves", "--test", "World.draws"]),
        (Some(0), some(&["World.draws passed", "World.saves passed"]))
    );
    assert_eq!(
        chosen(&["--bail", "--filter", "Sums"]),
        (
            Some(1),
            some(&["Sums.adds (1, 1, 3) failed", "Sums.adds (1, 2, 3) passed"])
        )
    );
}

#[test]
fn what_cannot_be_tested_is_told_apart_from_a_test_that_fails() {
    let game = &fixture("");
    let no_test = run(&[game, "--test", "Sums.nothing"]);
    assert_eq!(no_test.code, Some(2));
    assert!(no_test.err.contains("there is no test `Sums.nothing`"));
    assert_eq!(run(&[game, "--filter", "nothing"]).code, Some(2));
    assert_eq!(run(&[&fixture("no-such.project.json")]).code, Some(2));
    for wrong in [
        &["--place", "1"][..],
        &["--size", "big"],
        &["--test-timeout", "0"],
        &["--colour"],
        &["--filter"],
    ] {
        let ran = run(&[&[game.as_str()], wrong].concat());
        assert_eq!(ran.code, Some(2), "{wrong:?}");
        assert!(ran.err.contains("usage:"), "{wrong:?}: {}", ran.err);
    }
    let baseplate = placewright_testkit::places::path(placewright_testkit::places::BASEPLATE);
    let none = run(&[baseplate.to_str().unwrap()]);
    assert_eq!(none.code, Some(2));
    assert!(none.err.contains("the game has no Lunit"), "{}", none.err);
}

#[test]
fn the_tests_are_listed_and_none_is_run() {
    let ran = run(&[
        &fixture(""),
        "--list",
        "--filter",
        "Sums",
        "--filter",
        "Off",
    ]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let list = "Off.one (skipped: the whole class)\nSums.adds, 2 rows [Maths]\n\
                Sums.refuses [Maths, Smoke]\nSums.named [Maths]\nSums.retried [Maths]\n\
                Sums.repeated [Maths]\nSums.off [Maths] (skipped: not now)\n";
    assert_eq!(ran.out, format!("the game started\n{list}"));
}

#[test]
fn the_screen_is_as_large_as_it_is_asked_to_be() {
    let game = &fixture("");
    let size = |args: &[&str]| {
        let args = [&[game.as_str(), "--test", "World.screen"], args].concat();
        events(&args, &["result"]).1[0]["output"][0]["text"].clone()
    };
    assert_eq!(size(&[]), "1280, 720");
    assert_eq!(size(&["--size", "400x300"]), "400, 300");
}

/// Whatever does not end takes only itself along: the rest runs, and the run ends.
#[test]
fn what_never_ends_fails_and_the_rest_is_run() {
    let args = [&fixture("stuck.project.json"), "--test-timeout", "0.5"];
    let (code, results) = results(&args);
    assert_eq!(code, Some(1));
    assert_eq!(
        results,
        [
            "Stuck.after passed",
            "Stuck.before passed",
            "Stuck.loops failed",
            "Stuck.waits (1) passed",
            "Stuck.waits (2) failed",
            "Stuck.waits (3) skipped",
            "StuckAfter.one passed",
            "StuckAfter.three failed",
            "StuckAfter.two passed",
            "StuckBefore.one failed",
            "StuckBefore.two failed",
        ]
    );
    let (_, all) = events(&args, &["result", "load-failed", "stuck", "done"]);
    let message = |event: &Value| event["message"].as_str().unwrap().to_owned();
    let of = |label: &str| all.iter().find(|it| it["label"] == label).unwrap();
    let loops = of("loops");
    assert!(message(loops).starts_with("Script timeout: exhausted allowed execution time"));
    assert_eq!(loops["at"]["script"], "ReplicatedStorage.TS.stuck.test");
    assert_eq!(loops["at"]["line"], 13);
    assert_eq!(loops["output"][0]["text"], "about to loop");
    assert_eq!(
        message(of("waits (2)")),
        "It did not end in 0.5 s of the game's time"
    );

    let broken = |name: &str| {
        let module = format!("ReplicatedStorage.TS.{name}.test");
        let is = |it: &&Value| it["event"] == "load-failed" && it["module"] == module.as_str();
        all.iter().find(is).unwrap()
    };
    assert!(message(broken("broken")).starts_with("it cannot be loaded"));
    assert_eq!(broken("broken")["at"]["line"], 1);
    assert!(message(broken("default")).contains("export = <class>"));
    assert!(message(broken("endless")).starts_with("Script timeout"));
    assert_eq!(broken("unmade")["at"]["line"], 6);
    let stuck = all.iter().find(|it| it["event"] == "stuck").unwrap();
    assert_eq!(stuck["after"], "StuckAfter.one");
    assert_eq!(all.last().unwrap()["problems"], 5);
}

#[test]
fn a_build_server_reads_the_results_as_xml() {
    let file = folder("lunit-junit").join("results.xml");
    let ran = run(&[&fixture(""), "--junit", file.to_str().unwrap()]);
    assert_eq!(ran.code, Some(1));
    let xml = std::fs::read_to_string(file).unwrap();
    for part in [
        "<testsuites tests=\"13\" failures=\"3\" errors=\"0\" skipped=\"2\">",
        "<testsuite name=\"Sums\" tests=\"7\" failures=\"3\" errors=\"0\" skipped=\"1\"",
        "name=\"A &lt;nice&gt; &amp; &quot;good&quot; name\"",
        "<failure message=\"not the sum\">not the sum&#10;at ",
        "src/shared/sums.test.ts\"",
        "<skipped message=\"not now\"/>",
        "<system-out>about to add 101&#10;it is much</system-out>",
    ] {
        assert!(xml.contains(part), "no {part:?} in {xml}");
    }
}

#[test]
fn a_place_of_a_game_is_chosen_by_its_id() {
    let game = folder("lunit-game");
    let place = |id: u32, file: &str| {
        let file = fixture(file).replace('\\', "/");
        format!(
            "[[places]]\nid = {id}\nfile = \"{file}\"\nstart = {}\n",
            id == 1
        )
    };
    let baseplate = placewright_testkit::places::path(placewright_testkit::places::BASEPLATE);
    let text = format!(
        "[game]\nname = \"Tested\"\n\n{}\n{}",
        place(1, baseplate.to_str().unwrap()),
        place(2, "default.project.json")
    );
    write(&game.join("placewright.toml"), &text);
    // With no path, it is the current folder's.
    let here = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_placewright-cli"));
        ran(command
            .arg("test")
            .args(args)
            .current_dir(&game)
            .output()
            .unwrap())
    };
    let start = here(&[]);
    assert!(start.err.contains("the game has no Lunit"), "{}", start.err);
    let second = here(&["--place", "2", "--filter", "World.waits"]);
    assert_eq!(second.code, Some(0), "{}", second.err);
    assert!(here(&["--place", "3"]).err.contains("no place 3"));
}

/// A package has no place: it is put in one with what it uses.
#[test]
fn a_package_is_tested_among_what_it_uses() {
    let package = folder("lunit-package");
    let copy = |from: &str, to: &str| {
        write(
            &package.join(to),
            &std::fs::read_to_string(fixture(from)).unwrap(),
        );
    };
    copy(
        "include/RuntimeLib.luau",
        "node_modules/roblox-ts/include/RuntimeLib.luau",
    );
    let lunit = "node_modules/@rbxts/lunit";
    copy(
        "packages/lunit/out/init.luau",
        &format!("{lunit}/out/init.luau"),
    );
    write(&package.join(lunit).join("package.json"), "{}");
    write(
        &package.join("package.json"),
        r#"{ "name": "@rbxts/summing", "main": "out/init.lua" }"#,
    );
    // A project of a package is a model, and is not what is opened.
    write(
        &package.join("default.project.json"),
        r#"{ "name": "summing", "tree": { "$path": "out" } }"#,
    );
    let missing = run(&[package.to_str().unwrap()]);
    assert_eq!(missing.code, Some(2));
    assert!(
        missing.err.contains("Compile the package first"),
        "{}",
        missing.err
    );

    write(&package.join("out/init.luau"), "return {}");
    let suite = |name: &str, run: &str| {
        format!(
            "local TS = _G[script]\n\
             local scope = script:FindFirstAncestor(\"@rbxts\")\n\
             local suite = TS.import(script, scope, \"lunit\", \"out\").suite\n\
             return suite(\"{name}\", {{ tests = {{ {{ name = \"runs\", run = function()\n\
             {run}\nend }} }} }})"
        )
    };
    write(
        &package.join("out/own.test.luau"),
        &suite("Own", "error(\"wrong\")"),
    );
    // The tests of what it uses are not its own.
    write(
        &package.join(lunit).join("out/lunits.test.luau"),
        &suite("Lunits", ""),
    );
    let (code, results) = events(&[package.to_str().unwrap()], &["result"]);
    assert_eq!((code, results.len()), (Some(1), 1));
    assert_eq!(results[0]["class"], "Own");
    assert_eq!(results[0]["at"]["line"], 5);
    let file = results[0]["at"]["file"].as_str().unwrap();
    assert!(Path::new(file).ends_with("lunit-package/out/own.test.luau"));
}
