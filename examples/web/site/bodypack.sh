#!/usr/bin/env bash
# Build the body pack the template game's people are cooked from, into
# assets/people/canonical.bodypack, when it is not there. game.sh beside it
# runs this, and so does the Pages workflow.
#
# The pack is not in the repository. `ashlar-people-packer pack-anny` makes it
# from a clone of naver/anny, which is Apache-2.0 and carries MakeHuman's CC0
# body data. The clone goes under target/people/upstream/anny, at the commit
# below, so every build packs the same bytes: the pack this commit makes is
# 6,001,663 bytes.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$root"

anny_commit="8f35dc2df1c4062fd2fae86734f9705de50c0c2b"
anny="$root/target/people/upstream/anny"
pack="$root/assets/people/canonical.bodypack"
jobs="${CARGO_BUILD_JOBS:-4}"

if [ -f "$pack" ]; then
    echo "the body pack is there: $pack"
    exit 0
fi

# A clone is taken as it is only when it is whole and at the commit: the
# packer's first file is there and HEAD is the pin. A build cache can restore
# `target/` with the clone's directories and without their files, which is
# what a hosted run met on 2026-11-30, so a clone that fails either test is
# fetched again.
whole() {
    [ -f "$anny/src/anny/data/mpfb2/3dobjs/base.obj" ] \
        && [ "$(git -C "$anny" rev-parse HEAD 2>/dev/null)" = "$anny_commit" ] \
        && git -C "$anny" diff --quiet HEAD 2>/dev/null
}
if ! whole; then
    # One commit and no history: the data is about 130 MB.
    rm -rf "$anny"
    mkdir -p "$anny"
    git -C "$anny" init --quiet
    git -C "$anny" remote add origin https://github.com/naver/anny.git
    git -C "$anny" fetch --quiet --depth 1 origin "$anny_commit"
    git -C "$anny" checkout --quiet FETCH_HEAD
fi

cargo run -j "$jobs" --release -p ashlar-people-packer -- pack-anny --anny-dir "$anny" --out "$pack"
