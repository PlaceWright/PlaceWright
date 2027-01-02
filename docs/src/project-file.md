# The project file

`placewright.toml` says what your game is and what to make of it. The [wizard](wizard.md) writes it for you. Paths in it start from the file's own folder. A field PlaceWright does not know is kept, and `placewright-cli check` points it out.

The smallest one:

```toml
[game]
name = "My Game"

[[places]]
file = "My Game.rbxl"
```

## `[game]`

| Field | Default | What it is |
|---|---|---|
| `name` | Required | Names the game and its files, where each space becomes a hyphen |
| `id` | `0` | The game id that saved data is kept under |
| `version` | `"1.0"` | One to four numbers with dots, shown on the exe |
| `icon` | None | A square PNG, best at 256 by 256, or 512 by 512 for Android. The [admin panel](admin-panel.md) shows it too, and in its browser tab |
| `key` | `"game-key"` | The folder of the [game key](outputs.md#the-game-key) |
| `translations` | None | A CSV file of translations, as Roblox's localisation page exports it |
| `player-saves` | The game's name | Where the single-player game and the client keep saves: a folder in the player's application data, or, starting `./`, beside the exe |
| `saves` | `"save"` | Where the server keeps saved data, in its folder |

## `[[places]]`

One for each place.

| Field | Default | What it is |
|---|---|---|
| `file` | Required | The `.rbxl` or `.rbxlx`, or a [Rojo project](#a-place-that-is-a-folder) |
| `world` | None | For a Rojo project: [the place file its world is in](#code-in-a-folder-world-in-a-place-file) |
| `id` | `1`, for a game of one place | The id that teleports use. Needed when there are several places |
| `start` | | `true` for the place players start in. Needed when there are several places |
| `max-players` | `50` | The most players in one server, up to 700 |

### A place that is a folder

`file` may name a [Rojo](https://rojo.space) project in place of a place file: its `.project.json`, or a folder that has a `default.project.json`. PlaceWright reads the folder itself, so Rojo need not be installed.

```toml
[[places]]
id = 1001
file = "places/lobby/default.project.json"
start = true

[[places]]
id = 1002
file = "places/arena/default.project.json"
```

- Places can share code: give each project a `$path` to the same folder.
- One place may be a folder while another is a place file.
- A Rojo project's own `placeId` is not used. `check` warns where it is not the place's `id`.
- `.yaml` files are not read. `check` warns of each, and of anything else in the folder that may not be as you meant.

### Code in a folder, world in a place file

If your Rojo project holds only the code, name the place file you build in with Studio as its `world`:

```toml
[[places]]
file = "default.project.json"
world = "World.rbxl"
```

PlaceWright loads the place file and lays your project over it, as Rojo does when you sync:

- What your project does not name stays. Services always stay.
- What both have, with the same name and class, keeps what the place file says of it, and the properties your project states are changed.
- In a folder your project gives by a `$path`, what is only in the place file is **removed**, as in Rojo. Add `"$ignoreUnknownInstances": true` beside the `$path` to keep it. `check` warns of what is removed.

Save the place in Studio after you change the world, then build again.

## `[outputs]`

| Field | Default | What it is |
|---|---|---|
| `standalone` | `true` | The single-player game |
| `client` | `false` | The client of a hosted game. Needs `coordinator` |
| `server` | `false` | The server |
| `browser` | `false` | The browser client. Needs `server` |
| `standalone-windows`, `standalone-linux`, `client-windows`, `client-linux`, `server-windows`, `server-linux` | `true` | Which systems each is made for |
| `standalone-android`, `client-android` | `false` | Makes it for Android too. Needs [`[android]`](#android) |
| `coordinator` | None | Where players join, as `https://host:port` |
| `hosting` | `"run"` | `"agents"` for [several machines](hosting.md#several-machines) |
| `coordinator-for-hosts` | `coordinator` | Where the host machines join, if that is another address |
| `locked-down` | `false` | `true` for a client that joins only a server holding your game's key, and [never through a proxy](hosting.md#locked-down) |
| `admin-panel` | `true` | Whether the server has its admin panel, a [web page to watch and run the game](admin-panel.md). It opens once you set a password on the server |
| `admin-port` | `50443` | The panel's port, from 1 to 65535. Left out, it is `50444` where players join at 50443. It cannot be the port players join at |
| `attach` | `false` | Puts the pack inside the single-player Windows exe |
| `sign` | None | With `attach`, a command that signs that exe, as `["signtool", "sign", "/a", "{file}"]` |
| `compression` | `"minimal"` | `"none"`, `"minimal"`, `"medium"` or `"high"`: smaller games at a loss of quality |
| `image-compression`, `sound-compression`, `mesh-compression` | `compression` | The same, for one kind |

## `[android]`

For a game made for [Android](android.md).

| Field | Default | What it is |
|---|---|---|
| `standalone-app-id` | None | What Android and Google Play know the single-player game by, as `"com.studio.mygame"`. Needed with `standalone-android`. It can never change once published |
| `client-app-id` | None | The same for the client, as `"com.studio.mygame.online"`. Needed with `client-android`, and different from the other, so that both fit on one phone |
| `build-number` | `1` | Raise it with each release: Google Play takes each number once. The wizard does it for you, and so does `build --free-number`. Up to 2100000000 |
| `key` | `"android-key"` | The folder of the [signing key](outputs.md#the-android-signing-key) |
| `key-sha256` | None | The SHA-256 fingerprint of that key. With it, a build stops rather than sign with another. The wizard fills it in |

## `[store-page]`

What your game's [page in Google Play](android.md#your-games-page) says. Its pictures and its privacy policy are files in the folder `store-page`.

| Field | Default | What it is |
|---|---|---|
| `title` | The game's name | The app's name in Google Play and under its icon, 30 characters at most |
| `client-title` | `title` with `Online` after it | The client's name there, if you make both apps: two apps need two names. If the client is the only app, it has `title` |
| `short` | None | The short description, 80 characters at most |
| `description` | None | The full description, 4000 characters at most |
| `developer` | None | Who makes the game, which the privacy policy says |
| `contact` | None | An email address for your players. Everybody can see it |
| `website` | None | Your website, if you have one |
| `privacy-policy` | None | The address where everybody can read your privacy policy |
| `sends` | None | What your scripts send to other services with `HttpService`, in your own words, for the privacy policy |

## `[[player-data]]`

Which [saved data is about one player](deleting-accounts.md#saved-data-about-players), so that it is erased when they delete their account. Only for what PlaceWright does not find in your scripts by itself. Write one for each, with `{UserId}` where the player's number is, in one of the three at least.

| Field | Default | What it is |
|---|---|---|
| `store` | | The data store's name, as given to `GetDataStore` or `GetOrderedDataStore` |
| `scope` | `"global"` | Its scope, if your scripts give one |
| `key` | Every key | The entry's name |

## `[assets]`

See [Images, sounds and other assets](assets.md).

| Field | Default | What it is |
|---|---|---|
| `folder` | `"assets"` | Where the files are |
| `extra-ids` | None | Ids to add that were not found |
| `skipped-ids` | None | Numbers that are not assets after all |
| `ffmpeg` | The one on the `PATH` | What converts videos |
| `fallback-fonts` | None | [Fonts for other languages](#fonts-for-other-languages) |

### Fonts for other languages

PlaceWright's fonts have the Latin, Greek, Cyrillic and Hebrew letters. Text in other languages, such as Chinese, Arabic or Thai, is drawn with the fonts of the player's own device, so it works with nothing to set, and looks a little different from one device to another.

For one look everywhere, name font files of your own, from the project file's folder:

```toml
[assets]
fallback-fonts = ["fonts/NotoSansJP.ttf", "fonts/NotoSansThai.ttf"]
```

They are used for the characters that a text's own font does not have, the first file that has one before the others. Use `.ttf` or `.otf` files whose licence lets you ship them. The game grows by their size, which for Chinese, Japanese or Korean is several megabytes. In a browser a player downloads one only when the game shows such a character.

## `[options]`

These are for the single-player game and the clients.

| Field | Default | What it is |
|---|---|---|
| `fullscreen` | `true` | Starts filling the screen. In a browser that is at the first click, tap or key |
| `landscape` | `true` | Holds a phone in landscape while the game fills its screen. A game that sets `StarterGui.ScreenOrientation` to other than `Sensor` is held as it asks. An iPhone's browser can do neither, so there the game is played as the phone is held |
| `hide-core-menu` | `false` | Leaves out the menu at the top left |
| `chat` | `true` | The chat. A server's can be [changed later](hosting.md#chat) without a new build |
| `player-list` | `true` | The list of players |

## `[login]`

See [How players log in](login.md). At least one must be on. A server's can be [changed later](login.md#changing-it-later) without a new build.

| Field | Default |
|---|---|
| `guest` | `true` |
| `steam`, `google`, `email` | `false` |
| `google-client`, `google-client-secret` | None. Google Login needs the first |
| `google-web-client` | None. Google Login [in a browser and on Android](login.md#setting-up-google-login) needs it |

## `[avatar]`

What players may choose of how they look.

| Field | Default | What it is |
|---|---|---|
| `choose` | `true` | Whether players choose at all |
| `originals`, `colors`, `size` | `true` | Among PlaceWright's own hair, faces and clothes; a skin colour; a height and width |
| `hair`, `faces`, `shirts`, `pants`, `accessories` | None | Asset ids of your own to choose from |
| `everyone` | None | An outfit that everyone wears |

## `[purchases]`

See [Selling things](purchases.md). Let the wizard write this part: it also deploys the relay that the single-player game needs. A payment secret in this file is an error.

| Field | Default | What it is |
|---|---|---|
| `provider` | `"paypal"` | Who takes your players' money: `"paypal"`, or `"google-play"` for Android |
| `providers` | None | In place of `provider`, for both: `["paypal", "google-play"]` |
| `currency` | `"USD"` | What players pay in |
| `robux` | `0.01` | What one Robux is worth in it |
| `standalone` | `true` | Whether the single-player game sells anything |
| `premium` | None | The id of the [subscription](purchases.md#subscriptions) that counts as Roblox Premium, as `"EXP-11111111"` |

What you sell is in lists, `[[purchases.products]]`, `[[purchases.passes]]` and `[[purchases.subscriptions]]`. A subscription's price is in Robux, or each month in your currency:

```toml
[[purchases.subscriptions]]
id = "EXP-11111111"
name = "The club"
price = "4.99"                 # or robux = 499
```

On Android players see Google Play's own price. The single-player app for Android sells no subscriptions.

Each provider has a table of its own. For Google Play it is:

```toml
[purchases.google-play]
app-id = "com.studio.mygame"   # both, with a comma between, if your client and single-player game are two apps
licence-key = "MIIB..."        # for the single-player game: from the Play Console, and public
```
