# Working notes

How work on this repo is carried out. These are the owner's standing preferences for any agent.

## Subagents

- Split work across subagents where slices can run in parallel, each in its own worktree, and merge each one's branch after running the check on the merged tree.
- Run subagents on Opus 5.5 (`model: "opus"`). Keep the session's own model for one only when the task clearly needs it, and say so.
- Say which model each subagent got.
