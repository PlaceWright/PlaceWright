// The browser client's pointer, driven over Chrome's DevTools protocol: which cursor the
// page wears and whether it has pointer lock while the player moves the mouse, turns the
// camera with the right button, zooms into first person with the wheel, takes the pointer
// back, and clicks to go on. What the system's cursor looks like on the screen cannot be
// read; the image the page gives it can, and is compared with the one in the picture.
//
// Usage: node pointer.mjs <coordinator url> <chrome> <work folder>
//
// Writes `POINTER <text>` lines as it goes, and a last `POINTER-DONE <json>`.
import { drive, heading, between, own, sleep } from "./driver.mjs";

const [url, chrome, workDir] = process.argv.slice(2);
// A display whose scale is no whole number, where two sizes would differ.
const SIZE = { width: 640, height: 360, deviceScaleFactor: 1.25, mobile: false };
// Beside the chat, which takes what is pressed on it.
const AT = [450, 100];

async function play({ page, evaluate, status, waitFor, mouse, key, screenshot, say, result }) {
  await page("Emulation.setDeviceMetricsOverride", SIZE);
  await page("Page.navigate", { url: `${url}/?join` });
  await waitFor("the join", (s) => s.joined && own(s) && s.frames > 60, 45_000);
  await sleep(1500);
  const cursor = () => evaluate("document.getElementById('canvas').style.cursor");
  const locked = () => evaluate("document.pointerLockElement === document.getElementById('canvas')");
  const expect = async (what, wantCursor, wantLock) => {
    const began = Date.now();
    for (;;) {
      const now = [(await cursor()).startsWith("none") ? "none" : "arrow", await locked()];
      if (now[0] === wantCursor && now[1] === wantLock) break;
      if (Date.now() - began > 5000) throw new Error(`${what}: the cursor is ${now[0]} and locked ${now[1]}`);
      await sleep(50);
    }
    say(`${what}: ${wantCursor}, ${wantLock ? "locked" : "free"}`);
  };
  // How many pixels of the page's picture round a point are the arrow's, by the arrow's
  // own image: the count of its solid ones that are there, and how many it has.
  const arrowAt = async (x, y) => {
    const file = await page("Page.captureScreenshot", { format: "png" });
    return JSON.parse(await evaluateAsync(`(async () => {
      const load = async (src) => {
        const image = new Image();
        image.src = src;
        await image.decode();
        const canvas = document.createElement("canvas");
        [canvas.width, canvas.height] = [image.width, image.height];
        const to = canvas.getContext("2d");
        to.drawImage(image, 0, 0);
        return to.getImageData(0, 0, image.width, image.height);
      };
      const style = window.testArrow;
      const [, url, scale, px, py] = /url\\("([^"]+)"\\)\\s*([\\d.]+)(?:x|dppx).*?\\)\\s+(\\d+)\\s+(\\d+)/.exec(style);
      const arrow = await load(url);
      const page = await load("data:image/png;base64,${file.data}");
      const left = Math.round(${x} * ${SIZE.deviceScaleFactor} - px * scale);
      const top = Math.round(${y} * ${SIZE.deviceScaleFactor} - py * scale);
      let has = 0, there = 0, wide = 0;
      for (let y = 0; y < arrow.height; y++) for (let x = 0; x < arrow.width; x++) {
        const at = (y * arrow.width + x) * 4;
        if (arrow.data[at + 3] < 255) continue;
        has++;
        const on = ((y + top) * page.width + x + left) * 4;
        if ([0, 1, 2].every((c) => Math.abs(arrow.data[at + c] - page.data[on + c]) < 12)) there++;
      }
      return JSON.stringify({ has, there, scale: Number(scale) });
    })()`));
  };
  const evaluateAsync = async (expression) => {
    const { result: value, exceptionDetails } = await page("Runtime.evaluate", {
      expression, returnByValue: true, awaitPromise: true, userGesture: false,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return value.value;
  };

  await mouse("mouseMoved", ...AT);
  await expect("free", "arrow", false);
  await evaluate("window.testArrow = document.getElementById('canvas').style.cursor");

  // The right button holds the pointer: the page's cursor goes, and the picture has the
  // same image at the same place.
  await mouse("mousePressed", ...AT, { button: "right", buttons: 2, clickCount: 1 });
  await expect("the right button down", "none", true);
  await sleep(200);
  const drawn = await arrowAt(...AT);
  say(`the arrow in the picture: ${drawn.there} of ${drawn.has} pixels, at scale ${drawn.scale}`);
  Object.assign(result, { arrowHas: drawn.has, arrowThere: drawn.there, scale: drawn.scale });
  await screenshot("held.png");
  await mouse("mouseReleased", ...AT, { button: "right", buttons: 0, clickCount: 1 });
  await expect("the right button up", "arrow", false);

  // A quick click, over before the browser has given the lock, leaves nothing held.
  await mouse("mousePressed", ...AT, { button: "right", buttons: 2, clickCount: 1 });
  await mouse("mouseReleased", ...AT, { button: "right", buttons: 0, clickCount: 1 });
  await sleep(500);
  await expect("a quick click", "arrow", false);

  // The wheel alone, long after any click: the browser may refuse the lock, and the next
  // click gets it.
  await sleep(6000);
  for (let turn = 0; turn < 12; turn++) {
    await mouse("mouseWheel", ...AT, { deltaX: 0, deltaY: -100 });
  }
  await sleep(1000);
  result.lockedByWheel = await locked();
  if ((await cursor()) !== "none") throw new Error("first person shows the page's cursor");
  say(`first person by the wheel: none, ${result.lockedByWheel ? "locked" : "the lock refused"}`);
  const click = async () => {
    await mouse("mousePressed", ...AT, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", ...AT, { button: "left", buttons: 0, clickCount: 1 });
  };
  await click();
  await expect("first person after a click", "none", true);
  await sleep(300);
  const middle = await arrowAt(SIZE.width / 2, SIZE.height / 2);
  result.arrowInFirstPerson = middle.there / middle.has;
  await screenshot("first-person.png");
  const turns = async () => {
    const before = heading((await status()).camera);
    for (let step = 1; step <= 5; step++) {
      await mouse("mouseMoved", AT[0] + step * 10, AT[1]);
      await sleep(30);
    }
    await sleep(200);
    const turned = between(before, heading((await status()).camera));
    await mouse("mouseMoved", ...AT);
    await sleep(200);
    return turned;
  };
  result.turned = await turns();
  say(`the mouse turned the view ${result.turned.toFixed(0)} degrees with no button`);

  // The player takes the pointer back, as Escape does: DevTools' own Escape does not reach
  // the browser's, so the page lets go itself, which tells the client the same.
  await evaluate("document.exitPointerLock()");
  await expect("taken back", "arrow", false);
  result.turnedWhileFree = await turns();
  // The core menu opened for it; it goes with Resume, and the next click has the lock.
  await sleep(1500);
  await evaluate("document.getElementById('core-menu-resume').click()");
  await sleep(200);
  await click();
  await expect("clicked again", "none", true);

  // Out of first person it is free.
  await key("keyDown", "KeyO", "o", 79);
  await key("keyUp", "KeyO", "o", 79);
  await expect("out of first person", "arrow", false);
}

drive("POINTER", chrome, workDir, play).then(() => process.exit(0));
