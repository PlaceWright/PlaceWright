# Make a game with the wizard

Open **PlaceWright** from the Start menu, or `PlaceWright.exe` in the zip's folder.

For a first try, save the Baseplate from Studio as a file, start a new project, add that file, and press **Next** until **Build**. The defaults make a single-player game.

![The wizard's Outputs step](images/wizard-outputs.png)

## The steps

1. **Project.** Start a new project, or open a `placewright.toml` made earlier.
2. **Places.** Add your place files or [Rojo projects](project-file.md#a-place-that-is-a-folder), by the button or by dropping them on the window. The wizard reads each one and shows what it holds. For a Rojo project that holds only code, choose the [place file its world is in](project-file.md#code-in-a-folder-world-in-a-place-file). With several places, choose the start place, and check the id each one has: the wizard fills it in from what your scripts teleport to.
3. **Assets.** The images, sounds, meshes and other assets your places use by id. Download your own with your API key, or attach files yourself. See [Images, sounds and other assets](assets.md).
4. **Outputs.** What to make: the single-player game, the server, the client and the browser client, each for Windows, Linux or both. For a hosted game, type where players join, such as `https://play.example.com:50000`. Leave [Locked Down](hosting.md#locked-down) off unless you know you want it. **[Android](outputs.md#android)** is there too, for the single-player game and the client. With a server you can also turn its **[Admin panel](admin-panel.md)** on or off and set its port: it is a web page to watch and run the game, and opens once you set a password on the server.
5. **Game.** The name, version and icon; whether it starts fullscreen, and holds a phone in landscape then; whether it has the chat, the player list and the core menu; [how players log in](login.md); and where saves are kept.
6. **Purchases.** Only there if your scripts sell something. See [Selling things](purchases.md).
7. **Android.** Only there if you make the game for Android. It leads you through everything, from the app's id to [Google Play](android.md#publish-on-google-play), one stage at a time: what to do, a button for the right page, a box for what you copy there, and a check where there can be one. It then [uploads your game](android.md#upload-every-later-version-with-one-button) to your testers with one button, and makes [its page and privacy policy](android.md#your-games-page). You need to know nothing about Android.
8. **Build.** Saves the project and builds it, then offers to open the output folder. [What you get](outputs.md) says what each file is for.

**Next** stays put while something stops a step, and a line above the buttons says what. A missing asset stops nothing: the game is built without it, and the report at the end lists it.

## The project is a file

The wizard keeps everything in a `placewright.toml`, which you can also [edit by hand](project-file.md) or build [from the command line](command-line.md). Comments, and fields the wizard does not know, are kept when it saves.

Your API keys and your payment secrets are never in it. They are kept in Windows' Credential Manager. What you tick in the Android step is kept on your computer too, in `%APPDATA%\PlaceWright\android`.
