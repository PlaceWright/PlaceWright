// The page's keyboard, mouse, fingers, gamepads and sensors, handed to the client, and
// what the client asks of them: the pointer held or hidden, the on-screen keyboard, and
// gamepads that shake.

// Nothing before the caret, so that there is always something for Backspace to delete.
const EMPTY = "\u200b";
// The keys that, with Control or Command, edit a box.
const EDITS = new Set(["a", "y", "z", "backspace", "delete", "enter"]);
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
  // The keys that went down with Command held: a Mac does not tell when they come up.
  const commanded = new Set();
  const key = (down) => (event) => {
    // What an input method takes is its own. One let go of never is.
    if (down && (event.isComposing || event.keyCode === 229)) return;
    if (menu.takes(event, down)) return;
    // While the player types on the screen the letters come from the box.
    if (box.takes(event)) return;
    if (event.code) devices.found("keyboard");
    if (event.metaKey && down && event.key !== "Meta") commanded.add(event.code);
    if (event.key === "Meta" && !down) {
      for (const code of commanded) client.key(code, false);
      commanded.clear();
    }
    const asks = event.ctrlKey || event.metaKey;
    // The browser keeps its own shortcuts: with Control or Meta held, and F5 and F12.
    let own = asks || event.code === "F5" || event.code === "F12";
    if (box.isUp()) {
      const name = event.key.toLowerCase();
      if (down && asks && (name === "c" || name === "x")) box.ready();
      // These would change the page's box, which is the client's to do to the game's.
      if (asks && EDITS.has(name)) own = false;
      // An accent waits for its letter.
      if (name === "dead") own = true;
    }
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

/** What the page's box is for each `TextInputType`, by number: its type, the keyboard it
 * asks for, what the browser may fill in, and which letters begin as capitals. */
const PLAIN = ["text", "text", "off", "none"];
const KINDS = [
  ["text", "text", "off", "sentences"],
  PLAIN,
  ["text", "numeric", "off", "none"],
  ["text", "email", "off", "none"],
  ["text", "tel", "off", "none"],
  ["password", "text", "off", "none"],
  PLAIN,
  PLAIN,
  ["text", "numeric", "one-time-code", "none"],
  ["password", "text", "off", "none"],
  PLAIN,
  ["text", "text", "off", "characters"],
];
// What the return key says, by the number of the `ReturnKeyType`.
const RETURNS = ["", "done", "go", "next", "search", "send"];

/** The box, unseen, that has the focus while a text box of the game's is typed in. A
 * browser gives such a box alone an on-screen keyboard, an input method and the events of
 * the clipboard; what comes of them is handed to the client, which has the text. */
function typingBox(canvas, client) {
  const input = document.createElement("input");
  input.id = "typing";
  input.type = "text";
  input.spellcheck = false;
  input.setAttribute("aria-hidden", "true");
  input.tabIndex = -1;
  document.body.append(input);
  let seen = "";
  const empty = () => { input.value = EMPTY; seen = EMPTY; };
  const press = (code) => { client.key(code, true); client.key(code, false); };
  // Whether the letters come from the box and not from the keys: a keyboard on the screen
  // corrects and composes words as it goes, and names few of its keys.
  let onScreen = false;
  // Whether an input method composes, and whether the game took what it composed already.
  let composing = false;
  let dropped = false;
  let session = 0;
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
  input.addEventListener("compositionstart", () => { composing = true; });
  input.addEventListener("input", (event) => {
    if (onScreen || !composing) {
      changed();
      if (!composing) empty();
      return;
    }
    if (dropped) return;
    // The box holds what is composed after what is always in it.
    const text = event.data ?? "";
    const from = Math.max(0, input.value.indexOf(text));
    const place = (at) => Math.min(Math.max((at ?? input.value.length) - from, 0), text.length);
    client.compose(text, place(input.selectionStart), place(input.selectionEnd));
  });
  input.addEventListener("compositionend", (event) => {
    if (!onScreen && !dropped) client.commit(event.data ?? "");
    composing = false;
    empty();
  });
  // A browser lets a page at the clipboard without asking the player in these events.
  const copying = (take) => (event) => {
    const text = take();
    // With nothing selected the clipboard keeps what it has.
    if (text !== undefined) {
      event.clipboardData.setData("text/plain", text);
      event.preventDefault();
    }
    empty();
  };
  input.addEventListener("copy", copying(() => client.copied()));
  input.addEventListener("cut", copying(() => client.cut()));
  input.addEventListener("paste", (event) => {
    client.paste(event.clipboardData.getData("text/plain"));
    event.preventDefault();
  });
  const isUp = () => document.activeElement === input;
  let fittedTo = "";
  // Makes the box like the game's.
  const fit = ([kind, key, , editable]) => {
    const now = `${kind} ${key} ${editable}`;
    if (now === fittedTo) return;
    fittedTo = now;
    const [type, mode, fill, capitals] = KINDS[kind] ?? PLAIN;
    input.type = type;
    // One that only shows its text brings no keyboard up.
    input.inputMode = editable ? mode : "none";
    input.autocomplete = fill;
    input.autocapitalize = capitals;
    input.setAttribute("autocorrect", kind === 0 ? "on" : "off");
    input.enterKeyHint = RETURNS[key] ?? "";
  };
  // Where each finger came down, by its number, if on a text box.
  const down = new Map();
  let openedAt = 0;
  let covered = 0;
  const open = (like, byFinger) => {
    // One that has the focus already brings no keyboard up again.
    if (byFinger && isUp() && covered === 0) input.blur();
    onScreen = byFinger;
    dropped = false;
    fit(like);
    empty();
    input.focus({ preventScroll: true });
    openedAt = performance.now();
  };
  const close = () => {
    if (covered > 0) client.screen_keyboard(0, 0);
    covered = 0;
    canvas.focus({ preventScroll: true });
  };
  // Puts the box where the game's caret is, which is where an input method lists what
  // there is to choose from.
  const follow = ([left, top, , height]) => {
    if (onScreen || left === undefined) return;
    const box = canvas.getBoundingClientRect();
    const within = (at, most) => `${Math.min(Math.max(at, 0), Math.max(most - 1, 0))}px`;
    input.style.left = within(box.left + left, window.innerWidth);
    input.style.top = within(box.top + top, window.innerHeight - height);
    input.style.height = `${height}px`;
  };
  const unfollow = () => { input.style.left = input.style.top = input.style.height = ""; };
  return {
    isUp,
    /** Whether a key's event is the box's to turn into text. */
    takes(event) {
      if (!isUp() || !onScreen || event.ctrlKey || event.metaKey) return false;
      return event.key === "Backspace" || event.key === "Unidentified" || [...event.key].length === 1;
    },
    /** Readies the box for a key that copies or cuts: some browsers do neither where
     * nothing is selected. */
    ready() {
      const text = client.copied();
      if (text === undefined || composing) return;
      input.value = seen = text;
      input.select();
    },
    began(id, x, y) {
      if (client.text_box_at(x, y)) down.set(id, true);
    },
    // The keyboard comes up only when asked for while the tap is heard.
    ended(id, x, y) {
      const like = down.delete(id) && client.text_box_at(x, y);
      if (like) { unfollow(); open(like, true); }
    },
    /** After a frame: whether the game still types, where its caret is, and what the
     * keyboard covers. */
    settle() {
      const own = client.text_box();
      if (!own) {
        // The game hears of a tap in the next frame.
        if (isUp() && performance.now() - openedAt > 250) close();
        return;
      }
      // A script, a click or a gamepad began it, or the canvas was clicked.
      if (!isUp()) {
        if (!document.hasFocus()) return;
        const byTouch = window.matchMedia("(pointer: coarse)").matches;
        if (byTouch) unfollow();
        open(own, byTouch);
      }
      fit(own);
      if (own[4] !== session) {
        session = own[4];
        if (composing && !onScreen) {
          // The game has what was composed. A box that loses the focus ends it.
          dropped = true;
          input.blur();
          open(own, false);
        }
      }
      follow(own.slice(5));
      const view = window.visualViewport;
      if (!view || !onScreen) return;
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
