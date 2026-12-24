# The core menu and the window

Part of the [headless core design](../core-design.md): the menu the native player draws over a game, and whether its window fills the screen. It is `screens/menu.rs` in the player.

## What it shows

A round dark button with the PlaceWright mark in white is at the top left, 44 pixels wide in the [top bar](gui.md). It is measured in the picture's pixels, as the game's interface is, so it is always inside the bar. A click on it, or Escape, opens the menu in the middle of the dimmed game: a **Settings** tab, a **Fullscreen** row that says On or Off and is pressed to change it, **Leave** and **Resume**. Escape, Resume or the button closes it. Leave ends the run as closing the window does, so the seat is given up, and asks nothing first.

It is laid out and styled as Roblox's own core menu is, so players know it. Nothing of Roblox's is in it: no name, logo, icon or image. The mark is drawn from the three pieces of `branding/placewright.svg`.

The developer hides it with [`options.hide-core-menu`](../packager.md#the-project-file). Then there is no button, and Escape is the game's.

## What the game hears

The game goes on under the menu. `Menu::takes` is asked of every input before the game is: while the menu is open it takes all but what lets go of a key or a button, and closed it takes Escape and what is pressed on the button. While the player types in a text box Escape ends the typing and opens nothing.

As the menu opens the runtime is given `InputEvent::Menu(true)`: every key, button, finger and gamepad control held is let go of, a text box loses its focus, `GuiService.MenuIsOpen` is true and `MenuOpened` fires. `Menu(false)` fires `MenuClosed`. The pointer is free and shown meanwhile, whatever the game asked. `Runtime::take_of_bar` says how much of the top bar the button takes, 64 pixels, so `GuiService.TopbarInset`, `GetInsetArea` and a `ScreenGui` of `TopbarSafeInsets` begin after it.

## Fullscreen

F11 goes between a window and the whole screen, as in Roblox, on the loading and fault screens too and whether or not the menu is hidden. A game never hears it. The screen is filled by a borderless window on the display the window is on.

A packaged game starts as its [`options.fullscreen`](../packager.md#the-project-file) says. A place file, a run with `--host`, whose join code the window's title shows, and one with `--size` start in a window; `--fullscreen` and `--windowed` override all of these. A `--hidden` run never fills the screen. What a player changes is not kept for the next run. Scripts read it with `UserGameSettings:InFullScreen` and hear `FullscreenChanged`.

**Proposed:** F11; no question before leaving; the start in a window for `--host` and `--size`; the menu's sizes and colours.

## Not built

- The browser client has no core menu and no fullscreen of its own.
- A gamepad neither opens the menu nor moves about in it.
