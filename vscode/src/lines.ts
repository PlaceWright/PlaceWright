// What a program writes, a line at a time.

import { StringDecoder } from "node:string_decoder";

export class Lines {
    private readonly decoder = new StringDecoder("utf8");
    private rest = "";

    /** Takes what came, and gives the lines that are whole now. */
    take(chunk: Buffer): string[] {
        const lines = (this.rest + this.decoder.write(chunk)).split("\n");
        this.rest = lines.pop() ?? "";
        return lines.map((line) => line.replace(/\r$/, ""));
    }

    /** The last line, if nothing ended it. */
    end(): string[] {
        const last = this.rest + this.decoder.end();
        this.rest = "";
        return last === "" ? [] : [last];
    }
}

/** The object that a line of JSON is, or nothing. */
export function object(line: string): Record<string, unknown> | undefined {
    try {
        const value: unknown = JSON.parse(line);
        return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : undefined;
    } catch {
        return undefined;
    }
}
