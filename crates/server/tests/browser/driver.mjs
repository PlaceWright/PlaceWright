// Headless Chrome with one page in it, driven over Chrome's DevTools protocol, for the
// checks beside this file: input goes through the page's own DOM events.
import { spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export const WIDTH = 960;
export const HEIGHT = 540;
export const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

function launch(chrome, profile) {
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
    // A page in the background must not be slowed: it plays.
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--enable-unsafe-webgpu",
    "--ignore-gpu-blocklist",
    `--window-size=${WIDTH},${HEIGHT}`,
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
    child.on("exit", (code) => fail(new Error(`Chrome exited (${code})`)));
  });
}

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

/** The camera's look direction on the ground, as an angle in degrees. */
export function heading(camera) {
  const r = camera.rotation;
  return (Math.atan2(-r[0][2], -r[2][2]) * 180) / Math.PI;
}

/** How far apart two headings are, in degrees. */
export const between = (a, b) => Math.abs(((b - a + 540) % 360) - 180);

/** How far apart two points are on the ground. */
export const flat = (a, b) => Math.hypot(a[0] - b[0], a[2] - b[2]);

/** The local player's character, once it is somewhere. */
export const own = (s) => s.characters.find((c) => c.local && c.position);

/** Opens Chrome with a throwaway profile in `workDir` and no window, has `play` drive its
 * page, and ends with a line `<name>-DONE <json>` of what `play` put in `result`. */
export async function drive(name, chrome, workDir, play) {
  const say = (text) => console.log(`${name} ${text}`);
  mkdirSync(workDir, { recursive: true });
  const profile = join(workDir, "chrome-profile");
  rmSync(profile, { recursive: true, force: true });
  const result = { ok: false };
  let browser;
  let protocol;
  try {
    browser = await launch(chrome, profile);
    protocol = await devtools(browser.endpoint);
    const { targetId } = await protocol.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await protocol.send("Target.attachToTarget", { targetId, flatten: true });
    const page = (method, params) => protocol.send(method, params, sessionId);
    const errors = [];
    // What the page's scripts printed.
    const printed = [];
    protocol.on((message) => {
      if (message.sessionId !== sessionId) return;
      const { method, params } = message;
      if (method === "Runtime.consoleAPICalled" && params.type === "error") {
        errors.push(params.args.map((arg) => arg.value ?? arg.description ?? "").join(" "));
      } else if (method === "Runtime.consoleAPICalled") {
        printed.push(params.args.map((arg) => arg.value ?? arg.description ?? "").join(" "));
      } else if (method === "Runtime.exceptionThrown") {
        errors.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
      }
    });
    await page("Runtime.enable");
    await page("Page.enable");
    // The page keeps the keyboard, as a page a person is playing in would.
    await page("Emulation.setFocusEmulationEnabled", { enabled: true });
    const evaluate = async (expression) => {
      const { result: value } = await page("Runtime.evaluate", { expression, returnByValue: true });
      return value.value;
    };
    const status = async () =>
      JSON.parse(
        (await evaluate(`JSON.stringify((() => {
          const s = window.placewright;
          if (!s) return null;
          return { joined: s.joined, frames: s.frames, error: s.error, user: s.user, soundTime: s.soundTime, sounds: s.sounds,
            characters: s.started ? s.characters() : [], camera: s.started ? s.camera() : null };
        })())`)) ?? "null",
      );
    const waitFor = async (what, done, ms) => {
      const began = Date.now();
      for (;;) {
        const now = await status();
        if (now?.error) throw new Error(`the client failed: ${now.error}`);
        if (errors.length) throw new Error(`console errors: ${errors.join(" | ")}`);
        if (now && done(now)) return now;
        if (Date.now() - began > ms) throw new Error(`gave up waiting for ${what}: ${JSON.stringify(now)}`);
        await sleep(50);
      }
    };
    const key = async (type, code, key, keyCode) =>
      page("Input.dispatchKeyEvent", { type, code, key, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
    const mouse = (type, x, y, extra = {}) =>
      page("Input.dispatchMouseEvent", { type, x, y, button: "none", ...extra });
    const screenshot = async (file) => {
      const { data } = await page("Page.captureScreenshot", { format: "png" });
      const path = join(workDir, file);
      writeFileSync(path, Buffer.from(data, "base64"));
      return path;
    };

    await play({ page, evaluate, status, waitFor, key, mouse, screenshot, printed, errors, say, result });
    result.errors = errors;
    result.ok = errors.length === 0;
  } catch (error) {
    say(`failed: ${error?.message ?? error}`);
    result.error = String(error?.message ?? error);
  } finally {
    if (protocol) {
      await protocol.send("Browser.close").catch(() => {});
      protocol.close();
    }
    if (browser && browser.child.exitCode === null) {
      await Promise.race([new Promise((ok) => browser.child.once("exit", ok)), sleep(5000)]);
      if (browser.child.exitCode === null) browser.child.kill();
    }
  }
  console.log(`${name}-DONE ${JSON.stringify(result)}`);
}
