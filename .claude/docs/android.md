# Android

How a game is built for Android phones and tablets: the single-player game and the client, as an APK and for Google Play. Of it are built the player, which runs on a phone; [the app](#building-the-app) it is in; [the two outputs](#the-outputs), which the packager makes of that app and a game; [who a player pays through](#purchases); [Google Play's billing](design/google-play.md), which has sold in single player with Google's test cards; and [the wizard's side](wizard.md#android) of it all. The slices are in [the roadmap](roadmap.md#m11-android-xl).

**Proposed:** everything in this doc but these, which are decided:

- The single-player game and the client are made for Android. The server is not, but for the one inside the single-player game.
- A game can be published on Google Play, so the packager makes what Play takes as well as an APK to install directly.
- The developer needs no compiler and no Android tools, as [for every platform](project-overview.md#how-a-developer-uses-it).
- Google Login on Android is Google's own account picker, not a page in the browser.
- On Android a game sells through Google Play Billing alone, and elsewhere never through it: see [purchases](#purchases). The first release with Android has it.
- On Android the price shown is Google Play's own for the product, in the player's currency.
- The wizard leads a developer who knows nothing of Android through [everything Google needs](wizard.md#android), in a step of its own.
- The wizard's key to Google Play and the server's are two accounts, so that a server cannot publish or change prices.
- The wizard warns and explains where the payment providers chosen leave players of a chosen output unable to buy.

## Section map

1. [Devices](#devices)
2. [The outputs](#the-outputs)
3. [The app](#the-app): what is in it, by name
4. [Building the app](#building-the-app)
5. [The player](#the-player)
6. [Measured on a phone](#measured-on-a-phone)
7. [Login](#login)
8. [Purchases](#purchases)
9. [Risks](#risks)
10. [What the owner does](#what-the-owner-does)

## Devices

Android 10 (API 29) or newer on 64-bit ARM. By [Google's figures](https://composables.com/android-distribution-chart.md) 93.9% of active devices have Android 10 or newer; that counts no processors. An x86-64 build is for the emulator in tests and is not shipped. The app targets the API level that [Play asks of new apps](https://support.google.com/googleplay/android-developer/answer/11926878?hl=en), 36.

Left out: 32-bit devices and Chromebooks with x86 processors. A device without Google's services, such as an Amazon Fire tablet, plays the game but has no Google Login and no purchases.

## The outputs

| | APK | AAB |
|---|---|---|
| For | Installing directly, and testing | Uploading to Google Play |
| The pack | Stored uncompressed in the APK and read where it lies, as an attached pack is | In the bundle; one too large for the app's own module is split into asset packs |

- **One runtime for every game.** A release ships one prebuilt Android runtime, which serves both outputs. The packager puts in the pack, the name, the icon, the version, the app id and, for the client, `join.toml`, and signs the result, all in Rust: see [how they are made](design/android-outputs.md), what the runtime must hold, and how the player finds the pack.
- **Sizes.** Play takes [500 MB for a module, 1.5 GB for an asset pack and 4 GB for all that is installed with the app](https://support.google.com/googleplay/android-developer/answer/9859372?hl=en).
- **The signing key** is made at the first build, kept as the [game key](packager.md#the-outputs) is, and used by every later build. A game whose key is lost cannot update the copies installed from its APK, so the project file says which key it is and no build signs with another. Play signs what it hands out with a key of its own, so the two have different fingerprints.
- **The project file** has [`standalone-android` and `client-android`](packager.md#the-project-file), off by default; an app id for each, as `com.studio.mygame`, which can never change once published; and a build number, a whole number that goes up with each upload, as `game.version` with its four parts does not fit in the one Android wants.

Google is extending [developer verification](https://android-developers.googleblog.com/2026/03/android-developer-verification-rolling-out-to-all-developers.html?m=1) to all countries in 2027: an app installed from outside Play must then be registered by a verified developer, or its player goes through extra steps. The documentation site says so.

## The app

The sources are in `crates/player/android`. A game's app is the template with the game's own things put in:

| Entry | What | For a game |
|---|---|---|
| `AndroidManifest.xml` | Binary XML. Package `dev.placewright.template`, label `Game`, `versionCode` 1, `versionName` 0.0.0.0. Every class is named in full, so the package can change alone | The app id, name, build number and version |
| `res/mipmap-anydpi-v21/icon.xml`, `res/drawable-xxxhdpi-v4/icon_foreground.png`, `res/mipmap-xxxhdpi-v4/icon.png` | The icon, `@mipmap/icon`, a placeholder of our own: [two layers](design/android-outputs.md#the-icon), and whole | The game's picture as the front layer and as the whole; the back layer stays |
| `resources.arsc` | Stored and aligned to 4 bytes, as Android 11 and newer ask | The app id |
| `classes.dex` | `dev.placewright.player.PlayerActivity`, `Billing` and `GoogleLogin`, Google's `GameActivity`, billing library and [account picker](#login), and what those need of AndroidX, Play services and others | Left as it is |
| `lib/arm64-v8a/libplacewright_player.so` | The player, stored and aligned to 16 KB, as Android reads it where it lies | Left as it is |
| `assets/game.pwpack` | The game's pack. It has to be stored: a compressed one is refused | Put in; in a large bundle, [in pieces](design/android-outputs.md#how-the-player-finds-the-pack) |
| `assets/join.toml` | Where a client joins. The single-player game has none | Put in for the client |

- **The pack is read where it lies.** The player opens the asset, and Android says which file it is in, where it starts and how long it is. It is asked of Android and not looked for in the app's own file, so a pack in a split APK is expected to be found as well. One in pieces is read as if it were whole, a read going on from one to the next.
- **With no pack** the player says that the game's files are missing, and ends.
- **Saves, the log and the player's look** are in the app's internal `files` folder: `data.sqlite`, `log.txt` and `look.txt`.
- **Command line.** There is none, so the player reads one argument a line from `files/arguments.txt`, which only the app, or a developer through `run-as` in an app open to a debugger, can write.
- **A process for each start.** The event loop can be made once in a process, so `PlayerActivity` ends the process when it closes.
- **Backups** of the app's data by Android are off (`allowBackup`), as a store copied while it is open may be damaged.
- **AndroidX.** `GameActivity` 4.4.0, the version `android-activity` 0.6.2 is made for, extends `AppCompatActivity`. Ours is a class of that name which is a plain `Activity`, in place of the whole AppCompat library. AndroidX's `core` is in whole or in part, as R8 leaves it. Both are under Apache 2.0.
- **Google's billing library**, `com.android.billingclient:billing` 9.2.1, is under [terms of Google's own](#risks) and brings code of AndroidX, Kotlin, Guava, `javax.inject`, and Google's `datatransport` and Firebase encoders, all under Apache 2.0. The [notices](release.md#the-notices) name each. Nothing in it uses Google's Play services libraries, which its POM names too.
- **Google Login's picker** has [libraries of its own](#what-the-picker-adds), Play services among them, under Apache 2.0 or Google's own terms for the Android SDK.
- **What the billing library asks of the manifest** is in ours: the permissions `com.android.vending.BILLING` and `ACCESS_NETWORK_STATE`, the two activities Google's screen opens through, and the services of `datatransport`, through which the library can report to Google how it is working. A developer's data safety form in Play Console has to count that.

## Building the app

`bash scripts/android-build.sh` makes `target/android/template.apk`. With `--pack <game.pwpack>` it also makes `target/android/development.apk`, which has the game in it, is open to a debugger and is signed with a key made on the machine; `--start` puts it on the phone that is connected and starts it. The head of the script has the other options. `scripts/android-env.sh` finds the SDK, the NDK and the JDK, in `tools/android` or, as on GitHub's runners, by `ANDROID_HOME` and `JAVA_HOME_21_X64`. `scripts/android-tools.sh` says what is missing and, given `--accept-licence`, downloads it at the versions we use. It runs on Windows and Linux. There is no Gradle: the script runs `cargo`, `javac`, R8, `aapt2`, `zipalign` and `apksigner`.

What a build needs:

- **A shared library.** The player is a library with a small `main.rs`. Android loads `libplacewright_player.so`, built with `cargo rustc --lib --crate-type cdylib`.
- **`mimalloc` with `local_dynamic_tls`.** Without it the library does not load: its thread storage is of a kind that only a program's own file may use.
- **Clang's `compiler-rt` builtins**, linked by name, for the `__clear_cache` that Luau's machine code calls.
- **`-z defs`**, so a missing symbol fails the build and not the start.
- **Pages of 16 KB**: the library's segments are aligned to them, as Play asks.
- **A build id** in the library, by which its [symbols](#reading-a-crash) are told from another build's.
- **R8's keep rules** in `keep.pro`. `GameActivity`'s native half finds classes by name, `WindowInsetsCompat` and `Insets` among them, and R8 removes what only it uses.
- **Every class that is reached.** What a library asks for is not fetched by itself, and R8 fails the build over a class that is missing. `keep.pro` lets off only those out of reach for the app. `PlayerActivity` asks Android itself for the bars.
- **Every resource id of the libraries**, made from each one's `R.txt`: their code reads ids of resources that the app leaves out. Of their words only those Play services shows itself are taken, in English (`worded`).

The libraries are downloaded from Google's repository and Maven Central, each at one version and by its SHA-256: those that are AARs are in the list `aars` of the script and plain JARs in `plain`, which say what else another one needs. The repo holds none of them. `--stand-in` puts [our own billing library](design/google-play.md#the-stand-in-on-a-phone) in a development app.

`bash scripts/check-android.sh` lints the player for Android, and `scripts/check.sh` runs it where the tools are. With `--app` it also builds the app with the quick profile and has Google's tools check an APK and a bundle made of it, which CI does on every push. A release's library is built with [the `dist` profile](release.md#the-android-player).

### Reading a crash

The library in the app has no symbols. `android-build.sh` keeps them in `target/android/symbols.zip`, and a release has them [beside it](release.md#the-android-player); they fit the library of that one build. Those of a `dist` build have file and line too. To read a crash from `logcat`, unpack them and run the NDK's own tool:

```sh
adb logcat -d | ndk-stack -sym <unpacked>/arm64-v8a
```

Google Play takes the same zip, for the crashes that it gathers. An [upload](design/google-play.md#uploading-the-game) sends it along if it finds those of the library in the bundle.

The template is 73 MB, and 64 with the `dist` profile, nearly all of it the library, which is as large as the Windows player. Half of the library is data.

## The player

`placewright-player` built for Android, with `winit`'s game activity, which has the on-screen keyboard that the plain native activity lacks. It starts at `android_main` in `crates/player/src/startup/android.rs`, and what it asks of its machine is in `crates/player/src/machine/program.rs`. Luau runs as machine code and drawing is through Vulkan.

- It is a device [held in the hand](design/browser-client.md), as a phone's browser is: it has touch controls, at most two pixels to one of the game's, a lower quality level to start from, and at most [60 pictures a second](design/rendering.md#quality-levels).
- The screen stays on while the game is in front.
- **Leaving the app keeps the game**: a single-player game stands still with what it asked for saved, and the drawing is made again on return. [The player on Android](design/android-player.md) says how, and what the clocks show.
- It fills the screen, in [landscape](design/android-player.md#the-screen) as the project says, with the interface clear of a camera in the screen. [Back](design/android-player.md#back) is Escape, and [the keyboard on the screen](design/android-player.md#typing) types in the game, the chat and the login.
- [Gamepads](design/android-player.md#gamepads) play as on a computer, and text is [copied and pasted](design/android-player.md#copying-and-pasting) by the system's own menu.

What Android still needs of it:

- **Failures in words.** What goes wrong before there is a window is only in the log and in `logcat`, under `RustStdoutStderr`.
- **The display's rate.** `winit` does not tell it on Android. A display of 120 Hz stays at 120 while 60 pictures are drawn.

## Measured on a phone

A Galaxy A54 (Mali-G68, 8 cores, 120 Hz, Android 16), with a release build, the character walking by thumbstick, and the quality level picked by the player. Frames are from `--timings --frames`, memory from `dumpsys meminfo` while playing. Each run is of 20 to 50 seconds.

| | Baseplate | Car Driving |
|---|---|---|
| Pictures a second | 60 | 59, or an even 30 |
| Quality level reached | 3 at 60% of the size | 1 at 40%, or 7 at 60% at the even 30 |
| Pictures a second with no limit | 110 | 74 |
| The player's own work in a frame | 4 ms | 6 to 7 ms |
| Start to the world shown | 1.6 to 2.1 s | 3.3 to 3.8 s |
| Memory in all (PSS) | 388 MB | 695 to 722 MB |
| Of it, graphics | 166 MB | 380 to 405 MB |

Car Driving is at the edge of what the phone draws at 60: of five runs of one place, two stayed at 60 and three went to [an even 30](design/rendering.md#quality-levels). **Coming back.** The process is the same after 20 returns, half by Home and half by the app switcher, and the drawing is whole again in 1.3 s. PSS 5 seconds after a return:

| | Before | 1st | 10th | 20th |
|---|---|---|---|---|
| Baseplate | 367 MB | 380 MB | 396 MB | 406 MB |
| Car Driving | 709 MB | 782 MB | 764 MB | 766 MB |

Both level off. 20 more returns of the Baseplate end at 409 MB, and what it holds while its player is away stays between 185 and 198 MB. Car Driving over 60 returns, in another run:

| | 1st | 10th | 20th | 30th | 40th | 50th | 60th |
|---|---|---|---|---|---|---|---|
| While away | 274 MB | 342 MB | 353 MB | 345 MB | 355 MB | 342 MB | 350 MB |
| Playing | | 712 MB | 768 MB | 754 MB | 815 MB | 752 MB | 793 MB |

It played at 732 MB before the first. What is held while away grows over the first ten returns and then no more, so nothing is leaked.

Hours of play, a phone that has grown hot and one with less memory are not measured.

**Graphics memory** is taken in small blocks on Android (`MEMORY` in `crates/render/src/device/graphics.rs`). In the large ones `wgpu` takes otherwise, Baseplate has 244 MB and Car Driving 427 to 472, at the same speed.

**What the textures take**, the picture's own left out:

| Textures | Baseplate | Car Driving |
|---|---|---|
| The sun's and the lights' shadow maps | 40 MB | 40 MB |
| Maps of what stands still, 4 MB each, let go of and made again as the camera moves | up to 16 MB | up to 16 MB |
| Images | 9 MB | 25 MB |
| Terrain images and maps | none | 59 MB |

These are with images held as pixels. The terrain's are drawn into as they come, which no blocks can be.

**With images in [a phone's blocks](packs.md#the-blocks-of-a-phone)**, as the apps have them, beside the same build with a computer's blocks, which the phone reads to pixels. Each is the mean of three runs of 25 seconds:

| | Baseplate | Car Driving | The Baseplate with 48 images of 1,024 pixels a side |
|---|---|---|---|
| Memory in all (PSS) | 404 MB, from 397 | 712 MB, from 703 | 451 MB, from 760 |
| Of it, graphics, without the window's own | 179 MB, from 177 | 356 MB, from 382 | 217 MB, from 527 |
| The game's pack | 17.6 MB, from 15.0 | 18.4 MB, from 15.8 | 52.7 MB, from 45.3 |
| Start to the world shown | 1.7 s, from 1.8 | 3.3 s, from 3.3 | 1.8 s, from 1.8 |
| Pictures a second | 60, from 60 | 60, from 60 | 60, from 60 |

Our two places have few images, and what they gain is less than one run differs from the next by. A game with many gains most of what its images took.

## Login

| Way | On Android |
|---|---|
| Guest Key, Email/Password | As elsewhere |
| Google Login | [The system's account picker](#google-logins-picker) |
| Steam Login | [Steam's page in the player's browser](design/login-screen.md#the-browser-on-a-phone), and back to the app by itself |

### Google Login's picker

The player picks an account of the phone's over the game, by Android's [Credential Manager](https://developer.android.com/identity/sign-in/credential-manager-siwg) with Google's button flow (`GetSignInWithGoogleOption`), which shows every account and lets one be added. It gives an ID token for `google-web-client` with the identity role's challenge, in hex, as its nonce. This is what the browser client sends, so the server takes it with no change and a player is the same user on every platform. The desktop's way, an address of the same machine, is [blocked for Android apps](https://developers.google.com/identity/protocols/oauth2/resources/loopback-migration).

`GoogleLogin.java` asks the system, `machine/google.rs` is the player's side of it, and [the login screen](design/login-screen.md#the-phones-picker) is where it is used. Neither logs the token, the nonce or Google's own words, which may name the player. The log has the kind of failure and its number.

What a developer registers is [an Android client for each app id and key](design/login-screen.md#what-a-developer-sets-up), Play's key included.

### What the picker adds

`classes.dex` is 615 KB with it and 394 KB without: about 0.1 MB more to download. What each library's code is of that, once R8 has taken out the rest, measured in an app without the billing library, which shares some of it:

| Library | KB | Licence |
|---|---|---|
| Play services `base` 18.5.0 | 62 | Google's for the Android SDK |
| Play services `basement` 18.5.0 | 46 | The same |
| `androidx.collection` 1.4.2, which `core` needs too | 27 | Apache-2.0 |
| `androidx.credentials` 1.6.0 and its Play services half | 25 | Apache-2.0 |
| Kotlin's standard library 2.1.20 | 13 | Apache-2.0 |
| Play services `auth` 21.1.1 | 12 | Google's |
| Play services `identity-credentials` 16.0.0-alpha08, the version `credentials` asks for | 7 | Google's |
| Play services `tasks` 18.2.0 | 5 | Google's |
| `googleid` 1.2.1 | 2 | Google's |

The rest is glue that R8 makes. On Android 14 and newer the library asks the system. Before that it asks Play services itself, which is most of the code.

## Purchases

Which provider a player pays through goes by the client they play with:

| The project has | Windows, Linux, browser | Android |
|---|---|---|
| PayPal and Google Play | PayPal | Google Play |
| PayPal alone | PayPal | Nothing can be bought |
| Google Play alone | Nothing can be bought | Google Play |

A browser on a phone counts as a browser. Players of a hosted game on a phone and on a computer share its servers, so the server chooses for each player and not once for the game. What is owned is the game's record of the user, so a pass bought on one platform is owned on the others.

This is built, and tried with stand-ins in Google Play's place: [who a player pays through](design/purchases.md#who-a-player-pays-through).

Google Play asks for [its own billing](https://support.google.com/googleplay/android-developer/answer/9858738?hl=en) for digital goods, except in some countries under programmes a developer joins. Those are not planned for.

[Google Play](design/google-play.md) is a provider with [a store of the device](design/purchases.md#a-store-of-the-device). It is built; single player has sold with Google's test cards, and a hosted game has not:

- **No page.** The app shows Google's own screen and gets a purchase token, which it sends to the server. The app's part is [a `DeviceStore`](design/google-play.md#the-apps-half) over Google's billing library.
- **The server asks Google** whether the token is good before it gives anything, with the key of a Google service account: a secret, kept as PayPal's is. The purchase is then consumed, a pass's too, since what is owned is the game's own record.
- **Subscriptions** are sold in a hosted game: [how](design/subscriptions.md#in-google-play). Played alone they are [not](design/subscriptions.md#in-a-game-played-alone).
- **The single-player game** needs no relay. It checks [Google's signature on the purchase](design/google-play.md#a-game-played-alone) with the app's public key, and the app consumes it.
- **Products** have to be in Google Play too. What [sends the project's list there](design/google-play.md#the-products-in-google-play), with starting prices worked out from Robux, is built, and [the wizard](wizard.md#android) calls it, with [a key of its own](design/google-play.md#the-key-that-uploads-and-makes-products) that no server has.
- **An APK installed directly** sells to nobody but the [licence testers](https://developer.android.com/google/play/billing/test) the developer names in Play Console.

The wizard [warns](wizard.md#who-cannot-buy) where the providers and the outputs chosen leave players unable to buy, and has a provider's stages of setting up only when an output uses it.

## Risks

| Risk | Response |
|---|---|
| A phone that reads no [ASTC or ETC2](packs.md#the-blocks-of-a-phone) holds each image whole, in four times the memory | The image is drawn all the same. No such phone with Vulkan is known |
| A phone's graphics driver draws wrongly or not at all | One phone, with a Mali, draws rightly. Adreno and others are not tried |
| A game takes more memory than a small phone has | Not tried. Images in blocks, and looking into what else a game like Car Driving holds |
| **The billing library's licence may not let a release of PlaceWright hold it.** It is under the [Android SDK's terms](https://developer.android.com/studio/terms), which license it "solely to develop applications for compatible implementations of Android" (3.1), not to develop another SDK (3.2), and not to be copied or redistributed (3.4). A game that holds it is what it is for. Our release holds it in the template, which others make games from | **The owner decides before a release with it is published**, with Google or a lawyer asked. Otherwise the template ships without it, and the wizard downloads the library from Google and adds it to a game that sells through Google Play, which is not built |
| Play changes its rules | They are read again at slices 4 and 7 |

## What the owner does

| Before | What |
|---|---|
| Slice 1 | A phone to test on. The Android SDK, its NDK and a JDK are installed on the development machine |
| Slice 4 | A Play Console account in good standing; an app made there for testing, with the id `baseplate.placewright.test` |
| Slice 5 | The clients of Google Login made in Google Cloud, [for each app id and key](design/login-screen.md#what-a-developer-sets-up); an account picked on the phone; and a change from Wi-Fi to mobile data in a hosted game |
| Slice 7 | A payments profile, a licence tester, and two service accounts' keys, kept outside the repo: [in order](design/google-play.md#trying-it) |
| Slice 10 | A gamepad by Bluetooth or a cable, its buttons and motors tried in a game |
