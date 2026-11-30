#!/usr/bin/env bash
# Build the project site into target/site. `just site` runs this, and so does
# the GitHub Pages workflow, so the two cannot drift apart.
#
#   target/site/index.html    the landing page (examples/web/site/index.html)
#   target/site/demo/         the template game: trunk's build and the places it walks
#   target/site/demo/gallery/ the gallery: single scenes and the material library
#   target/site/book/         the manual, from mdBook
#   target/site/api/          rustdoc for the published crates
#
# Nothing here writes a file git tracks. The gallery's content step stages its
# files under target/web/assets and trunk builds it into target/web/dist. The
# game's content step writes under examples/integration-game/assets, which git
# ignores, and trunk builds it into target/slice/dist. All of it is copied
# into place. CARGO_BUILD_JOBS bounds every cargo invocation; it defaults to
# four.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$root"

jobs="${CARGO_BUILD_JOBS:-4}"
stage="$root/target/web"
site="$root/target/site"

step() { printf '\n== %s\n' "$*"; }

# The places the game is cooked and compiled with; game.sh reads the same
# file.
# shellcheck source=places.sh
source "$root/examples/web/site/places.sh"

step "game: the template game's places ($places) and its build, into $root/target/slice/dist"
# The people's maps at half the side: a visitor downloads every one, and at
# the distances the game shows people the two sizes cannot be told apart.
ASHLAR_PLACES="$places" ASHLAR_PEOPLE_MAPS=half CARGO_BUILD_JOBS="$jobs" "$root/examples/web/site/game.sh"

step "content: the gallery's scenes and materials, into $stage/assets"
# A deploy bakes and cooks everything again rather than replaying a cache,
# on as many threads as cargo builds on.
# It writes three copies of the maps: raw for any GPU, BC for desktop GPUs and
# ASTC for phones, whose encoder is C++ the build compiles with the system's
# compiler. The app picks one by what the browser's GPU samples.
cargo build -j "$jobs" --release -p ashlar-web --features content --example content
rm -rf "$stage/assets"
"$root/target/release/examples/content" "$stage/assets" --threads "$jobs" --no-cache
for copy in raw bc astc; do
    grep -q "encoding: \"$copy\"" "$stage/assets/formats.ron" \
        || { echo "the content step wrote no $copy copy of the maps" >&2; exit 1; }
done

step "app: the gallery compiled to WebAssembly by trunk, into $stage/dist"
CARGO_BUILD_JOBS="$jobs" "$root/examples/web/site/app.sh"

rm -rf "$site"
mkdir -p "$site"

step "manual"
# The manual's mdBook lives in docs/. A tree without one yet still builds a
# site, with a page in the manual's place saying so, so the demo can be
# deployed before the book exists.
book=""
for candidate in docs docs/book; do
    if [ -f "$candidate/book.toml" ]; then
        book="$candidate"
        break
    fi
done
if [ -n "$book" ]; then
    mdbook build "$book" --dest-dir "$site/book"
else
    echo "no book.toml under docs/ or docs/book/; the manual is a placeholder" >&2
    mkdir -p "$site/book"
    cat > "$site/book/index.html" <<'HTML'
<!doctype html><meta charset="utf-8"><title>ashlar manual</title>
<p>The manual is not built yet. Read the guides in the
<a href="https://github.com/JedimEmO/ashlar/tree/main/docs/guide">repository</a>.</p>
HTML
fi

step "API docs"
# The published crates, each with the features docs.rs documents it with.
# `--no-deps` keeps Bevy's own documentation out of a site about ashlar.
# rustdoc adds to target/doc and never takes away, so a tree that has
# documented its examples and tools at some time would ship those too: 60 MB
# of the template game, the showcase and the probes on a workstation. The
# directory is emptied first, and the site has the crates named here alone.
rm -rf "$root/target/doc"
cargo doc -j "$jobs" --no-deps \
    -p ashlar -p ashlar-surface -p ashlar-manifold -p ashlar-material \
    -p ashlar-organic -p ashlar-terrain -p ashlar-world -p ashlar-impostor \
    -p ashlar-content -p ashlar-strands -p ashlar-bevy \
    --features ashlar-bevy/gpu-bake,ashlar-bevy/shader,ashlar-bevy/strand-scatter,ashlar-material/zstd
mkdir -p "$site/api"
cp -r "$root/target/doc/." "$site/api/"

step "demo, gallery and landing page"
# The game at demo/. Trunk copied the whole asset root beside the module, and
# a developer's root also holds places this site does not offer and whatever
# an earlier cook left, so the page and the module are copied and then each
# place's own files: the settlement's are at the root, and any other place's
# are under a directory of its name.
#
# Only the block-compressed copy of the maps goes up. A desktop GPU loads
# that one and never asks for the raw one, which is as large again, and the
# site has to stay under GitHub Pages' gigabyte. So a place is its world, its
# `materials-bc`, its `people-bc`, and the one file the game reads from
# `people` whichever copy it draws: the village. The page's check is told, so
# an adapter that cannot sample BC gets a message and not a missing file.
game="$root/target/slice/dist"
mkdir -p "$site/demo/assets"
find "$game" -maxdepth 1 -type f -exec cp {} "$site/demo/" \;
place_files() {
    local from="$1" to="$2" part
    mkdir -p "$to/people"
    for part in world materials-bc people-bc scenes buildings; do
        if [ -d "$from/$part" ]; then
            cp -r "$from/$part" "$to/$part"
        fi
    done
    find "$from/people" -maxdepth 1 -name '*.village.ron' -exec cp {} "$to/people/" \;
    for part in world materials-bc people-bc; do
        [ -d "$to/$part" ] || { echo "$from has no $part; was the place cooked with --features bc and the body pack?" >&2; exit 1; }
    done
}
for place in ${places//,/ }; do
    if [ "$place" = settlement ]; then
        place_files "$game/assets" "$site/demo/assets"
    else
        place_files "$game/assets/$place" "$site/demo/assets/$place"
    fi
done
sed -i 's/<meta name="ashlar-webgpu" content="full" \/>/<meta name="ashlar-webgpu" content="full bc" \/>/' "$site/demo/index.html"
grep -q 'name="ashlar-webgpu" content="full bc"' "$site/demo/index.html" \
    || { echo "the game's page has no ashlar-webgpu meta to add bc to" >&2; exit 1; }
[ -f "$site/demo/index.html" ] || { echo "trunk wrote no page for the game" >&2; exit 1; }
# The gallery under it.
mkdir -p "$site/demo/gallery"
cp -r "$stage/dist/." "$site/demo/gallery/"
cp -r "$stage/assets" "$site/demo/gallery/assets"
cp "$root/examples/web/site/index.html" "$site/index.html"
# GitHub Pages runs Jekyll over an upload unless told not to, and Jekyll
# drops every path starting with an underscore — rustdoc has some.
touch "$site/.nojekyll"

step "done"
du -sh "$site"/* "$site/demo/gallery" | sed 's/^/  /'
echo "  serve it with: just serve"
