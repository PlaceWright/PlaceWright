# Working notes

How work on this repo is carried out. These are the owner's standing preferences for any agent.

## Subagents

- Split work across subagents where slices can run in parallel, each in its own worktree, and merge each one's branch after running the check on the merged tree.
- Run subagents on Opus 5.6 (`model: "opus"`). Keep the session's own model for one only when the task clearly needs it, and say so.
- Say which model each subagent got.
- Give two subagents running at once separate crates to work in. Two that edit the same crate are run one after the other: the second otherwise spends its time merging the first's work and running every check again.
- Keep a brief to what the slice needs. Each extra measurement, document or check asked for is time the subagent spends.

## Checks

- A change to docs alone runs `python scripts/check-links.py` and no build.
- While working on code, `bash scripts/check.sh --quick` (format, lint, tests) is the loop; `bash scripts/check.sh` runs once at the end. A browser check runs only when the change touches what the page uses.
- After merging a branch whose check passed on the same `main`, the check is not run again; it is run on the merged tree when `main` had moved.
- Each worktree builds into its own target folder. A build folder is deleted with its worktree, and one kept for checking merges is cleared when it passes about 10 GB.
