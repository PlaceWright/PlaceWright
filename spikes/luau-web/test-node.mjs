// Runs the same module under Node, with the same shim, for quick checks.
import { readFile } from "node:fs/promises";
import { register } from "node:module";
register("data:text/javascript," + encodeURIComponent(`
  export function resolve(s, c, n) {
    if (s === "wasi_snapshot_preview1") return { url: new URL("./wasi-shim.js", "${import.meta.url}").href, shortCircuit: true };
    return n(s, c);
  }`));
const { default: init, run_luau, init_runtime } = await import("./pkg/luau_web.js");
const { bind } = await import("./wasi-shim.js");
const wasm = await init({ module_or_path: await readFile(new URL("./pkg/luau_web_bg.wasm", import.meta.url)) });
bind(wasm.memory);
init_runtime();
console.log("init ok");
for (const src of process.argv.slice(2)) console.log("---\n" + run_luau(src));
