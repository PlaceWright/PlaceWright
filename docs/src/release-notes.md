# Release notes

## 0.2.0

**[Try a demo](https://placewright.dev/demos.html):** two games made with PlaceWright, to play in your browser or download.

**New**

- **Make your game an [Android app](https://placewright.dev/android.html),** for the single-player game and for the client of a hosted one. Hand out the APK, or publish on Google Play. You need no Android tools: the wizard has an **Android** step that leads you through all of it, makes the icon, screenshots and privacy policy, and uploads each new version for you.
- **Sell through Google Play** in the Android app. PayPal stays for players on other devices, and one game can use both. See [Selling things](https://placewright.dev/purchases.html).
- **Run your server from a web page.** The [admin panel](https://placewright.dev/admin-panel.html) shows who is playing, how the servers are doing, what was sold and the log. Kick and ban players, start and stop servers, edit saved data and change settings. [Try it with a made-up game](https://placewright.dev/admin-demo/).
- **Players can [delete their account](https://placewright.dev/deleting-accounts.html)** in the game or on a page of your server, and what your game saved about them goes with it. See what your own scripts have to do for that.
- **The server shows your [privacy policy](https://placewright.dev/hosting.html#your-privacy-policy),** and the game's menu opens it.

**Better**

- The wizard has a new font, is easier to read, and marks what you have to click.
- A server says plainly, as it starts, where players join, where the admin panel is and which PlaceWright it runs.
- A place with no `Sky` has a night, character limbs are drawn smooth as in Studio, and a `Head` with a `SpecialMesh` stays round.
- Older places that bring their own `ControlScript` and `CameraScript` keep them in place of ours.
- Instances that were never destroyed and have no parent are freed from memory too, once nothing can come to them.
- The browser client comes up faster on a second visit: files that have not changed are not sent again.
- A mesh or image whose download hangs in the browser is asked for again after 4 seconds, where its part could stay missing.
- An effect that grows a mesh little by little no longer fills the client's memory.

**Fixed**

- A kicked player who came straight back could lose their seat.
- A player sent away while their game was sending something was not told why.
- On some Linux graphics drivers parts had no colour.
- A character that fell along a wall could be thrown up as it landed.
- Old body movers in a board welded under a character did not carry it.
- Unions: a cut with a turned, round or joined negative came out wrong, a cut flush with a side could collide as if it had never been made, and parts of several colours came out in one under a `MaterialVariant`.

Thanks again to [Aguiar012](https://github.com/Aguiar012), who sent the work on limbs, heads, the night sky, older scripts and Linux colours, and the fixes to unions, movers, falls and browser downloads. [Contributions are welcome](https://placewright.dev/contributing.html).

**When you update,** build your game again, then replace the server and hand out the new client together. Keep the server's `save` folder and your `game-key`, and copy the `save` folder first: once the new server has opened it, an older one cannot.

**Known gaps**

- The builds are not signed. Windows SmartScreen may warn on the first run: choose **More info**, then **Run anyway**.
- Android has been tried on one phone. A purchase through Google Play has been tried in a single-player game, and not yet in a hosted one.
- Payments have not been tried with PayPal's real service, nor Google Login with Google's. Steam Login has been tried on Android.
- A game that a player hosts for friends still needs UDP.
- A game spread over several server machines has been tested only with every part on one computer.
- The browser client has been tested in Chrome only.
- The built-in filter is a list of English words, which people find ways round. It is not moderation.
- `IKControl`, voice chat, VR, iOS and macOS are not supported, and Roblox's platform services, such as friends, groups and badges, answer as if the player has none.
- Physics, materials and the default character are close to Studio's, not the same.
- Open only place files you trust.

Not affiliated with Roblox Corporation.

## 0.1.2

**[Try a demo](https://placewright.dev/demos.html):** two games made with PlaceWright, to play in your browser or download.

**New**

- **Games play far better on a phone.** The browser draws much faster there, picks a quality the phone can keep up with, and holds the phone in landscape while the game fills the screen. An iPhone's browser cannot fill the screen or hold landscape, so there the game is played as the phone is held. To leave landscape out, set `landscape = false` in [the project file](https://placewright.dev/project-file.html).
- **A game goes on when the graphics driver resets.** The picture is made again, in the client, the single-player game and the browser.
- **Each run keeps a log.** `log.txt`, in the folder the saves are in, says [what went wrong](https://placewright.dev/outputs.html#when-a-game-stops-or-misbehaves) if a game stopped by itself. It is never sent anywhere.
- **`?stats` on a page's address** shows [how fast the game runs](https://placewright.dev/hosting.html#when-it-runs-slowly-in-a-browser) on that device, and on which graphics card.

**Better**

- **Destroyed instances are freed from memory** once nothing in the game can reach them, so a long-running server no longer grows with all it ever destroyed.
- A server sends each player much less, most of all in a game with many moving things.
- Building a big game takes far less memory.
- Cars and other bodies on scripted springs stay steady when frames are slow.

**Fixed**

- A GUI element with a negative size disappeared. It now extends the other way, as in Studio.
- A see-through element over a draggable one stopped it from being dragged.
- An asset whose address had a space at its end, and a mesh that Roblox keeps beside its fonts, were left out of the game.
- Some unions could stop a build.
- A looped sound kept as Ogg Vorbis had a gap each time round.
- Skin could show through clothes from afar, or while a new outfit loaded.
- Water could show through the bed or at the edge of a pond.

Thanks to [Aguiar012](https://github.com/Aguiar012), who sent several of these fixes and reported the memory problem. [Contributions are welcome](https://placewright.dev/contributing.html).

**When you update,** build your game again, then replace the server and hand out the new client together. Keep the server's `save` folder and your `game-key`.

**Known gaps**

- The builds are not signed. Windows SmartScreen may warn on the first run: choose **More info**, then **Run anyway**.
- A game that a player hosts for friends still needs UDP.
- Payments have not been tried with PayPal's real service, nor Google Login with Google's. Try Steam Login yourself too before players use it.
- A game spread over several server machines has been tested only with every part on one computer.
- The browser client has been tested in Chrome only.
- The built-in filter is a list of English words, which people find ways round. It is not moderation.
- `IKControl`, voice chat, VR and macOS are not supported, and Roblox's platform services, such as friends, groups and badges, answer as if the player has none.
- Physics, materials and the default character are close to Studio's, not the same.
- Open only place files you trust.

Not affiliated with Roblox Corporation.

## 0.1.1

**[Try a demo](https://placewright.dev/demos.html):** two games made with PlaceWright, to play in your browser or download.

**New**

- **Players whose network blocks UDP can now join.** The client and the browser each fall back to a WebSocket by themselves. The server warns you when most players come that way, and names the ports to open.
- **You can host [behind Cloudflare](https://placewright.dev/hosting.html#behind-cloudflare)** or another proxy. The client now also accepts an ordinary certificate for your domain name. To accept only your game's key, as before, turn on **Locked Down** in the wizard.
- **Linux games and servers run on far more systems:** Ubuntu 20.04, Debian 10, RHEL 8 and anything newer.
- **What players write is filtered from the start.** PlaceWright comes with a list of words to hide, in English. You can [add your own, use a service or turn it off](https://placewright.dev/hosting.html#chat).
- **How players log in, and whether there is a chat, are settings of the server.** Change them in `server.toml` with no new build.

**Better**

- A browser's page keeps answering while a game loads and plays.
- A new outfit, and a tree cut by a script, show whole at once.
- A browser's tab, loading screen and login screen show your game's name.
- The files a build makes have clearer names, with no spaces.

**Fixed**

- The loading screen could stay for ever on a slow graphics card.
- A character turned by a script while it moved could lose its shape, and one shown in a `ViewportFrame` could lose its eyes.
- A player who logged in with Steam could be left without their Steam name.
- The wizard and the server now warn of an address on your own machine that Steam Login refuses.

**When you update,** build your game again, then replace the server and hand out the new client together. Keep the server's `save` folder and your `game-key`.

**Known gaps**

- The builds are not signed. Windows SmartScreen may warn on the first run: choose **More info**, then **Run anyway**.
- A game that a player hosts for friends still needs UDP.
- Payments have not been tried with PayPal's real service, nor Google Login with Google's. Try Steam Login yourself too before players use it.
- A game spread over several server machines has been tested only with every part on one computer.
- The browser client has been tested in Chrome only.
- The built-in filter is a list of English words, which people find ways round. It is not moderation.
- `IKControl`, voice chat, VR and macOS are not supported, and Roblox's platform services, such as friends, groups and badges, answer as if the player has none.
- Physics, materials and the default character are close to Studio's, not the same.
- Open only place files you trust.

Not affiliated with Roblox Corporation.

## 0.0.1

The first release of PlaceWright, a Roblox-compatible game engine. It is an early development build for trying out: expect bugs, and expect things to change.

**What it does.** Give it a Roblox place file, and it makes a standalone game that you own and host:

- a single-player game for Windows and Linux;
- a client for Windows and Linux, and a server for either, on your own machines;
- a browser client that your server gives to players.

Use the wizard, `PlaceWright.exe`, or the command, `placewright-cli`. It runs on 64-bit Windows 10 and 11.

**Known gaps**

- The builds are not signed. Windows SmartScreen may warn on the first run: choose **More info**, then **Run anyway**.
- The Linux games and servers it makes start only on the newest systems, such as Ubuntu 26.04. Those of 0.1.1 run on older ones too.
- Payments have not been tried with PayPal's real service, nor Steam and Google Login with theirs. Test them yourself before players use them.
- A game spread over several server machines has been tested only with every part on one computer.
- What players write is not filtered unless you give the server a text filter.
- `IKControl`, voice chat, VR and macOS are not supported, and Roblox's platform services, such as friends, groups and badges, answer as if the player has none.
- Physics, materials and the default character are close to Studio's, not the same.
- Open only place files you trust.

Not affiliated with Roblox Corporation.
