#!/usr/bin/env bash
# Cook the template game's places and build the game with trunk into
# target/slice/dist: the build the site deploys at demo/. build.sh beside it
# runs this, and so does `just slice-web`, so the two cannot drift apart.
# CARGO_BUILD_JOBS bounds cargo, the content step and wasm-opt; it defaults to
# four.
#
# places.sh beside this names the places to cook, and `ASHLAR_PLACES`
# overrides it, with commas. The game is compiled with the same list, and its
# panel offers only those; a browser cannot look for a place's files before it
# asks for them.
#
# ASHLAR_PEOPLE_MAPS is how large the people's maps are cooked, `full` or
# `half`; the content step's `--people-maps`. `just slice-web` leaves it at
# `full` and the site's build asks for `half`, a quarter of the maps' bytes.
# Either way the step cooks the people again when the size changes, into the
# same directories, so a run at `half` leaves half-size people in the game's
# asset root until the content step next runs without it.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$root"

jobs="${CARGO_BUILD_JOBS:-4}"
people_maps="${ASHLAR_PEOPLE_MAPS:-full}"
# shellcheck source=places.sh
source "$root/examples/web/site/places.sh"

# The people are cooked from the body pack; without it the places are empty.
"$root/examples/web/site/bodypack.sh"

# Each place with its block-compressed copy of the maps, which is the one a
# desktop GPU loads, beside the raw one every adapter can sample. The step
# writes under examples/integration-game/assets, which git ignores, and
# replays its cache under target/integration-content/cache when it has one.
cargo build -j "$jobs" --release -p integration-content --features bc
for place in ${places//,/ }; do
    "$root/target/release/integration-content" --threads "$jobs" --place "$place" --people-maps "$people_maps"
done

# The cargo profile is `release`, which index.html names. `BINARYEN_CORES`
# bounds wasm-opt. Trunk reads NO_COLOR as a boolean and refuses the common
# `NO_COLOR=1`.
if [ -n "${NO_COLOR:-}" ]; then
    export NO_COLOR=true
fi
cd "$root/examples/integration-game"
ASHLAR_PLACES="$places" CFLAGS="" CXXFLAGS="" CARGO_BUILD_JOBS="$jobs" BINARYEN_CORES="$jobs" trunk build --release
