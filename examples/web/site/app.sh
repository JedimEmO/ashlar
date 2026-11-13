#!/usr/bin/env bash
# Build the web demo with trunk into target/web/dist: the build the site
# deploys. build.sh beside it runs this, and so does the Web workflow, so the
# two cannot drift apart. CARGO_BUILD_JOBS bounds cargo and wasm-opt; it
# defaults to four.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
jobs="${CARGO_BUILD_JOBS:-4}"

# The cargo profile is `web-release`, which index.html names and
# examples/web/.cargo/config.toml defines. `CARGO_BUILD_JOBS` reaches cargo
# through the environment, and `BINARYEN_CORES` bounds wasm-opt, which would
# otherwise take every core for several minutes.
# Trunk reads NO_COLOR as a boolean and refuses the common `NO_COLOR=1`.
if [ -n "${NO_COLOR:-}" ]; then
    export NO_COLOR=true
fi
cd "$root/examples/web"
CFLAGS="" CXXFLAGS="" CARGO_BUILD_JOBS="$jobs" BINARYEN_CORES="$jobs" trunk build --release
