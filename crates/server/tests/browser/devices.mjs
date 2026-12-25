// The browser client played as a phone would play it and then by gamepad, driven over
// Chrome's DevTools protocol. Fingers are the protocol's own touch events. It has nothing
// that makes a gamepad, so `navigator.getGamepads` is replaced before the page loads; the
// page reads the replacement as it would read the browser's.
//
// Usage: node devices.mjs <coordinator url> <chrome> <work folder>
//
// Writes `DEVICES <text>` lines as it goes, and a last `DEVICES-DONE <json>`.
import { between, drive, flat, heading, own, sleep } from "./driver.mjs";

const [url, chrome, workDir] = process.argv.slice(2);
const SIZE = { width: 800, height: 400 };

const GAMEPADS = `
  window.testPad = null;
  window.testShakes = [];
  navigator.getGamepads = () => [window.testPad];
  window.plugIn = () => {
    window.testPad = {
      id: "Xbox Wireless Controller (STANDARD GAMEPAD Vendor: 045e Product: 0b13)",
      index: 0, connected: true, mapping: "standard", axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ value: 0, pressed: false })),
      vibrationActuator: {
        playEffect: async (kind, how) => { window.testShakes.push(how.strongMagnitude); },
        reset: async () => { window.testShakes.push(0); },
      },
    };
  };
`;

async function play({ page, evaluate, status, waitFor, screenshot, printed, say, result }) {
  await page("Emulation.setDeviceMetricsOverride", { ...SIZE, deviceScaleFactor: 1, mobile: true });
  await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await page("Page.addScriptToEvaluateOnNewDocument", { source: GAMEPADS });
  const said = async (what) => {
    const line = () => printed.find((text) => text.includes(`SAID ${what}`));
    await waitFor(`"${what}"; the page printed ${JSON.stringify(printed)}`, () => line() !== undefined, 10_000);
    say(line());
    return line();
  };
  const touch = (type, ...points) =>
    page("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
  const tap = async (x, y) => {
    await touch("touchStart", [x, y]);
    await sleep(80);
    await touch("touchEnd");
  };
  const drag = async (from, to) => {
    await touch("touchStart", from);
    for (let step = 1; step <= 10; step++) {
      await sleep(30);
      await touch("touchMove", from.map((at, axis) => at + ((to[axis] - at) * step) / 10));
    }
  };
  const highest = async () => {
    let top = -Infinity;
    for (let look = 0; look < 20; look++) {
      top = Math.max(top, own(await status()).position[1]);
      await sleep(50);
    }
    return top;
  };

  await page("Page.navigate", { url: `${url}/?join` });
  let now = await waitFor("the join", (s) => s.joined && own(s) && s.frames > 60, 45_000);
  await said("touch true mouse false keyboard false");
  const [, x, y] = /jump (\S+) (\S+)/.exec(await said("jump"));
  await sleep(1500);

  // Walk with the thumbstick, and see it on the screen.
  let start = own(await status()).position;
  await drag([150, 290], [150, 220]);
  await sleep(1000);
  result.screenshot = await screenshot("touch.png");
  await touch("touchEnd");
  await sleep(300);
  now = await status();
  result.touchWalked = flat(start, own(now).position);
  say(`walked ${result.touchWalked.toFixed(1)} studs by thumbstick`);
  await said("last Touch");
  await said("heard 512 true 3");
  now = await status();
  result.soundTime = now.soundTime;
  result.sounds = now.sounds;
  say(`${now.sounds} sounds heard, ${now.soundTime.toFixed(1)} s of them`);

  // Jump with the button.
  let ground = own(now).position[1];
  await tap(Number(x), Number(y));
  result.touchJumped = (await highest()) - ground;
  say(`jumped ${result.touchJumped.toFixed(1)} studs by the button`);

  // Turn the camera with a finger, then spread two.
  let before = heading((await status()).camera);
  await drag([600, 200], [450, 200]);
  await touch("touchEnd");
  await sleep(200);
  result.touchTurned = between(before, heading((await status()).camera));
  say(`the camera turned ${result.touchTurned.toFixed(0)} degrees by finger`);
  await touch("touchStart", [500, 200], [560, 200]);
  for (let step = 1; step <= 10; step++) {
    await sleep(30);
    await touch("touchMove", [500 - step * 3, 200], [560 + step * 3, 200]);
  }
  await touch("touchEnd");
  await said("pinched true");

  // Press a button of the game's, then type in its text box: the page's own box has the
  // keyboard, and what comes into it goes to the game's.
  await tap(400, 100);
  await said("pressed Touch");
  await tap(400, 40);
  await said("focused");
  if ((await evaluate("document.activeElement.id")) !== "typing") throw new Error("no keyboard came up");
  await page("Input.insertText", { text: "helo" });
  await sleep(100);
  const press = async (key, code) => {
    const which = { key, code, windowsVirtualKeyCode: key === "Enter" ? 13 : 8 };
    await page("Input.dispatchKeyEvent", { type: "rawKeyDown", ...which });
    if (key === "Enter") await page("Input.dispatchKeyEvent", { type: "char", ...which, text: "\r" });
    await page("Input.dispatchKeyEvent", { type: "keyUp", ...which });
    await sleep(100);
  };
  await press("Backspace", "Backspace");
  await page("Input.insertText", { text: "lo you" });
  await sleep(100);
  await press("Enter", "Enter");
  await said('typed "hello you" true');
  await sleep(500);
  if ((await evaluate("document.activeElement.id")) !== "canvas") throw new Error("the keyboard stayed up");

  // The gamepad: its stick, its button, its other stick, and its motors.
  await evaluate("window.plugIn()");
  await said("gamepad Gamepad1 ButtonA");
  await sleep(300);
  if ((await evaluate("window.testShakes[0]")) !== 0.5) throw new Error("the gamepad did not shake");
  start = own(await status()).position;
  await evaluate("window.testPad.axes[1] = -1");
  await sleep(1200);
  await evaluate("window.testPad.axes[1] = 0");
  await sleep(300);
  now = await status();
  result.padWalked = flat(start, own(now).position);
  say(`walked ${result.padWalked.toFixed(1)} studs by gamepad`);
  await said("last Gamepad1");
  ground = own(now).position[1];
  await evaluate("window.testPad.buttons[0].value = 1");
  await sleep(100);
  await evaluate("window.testPad.buttons[0].value = 0");
  result.padJumped = (await highest()) - ground;
  say(`jumped ${result.padJumped.toFixed(1)} studs by gamepad`);
  before = heading((await status()).camera);
  await evaluate("window.testPad.axes[2] = 1");
  await sleep(400);
  await evaluate("window.testPad.axes[2] = 0");
  await sleep(200);
  result.padTurned = between(before, heading((await status()).camera));
  say(`the camera turned ${result.padTurned.toFixed(0)} degrees by gamepad`);
  await evaluate("window.testPad = null");
  await said("gone Gamepad1");
}

drive("DEVICES", chrome, workDir, play).then(() => process.exit(0));
