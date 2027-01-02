# Tests and interface stories

Part of the [headless core design](../core-design.md): running a [roblox-ts](https://roblox-ts.com) game's tests, and what showing its interface stories needs of us. They are slices 3 and 6 of [M14](../editor.md#m14-dev-runner-l). [`placewright-cli test`](#placewright-cli-test) is built and `stories` is not. The interfaces of both are **Proposed**.

## Lunit

[Lunit](https://github.com/brandondkong/lunit) (`@rbxts/lunit`, MIT) is a test library whose tests are methods marked `@Test` in classes, one class to a module named `*.test` or `*.spec`.

**It runs on the headless core as it is.** Tried with version 4.4.1 and roblox-ts 3.0.0, by `placewright-cli test`:

- A project of ours: tests that pass, fail by an assertion, an error, a thrown table and after a wait, run out of time, have rows (`@Each`), retries and repeats, are skipped, make instances, hear a signal and let a part fall. Each ended as it was written to.
- Lunit's own tests: 93 of 95 pass and 1 is skipped as only for Lune. The other, `runtimeTagsSkipTestsForTheOtherRuntime`, expects the count of hooks that is right under Lune; three of its four tests run anywhere that counts as Roblox, as we do.
- The same results were not compared with a run in Studio: [the steps are written down](to-verify.md).

**Starting a suite.** `TestRunner.new({ roots }):run(options)` finds the modules under the roots, or `TestRunner:fromClasses(classes)` takes classes already loaded. `options` has `tests` (exact `Class.method` names), `filter`, `tags`, `excludeTags`, `bail` and `reporter`. `describe(options)` lists what would run, without running it. A module is loaded with `RuntimeLib.import(script, module)`: the modules of a roblox-ts package read `_G[script]`, which a plain `require` leaves empty.

**Reading results.** `run` returns a promise of a table: the counts, and `tests`, from each class to its results (`method.name`, `label`, `passed`, `skipped`, `errorMessage`, `elapsedTimeMs`, `caseIndex`). `reporter.onTestStart` and `onTestEnd` are called as it goes, with the reporter itself first, and name the test but not its class.

**What the runner does that Lunit does not:**

| Case | Lunit alone | `placewright-cli test` |
|---|---|---|
| A test fails | The command ends well: a failed test is no script error | Fails |
| A module does not load, or gives no class | A warning, and its tests are missing | Loads each module itself, and counts one that fails as a problem, which fails the run |
| A test loops for ever | The [script timeout](scheduler-and-luau.md#the-luau-binding) stops the whole run, with no results | Knows which test had started, calls it failed, and runs the rest in a new runtime |
| A test waits for ever | The run never ends | Gives each test a limit in simulated time, and does the same |
| Many slow tests | They share one turn, and its 10 seconds | Waits a step in `onTestEnd`, so that each has its own |

- **The order of classes is not kept.** Each call of `describe` or `run` sorts the runner's classes again, and the sort moves those of one rank about. So the order that is described is not the order of the run.
- **Times** read `os.clock`, which `run` gives in simulated time: a wait of half a second reads 517 ms and takes none, and a slow sum reads 0.
- **Positions** in messages are of the compiled Luau. The compiler writes no source map.

**The VS Code extension** [Lunit Test Companion](https://github.com/Shadercloud/lunit-vscode-companion) (MIT) finds the tests by reading the TypeScript, and runs them under Lune or in Studio. It gets results from a script of its own, by `onTestEnd`: a printed line for each test, `@@LUNIT_RESULT@@` and then the class, label, status, milliseconds and error, parted by tabs, with the texts in base64. Its command line has `--json`, filters, and the exit codes 0, 1 for a failure and 2 for a run that could not be made.

### `placewright-cli test`

```text
placewright-cli test [<placewright.toml | place | package>] [--place <id>]
                     [--filter <text>]... [--test <Class.method>]...
                     [--tag <tag>]... [--exclude-tag <tag>]... [--bail] [--list]
                     [--json] [--junit <file>] [--test-timeout <seconds>] [--size <width>x<height>]
```

It is in `crates/cli/src/test`: `target.rs` finds what is tested, `harness.luau` runs in the game, `suite.rs` is the run over one or more runtimes, `stores.rs` is the stores it gives a game, `files.rs` turns a position in a message into a file, and `report.rs` and `junit.rs` write. Everything below is **Proposed**.

**What is tested.** The path is a `placewright.toml`, a place, a `package.json`, or a folder with one of them, looked for in that order; with none it is the current folder. A folder whose project is a model and that has a `package.json` is a package. Modules under a `node_modules` are left out, as they are the tests of what the game uses.

**A package** of roblox-ts has no place, so it is put in one: `RuntimeLib` from the compiler's `include`, the scopes `@rbxts`, `@rbxts-js` and those of `typeRoots`, and the package among them. It is a project file in the system's temporary folder, which goes with the command.

**The host** is that of `run`, `headless.rs`, with what a test of an interface or of saved data needs: a screen of `--size`, 1280x720 by default, client scripts, `RenderStepped` before each step, and stores in memory. It is one runtime that is both server and client, so a remote is fired and heard in one test. The place's own scripts run, and an error in one of them fails no test.

**The harness** prints each event as a line with a mark that the host takes out of the output. It has one Lunit runner for each class, so that the class and the end of its hooks are known, and one more that knows all the classes, for `@Only`, `@Order` and the filters. That one is given a class that inherits from the real one and has an empty constructor, so that a test class is made once. Lunit tells of each try of a test: by `retries` and `repeats` of its `method` the harness tells which try is the last, and only that is a result.

**What never ends.** `--test-timeout` is how long a test, a hook or the loading of a module may take in simulated time, 30 seconds by default. It lowers the script timeout of 10 real seconds too where it is less. What did not end is called so, and the rest runs in a new runtime with only the modules that have tests left:

- **A test** has failed. The rows of it that are left are skipped, with that reason.
- **A module** is a problem, and is not loaded again.
- **A hook before the class's first test** fails all of the class's tests.
- **A hook after a test** is a problem, and the class goes on. If it happens again, the tests that are left fail.

**Choosing.** Several `--filter` take what any of them matches; `--test` names a method, with all its rows. `--bail` stops at the first test that fails.

**For people** it prints a report of its own in place of Lunit's: Lunit's comes at the end, so a run that is stopped has none, and it cannot name files. Under each test is what it printed.

**`--json`** writes one object a line to standard output, everything else going to standard error:

| `event` | Further fields |
|---|---|
| `plan` | `class`, `method`, `label`, `tags` of the test and its class, `rows`, `skip`, `module`, `file`, `source` |
| `start` | `class`, `method`, `label`, `row`, `module` |
| `result` | The same, `file`, `source`, `status` (`passed`, `failed`, `skipped`), `ms`, `message`, `at`, `output` |
| `load-failed` | `module`, `file`, `source`, `message`, `at`, `output` |
| `stuck` | A hook that did not end: `after`, the test before it, `message`, `at`, `output` |
| `done` | `passed`, `failed`, `skipped`, `problems` |

`module` and `script` are full names in the game, `row` counts from 0, `at` has `script`, `line`, `file` and `source`, and `output` is a list of `level` (`print`, `warn`, `error`) and `text`, up to 256 KB a test. `--list` stops after `plan`. Our VS Code extension reads this, and the companion can with a third way to run.

**`--junit`** writes the XML that build servers read: a `testsuite` for each class, and one named `Problems`.

**Files.** `file` is the compiled module's, from the reader's `Opened::sources`, and `source` the `.ts` or `.tsx` of the same name under `rootDir` or `rootDirs`, by the nearest `tsconfig.json` and what it `extends`. `at` is the innermost position in the message that is not in a library. Its line is of the Luau. A place file has neither, and is told by full names.

**Exit codes** are the companion's: 0; 1 when a test failed or there was a problem; 2 when nothing could be tested, as with no Lunit, wrong arguments or no test that matches.

**The tests** of the command use a small game in `crates/cli/tests/fixtures/lunit`, whose `RuntimeLib` and Lunit are stand-ins of ours. Lunit's own code is not in the repo.

## Interface stories

[UI Labs](https://ui-labs.luau.page) is a Studio plugin that shows pieces of an interface alone. Its format is public, in its documentation and in its helper package, `@rbxts/ui-labs` (MIT), and **we can read its stories**. The plugin itself is GPL-3.0: its source is not read or used here.

**A story** is a ModuleScript whose name ends in `.story`. It returns one of:

| Kind | Told by | Called | To unmount |
|---|---|---|---|
| Function | It is a function | `story(target)`, once | Call the function it returned |
| React | `react` and `reactRoblox` | Rendered again at each change of a control, in `createRoot(target)`, or `createLegacyRoot` where `renderer` is `"legacy"` | `root:unmount()` |
| Roact | `roact` | The same, with `mount`, `update` | `Roact.unmount` |
| Fusion | `fusion` | `story(props)` once; each control is a `Value` the host sets, made in `props.scope` from Fusion 0.3 on | Destroy the instance or call the function returned; `doCleanup(scope)` |
| Vide | `vide` | `story(props)` once, in a stable scope; each control is a `Source`. An instance it returns goes into the target | Destroy the scope |
| Iris | `iris` | Once, after the host has set Iris up with its input; each control is a `State` | `Shutdown`, and call the function returned, if any |
| Generic | `render` in place of `story` | `render(props)` once, with `converted` and `subscribe(listener)` too | Call the function it returned |

- **The library comes with the story,** so the host holds none. The helpers add a `use` key, but a table written by hand may have none, so a kind is told by its library.
- **Every kind but the function** takes `summary` and `controls`, and its `props` hold `controls`, the values, and `target`, the `Frame` to draw in. A table's `name` is ignored: the module's is shown.
- **`cleanup`** is a further key in the package's types that the documentation does not describe.
- **A storybook** is a module whose name ends in `.storybook`: `name`, `storyRoots`, a list of instances to look under, and `groupRoots`. A story in none is shown all the same.

**Controls** are a table by name. A plain string, number, boolean or `Color3` is a control of its type. The others are tables, `EntryType` `Control`, with `Type`, the default in `ControlValue`, and at times `Order`:

| `Type` | Further keys | The story gets |
|---|---|---|
| `String` | `Filters`, functions of the new and old text | A string |
| `Number` | `Min`, `Max`, `Step`, `Dragger`, `Sensibility` | A number |
| `Boolean`, `Color3` | | The value |
| `Slider` | `Min`, `Max`, `Step` | A number |
| `Choose` | `List`, `DefIndex`, a place in it | One of the list |
| `EnumList` | `List`, by name, and `DefIndex`, a name | One of its values |
| `RGBA` | | `Color` and `Transparency` in a table |
| `Object` | `ClassName`, `Predicator` | An instance or nil |

`EntryType` `ControlGroup` holds more in `Controls`, and gives a table.

**The environment.** UI Labs runs each story with a `require`, `script` and `_G` of its own, so that a module changed is loaded again. A new runtime for each mounting does that here. The helper package also looks in its module's environment for a table named `__hotreload_env_global_injection__`, with `Unmount`, `Reload`, `StoryJanitor`, `InputListener` and others. Without it `Environment.IsStory()` is false, those functions do nothing and input comes from `UserInputService`, which works here as it does not in a plugin. So it can wait; only `GetJanitor`, which then gives nil, is missed.

**What was run.** Stories of ours with the libraries themselves, from npm: React 17.3.13, with UI Labs' helper package and with a table written by hand, Roact 3.0.1, Fusion 0.3, Vide 0.6.1 and Iris 2.3.1, and a generic and a function story. Each is mounted and drawn, and but for the function each follows a control. Iris's small icons are images of Roblox's that no game holds, so they are missing. Fusion 0.2 was run as a stand-in alone.

### `placewright-cli stories`

```text
placewright-cli stories [<placewright.toml | place | package>] [<story>] [--place <id>]
                        [--size <width>x<height>]... [--set <control>=<value>]...
                        [--list | --screenshot <folder>]
```

All of it is the crate `placewright-stories`; the command reads the arguments. What is shown is found as [`test`](#placewright-cli-test) finds it. The first name that is a file or a folder is the project, and another is the story: by its module, by its full name or by any end of that.

| File in `crates/stories/src` | Is |
|---|---|
| `host.luau` | The host in the runtime: finds the stories, makes the kinds alike, and tells each thing as a printed line with a mark |
| `play.rs` | The runtime of one story at one size |
| `control.rs` | The controls: what each may be, and what is kept of it |
| `look.rs` | The story's picture |
| `stories.rs` | What is looked at, with no window: the list, the chosen story, its sizes, its controls, and loading again |
| `panel.rs` | It laid out in any `egui` |
| `canvas.rs`, `shell.rs` | The command's own window |
| `shot.rs` | Pictures as files |

**In another window,** as the editor's: `Panel::show` lays all of it out, or `list`, `bar`, `pictures`, `controls` and `written` a part each. The window calls `Stories::tick` and then `Stories::draw` with its renderer once for each picture, and shows the `egui` image of the program's own, `TextureId::User(pane.id())`, as the overlay image of that number with the top bit set.

**Each story at each size is a runtime of its own,** with that viewport, so `ViewportSize`, `AbsoluteSize` and a `ScreenGui` in a portal are right at every size. It has a player and no character; the place's own scripts do not run, and neither does its interface. The `target` is a `Frame` as large as the screen. A size is drawn by a renderer of its own on the window's device (`WgpuRenderer::beside`), as each has its own letters and images, and only when it looks other than it did.

**Only the interface is drawn,** over a plain dark or light back: no world, and no `BillboardGui` or `SurfaceGui`. A `ViewportFrame` is.

**A saved file** ends the runtimes and starts new ones. The files are those the place was read from, and the assets folder; their times are looked at five times a second. With the real React a change is on the screen about a second after it is saved. The last picture stays until the new one is whole. A control is kept by its name and type if somebody had set it: one whose type is another now, or that is no longer in the list or the range, goes back to its default, and so does one that nobody had set, so that a new default is seen. What a component itself holds, as by `useState`, begins again.

**The mouse** is in whichever picture it is over. The keyboard and the wheel are the picture's that was clicked, until Escape or a click elsewhere.

**roblox-ts** is not compiled here: run `rbxtsc -w`, or [`dev`](dev-runner.md), beside it.

**`--screenshot`** writes a file for each size, `<story>-<width>x<height>.png`, of the story named or of every one, with no window. It exits with 1 if a story could not be shown or wrote an error.

**Proposed:**

- The sizes at first are one of each kind of screen: 844x390, 1180x820 and 1920x1080.
- With no story named, the first is shown.
- A story may run for 3 seconds without yielding, in place of a game's 10: the window stands still as long.
- A story runs for one second of its own time before its picture is written, so that what comes in with a movement is in.
- A module that a game's `node_modules` or `_Index` folder holds is no story of the game's.

**The tests** use the game in `fixtures/projects/stories`, whose React, Roact, Fusion, Vide and Iris are stand-ins of ours. No library's own code is in the repo.
