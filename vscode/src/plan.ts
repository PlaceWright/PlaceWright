// What `placewright-cli test --json` writes, and what is made of it for the test view.

import { object } from "./lines";

/** A test, all its rows together. */
export interface Planned {
    class: string;
    method: string;
    label: string;
    tags: string[];
    rows: string[];
    module: string;
    /** The Luau, and the TypeScript it was compiled from. */
    file?: string;
    source?: string;
}

export interface Place {
    script: string;
    line: number;
    file?: string;
    source?: string;
}

export interface Result {
    module: string;
    class: string;
    method: string;
    row?: number;
    status: "passed" | "failed" | "skipped";
    ms: number;
    message?: string;
    at?: Place;
    output: string[];
}

/** A module that did not load, or a hook that did not end. */
export interface Trouble {
    what: string;
    message: string;
    file?: string;
    at?: Place;
    output: string[];
}

export type Event =
    | { event: "plan"; test: Planned }
    | { event: "start"; module: string; class: string; method: string; row?: number }
    | { event: "result"; result: Result }
    | { event: "trouble"; trouble: Trouble };

const text = (value: unknown) => (typeof value === "string" ? value : undefined);
const number = (value: unknown) => (typeof value === "number" ? value : undefined);
const list = (value: unknown) => (Array.isArray(value) ? (value as unknown[]) : []);

function placeOf(value: unknown): Place | undefined {
    const at = (value ?? {}) as Record<string, unknown>;
    const [script, line] = [text(at.script), number(at.line)];
    return script !== undefined && line !== undefined
        ? { script, line, file: text(at.file), source: text(at.source) }
        : undefined;
}

function outputOf(value: unknown): string[] {
    return list(value).map((line) => {
        const { level, text } = line as { level?: string; text?: string };
        const mark = level === "warn" ? "warning: " : level === "error" ? "error: " : "";
        return `${mark}${text ?? ""}`;
    });
}

export function eventOf(line: string): Event | undefined {
    const said = object(line);
    if (said === undefined) {
        return undefined;
    }
    const test = {
        module: text(said.module) ?? "",
        class: text(said.class) ?? "",
        method: text(said.method) ?? "",
        row: number(said.row),
    };
    const more = { message: text(said.message), at: placeOf(said.at), output: outputOf(said.output) };
    switch (said.event) {
        case "plan":
            return {
                event: "plan",
                test: {
                    ...test,
                    label: text(said.label) ?? test.method,
                    tags: list(said.tags).flatMap((tag) => text(tag) ?? []),
                    rows: list(said.rows).flatMap((row) => text(row) ?? []),
                    file: text(said.file),
                    source: text(said.source),
                },
            };
        case "start":
            return { event: "start", ...test };
        case "result": {
            const status = said.status === "passed" || said.status === "skipped" ? said.status : "failed";
            return { event: "result", result: { ...test, ...more, status, ms: number(said.ms) ?? 0 } };
        }
        case "load-failed":
        case "stuck": {
            const what =
                said.event === "stuck"
                    ? `A hook that runs after ${text(said.after) ?? "a test"} did not end`
                    : `${test.module} did not load, so its tests are missing`;
            const file = text(said.source) ?? text(said.file);
            return { event: "trouble", trouble: { ...more, what, file, message: more.message ?? "" } };
        }
        default:
            return undefined;
    }
}

const plain = (name: string) => name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The line, from 0, that a method of a test class is written on, or that the class is without
 * a method. Of TypeScript or Luau: the first place after the class's name where the method's
 * is before a bracket.
 */
export function lineOf(source: string, className: string, method?: string): number | undefined {
    const name = plain(className);
    const start = new RegExp(`\\bclass\\s+${name}\\b`).exec(source) ?? new RegExp(`\\b${name}\\b`).exec(source);
    if (start === null) {
        return undefined;
    }
    let at = start.index;
    if (method !== undefined) {
        // A call of it, as `this.adds(`, is not where it is written.
        const written = new RegExp(`(?:^|[\\s:])(${plain(method)})\\s*(?:<[^>]*>)?\\(`, "m");
        const found = written.exec(source.slice(at));
        if (found === null) {
            return undefined;
        }
        at += found.index + found[0].indexOf(found[1]);
    }
    return source.slice(0, at).split("\n").length - 1;
}
