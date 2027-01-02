# Write scripts in VS Code

With PlaceWright's extension, [VS Code](https://code.visualstudio.com) plays your game, shows its errors at their lines and runs its tests, while you write its scripts.

## Install it

1. [Install PlaceWright](install.md). The extension is the file `placewright-vscode.vsix` in its folder, which the installer puts at `%LOCALAPPDATA%\Programs\PlaceWright`.
2. In VS Code, open the Extensions view, choose **…** at its top, then **Install from VSIX…**, and choose that file.
3. Open the folder that has your `placewright.toml`, and say that you trust it. In a folder you do not trust, the extension does nothing.

To write Luau, also install the [Luau Language Server](https://marketplace.visualstudio.com/items?itemName=JohnnyMorganz.luau-lsp) extension. For [roblox-ts](https://roblox-ts.com), VS Code has what you need already.

If it cannot find `placewright-cli`, as with a PlaceWright from the zip that is not on your `PATH`, give its whole path in the setting `placewright.command`.

## Play

Choose **Play** at the bottom of the window. Your game opens, and starts again each time you save, as with [`placewright-cli dev`](command-line.md#play-while-you-write). **Restart** and **Stop** take its place while it runs. A game that you started in a terminal of your own with `dev` is followed too.

- What the game prints is in the terminal. Each file and line there is a link.
- Errors of your scripts are in the Problems list, and so is what is wrong in your project's files. In a roblox-ts project they are at the line of your `.ts` file where that can be told, and the compiler's own errors are there too.
- The first time you play a roblox-ts project, the terminal asks whether you trust the folder, since its compiler is a program from it. Click in the terminal and answer there. This is asked besides VS Code's own question.

If your game has several places, **PlaceWright: Choose the Place to Work On** in the Command Palette says which is played, tested and completed by.

## Run tests

[Lunit](https://github.com/brandondkong/lunit) tests are in the Testing view. Run all of them, a class or one test. A test that fails shows its message in your `.ts` file, with the line of the compiled Luau in words.

The tests are of what was last compiled. While the game plays, that is what you last saved; otherwise run `npx rbxtsc` first.

## Completion of what is in your game

The Luau language server knows what `script.Parent` holds from a file, `sourcemap.json`, in the folder you opened. When you have that extension, PlaceWright asks once whether to keep the file up to date. Say yes, and you need no Rojo for it; your answer is kept in `.vscode/settings.json`. If Rojo already does this for you, leave it so.

Add `sourcemap.json` to your `.gitignore`, as each computer makes its own.

With another code editor, [`placewright-cli sourcemap`](command-line.md#write-a-source-map) writes the same file.
