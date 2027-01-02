// Our command, as VS Code's settings name it, and running it to its end.

import { type ChildProcess, spawn } from "node:child_process";
import * as fs from "node:fs";
import * as vscode from "vscode";

import { Lines } from "./lines";
import { find, type Program } from "./program";

export type Finder = () => Program | undefined;

const isFile = (path: string) => fs.statSync(path, { throwIfNoEntry: false })?.isFile() === true;

export const ours: Finder = () => {
    const named = vscode.workspace.getConfiguration("placewright").get<string>("command", "").trim();
    const file = find(named, { platform: process.platform, env: process.env, isFile });
    return file === undefined ? undefined : { file, args: [] };
};

/** Says that there is no command, and where to name one. */
export async function missing(): Promise<void> {
    const open = "Open Settings";
    const said = "placewright-cli was not found. Install PlaceWright, or give its whole path in the settings.";
    if ((await vscode.window.showErrorMessage(said, open)) === open) {
        await vscode.commands.executeCommand("workbench.action.openSettings", "placewright.command");
    }
}

/** Starts the command. `line` gets each line of its output, and the promise its exit code. */
export function run(
    program: Program,
    args: string[],
    folder: string,
    line: (text: string, isError: boolean) => void,
): { child: ChildProcess; ended: Promise<number> } {
    const child = spawn(program.file, [...program.args, ...args], {
        cwd: folder,
        stdio: ["ignore", "pipe", "pipe"],
        windowsHide: true,
    });
    for (const [stream, isError] of [
        [child.stdout, false],
        [child.stderr, true],
    ] as const) {
        const lines = new Lines();
        stream.on("data", (chunk: Buffer) => lines.take(chunk).forEach((text) => line(text, isError)));
        stream.on("end", () => lines.end().forEach((text) => line(text, isError)));
    }
    const ended = new Promise<number>((resolve) => {
        child.on("error", (why) => {
            line(`${program.file} cannot be started: ${why.message}`, true);
            resolve(-1);
        });
        child.on("close", (code) => resolve(code ?? -1));
    });
    return { child, ended };
}
