// Keeps `sourcemap.json` up to date for the Luau language server, by `placewright-cli
// sourcemap`, which runs again when a file comes, goes or could change the tree.

import * as path from "node:path";
import * as vscode from "vscode";

import { type Finder, missing, run } from "./command";
import type { Projects } from "./projects";

const SERVER = "JohnnyMorganz.luau-lsp";

/** How long nothing more may change before the map is written. */
const QUIET = 300;

/** What the tree is made by beside scripts, whose text is no matter of the map's. */
const MAKES_TREE = /\.(?:jsonc?|rbxmx?|rbxlx?|toml)$/;

const NEVER = /[\\/](?:\.git|\.placewright|\.vscode|node_modules)[\\/]|[\\/]sourcemap\.json$/;

export class SourceMap implements vscode.Disposable {
    private readonly used: vscode.Disposable[];
    private waits: NodeJS.Timeout | undefined;
    private running = false;
    private again = false;
    private asked = false;

    constructor(
        private readonly projects: Projects,
        private readonly program: Finder,
        private readonly output: vscode.OutputChannel,
    ) {
        const watcher = vscode.workspace.createFileSystemWatcher("**/*");
        const changed = ({ fsPath }: vscode.Uri) => {
            if (!NEVER.test(fsPath)) {
                this.soon();
            }
        };
        this.used = [
            watcher,
            watcher.onDidCreate(changed),
            watcher.onDidDelete(changed),
            watcher.onDidChange((uri) => MAKES_TREE.test(uri.fsPath) && changed(uri)),
            projects.onChange(() => this.soon()),
            vscode.extensions.onDidChange(() => this.soon()),
            vscode.workspace.onDidChangeConfiguration((change) => {
                if (change.affectsConfiguration("placewright.sourceMap")) {
                    this.soon();
                }
            }),
            vscode.commands.registerCommand("placewright.writeSourceMap", () => this.write(true)),
        ];
        this.soon();
    }

    dispose(): void {
        clearTimeout(this.waits);
        vscode.Disposable.from(...this.used).dispose();
    }

    private soon(): void {
        clearTimeout(this.waits);
        this.waits = setTimeout(async () => {
            if (await this.isWanted()) {
                await this.write(false);
            }
        }, QUIET);
    }

    /** Whether the map is ours to keep, asking once where nobody has said. */
    private async isWanted(): Promise<boolean> {
        const folder = this.projects.current?.workspace.uri;
        if (folder === undefined) {
            return false;
        }
        const ours = vscode.workspace.getConfiguration("placewright", folder);
        const says = ours.get<string>("sourceMap", "ask");
        if (says !== "ask") {
            return says === "on";
        }
        // Without the language server nobody would read it.
        if (this.asked || vscode.extensions.getExtension(SERVER) === undefined) {
            return false;
        }
        this.asked = true;
        const [yes, no] = ["Yes", "No, Leave It to Rojo"];
        const answer = await vscode.window.showInformationMessage(
            "Keep sourcemap.json up to date, so that the Luau language server completes what is in this game's tree? " +
                "It then stops running Rojo for that here. Both are kept in this folder's settings.",
            yes,
            no,
        );
        if (answer === undefined) {
            return false;
        }
        const here = vscode.ConfigurationTarget.WorkspaceFolder;
        if (answer === yes) {
            // Or two programs would write one file.
            const its = vscode.workspace.getConfiguration("luau-lsp", folder);
            await its.update("sourcemap.autogenerate", false, here);
        }
        await ours.update("sourceMap", answer === yes ? "on" : "off", here);
        return answer === yes;
    }

    /** Writes the map now, or once more after the one that is being written. */
    async write(byHand: boolean): Promise<void> {
        if (this.running) {
            this.again = true;
            return;
        }
        const project = this.projects.current;
        const program = this.program();
        if (project === undefined || program === undefined) {
            return byHand && project !== undefined ? missing() : undefined;
        }
        this.running = true;
        try {
            // The language server looks for it at the top of what is open.
            const file = path.join(project.workspace.uri.fsPath, "sourcemap.json");
            const args = ["sourcemap", ...this.projects.arguments(), "--include-non-scripts", "--output", file];
            const said: string[] = [];
            const code = await run(program, args, project.folder, (line) => said.push(line)).ended;
            if (code !== 0) {
                this.output.appendLine(`The source map was not written:\n${said.join("\n")}`);
                if (byHand) {
                    void vscode.window.showErrorMessage(`The source map was not written. ${said[0] ?? ""}`);
                }
            } else if (byHand) {
                void vscode.window.showInformationMessage(`Wrote ${file}`);
            }
        } finally {
            this.running = false;
            if (this.again) {
                this.again = false;
                this.soon();
            }
        }
    }
}
