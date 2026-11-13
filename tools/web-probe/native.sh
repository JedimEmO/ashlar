#!/usr/bin/env bash
# The native half of the performance baseline: `scene-stats` over every scene,
# then `scene-frames` over the web scenes, the metropolis's lighting and
# camera variants, each level of detail forced on its own, and the handheld
# tier. Run `cargo build --release -p ashlar-web-probe` first.
#
#   tools/web-probe/native.sh [out-dir]
#
# Everything runs on the CPUs in PROBE_CPUS (default 0-5).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$here/../.."
out="${1:-$root/target/web-probe/native}"
cpus="${PROBE_CPUS:-0-5}"
bin="$root/target/release"
mkdir -p "$out"

[ -f "$out/scene-stats.tsv" ] || taskset -c "$cpus" "$bin/scene-stats" "$out" > "$out/scene-stats.txt"

frames() {
    taskset -c "$cpus" "$bin/scene-frames" --out "$out/frames.jsonl" "$@" 2>/dev/null | grep '^{' || echo "failed: $*"
}
for scene in hero-gallery metropolis stone-keep timber-cottage stone-bridge city-block city-alley city-landmark corporate-block interior scifi-colony scifi-outpost; do
    frames --scene "$scene"
done
frames --scene metropolis --day
frames --scene metropolis --walk
frames --scene metropolis --day --walk
for level in 0 1 2; do
    frames --scene metropolis --lod "$level"
    frames --scene city-block --lod "$level"
done
frames --scene metropolis --quality handheld
frames --scene metropolis --day --quality handheld
frames --scene city-block --quality handheld
frames --scene interior --interior
