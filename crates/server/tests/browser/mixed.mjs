// The mixed session's browser player, driven over Chrome's DevTools protocol so that
// its input goes through the page's own DOM events: it joins the game through the
// coordinator that serves the page, waits for the other player, a native client, to
// appear, screenshots the page while that player is in view, walks with W, jumps with
// Space, turns the camera with the right mouse button, and reloads the page to see that
// it is the same user. It watches the other player's character throughout.
//
// Usage: node mixed.mjs <coordinator url> <chrome> <work folder>
//
// Writes `MIXED <text>` lines as it goes, and a last `MIXED-DONE <json>`. Chrome gets a
// throwaway profile in the work folder and no window; the screenshot goes there too.
import { spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [url, chrome, workDir] = process.argv.slice(2);
const say = (text) => console.log(`MIXED ${text}`);
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const WIDTH = 960;
const HEIGHT = 540;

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

const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
const flat = (a, b) => Math.hypot(a[0] - b[0], a[2] - b[2]);

/** Where a point is on the screen as the camera draws it, from -1 to 1 across, or
 * null if it is behind the camera. */
function project(camera, point) {
  const r = camera.rotation;
  const v = point.map((value, i) => value - camera.position[i]);
  const column = (j) => [r[0][j], r[1][j], r[2][j]];
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const depth = -dot(v, column(2));
  if (depth < 0.5) return null;
  const tan = Math.tan((camera.fieldOfView * Math.PI) / 360);
  return [dot(v, column(0)) / (depth * tan * (WIDTH / HEIGHT)), dot(v, column(1)) / (depth * tan)];
}

/** The camera's look direction on the ground, as an angle in degrees. */
function heading(camera) {
  const r = camera.rotation;
  return (Math.atan2(-r[0][2], -r[2][2]) * 180) / Math.PI;
}

async function main() {
  mkdirSync(workDir, { recursive: true });
  const profile = join(workDir, "chrome-profile");
  rmSync(profile, { recursive: true, force: true });
  const result = { ok: false };
  let browser;
  let protocol;
  try {
    browser = await launch(profile);
    protocol = await devtools(browser.endpoint);
    const { targetId } = await protocol.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await protocol.send("Target.attachToTarget", { targetId, flatten: true });
    const page = (method, params) => protocol.send(method, params, sessionId);
    const errors = [];
    protocol.on((message) => {
      if (message.sessionId !== sessionId) return;
      const { method, params } = message;
      if (method === "Runtime.consoleAPICalled" && params.type === "error") {
        errors.push(params.args.map((arg) => arg.value ?? arg.description ?? "").join(" "));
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
          return { joined: s.joined, frames: s.frames, error: s.error, user: s.user,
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
    const own = (s) => s.characters.find((c) => c.local && c.position);
    const other = (s) => s.characters.find((c) => !c.local && c.position);
    const key = async (type, code, key, keyCode) =>
      page("Input.dispatchKeyEvent", { type, code, key, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
    const mouse = (type, x, y, extra = {}) =>
      page("Input.dispatchMouseEvent", { type, x, y, button: "none", ...extra });

    await page("Page.navigate", { url: `${url}/?join` });
    let now = await waitFor("the join", (s) => s.joined && own(s) && s.frames > 60, 45_000);
    result.user = now.user;
    say(`joined as user ${now.user}`);
    now = await waitFor("the other player", (s) => other(s), 45_000);
    const otherName = other(now).name;
    result.other = otherName;
    say(`sees ${otherName}`);
    const otherSeen = [other(now).position];
    const watchOther = (s) => {
      const found = s.characters.find((c) => c.name === otherName && c.position);
      if (found) otherSeen.push(found.position);
    };

    // A screenshot while the other player is in view.
    now = await waitFor(
      "the other player in view",
      (s) => {
        watchOther(s);
        const at = other(s) && project(s.camera, other(s).position);
        return at && Math.abs(at[0]) < 0.8 && Math.abs(at[1]) < 0.8;
      },
      20_000,
    );
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    const shot = join(workDir, "mixed-session.png");
    writeFileSync(shot, Buffer.from(data, "base64"));
    result.screenshot = shot;
    result.otherOnScreen = project(now.camera, other(now).position);
    say(`the other player is on screen at ${result.otherOnScreen.map((v) => v.toFixed(2))}: ${shot}`);

    // Walk forwards with W.
    const start = own(now).position;
    await key("keyDown", "KeyW", "w", 87);
    for (let t = 0; t < 30; t++) {
      watchOther(await status());
      await sleep(50);
    }
    await key("keyUp", "KeyW", "w", 87);
    await sleep(300);
    now = await status();
    result.walked = flat(start, own(now).position);
    say(`walked ${result.walked.toFixed(1)} studs`);

    // Jump with Space.
    const ground = own(now).position[1];
    await key("keyDown", "Space", " ", 32);
    await sleep(100);
    await key("keyUp", "Space", " ", 32);
    let highest = ground;
    for (let t = 0; t < 20; t++) {
      now = await status();
      watchOther(now);
      highest = Math.max(highest, own(now).position[1]);
      await sleep(50);
    }
    result.jumped = highest - ground;
    say(`jumped ${result.jumped.toFixed(1)} studs`);

    // Turn the camera: hold the right button and move the mouse.
    await sleep(500);
    const before = heading((await status()).camera);
    await mouse("mouseMoved", WIDTH / 2, HEIGHT / 2);
    await mouse("mousePressed", WIDTH / 2, HEIGHT / 2, { button: "right", buttons: 2, clickCount: 1 });
    for (let step = 1; step <= 10; step++) {
      await sleep(30);
      await mouse("mouseMoved", WIDTH / 2 + step * 20, HEIGHT / 2, { buttons: 2 });
    }
    await sleep(100);
    await mouse("mouseReleased", WIDTH / 2 + 200, HEIGHT / 2, { button: "right", buttons: 0, clickCount: 1 });
    await sleep(300);
    now = await status();
    watchOther(now);
    const turned = Math.abs(((heading(now.camera) - before + 540) % 360) - 180);
    result.turned = turned;
    say(`the camera turned ${turned.toFixed(0)} degrees`);
    result.otherMoved = Math.max(...otherSeen.map((p) => distance(p, otherSeen[0])));
    say(`${otherName} moved ${result.otherMoved.toFixed(1)} studs while watched`);

    // The same user after a reload.
    await page("Page.reload");
    now = await waitFor("the join after the reload", (s) => s.joined && s.user > 0, 45_000);
    result.userAfterReload = now.user;
    say(`after a reload, user ${now.user}`);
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
  console.log(`MIXED-DONE ${JSON.stringify(result)}`);
}

main().then(() => process.exit(0));
