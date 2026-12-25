# The core menu and the window

Part of the [headless core design](../core-design.md): the menu drawn over a game, and whether the game fills the screen, in the native player (`screens/menu.rs`) and in the [browser client](browser-client.md) (`page/menu.js`). What follows is the native player's; [what a browser changes](#in-a-browser) is below.

## What it shows

A round dark button with the PlaceWright mark in white is at the top left, 44 pixels wide in the [top bar](gui.md). It is measured in the game's pixels, as the game's interface is, so it is always inside the bar. A click on it, or Escape, opens the menu in the middle of the dimmed game: a **Settings** tab, a **Fullscreen** row that says On or Off and is pressed to change it, a **Graphics quality** row whose arrows step from Automatic through 1 to 10, a **Your look** row where the game has players [choose how they look](appearance.md#a-players-own-look), which closes the menu and opens that panel, **Leave**, **Reset** and **Resume**. Reset takes the player's health, so a new character comes, or fires the `BindableEvent` a script gave `SetCore("ResetButtonCallback")`; given false, it is not there. Escape, Resume or the button closes it. Leave ends the run as closing the window does, so the seat is given up, and asks nothing first.

It is laid out and styled as Roblox's own core menu is, so players know it. Nothing of Roblox's is in it: no name, logo, icon or image. The mark is drawn from the three pieces of `branding/placewright.svg`.

The developer hides it with [`options.hide-core-menu`](../packager.md#the-project-file). Then there is no button, and Escape is the game's.

A script that sets `TopbarEnabled` to false with `StarterGui:SetCore` takes the button away; Escape still opens the menu. `Menu::allow` is told of both each frame.

## What the game hears

The game goes on under the menu. `Menu::takes` is asked of every input before the game is: while the menu is open it takes all that is the player's play (`InputEvent::is_play`), which is all but what lets go of a key or a button, and closed it takes Escape and what is pressed on the button. While the player types in a text box Escape ends the typing and opens nothing.

As the menu opens the runtime is given `InputEvent::Menu(true)`: every key, button, finger and gamepad control held is let go of, a text box loses its focus, `GuiService.MenuIsOpen` is true and `MenuOpened` fires. `Menu(false)` fires `MenuClosed`. The pointer is free and shown meanwhile, whatever the game asked. `Runtime::take_of_bar` says how much of the top bar the button takes, 64 pixels, so `GuiService.TopbarInset`, `GetInsetArea` and a `ScreenGui` of `TopbarSafeInsets` begin after it.

## Fullscreen

F11 goes between a window and the whole screen, as in Roblox, on the loading and fault screens too and whether or not the menu is hidden. A game never hears it. The screen is filled by a borderless window on the display the window is on.

A packaged game starts as its [`options.fullscreen`](../packager.md#the-project-file) says. A place file, a run with `--host`, whose join code the window's title shows, and one with `--size` start in a window; `--fullscreen` and `--windowed` override all of these. A `--hidden` run never fills the screen. What a player changes is not kept for the next run. Scripts read it with `UserGameSettings:InFullScreen` and hear `FullscreenChanged`.

## Graphics quality

The row sets the [quality level](rendering.md#quality-levels) the picture is drawn at from the next frame on. It starts as `--quality` says, or Automatic, which starts from the level now drawn. What a player picks is not kept for the next run. Scripts read it as `UserGameSettings.SavedQualityLevel` and hear it change, and may not set it, as in Roblox.

## In a browser

The page has the menu once a game is joined, and not in the static scene of a pack. It is elements of the page over the canvas, laid out as the native player draws it, and tells the module when it opens (`menu`) and when the page fills the screen (`fullscreen`), which tells the runtime as the native player does. `options.hide-core-menu` leaves it out, and `options.fullscreen` says how the game starts; a pack that holds no game, as in development, starts in the page. What differs:

- **By touch** the menu names no keys.
- **Fullscreen** may be asked for only as the player presses something, so a game that starts fullscreen fills the screen at the first click, tap or key. Where a page may not fill the screen at all, as on an iPhone, the menu has no Fullscreen row. The browser's own fullscreen counts as on, and only the browser can leave it.
- **Escape** is kept by the browser to free a held pointer and to leave fullscreen, and the page is not told of it. So the menu opens when the pointer or fullscreen goes without the page having asked. Where the browser already lets the page have Escape (the `keyboard-lock` permission) it is locked in fullscreen and reaches the page; the page never has the player asked for it.
- **F11** is the page's in a window. In fullscreen a browser may keep it, and the menu then opens as for Escape.
- **Leave** closes the connection, leaves fullscreen and shows **You left the game** with a **Rejoin** button, which loads the page again: a page cannot close its own tab.
- **A teleport** closes the menu, and fullscreen stays.

`tests/browser/menu.mjs` plays it in Chrome, but for a teleport, a browser that lets the page have Escape, and the keys a browser keeps, which DevTools cannot press.

**Proposed:** one row for the quality, with Automatic below 1; the row for the player's look; F11; no question before leaving; the start in a window for `--host` and `--size`; the menu's sizes and colours; in a browser, fullscreen at the first press, the menu that opens for an Escape the browser kept, and the words after leaving.

## Not built

- A gamepad neither opens the menu nor moves about in it.
