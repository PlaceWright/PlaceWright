// The whole extension, with what it uses of VS Code standing in, and a stand-in for the
// command and for the game's end of the link.

import { type Item, type Items, seen } from "./stand-in";

import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as net from "node:net";
import * as os from "node:os";
import * as path from "node:path";
import { after, test } from "node:test";

import type * as vscode from "vscode";

import { activate } from "../src/extension";

const folder = fs.mkdtempSync(path.join(os.tmpdir(), "placewright-vscode-"));
const toml = path.join(folder, "placewright.toml");
const source = path.join(folder, "src", "sums.test.ts");
seen.folder = folder;
fs.mkdirSync(path.join(folder, "src"));
fs.writeFileSync(
    toml,
    '[[places]]\nid = 1\nfile = "a"\nstart = true\n[[places]]\nid = 2\nfile = "b"\n',
);
fs.writeFileSync(source, "class Sums {\n  adds() {}\n  takes() {}\n  each() {}\n}\n");

const of = { module: "M", class: "Sums" };
const plan = (method: string, rows: string[] = []) => ({
    event: "plan", ...of, method, label: method, tags: ["quick"], rows, file: "/o.luau", source,
});
const result = (method: string, status: string, more: object = {}) => ({
    event: "result", ...of, method, row: null, status, ms: 2, message: null, at: null, output: [], ...more,
});
fs.writeFileSync(
    path.join(folder, "answers.json"),
    JSON.stringify({
        sourcemap: { says: [], code: 0 },
        list: { says: [plan("adds"), plan("takes"), plan("each", ["1", "2"])], code: 0 },
        test: {
            says: [
                { event: "start", ...of, method: "adds", row: null },
                result("adds", "passed", { output: [{ level: "warn", text: "a\nb" }] }),
                result("takes", "failed", { message: "no", at: { script: "M", line: 7, file: "/o.luau", source } }),
                result("each", "passed", { row: 0 }),
                result("each", "skipped", { row: 1 }),
            ],
            code: 1,
        },
    }),
);

const memory = new Map<string, unknown>();
const context = {
    subscriptions: [] as { dispose(): void }[],
    workspaceState: { get: (key: string) => memory.get(key), update: async (key: string, value: unknown) => void memory.set(key, value) },
};
const program = () => ({ file: process.execPath, args: [path.join(__dirname, "fake-cli.js")] });
const started = activate(context as unknown as vscode.ExtensionContext, program);

after(() => {
    context.subscriptions.forEach((one) => one.dispose());
    fs.rmSync(folder, { recursive: true });
});

const asked = () => {
    const file = path.join(folder, "asked.txt");
    return fs.existsSync(file) ? fs.readFileSync(file, "utf8").trim().split("\n") : [];
};

async function until(is: () => unknown): Promise<void> {
    const began = Date.now();
    while (!is()) {
        assert.ok(Date.now() - began < 30_000, `not within its time: ${is}`);
        await new Promise((resolve) => setTimeout(resolve, 5));
    }
}

test("tests are listed at their lines and told as they end", async () => {
    const { tests } = await started;
    await tests.list();
    const [sums] = [...(tests.controller.items as unknown as Items).all.values()];
    assert.equal(sums.label, "Sums");
    assert.equal(sums.range?.start.line, 0);
    const [adds, takes, each] = [...sums.children.all.values()];
    assert.equal(takes.range?.start.line, 2);
    assert.equal(each.children.size, 2);

    const never = { isCancellationRequested: false, onCancellationRequested: () => ({ dispose: () => undefined }) };
    const run = async (include?: Item[]) => {
        seen.run.length = 0;
        const request = { include } as unknown as vscode.TestRunRequest;
        await tests.run(request, never as unknown as vscode.CancellationToken);
        return seen.run;
    };
    const all = ["started Sums|adds", "passed Sums|adds", "failed Sums|takes", "passed Sums|each|0", "skipped Sums|each|1", "end"];
    assert.deepEqual(await run(), all);
    assert.ok(seen.output.includes("warning: a\r\nb\r\n"));
    // Its own line is of the Luau, which is said, and it is shown in the TypeScript.
    assert.equal(seen.failures[0].message, "no\nat /o.luau:7");
    assert.deepEqual((seen.failures[0].location as { second: unknown }).second, takes.range);
    assert.equal(asked().at(-1), `test ${toml} --json`);

    // A row is run with its method, and what was not asked for is not told of.
    const [row] = each.children.all.values();
    assert.deepEqual(await run([adds, row]), ["started Sums|adds", "passed Sums|adds", "passed Sums|each|0", "skipped Sums|each|1", "end"]);
    assert.equal(asked().at(-1), `test ${toml} --json --test Sums.adds --test Sums.each`);
});

test("the place that is chosen is the one that is played and tested", async () => {
    const { projects } = await started;
    seen.answer = "b";
    await seen.commands.get("placewright.choosePlace")?.();
    assert.deepEqual(projects.arguments(), [toml, "--place", "2"]);
    seen.answer = "a";
    await projects.choose();
    assert.deepEqual(projects.arguments(), [toml]);
});

test("the source map is kept only once the person has said so", async () => {
    const { map } = await started;
    const maps = () => asked().filter((line) => line.startsWith("sourcemap")).length;
    const all = seen.watchers.find((watcher) => watcher.pattern === "**/*");
    const settle = () => new Promise((resolve) => setTimeout(resolve, 400));
    all?.create.fire(seen.file(path.join(folder, "src", "new.luau")));
    await settle();
    assert.equal(maps(), 0, "the language server is not installed");

    seen.extensions.add("JohnnyMorganz.luau-lsp");
    seen.answer = "Yes";
    all?.create.fire(seen.file(path.join(folder, "src", "new.luau")));
    await until(() => maps() === 1);
    assert.equal(seen.settings.get("luau-lsp.sourcemap.autogenerate"), false);
    assert.equal(seen.settings.get("placewright.sourceMap"), "on");
    const file = path.join(folder, "sourcemap.json");
    assert.equal(asked().at(-1), `sourcemap ${toml} --include-non-scripts --output ${file}`);
    await until(() => !(map as unknown as { running: boolean }).running);

    // Neither the map itself nor the text of a script is a reason to write it again.
    all?.change.fire(seen.file(file));
    all?.change.fire(seen.file(path.join(folder, "src", "new.luau")));
    await settle();
    assert.equal(maps(), 1);
    all?.change.fire(seen.file(path.join(folder, "default.project.json")));
    await until(() => maps() === 2);
});

test("a game is played in a terminal, and followed, started again and stopped over the link", async () => {
    const command = (name: string) => seen.commands.get(`placewright.${name}`)?.();
    const isPlaying = () => seen.contexts.get("placewright.playing");
    assert.equal(isPlaying(), false);
    await command("play");
    assert.equal(seen.tasks.length, 1);
    const execution = seen.tasks[0].execution as { first: string; second: string[] };
    assert.deepEqual(execution.second.slice(1), ["dev", toml]);
    assert.equal(isPlaying(), true);
    // While it asks something there it is not started twice.
    await command("play");
    assert.equal(seen.tasks.length, 1);

    const secret = "ab".repeat(32);
    const heard: string[] = [];
    const games: net.Socket[] = [];
    const server = net.createServer((socket) => {
        games.push(socket);
        socket.on("data", (text) => heard.push(...text.toString().trim().split("\n")));
        socket.on("error", () => undefined);
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address() as net.AddressInfo;
    const link = path.join(folder, ".placewright", "link.json");
    fs.mkdirSync(path.dirname(link));
    // One that came with the folder and is none of ours leads nowhere.
    fs.writeFileSync(link, JSON.stringify({ version: 2, port, secret: "FLUSHALL" }));
    await new Promise((resolve) => setTimeout(resolve, 700));
    assert.equal(games.length, 0);
    fs.writeFileSync(link, JSON.stringify({ version: 2, port, secret }));
    await until(() => heard.length === 1);
    assert.equal(heard[0], secret);

    const main = path.join(folder, "src", "main.ts");
    const problem = { severity: "error", file: main, line: 3, message: "no", compiled: { file: "/o.luau", line: 9 } };
    games[0].write(`{"event":"hello"}\n${JSON.stringify({ event: "state", game: "playing", problems: [problem] })}\n`);
    await until(() => seen.problems.size === 1);
    const [shown] = seen.problems.get(main) ?? [];
    assert.equal(shown.range.start.line, 2);
    assert.equal(shown.message, "no");

    await command("restart");
    await command("stop");
    await until(() => heard.length === 3);
    assert.deepEqual(heard.slice(1), ['{"do":"restart"}', '{"do":"stop"}']);
    // Ended, what was wrong is still shown, until the file is saved.
    fs.rmSync(link);
    games[0].destroy();
    server.close();
    const { player } = await started;
    await until(() => (player as unknown as { state: unknown }).state === undefined);
    seen.taskEnds.fire({ execution: (player as unknown as { task: unknown }).task });
    assert.equal(isPlaying(), false);
    assert.equal(seen.ended, 0);
    assert.equal(seen.problems.size, 1);
    seen.saves.fire({ uri: seen.file(main) });
    assert.equal(seen.problems.size, 0);
});

/** What VS Code asks of the debugger, and is told. */
function session() {
    const adapter = seen.debuggers.get("placewright")?.createDebugAdapterDescriptor().first as vscode.DebugAdapter;
    type Told = { type: string; event?: string; request_seq?: number; success?: boolean; message?: string; body: any };
    const told: Told[] = [];
    adapter.onDidSendMessage((message) => told.push(message as unknown as Told));
    let seq = 0;
    const ask = async (command: string, args: object = {}) => {
        const request_seq = ++seq;
        adapter.handleMessage({ seq: request_seq, type: "request", command, arguments: args } as vscode.DebugProtocolMessage);
        await until(() => told.some((it) => it.request_seq === request_seq));
        return told.find((it) => it.request_seq === request_seq) as Told;
    };
    const event = async (name: string, is: (body: any) => boolean = () => true) => {
        const found = () => told.findIndex((it) => it.event === name && is(it.body));
        await until(() => found() >= 0);
        return told.splice(found(), 1)[0].body;
    };
    return { adapter, ask, event };
}

test("a script stops at a line that is set, is looked at, stepped and let go on", async () => {
    const { player } = await started;
    const link = path.join(folder, ".placewright", "link.json");
    const secret = "cd".repeat(32);
    const heard: any[] = [];
    const games: net.Socket[] = [];
    const server = net.createServer((socket) => {
        games.push(socket);
        let rest = "";
        socket.on("data", (text) => {
            const lines = (rest + text.toString()).split("\n");
            rest = lines.pop() ?? "";
            for (const line of lines) {
                if (line !== secret) {
                    heard.push(JSON.parse(line));
                    continue;
                }
                socket.write(`{"event":"hello"}\n{"event":"state","game":"waiting","problems":[]}\n`);
            }
        });
        socket.on("error", () => undefined);
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address() as net.AddressInfo;
    const main = path.join(folder, "src", "Main.server.luau");

    const { adapter, ask, event } = session();
    await ask("initialize");
    await event("initialized");
    assert.equal((await ask("attach")).success, false, "no game is played");
    const tasks = seen.tasks.length;
    assert.ok((await ask("launch")).success);
    const execution = seen.tasks[tasks].execution as { second: string[] };
    assert.deepEqual(execution.second.slice(1), ["dev", toml, "--wait-for-debugger"]);
    const set = await ask("setBreakpoints", { source: { path: main }, breakpoints: [{ line: 3, condition: "n > 1" }] });
    const [{ id, verified }] = set.body.breakpoints;
    assert.equal(verified, false);
    await ask("configurationDone");
    fs.writeFileSync(link, JSON.stringify({ version: 2, port, secret }));
    const said = async (what: string) => {
        await until(() => heard.some((it) => it.do === what));
        return heard.splice(heard.findIndex((it) => it.do === what), 1)[0];
    };
    await said("debug");
    assert.deepEqual((await said("breakpoints")).breakpoints, [{ file: main, id, line: 3, condition: "n > 1" }]);
    const debugs = await new Promise<net.Socket>((resolve) => {
        // The extension follows the game by a connection of its own besides.
        const look = () => (games.length === 2 ? resolve(games[0]) : setTimeout(look, 5));
        look();
    });
    const tell = (what: object) => games.forEach((it) => it.write(`${JSON.stringify(what)}\n`));
    assert.ok(debugs);

    tell({ event: "debugging" });
    tell({ event: "side", side: 4, name: "Server" });
    await event("thread");
    assert.deepEqual((await ask("threads")).body.threads, [{ id: 4, name: "Server" }]);
    tell({ event: "line", id, line: 4 });
    assert.deepEqual((await event("breakpoint")).breakpoint, { id, verified: true, line: 4 });
    tell({ event: "line", id, problem: "no code" });
    assert.equal((await event("breakpoint")).breakpoint.message, "no code");

    const frames = [{ name: "go", script: "S.Main", line: 4, file: main }, { name: "", script: "S.Model.Main", line: 9 }];
    tell({ event: "stopped", side: 4, why: "breakpoint", frames, words: null });
    const stopped = await event("stopped");
    assert.deepEqual([stopped.reason, stopped.threadId, stopped.allThreadsStopped], ["breakpoint", 4, true]);
    const stack = (await ask("stackTrace", { threadId: 4 })).body.stackFrames;
    assert.deepEqual([stack[0].name, stack[0].line, stack[0].source.path], ["go", 4, main]);
    assert.deepEqual([stack[1].name, stack[1].source.path], ["S.Model.Main", undefined]);

    const answered = async (command: string, args: object, answer: object) => {
        const response = ask(command, args);
        const { number, what, side } = await said("ask");
        assert.equal(side, 4);
        tell({ event: "answer", side, number, ...answer });
        return { what, response: await response };
    };
    const scopes = await answered("scopes", { frameId: stack[0].id }, { locals: 1, upvalues: 2 });
    assert.deepEqual(scopes.what, { frame: 0 });
    const [{ name, variablesReference }] = scopes.response.body.scopes;
    assert.equal(name, "Locals");
    const values = [{ name: "n", value: "2", type: "number", inside: 0 }, { name: "t", value: "{…}", type: "table", inside: 3 }];
    const locals = await answered("variables", { variablesReference }, { values });
    assert.deepEqual(locals.what, { inside: 1 });
    const [n, t] = locals.response.body.variables;
    assert.deepEqual(n, { name: "n", value: "2", type: "number", variablesReference: 0 });
    assert.notEqual(t.variablesReference, 0);
    const evaluated = await answered("evaluate", { expression: "n + 1", frameId: stack[0].id }, { value: { value: "3", type: "number", inside: 0 } });
    assert.equal(evaluated.response.body.result, "3");
    const failed = await answered("evaluate", { expression: "x.y", frameId: stack[0].id, context: "hover" }, { problem: "nil" });
    assert.equal(failed.response.message, "nil");
    // Under the mouse nothing of the game's is called.
    assert.equal((await ask("evaluate", { expression: "die()", frameId: stack[0].id, context: "hover" })).success, false);

    for (const [command, how] of [["next", "over"], ["stepIn", "into"], ["stepOut", "out"], ["continue", "on"]]) {
        await ask(command, { threadId: 4 });
        assert.deepEqual(await said("go"), { do: "go", side: 4, how });
        assert.equal((await event("continued")).allThreadsContinued, true);
    }
    assert.equal((await ask("scopes", { frameId: stack[0].id })).success, false);
    // Started again, the sides of the run before go.
    await ask("restart");
    await said("restart");
    tell({ event: "gone", side: 4 });
    assert.equal((await event("thread", (body) => body.reason === "exited")).threadId, 4);

    fs.rmSync(link);
    games.forEach((it) => it.destroy());
    await event("terminated");
    adapter.dispose();
    server.close();
    await until(() => !player.isFollowed);
    seen.taskEnds.fire({ execution: (player as unknown as { task: unknown }).task });
});

test("the terminal's files are links, and only in the game's own terminal", async () => {
    await started;
    const links = (name: string) =>
        seen.links.provideTerminalLinks({ line: "error: src/sums.test.ts:2: no", terminal: { name } });
    assert.equal(links("PlaceWright")[0].file, source);
    assert.equal(links("bash").length, 0);
});
