// The page's keyboard, mouse, fingers, gamepads and sensors, handed to the client, and
// what the client asks of them: the pointer held or hidden, the on-screen keyboard, and
// gamepads that shake.

// Nothing before the caret, so that there is always something for Backspace to delete.
const EMPTY = "\u200b";
// How long one turn of a gamepad's motors lasts, and when the next is asked for.
const TURN_MS = 5000;
const AGAIN_MS = 4000;

const scale = () => window.devicePixelRatio || 1;

/** Listens to every device for as long as the page is open. Returns what is to be done
 * before and after each frame. The core `menu` has first say of a key. */
export function listen(canvas, client, menu, screen) {
  const box = typingBox(canvas, client);
  const devices = tellDevices(client);
  keys(client, box, devices, menu);
  const pointer = holdPointer(canvas, client, menu, screen);
  mouse(canvas, client, pointer);
  fingers(canvas, client, box);
  sensors(client, devices);
  window.addEventListener("blur", () => client.focus(false));
  window.addEventListener("focus", () => client.focus(true));
  const pads = gamepads(client);
  return {
    before: () => pads.read(),
    after: () => {
      pointer.settle();
      box.settle();
      pads.shake();
    },
  };
}

/** Tells the client what there is to play with, and again when more is found out. */
function tellDevices(client) {
  const is = (query) => window.matchMedia(query).matches;
  const touch = is("(pointer: coarse)");
  const mouse = is("(any-pointer: fine)");
  // A page cannot ask whether there is a keyboard, so on a phone it waits for a key.
  const has = { keyboard: mouse || !touch, sensors: false };
  const tell = () =>
    client.devices(has.keyboard, mouse, touch, touch || navigator.maxTouchPoints > 0, has.sensors);
  tell();
  return {
    found(what) {
      if (has[what]) return;
      has[what] = true;
      tell();
    },
  };
}

/** The keyboard, heard on the whole window. */
function keys(client, box, devices, menu) {
  const key = (down) => (event) => {
    if (menu.takes(event, down)) return;
    // While the player types on the screen the letters come from the box.
    if (box.takes(event)) return;
    if (event.code) devices.found("keyboard");
    // The browser keeps its own shortcuts: with Control or Meta held, and F5 and F12.
    const own = event.ctrlKey || event.metaKey || event.code === "F5" || event.code === "F12";
    // It goes in and out of fullscreen, which the game does not hear.
    if (event.code === "F11") return;
    // An on-screen keyboard names its keys and gives no code.
    if (client.key(event.code || event.key, down) && !own) event.preventDefault();
    // A key that types is named by the character; the others have longer names.
    const typed = down && !event.ctrlKey && !event.metaKey && [...event.key].length === 1;
    if (typed) client.text(event.key);
  };
  window.addEventListener("keydown", key(true));
  window.addEventListener("keyup", key(false));
}

/** The mouse, heard on the canvas and in its pixels. */
function mouse(canvas, client, pointer) {
  canvas.addEventListener("mousedown", (event) => {
    canvas.focus();
    client.button(event.button, true);
    event.preventDefault();
  });
  // A button let go outside the canvas still comes up.
  window.addEventListener("mouseup", (event) => client.button(event.button, false));
  window.addEventListener("mousemove", (event) => {
    if (pointer.letGo()) return;
    const [x, y] = onCanvas(canvas, event);
    const s = scale();
    client.pointer_moved(x, y, event.movementX * s, event.movementY * s, pointer.locked());
  });
  canvas.addEventListener("wheel", (event) => {
    // Fingers that spread on a trackpad come as a wheel with Control held.
    if (event.ctrlKey) client.pinch(event.deltaY);
    else client.wheel(event.deltaY, event.deltaMode);
    event.preventDefault();
  }, { passive: false });
  canvas.addEventListener("contextmenu", (event) => event.preventDefault());
}

function onCanvas(canvas, at) {
  const box = canvas.getBoundingClientRect();
  return [(at.clientX - box.left) * scale(), (at.clientY - box.top) * scale()];
}

/** Fingers that came onto the canvas, wherever they go. */
function fingers(canvas, client, box) {
  const phases = { touchstart: 0, touchmove: 1, touchend: 2, touchcancel: 3 };
  for (const [name, phase] of Object.entries(phases)) {
    canvas.addEventListener(name, (event) => {
      for (const touch of event.changedTouches) {
        const [x, y] = onCanvas(canvas, touch);
        client.touch(touch.identifier, phase, x, y);
        if (phase === 0) box.began(touch.identifier, x, y);
        if (phase === 2) box.ended(touch.identifier, x, y);
      }
      // Neither scrolls or zooms the page, nor comes again as a mouse.
      if (event.cancelable) event.preventDefault();
    }, { passive: false });
  }
}

/** The box, unseen, that brings the on-screen keyboard up when a text box of the game is
 * tapped, and what is typed into it. */
function typingBox(canvas, client) {
  const input = document.createElement("input");
  input.id = "typing";
  input.type = "text";
  input.autocomplete = "off";
  input.autocapitalize = "none";
  input.spellcheck = false;
  input.setAttribute("aria-hidden", "true");
  input.tabIndex = -1;
  document.body.append(input);
  let seen = "";
  const empty = () => { input.value = EMPTY; seen = EMPTY; };
  const press = (code) => { client.key(code, true); client.key(code, false); };
  // What is typed is told as what changed: a keyboard that corrects a word takes back
  // what it typed of it and types it again.
  const changed = () => {
    const before = [...seen];
    const now = [...input.value];
    let same = 0;
    while (same < before.length && same < now.length && before[same] === now[same]) same++;
    for (let left = before.length - same; left > 0; left--) press("Backspace");
    client.text(now.slice(same).join(""));
    seen = input.value;
  };
  input.addEventListener("input", (event) => {
    changed();
    if (!event.isComposing) empty();
  });
  input.addEventListener("compositionend", empty);
  const isUp = () => document.activeElement === input;
  // Where each finger came down, by its number, if on a text box.
  const down = new Map();
  let openedAt = 0;
  let covered = 0;
  const open = () => {
    empty();
    input.focus({ preventScroll: true });
    openedAt = performance.now();
  };
  const close = () => {
    covered = 0;
    client.screen_keyboard(0, 0);
    canvas.focus({ preventScroll: true });
  };
  return {
    /** Whether a key's event is the box's to turn into text. */
    takes(event) {
      const own = event.key === "Backspace" || event.key === "Unidentified" || event.key === "Process";
      return isUp() && !event.ctrlKey && !event.metaKey && (own || [...event.key].length === 1);
    },
    began(id, x, y) {
      if (client.text_box_at(x, y)) down.set(id, true);
    },
    // The keyboard comes up only when asked for while the tap is heard.
    ended(id, x, y) {
      if (down.delete(id) && client.text_box_at(x, y)) open();
    },
    /** After a frame: whether the game still types, and what the keyboard covers. */
    settle() {
      if (!isUp()) return;
      // The game hears of the tap in the next frame.
      if (!client.typing() && performance.now() - openedAt > 250) return close();
      const view = window.visualViewport;
      if (!view) return;
      const box = canvas.getBoundingClientRect();
      const top = view.offsetTop + view.height - box.top;
      const over = Math.max(0, box.height - top);
      const now = over > 80 ? over : 0;
      if (now === covered) return;
      const went = covered > 0 && now === 0;
      covered = now;
      client.screen_keyboard(top * scale(), now * scale());
      // A player who puts the keyboard away has done typing.
      if (went) { press("Escape"); close(); }
    },
  };
}

/** How a phone or a tablet is moved and turned, where the browser tells without asking
 * the player first. */
function sensors(client, devices) {
  window.addEventListener("devicemotion", ({ acceleration: by }) => {
    if (by?.x == null) return;
    devices.found("sensors");
    client.accelerated(by.x, by.y, by.z);
  });
  window.addEventListener("deviceorientation", ({ alpha, beta, gamma }) => {
    if (beta == null || gamma == null) return;
    devices.found("sensors");
    client.turned(alpha ?? 0, beta, gamma);
  });
}

/** Gamepads: read whole before each frame, since a browser has no events for them. */
function gamepads(client) {
  // When each gamepad's motors were last asked to turn, and how hard.
  const shaking = new Map();
  const list = () => navigator.getGamepads?.() ?? [];
  const turn = (index, strong, weak) => {
    const motors = list()[index]?.vibrationActuator;
    if (!motors) return;
    const asked = strong > 0 || weak > 0
      ? motors.playEffect("dual-rumble", { duration: TURN_MS, strongMagnitude: strong, weakMagnitude: weak })
      : motors.reset?.();
    // A browser that cannot leaves the gamepad still.
    Promise.resolve(asked).catch(() => {});
  };
  return {
    read() {
      const pads = list();
      for (let index = 0; index < 8; index++) {
        const pad = pads[index];
        // Which button is which is known only of the standard layout.
        if (pad?.connected && pad.mapping === "standard") {
          const buttons = Float32Array.from(pad.buttons, (button) => button.value);
          client.pad(index, pad.id, Boolean(pad.vibrationActuator), buttons, Float32Array.from(pad.axes));
        } else {
          client.pad_gone(index);
          shaking.delete(index);
        }
      }
    },
    shake() {
      const asked = client.rumble();
      const now = performance.now();
      for (let at = 0; at < asked.length; at += 3) {
        const [index, strong, weak] = asked.subarray(at, at + 3);
        turn(index, strong, weak);
        if (strong > 0 || weak > 0) shaking.set(index, { at: now, strong, weak });
        else shaking.delete(index);
      }
      for (const [index, how] of shaking) {
        if (now - how.at < AGAIN_MS) continue;
        how.at = now;
        turn(index, how.strong, how.weak);
      }
    },
  };
}

/** The pointer: locked while scripts hold it, and hidden or shown as they ask.
 *
 * A browser locks it only soon after a click or a key, so one that refused, as when the
 * wheel alone went to first person, is asked again at the next. Until then the pointer is
 * hidden and its movement still counts. A player who takes it back with Escape, or by
 * leaving the page, has the page's pointer and turns nothing until they click; the core
 * menu, if there is one, opens for that Escape, which the page does not hear. */
function holdPointer(canvas, client, menu, screen) {
  const locked = () => document.pointerLockElement === canvas;
  // Whether scripts held it after the last frame, and whether the player took it back.
  let held = false;
  let had = false;
  let letGo = false;
  // Whether the page itself is giving the lock back.
  let freeing = false;
  const free = () => {
    freeing = true;
    document.exitPointerLock();
  };
  const ask = () => {
    if (!held || locked()) return;
    try {
      Promise.resolve(canvas.requestPointerLock?.()).catch(() => {});
    } catch {}
  };
  document.addEventListener("pointerlockchange", () => {
    if (locked()) {
      had = true;
      letGo = false;
      // Scripts may have freed it before the browser gave it.
      if (!held) free();
    } else {
      const taken = held && had && !freeing;
      had = false;
      freeing = false;
      // Going in or out of fullscreen takes the lock too, and the player did not ask.
      letGo = taken && !screen.changing();
      if (taken && !letGo) ask();
      // A page left for another loses it as well, and no menu is wanted there.
      if (letGo && document.hasFocus()) menu.open();
    }
  });
  canvas.addEventListener("mousedown", ask);
  window.addEventListener("keydown", (event) => {
    if (!letGo && event.key !== "Escape") ask();
  });
  const worn = wornPointer(client);
  let shown = null;
  return {
    locked,
    letGo: () => letGo,
    /** After a frame. */
    settle() {
      const now = client.pointer_held();
      if (now !== held) {
        held = now;
        letGo = false;
        if (held) ask();
        else if (locked()) free();
      }
      const cursor = letGo || client.pointer_shown() ? worn() : "none";
      if (cursor === shown) return;
      shown = cursor;
      // A browser that cannot wear the image has its own arrow.
      canvas.style.cursor = "default";
      canvas.style.cursor = cursor;
    },
  };
}

/** The page's pointer as the client draws it in the picture while it is held, so that it
 * looks the same and is as large, pixel for pixel, on a display of any scale. Returns what
 * gives the style's words for it. */
function wornPointer(client) {
  let drawnAs = "";
  let words = "default";
  return () => {
    const s = scale();
    const name = client.pointer_name();
    if (!name || drawnAs === `${name} ${s}`) return words;
    drawnAs = `${name} ${s}`;
    const image = client.pointer_image();
    const [width, height, ...point] = image.subarray(0, 4);
    // The style takes the point in whole pixels of the page's, so the image is moved for
    // its point to fall on one: of the next few, the nearest to a whole one of the canvas's.
    const off = (at) => Math.abs(at * s - Math.round(at * s));
    const at = point.map((on) => {
      const first = Math.ceil(on / s);
      return [1, 2, 3].map((more) => first + more).reduce((a, b) => (off(b) < off(a) ? b : a), first);
    });
    const by = point.map((on, axis) => Math.round(at[axis] * s) - on);
    const drawn = document.createElement("canvas");
    drawn.width = width + by[0];
    drawn.height = height + by[1];
    const pixels = new ImageData(Uint8ClampedArray.from(image.subarray(4)), width, height);
    drawn.getContext("2d").putImageData(pixels, by[0], by[1]);
    const url = drawn.toDataURL();
    words = `image-set(url("${url}") ${s}x) ${at[0]} ${at[1]}, default`;
    return words;
  };
}
