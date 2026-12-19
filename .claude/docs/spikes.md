# Spike results

This is the output of [M2](roadmap.md#m2-spikes-s): what each spike proved, how to repeat it, and what it means for the real code. The spike code was throwaway and is no longer in the repo; `scripts/` and `crates/` hold what grew out of it.

## Section map

1. [Summary](#summary)
2. [Luau in WebAssembly](#luau-in-webassembly)
3. [`wgpu` in a window and a browser](#wgpu-in-a-window-and-a-browser)
4. [WebTransport and QUIC on one endpoint](#webtransport-and-quic-on-one-endpoint)
5. [Place loading with `rbx-dom`](#place-loading-with-rbx-dom)
6. [Not yet tested](#not-yet-tested)

## Summary

| Spike | Result | Outcome |
|---|---|---|
| Luau through `mlua` in the browser | Works, with a C++ toolchain and three rules for the client crate | `mlua` is confirmed |
| `wgpu` triangle in a Windows window | Works | `wgpu` is confirmed |
| The same triangle code in a browser | Works, one code path | `wgpu` is confirmed |
| Luau and `wgpu` in one browser module | Works | The browser client is one module |
| Browser WebTransport and native QUIC on one `quinn` endpoint | Works | `quinn`, WebTransport and the `wtransport` crate are confirmed |

Versions used: Rust 1.97.1, `mlua` 0.12.3 (Luau 0.748), `wgpu` 31.0.1, `winit` 0.30, `wasm-bindgen` 0.2.130, `quinn` 0.11.12, `web-transport-quinn` 0.14.0, WASI SDK 34, Chrome 159 (headless) on Windows 11.

## Luau in WebAssembly

**Check passed.** A page runs a Luau script that loops, yields four times, catches an error with `pcall`, calls a host function written in Rust and returns values. Syntax errors and uncaught runtime errors come back to Rust as errors with a traceback.

### How it builds

The route is the one in `mlua`'s public `docs/wasm32.md`: Rust targets `wasm32-unknown-unknown`, and Luau's C++ is compiled with the WASI SDK against the WASI preview 1 C runtime. Emscripten is not used, which is what lets Luau share a module with `wasm-bindgen` crates.

1. Install WASI SDK 34 (about 620 MB to download, 1.5 GB unpacked).
2. Point the `cc` crate at its compilers: `CC_`, `CXX_` and `AR_wasm32_unknown_unknown`, with `CXXSTDLIB_wasm32_unknown_unknown=c++` and `CFLAGS_wasm32_unknown_unknown=--target=wasm32-wasip1`.
3. Compile Luau with WebAssembly exceptions: `LUAU_CXXFLAGS="--target=wasm32-wasip1 -fexceptions -fwasm-exceptions -mllvm -wasm-use-legacy-eh=false"`. Set it for the wasm build only: mlua applies it to every target, and a native build fails on these flags.
4. Link the C runtime through Rust flags for the target: the SDK's `lib/wasm32-wasip1` and its `eh` folder as search paths, and static `c++abi`, `unwind`, `wasi-emulated-process-clocks` and `c`.
5. `cargo build --target wasm32-unknown-unknown`, then run the `wasm-bindgen` tool on the output.

`scripts/wasm-env.sh` and `scripts/build-web.sh` hold the exact lines.

### Three rules for the client crate

1. **One allocator.** Rust's global allocator must be the C runtime's (`posix_memalign` and `free`), so both sides manage the same memory.
2. **Initialise the C runtime once.** The crate must reference `__wasm_call_ctors` and call it once at start-up. Without that reference the linker wraps every exported function in a constructor and destructor call; the first call into the module works and the second hangs. `mlua`'s notes do not mention this, because their example makes a single call.
3. **Provide eight WASI functions from the page.** The module imports `environ_get`, `environ_sizes_get`, `clock_time_get`, `fd_close`, `fd_fdstat_get`, `fd_seek`, `fd_write` and `proc_exit`. A 40-line script supplies them: output goes to the console, the clock is the page clock. The page must give that script the module's memory before the runtime initialises, so start-up is an explicit call from the page and not an automatic start function.

No file or socket function is imported, so a script has no route to either.

### Size

| Module | Size | Compressed (gzip) |
|---|---|---|
| Luau alone | 1.47 MB | 0.47 MB |
| Luau and the `wgpu` triangle | 2.32 MB | 0.71 MB |

Built for size (`opt-level = "s"`, link-time optimisation), without a further `wasm-opt` pass.

### What it means

- The browser needs the standard WebAssembly exception-handling proposal. Chrome 159 has it. Check the other target browsers before fixing the supported list.
- Building the browser client needs the WASI SDK on the build machine and in CI. Developers using the packager do not need it: they get prebuilt runtimes.
- Luau's sandboxed library has no `io` and no `os.execute`. `mlua` does add `loadstring` and `require`; the script API must replace or remove both.
- Scripts run interpreted in the browser, as the overview already assumes.

**Fallback if `mlua` had failed:** bind Luau's C API directly for the browser target. Not needed.

## `wgpu` in a window and a browser

**Checks passed.** One crate draws a triangle in a Windows window (Vulkan backend) and in a browser canvas (WebGPU backend). The drawing code has no per-platform branch. A screenshot from headless Chrome shows the triangle.

The only platform-specific code is start-up:

| Step | Native | Browser |
|---|---|---|
| Entry point | `main` | A `wasm-bindgen` function called by the page |
| Window | A new OS window | An existing `<canvas>` |
| Device setup, which is async | Block until ready | Spawn on the page's task queue |
| Event loop | Runs until exit | Handed to the browser |

Device setup returns its result through the event loop on both platforms, so everything after start-up is shared.

### What it means

- The renderer interface must treat device setup as asynchronous from the start.
- The `wgpu` API changes between major versions: three calls in the spike differed from older examples. Pin the version and update on purpose.
- The browser build was verified on WebGPU only. `wgpu` can fall back to WebGL 2, which widens browser support at the cost of a second backend to test.

**Fallback if `wgpu` had failed:** none was needed.

## WebTransport and QUIC on one endpoint

**Check passed.** One `quinn` endpoint on one UDP port accepted a native QUIC client and a browser WebTransport client. Each sent a message on a two-way stream and got it echoed.

The server tells the two apart by ALPN, the protocol name agreed in the TLS handshake: browsers offer `h3`, and the native client offers a name of our own. After the handshake the WebTransport path does one more exchange (the HTTP/3 connect request) and from then on both give the same kind of two-way streams.

### Certificates for local development

A browser will not connect to a self-signed certificate unless the page supplies its hash, and then only if the certificate is:

- an ECDSA P-256 key, and
- valid for less than 14 days.

The spike server generates such a certificate at start-up (valid 10 days), writes its SHA-256 hash to a file, and the page passes that hash as `serverCertificateHashes`. The native client trusts that one certificate directly. No certificate is installed on the machine.

This also suits a developer's self-hosted server with no domain name: the coordinator can hand the browser the game server's certificate hash along with the join ticket. A server with a domain uses a normal certificate.

### What it means

- The browser page itself must come from a secure origin; `localhost` counts.
- Datagrams work too: a browser and a native client each had one echoed, with both crates below. Loss and datagrams larger than the path limit were not tested.
- The transport sits behind our own interface whichever crate is used.

### Which WebTransport crate

The crate is `wtransport`, with its `quinn` feature. The same echo test passes on both crates, for streams and datagrams, native and browser.

| | `wtransport` 0.7.2 | `web-transport-quinn` 0.14.0 |
|---|---|---|
| One endpoint, split by ALPN | Yes | Yes |
| Leaves us owning the `quinn` endpoint | Yes | Yes |
| TLS crypto | `ring` or `aws-lc-rs`, nothing custom | Requires its own crypto crate, `rind`, which is recent and can refuse to start on some CPUs |
| Builds as published | Yes | No: needs `rind-rustls` pinned to 0.23.3. Fixed upstream, not yet released |
| Release pace | A few a year | About weekly, often breaking |
| Maintainers | One | One |
| Browser-side client with the same API | No | Yes |
| Licence | MIT or Apache-2.0 | MIT or Apache-2.0, plus ISC and BSD terms from `rind` |

`web-transport-quinn`'s one advantage is its browser-side twin, which would let native and browser client code share one API. With `wtransport` the browser side is written against the browser's own WebTransport API, behind our interface.

Open `wtransport` issues to check before M6: memory exhaustion from a remote peer during session setup, control-stream reads that are not safe to cancel, and unknown HTTP/3 frames closing the connection.

A native client could also speak WebTransport: it costs about one extra round trip per connection and a few bytes per stream. Splitting by ALPN makes that unnecessary.

**Fallback if WebTransport had failed:** WebSockets for the browser client, which loses unreliable delivery. Not needed.

## Place loading with `rbx-dom`

**Check passed.** `rbx_binary` and `rbx_xml` load both Baseplate files with no error or warning, every class is known, and every value in [baseplate-contents.md](baseplate-contents.md) reads back. `spikes/placeload/` holds the code.

What the loader has to handle:

- **Use the bundled database explicitly.** The default loaders first look for an override database on the machine (`%LOCALAPPDATA%/.rbxreflection` or the `RBX_DATABASE` variable). Pass the bundled one so a build never depends on the machine.
- **The two formats differ on unknown properties.** The binary reader keeps them under raw names; the XML reader drops them by default.
- **Find services by class.** Some are saved under the name `Instance`.
- **Ids are random per load** and properties sit in an unordered map, so anything printed or compared must be sorted.
- **Some values are opaque blobs**, such as `CollisionGroupData` and the terrain's materials. The Baseplate needs none of them decoded.
- **`Color` arrives as a byte colour**, although the database types it as `Color3`.

The reflection database that ships with it (built from the same Studio version as our files) gives, per class: the superclass chain, properties with their types and defaults, tags such as deprecated, hidden, read-only and not scriptable, enum items, and the mapping from stored names to script names. It has **no methods, events or callbacks**. So it is enough for the DataModel's properties, and the public API dump is still needed for the script API.

Its defaults are class defaults. A template's values can differ: the Baseplate saves RespawnTime 3 where the class default is 5.

**In the browser:** the crates build for `wasm32-unknown-unknown`, but one dependency compiles C and needs the WASI SDK's compiler, and the result is 2.2 MB (0.46 MB compressed), a third of it the database. That argues for the browser client reading our own baked snapshot and not place files; the pack format is fixed at M7.

**Where the database comes from**, by the project's own description: Studio is run with a flag that makes it write its full API dump, hand-written patches are merged in, and Studio saves a generated place to supply the defaults. It is MIT-licensed and holds no decompiled code. Whether a third party's Studio-generated dump counts as "the public API dump" under the clean-room rule is the owner's call.

Speed is not a concern: under 1 ms for the binary file and 4 ms for the XML file, plus 4 ms once to decode the database.

## Not yet tested

1. **The window resizing by hand.** The resize code is there and the build ran, but the run was automated and nobody dragged the window. Run `placewright-player` on a place and resize its window.
2. **Browsers other than Chrome.** Firefox and Safari need checking for WebGPU, WebTransport with certificate hashes, and WebAssembly exceptions. Edge shares Chrome's engine.
3. **A non-headless browser.** All browser runs were headless Chrome.
