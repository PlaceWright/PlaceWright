#!/usr/bin/env bash
# Runs CI's Linux job in a container, as GitHub's ubuntu-latest runner would: no display,
# no graphics card, four processors. Needs Docker.
#
#   bash scripts/ci-linux.sh             the whole job: bash scripts/check.sh --ci, as CI runs it
#   bash scripts/ci-linux.sh <command>   that command instead, in the same place
#
# What is checked is the working tree as git would commit it, new files included. The
# build is kept in the volume placewright-ci, so a second run is much quicker; remove it
# with: docker volume rm placewright-ci
set -euo pipefail
cd "$(dirname "$0")/.."

# What ci.yml installs is read from ci.yml, so the two cannot come apart.
packages=$(sed -n 's/^ *LINUX_PACKAGES: *"\(.*\)"$/\1/p' .github/workflows/ci.yml)
sdk=$(sed -n 's/^ *WASI_SDK_VERSION: *"\(.*\)"$/\1/p' .github/workflows/ci.yml)
if [[ -z "$packages" || -z "$sdk" ]]; then
    echo "ci-linux: LINUX_PACKAGES or WASI_SDK_VERSION is not in ci.yml" >&2
    exit 1
fi

docker build --tag placewright-ci --build-arg "PACKAGES=$packages" --build-arg "SDK=$sdk" - <<'DOCKERFILE'
# What ubuntu-latest is: a run's log names its image under "Set up job".
FROM ubuntu:26.04
# What the runner's image already has.
RUN apt-get update && apt-get install -y build-essential cmake curl git pkg-config python3 rsync sudo
ARG PACKAGES
RUN apt-get install -y $PACKAGES
ARG SDK
RUN curl -sSfL "https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-${SDK}/wasi-sdk-${SDK}.0-x86_64-linux.tar.gz" | tar -xz -C /opt \
    && mv "/opt/wasi-sdk-${SDK}.0-x86_64-linux" /opt/wasi-sdk
RUN useradd -m runner && mkdir /work && chown runner /work
USER runner
RUN curl -sSfL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
ENV PATH=/home/runner/.cargo/bin:$PATH WASI_SDK_PATH=/opt/wasi-sdk REQUIRE_WASI_SDK=1 PLACEWRIGHT_REQUIRE_GRAPHICS=1
RUN curl -sSfL https://get.nexte.st/latest/linux | tar -xz -C ~/.cargo/bin
VOLUME /work
DOCKERFILE

# The tree, through an index of its own so the real one is left alone, with the line
# endings the runner's checkout has.
index=$(mktemp)
trap 'rm -f "$index"' EXIT
cp "$(git rev-parse --git-path index)" "$index"
GIT_INDEX_FILE="$index" git add --all
tree=$(GIT_INDEX_FILE="$index" git write-tree)

command=("$@")
[[ $# -gt 0 ]] || command=(xvfb-run -a bash scripts/check.sh --ci)
# Files that have not changed keep their time, so cargo builds only what has. --init,
# since xvfb-run waits for ever for its display when it is the first process.
git -c core.autocrlf=false -c core.eol=lf archive "$tree" |
    MSYS_NO_PATHCONV=1 docker run --rm --init --interactive --cpus 4 --volume placewright-ci:/work placewright-ci bash -c '
        set -euo pipefail
        rm -rf /tmp/tree && mkdir -p /tmp/tree /work/repo
        tar -x -C /tmp/tree
        rsync -r --links --perms --checksum --delete --exclude /target --exclude /.git /tmp/tree/ /work/repo/
        cd /work/repo
        # A checkout, as the runner has: the link check asks git for the files.
        git init --quiet && git add --all
        export CARGO_HOME=/work/cargo RUSTUP_HOME=/work/rustup
        rustup show active-toolchain || rustup toolchain install
        exec "$@"' ci-linux "${command[@]}"
