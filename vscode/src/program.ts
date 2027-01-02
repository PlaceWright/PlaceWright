// Where `placewright-cli` is.

import * as path from "node:path";

/** A program to start, and what is before our own arguments to it. */
export interface Program {
    file: string;
    args: string[];
}

export interface Machine {
    platform: NodeJS.Platform;
    env: NodeJS.ProcessEnv;
    isFile(path: string): boolean;
}

/**
 * The command that is named in the settings, or the one on the `PATH`, or the one that our
 * installer put on Windows, which a `PATH` read before the installation does not have.
 *
 * It is always a whole path. Started by its name alone, Windows would look in the folder of
 * the game first, and so run a program that came with somebody's game.
 */
export function find(named: string, machine: Machine): string | undefined {
    const { platform, env, isFile } = machine;
    const of = platform === "win32" ? path.win32 : path.posix;
    if (named !== "") {
        return of.isAbsolute(named) && isFile(named) ? named : undefined;
    }
    const name = platform === "win32" ? "placewright-cli.exe" : "placewright-cli";
    const variable = Object.keys(env).find((key) => key.toUpperCase() === "PATH");
    const folders = (variable ? (env[variable] ?? "") : "").split(of.delimiter);
    if (platform === "win32" && env.LOCALAPPDATA) {
        folders.push(of.join(env.LOCALAPPDATA, "Programs", "PlaceWright"));
    }
    return folders
        .filter((folder) => of.isAbsolute(folder))
        .map((folder) => of.join(folder, name))
        .find(isFile);
}
