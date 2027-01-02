#!/usr/bin/env bash
# A pool of worktrees that are already built, so a subagent starts in one that compiles
# only what it changes. See .claude/docs/working-notes.md.
#
#   bash scripts/worktree-pool.sh fill [n]   make n worktrees (2 unless said), bring the
#                                            free ones to main and build them
#   bash scripts/worktree-pool.sh take       print the path of a free one, now taken
#   bash scripts/worktree-pool.sh give <k>   after its branch is merged: free worktree k
#   bash scripts/worktree-pool.sh list       say which are free and which taken
#
# Worktree k is .claude/worktrees/pool-k on the branch pool-k. Its build folder stays with
# it from one task to the next, which is what keeps it warm.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
POOL="$ROOT/.claude/worktrees"

path_of() { echo "$POOL/pool-$1"; }
mark_of() { echo "$POOL/.taken-$1"; }

# Whether worktree k is there and is its own checkout, on its own branch's folder.
own() {
    local dir top
    dir="$(path_of "$1")"
    [[ -e "$dir/.git" ]] || return 1
    top="$(git -C "$dir" rev-parse --show-toplevel 2>/dev/null)" || return 1
    [[ "$(cd "$top" && pwd)" == "$(cd "$dir" && pwd)" && "$(cd "$top" && pwd)" != "$ROOT" ]]
}

each() {
    local dir
    for dir in "$POOL"/pool-*/; do
        [[ -d "$dir" ]] || continue
        dir="${dir%/}"
        # Only pool-<number>, and only a worktree of its own: never a plain folder, from
        # which git would act on the checkout above it.
        [[ "${dir##*/pool-}" =~ ^[0-9]+$ ]] || continue
        own "${dir##*/pool-}" && echo "${dir##*/pool-}"
    done
}

# Puts a free worktree on main as it is now. Nothing of a task is left in a free one.
to_main() {
    own "$1" || { echo "worktree-pool: pool-$1 is not a worktree of its own" >&2; exit 1; }
    git -C "$(path_of "$1")" checkout -q -B "pool-$1" main
    git -C "$(path_of "$1")" reset -q --hard main
    git -C "$(path_of "$1")" clean -q -fd
}

# Deletes what newer builds took the place of, which Cargo never does. What the next build needs
# stays, so nothing is written again for it.
prune() {
    local python
    for python in python3 python py; do
        if "$python" -c '' 2>/dev/null; then
            "$python" "$ROOT/scripts/prune-target.py" "$(path_of "$1")/target" >&2 || true
            return
        fi
    done
}

# Builds what the check builds, and runs no test.
warm() {
    bash "$(path_of "$1")/scripts/check.sh" --warm
}

case "${1:-}" in
fill)
    mkdir -p "$POOL"
    for k in $(seq 1 "${2:-2}"); do
        if [[ ! -d "$(path_of "$k")" ]]; then
            git worktree add -q -B "pool-$k" "$(path_of "$k")" main
        fi
    done
    for k in $(each); do
        if [[ -d "$(mark_of "$k")" ]]; then
            echo "pool-$k: taken, left as it is"
            continue
        fi
        to_main "$k"
        echo "pool-$k: building"
        warm "$k"
        echo "pool-$k: ready"
    done
    ;;
take)
    for k in $(each); do
        # Making the folder is what takes it: only one of two askers can.
        if mkdir "$(mark_of "$k")" 2>/dev/null; then
            to_main "$k"
            path_of "$k"
            exit 0
        fi
    done
    echo "worktree-pool: none is free; run: bash scripts/worktree-pool.sh fill <n>" >&2
    exit 1
    ;;
give)
    k="${2:?give which? a number, as in pool-<k>}"
    k="${k##*pool-}"
    dir="$(path_of "$k")"
    own "$k" || { echo "worktree-pool: there is no pool-$k" >&2; exit 1; }
    if [[ -n "$(git -C "$dir" status --porcelain)" ]]; then
        echo "worktree-pool: pool-$k has changes that are not committed" >&2
        exit 1
    fi
    if [[ -n "$(git -C "$dir" log --oneline main..HEAD)" ]]; then
        echo "worktree-pool: pool-$k has commits that main has not; merge them first" >&2
        exit 1
    fi
    to_main "$k"
    prune "$k"
    rmdir "$(mark_of "$k")" 2>/dev/null || true
    echo "pool-$k: free"
    ;;
list)
    for k in $(each); do
        if [[ -d "$(mark_of "$k")" ]]; then
            echo "pool-$k taken $(git -C "$(path_of "$k")" log --oneline -1)"
        else
            echo "pool-$k free  $(git -C "$(path_of "$k")" log --oneline -1)"
        fi
    done
    ;;
*)
    sed -n '2,12p' "$0" >&2
    exit 2
    ;;
esac
