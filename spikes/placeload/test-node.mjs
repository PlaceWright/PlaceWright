// Runs the wasm build under Node: node test-node.mjs <place file>...
// Needs pkg/placeload_bg.wasm from wasm-bindgen (see build-wasm.sh). The crates
// draw random referents through getrandom, so the module imports
// crypto.getRandomValues; the two imports are supplied by hand here.
import { readFileSync } from "node:fs";

const module = new WebAssembly.Module(readFileSync(new URL("./pkg/placeload_bg.wasm", import.meta.url)));
console.log("imports:", WebAssembly.Module.imports(module).map((i) => i.name).join(", "));
let wasm;
const imports = {};
for (const i of WebAssembly.Module.imports(module)) {
  const fn = i.name.includes("getRandomValues")
    ? (ptr, len) => { crypto.getRandomValues(new Uint8Array(wasm.memory.buffer, ptr >>> 0, len)); }
    : i.name === "__wbindgen_init_externref_table"
      ? () => {}
      : () => { throw new Error(`unexpected import called: ${i.name}`); };
  (imports[i.module] ??= {})[i.name] = fn;
}
wasm = new WebAssembly.Instance(module, imports).exports;
wasm.__wbindgen_start?.();
for (const file of process.argv.slice(2)) {
  const bytes = readFileSync(file);
  const ptr = wasm.placeload_alloc(bytes.length);
  new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
  const t = performance.now();
  const n = wasm.placeload_count(ptr, bytes.length, file.endsWith(".rbxlx") ? 1 : 0);
  console.log(`${file}: ${n} instances, ${(performance.now() - t).toFixed(1)} ms`);
}
