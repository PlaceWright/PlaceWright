// The files and lines that the game's output names, for links in the terminal. VS Code finds
// many by itself, but not those with a space in them.

import * as path from "node:path";

export interface Position {
    /** Where in the text it is. */
    start: number;
    length: number;
    file: string;
    line: number;
    column: number;
}

const ENDING = /\.(?:luau|lua|tsx?|jsonc?|toml):(\d+)(?::(\d+))?/g;

/** How many words before an ending may be part of a file's path. */
const MOST_WORDS = 40;

/**
 * @param folder the one that the paths are from
 * @param isFile whether a file is there: what is none is no link
 */
export function positions(text: string, folder: string, isFile: (path: string) => boolean): Position[] {
    const found: Position[] = [];
    let from = 0;
    for (const match of text.matchAll(ENDING)) {
        const end = match.index + match[0].indexOf(":");
        // The longest path that is there: any word before it may be part of it.
        const starts = [from];
        for (let at = from; at < end; at += 1) {
            if (/[\s("'`]/.test(text[at])) {
                starts.push(at + 1);
            }
        }
        const kept = starts.length > MOST_WORDS ? starts.slice(-MOST_WORDS) : starts;
        const start = kept.find((start) => start < end && isFile(path.resolve(folder, text.slice(start, end))));
        if (start === undefined) {
            continue;
        }
        const length = match.index + match[0].length - start;
        found.push({
            start,
            length,
            file: path.resolve(folder, text.slice(start, end)),
            line: Number(match[1]),
            column: Number(match[2] ?? 1),
        });
        from = start + length;
    }
    return found;
}
