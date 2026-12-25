// The typing check: opens the page's own input.js in headless Chrome over a client that
// only writes down what it is told, types, composes, copies and pastes into it as a
// person would, and passes only if the client heard what it should. It needs no module
// and no graphics card. Run through scripts/check-web.sh, or by itself:
//
//   node scripts/typing-check.mjs <page folder> <work folder> <chrome>
//
// The clipboard's events are made in the page, so the clipboard of whoever is at the
// machine is left alone. Everything it starts is stopped before it exits.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";

const [pageDir, workDir, chrome] = process.argv.slice(2, 5).map((arg) => arg && resolve(arg));
if (!pageDir || !workDir || !chrome) {
  console.error("usage: node scripts/typing-check.mjs <page folder> <work folder> <chrome>");
  process.exit(2);
}
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

// The client of the check: `like` is the text box that is typed in, if there is one.
const PAGE = `<!doctype html><meta charset="utf-8">
<style>html, body { margin: 0; } canvas { width: 800px; height: 600px; display: block; }
#typing { position: fixed; left: 0; top: 0; width: 1px; height: 1px; padding: 0; border: 0; opacity: 0; }</style>
<canvas id="canvas" tabindex="0"></canvas>
<script type="module">
  import { listen } from "./input.js";
  const state = (window.state = { heard: [], like: null, selected: undefined });
  const own = {
    text_box: () => state.like ?? undefined,
    text_box_at: () => state.like?.slice(0, 4) ?? undefined,
    typing: () => state.like !== null,
    copied: () => state.selected,
    cut: () => { state.heard.push("cut"); return state.selected; },
    pointer_held: () => false, pointer_shown: () => true, pointer_name: () => undefined,
    rumble: () => new Float32Array(), key: (code, down) => { state.heard.push((down ? "+" : "-") + code); return true; },
  };
  const kept = new Set(["text", "compose", "commit", "paste", "screen_keyboard"]);
  const client = new Proxy(own, { get: (own, name) => own[name] ?? ((...args) => {
    if (kept.has(name)) state.heard.push([name, ...args].join(" "));
  }) });
  const menu = { takes: () => false, open() {} };
  const input = listen(document.getElementById("canvas"), client, menu, { changing: () => false });
  const tick = () => { input.before(); input.after(); requestAnimationFrame(tick); };
  tick();
  window.board = (kind, text) => {
    const clipboardData = new DataTransfer();
    if (text) clipboardData.setData("text/plain", text);
    const event = new ClipboardEvent(kind, { clipboardData, bubbles: true, cancelable: true });
    document.activeElement.dispatchEvent(event);
    return [clipboardData.getData("text/plain"), event.defaultPrevented];
  };
  window.ready = true;
</script>`;

function serve() {
  const server = createServer((req, res) => {
    const script = req.url === "/input.js";
    res.writeHead(200, { "content-type": script ? "text/javascript" : "text/html" });
    res.end(script ? readFileSync(join(pageDir, "input.js")) : PAGE);
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

function launch(profile) {
  const child = spawn(chrome, [
    "--headless=new", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "--no-first-run",
    "--no-default-browser-check", "--disable-extensions", "--disable-background-networking",
    "--disable-component-update", "--disable-sync", "--window-size=900,700", "about:blank",
  ], { stdio: ["ignore", "ignore", "pipe"] });
  return new Promise((ok, fail) => {
    let seen = "";
    const timer = setTimeout(() => fail(new Error("Chrome did not start")), 20_000);
    child.stderr.on("data", (chunk) => {
      seen += chunk;
      const found = /DevTools listening on (ws:\/\/\S+)/.exec(seen);
      if (found) { clearTimeout(timer); ok({ child, endpoint: found[1] }); }
    });
    child.on("exit", (code) => fail(new Error(`Chrome exited (${code}): ${seen}`)));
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
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id === undefined) return;
    const { ok, fail } = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.error) fail(new Error(message.error.message));
    else ok(message.result);
  };
  const send = (method, params = {}, sessionId) => new Promise((ok, fail) => {
    const id = ++next;
    waiting.set(id, { ok, fail });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  return { send, close: () => socket.close() };
}

async function main() {
  mkdirSync(workDir, { recursive: true });
  const profile = join(workDir, "typing-profile");
  rmSync(profile, { recursive: true, force: true });
  const server = await serve();
  let browser;
  let protocol;
  let wrong = 0;
  try {
    browser = await launch(profile);
    protocol = await devtools(browser.endpoint);
    const { targetId } = await protocol.send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await protocol.send("Target.attachToTarget", { targetId, flatten: true });
    const page = (method, params) => protocol.send(method, params, sessionId);
    const run = async (expression) => {
      const { result, exceptionDetails } = await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    };
    const frames = () => run("new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(true))))");
    const heard = async () => { await frames(); return run("state.heard.splice(0)"); };
    const same = (what, got, wanted) => {
      const [a, b] = [JSON.stringify(got), JSON.stringify(wanted)];
      if (a === b) return console.log(`  ok    ${what}`);
      wrong += 1;
      console.error(`  WRONG ${what}: ${a} where ${b} was wanted`);
    };
    const key = async (type, code, name, more = {}) => {
      await page("Input.dispatchKeyEvent", { type, code, key: name, windowsVirtualKeyCode: name.toUpperCase().charCodeAt(0), ...more });
    };
    const box = () => run(`(() => { const box = document.getElementById("typing");
      return { up: document.activeElement === box, type: box.type, mode: box.inputMode, enter: box.enterKeyHint,
        left: box.style.left, top: box.style.top }; })()`);
    // The kind, the return key, many lines, editable, the session, and the caret.
    const type = (kind, returns, session, editable = 1) =>
      run(`state.like = [${kind}, ${returns}, 0, ${editable}, ${session}, 120, 80, 1, 16], true`);

    await page("Page.enable");
    await page("Emulation.setFocusEmulationEnabled", { enabled: true });
    await page("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/` });
    for (let tries = 0; tries < 100 && !(await run("window.ready === true")); tries++) await sleep(50);

    same("with nothing typed in the canvas has the keys", (await box()).up, false);
    await type(0, 0, 1);
    await frames();
    const first = await box();
    same("the page's box has the focus, by the game's caret", [first.up, first.left, first.top], [true, "120px", "80px"]);
    await heard();

    await key("keyDown", "KeyA", "a", { text: "a" });
    await key("keyUp", "KeyA", "a");
    same("a letter is a key and its text, once", await heard(), ["+KeyA", "text a", "-KeyA"]);

    await page("Input.imeSetComposition", { text: "に", selectionStart: 1, selectionEnd: 1 });
    await page("Input.imeSetComposition", { text: "にほ", selectionStart: 0, selectionEnd: 2 });
    same("what is composed is told as it goes", await heard(), ["compose に 1 1", "compose にほ 0 2"]);
    await page("Input.insertText", { text: "日本" });
    // Chrome shows what it is about to put in first.
    same("and what comes of it, once", await heard(), ["compose 日本 2 2", "commit 日本"]);
    await page("Input.imeSetComposition", { text: "x", selectionStart: 1, selectionEnd: 1 });
    await page("Input.imeSetComposition", { text: "", selectionStart: 0, selectionEnd: 0 });
    const last = (await heard()).at(-1);
    same("what is called off is nothing", ["commit ", "compose  0 0"].includes(last), true);
    await page("Input.insertText", { text: "😀" });
    same("what comes with no key is text", await heard(), ["text 😀"]);

    await page("Input.imeSetComposition", { text: "k", selectionStart: 1, selectionEnd: 1 });
    await heard();
    await type(0, 0, 2);
    same("what the game took already is not typed again", await heard(), []);
    same("and the box is ready for more", (await box()).up, true);
    await page("Input.imeSetComposition", { text: "m", selectionStart: 1, selectionEnd: 1 });
    same("which it takes", await heard(), ["compose m 1 1"]);
    await page("Input.insertText", { text: "m" });
    await heard();

    // A key the input method has is marked by its number alone.
    await key("rawKeyDown", "KeyB", "Process", { windowsVirtualKeyCode: 229 });
    await key("keyUp", "KeyB", "b");
    same("a key of the input method's is not the game's", await heard(), ["-KeyB"]);

    same("with nothing selected the clipboard is let be", await run('board("copy")'), ["", false]);
    await run('state.selected = "chosen", true');
    same("a copy has what is selected", await run('board("copy")'), ["chosen", true]);
    same("a cut has it too", await run('board("cut")'), ["chosen", true]);
    same("and takes it out", await heard(), ["cut"]);
    await run('board("paste", "one\\ntwo")');
    same("a paste is handed over whole", await heard(), ["paste one\ntwo"]);
    await key("rawKeyDown", "Backspace", "Backspace", { windowsVirtualKeyCode: 8, modifiers: 2 });
    await key("keyUp", "Backspace", "Backspace", { windowsVirtualKeyCode: 8 });
    same("a key that edits is told once", await heard(), ["+Backspace", "-Backspace"]);
    await key("rawKeyDown", "MetaLeft", "Meta", { windowsVirtualKeyCode: 91, modifiers: 4 });
    await key("rawKeyDown", "KeyV", "v", { modifiers: 4 });
    await key("keyUp", "MetaLeft", "Meta", { windowsVirtualKeyCode: 91 });
    same("a key held with Command comes up with it", await heard(), ["+MetaLeft", "+KeyV", "-KeyV", "-MetaLeft"]);

    await type(2, 4, 2);
    await frames();
    const digits = await box();
    same("the box asks for the game's keyboard", [digits.type, digits.mode, digits.enter], ["text", "numeric", "search"]);
    await type(5, 0, 2, 0);
    await frames();
    const fixed = await box();
    same("and for none where nothing can be typed", [fixed.type, fixed.mode], ["password", "none"]);
    await run("state.like = null, true");
    await sleep(400);
    await frames();
    same("the canvas has the keys again after", (await box()).up, false);

    // A finger: the keyboard on the screen composes words, which are text as they come.
    await type(0, 0, 3);
    await run(`(() => { const canvas = document.getElementById("canvas");
      const touch = new Touch({ identifier: 1, target: canvas, clientX: 10, clientY: 10 });
      for (const [name, touches] of [["touchstart", [touch]], ["touchend", []]])
        canvas.dispatchEvent(new TouchEvent(name, { changedTouches: [touch], touches, bubbles: true, cancelable: true }));
      return true; })()`);
    await heard();
    await page("Input.imeSetComposition", { text: "wo", selectionStart: 2, selectionEnd: 2 });
    await page("Input.imeSetComposition", { text: "won", selectionStart: 3, selectionEnd: 3 });
    same("a word on the screen's keyboard is text as it grows", await heard(), ["text wo", "text n"]);
    await page("Input.insertText", { text: "wow" });
    same("and is corrected", await heard(), ["+Backspace", "-Backspace", "text w"]);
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
  console.log(wrong ? `typing-check: ${wrong} wrong` : "typing-check: passed");
  return wrong ? 1 : 0;
}

main().then((code) => process.exit(code), (error) => {
  console.error(`typing-check: ${error.stack ?? error}`);
  process.exit(1);
});
