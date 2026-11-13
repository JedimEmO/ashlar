#!/usr/bin/env bash
# The world scenes and the villa through `world-frames`: every scene along the
# whole camera path at 1280x800, then the terrain alone, full screen at
# 2560x1440, from the near and the far view. One JSON line per segment.
#
#   tools/web-probe/world.sh <label> [out-file]
#
# Build first: cargo build --release -p ashlar-web-probe --bin world-frames
# Bound it from outside on a machine that needs it: CPUS=9-11 tools/web-probe/world.sh before
set -u
root="$(cd "$(dirname "$0")/../.." && pwd)"
label="${1:?a label for the run, such as before or after}"
out="${2:-$root/target/web-probe/native/world-frames.jsonl}"
cpus="${CPUS:-0-5}"
bin="${BIN:-$root/target/release/world-frames}"
shots="$(dirname "$out")/world-shots"

run() {
    taskset -c "$cpus" "$bin" --label "$label" --out "$out" --shots "$shots" "$@" \
        > "$(dirname "$out")/world-frames-$label-$(echo "$*" | tr ' /' '__').log" 2>&1 \
        || echo "failed: $*"
}

for scene in grove canyon alpine timberline villa river-hamlet river-kingdom metropolis-large; do
    run --scene "$scene"
done
for scene in alpine river-kingdom; do
    run --scene "$scene" --only-terrain --size 2560x1440 --segments near,across,far --still
done
