# ashlar developer commands. `just --list` shows this.

[doc('The same as `just check`.')]
default: check

# Type-check every member, including tests, examples and benches.
check:
    cargo check --workspace --all-targets

# Run the whole test suite, and the content step's block-compressed and ASTC
# copies, which no workspace member turns on.
[doc("The whole test suite, and the content step's BC and ASTC copies.")]
test: && test-features
    cargo test --workspace

# The test runs `test` makes after the workspace's: the content step with
# `bc` and with `astc`, the material crate's ASTC test, the people's cook
# with `bc` and the studio's preview spawn. The gate runs them as a step of
# their own.
[doc("The content step's BC and ASTC copies, the material crate's ASTC test, the people's BC copy and preview.")]
test-features:
    cargo test -p ashlar-content --features bc
    cargo test -p ashlar-content --features astc
    cargo test -p ashlar-material --features astc,zstd --test astc
    cargo test -p ashlar-people-bake --features bc
    cargo test -p ashlar-people-bevy --features preview --lib

# Clippy with the workspace lint set, warnings fatal, and the web demo's
# content step, which only its `content` feature builds.
[doc("Clippy with warnings fatal, and the web demo's content step.")]
lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p ashlar-web --features content --all-targets -- -D warnings

[doc('Format the workspace.')]
fmt:
    cargo fmt --all

[doc('Check formatting without changing anything.')]
fmt-check:
    cargo fmt --all -- --check

# Rustdoc for the workspace, with broken intra-doc links fatal.
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# Licences, advisories, banned crates and sources. Needs `cargo install
# cargo-deny`. Part of `ci` so an advisory shows up on the branch that
# introduced it rather than months later.
[doc('Licences, advisories, banned crates and sources (needs cargo-deny).')]
deny:
    cargo deny check

# The configurations a game compiles, one at a time: the workspace build unifies
# every feature, so without this nothing checks that the game path builds and
# documents without the tool features. `ashlar-bevy` with no features is the
# game path, impostor drawing included; `strands` is the one game feature;
# `ashlar-material` without `zstd` is a crate that bakes in memory;
# `integration-game` is the template; `ashlar-impostor` bakes in memory
# without `zstd` and writes supercompressed files with it. Tool
# configurations ride along because nothing else builds them: `ashlar-content`
# with `bc` and with `astc` (each alone, so neither leans on the other), and
# the web demo's content step.
[doc('Check and document each configuration a game compiles, one at a time.')]
configs:
    cargo check -p ashlar --all-targets
    cargo check -p ashlar-surface --all-targets
    cargo check -p ashlar-strands --all-targets
    cargo check -p ashlar-organic --all-targets
    cargo check -p ashlar-terrain --all-targets
    cargo check -p ashlar-world --all-targets
    cargo check -p ashlar-bevy --all-targets
    cargo check -p ashlar-bevy --features strands --all-targets
    cargo check -p ashlar-bevy --features scatter --all-targets
    cargo check -p ashlar-bevy --features water --all-targets
    cargo check -p ashlar-material --all-targets
    cargo check -p ashlar-content --all-targets
    cargo check -p ashlar-content --features bc --all-targets
    cargo check -p ashlar-content --features astc --all-targets
    cargo check -p ashlar-material --features astc --all-targets
    cargo check -p ashlar-web --features content --all-targets
    cargo check -p integration-game --all-targets
    cargo check -p integration-content --features bc --all-targets
    cargo check -p integration-content --features astc --all-targets
    cargo check -p ashlar-impostor --all-targets
    cargo check -p ashlar-impostor --features zstd --all-targets
    cargo check -p ashlar-cloth --all-targets
    cargo check -p ashlar-things --all-targets
    cargo check -p ashlar-people --all-targets
    cargo check -p ashlar-people-anim --all-targets
    cargo check -p ashlar-people-skin --all-targets
    cargo check -p ashlar-people-wardrobe --all-targets
    cargo check -p ashlar-people-cast --all-targets
    cargo check -p ashlar-people-gltf --all-targets
    cargo check -p ashlar-people-bake --all-targets
    cargo check -p ashlar-people-bake --features bc --all-targets
    cargo check -p ashlar-people-bevy --all-targets
    cargo check -p ashlar-people-bevy --features preview --all-targets
    cargo check -p ashlar-people-nav --all-targets
    cargo check -p ashlar-people-life --all-targets
    cargo check -p ashlar-people-life-bevy --all-targets
    cargo check -p ashlar-people-scene --all-targets
    cargo check -p ashlar-people-scene-bevy --all-targets
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-surface
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-strands
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-organic
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-terrain
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-world
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-bevy
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-bevy --features strands
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-material
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-content
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-impostor
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-cloth
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-things
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-anim
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-skin
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-wardrobe
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-cast
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-gltf
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-bake
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-bevy
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-bevy --features preview
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-nav
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-life
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-life-bevy
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-scene
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p ashlar-people-scene-bevy

# What CI runs.
ci: fmt-check lint test webgpu configs doc deny

# The gate a sprint ends on: every step below in turn, each one's output in
# target/gate/<name>/<step>.log and its exit code and seconds in
# target/gate/<name>/summary.log. Every step runs even after one fails, and
# the gate fails if any did. More than `ci`: clippy with every feature, the
# two wasm32 checks, the GPU draw and conformance tests, and the budgets
# (proposed from a fresh run, which rewrites tools/web-probe/budgets.ron, then
# checked). CARGO_BUILD_JOBS is 12 unless it is set, and every step runs on
# cores 0 to 11 where `taskset` exists: this machine's CPU faults under full
# load.
#
# `just gate <name> --since <rev>` skips the steps whose inputs did not
# change since <rev>: what `git diff --name-only <rev>` and the untracked
# files list. The rule is coarse, and it runs a step when in doubt:
#
# - anything under crates/, or Cargo.toml, Cargo.lock, the justfile,
#   deny.toml, rustfmt.toml, rust-toolchain.toml, .cargo/ or .github/: every
#   step;
# - otherwise anything that is not documentation (examples/, tools/, a
#   script): every step but `gpu`, the library's GPU draw and bake tests,
#   which nothing outside crates/ feeds;
# - only documentation (`*.md`, docs/, LICENSE-*): `fmt`, `doc` and
#   `words`, the check for the retired GL path's name, since prose is what
#   brings it back;
# - nothing: no step.
#
# Untracked files count as changes, so a stray script in the tree makes every
# step run; add it to .git/info/exclude to keep the docs tier. Without
# `--since` every step runs.
[doc('The sprint gate, every step logged into target/gate/<name>/: `just gate [name] [--since <rev>]`.')]
gate *args:
    #!/usr/bin/env bash
    set -uo pipefail
    name=gate since=""
    set -- {{args}}
    while [ $# -gt 0 ]; do
      case "$1" in
        --since) since="${2:?gate: --since takes a revision}"; shift 2 ;;
        -*) echo "gate: no flag $1 (--since <rev>)" >&2; exit 2 ;;
        *) name="$1"; shift ;;
      esac
    done
    out="target/gate/$name"
    mkdir -p "$out"
    : > "$out/summary.log"
    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}"
    pin=()
    if command -v taskset > /dev/null; then pin=(taskset -c 0-11); fi
    steps=(fmt clippy clippy-all test test-features configs doc deny wasm wasm-game words webgpu gpu budgets-propose budgets)
    run=" ${steps[*]} "
    if [ -n "$since" ]; then
      if ! git rev-parse --verify --quiet "$since^{commit}" > /dev/null; then
        echo "gate: no revision $since" >&2; exit 2
      fi
      tier=none
      while IFS= read -r path; do
        [ -z "$path" ] && continue
        case "$path" in
          crates/*|Cargo.toml|Cargo.lock|justfile|deny.toml|rustfmt.toml|rust-toolchain.toml|.cargo/*|.github/*) tier=all; break ;;
          *.md|docs/*|LICENSE-*) if [ "$tier" = none ]; then tier=docs; fi ;;
          *) tier=examples ;;
        esac
      done < <({ git diff --name-only "$since" --; git ls-files --others --exclude-standard; } | sort -u)
      case "$tier" in
        none) run=" " ;;
        docs) run=" fmt doc words " ;;
        examples) run="${run/ gpu / }" ;;
      esac
      echo "since $since: $tier changed" >> "$out/summary.log"
    fi
    step() {
      local step="$1"; shift
      if [[ "$run" != *" $step "* ]]; then
        echo "$step skipped" >> "$out/summary.log"
        return
      fi
      local started=$SECONDS
      "${pin[@]}" "$@" > "$out/$step.log" 2>&1
      local code=$?
      echo "$step exit $code in $(( SECONDS - started ))s" >> "$out/summary.log"
      if [ "$code" -ne 0 ]; then failed+=("$step"); fi
    }
    failed=()
    step fmt cargo fmt --all -- --check
    step clippy cargo clippy --workspace --all-targets -- -D warnings
    step clippy-all cargo clippy --workspace --all-targets --all-features -- -D warnings
    step test cargo test --workspace --no-fail-fast -- --test-threads=8
    step test-features just test-features
    step configs just configs
    step doc just doc
    step deny cargo deny check
    step wasm cargo check -p ashlar-web --target wasm32-unknown-unknown
    step wasm-game cargo check -p integration-game --target wasm32-unknown-unknown
    step words just words
    step webgpu just webgpu
    step gpu cargo test -p ashlar-bevy --features gpu-bake,shader,strands --no-fail-fast --test draw --test conformance -- --include-ignored --test-threads 1
    step budgets-propose just budgets-propose
    step budgets target/release/budgets check target/budgets/assets --showcase target/budgets/showcase/buildings --content target/release/examples/content --chunks target/budgets/slice/chunks.ron --chunks target/budgets/station/chunks.ron --chunks target/budgets/metropolis/chunks.ron
    if [ ${#failed[@]} -gt 0 ]; then
      echo "failed: ${failed[*]}" >> "$out/summary.log"
    else
      echo "passed" >> "$out/summary.log"
    fi
    cat "$out/summary.log"
    [ ${#failed[@]} -eq 0 ]

# GPU-only checks, outside `ci`: compare emitted WGSL against the CPU
# interpreter for every primitive IR op, the shipped graphs with live
# parameters, and the bit-exact lattice hash. Bake comparisons also check
# every map and mip, and verify byte-exact CPU fallback for graphs exceeding
# the binding budget. Run after changes to either interpreter or emitter.
# `--nocapture` prints the worst difference per case.
#
# The non-ignored tests in this target run in CI: operation coverage, binding
# fallbacks and other invariants that need no adapter.
#
# Each GPU case opens an adapter. Run serially to avoid driver crashes during
# concurrent adapter initialization and to bound device memory use.
# The named features are required by the test target.
[doc('GPU: hold the WGSL backend to the CPU interpreter, texel for texel.')]
conformance *args:
    cargo test -p ashlar-bevy --features gpu-bake,shader --test conformance -- --ignored --nocapture --test-threads 1 {{args}}

# GPU-only render checks: draw fixed studios offscreen and assert on pixels.
# This catches missing vertex attributes, texture-loading failures and shader
# assembly problems that compute conformance alone cannot see.
#
# Three configurations: the default baked-files game path, compiled materials
# with `shader`, and baked lawns with only the `strands` game feature. Testing
# them separately keeps tool features from masking a broken game build.
# Cases run serially for the adapter-initialization reason above. The framing
# test needs no GPU and runs in normal CI. Two of the default build's cases,
# `..._held_to_the_browser_floor`, open this machine's adapter held to
# `ashlar_bevy::browser::BROWSER_LIMITS` and the features a browser can report.
#
# Then the air's studios: the particle simulation read back against its CPU
# mirror, motes in a beam, a window's beam in haze, a lamp's haze kept behind
# its wall, soft particles against a wall, and the particles on a device held
# to the browser floor. `ASHLAR_AIR_DUMP=<dir>` writes each capture as a PNG.
# Then the lens's: a door swinging under the temporal resolve, a mote drawn
# after it, the sun's penumbra across a cascade bound, and a closed room the
# sun does not get into.
[doc('GPU: render fixed studios offscreen and assert on the pixels.')]
draw *args:
    cargo test -p ashlar-bevy --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features shader --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --test air -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --test temporal -- --ignored --nocapture --test-threads 1 {{args}}

# The browser floor: every ashlar pipeline on wgpu's noop device, held to
# `ashlar_bevy::browser::BROWSER_LIMITS` and `FLOOR_FEATURES`, the handheld
# frame to `HANDHELD_LIMITS` and `HANDHELD_FEATURES`, and each ashlar shader
# stage written as the WGSL that wgpu's WebGPU backend sends a browser, plain
# and with the strand wind shaders. The noop device validates every layout,
# module and pipeline and runs nothing, so this needs no GPU and CI runs it.
# Then `words`.
[doc('Every ashlar pipeline held to the browser floor and written as WGSL, on a noop device: no GPU needed.')]
webgpu *args: && words
    cargo test -p ashlar-bevy --test webgpu_limits -- --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands --test webgpu_limits -- --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands,scatter,water --test webgpu_limits -- --test-threads 1 {{args}}
    cargo test -p ashlar-people-bevy --test webgpu_limits -- --test-threads 1 {{args}}

# No mention of the old GL path is left outside the changelog, the roadmap's
# stage records and the decision records, tracked or untracked. `git grep`
# exits 1 when nothing matches, 0 on a match and 128 when it cannot search;
# only 1 passes. `webgpu` ends on it, and the gate runs it as a step of its
# own, the one a change to the documentation alone still gets.
[doc("No mention of the retired GL path outside the changelog, the roadmap and the decision records.")]
words:
    git grep --untracked -n -i 'web[g]l' -- ':!CHANGELOG.md' ':!ROADMAP.md' ':!docs/adr/00[0-9][0-9]-*'; test $? -eq 1

# The browser builds in headless Chrome on this machine's GPU: every ashlar
# shader stage compiled by the browser's own compiler, the scatter and water
# stages, Bevy's haze and the particle compute shader among them, then the template game with its haze
# and particles drawn, and three demo scenes, the timber cottage's smoke on
# both tiers. It needs `npm install` in tools/web-probe once,
# and `just slice-web` and `just site` first. Minutes of CPU and the GPU, so
# neither CI nor the gate runs it.
[doc('Headless Chrome on the GPU: every ashlar shader compiled by the browser, then the slice and the demo drawn.')]
browser-check:
    ASHLAR_WGSL_DUMP=target/webgpu/wgsl cargo test -p ashlar-bevy --features strands,scatter,water --test webgpu_limits -- --test-threads 1 every_ashlar_pipeline_validates_and_writes_wgsl
    node tools/web-probe/shaders.mjs target/webgpu/wgsl
    node tools/web-probe/smoke.mjs --app slice --dist target/slice/dist --angle vulkan
    node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets --angle vulkan --scenes stone-bridge,interior:phone,timber-cottage,timber-cottage:phone

# The scenes the web demo does not carry whose budgets `just budgets` also
# holds: the villa, the world scenes and the two rooms of things. budgets.rs
# lists the same eight.
budget_world := "villa metropolis-large river-hamlet river-kingdom grove alpine things-village things-scifi"

# Ceilings on what the web demo and the world scenes ship, from
# tools/web-probe/budgets.ron: per scene and level the pieces, batches,
# materials, meshes and triangles; the cooked file and the maps it binds; the
# gallery's maps, everything the content step wrote, and its time; and what the
# worst near and far chunk of each of the template's places spawn. It runs the
# content step cold into target/budgets/assets, `scene-stats` for the world
# scenes into target/budgets/showcase, and `slice-stats` for the settlement
# into target/budgets/slice and for the station into target/budgets/station,
# and fails with a table of what is over.
# `just budgets --wasm target/web/dist` also holds the module trunk built;
# `--all` prints every figure. Threads default to three.
[doc('Run the web content step, the world scenes and the slice and hold them to tools/web-probe/budgets.ron.')]
budgets *args: _budgets-measure
    target/release/budgets check target/budgets/assets --showcase target/budgets/showcase/buildings --content target/release/examples/content --chunks target/budgets/slice/chunks.ron --chunks target/budgets/station/chunks.ron --chunks target/budgets/metropolis/chunks.ron {{args}}

# Rewrite tools/web-probe/budgets.ron from a fresh run, when a change is meant
# to cost more; the commit says why. A ceiling the run passed, or one more
# than the margin (10 %, the time 100 %) above it, becomes the measurement
# plus the margin, and the rest are kept. `--rebase` rewrites every ceiling.
[doc('Rewrite tools/web-probe/budgets.ron from a fresh run plus a margin.')]
budgets-propose *args: _budgets-measure
    target/release/budgets propose target/budgets/assets --showcase target/budgets/showcase/buildings --content target/release/examples/content --chunks target/budgets/slice/chunks.ron --chunks target/budgets/station/chunks.ron --chunks target/budgets/metropolis/chunks.ron --write {{args}}

_budgets-measure:
    cargo build --release -p ashlar-web --features content --example content
    cargo build --release -p ashlar-web-probe --bin budgets --bin scene-stats --bin slice-stats
    target/release/scene-stats target/budgets/showcase {{budget_world}} > /dev/null
    target/release/slice-stats target/budgets/slice > /dev/null
    target/release/slice-stats --place station target/budgets/station > /dev/null
    target/release/slice-stats --place metropolis target/budgets/metropolis > /dev/null

# The frame-time spikes of walking the template's two places, natively, on
# this machine's GPU: `world-frames` walks the camera from the settlement's
# spawn to the keep gate at a run three times, and from the station's collar
# through the airlock, its doors forced open, to the bridge three times, into
# target/budgets/native.jsonl (each place's first run cooks it again, in
# seconds from the template's cache), and `budgets` holds each one's median
# worst hitch and 95th-percentile frame to the `native` section of
# budgets.ron. Milliseconds on one workstation, so CI never runs it and holds
# the chunk-spawn counts instead.
[doc('Walk the settlement and the station natively three times each and hold their frame-time spikes to budgets.ron.')]
spikes *args:
    cargo build --release -p ashlar-web-probe --bin world-frames --bin budgets
    rm -f target/budgets/native.jsonl
    target/release/world-frames --scene integration-settlement --recook --segments walk --label spikes-1 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-settlement --segments walk --label spikes-2 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-settlement --segments walk --label spikes-3 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-station --recook --segments walk --label spikes-1 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-station --segments walk --label spikes-2 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-station --segments walk --label spikes-3 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/budgets check --only native --native target/budgets/native.jsonl --all

# Every reference family of things, close, in the preview's studio: four
# turns, a raking light, twelve seeds, its states and its levels, with an
# `index.html` over them and `manifest.tsv` with each family's triangles.
# `just things-gallery --things-only village-bed-turn,book` takes only the
# stills whose file name holds one of those pieces, and writes no index.
[doc('Every reference family of things in the studio, into target/things-gallery.')]
things-gallery *args:
    cargo run --release -p ashlar-preview -- --things target/things-gallery {{args}}

# The template game in a window over a fresh content step: the settlement,
# streamed, walked on foot. It draws the frame the browser build draws;
# `just slice --handheld` the phone quality. The first run cooks cold, about a
# minute and a half on three threads; later runs read the cache.
[doc('The content step, then the template game in a window: `just slice --handheld`.')]
slice *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- {{args}}

# The template game's stills, headless, after the content step, into
# target/slice/<preset>. The first argument, if it is not a flag, picks the
# preset; the rest go to the game, and a `--shots` or `--looks` given there
# wins over the preset's.
#
# - `tour`, the default: every tour still in `soft`.
# - `looks`: every still in plain, soft and heavy, as `<still>@<look>.png`,
#   with the three side by side in `<still>.compare.png`.
# - `air`: the sun's beam and the motes in it, a hearth and a candle by
#   night, and the chimneys by day and in a storm, in each look. Each is
#   taken after six settled seconds of particles, so a still with no tree in
#   its window is the same on every run.
# - `lens`: the table up close and the street through a window for depth of
#   field, a bright window and a dark doorway for the metering, a half storm,
#   three lit rooms by night, the sunlit room, a lamp by night, the far
#   view's corners for the fringe, and the fires and the night for the
#   bloom, in each look.
#
# `just slice-tour looks --shots stone-kitchen,green` takes two stills in
# each look.
[doc("The template game's stills after the content step: `just slice-tour [tour|looks|air|lens] [--shots a,b]`.")]
slice-tour *args:
    #!/usr/bin/env bash
    set -euo pipefail
    set -- {{args}}
    preset=tour
    if [ $# -gt 0 ] && [[ "$1" != -* ]]; then preset="$1"; shift; fi
    looks=(--looks plain,soft,heavy)
    case "$preset" in
      tour) extra=() ;;
      looks) extra=("${looks[@]}") ;;
      air) extra=(--shots beam,motes,hearth-fire,candle,chimney,chimney-storm "${looks[@]}") ;;
      lens) extra=(--shots focus-near,focus-far,exposure-window,exposure-doorway,overcast,rooms-together-night,beam,sun-patch,stone-kitchen-night,far-view,hearth-night,night,green,storm "${looks[@]}") ;;
      *) echo "slice-tour: no preset '$preset' (tour, looks, air, lens)" >&2; exit 2 ;;
    esac
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --tour "target/slice/$preset" "${extra[@]}" "$@"

# A few stills after a change, each beside its accepted one: the loop for
# looking at a room while dressing it. `just look stone-kitchen,hearth`
# builds the content step and the game, cooks again only the houses the
# shots stand in when every shot stands in one (`integration-content
# --only`, the same bytes the whole step writes), and the whole step
# otherwise, takes the shots into target/slice/look, and writes
# `<shot>.before-after.png` there against target/slice/accepted
# (`just stills-accept`). Further arguments go to the game: `--look soft`.
# The accepted stills are the tour's, in `soft`, so a shot in another look
# sits beside a still in soft. The yard round a house is not cooked again
# with it; `just slice-tour` cooks everything. It prints where the time went.
[doc('A few stills after a change, each beside its accepted one: `just look stone-kitchen,hearth`.')]
look shots *args:
    #!/usr/bin/env bash
    set -euo pipefail
    clock() { echo $(( $(date +%s%N) / 1000000 )); }
    since() { local d=$(( $(clock) - $1 )); printf '%d.%d' $(( d / 1000 )) $(( d % 1000 / 100 )); }
    for argument in {{args}}; do
      if [ "$argument" = --looks ]; then
        echo "look: no --looks; the stills would be named <shot>@<look>.png and none would be compared (--look picks one)" >&2
        exit 2
      fi
    done
    t0=$(clock)
    cargo build --release -p integration-content -p integration-game
    built=$(since "$t0"); t1=$(clock)
    points=$(target/release/integration-game --where "{{shots}}")
    at=()
    while read -r point; do
      if [ -n "$point" ]; then at+=(--at "$point"); fi
    done <<< "$points"
    target/release/integration-content "${at[@]}"
    cooked=$(since "$t1"); t2=$(clock)
    rm -rf target/slice/look
    target/release/integration-game --tour target/slice/look --shots "{{shots}}" {{args}}
    shot=$(since "$t2"); t3=$(clock)
    target/release/integration-game --diff target/slice/accepted target/slice/look --shots "{{shots}}" --pairs --sheet target/slice/look.diff.png
    echo "look: build ${built} s, content ${cooked} s, stills ${shot} s, sheets $(since "$t3") s, in all $(since "$t0") s"

# Accept the stills in `from` (target/slice/tour) as the ones `just
# stills-diff` and `just look` compare against: copied into
# target/slice/accepted, which is under target/ and never in git. The set
# there is replaced, not added to.
[doc('Accept the tour in target/slice/tour as the stills later runs are compared with.')]
stills-accept from="target/slice/tour":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -d "{{from}}" ]; then echo "no stills in {{from}}; \`just slice-tour\` takes them" >&2; exit 1; fi
    rm -rf target/slice/accepted
    mkdir -p target/slice/accepted
    find "{{from}}" -maxdepth 1 -name '*.png' ! -name '*.compare.png' ! -name '*.before-after.png' -exec cp {} target/slice/accepted/ \;
    echo "accepted $(find target/slice/accepted -name '*.png' | wc -l) stills from {{from}} into target/slice/accepted"

# The tour again, into a fresh target/slice/tour, against the accepted
# stills: the ones that changed past `capture::REPEAT_CEILING`, the measure
# `just lens-repeat` holds two runs to, most changed first, the missing and
# the new ones, and target/slice/tour.diff.png with the most changed
# accepted beside new, half size. `--top N` takes N into the sheet (8). A
# report, not a gate: it fails only when a still fails to render.
[doc('Take the tour and list the stills that changed against the accepted ones, with a contact sheet.')]
stills-diff *args:
    #!/usr/bin/env bash
    set -uo pipefail
    cargo run --release -p integration-content || exit $?
    rm -rf target/slice/tour
    status=0
    cargo run --release -p integration-game -- --tour target/slice/tour || status=$?
    cargo run --release -p integration-game -- --diff target/slice/accepted target/slice/tour {{args}}
    if [ "$status" -ne 0 ]; then echo "stills-diff: the tour failed (exit $status); the stills after the one that failed were not taken" >&2; fi
    exit "$status"

# The station in a window over a fresh content step: the template game's
# second place, the one `--place station` picks in both steps. The content
# step writes it under assets/station and leaves the settlement alone.
[doc('The content step for the station, then the template game walking it: `just station --handheld`.')]
station *args:
    cargo run --release -p integration-content -- --place station
    cargo run --release -p integration-game -- --place station {{args}}

# The station's stills, headless, after its content step, into
# target/slice/station/<preset>, as `slice-tour` takes the settlement's.
# `tour`, the default, takes every station still in `soft`; `looks` takes
# each in plain, soft and heavy, with the three side by side in
# `<still>.compare.png`. A shot that stands in a section not built yet
# never lands, so name the built ones with `--shots`:
# `just station-tour looks --shots station-corridor,station-cabin`.
[doc("The station's stills after its content step: `just station-tour [tour|looks] [--shots a,b]`.")]
station-tour *args:
    #!/usr/bin/env bash
    set -euo pipefail
    set -- {{args}}
    preset=tour
    if [ $# -gt 0 ] && [[ "$1" != -* ]]; then preset="$1"; shift; fi
    case "$preset" in
      tour) extra=() ;;
      looks) extra=(--looks plain,soft,heavy) ;;
      *) echo "station-tour: no preset '$preset' (tour, looks)" >&2; exit 2 ;;
    esac
    cargo run --release -p integration-content -- --place station
    cargo run --release -p integration-game -- --place station --tour "target/slice/station/$preset" "${extra[@]}" "$@"

# A few station stills after a change, each beside its accepted one in
# target/slice/station/accepted (`just station-accept`), as `look` does for
# the settlement: into target/slice/station/look, with
# `<shot>.before-after.png` there and the most changed in
# target/slice/station/look.diff.png. The station is cooked whole; its cache
# makes a run after a small change short.
[doc('A few station stills after a change, each beside its accepted one: `just station-look station-cabin`.')]
station-look shots *args:
    #!/usr/bin/env bash
    set -euo pipefail
    clock() { echo $(( $(date +%s%N) / 1000000 )); }
    since() { local d=$(( $(clock) - $1 )); printf '%d.%d' $(( d / 1000 )) $(( d % 1000 / 100 )); }
    t0=$(clock)
    cargo build --release -p integration-content -p integration-game
    target/release/integration-content --place station
    cooked=$(since "$t0"); t1=$(clock)
    rm -rf target/slice/station/look
    target/release/integration-game --place station --tour target/slice/station/look --shots "{{shots}}" {{args}}
    shot=$(since "$t1")
    target/release/integration-game --diff target/slice/station/accepted target/slice/station/look --shots "{{shots}}" --pairs --sheet target/slice/station/look.diff.png
    echo "station-look: build and content ${cooked} s, stills ${shot} s, in all $(since "$t0") s"

# Accept the station's stills in `from` (target/slice/station/tour) as the
# ones `just station-look` compares against, in
# target/slice/station/accepted. The set there is replaced.
[doc('Accept the station tour in target/slice/station/tour as the stills later runs are compared with.')]
station-accept from="target/slice/station/tour":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -d "{{from}}" ]; then echo "no stills in {{from}}; \`just station-tour\` takes them" >&2; exit 1; fi
    rm -rf target/slice/station/accepted
    mkdir -p target/slice/station/accepted
    find "{{from}}" -maxdepth 1 -name '*.png' ! -name '*.compare.png' ! -name '*.before-after.png' -exec cp {} target/slice/station/accepted/ \;
    echo "accepted $(find target/slice/station/accepted -name '*.png' | wc -l) stills from {{from}} into target/slice/station/accepted"

# How full each room of the four houses, each yard, the common and each
# street is, from the buildings the content step builds, with nothing
# rendered: floor area, things on the floor a square metre, the share of
# wall carrying something below 2 m, the longest empty run of wall, the
# furniture surfaces holding something, loose and merged things, and
# triangles and bytes, cooked through the content step's cache into
# target/populated. `--only house-stone`, `--json`, `--no-cook`.
# `examples/integration-content/tests/populated.rs` holds floors under it.
[doc('How full each room and yard is, as a table: `just populated --only house-stone`.')]
populated *args:
    cargo run --release -p integration-content -- populated {{args}}

# The shadow flicker in the sunlit room: `sun-patch` and `beam` drawn on
# consecutive frames with the day running and every other clock stopped, the
# changed pixels counted into target/slice/flicker in the `plain` look. It
# fails when a pair of a shot changes more pixels than the shot's ceiling
# (`capture::FLICKER_CEILINGS`), changes any pixel where no sun can land
# (`capture::SHADE_BOXES`), or steps the whole frame; `--flicker-ceiling N`
# sets one ceiling for all, `--look soft` counts in soft, `--lens none` counts
# the frame without the lens.
# Then the same in `soft` into target/slice/flicker-soft, under the same
# ceilings: `soft` has bloom by day and the film pass, and a frame that loses
# its bloom steps the whole picture, which is what this run is there to catch.
[doc('Count the sun shadow flicker in the sunlit room and fail past the ceiling.')]
slice-flicker *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --flicker target/slice/flicker --shots sun-patch,beam {{args}}
    cargo run --release -p integration-game -- --flicker target/slice/flicker-soft --shots sun-patch,beam --look soft

# What the air or the lens costs, natively, after the content step: 300
# frames of each shot, one line a shot and run with the median and
# 95th-percentile frame and each GPU span, into
# target/slice/<air|lens>-cost/time.jsonl.
#
# - `air`: four shots with the haze and every emitter taken away, then with
#   them.
# - `lens`: five shots with no lens, then with the parts named, all by
#   default. An argument after `lens` that is not a flag names them:
#   `just slice-cost lens temporal,shadows`.
#
# The rest go to the game: `just slice-cost air --size 2560x1600` draws them
# larger, for when the frame is bound by the CPU.
[doc('Time shots with the air or the lens off and on: `just slice-cost air|lens [parts] [--size WxH]`.')]
slice-cost which *args:
    #!/usr/bin/env bash
    set -euo pipefail
    set -- {{args}}
    case "{{which}}" in
      air)
        cargo run --release -p integration-content
        rm -f target/slice/air-cost/time.jsonl
        shots=beam,hearth-fire,chimney,green
        cargo run --release -p integration-game -- --time target/slice/air-cost --shots "$shots" --air off "$@"
        cargo run --release -p integration-game -- --time target/slice/air-cost --shots "$shots" --air on "$@"
        ;;
      lens)
        parts=all
        if [ $# -gt 0 ] && [[ "$1" != -* ]]; then parts="$1"; shift; fi
        cargo run --release -p integration-content
        rm -f target/slice/lens-cost/time.jsonl
        shots=beam,hearth-fire,chimney,green,stone-kitchen-night
        cargo run --release -p integration-game -- --time target/slice/lens-cost --shots "$shots" --lens none "$@"
        cargo run --release -p integration-game -- --time target/slice/lens-cost --shots "$shots" --lens "$parts" "$@"
        ;;
      *) echo "slice-cost: air or lens, not '{{which}}'" >&2; exit 2 ;;
    esac

# The ghost check into target/slice/ghost: the cottage door swinging open, the
# green turned past at 90° a second, and the motes drifting in `soft`, each in
# motion against the same state held and settled. It fails past each shot's
# ceiling (`capture::GHOST_CEILINGS`).
[doc('Count what a door, a turn and the motes smear under the temporal resolve.')]
lens-ghost *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --ghost target/slice/ghost {{args}}

# Two runs of five indoor stills, in `soft`, compared pixel for pixel, any
# difference at all counted. The capture moves the shaders' time to a whole
# turn, the frame count forward to a whole phase and empties the resolve's
# history before each still, so the trees through the windows stand where
# they did. Under the resolve a still still differs by a few hundred pixels
# at most, each by a level or two: two to seven pixels differ between runs on
# every frame, and the resolve keeps a little of each. So it fails past
# `capture::REPEAT_CEILING`, 400 pixels or a summed difference of 24 in any
# one, and on a still only one run wrote. It measured 297 pixels and a summed
# 14 at worst over sixteen pairs of runs, the 14 on one pixel at an edge;
# with the frame count rewound to 0, as it was, 36,000 and 99.
# The stills are deleted afterwards.
[doc('Take five stills twice and fail if they differ past the repeat ceiling.')]
lens-repeat:
    cargo run --release -p integration-content
    rm -rf target/slice/repeat
    cargo run --release -p integration-game -- --tour target/slice/repeat/a --shots stone-kitchen-night,hearth-night,cottage-living-night,brick-stair-night,focus-near --look soft
    cargo run --release -p integration-game -- --tour target/slice/repeat/b --shots stone-kitchen-night,hearth-night,cottage-living-night,brick-stair-night,focus-near --look soft
    cargo run --release -p integration-game -- --compare target/slice/repeat/a target/slice/repeat/b
    rm -rf target/slice/repeat

# The station's flicker check, as `slice-flicker` takes the settlement's:
# `station-corridor` and `station-viewport` on consecutive frames in `plain`,
# into target/slice/station/flicker. The station's sun never moves, so what
# changes is what the temporal resolve lets through; it fails past each
# shot's ceiling (`capture::FLICKER_CEILINGS`).
[doc("Count what shimmers in the station's corridor and cabin viewport.")]
station-flicker *args:
    cargo run --release -p integration-content -- --place station
    cargo run --release -p integration-game -- --place station --flicker target/slice/station/flicker --shots station-corridor,station-viewport {{args}}

# The station's ghost check, as `lens-ghost` takes the settlement's: the
# hab's east bulkhead sliding open against the same doorway held shut, into
# target/slice/station/ghost, failing past `capture::GHOST_CEILINGS`.
[doc("Count what the hab's bulkhead smears under the temporal resolve.")]
station-ghost *args:
    cargo run --release -p integration-content -- --place station
    cargo run --release -p integration-game -- --place station --ghost target/slice/station/ghost {{args}}

# The station's repeat check, as `lens-repeat` takes the settlement's: three
# stills twice in `soft`, compared pixel for pixel, failing past
# `capture::REPEAT_CEILING`. The stills are deleted afterwards.
[doc('Take three station stills twice and fail if they differ past the repeat ceiling.')]
station-repeat:
    cargo run --release -p integration-content -- --place station
    rm -rf target/slice/station/repeat
    cargo run --release -p integration-game -- --place station --tour target/slice/station/repeat/a --shots station-corridor,station-cabin-night,station-viewport --look soft
    cargo run --release -p integration-game -- --place station --tour target/slice/station/repeat/b --shots station-corridor,station-cabin-night,station-viewport --look soft
    cargo run --release -p integration-game -- --compare target/slice/station/repeat/a target/slice/station/repeat/b
    rm -rf target/slice/station/repeat

# The template game for the browser: the body pack if it is not there, the
# content step for the settlement and the station with their block-compressed
# copies, then trunk into target/slice/dist with the assets beside the module.
# It is the script the site builds its demo/ with, examples/web/site/game.sh.
# `ASHLAR_PLACES=settlement,station,metropolis just slice-web` cooks and
# offers other places. Needs `trunk` and the wasm32-unknown-unknown target.
[doc('The template game built for the browser into target/slice/dist.')]
slice-web:
    examples/web/site/game.sh

# Serve a browser build locally: `site` (the default) serves target/site on
# port 8080 as GitHub Pages would, the game at /demo/ and the gallery at
# /demo/gallery/; `slice` serves
# target/slice/dist, the template game, on port 8081. A port after it
# overrides: `just serve slice 9000`. WebGPU needs a secure context, so
# localhost works and a LAN address needs HTTPS.
[doc('Serve target/site (8080) or the template game, `slice` (8081): `just serve [site|slice] [port]`.')]
serve which="site" port="":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{which}}" in
      site) dir=target/site; port=8080 ;;
      slice) dir=target/slice/dist; port=8081 ;;
      *) echo "serve: site or slice, not '{{which}}'" >&2; exit 2 ;;
    esac
    if [ -n "{{port}}" ]; then port="{{port}}"; fi
    python3 -m http.server --directory "$dir" "$port"

# The template's tests that cook its places, in release: the content step's
# own written world and the station's cooks, the walker over the cooked
# settlement from the spawn to the keep gate, over the bridge, through the
# doors and up the stair, and over the cooked station from the collar
# through every room to the bridge, every door and the airlock's interlock,
# and the jump in both.
[doc("The template's ignored content and walk tests, settlement and station, in release.")]
slice-check:
    cargo test --release -p integration-content -- --ignored --test-threads 1
    cargo test --release -p ashlar-web-probe --test slice_walk -- --ignored --test-threads 1
    cargo test --release -p ashlar-web-probe --test slice_jump -- --ignored --test-threads 1
    cargo test --release -p ashlar-web-probe --test station_walk -- --ignored --test-threads 1
    cargo test --release -p ashlar-web-probe --test metropolis_walk -- --ignored --test-threads 1

# The built demo in headless Chrome on SwiftShader's WebGPU, no GPU needed:
# each scene must load and keep drawing, and a "Quitting the application", a
# panic, a WebGPU validation error, a lost device or a failed download fails
# it. SwiftShader is below the browser floor, so the phone scene draws and
# the full-tier scene must show the page check's refusal. Needs `npm install`
# in tools/web-probe once, trunk's output in target/web/dist and the content
# step's in target/web/assets (`just site` writes both).
[doc("Headless Chrome on SwiftShader's WebGPU: the phone scene draws, the full tier is refused.")]
web-smoke *args:
    node --test tools/web-probe/smoke.test.mjs
    node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets --angle swiftshader --scenes interior:phone,stone-bridge:refused {{args}}

# The content step: bake every showcase scene to assets/buildings/<scene>.ashlar
# at every level of detail, and export the material library beside them under
# assets/materials/ (both ignored by git). `just content 512 metropolis` bakes
# at a lower resolution and one scene. The ashlar-bevy `baked` example loads it.
[doc('Bake every showcase scene and the material library into assets/.')]
content *args:
    cargo run --release -p ashlar-showcase --example content -- assets {{args}}

# The material half of `just content`: the showcase's library alone, through
# the same `ashlar-content` step, under assets/materials/ (ignored by git).
# Nothing needs it to run — every scene bakes its materials from the graphs —
# it is for review: `just materials 2048 brick png` narrows it to one material
# and writes level-0 PNGs beside the KTX2.
[doc("The material half of `just content`, for review: `just materials 2048 brick png`.")]
materials resolution="" name="" png="":
    cargo run --release -p ashlar-showcase --example export-materials -- assets {{resolution}} {{name}} {{png}}

# The showcase preview in a window. `just preview --scene corporate`.
# One codegen job: the Manifold C++ build is what dominates a cold compile.
[doc('The showcase preview in a window, e.g. `just preview --scene corporate`.')]
preview *args:
    CARGO_BUILD_JOBS=1 cargo run -p ashlar-preview -- {{args}}

# The whole showcase gallery, headless, into target/references/, then open its
# index.html. Build and run are separate so the capture gets four-core affinity
# and reduced priority: one GPU process compiling shaders serially is what it
# wants, not the whole machine.
[doc('Render the headless reference gallery into target/references/.')]
references *args:
    CARGO_BUILD_JOBS=1 cargo build -p ashlar-preview
    taskset -c 0-3 nice -n 10 ./target/debug/ashlar-preview \
        --references target/references {{args}}

# The project site into target/site: the template game at demo/ with the
# places it walks, the gallery (examples/web) at demo/gallery/ with its content
# step's files, the manual from mdBook and the API docs. Needs `trunk`,
# `mdbook`, the wasm32-unknown-unknown target, and `git` and the network once,
# for the body pack. What it writes is under target/, but for the game's
# cooked places under examples/integration-game/assets and the body pack under
# assets/people, both ignored by git. The GitHub Pages workflow runs this same
# recipe.
[doc('Build the project site into target/site: the game, the gallery, manual and API docs.')]
site:
    examples/web/site/build.sh

# The web demo natively, in a window, over the files `just site` staged.
# `just web --scene city-alley --night`.
[doc('The web demo natively, over the files `just site` staged.')]
web *args:
    cargo run -j 4 -p ashlar-web -- {{args}}

# Cargo never removes an artefact it has replaced, and every test binary here
# links Bevy, so `target/debug` grows by a few hundred megabytes per rebuild.
# This removes incremental caches and linked test and example binaries that no
# build has touched for `hours`; cargo relinks any it still needs.
[doc('Delete stale incremental caches and test binaries from target/debug.')]
sweep hours="12":
    #!/usr/bin/env bash
    set -euo pipefail
    cd target/debug 2>/dev/null || exit 0
    before=$(du -sm . | cut -f1)
    minutes=$(( {{hours}} * 60 ))
    find incremental -mindepth 1 -maxdepth 1 -type d -mmin +"$minutes" -exec rm -rf {} + 2>/dev/null || true
    # Cargo keeps one directory a package and build hash under build/, and never removes one.
    find build -mindepth 2 -maxdepth 2 -type d -mmin +"$minutes" -exec rm -rf {} + 2>/dev/null || true
    find deps examples -maxdepth 1 -type f -perm -u+x ! -name '*.so' ! -name '*.rlib' ! -name '*.rmeta' ! -name '*.d' -size +20M -mmin +"$minutes" -delete 2>/dev/null || true
    after=$(du -sm . | cut -f1)
    echo "target/debug: ${before} MB -> ${after} MB"

# A game outside the workspace, built against the library crates by path and
# with public API only: `consumers/<name>`. Release only, into
# target/consumers. `just consumer painterly --plain --check`.
[doc('Build and run a consumer game outside the workspace: `just consumer [name] [args]`.')]
consumer name="painterly" *args:
    CARGO_TARGET_DIR="$PWD/target/consumers" CARGO_BUILD_JOBS=12 taskset -c 0-11 cargo run --release --manifest-path consumers/{{name}}/Cargo.toml -- {{args}}

[doc('Delete the build output of the consumer games, target/consumers.')]
consumer-clean:
    rm -rf target/consumers
