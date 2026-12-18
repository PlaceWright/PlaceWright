# Spikes

Throwaway code for M2. Results are in `.claude/docs/spikes.md`. Nothing here is the real workspace.

| Folder | Run |
|---|---|
| `triangle` | `cargo run` for the window. `wasm-pack build --target web --dev`, then `node ../serve.mjs . 8080` and open the page, for the browser. `bash build-with-luau.sh` and open `with-luau.html` for Luau in the same module. |
| `luau-web` | `bash build.sh`, run `wasm-bindgen --target web --out-dir pkg` on the output, then `node ../serve.mjs . 8082` and open the page. `node test-node.mjs "return 1 + 1"` runs the same module under Node. |
| `transport` | `cargo run -- server`, then `cargo run -- client` for the native client, and `node ../serve.mjs . 8081` and open the page for the browser. |
| `placeload` | `cargo run --release --bin dump -- tree ../../places/01-baseplate/Baseplate.rbxl` prints the instance tree; the other commands are `props`, `unknown`, `time` (each takes a file), `named <file> <name>` and `reflect`. `bash build-wasm.sh` builds the loader for the browser target and runs it under Node. |

`tools/` holds the WASI SDK and is not in git.
