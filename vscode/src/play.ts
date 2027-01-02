// Playing the game: `placewright-cli dev` in a terminal, started again and stopped over the
// link, and what is wrong with it in the Problems list.

import * as path from "node:path";
import * as vscode from "vscode";

import { type Finder, missing } from "./command";
import type { Game } from "./debug";
import { Link, type Problem, type State } from "./link";
import { positions } from "./positions";
import type { Projects } from "./projects";
import { existsSync } from "node:fs";

const NAME = "PlaceWright";

/** How long a game that was asked to stop may take before its terminal is ended. */
const CLOSES_IN = 8000;

export class Player implements vscode.Disposable, Game {
    private link: Link | undefined;
    private state: State | undefined;
    private task: vscode.TaskExecution | undefined;
    private readonly problems = vscode.languages.createDiagnosticCollection("placewright");
    private readonly items: vscode.StatusBarItem[];
    private readonly used: vscode.Disposable[];
    private readonly ends = new vscode.EventEmitter<void>();
    readonly onEnd = this.ends.event;

    constructor(
        private readonly projects: Projects,
        private readonly program: Finder,
    ) {
        const item = (command: string, text: string, tooltip: string, priority: number) => {
            const item = vscode.window.createStatusBarItem(command, vscode.StatusBarAlignment.Left, priority);
            [item.command, item.text, item.tooltip, item.name] = [command, text, tooltip, `${NAME}: ${tooltip}`];
            return item;
        };
        this.items = [
            item("placewright.play", "$(play) Play", "Play the game", 3),
            item("placewright.restart", "$(debug-restart) Restart", "Start the game again", 2),
            item("placewright.stop", "$(debug-stop) Stop", "Stop the game", 1),
        ];
        this.used = [
            this.problems,
            this.ends,
            ...this.items,
            projects.onChange(() => this.follow()),
            vscode.commands.registerCommand("placewright.play", () => this.play()),
            vscode.commands.registerCommand("placewright.restart", () => this.play()),
            vscode.commands.registerCommand("placewright.stop", () => this.stop()),
            vscode.tasks.onDidEndTask(({ execution }) => {
                if (execution === this.task) {
                    this.task = undefined;
                    this.show();
                    this.ends.fire();
                }
            }),
            // With no game running nobody looks again, and what is saved may be put right.
            vscode.workspace.onDidSaveTextDocument(({ uri }) => {
                if (this.state === undefined) {
                    this.problems.delete(uri);
                }
            }),
            vscode.window.registerTerminalLinkProvider({
                provideTerminalLinks: ({ line, terminal }) => this.links(line, terminal),
                handleTerminalLink: (link: FileLink) => open(link),
            }),
        ];
        this.follow();
    }

    dispose(): void {
        this.link?.dispose();
        vscode.Disposable.from(...this.used).dispose();
    }

    get linked(): string | undefined {
        const folder = this.projects.current?.folder;
        return folder === undefined ? undefined : path.join(folder, ".placewright", "link.json");
    }

    get isFollowed(): boolean {
        return this.state !== undefined;
    }

    private get isPlaying(): boolean {
        return this.task !== undefined || this.state !== undefined;
    }

    /** Follows the game of the project that is worked on, which may run already. */
    private follow(): void {
        this.link?.dispose();
        this.state = undefined;
        const { linked } = this;
        this.link = linked === undefined ? undefined : new Link(linked, (state) => this.heard(state));
        this.problems.clear();
        this.show();
    }

    private heard(state: State | undefined): void {
        this.state = state;
        // Once it has ended, what was wrong with it is still to be read.
        if (state !== undefined) {
            this.problems.clear();
            this.problems.set(byFile(state.problems));
        }
        this.show();
    }

    private show(): void {
        const [play, restart, stop] = this.items;
        const shown = (item: vscode.StatusBarItem, is: boolean) => (is ? item.show() : item.hide());
        const has = this.projects.current !== undefined;
        shown(play, has && !this.isPlaying);
        shown(restart, has && this.isPlaying);
        shown(stop, has && this.isPlaying);
        void vscode.commands.executeCommand("setContext", "placewright.playing", has && this.isPlaying);
    }

    /** Plays the game, or starts the one that runs again. */
    async play(): Promise<void> {
        if (this.projects.current === undefined) {
            return;
        }
        await vscode.workspace.saveAll(false);
        if (this.state !== undefined) {
            this.link?.ask("restart");
            return;
        }
        await this.start([]);
    }

    async debugged(): Promise<boolean> {
        await vscode.workspace.saveAll(false);
        return this.start(["--wait-for-debugger"]);
    }

    /** Whether the game runs, or is on its way. */
    private async start(more: string[]): Promise<boolean> {
        const project = this.projects.current;
        if (project === undefined) {
            return false;
        }
        if (this.task !== undefined) {
            // It is on its way, or asks something in its terminal.
            return true;
        }
        const program = this.program();
        if (program === undefined) {
            void missing();
            return false;
        }
        // With its own terminal, `dev` asks there whether the folder's compiler is trusted.
        const args = [...program.args, "dev", ...this.projects.arguments(), ...more];
        const execution = new vscode.ProcessExecution(program.file, args, { cwd: project.folder });
        // The terminal is called what the task is, and is known by that for its links.
        const task = new vscode.Task({ type: "placewright" }, project.workspace, NAME, NAME, execution, []);
        task.presentationOptions = {
            reveal: vscode.TaskRevealKind.Always,
            panel: vscode.TaskPanelKind.Dedicated,
            clear: true,
            echo: false,
            showReuseMessage: false,
        };
        this.task = await vscode.tasks.executeTask(task);
        this.show();
        return true;
    }

    async stop(): Promise<void> {
        const task = this.task;
        // Asked, the game saves and closes as by its window's button.
        if (this.state === undefined || !this.link?.ask("stop")) {
            task?.terminate();
            return;
        }
        if (task !== undefined) {
            setTimeout(() => {
                if (this.task === task) {
                    task.terminate();
                }
            }, CLOSES_IN).unref();
        }
    }

    private links(line: string, terminal: vscode.Terminal): FileLink[] {
        const folder = this.projects.current?.folder;
        if (folder === undefined || !terminal.name.includes(NAME)) {
            return [];
        }
        return positions(line, folder, existsSync).map(
            (at) => new FileLink(at.start, at.length, at.file, at.line, at.column),
        );
    }
}

class FileLink extends vscode.TerminalLink {
    constructor(
        start: number,
        length: number,
        readonly file: string,
        readonly line: number,
        readonly column: number,
    ) {
        super(start, length, "Open the file at this line");
    }
}

async function open({ file, line, column }: FileLink): Promise<void> {
    const at = new vscode.Position(Math.max(0, line - 1), Math.max(0, column - 1));
    await vscode.window.showTextDocument(vscode.Uri.file(file), { selection: new vscode.Range(at, at) });
}

/** The whole of a line, or the first where a problem is the whole file's. */
function range(line: number | undefined, column: number | undefined): vscode.Range {
    const at = Math.max(0, (line ?? 1) - 1);
    return new vscode.Range(at, Math.max(0, (column ?? 1) - 1), at, Number.MAX_SAFE_INTEGER);
}

export function byFile(problems: Problem[]): [vscode.Uri, vscode.Diagnostic[]][] {
    const files = new Map<string, vscode.Diagnostic[]>();
    for (const problem of problems) {
        const severity =
            problem.severity === "warning" ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Error;
        const shown = new vscode.Diagnostic(range(problem.line, problem.column), problem.message, severity);
        shown.source = NAME;
        const { compiled } = problem;
        if (compiled) {
            const place = new vscode.Location(vscode.Uri.file(compiled.file), range(compiled.line, undefined));
            shown.relatedInformation = [new vscode.DiagnosticRelatedInformation(place, "The compiled Luau")];
        }
        files.set(problem.file, [...(files.get(problem.file) ?? []), shown]);
    }
    return [...files].map(([file, shown]) => [vscode.Uri.file(file), shown]);
}
