// The core menu over the game, and whether the page fills the screen. Both look and work
// as the native player's do, as far as a browser lets a page.

/** Whether the page fills the screen. F11 goes in and out of it, on the loading screen
 * too. `heard` is told when it changes, and whether the page asked for that. */
export function fillScreen(heard) {
  const page = document.documentElement;
  // The browser's own fullscreen, which a page sees and cannot leave.
  const browsers = window.matchMedia("(display-mode: fullscreen)");
  const can = document.fullscreenEnabled === true;
  const is = () => document.fullscreenElement !== null || browsers.matches;
  let asked = false;
  // When the page last went in or out by itself.
  let askedAt = -Infinity;
  const done = () => {
    asked = false;
    askedAt = performance.now();
  };
  let was = is();
  // How the game wants a hand-held screen held, as a number of `Enum.ScreenOrientation`.
  // Only a page that fills the screen may ask for it, and not every browser does as asked.
  let way = 4;
  const hold = () => {
    const held = window.screen.orientation;
    if (way === 4) held?.unlock?.();
    else if (is()) held?.lock?.(way === 3 ? "portrait" : "landscape").catch(() => {});
  };
  const enter = async () => {
    asked = true;
    try {
      await page.requestFullscreen({ navigationUI: "hide" });
      // Where the browser already lets the page have Escape, it reaches the game and
      // does not leave fullscreen. A browser that would ask the player first is let be.
      const may = await navigator.permissions?.query({ name: "keyboard-lock" }).catch(() => null);
      if (may?.state === "granted") await navigator.keyboard?.lock(["Escape"]);
    } catch {
      // Refused: the page stays as it is.
    }
    done();
  };
  const leave = async () => {
    asked = true;
    navigator.keyboard?.unlock?.();
    await document.exitFullscreen().catch(() => {});
    done();
  };
  const changed = () => {
    const now = is();
    if (now === was) return;
    was = now;
    if (now) hold();
    heard(now, screen.changing());
  };
  document.addEventListener("fullscreenchange", changed);
  browsers.addEventListener("change", changed);
  const screen = {
    can,
    is,
    /** Whether the page itself is going in or out of fullscreen, or just has: a browser
     * may tell of it, and takes a held pointer away for it, a moment after. */
    changing: () => asked || performance.now() - askedAt < 500,
    toggle() {
      screen.firstPress = null;
      if (document.fullscreenElement) leave();
      else if (can && !browsers.matches) enter();
    },
    leave() {
      screen.firstPress = null;
      if (document.fullscreenElement) leave();
    },
    /** The game wants the screen held this way from now on. */
    hold(wanted) {
      if (wanted === way) return;
      way = wanted;
      hold();
    },
    /** Fills the screen at the player's first press, before which no browser lets a page. */
    atFirstPress() {
      if (!can || is()) return;
      screen.firstPress = () => {
        if (navigator.userActivation?.isActive === false) return;
        screen.firstPress = null;
        if (!is()) enter();
      };
    },
    firstPress: null,
  };
  for (const name of ["mousedown", "touchend", "keydown"]) {
    window.addEventListener(name, (event) => {
      // Neither F11, which asks by itself, nor what the browser takes for its own.
      const own = event.key === "F11" || event.key === "Escape" || event.ctrlKey || event.metaKey;
      if (!own) screen.firstPress?.();
    }, true);
  }
  window.addEventListener("keydown", (event) => {
    if (event.key !== "F11") return;
    // The browser's own fullscreen is the browser's to leave.
    if (!can || browsers.matches && !document.fullscreenElement) return;
    event.preventDefault();
    if (!event.repeat) screen.toggle();
  }, true);
  return screen;
}

/** The core menu. `playing` is whether the game is in sight, and `leave` leaves it. Where
 * the developer hid the menu there is none, and the game has every key. */
export function coreMenu(canvas, client, screen, { playing, leave }) {
  const button = document.getElementById("core-menu-button");
  const box = document.getElementById("core-menu");
  if (!client.has_menu()) {
    button.remove();
    box.remove();
    client.fullscreen(screen.is());
    return {
      isOpen: () => false, takes: () => false, open() {}, close() {}, gone() {}, after() {},
      filled: (is) => client.fullscreen(is),
    };
  }
  const row = document.getElementById("core-menu-fullscreen");
  const state = document.getElementById("core-menu-state");
  const level = document.getElementById("core-menu-quality");
  const [lower, higher] = ["down", "up"].map((id) => document.getElementById(`core-menu-quality-${id}`));
  const drawn = (quality) => {
    level.textContent = quality === 0 ? "Automatic" : String(quality);
    lower.disabled = quality === 0;
    higher.disabled = quality === 10;
  };
  drawn(client.quality());
  lower.addEventListener("click", () => drawn(client.step_quality(false)));
  higher.addEventListener("click", () => drawn(client.step_quality(true)));
  let isOpen = false;
  let gone = false;
  // Whose Escape is, while it is down: the menu's or the game's.
  let escapeIsOurs = null;
  // When the browser kept an Escape for itself and the menu opened for it.
  let openedFor = -Infinity;
  const set = (open) => {
    if (gone || open === isOpen) return;
    isOpen = open;
    box.hidden = !open;
    client.menu(open);
    (open ? box : canvas).focus({ preventScroll: true });
  };
  const filled = (is) => {
    client.fullscreen(is);
    state.textContent = is ? "On" : "Off";
  };
  filled(screen.is());
  row.hidden = !screen.can;
  button.hidden = false;
  // The keyboard stays the game's when the button is pressed.
  button.addEventListener("mousedown", (event) => event.preventDefault());
  button.addEventListener("click", () => set(!isOpen));
  row.addEventListener("click", () => screen.toggle());
  document.getElementById("core-menu-resume").addEventListener("click", () => set(false));
  document.getElementById("core-menu-leave").addEventListener("click", () => leave());
  const reset = document.getElementById("core-menu-reset");
  reset.addEventListener("click", () => {
    set(false);
    client.reset_character();
  });
  const look = document.getElementById("core-menu-look");
  look.addEventListener("click", () => {
    set(false);
    client.choose_look();
  });
  for (const over of [button, box]) {
    over.addEventListener("contextmenu", (event) => event.preventDefault());
    // The page is not zoomed under the game.
    over.addEventListener("wheel", (event) => event.preventDefault(), { passive: false });
  }
  return {
    isOpen: () => isOpen,
    /** Whether a key's event is the menu's and not the game's. */
    takes(event, down) {
      if (gone) return false;
      if (event.key !== "Escape") return isOpen && down;
      if (!down) {
        const ours = escapeIsOurs ?? false;
        escapeIsOurs = null;
        return ours;
      }
      if (escapeIsOurs !== null) return escapeIsOurs;
      // While the player types in the game, Escape ends that.
      escapeIsOurs = isOpen || (playing() && !client.typing());
      // One the menu has opened for already is still down, or comes late.
      const seen = event.repeat || performance.now() - openedFor < 300;
      if (escapeIsOurs && !seen) set(!isOpen);
      return escapeIsOurs;
    },
    /** The browser kept an Escape for itself, to free the pointer or to leave fullscreen,
     * and the page hears only of that. */
    open() {
      if (isOpen || !playing()) return;
      openedFor = performance.now();
      set(true);
    },
    close: () => set(false),
    /** After each frame: the game's scripts may take the button and the reset away. */
    after() {
      if (gone) return;
      button.hidden = !client.has_menu_button();
      reset.hidden = !client.can_reset();
      look.hidden = !client.offers_look();
    },
    /** The game has gone, and the menu with it. */
    gone() {
      set(false);
      gone = true;
      button.remove();
      box.remove();
    },
    filled,
  };
}
