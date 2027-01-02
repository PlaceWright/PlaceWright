// The parts that know nothing of VS Code.

import assert from "node:assert/strict";
import * as path from "node:path";
import { test } from "node:test";

import { Lines } from "../src/lines";
import { stateOf } from "../src/link";
import { places } from "../src/places";
import { eventOf, lineOf } from "../src/plan";
import { positions } from "../src/positions";
import { find } from "../src/program";

test("the command is found by its whole path, and never in the folder it is started in", () => {
    const on = (platform: NodeJS.Platform, env: NodeJS.ProcessEnv, files: string[]) => ({
        platform,
        env,
        isFile: (file: string) => files.includes(file),
    });
    const installed = "C:\\Local\\Programs\\PlaceWright\\placewright-cli.exe";
    const env = { Path: ".;;tools;C:\\bin", LOCALAPPDATA: "C:\\Local" };
    const near = [".\\placewright-cli.exe", "placewright-cli.exe", "tools\\placewright-cli.exe"];
    assert.equal(find("", on("win32", env, near)), undefined);
    assert.equal(find("", on("win32", env, [...near, installed])), installed);
    const first = "C:\\bin\\placewright-cli.exe";
    assert.equal(find("", on("win32", env, [installed, first])), first);
    assert.equal(find(installed, on("win32", env, [installed, first])), installed);
    // One that is named and is not there is not looked for elsewhere.
    assert.equal(find("C:\\gone.exe", on("win32", env, [first])), undefined);
    assert.equal(find("placewright-cli.exe", on("win32", env, near)), undefined);
    const linux = on("linux", { PATH: "bin:/usr/bin" }, ["bin/placewright-cli", "/usr/bin/placewright-cli"]);
    assert.equal(find("", linux), "/usr/bin/placewright-cli");
});

test("a line is whole though it comes in pieces, and a letter in two", () => {
    const lines = new Lines();
    const bytes = Buffer.from("é one\r\ntwo\nthr");
    assert.deepEqual(lines.take(bytes.subarray(0, 1)), []);
    assert.deepEqual(lines.take(bytes.subarray(1)), ["é one", "two"]);
    assert.deepEqual(lines.end(), ["thr"]);
    assert.deepEqual(lines.end(), []);
});

test("the places of a game are read from its file", () => {
    const text = `[game]
name = "A"
id = 5
[[places]] # the first
id = 1_001
file = "places/lobby" # here
start = true
[[places]]
file = 'places/arena/default.project.json'
id = 1002
[[places]]
file = "no-id.rbxl"
[[products]]
id = 9
file = "x"
`;
    assert.deepEqual(places(text), [
        { id: 1001, file: "places/lobby", start: true },
        { id: 1002, file: "places/arena/default.project.json", start: false },
    ]);
});

test("files with their lines are found in what the game says", () => {
    const folder = path.resolve("/g");
    const there = ["src/a b.ts", "out/a b.luau", "src/Main.server.luau"].map((file) => path.join(folder, file));
    const found = (text: string) =>
        positions(text, folder, (file) => there.includes(file)).map((at) => [
            text.slice(at.start, at.start + at.length),
            path.relative(folder, at.file).replaceAll("\\", "/"),
            at.line,
            at.column,
        ]);
    assert.deepEqual(found("error: src/a b.ts:6 (out/a b.luau:10): no: 4"), [
        ["src/a b.ts:6", "src/a b.ts", 6, 1],
        ["out/a b.luau:10", "out/a b.luau", 10, 1],
    ]);
    assert.deepEqual(found("\tsrc/Main.server.luau:3 function go, src/gone.luau:3"), [
        ["src/Main.server.luau:3", "src/Main.server.luau", 3, 1],
    ]);
    assert.deepEqual(found("src/a b.ts:16:7 - error TS2322"), [["src/a b.ts:16:7", "src/a b.ts", 16, 7]]);
    assert.deepEqual(found(`${"a ".repeat(5000)}12:30:05 x.luau:1`), []);
});

test("what comes over the link is taken only as far as it is understood", () => {
    assert.equal(stateOf("{"), undefined);
    assert.equal(stateOf('{"event":"hello"}'), undefined);
    const state = stateOf('{"event":"state","game":"playing","problems":[{"file":"/a","message":"m","line":null},{},null]}');
    assert.equal(state?.game, "playing");
    assert.equal(state?.problems.length, 1);
    assert.equal(state?.problems[0].line, undefined);
    assert.equal(state?.problems[0].severity, "error");
});

test("a test is found where it is written", () => {
    const typescript = `import { Sums } from "./sums";
class Other { adds() {} }
@Tag("x")
export class Sums {
    private helps() { this.adds(); }
    @Test
    public async adds<T>(a: T) {}
    @Test({ timeout: 1 }) takes(): void {}
}`;
    assert.equal(lineOf(typescript, "Sums"), 3);
    assert.equal(lineOf(typescript, "Sums", "adds"), 6);
    assert.equal(lineOf(typescript, "Sums", "takes"), 7);
    assert.equal(lineOf(typescript, "Sums", "gone"), undefined);
    assert.equal(lineOf("local Sums = {}\nfunction Sums:adds()\nend", "Sums", "adds"), 1);
});

test("a line that is no event of a test run is passed over", () => {
    for (const line of ["", "hello", "[]", '{"event":"done"}', "3"]) {
        assert.equal(eventOf(line), undefined);
    }
});
