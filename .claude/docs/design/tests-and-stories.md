# Tests and interface stories

Part of the [headless core design](../core-design.md): what running a [roblox-ts](https://roblox-ts.com) game's tests and showing its interface stories needs of us. Neither command is built: they are slices 3 and 6 of [M14](../editor.md#m14-dev-runner-l). The interfaces here are **Proposed**.

## Lunit

[Lunit](https://github.com/brandondkong/lunit) (`@rbxts/lunit`, MIT) is a test library whose tests are methods marked `@Test` in classes, one class to a module named `*.test` or `*.spec`.

**It runs on the headless core as it is.** Tried with version 4.4.1 and roblox-ts 3.0.0, compiled, built to `.rbxlx` with Rojo 7.7.0 and run with `placewright-cli run`:

- A project of ours: tests that pass, fail by an assertion, an error, a thrown table and after a wait, run out of time, have rows (`@Each`), retries and repeats, are skipped, make instances, hear a signal and let a part fall. Each ended as it was written to.
- Lunit's own tests: 93 of 95 pass and 1 is skipped as only for Lune. The other, `runtimeTagsSkipTestsForTheOtherRuntime`, expects the count of hooks that is right under Lune; three of its four tests run anywhere that counts as Roblox, as we do.
- The same results were not compared with a run in Studio.

**Starting a suite.** `TestRunner.new({ roots }):run(options)` finds the modules under the roots, or `TestRunner:fromClasses(classes)` takes classes already loaded. `options` has `tests` (exact `Class.method` names), `filter`, `tags`, `excludeTags`, `bail` and `reporter`. `describe(options)` lists what would run, without running it. A module is loaded with `RuntimeLib.import(script, module)`: the modules of a roblox-ts package read `_G[script]`, which a plain `require` leaves empty.

**Reading results.** `run` returns a promise of a table: the counts, and `tests`, from each class to its results (`method.name`, `label`, `passed`, `skipped`, `errorMessage`, `elapsedTimeMs`, `caseIndex`). `reporter.onTestStart` and `onTestEnd` are called as it goes, with the reporter itself first, and name the test but not its class.

**What a runner must do that Lunit does not:**

| Case | Alone | A runner |
|---|---|---|
| A test fails | The command ends well: a failed test is no script error | Fails by the counts |
| A module does not load | A warning, and its tests are missing | Loads each module itself, and counts one that fails as a failure |
| A test loops for ever | The [script timeout](scheduler-and-luau.md#the-luau-binding) stops the whole run, with no results | Keeps which test had started, calls it failed, and runs the rest in a new runtime |
| A test waits for ever | The run never ends | Gives each test a limit in simulated time, and does the same |
| Many slow tests | They share one turn, and its 10 seconds | Waits a step in `onTestEnd`, so that each has its own |

- **Times** read `os.clock`, which `run` gives in simulated time: a wait of half a second reads 517 ms and takes none, and a slow sum reads 0.
- **Positions** in messages are of the compiled Luau. The compiler writes no source map.

**The VS Code extension** [Lunit Test Companion](https://github.com/Shadercloud/lunit-vscode-companion) (MIT) finds the tests by reading the TypeScript, and runs them under Lune or in Studio. It gets results from a script of its own, by `onTestEnd`: a printed line for each test, `@@LUNIT_RESULT@@` and then the class, label, status, milliseconds and error, parted by tabs, with the texts in base64. Its command line has `--json`, filters, and the exit codes 0, 1 for a failure and 2 for a run that could not be made.

### `placewright-cli test`

```text
placewright-cli test [<placewright.toml>] [--place <id>] [--filter <text>]... [--test <Class.method>]...
                     [--tag <tag>]... [--exclude-tag <tag>]... [--bail] [--list]
                     [--json] [--junit <file>] [--test-timeout <seconds>] [--size <width>x<height>]
```

- **The host** is that of `run` with what a test of an interface or of saved data needs: after the player joins, `set_viewport_size` and `start_client_scripts`, and stores in memory given with `set_stores`. With the first two, tried in `run`, `AbsoluteSize`, `TextBounds` and the camera read as in the player. Without them a size is 0. It is one runtime that is both server and client, so a remote is fired and heard in one test. It steps until the run is done, not for a number of steps.
- **For people** it prints Lunit's own report.
- **`--json`** writes one object a line to standard output, everything else going to standard error: `plan` (class, module, method, tags, rows), `start`, `result` (class, method, label, `passed`, `failed` or `skipped`, milliseconds, message, file), `load-failed` and `done` with the counts. `--list` stops after `plan`. Our VS Code extension reads this, and the companion can with a third way to run.
- **`--junit`** writes the XML that build servers read.
- **Exit codes** are the companion's: 0, 1, 2.
- **The file** of a result is the compiled module's, found through the project's tree, and the `.ts` of the same name under `rootDir` where there is one.
- **A package** of roblox-ts has no place. The command makes its tree: `include`, the scopes of `node_modules`, and the package among them.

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

**What was run.** A React story of ours (`@rbxts/react` and `@rbxts/react-roblox` 17.3.13, MIT) with six controls and an effect, by a script of 30 lines that does as the table says:

- On the headless core it was mounted in a `ScreenGui`, and its button and rows were there; new values changed the same button in place and took two rows away; unmounting ran the effect's end and left nothing.
- In the hidden player it was mounted in frames of three sizes and drawn.
- A function story was mounted and cleaned up. Roact, Fusion, Vide, Iris and generic stories were not run.

### `placewright-cli stories`

```text
placewright-cli stories [<placewright.toml>] [--place <id>] [<story>] [--size <width>x<height>]...
                        [--set <control>=<value>]... [--screenshot <folder>] [--list]
```

- **With no more than a project** it opens the dev runner's window: the stories by storybook on the left, the story in the middle, at each of the sizes chosen, and its controls beside it. The list and the controls are the window's own `egui`, not instances, so that a story sees only itself.
- **Each story at each size is a client runtime of its own,** with that viewport, so `ViewportSize`, `AbsoluteSize` and a `ScreenGui` in a portal are right at every size. The place's own scripts do not run. Its `target` is a `Frame` as large as the screen.
- **A saved file** ends the runtimes and starts new ones. The values are kept by the window, by the control's name and type: one whose type is another now, or that is no longer in the list or the range, goes back to its default. An `Object` is kept by its path.
- **`--screenshot`** draws each size to a file with no window, for checks and for [our tests](../editor.md#m14-dev-runner-l).
- **The host in Luau** is one script of ours, which makes the kinds alike: `mount(story, target, values)`, `change(values)`, `unmount()`. React comes first, then function and generic, which need no library, and then the others.
