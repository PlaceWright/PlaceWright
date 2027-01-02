# Install

PlaceWright runs on 64-bit Windows 10 and 11. Download it from the [Releases](https://github.com/PlaceWright/PlaceWright/releases) page, as an installer or as a zip. The games it makes run on Windows, Linux and [Android](android.md), and in a browser.

## The installer

`PlaceWright-<version>-setup.exe` installs for you alone, so it asks for no administrator. It puts PlaceWright in `%LOCALAPPDATA%\Programs\PlaceWright`, adds it to the Start menu, and adds its folder to your `PATH`, so `placewright-cli` works in a new terminal.

To remove it, uninstall it from Settings, Apps.

## The zip

`PlaceWright-<version>-windows-x86_64.zip` holds the same folder. Unpack it anywhere and open `PlaceWright.exe`. Keep the `runtimes` folder beside the two programs: your games are built from it.

## "Windows protected your PC"

The builds are not signed yet, so Windows SmartScreen may stop the first run. Choose **More info**, then **Run anyway**.

## Linux

The games and servers you make run on 64-bit Linux from about 2019 on: Ubuntu 20.04, Debian 10, RHEL, Rocky and AlmaLinux 8, and anything newer, Fedora and Arch among them. A server needs nothing installed. A game or a client needs what a desktop already has: sound (ALSA) and a graphics driver with Vulkan.

## What is in it

| File | What it is |
|---|---|
| `PlaceWright.exe` | The [wizard](wizard.md), a window that makes your game |
| `placewright-cli.exe` | The [command](command-line.md), for terminals and scripts |
| `placewright-vscode.vsix` | The [extension for VS Code](vscode.md) |
| `runtimes` | The programs your games are made from |
| `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD-PARTY-NOTICES.txt` | The [licences](licence.md) |
