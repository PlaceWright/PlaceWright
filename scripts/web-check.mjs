// The browser check: serves the built browser client, opens it in headless Chrome and
// passes only if the client started, drew frames, ran its Luau greeting and wrote no
// error to the console. Run through scripts/check-web.sh, which builds first.
//
// Usage: node scripts/web-check.mjs <web folder> <work folder> <chrome> [<pack folder> [<limit>]]
//
// With a client pack's folder, it is served at /pack/ and the page is opened with
// ?pack=pack: the check then also waits for the static scene the pack gives, the place,
// the rig and every image they name, and wants a picture that is not the empty scene.
// The limit is how many milliseconds after the client started the first whole frame may
// be presented, if not the usual one.
//
// Talks to Chrome over its DevTools protocol with Node's own WebSocket, so it needs no
// package. Chrome gets a throwaway profile in the work folder and no window; the
// screenshot goes there too. Everything it starts is stopped before it exits.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, extname, join, normalize, resolve } from "node:path";
import { brotliCompressSync, gzipSync, inflateSync, constants as zlib } from "node:zlib";

const [webDir, workDir, chrome, packDir] = process.argv.slice(2, 6).map((arg) => arg && resolve(arg));
if (!webDir || !workDir || !chrome) {
  console.error("usage: node scripts/web-check.mjs <web folder> <work folder> <chrome> [<pack folder> [<limit>]]");
  process.exit(2);
}
const FRAMES = 120;
const TIMEOUT_MS = 60_000;
// How long after the client started the first whole frame of the pack's scene may be
// presented: a stall, such as the browser compiling a shader on the page's thread, is
// a frozen page to a player.
const PRESENTED_LIMIT_MS = Number(process.argv[6] ?? 3000);
const WANTED_OUTPUT = [
  "placewright-browser: Luau runs in the page",
  "placewright-browser: the scheduler resumed a script",
  ...(packDir ? ["placewright-browser: drew the place from the pack"] : []),
];

// The colour the client clears to with nothing loaded, in sRGB bytes; the page behind
// the canvas is near black, so a picture of it shows the client drew.
const EMPTY_SCENE = [115, 158, 214];

const types = {
  ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm",
};

/** Serves the folder on 127.0.0.1, on a port the system chooses, and a pack folder,
 * if given, at /pack/. */
function serve(root, pack) {
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    const [base, rest] = pack && path.startsWith("/pack/") ? [pack, path.slice(5)] : [root, path];
    const file = join(base, normalize(rest === "/" ? "/index.html" : rest));
    if (!file.startsWith(base)) return res.writeHead(403).end();
    try {
      const body = readFileSync(file);
      res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
      res.end(body);
    } catch {
      res.writeHead(404).end("not found");
    }
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

/** Starts Chrome without a window and returns it with the address of its protocol. */
function launch(profile) {
  const args = [
    "--headless=new",
    `--user-data-dir=${profile}`,
    "--remote-debugging-port=0",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-extensions",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    // WebGPU in headless Chrome: allowed, and on whatever adapter the machine has.
    "--enable-unsafe-webgpu",
    "--ignore-gpu-blocklist",
    "--window-size=1280,720",
    "about:blank",
  ];
  const child = spawn(chrome, args, { stdio: ["ignore", "ignore", "pipe"] });
  return new Promise((ok, fail) => {
    let seen = "";
    const timer = setTimeout(() => fail(new Error("Chrome did not start")), 20_000);
    child.stderr.on("data", (chunk) => {
      seen += chunk;
      const found = /DevTools listening on (ws:\/\/\S+)/.exec(seen);
      if (found) {
        clearTimeout(timer);
        ok({ child, endpoint: found[1] });
      }
    });
    child.on("exit", (code) => fail(new Error(`Chrome exited (${code}): ${seen}`)));
  });
}

/** A DevTools protocol connection: `send` a method and await its result; `on` events. */
async function devtools(endpoint) {
  const socket = new WebSocket(endpoint);
  await new Promise((ok, fail) => {
    socket.onopen = ok;
    socket.onerror = () => fail(new Error("cannot reach Chrome's DevTools"));
  });
  let next = 0;
  const waiting = new Map();
  const listeners = [];
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id !== undefined) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      if (message.error) fail(new Error(message.error.message));
      else ok(message.result);
    } else {
      for (const listener of listeners) listener(message);
    }
  };
  return {
    send: (method, params = {}, sessionId) =>
      new Promise((ok, fail) => {
        const id = ++next;
        waiting.set(id, { ok, fail });
        socket.send(JSON.stringify({ id, method, params, sessionId }));
      }),
    on: (listener) => listeners.push(listener),
    close: () => socket.close(),
  };
}

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

/** The colour of the pixel at the middle of an 8-bit RGB or RGBA PNG. */
function middlePixel(png) {
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  const channels = { 2: 3, 6: 4 }[png[25]];
  if (png[24] !== 8 || !channels) throw new Error("the screenshot is not an 8-bit RGB PNG");
  const chunks = [];
  for (let at = 8; at < png.length; ) {
    const length = png.readUInt32BE(at);
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") chunks.push(png.subarray(at + 8, at + 8 + length));
    at += 12 + length;
  }
  const data = inflateSync(Buffer.concat(chunks));
  const stride = width * channels;
  let previous = new Uint8Array(stride);
  let row = new Uint8Array(stride);
  for (let y = 0; y <= height >> 1; y++) {
    const filter = data[y * (stride + 1)];
    const line = data.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    for (let i = 0; i < stride; i++) {
      const left = i >= channels ? row[i - channels] : 0;
      const up = previous[i];
      const corner = i >= channels ? previous[i - channels] : 0;
      const p = left + up - corner;
      const [pa, pb, pc] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - corner)];
      const paeth = pa <= pb && pa <= pc ? left : pb <= pc ? up : corner;
      const guess = [0, left, up, (left + up) >> 1, paeth][filter];
      row[i] = (line[i] + guess) & 255;
    }
    [previous, row] = [row, previous];
  }
  const x = (width >> 1) * channels;
  return [previous[x], previous[x + 1], previous[x + 2]];
}

function sizes(file) {
  const bytes = readFileSync(file);
  const kb = (n) => `${(n / 1024).toFixed(0)} KiB`;
  const gzip = gzipSync(bytes, { level: 9 }).length;
  const brotli = brotliCompressSync(bytes, {
    params: { [zlib.BROTLI_PARAM_QUALITY]: 11, [zlib.BROTLI_PARAM_SIZE_HINT]: bytes.length },
  }).length;
  return `${kb(bytes.length)} raw, ${kb(gzip)} gzip, ${kb(brotli)} brotli`;
}

async function main() {
  const module = join(webDir, "pkg", "placewright_browser_bg.wasm");
  statSync(module);
  mkdirSync(workDir, { recursive: true });
  const profile = join(workDir, "chrome-profile");
  rmSync(profile, { recursive: true, force: true });

  const server = await serve(webDir, packDir);
  const url = `http://127.0.0.1:${server.address().port}/${packDir ? "?pack=pack" : ""}`;
  let browser;
  let protocol;
  try {
    browser = await launch(profile);
    protocol = await devtools(browser.endpoint);
    const { targetId } = await protocol.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await protocol.send("Target.attachToTarget", { targetId, flatten: true });
    const page = (method, params) => protocol.send(method, params, sessionId);

    const output = [];
    const errors = [];
    protocol.on((message) => {
      if (message.sessionId !== sessionId) return;
      const { method, params } = message;
      if (method === "Runtime.consoleAPICalled") {
        const text = params.args.map((arg) => arg.value ?? arg.description ?? "").join(" ");
        output.push(`${params.type}: ${text}`);
        if (params.type === "error" || params.type === "assert") errors.push(text);
      } else if (method === "Runtime.exceptionThrown") {
        const details = params.exceptionDetails;
        errors.push(details.exception?.description ?? details.text);
      } else if (method === "Log.entryAdded" && params.entry.level !== "error") {
        // Chrome reports a WebGPU validation error, such as a shader that does not
        // compile, as a warning; the picture is then wrong, so it fails the check.
        output.push(`log ${params.entry.level}: ${params.entry.text}`);
        if (/WGSL|Invalid |WebGPU/.test(params.entry.text)) errors.push(params.entry.text);
      } else if (method === "Log.entryAdded" && params.entry.level === "error") {
        errors.push(`${params.entry.source}: ${params.entry.text} ${params.entry.url ?? ""}`);
      }
    });
    await page("Runtime.enable");
    await page("Log.enable");
    await page("Page.enable");
    const opened = performance.now();
    await page("Page.navigate", { url });

    let status = null;
    const deadline = Date.now() + TIMEOUT_MS;
    while (Date.now() < deadline) {
      const { result } = await page("Runtime.evaluate", {
        expression: "JSON.stringify(window.placewright ?? null)",
        returnByValue: true,
      });
      status = JSON.parse(result.value ?? "null");
      const heard = WANTED_OUTPUT.every((want) => output.some((line) => line.includes(want)));
      // The loading screen has gone: the scene's first whole frame was presented.
      const whole = status?.loaded && (!packDir || status?.shown);
      if (errors.length || status?.error || (status?.frames >= FRAMES && heard && whole)) break;
      await sleep(100);
    }
    const loadedIn = performance.now() - opened;

    const { data } = await page("Page.captureScreenshot", { format: "png" });
    const screenshot = join(workDir, packDir ? `browser-${basename(packDir)}-check.png` : "browser-check.png");
    const picture = Buffer.from(data, "base64");
    writeFileSync(screenshot, picture);
    const middle = middlePixel(picture);

    for (const line of output) console.log(`  console ${line}`);
    console.log(`page:        ${url}`);
    console.log(`module:      ${sizes(module)}`);
    console.log(`renderer:    ${status?.renderer ?? "none"}`);
    const ms = (value) => (value === undefined || value === null ? "never" : `${value.toFixed(0)} ms`);
    console.log(
      `first frame: ${ms(status?.firstFrameMs)} after the page started loading ` +
        `(module ready ${ms(status?.moduleMs)}, client started ${ms(status?.startedMs)})`,
    );
    console.log(`frames:      ${status?.frames ?? 0} in ${(loadedIn / 1000).toFixed(1)} s from navigation`);
    const presented = status?.timings?.presented;
    const started = status?.timings?.started;
    if (packDir) {
      console.log(
        `presented:   the first whole frame ${ms(presented - started)} after the client started, ` +
          `${ms(presented)} after the page started loading`,
      );
    }
    console.log(`screenshot:  ${screenshot}, middle pixel ${middle.join(", ")}`);

    const problems = [...errors.map((error) => `console error: ${error}`)];
    if (status?.error) problems.push(`the page failed: ${status.error}`);
    if (!status?.started) problems.push("the client did not start");
    if (!(status?.frames >= FRAMES)) problems.push(`fewer than ${FRAMES} frames were drawn`);
    const empty = middle.every((value, i) => Math.abs(value - EMPTY_SCENE[i]) <= 6);
    if (packDir && !status?.shown) problems.push("the static scene from the pack was not drawn whole");
    if (!status?.loaded) problems.push("the loading screen did not go");
    if (packDir && !(presented - started <= PRESENTED_LIMIT_MS)) {
      problems.push(`the first whole frame came over ${PRESENTED_LIMIT_MS} ms after the client started`);
    }
    if (packDir && empty) problems.push(`the picture is the empty scene: ${middle}`);
    if (!packDir && !empty) {
      problems.push(`the picture is not the empty scene: ${middle} where ${EMPTY_SCENE} was wanted`);
    }
    for (const want of WANTED_OUTPUT) {
      if (!output.some((line) => line.includes(want))) problems.push(`no output "${want}"`);
    }
    if (problems.length) {
      for (const problem of problems) console.error(`web-check: ${problem}`);
      return 1;
    }
    console.log("web-check: passed");
    return 0;
  } finally {
    if (protocol) {
      await protocol.send("Browser.close").catch(() => {});
      protocol.close();
    }
    if (browser && browser.child.exitCode === null) {
      await Promise.race([new Promise((ok) => browser.child.once("exit", ok)), sleep(5000)]);
      if (browser.child.exitCode === null) browser.child.kill();
    }
    server.close();
  }
}

main().then(
  (code) => process.exit(code),
  (error) => {
    console.error(`web-check: ${error.stack ?? error}`);
    process.exit(1);
  },
);
