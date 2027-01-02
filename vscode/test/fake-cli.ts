// Stands in for `placewright-cli`: it says what the test wrote in `answers.json` for the
// command, and notes what it was asked in `asked.txt`. Both are in the game's folder.

import * as fs from "node:fs";

const [command, ...args] = process.argv.slice(2);
fs.appendFileSync("asked.txt", `${[command, ...args].join(" ")}\n`);
const answers = JSON.parse(fs.readFileSync("answers.json", "utf8")) as Record<string, { says: unknown[]; code: number }>;
const { says, code } = answers[args.includes("--list") ? "list" : command];
for (const line of says) {
    console.log(JSON.stringify(line));
}
process.exitCode = code;
