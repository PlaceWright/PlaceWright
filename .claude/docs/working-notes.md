# Working notes

How work on this repo is carried out. These are the owner's standing preferences for any agent.

## A new machine

Run `bash scripts/dev-setup.sh` once. It installs `cargo-nextest` and `sccache`, has cargo compile through `sccache` for the user, adds the browser target, fills the worktree pool, and says what else is missing (the WASI SDK, `node`, `ffmpeg`). Before starting subagents, `bash scripts/worktree-pool.sh list` shows whether the machine has a pool; if it shows nothing, run the setup first.

## Subagents

- Split work across subagents where slices can run in parallel, each in its own worktree, and merge each one's branch after running the check on the merged tree.
- **A subagent works in a worktree from the pool,** which is already built, so it compiles only what it changes:
  1. `bash scripts/worktree-pool.sh take` prints the path of a free worktree, on `main` as it is now, and marks it taken. Its branch is `pool-<k>`.
  2. Start the subagent with no worktree isolation of its own, and tell it in its brief to work only in that path, on that branch, with absolute paths.
  3. When its branch is merged into `main`, `bash scripts/worktree-pool.sh give <k>` frees the worktree. It refuses while the worktree has changes or commits that `main` lacks.
  4. `bash scripts/worktree-pool.sh fill <n>` makes the pool `n` large and builds every free worktree again. Run it in the background when the machine is idle, not while subagents are compiling.
- When none is free, make the pool larger. A worktree made fresh for a subagent builds the whole workspace from nothing; `sccache` spares it only the dependencies.
- A worktree finds the WASI SDK in the main checkout's `tools/` by itself.
- Run subagents on Opus 5.6 (`model: "opus"`). Keep the session's own model for one only when the task clearly needs it, and say so.
- Say which model each subagent got.
- Give two subagents running at once separate crates to work in. Two that edit the same crate are run one after the other: the second otherwise spends its time merging the first's work and running every check again.
- Keep a brief to what the slice needs. Each extra measurement, document or check asked for is time the subagent spends.

## Checks

- A change to docs alone runs `python scripts/check-links.py` and no build.
- While working on code, `bash scripts/check.sh --quick` (format, lint, tests) is the loop; `bash scripts/check.sh`, which also lints the browser's crates, runs once at the end. `--ci` adds the builds CI makes; run it when a change touches a crate's features or dependencies, or what is linked for the browser.
- A test that takes more than about ten seconds is given a priority in `.config/nextest.toml`, and one that draws or opens a window goes in its `graphics` group. A browser check runs only when the change touches what the page uses.
- After merging a branch whose check passed on the same `main`, the check is not run again; it is run on the merged tree when `main` had moved.
- Checked work is merged into `main` in the main checkout, and `main` is pushed from there. A worktree's branch is never pushed to `main` on GitHub: the owner's own checkout would fall behind it.
- Builds and tests give way to whoever works at the machine: `check.sh` and `check-android.sh` lower their own priority, and a shell that runs `cargo` by itself begins with `. scripts/low.sh`. The tests also draw on the graphics card, which no priority divides, so how smooth a window feels is judged while none run.
- A merge commit says what it brings in, as in "Merge the joining of world files, and merge-file for git", and never only names a branch or a worktree. That goes for taking `main` into a branch too: `git merge main -m "Take in <what main gained>"`, not git's own "Merge branch 'main' into pool-3".
- Each worktree builds into its own target folder. A pool worktree keeps its folder from one task to the next; a fresh one's is deleted with it.
- **Build and test files wear the disk, so nothing is written that another build already has.** Do not clear a build folder to save space: that writes it all again. `worktree-pool.sh give` deletes only [what newer builds took the place of](../../scripts/prune-target.py), and `python scripts/prune-target.py` does so for the main checkout.
- A new crate has `placewright-unify.workspace = true` among its dev-dependencies. After adding a dependency, or changing one's version or features, run `python scripts/unify-features.py`. It keeps `cargo nextest run -p <crate>` from compiling again, under other names, what the whole workspace's tests are made of; with `--check` it says whether that holds.
- A test that writes a game and does not play it builds with `Effort::Bare`, whose packs leave out the 25 MB of the engine's own fonts and terrain images. A test that needs a copy of a program to run uses `placewright_testkit::process::place_program`, which writes none.
