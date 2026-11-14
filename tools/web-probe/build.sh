#!/usr/bin/env bash
# Build the web demo for measurement into target/web-probe/www/<name>.
#
#   tools/web-probe/build.sh <name> [options]
#
#   --stock        build exactly as the site does (wasm-opt -Oz, names stripped),
#                  for measuring the download; the default keeps the function
#                  names so a CPU profile can be read
#   --webgpu       add bevy/webgpu, which replaces WebGL2 with WebGPU in the build
#   --patch FILE   build from a copy of the tree with FILE applied (`patch -p1`),
#                  under target/web-probe/tree/<name>; the repository is untouched
#   --content      run the content step again even if target/web-probe/assets exists
#
# The content step writes target/web-probe/assets once, timed, from the tree as
# it is, and every build links it as its own `assets`. Its timing and sizes go
# to target/web-probe/content.txt; the module's sizes to www/<name>/sizes.txt.
#
# Nothing is written into the repository. Bound the machine from outside, for
# example `CARGO_BUILD_JOBS=6 BINARYEN_CORES=6 taskset -c 0-5 build.sh names`:
# cargo, trunk and wasm-opt inherit both the variables and the CPU set.
set -euo pipefail
export LC_ALL=C
# Trunk asks crates.io for a newer release on every build unless told not to.
export TRUNK_SKIP_VERSION_CHECK=true

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
name="${1:?usage: build.sh <name> [--stock] [--webgpu] [--patch FILE] [--content]}"
shift
stock=0
webgpu=0
content=0
patch=""
while [ $# -gt 0 ]; do
    case "$1" in
        --stock) stock=1 ;;
        --webgpu) webgpu=1 ;;
        --content) content=1 ;;
        --patch) shift; patch="$(realpath "${1:?--patch wants a file}")" ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

jobs="${CARGO_BUILD_JOBS:-4}"
export CARGO_BUILD_JOBS="$jobs"
export BINARYEN_CORES="${BINARYEN_CORES:-$jobs}"
work="$root/target/web-probe"
www="$work/www/$name"
assets="$work/assets"
mkdir -p "$work/www"

step() { printf '\n== %s\n' "$*"; }

if [ "$content" = 1 ] || [ ! -f "$assets/formats.ron" ]; then
    step "content step into $assets"
    cargo build -j "$jobs" --release -p ashlar-web --features content --example content
    rm -rf "$assets"
    start=$(date +%s.%N)
    /usr/bin/time -v -o "$work/content.time" \
        "$root/target/release/examples/content" "$assets" --no-cache 2>&1 | tee "$work/content.log"
    end=$(date +%s.%N)
    {
        printf 'content step wall seconds: %.1f\n' "$(echo "$end - $start" | bc)"
        grep -E 'Maximum resident|User time|System time|Percent of CPU' "$work/content.time"
        printf 'assets on disk (du -sb): %s\n' "$(du -sb "$assets" | cut -f1)"
        printf 'assets file bytes, by directory:\n'
        for dir in buildings materials materials-bc materials-astc gallery gallery-bc gallery-astc; do
            [ -d "$assets/$dir" ] || continue
            raw=$(find "$assets/$dir" -type f -printf '%s\n' | awk '{s+=$1} END {print s+0}')
            gz=$(find "$assets/$dir" -type f -print0 | xargs -0 -n1 sh -c 'gzip -9 -c "$0" | wc -c' | awk '{s+=$1} END {print s+0}')
            printf '  %-12s raw %12s  gzip-9 per file %12s\n' "$dir" "$raw" "$gz"
        done
    } > "$work/content.txt"
    cat "$work/content.txt"
fi

source="$root"
if [ -n "$patch" ]; then
    source="$work/tree/$name"
    step "patched copy of the tree into $source"
    mkdir -p "$source"
    rsync -a --delete --exclude /target --exclude /.git --exclude node_modules "$root/" "$source/"
    (cd "$source" && patch -p1 < "$patch")
    # The copy compiles into the repository's target directory, so the
    # dependencies it shares with the tree are not built twice.
    export CARGO_TARGET_DIR="$root/target"
fi

step "app into $www"
# Trunk is run from examples/web so that cargo reads the `web-release` profile
# from examples/web/.cargo/config.toml; the page it builds is a copy of the
# demo's index.html with the link to the app rewritten here.
build="$work/build/$name"
rm -rf "$build" "$www"
mkdir -p "$build"
params=""
[ "$stock" = 1 ] || params=' data-wasm-opt-params="--debuginfo"'
features=""
[ "$webgpu" = 1 ] && features=' data-cargo-features="bevy/webgpu"'
# Trunk resolves `href` against the page's own directory.
manifest="$(realpath --relative-to="$build" "$source/examples/web/Cargo.toml")"
link="<link data-trunk rel=\"rust\" href=\"$manifest\" data-bin=\"ashlar-web\" data-cargo-profile=\"web-release\" data-wasm-opt=\"z\"$params$features />"
grep -q 'data-trunk rel="rust"' "$source/examples/web/index.html"
awk -v link="$link" '/data-trunk rel="rust"/ { print "    " link; next } { print }' \
    "$source/examples/web/index.html" > "$build/index.html"
if [ -n "${NO_COLOR:-}" ]; then
    export NO_COLOR=true
fi
start=$(date +%s.%N)
(cd "$source/examples/web" && CFLAGS="" CXXFLAGS="" trunk build --release --dist "$www" "$build/index.html")
end=$(date +%s.%N)
ln -sfn "$assets" "$www/assets"

wasm=$(ls "$www"/*.wasm)
{
    printf 'build: %s (stock=%s webgpu=%s patch=%s)\n' "$name" "$stock" "$webgpu" "${patch:-none}"
    printf 'trunk wall seconds: %.1f\n' "$(echo "$end - $start" | bc)"
    printf 'wasm raw bytes: %s\n' "$(wc -c < "$wasm")"
    printf 'wasm gzip-9 bytes: %s\n' "$(gzip -9 -c "$wasm" | wc -c)"
    if command -v brotli >/dev/null; then
        printf 'wasm brotli bytes: %s\n' "$(brotli -c -q 11 "$wasm" | wc -c)"
    fi
    for js in "$www"/*.js; do
        printf 'js %s raw %s gzip-9 %s\n' "$(basename "$js")" "$(wc -c < "$js")" "$(gzip -9 -c "$js" | wc -c)"
    done
} > "$www/sizes.txt"
cat "$www/sizes.txt"
step "done: node tools/web-probe/probe.mjs --build $name serves and measures it"
