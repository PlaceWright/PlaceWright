// The link to the game that `placewright-cli dev` plays, whoever started it. What is said
// over it is in crates/cli/src/dev/link.rs.

import * as fs from "node:fs";
import * as net from "node:net";

import { Lines, object } from "./lines";

/** What is said over the link is of this version. */
const VERSION = 2;

/** How often the link's file is looked at, in milliseconds. */
const LOOK = 300;

export interface Problem {
    severity: "error" | "warning";
    file: string;
    line?: number;
    column?: number;
    message: string;
    /** The Luau that `file`, a TypeScript file, was compiled to. */
    compiled?: { file: string; line: number };
}

export interface State {
    game: "playing" | "waiting";
    problems: Problem[];
}

/** What is said of scripts that stop, to who asked for that. */
export type Said = Record<string, unknown>;

interface More {
    /** Told all that is no state. */
    said?: (said: Said) => void;
    interval?: number;
}

export class Link {
    private socket: net.Socket | undefined;
    /** The secret of the run that is connected to. */
    private secret = "";
    private readonly look = () => this.connect();

    /**
     * @param file `.placewright/link.json` of a game
     * @param heard told how the game is at each change, and nothing once there is none
     */
    constructor(
        private readonly file: string,
        private readonly heard: (state: State | undefined) => void,
        private readonly more: More = {},
    ) {
        const interval = more.interval ?? LOOK;
        // By its time and not by the system's news of changes: the folder may not be there.
        fs.watchFile(file, { interval, persistent: false }, this.look);
        this.connect();
    }

    /** Whether it was said. */
    ask(what: "restart" | "stop"): boolean {
        return this.say({ do: what });
    }

    /** Whether it was said. */
    say(what: object): boolean {
        return this.socket?.write(`${JSON.stringify(what)}\n`) !== undefined;
    }

    dispose(): void {
        fs.unwatchFile(this.file, this.look);
        this.leave();
    }

    private leave(): void {
        const socket = this.socket;
        this.socket = undefined;
        this.secret = "";
        socket?.destroy();
    }

    private connect(): void {
        const at = read(this.file);
        if (at === undefined || at.secret === this.secret) {
            return;
        }
        this.leave();
        const socket = net.connect(at.port, "127.0.0.1");
        this.socket = socket;
        this.secret = at.secret;
        const lines = new Lines();
        // It waits for the connection, and is before anything that is asked for.
        socket.write(`${at.secret}\n`);
        socket.on("data", (chunk) => {
            for (const line of lines.take(chunk)) {
                if (this.socket !== socket) {
                    return;
                }
                const state = stateOf(line);
                if (state !== undefined) {
                    this.heard(state);
                } else {
                    this.more.said?.(object(line) ?? {});
                }
            }
        });
        // A file that a game left behind, which was stopped at once, leads nowhere.
        socket.on("error", () => undefined);
        socket.on("close", () => {
            if (this.socket === socket) {
                this.leave();
                this.heard(undefined);
            }
        });
    }
}

/** The file came with the folder, perhaps from somebody else, so it is not believed blindly. */
function read(file: string): { port: number; secret: string } | undefined {
    let text: string;
    try {
        text = fs.readFileSync(file, "utf8");
    } catch {
        return undefined;
    }
    const { version, port, secret } = object(text) ?? {};
    const isPort = Number.isInteger(port) && (port as number) > 0 && (port as number) < 65536;
    if (version !== VERSION || !isPort || typeof secret !== "string" || !/^[0-9a-f]{64}$/.test(secret)) {
        return undefined;
    }
    return { port: port as number, secret };
}

const number = (value: unknown) => (typeof value === "number" ? value : undefined);

export function stateOf(line: string): State | undefined {
    const said = object(line);
    if (said?.event !== "state") {
        return undefined;
    }
    const all = Array.isArray(said.problems) ? (said.problems as Record<string, unknown>[]) : [];
    const problems = all.flatMap((it): Problem[] => {
        if (typeof it?.file !== "string" || typeof it.message !== "string") {
            return [];
        }
        const compiled = it.compiled as Problem["compiled"] | null | undefined;
        return [
            {
                severity: it.severity === "warning" ? "warning" : "error",
                file: it.file,
                line: number(it.line),
                column: number(it.column),
                message: it.message,
                compiled: compiled ?? undefined,
            },
        ];
    });
    return { game: said.game === "playing" ? "playing" : "waiting", problems };
}
