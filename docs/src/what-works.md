# What works

Most of what games use of Roblox's engine is built. The best way to know about your game is to try it: `placewright-cli check` reads your place and says what it could not make sense of.

## Built

| Area | What is there |
|---|---|
| Places | `.rbxl` and `.rbxlx` files, and [Rojo projects](project-file.md#a-place-that-is-a-folder) without Rojo, with their world in the project or [in a place file](project-file.md#code-in-a-folder-world-in-a-place-file) |
| Scripts | `Script`, `LocalScript`, `ModuleScript`, `task`, remotes and bindables, attributes, tags, Actors |
| World | Parts, meshes, unions, terrain with water, materials and variants, lighting, sky, post effects, streaming |
| Physics | Welds, constraints and movers, collision groups, touch events, ray casts and overlaps, pathfinding |
| Characters | R6 and R15, `Humanoid`, animation, emotes, `IKControl`, tools, seats and vehicles, clothing and accessories |
| Players | Spawns, teams, `leaderstats`, chat, teleports between your places |
| Interface | `ScreenGui`, `SurfaceGui`, `BillboardGui`, layouts, viewports, videos, click detectors, prompts, highlights |
| Input and camera | Keyboard, mouse, touch and gamepads, every camera type |
| Sound and effects | `Sound` and its effects, the newer audio instances, particles, beams, trails, explosions |
| Hosting | One machine or several, players in a browser, an [admin panel](admin-panel.md) |
| Services | Data stores, memory stores, messaging, tweens, `HttpService`, localisation, purchases |
| Android | An [app](android.md) for the single-player game and for the client, with uploads to Google Play |

## Missing or different

- **Roblox's platform is not there.** Friends, groups, badges, policies and analytics answer as for a player who has none. Nor are there private servers of players' own, parties or teleports to other people's experiences.
- **Emoji in text** show as empty boxes, except in the Android app.
- **Text in some languages looks a little different from one device to another.** Chinese, Japanese, Korean, Arabic, Thai and others are drawn with the fonts of the player's own device. To have one look everywhere, [add a font](project-file.md#fonts-for-other-languages).
- **Looks differ.** Materials, the default character, the sky and the default sounds are PlaceWright's own.
- **Physics is close to Studio's, not the same.** A machine that depends on exact friction or on long chains may behave otherwise.
- **Voice chat and VR** are not built.
- **Actors run one after another.** Parallel Luau works, and brings no speed.
- **Union and mesh modelling at run time** holds up the game while it works, and very detailed results are refused.
- **macOS and iPhones** have no player of their own.
- **An asset must be in the build.** Nothing is fetched by id as the game runs.

[The feature list](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/features/index.md) and [the known gaps](https://github.com/PlaceWright/PlaceWright/blob/main/.claude/docs/design/known-gaps.md) in the repository have every detail.

## When a script uses something missing

Run your game and look at its output: the terminal you started the game or the server from, or the browser's console. The first time a script uses a member of Roblox's that PlaceWright does not have, a warning names the member, the script and the line:

```
PlaceWright has not built SocialService.PromptGameInvite (method), first used by Players.Player.PlayerScripts.Invite, line 12
```

The script also gets an error, `PromptGameInvite is a method of SocialService that PlaceWright has not built`, which a `pcall` catches as any other. Each member is named once on the server and once on each client, and only when a script gets to it, so play through the parts of your game you want to be sure of.

- `is not a valid member of` means that Roblox does not have it either: look for a typing mistake.
- `lacking capability` means that Roblox keeps it for plugins or for itself. It fails there too.
- **No warning is not a promise.** Some classes load and do nothing, and some properties are kept and have no effect. Those give no warning; the feature list says which they are.

## Before you release

Test your own game with your own accounts, as with any engine. Each service has a place for it:

| If your game has | Test it |
|---|---|
| PayPal | In PayPal's sandbox, then with one real payment of your own |
| [Subscriptions](purchases.md#subscriptions) | In PayPal's sandbox, and as a Google Play licence tester: subscribe, let a month pass, cancel, and see the sale in the admin panel. In the single-player game, also go offline and past the end of the month |
| Google Play purchases | As a [licence tester](purchases.md#try-it), who pays with test cards |
| Steam or Google Login | With a real account, on each system you make the game for |
| An Android app | In Google Play's [internal testing](android.md#publish-on-google-play), on a real phone |
| A browser client | In each browser you want to support. Chrome is the one we test with |
| [Several machines](hosting.md#several-machines) | With the coordinator and the hosts on the machines you will use |

PlaceWright's own tests use stand-ins for PayPal, Steam and Google Login, test Google Play purchases in the single-player game and uploads in internal testing, and run several machines' parts on one computer. Your test is the one that covers the real thing, so do not skip it. If something goes wrong, [open an issue](https://github.com/PlaceWright/PlaceWright/issues).

## Only open places you trust

A place made to do harm may crash PlaceWright, and its scripts run when you play it. A Rojo project can also name files outside its own folder. Build only from places you trust.
