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
import { HEIGHT, WIDTH, between, drive, flat, heading, own, sleep } from "./driver.mjs";

const [url, chrome, workDir] = process.argv.slice(2);
const other = (s) => s.characters.find((c) => !c.local && c.position);
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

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

async function play({ page, status, waitFor, key, mouse, screenshot, say, result }) {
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
  const shot = await screenshot("mixed-session.png");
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
  const turned = between(before, heading(now.camera));
  result.turned = turned;
  say(`the camera turned ${turned.toFixed(0)} degrees`);
  result.otherMoved = Math.max(...otherSeen.map((p) => distance(p, otherSeen[0])));
  say(`${otherName} moved ${result.otherMoved.toFixed(1)} studs while watched`);

  // The same user after a reload.
  await page("Page.reload");
  now = await waitFor("the join after the reload", (s) => s.joined && s.user > 0, 45_000);
  result.userAfterReload = now.user;
  say(`after a reload, user ${now.user}`);
}

drive("MIXED", chrome, workDir, play).then(() => process.exit(0));
