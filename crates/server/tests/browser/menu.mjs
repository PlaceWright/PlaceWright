// The core menu over the game in a page and its fullscreen, driven over Chrome's DevTools
// protocol. The menu's parts are pressed where the page has them, with the mouse.
//
// Usage: node menu.mjs <coordinator url> <chrome> <work folder> shown|hidden|bare
//
// `bare` plays a game with no chat and no player list, which has the menu's button alone.
// `hidden` plays a game whose developer hid the menu. DevTools' keys do not reach the
// browser's own handling, so where the browser would keep an Escape for itself the page is
// made to lose the pointer, or fullscreen, as it then does.
//
// Writes `MENU <text>` lines as it goes, and a last `MENU-DONE <json>`.
import { drive, own, sleep } from "./driver.mjs";

const [url, chrome, workDir, which] = process.argv.slice(2);
const SIZE = { width: 800, height: 450, deviceScaleFactor: 1.25, mobile: false };
const AT = [600, 300];

// A computer has no screen to turn, so the page's own calls are kept in its place, each with
// whether the page filled the screen by then.
const TURNING = `(() => {
  window.turned = [];
  const kept = (what) => window.turned.push(what + (document.fullscreenElement ? " full" : ""));
  ScreenOrientation.prototype.lock = async (to) => kept(to);
  ScreenOrientation.prototype.unlock = () => kept("free");
})()`;

async function play({ page, evaluate, waitFor, key, mouse, screenshot, printed, errors, say, result }) {
  await page("Emulation.setDeviceMetricsOverride", SIZE);
  const loaded = () =>
    waitFor("the game to be seen", (s) => s.joined && own(s) && s.frames > 60, 45_000).then(() => sleep(800));
  // What the game's script said since it was last asked, once it has said `what`.
  let read = 0;
  const said = async (what) => {
    const at = () => printed.findIndex((text, i) => i >= read && text.includes(`SAID ${what}`));
    await waitFor(`"${what}" after ${JSON.stringify(printed.slice(read))}`, () => at() >= 0, 10_000);
    const passed = printed.slice(read, at() + 1).filter((text) => text.includes("SAID "));
    read = at() + 1;
    say(what);
    return passed;
  };
  const none = async (why) => {
    await sleep(400);
    const more = printed.slice(read).filter((text) => text.includes("SAID "));
    if (more.length) throw new Error(`${why}: the game was told ${JSON.stringify(more)}`);
  };
  const expect = async (what, expression) => {
    const began = Date.now();
    while (!(await evaluate(`Boolean(${expression})`))) {
      if (Date.now() - began > 5000) throw new Error(`${what}: not so`);
      await sleep(50);
    }
    say(what);
  };
  const click = async (x, y) => {
    await mouse("mouseMoved", x, y);
    await mouse("mousePressed", x, y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", x, y, { button: "left", buttons: 0, clickCount: 1 });
  };
  const press = async (id) => {
    const [x, y] = JSON.parse(await evaluate(`(() => {
      const box = document.getElementById("${id}").getBoundingClientRect();
      return JSON.stringify([box.x + box.width / 2, box.y + box.height / 2]);
    })()`));
    await click(x, y);
  };
  const tap = async (code, name, number) => {
    await key("keyDown", code, name, number);
    await key("keyUp", code, name, number);
  };
  const escape = () => tap("Escape", "Escape", 27);
  const filled = "document.fullscreenElement";

  const turned = (what, calls) =>
    expect(what, `window.turned.splice(0).join() === ${JSON.stringify(calls)}`);
  await page("Page.addScriptToEvaluateOnNewDocument", { source: TURNING });
  await page("Page.navigate", { url: `${url}/?join` });
  await loaded();
  const has = async (what) => {
    await waitFor(`"HAS ${what}"`, () => printed.some((text) => text.includes(`HAS ${what}`)), 10_000);
    say(what);
  };
  if (which === "bare") {
    await said("bar 64");
    await has("chat false list false bar 64");
    await expect("the menu's button", "document.getElementById('core-menu-button')");
    await click(561, 414); // The panel that asks how the player wants to look.
    await sleep(500);
    await tap("Slash", "/", 191);
    await said("typing false");
    await tap("Tab", "Tab", 9);
    result.screenshot = await screenshot("bare.png");
    return;
  }
  if (which === "hidden") {
    await said("bar 112"); // The chat's button is there, and the player list's after it.
    await has("chat true list true bar 112");
    await expect("no button", "!document.getElementById('core-menu-button') && !document.getElementById('core-menu')");
    await click(...AT);
    await none("a press");
    await expect("in a window, as its developer chose", `!${filled}`);
    await escape();
    await said("down Escape");
    await said("up Escape");
    await tap("F11", "F11", 122);
    await said("fullscreen true true");
    await turned("a phone is held as its player holds it", "");
    await tap("KeyP", "p", 80);
    await said("up P");
    await turned("unless the game asks", "portrait full");
    await evaluate("document.exitFullscreen()");
    await said("fullscreen false false");
    await turned("and is let go", "free");
    await none("fullscreen left");
    // The server puts the player out: the game stays in sight behind the words for it.
    await tap("KeyK", "k", 75);
    await expect("the words for it", `document.getElementById("loading-title")?.textContent === "Disconnected"
      && document.getElementById("loading").classList.contains("over")`);
    result.screenshot = await screenshot("disconnected.png");
    errors.splice(0);
    return;
  }

  // The button is 44 pixels wide, 12 from the left, with 8 after it, then the chat's and the
  // player list's.
  await said("bar 164");
  await has("chat true list true bar 164");
  await expect("in a window at first", `!${filled}`);
  // The first time, the player is asked how it wants to look. The panel is in the middle of
  // what is under the top bar, 520 by 412 and made to fit, with its button in a corner.
  const look = "localStorage.getItem('placewright.look')";
  const done = [561, 414];
  await sleep(500);
  await screenshot("look.png");
  await expect("nothing is chosen yet", `${look} === null`);
  await click(...done);
  await expect("what was chosen is kept", `${look} !== null`);
  await said("fullscreen true true");
  await expect("the first press fills the screen", filled);
  await turned("a phone is held in landscape once it does", "landscape full");

  // A key held as the menu opens is let go of, and one pressed under it is not heard.
  await key("keyDown", "KeyW", "w", 87);
  await said("down W");
  await press("core-menu-button");
  const opening = await said("opened true");
  if (!opening.some((text) => text.includes("up W"))) await said("up W");
  await key("keyUp", "KeyW", "w", 87);
  await tap("KeyE", "e", 69);
  await click(760, 420); // Beside the menu, on the dimmed game.
  await none("under the menu");
  await screenshot("open.png");
  await press("core-menu-fullscreen");
  await said("fullscreen false false");
  await turned("and let go in a window", "free");
  await expect("the row says so", "document.getElementById('core-menu-state').textContent === 'Off'");
  // The quality is stepped up and down, which the game may read and not hear as a press.
  const quality = async (words) =>
    expect(`quality ${words}`, `document.getElementById('core-menu-quality').textContent === '${words}'`);
  await quality("Automatic");
  await expect("nothing below it", "document.getElementById('core-menu-quality-down').disabled");
  await press("core-menu-quality-up");
  await said("quality QualityLevel1");
  await press("core-menu-quality-up");
  await said("quality QualityLevel2");
  await quality("2");
  await screenshot("quality.png");
  for (const words of ["QualityLevel1", "Automatic"]) {
    await press("core-menu-quality-down");
    await said(`quality ${words}`);
  }
  await quality("Automatic");
  await press("core-menu-resume");
  await said("closed false");
  await tap("KeyE", "e", 69);
  await said("down E");
  await said("up E");

  // The menu asks again.
  await press("core-menu-button");
  await said("opened true");
  await evaluate("localStorage.removeItem('placewright.look')");
  await press("core-menu-look");
  await said("closed false");
  await sleep(500);
  await screenshot("look-again.png");
  await click(...done);
  await expect("and keeps that", `${look} !== null`);
  // A player who has no subscription has no row for them. The panel it would open is the
  // client's own, which says so, and its button is in a corner of its 520 by 236.
  await press("core-menu-button");
  await said("opened true");
  await expect("no row for subscriptions", "document.getElementById('core-menu-subscriptions').hidden");
  await evaluate("document.getElementById('core-menu-subscriptions').click()");
  await said("closed false");
  await sleep(500);
  await screenshot("subscriptions.png");
  await click(590, 330);
  await sleep(300);
  await screenshot("closed.png");

  // Escape is the menu's, and a key of its button's does not press it again.
  await escape();
  await said("opened true");
  await escape();
  await said("closed false");
  await press("core-menu-button");
  await said("opened true");
  await press("core-menu-button");
  await said("closed false");
  await tap("Space", " ", 32);
  await said("down Space");
  await said("up Space");
  await none("space");

  // The game has a say in the reset and in the button.
  await escape();
  await said("opened true");
  await press("core-menu-reset");
  const resetting = await said("closed false");
  if (!resetting.some((text) => text.includes("reset"))) await said("reset");
  await tap("KeyT", "t", 84);
  await said("up T");
  await expect("no button without the top bar", "document.getElementById('core-menu-button').hidden");
  await tap("KeyT", "t", 84);
  await said("up T");
  await expect("and one with it", "!document.getElementById('core-menu-button').hidden");

  // The browser frees the pointer for an Escape the page does not hear.
  await mouse("mouseMoved", ...AT);
  await mouse("mousePressed", ...AT, { button: "right", buttons: 2, clickCount: 1 });
  await expect("the right button holds the pointer", "document.pointerLockElement");
  await sleep(200);
  await evaluate("document.exitPointerLock()");
  await said("opened true");
  await mouse("mouseReleased", ...AT, { button: "right", buttons: 0, clickCount: 1 });
  await expect("the pointer is free", "!document.pointerLockElement");
  await sleep(400);
  await escape();
  await said("closed false");
  // One the page frees itself opens nothing.
  await mouse("mousePressed", ...AT, { button: "right", buttons: 2, clickCount: 1 });
  await expect("it is held again", "document.pointerLockElement");
  // Nor does going to fullscreen and back with it held.
  await tap("F11", "F11", 122);
  await said("fullscreen true true");
  await tap("F11", "F11", 122);
  await said("fullscreen false false");
  await mouse("mouseReleased", ...AT, { button: "right", buttons: 0, clickCount: 1 });
  await expect("and let go", "!document.pointerLockElement");
  await none("the pointer let go");
  await expect("nor is the menu there", "document.getElementById('core-menu').hidden");

  // It leaves fullscreen for one too.
  await tap("F11", "F11", 122);
  await said("fullscreen true true");
  await sleep(800);
  await evaluate("document.exitFullscreen()");
  await said("opened true");
  await press("core-menu-fullscreen");
  await expect("fullscreen again", filled);

  await press("core-menu-leave");
  await expect("left, and out of fullscreen", `!${filled} && document.getElementById("loading").classList.contains("left")`);
  await expect("the menu went", "!document.getElementById('core-menu-button')");
  await sleep(500);
  result.screenshot = await screenshot("left.png");
  await tap("Tab", "Tab", 9);
  read = printed.length;
  await press("loading-again");
  await said("bar 164");
  await loaded();
  await expect("joined again", "window.placewright.joined && document.getElementById('core-menu-button')");

  // On a phone, by touch: the button in the top bar, and the menu within the page.
  await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await page("Emulation.setDeviceMetricsOverride", { width: 390, height: 780, deviceScaleFactor: 3, mobile: true });
  const button = "document.getElementById('core-menu-button').getBoundingClientRect()";
  await expect("the button in the top bar", `${button}.width === 44 && ${button}.bottom < 58`);
  await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: 20, y: 20, id: 0 }] });
  await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await said("opened true");
  await expect("the menu within the page", `(() => {
    const all = [...document.querySelectorAll("#core-menu .panel, #core-menu button")];
    return all.every((part) => {
      const box = part.getBoundingClientRect();
      return box.left >= 0 && box.right <= innerWidth && part.scrollWidth <= part.clientWidth;
    });
  })()`);
  await sleep(300);
  await screenshot("phone.png");
}

drive("MENU", chrome, workDir, play).then(() => process.exit(0));
