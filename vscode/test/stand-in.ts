// What the extension uses of VS Code, kept in memory, so that it runs with no window. It is
// loaded in the place of `vscode` by whatever is required after this.

import * as fs from "node:fs";
import Module from "node:module";
import * as path from "node:path";

type Listener<T> = (event: T) => unknown;

class Disposable {
    constructor(private readonly end: () => void = () => undefined) {}
    static from(...all: { dispose(): void }[]) {
        return new Disposable(() => all.forEach((one) => one.dispose()));
    }
    dispose() {
        this.end();
    }
}

class EventEmitter<T> {
    private readonly listeners = new Set<Listener<T>>();
    readonly event = (listener: Listener<T>) => {
        this.listeners.add(listener);
        return new Disposable(() => this.listeners.delete(listener));
    };
    fire(event: T) {
        [...this.listeners].forEach((listener) => listener(event));
    }
    dispose() {
        this.listeners.clear();
    }
}

class Uri {
    private constructor(readonly fsPath: string) {}
    static file(file: string) {
        return new Uri(path.resolve(file));
    }
}

class Position {
    constructor(
        readonly line: number,
        readonly character: number,
    ) {}
}

class Range {
    readonly start: Position;
    constructor(line: number | Position, character: number | Position) {
        this.start = typeof line === "number" ? new Position(line, character as number) : line;
    }
}

class Plain {
    [field: string]: unknown;
}

class Diagnostic extends Plain {
    constructor(
        readonly range: Range,
        readonly message: string,
        readonly severity: number,
    ) {
        super();
    }
}

class Pair extends Plain {
    constructor(
        readonly first: unknown,
        readonly second?: unknown,
        readonly third?: unknown,
    ) {
        super();
    }
}

export class Items {
    readonly all = new Map<string, Item>();
    constructor(private readonly parent?: Item) {}
    get size() {
        return this.all.size;
    }
    add(item: Item) {
        item.parent = this.parent;
        this.all.set(item.id, item);
    }
    get(id: string) {
        return this.all.get(id);
    }
    replace(items: Item[]) {
        this.all.clear();
        items.forEach((item) => this.add(item));
    }
    forEach(each: (item: Item) => void) {
        this.all.forEach(each);
    }
}

export class Item {
    readonly children: Items = new Items(this);
    parent: Item | undefined;
    range: Range | undefined;
    error: string | undefined;
    constructor(
        readonly id: string,
        readonly label: string,
        readonly uri?: Uri,
    ) {}
}

/** What was done through VS Code, and what a person is to answer and choose. */
export const seen = {
    messages: [] as string[],
    answer: undefined as string | undefined,
    contexts: new Map<string, unknown>(),
    commands: new Map<string, (...args: unknown[]) => unknown>(),
    settings: new Map<string, unknown>(),
    extensions: new Set<string>(),
    problems: new Map<string, Diagnostic[]>(),
    tasks: [] as Pair[],
    ended: 0,
    /** What was told of each test, in order. */
    run: [] as string[],
    output: [] as string[],
    failures: [] as Plain[],
    watchers: [] as { pattern: string; create: EventEmitter<Uri>; change: EventEmitter<Uri>; delete: EventEmitter<Uri> }[],
    links: undefined as unknown as { provideTerminalLinks(context: unknown): Plain[] },
    folder: "",
    taskEnds: new EventEmitter<{ execution: unknown }>(),
    saves: new EventEmitter<{ uri: Uri }>(),
    file: (file: string) => Uri.file(file),
    debuggers: new Map<string, { createDebugAdapterDescriptor(): { first: unknown } }>(),
};

const nothing = () => new Disposable();
const say = async (message: string) => {
    seen.messages.push(message);
    return seen.answer;
};

const vscode = {
    Disposable,
    EventEmitter,
    Uri,
    Position,
    Range,
    Diagnostic,
    Location: Pair,
    DiagnosticRelatedInformation: Pair,
    ProcessExecution: Pair,
    TestTag: Pair,
    TerminalLink: Pair,
    TestMessage: class extends Plain {
        constructor(readonly message: string) {
            super();
        }
    },
    Task: class extends Plain {
        constructor(
            readonly definition: unknown,
            readonly scope: unknown,
            readonly name: string,
            readonly source: string,
            readonly execution: unknown,
        ) {
            super();
        }
    },
    DiagnosticSeverity: { Error: 0, Warning: 1 },
    StatusBarAlignment: { Left: 1 },
    TaskRevealKind: { Always: 1 },
    TaskPanelKind: { Dedicated: 2 },
    TestRunProfileKind: { Run: 1 },
    ConfigurationTarget: { WorkspaceFolder: 3 },
    workspace: {
        getConfiguration: (section: string) => ({
            get: (name: string, other: unknown) => seen.settings.get(`${section}.${name}`) ?? other,
            update: async (name: string, value: unknown) => void seen.settings.set(`${section}.${name}`, value),
        }),
        createFileSystemWatcher(pattern: string) {
            const watcher = {
                pattern,
                create: new EventEmitter<Uri>(),
                change: new EventEmitter<Uri>(),
                delete: new EventEmitter<Uri>(),
            };
            seen.watchers.push(watcher);
            const { create, change } = watcher;
            return {
                onDidCreate: create.event,
                onDidChange: change.event,
                onDidDelete: watcher.delete.event,
                dispose: () => undefined,
            };
        },
        findFiles: async () => {
            const all = fs.readdirSync(seen.folder, { recursive: true, encoding: "utf8" });
            const files = all.filter((file) => path.basename(file) === "placewright.toml");
            return files.map((file) => Uri.file(path.join(seen.folder, file)));
        },
        getWorkspaceFolder: () => ({ uri: Uri.file(seen.folder), name: "game", index: 0 }),
        onDidChangeWorkspaceFolders: nothing,
        onDidChangeConfiguration: nothing,
        onDidSaveTextDocument: seen.saves.event,
        saveAll: async () => true,
    },
    window: {
        createOutputChannel: () => ({ appendLine: (line: string) => seen.messages.push(line), dispose: () => undefined }),
        createStatusBarItem: () => ({ show: () => undefined, hide: () => undefined, dispose: () => undefined }),
        showInformationMessage: say,
        showWarningMessage: say,
        showErrorMessage: say,
        showQuickPick: async (items: { label: string }[]) => items.find((item) => item.label === seen.answer),
        registerTerminalLinkProvider(provider: typeof seen.links) {
            seen.links = provider;
            return new Disposable();
        },
    },
    languages: {
        createDiagnosticCollection: () => ({
            clear: () => seen.problems.clear(),
            delete: (uri: Uri) => seen.problems.delete(uri.fsPath),
            set: (all: [Uri, Diagnostic[]][]) => all.forEach(([uri, its]) => seen.problems.set(uri.fsPath, its)),
            dispose: () => undefined,
        }),
    },
    commands: {
        registerCommand(name: string, run: () => unknown) {
            seen.commands.set(name, run);
            return new Disposable();
        },
        executeCommand: async (_: string, name: string, value: unknown) => void seen.contexts.set(name, value),
    },
    extensions: {
        getExtension: (name: string) => (seen.extensions.has(name) ? {} : undefined),
        onDidChange: nothing,
    },
    DebugAdapterInlineImplementation: Pair,
    debug: {
        registerDebugConfigurationProvider: nothing,
        registerDebugAdapterDescriptorFactory(type: string, factory: { createDebugAdapterDescriptor(): { first: unknown } }) {
            seen.debuggers.set(type, factory);
            return new Disposable();
        },
        startDebugging: async () => true,
    },
    tasks: {
        onDidEndTask: seen.taskEnds.event,
        executeTask: async (task: Pair) => {
            seen.tasks.push(task);
            return { task, terminate: () => void (seen.ended += 1) };
        },
    },
    tests: {
        createTestController: () => ({
            items: new Items(),
            createTestItem: (id: string, label: string, uri?: Uri) => new Item(id, label, uri),
            createRunProfile: nothing,
            createTestRun: () => {
                const told = (how: string) => (item: Item, message?: Plain) => {
                    seen.run.push(`${how} ${item.id.split("|").slice(1).join("|")}`);
                    if (how === "failed" || how === "errored") {
                        seen.failures.push(message ?? {});
                    }
                };
                return {
                    enqueued: () => undefined,
                    started: told("started"),
                    passed: told("passed"),
                    failed: told("failed"),
                    errored: told("errored"),
                    skipped: told("skipped"),
                    appendOutput: (text: string) => seen.output.push(text),
                    end: () => seen.run.push("end"),
                };
            },
            dispose: () => undefined,
        }),
    },
};

const loader = Module as unknown as { _load(name: string, ...rest: unknown[]): unknown };
const load = loader._load;
loader._load = (name, ...rest) => (name === "vscode" ? vscode : load.call(loader, name, ...rest));
