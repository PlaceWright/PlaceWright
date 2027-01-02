#!/usr/bin/env bash
# The commit the programs are built from, for placewright-server to say as it starts.
# For a script that builds them to source, from the repo's root:
#   source scripts/commit.sh
#
# Exports PLACEWRIGHT_COMMIT: the commit's full hash, with -modified after it if a file
# the programs are made from is not as it is there. It is left as it is when set already,
# as it is in linux-build.sh's container, which has no git folder, and is empty where git
# cannot tell.
if [[ -z "${PLACEWRIGHT_COMMIT+set}" ]]; then
    PLACEWRIGHT_COMMIT="$(git rev-parse --verify --quiet HEAD 2>/dev/null || true)"
    if [[ -n "$PLACEWRIGHT_COMMIT" && -n "$(git status --porcelain -- .cargo assets branding \
        crates docs/theme installer Cargo.lock Cargo.toml rust-toolchain.toml)" ]]; then
        PLACEWRIGHT_COMMIT+="-modified"
    fi
fi
export PLACEWRIGHT_COMMIT
