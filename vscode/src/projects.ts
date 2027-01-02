// The games in the folders that are open, and which of them, and which of its places, is
// worked on.

import * as fs from "node:fs";
import * as path from "node:path";
import * as vscode from "vscode";

import { places } from "./places";

const FILE = "placewright.toml";

/** Folders that are never looked in for a game. */
const ELSEWHERE = "**/{node_modules,.placewright,.git,target}/**";

const PLACE = "placewright.place:";

export interface Project {
    /** Its `placewright.toml`. */
    file: string;
    folder: string;
    workspace: vscode.WorkspaceFolder;
}

export class Projects implements vscode.Disposable {
    current: Project | undefined;
    private readonly changes = new vscode.EventEmitter<void>();
    /** Another game or another place is worked on from now on. */
    readonly onChange = this.changes.event;
    private readonly watcher = vscode.workspace.createFileSystemWatcher(`**/${FILE}`, false, true, false);
    private readonly used: vscode.Disposable[];

    constructor(private readonly memory: vscode.Memento) {
        const look = () => void this.look();
        this.used = [
            this.watcher,
            this.changes,
            this.watcher.onDidCreate(look),
            this.watcher.onDidDelete(look),
            vscode.workspace.onDidChangeWorkspaceFolders(look),
        ];
    }

    dispose(): void {
        vscode.Disposable.from(...this.used).dispose();
    }

    async look(): Promise<void> {
        const files = await vscode.workspace.findFiles(`**/${FILE}`, ELSEWHERE, 50);
        // The one least deep: a game's own is above those of games kept in it, as examples.
        const depth = (file: vscode.Uri) => file.fsPath.split(path.sep).length;
        files.sort((a, b) => depth(a) - depth(b) || a.fsPath.localeCompare(b.fsPath));
        const found = files.flatMap((file): Project[] => {
            const workspace = vscode.workspace.getWorkspaceFolder(file);
            return workspace ? [{ file: file.fsPath, folder: path.dirname(file.fsPath), workspace }] : [];
        });
        const current = found.find((it) => it.file === this.current?.file) ?? found[0];
        if (current?.file !== this.current?.file) {
            this.current = current;
            void vscode.commands.executeCommand("setContext", "placewright.project", current !== undefined);
            this.changes.fire();
        }
    }

    /** The id of the place that was chosen, or nothing for the one a player starts in. */
    get place(): number | undefined {
        const chosen = this.current && this.memory.get<number>(PLACE + this.current.file);
        return this.places().some((place) => place.id === chosen) ? chosen : undefined;
    }

    /** What `placewright-cli` is given to work on it. */
    arguments(): string[] {
        const place = this.place;
        return this.current ? [this.current.file, ...(place === undefined ? [] : ["--place", `${place}`])] : [];
    }

    places() {
        try {
            return this.current ? places(fs.readFileSync(this.current.file, "utf8")) : [];
        } catch {
            return [];
        }
    }

    async choose(): Promise<void> {
        const project = this.current;
        if (project === undefined) {
            return;
        }
        const items = this.places().map((place) => ({
            label: place.file,
            description: `${place.id}${place.start ? ", where players start" : ""}`,
            id: place.start ? undefined : place.id,
        }));
        if (items.length < 2) {
            void vscode.window.showInformationMessage("This game has one place.");
            return;
        }
        const placeHolder = "The place to play, to test and to complete scripts by";
        const chosen = await vscode.window.showQuickPick(items, { placeHolder });
        if (chosen) {
            await this.memory.update(PLACE + project.file, chosen.id);
            this.changes.fire();
        }
    }
}
