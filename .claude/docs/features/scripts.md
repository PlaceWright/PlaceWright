# Luau scripts

The detail of the Luau scripts row of the [feature list](index.md). How it works is in [the scheduler and the Luau binding](../design/scheduler-and-luau.md) and [client scripts](../design/client-scripts.md).

Everything here is Built unless its note says otherwise. What is a guess is in [to verify](../design/to-verify.md).

## Scripts

| What | Note |
|---|---|
| `Script`, `LocalScript`, `ModuleScript` | |
| `Enabled`, `Disabled`, `RunContext` | A change starts or stops the script |
| A script added, cloned in, moved in or enabled later | Starts |
| A script destroyed or disabled | Stops: its threads are not resumed again and its connections end. So does one that moves to where its kind does not run; one taken out of the tree and not destroyed goes on |
| `script` | A file that `--script` runs has one too: an instance of the file's name that is not in the tree |
| `require` | By instance, or by a path that starts with `./`, `../`, `@self/` or `@game/`. It waits for a module that yields. An asset id runs the `MainModule` of [the game's own model](assets.md#by-id-in-a-running-game) of that id, on the server |
| `loadstring` | Follows `ServerScriptService.LoadStringEnabled`, and is never there on a client |

## Globals and libraries

| Name | Members |
|---|---|
| Roblox's own | `game`, `Game`, `workspace`, `Workspace`, `script`, `shared`, `_G`, `Enum`, `print`, `warn`, `wait`, `spawn`, `delay`, `tick`, `time`, `elapsedTime`, `version`, `printidentity`, `typeof`, `stats`, `UserSettings`, `ypcall` |
| Luau's own | `assert`, `error`, `gcinfo`, `collectgarbage("count")`, `getfenv`, `setfenv`, `getmetatable`, `setmetatable`, `ipairs`, `pairs`, `next`, `newproxy`, `pcall`, `xpcall`, `rawequal`, `rawget`, `rawlen`, `rawset`, `select`, `tonumber`, `tostring`, `type`, `unpack`, `_VERSION` |
| `task` | `wait`, `spawn`, `defer`, `delay`, `cancel`. `synchronize` and `desynchronize` belong to parallel Luau |
| `math`, `string`, `table`, `bit32`, `buffer`, `vector`, `utf8`, `coroutine`, `os`, `debug` | Whole. `debug`'s memory categories and profile labels are taken and measure nothing |
| `settings()` | Refused with Roblox's own error, as it is a plugin's |
| `UserSettings()`, `stats()` | Enough for a game that asks. `UserGameSettings` keeps what is set for the run, `SavedQualityLevel` is the player's [graphics quality](../design/core-menu.md) and is only read, and `InFullScreen` and `FullscreenChanged` follow the player's window or page |

## Services

| Service | Members |
|---|---|
| `LogService` | `MessageOut`, `GetLogHistory`, `ClearOutput`, `Output`, `Info`, `Warn`, `Error`, `Log`, `GetLogger`. `ServerMessageOut` is on no public page and is not there |
| `ScriptContext` | `Error`, with the message, the trace and the script |
| `RunService` | Every step and render signal, `IsServer`, `IsClient`, `IsStudio`, `IsRunning`, `IsEdit`, `IsRunMode`, `BindToRenderStep`, `UnbindFromRenderStep`, and [the rest](services.md#runservice-beyond-its-signals) |
| `HttpService`, `ContentProvider`, `Debris`, `TextService`, `LocalizationService` | In [services](services.md) |

Parallel Luau (`Actor`, `ConnectParallel`, `SharedTable`) is [a row of its own](index.md#niche).

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `LuaSourceContainer`, `BaseScript` | Built | What every script is, for `IsA` |
| `Logger` | Built | From `GetLogger`: `Name`, `FullPath`, `GetLogger`, `Output`, `Info`, `Warn`, `Error`, `Log` and `MessageOut`, which each logger above it hears too |
| `Actor`: `SendMessage`, `BindToMessage`, `BindToMessageParallel` | Not built | With parallel Luau. An `Actor` is a `Model`, and scripts in it run |
| `SharedTableRegistry` | Not built | With parallel Luau |
