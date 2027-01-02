// PlaceWright in VS Code. The work is done by `placewright-cli`, which this starts and shows.
//
// VS Code starts no extension that says so in its package.json, as this one does, in a folder
// that the person has not said they trust. Whether a game's own compiler is run is asked
// besides, by `placewright-cli dev` in its terminal.

import * as vscode from "vscode";

import { type Finder, ours } from "./command";
import { debugging } from "./debug";
import { Player } from "./play";
import { Projects } from "./projects";
import { SourceMap } from "./source-map";
import { Tests } from "./tests";

export async function activate(context: vscode.ExtensionContext, program: Finder = ours) {
    const output = vscode.window.createOutputChannel("PlaceWright");
    const projects = new Projects(context.workspaceState);
    await projects.look();
    const player = new Player(projects, program);
    const tests = new Tests(projects, program, output);
    const map = new SourceMap(projects, program, output);
    context.subscriptions.push(
        output,
        projects,
        player,
        tests,
        map,
        debugging(player),
        vscode.commands.registerCommand("placewright.choosePlace", () => projects.choose()),
    );
    return { projects, player, tests, map };
}

export function deactivate(): void {
    // All is let go of by the context.
}
