#!/usr/bin/env bash
# The browser half of the performance baseline: every web scene on a desktop
# viewport and an emulated phone, draw counts, the metropolis by day, by night
# and at street level, and CPU profiles of the heaviest views.
#
#   tools/web-probe/baseline.sh [build] [out-dir]
#
# `build` is a directory under target/web-probe/www (default `names`); results
# go to `out-dir` (default target/web-probe/results/<build>). Chrome is held to
# the CPUs in PROBE_CPUS (default 0-5), like every build on this machine.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
build="${1:-names}"
out="${2:-$here/../../target/web-probe/results/$build}"
cpus="${PROBE_CPUS:-0-5}"
mkdir -p "$out"
scenes="hero-gallery metropolis stone-keep timber-cottage stone-bridge city-block city-alley city-landmark corporate-block interior scifi-colony scifi-outpost"

probe() {
    taskset -c "$cpus" node "$here/probe.mjs" --build "$build" --out "$out" --uncapped "$@" \
        | head -1 | tee -a "$out/summary.jsonl"
}

for scene in $scenes; do
    probe --scene "$scene" --label "desktop_$scene"
    probe --scene "$scene" --phone --label "phone_$scene"
    probe --scene "$scene" --draws --label "draws_$scene"
done

probe --scene metropolis --query "night=0" --label "desktop_metropolis_day"
probe --scene metropolis --query "walk=1" --label "desktop_metropolis_street"
probe --scene metropolis --query "night=0&walk=1" --label "desktop_metropolis_street_day"
probe --scene metropolis --query "night=0" --phone --label "phone_metropolis_day"
probe --scene metropolis --query "night=0" --draws --label "draws_metropolis_day"
probe --scene metropolis --query "walk=1" --draws --label "draws_metropolis_street"

probe --scene metropolis --profile --label "profile_metropolis"
probe --scene metropolis --query "night=0" --profile --label "profile_metropolis_day"
probe --scene metropolis --query "walk=1" --profile --label "profile_metropolis_street"
probe --scene metropolis --phone --profile --label "profile_phone_metropolis"
probe --scene stone-keep --profile --label "profile_stone-keep"
probe --scene city-block --profile --label "profile_city-block"

probe --scene metropolis --gpu-timer --label "gputimer_metropolis"
