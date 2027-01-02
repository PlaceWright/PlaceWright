// The game's Lunit tests in VS Code's test view, by `placewright-cli test --json`.

import * as fs from "node:fs";
import * as vscode from "vscode";

import { type Finder, missing, run } from "./command";
import { eventOf, lineOf, type Place, type Planned, type Result } from "./plan";
import type { Projects } from "./projects";

/** How long nothing more may change before the tests are listed again. */
const QUIET = 500;

/** A command line may not be longer on Windows, so with more tests than this all are run. */
const LONGEST = 20_000;

const TESTS = "**/*.{test,spec}.{luau,lua,ts,tsx}";

const idOf = (test: { module: string; class: string; method: string }) =>
    `${test.module}|${test.class}|${test.method}`;

export class Tests implements vscode.Disposable {
    readonly controller = vscode.tests.createTestController("placewright", "PlaceWright");
    private readonly used: vscode.Disposable[];
    /** What each method's item is, for running it by name. */
    private readonly methods = new Map<string, { item: vscode.TestItem; test: Planned }>();
    private waits: NodeJS.Timeout | undefined;
    /** Nothing is listed until the test view is looked at. */
    private isShown = false;
    private listing: AbortController | undefined;

    constructor(
        private readonly projects: Projects,
        private readonly program: Finder,
        private readonly output: vscode.OutputChannel,
    ) {
        const { controller } = this;
        controller.resolveHandler = async (item) => {
            if (item === undefined) {
                this.isShown = true;
                await this.list();
            }
        };
        controller.refreshHandler = async () => {
            this.isShown = true;
            await this.list(true);
        };
        const profile = controller.createRunProfile(
            "Run",
            vscode.TestRunProfileKind.Run,
            (request, token) => this.run(request, token),
            true,
        );
        const watcher = vscode.workspace.createFileSystemWatcher(TESTS);
        const soon = () => this.soon();
        this.used = [
            controller,
            profile,
            watcher,
            watcher.onDidCreate(soon),
            watcher.onDidChange(soon),
            watcher.onDidDelete(soon),
            projects.onChange(soon),
        ];
    }

    dispose(): void {
        clearTimeout(this.waits);
        this.listing?.abort();
        vscode.Disposable.from(...this.used).dispose();
    }

    private soon(): void {
        clearTimeout(this.waits);
        if (this.isShown) {
            this.waits = setTimeout(() => void this.list(), QUIET);
        }
    }

    /** Finds the tests, in the place of those that were known. */
    async list(byHand = false): Promise<void> {
        this.listing?.abort();
        const listing = new AbortController();
        this.listing = listing;
        const project = this.projects.current;
        const program = this.program();
        if (project === undefined || program === undefined) {
            this.controller.items.replace([]);
            this.methods.clear();
            return byHand && project !== undefined ? missing() : undefined;
        }
        const found: Planned[] = [];
        const troubles: vscode.TestItem[] = [];
        const said: string[] = [];
        const args = ["test", ...this.projects.arguments(), "--json", "--list"];
        const { child, ended } = run(program, args, project.folder, (line, isError) => {
            const event = isError ? undefined : eventOf(line);
            if (event?.event === "plan") {
                found.push(event.test);
            } else if (event?.event === "trouble") {
                const { what, message, file } = event.trouble;
                const uri = file === undefined ? undefined : vscode.Uri.file(file);
                const item = this.controller.createTestItem(`trouble|${what}`, what, uri);
                item.error = message;
                troubles.push(item);
            } else if (isError) {
                said.push(line);
            }
        });
        listing.signal.addEventListener("abort", () => child.kill());
        const code = await ended;
        if (listing.signal.aborted) {
            return;
        }
        if (found.length === 0 && code !== 0) {
            // Most games have none, which is no fault to be shown to who did not ask.
            this.output.appendLine(`No tests were found:\n${said.join("\n")}`);
            if (byHand) {
                void vscode.window.showWarningMessage(`No tests were found. ${said.at(-1) ?? ""}`);
            }
        }
        this.controller.items.replace([...this.classes(found), ...troubles]);
    }

    private classes(found: Planned[]): vscode.TestItem[] {
        const classes = new Map<string, vscode.TestItem>();
        const texts = new Map<string, string>();
        const at = (file: string | undefined, name: string, method?: string) => {
            if (file === undefined) {
                return undefined;
            }
            if (!texts.has(file)) {
                const isThere = fs.existsSync(file);
                texts.set(file, isThere ? fs.readFileSync(file, "utf8") : "");
            }
            const line = lineOf(texts.get(file) ?? "", name, method);
            return line === undefined ? undefined : new vscode.Range(line, 0, line, 0);
        };
        this.methods.clear();
        for (const test of found) {
            const file = test.source ?? test.file;
            const uri = file === undefined ? undefined : vscode.Uri.file(file);
            const id = `${test.module}|${test.class}`;
            let holder = classes.get(id);
            if (holder === undefined) {
                holder = this.controller.createTestItem(id, test.class, uri);
                holder.range = at(file, test.class);
                classes.set(id, holder);
            }
            const item = this.controller.createTestItem(idOf(test), test.label, uri);
            item.range = at(file, test.class, test.method);
            item.tags = test.tags.map((tag) => new vscode.TestTag(tag));
            test.rows.forEach((label, row) => {
                const one = this.controller.createTestItem(`${item.id}|${row}`, label, uri);
                one.range = item.range;
                // As they are written, and not by their names.
                one.sortText = `${row}`.padStart(6, "0");
                item.children.add(one);
            });
            holder.children.add(item);
            this.methods.set(item.id, { item, test });
        }
        return [...classes.values()];
    }

    /** The methods that are asked for, by their ids. A row is run with its whole method. */
    private chosen(request: vscode.TestRunRequest): Set<string> {
        const chosen = new Set<string>();
        const excluded = new Set(request.exclude?.map((item) => item.id));
        const add = (item: vscode.TestItem): void => {
            if (excluded.has(item.id)) {
                return;
            }
            if (this.methods.has(item.id)) {
                chosen.add(item.id);
            } else if (item.parent !== undefined && this.methods.has(item.parent.id)) {
                chosen.add(item.parent.id);
            } else {
                item.children.forEach(add);
            }
        };
        if (request.include) {
            request.include.forEach(add);
        } else {
            this.controller.items.forEach(add);
        }
        return chosen;
    }

    async run(request: vscode.TestRunRequest, token: vscode.CancellationToken): Promise<void> {
        const project = this.projects.current;
        const program = this.program();
        if (project === undefined || program === undefined) {
            return missing();
        }
        await vscode.workspace.saveAll(false);
        if (this.methods.size === 0) {
            await this.list();
        }
        const left = this.chosen(request);
        const shown = this.controller.createTestRun(request);
        const print = (text: string, item?: vscode.TestItem) =>
            shown.appendOutput(`${text.replace(/\r?\n/g, "\r\n")}\r\n`, undefined, item);
        for (const id of left) {
            const item = this.methods.get(id)?.item;
            if (item) {
                shown.enqueued(item);
            }
        }
        const names = [...left].flatMap((id) => {
            const test = this.methods.get(id)?.test;
            return test ? ["--test", `${test.class}.${test.method}`] : [];
        });
        const isAll = left.size === this.methods.size || names.join(" ").length > LONGEST;
        const args = ["test", ...this.projects.arguments(), "--json", ...(isAll ? [] : names)];
        const asked = new Set(left);
        const itemOf = (test: { module: string; class: string; method: string; row?: number }) => {
            const id = idOf(test);
            const item = asked.has(id) ? this.methods.get(id)?.item : undefined;
            const row = test.row === undefined ? undefined : item?.children.get(`${id}|${test.row}`);
            return row ?? item;
        };
        if (left.size > 0) {
            const { child, ended } = run(program, args, project.folder, (line, isError) => {
                const event = isError ? undefined : eventOf(line);
                if (event?.event === "start") {
                    const item = itemOf(event);
                    if (item) {
                        shown.started(item);
                    }
                } else if (event?.event === "result") {
                    left.delete(idOf(event.result));
                    const item = itemOf(event.result);
                    if (item) {
                        event.result.output.forEach((text) => print(text, item));
                        finish(shown, item, event.result);
                    }
                } else if (event?.event === "trouble") {
                    const { what, message, at, output } = event.trouble;
                    print(`${what}\n${message}${placeWords(at)}`);
                    output.forEach((text) => print(text));
                } else if (isError) {
                    print(line);
                }
            });
            const stops = token.onCancellationRequested(() => child.kill());
            await ended;
            stops.dispose();
        }
        for (const id of left) {
            const item = this.methods.get(id)?.item;
            if (item === undefined) {
                continue;
            }
            if (token.isCancellationRequested) {
                shown.skipped(item);
            } else {
                shown.errored(item, new vscode.TestMessage("It was not run. The output of this run says why."));
            }
        }
        shown.end();
    }
}

function placeWords(at: Place | undefined): string {
    return at ? `\nat ${at.file ?? at.script}:${at.line}` : "";
}

function finish(shown: vscode.TestRun, item: vscode.TestItem, result: Result): void {
    if (result.status === "passed") {
        shown.passed(item, result.ms);
        return;
    }
    if (result.status === "skipped") {
        shown.skipped(item);
        return;
    }
    const { at } = result;
    const message = new vscode.TestMessage(`${result.message ?? "It failed."}${placeWords(at)}`);
    // The line is of the Luau. In TypeScript it is shown at the test, with the Luau's in words.
    if (at?.source !== undefined && item.uri && item.range) {
        message.location = new vscode.Location(item.uri, item.range);
    } else if (at?.file !== undefined) {
        message.location = new vscode.Location(vscode.Uri.file(at.file), new vscode.Position(at.line - 1, 0));
    } else if (item.uri && item.range) {
        message.location = new vscode.Location(item.uri, item.range);
    }
    shown.failed(item, message, result.ms);
}
