// Breakpoints: what VS Code asks of a debugger, in its debug adapter protocol, done over the
// link to the game. What is said there is in crates/cli/src/dev/debug.rs.
//
// A thread, as VS Code has them, is a side of the game: the scripts of a server or a player.

import * as path from "node:path";
import * as vscode from "vscode";

import { Link, type Said } from "./link";

const TYPE = "placewright";

/** The game that is debugged, as the one who plays it has it. */
export interface Game {
    /** Where its link is said to be. Undefined with no project open. */
    readonly linked: string | undefined;
    /** Whether it can be spoken to. */
    readonly isFollowed: boolean;
    /** Plays it. It starts once it is said where scripts stop. False if that cannot be done. */
    debugged(): Promise<boolean>;
    stop(): unknown;
    /** When its terminal ends. */
    readonly onEnd: vscode.Event<void>;
}

/** A message of the protocol, whichever way it goes. */
interface Message {
    seq?: number;
    type?: string;
    command?: string;
    arguments?: Record<string, unknown>;
}

interface Point {
    id: number;
    line: number;
    condition?: string;
}

interface Frame {
    name: string;
    script: string;
    line: number;
    file?: string;
}

type Values = Record<string, unknown>;

const text = (value: unknown) => (typeof value === "string" ? value : "");
const list = (value: unknown) => (Array.isArray(value) ? (value as Values[]) : []);

/** What the mouse is over is looked at only where that runs no code of the game's. */
const IS_PATH = /^[A-Za-z_]\w*(\.[A-Za-z_]\w*)*$/;

export class Adapter implements vscode.DebugAdapter {
    private readonly sends = new vscode.EventEmitter<vscode.DebugProtocolMessage>();
    readonly onDidSendMessage = this.sends.event;
    private seq = 0;
    private link: Link | undefined;
    private readonly ends: vscode.Disposable;
    private isOurs = false;
    /** Whether all the lines that are set have been said, and whether the game hears them. */
    private configured = false;
    private connected = false;
    private ended = false;
    private last = 0;
    private readonly points = new Map<string, Point[]>();
    private readonly sides = new Map<number, string>();
    private readonly stopped = new Map<number, Frame[]>();
    /** Functions and values by the numbers VS Code has for them, until the game goes on. */
    private readonly frames = new Map<number, { side: number; frame: number }>();
    private readonly values = new Map<number, { side: number; inside: number }>();
    private readonly asked = new Map<number, { side: number; take: (answer: Values) => void }>();

    constructor(private readonly game: Game) {
        this.ends = game.onEnd(() => this.end());
    }

    dispose(): void {
        // With nobody there who stops it, the game goes on.
        this.link?.dispose();
        this.link = undefined;
        this.ends.dispose();
        this.sends.dispose();
    }

    handleMessage(message: vscode.DebugProtocolMessage): void {
        const request = message as Message;
        if (request.type !== "request") {
            return;
        }
        const answer = (more: object) =>
            this.send({ type: "response", request_seq: request.seq, command: request.command, ...more });
        this.answer(request.command ?? "", request.arguments ?? {}).then(
            (body) => {
                answer({ success: true, body });
                if (request.command === "initialize") {
                    this.event("initialized");
                }
            },
            (why: Error) => answer({ success: false, message: why.message }),
        );
    }

    private send(message: object): void {
        this.sends.fire({ seq: ++this.seq, ...message } as vscode.DebugProtocolMessage);
    }

    private event(event: string, body: object = {}): void {
        this.send({ type: "event", event, body });
    }

    private async answer(command: string, args: Values): Promise<object | undefined> {
        const side = args.threadId as number;
        switch (command) {
            case "initialize":
                return {
                    supportsConfigurationDoneRequest: true,
                    supportsConditionalBreakpoints: true,
                    supportsEvaluateForHovers: true,
                    supportsRestartRequest: true,
                    supportTerminateDebuggee: true,
                };
            case "launch":
                if (!this.game.isFollowed) {
                    this.isOurs = true;
                    if (!(await this.game.debugged())) {
                        this.end();
                        throw new Error("The game cannot be played.");
                    }
                }
                return this.connect();
            case "attach":
                if (!this.game.isFollowed) {
                    throw new Error("No game of this project is played. Start it with Play, or with a launch.");
                }
                return this.connect();
            case "setBreakpoints":
                return this.set(args);
            case "configurationDone":
                this.configured = true;
                this.tellPoints();
                return undefined;
            case "threads":
                return { threads: [...this.sides].map(([id, name]) => ({ id, name })) };
            case "stackTrace":
                return this.stack(side, args);
            case "scopes": {
                const { side, frame } = this.frame(args.frameId);
                const answer = await this.ask(side, { frame });
                const scope = (name: string, inside: unknown) => ({
                    name,
                    variablesReference: this.keep(side, inside),
                    expensive: false,
                });
                return { scopes: [scope("Locals", answer.locals), scope("Upvalues", answer.upvalues)] };
            }
            case "variables": {
                const of = this.values.get(args.variablesReference as number);
                if (of === undefined) {
                    return { variables: [] };
                }
                const answer = await this.ask(of.side, { inside: of.inside });
                return { variables: list(answer.values).map((value) => this.shown(of.side, value)) };
            }
            case "evaluate": {
                const expression = text(args.expression).trim();
                if (args.context === "hover" && !IS_PATH.test(expression)) {
                    throw new Error("Only a name is looked at under the mouse.");
                }
                const { side, frame } = this.frame(args.frameId);
                const answer = await this.ask(side, { expression, frame });
                const { value, ...more } = this.shown(side, (answer.value ?? {}) as Values);
                return { result: value, type: more.type, variablesReference: more.variablesReference };
            }
            case "continue":
                return this.go(side, "on");
            case "next":
                return this.go(side, "over");
            case "stepIn":
                return this.go(side, "into");
            case "stepOut":
                return this.go(side, "out");
            case "pause":
                this.link?.say({ do: "pause", side });
                return undefined;
            case "restart":
                this.link?.ask("restart");
                return undefined;
            case "disconnect": {
                const stops = args.terminateDebuggee ?? this.isOurs;
                this.link?.dispose();
                this.link = undefined;
                if (stops && !args.restart) {
                    void this.game.stop();
                }
                return undefined;
            }
            default:
                throw new Error(`PlaceWright does not do ${command}.`);
        }
    }

    // The link.

    private connect(): undefined {
        const { linked } = this.game;
        if (linked === undefined) {
            throw new Error("No PlaceWright project is open.");
        }
        // One of its own, so that its end is the end of the debugging.
        this.link = new Link(linked, (state) => {
            if (state === undefined) {
                if (this.connected) {
                    this.end();
                }
            } else if (!this.connected) {
                this.connected = true;
                this.link?.say({ do: "debug" });
                this.tellPoints();
            }
        }, { said: (said) => this.hear(said) });
    }

    private end(): void {
        if (!this.ended) {
            this.ended = true;
            this.asked.forEach(({ take }) => take({ problem: "The game has ended." }));
            this.event("terminated");
        }
    }

    private hear(said: Said): void {
        const side = said.side as number;
        switch (said.event) {
            case "debugging":
                if (said.problem) {
                    this.event("output", { category: "stderr", output: `${text(said.problem)}\n` });
                    this.end();
                }
                break;
            case "side":
                this.sides.set(side, text(said.name));
                this.event("thread", { reason: "started", threadId: side });
                break;
            case "gone":
                this.sides.delete(side);
                this.stopped.delete(side);
                this.asked.forEach((it) => it.side === side && it.take({ problem: "The game has ended." }));
                this.event("thread", { reason: "exited", threadId: side });
                break;
            case "line": {
                const { id, line } = said;
                const message = text(said.problem);
                const more = typeof line === "number" ? { verified: true, line } : { verified: false, message };
                this.event("breakpoint", { reason: "changed", breakpoint: { id, ...more } });
                break;
            }
            case "stopped": {
                this.stopped.set(side, list(said.frames) as unknown as Frame[]);
                const words = text(said.words);
                const more = words ? { text: words, description: `The condition fails: ${words}` } : {};
                const why = { reason: said.why, threadId: side, allThreadsStopped: true };
                this.event("stopped", { ...why, ...more });
                break;
            }
            case "going":
                // By somebody else than who asked here.
                if (this.stopped.delete(side)) {
                    this.event("continued", { threadId: side, allThreadsContinued: this.stopped.size === 0 });
                }
                break;
            case "answer":
                this.asked.get(said.number as number)?.take(said);
                break;
        }
    }

    private ask(side: number, what: object): Promise<Values> {
        const number = ++this.last;
        return new Promise((resolve, reject) => {
            const take = (answer: Values) => {
                this.asked.delete(number);
                if (answer.problem) {
                    reject(new Error(text(answer.problem)));
                } else {
                    resolve(answer);
                }
            };
            this.asked.set(number, { side, take });
            if (!this.link?.say({ do: "ask", side, number, what })) {
                take({ problem: "The game has ended." });
            }
        });
    }

    // The lines.

    private set(args: Values): object {
        const file = text((args.source as Values | undefined)?.path);
        const before = this.points.get(file) ?? [];
        const points = list(args.breakpoints).map((it): Point => {
            const [line, condition] = [it.line as number, text(it.condition).trim() || undefined];
            // One that stays keeps its number, as what is told of it may be on its way.
            const same = before.find((point) => point.line === line && point.condition === condition);
            return same ?? { id: ++this.last, line, condition };
        });
        this.points.set(file, points);
        this.tellPoints();
        const message = "The game has not loaded a script from this file yet";
        return { breakpoints: points.map(({ id, line }) => ({ id, line, verified: false, message })) };
    }

    private tellPoints(): void {
        if (this.configured && this.connected) {
            const all = [...this.points].flatMap(([file, points]) => points.map((point) => ({ file, ...point })));
            this.link?.say({ do: "breakpoints", breakpoints: all });
        }
    }

    // What is stopped.

    private go(side: number, how: string): object {
        this.link?.say({ do: "go", side, how });
        // All that stands still goes on, and no number of what it held is good any more.
        this.stopped.clear();
        this.frames.clear();
        this.values.clear();
        this.event("continued", { threadId: side, allThreadsContinued: true });
        return { allThreadsContinued: true };
    }

    private stack(side: number, args: Values): object {
        const all = this.stopped.get(side) ?? [];
        const start = (args.startFrame as number | undefined) ?? 0;
        const count = (args.levels as number | undefined) || all.length;
        const shown = all.slice(start, start + count).map((frame, at) => {
            const id = ++this.last;
            this.frames.set(id, { side, frame: start + at });
            const source = frame.file
                ? { name: path.basename(frame.file), path: frame.file }
                : { name: frame.script, presentationHint: "deemphasize" };
            return { id, name: frame.name || frame.script, source, line: frame.line, column: 1 };
        });
        return { stackFrames: shown, totalFrames: all.length };
    }

    private frame(id: unknown): { side: number; frame: number } {
        const frame = this.frames.get(id as number);
        if (frame === undefined) {
            throw new Error("No script is stopped there.");
        }
        return frame;
    }

    private keep(side: number, inside: unknown): number {
        if (typeof inside !== "number" || inside === 0) {
            return 0;
        }
        const number = ++this.last;
        this.values.set(number, { side, inside });
        return number;
    }

    private shown(side: number, value: Values) {
        return {
            name: text(value.name),
            value: text(value.value),
            type: text(value.type),
            variablesReference: this.keep(side, value.inside),
        };
    }
}

export const LAUNCH = { type: TYPE, request: "launch", name: "Play and Debug" };

/** Makes VS Code's Run and Debug play the game, or join the one that is played. */
export function debugging(game: Game): vscode.Disposable {
    return vscode.Disposable.from(
        vscode.debug.registerDebugConfigurationProvider(TYPE, {
            provideDebugConfigurations: () => [LAUNCH],
            resolveDebugConfiguration: (_, asked) => {
                if (game.linked === undefined) {
                    void vscode.window.showErrorMessage("There is no placewright.toml in the folder that is open.");
                    return undefined;
                }
                // With no launch.json it is asked for with nothing in it.
                return asked.type ? asked : LAUNCH;
            },
        }),
        vscode.debug.registerDebugAdapterDescriptorFactory(TYPE, {
            createDebugAdapterDescriptor: () => new vscode.DebugAdapterInlineImplementation(new Adapter(game)),
        }),
        vscode.commands.registerCommand("placewright.debug", () => vscode.debug.startDebugging(undefined, LAUNCH)),
    );
}
