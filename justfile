# ashlar developer commands. `just --list` shows this.

[doc('The same as `just check`.')]
default: check

# Type-check every member, including tests, examples and benches.
check:
    cargo check --workspace --all-targets

# Run the whole test suite, and the content step's block-compressed and ASTC
# copies, which no workspace member turns on.
test:
    cargo test --workspace
    cargo test -p ashlar-content --features bc
    cargo test -p ashlar-content --features astc
    cargo test -p ashlar-material --features astc,zstd --test astc

# Clippy with the workspace lint set, warnings fatal, and the web demo's
# content step, which only its `content` feature builds.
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

# What CI runs.
ci: fmt-check lint test webgpu configs doc deny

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
# Then no mention of the old GL path is left outside the changelog, the
# roadmap's stage records and the decision records. `git grep` exits 1 when
# nothing matches, 0 on a match and 128 when it cannot search; only 1 passes.
[doc('Every ashlar pipeline held to the browser floor and written as WGSL, on a noop device: no GPU needed.')]
webgpu *args:
    cargo test -p ashlar-bevy --test webgpu_limits -- --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands --test webgpu_limits -- --test-threads 1 {{args}}
    git grep --untracked -n -i 'web[g]l' -- ':!CHANGELOG.md' ':!ROADMAP.md' ':!docs/adr/00[0-9][0-9]-*'; test $? -eq 1

# The browser builds in headless Chrome on this machine's GPU: every ashlar
# shader stage compiled by the browser's own compiler, Bevy's haze and the
# particle compute shader among them, then the template game with its haze
# and particles drawn, and three demo scenes, the timber cottage's smoke on
# both tiers. It needs `npm install` in tools/web-probe once,
# and `just slice-web` and `just site` first. Minutes of CPU and the GPU, so
# neither CI nor the gate runs it.
[doc('Headless Chrome on the GPU: every ashlar shader compiled by the browser, then the slice and the demo drawn.')]
browser-check:
    ASHLAR_WGSL_DUMP=target/webgpu/wgsl cargo test -p ashlar-bevy --features strands --test webgpu_limits -- --test-threads 1 every_ashlar_pipeline_validates_and_writes_wgsl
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
# worst near and far chunk of the template's settlement spawn. It runs the
# content step cold into target/budgets/assets, `scene-stats` for the world
# scenes into target/budgets/showcase and `slice-stats` for the settlement into
# target/budgets/slice, and fails with a table of what is over.
# `just budgets --wasm target/web/dist` also holds the module trunk built;
# `--all` prints every figure. Threads default to three.
[doc('Run the web content step, the world scenes and the slice and hold them to tools/web-probe/budgets.ron.')]
budgets *args: _budgets-measure
    target/release/budgets check target/budgets/assets --showcase target/budgets/showcase/buildings --content target/release/examples/content --chunks target/budgets/slice/chunks.ron {{args}}

# Rewrite tools/web-probe/budgets.ron from a fresh run, when a change is meant
# to cost more; the commit says why. A ceiling the run passed, or one more
# than the margin (10 %, the time 100 %) above it, becomes the measurement
# plus the margin, and the rest are kept. `--rebase` rewrites every ceiling.
[doc('Rewrite tools/web-probe/budgets.ron from a fresh run plus a margin.')]
budgets-propose *args: _budgets-measure
    target/release/budgets propose target/budgets/assets --showcase target/budgets/showcase/buildings --content target/release/examples/content --chunks target/budgets/slice/chunks.ron --write {{args}}

_budgets-measure:
    cargo build --release -p ashlar-web --features content --example content
    cargo build --release -p ashlar-web-probe --bin budgets --bin scene-stats --bin slice-stats
    target/release/scene-stats target/budgets/showcase {{budget_world}} > /dev/null
    target/release/slice-stats target/budgets/slice > /dev/null

# The frame-time spikes of walking the template's settlement, natively, on
# this machine's GPU: `world-frames` walks the camera from the spawn to the
# keep gate at a run three times into target/budgets/native.jsonl (the first
# cooks the settlement again, in seconds from the template's cache), and
# `budgets` holds the median worst hitch and 95th-percentile frame to the
# `native` section of budgets.ron. Milliseconds on one workstation, so CI
# never runs it and holds the chunk-spawn counts instead.
[doc('Walk the settlement natively three times and hold its frame-time spikes to budgets.ron.')]
spikes *args:
    cargo build --release -p ashlar-web-probe --bin world-frames --bin budgets
    rm -f target/budgets/native.jsonl
    target/release/world-frames --scene integration-settlement --recook --segments walk --label spikes-1 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-settlement --segments walk --label spikes-2 --out target/budgets/native.jsonl {{args}} > /dev/null
    target/release/world-frames --scene integration-settlement --segments walk --label spikes-3 --out target/budgets/native.jsonl {{args}} > /dev/null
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

# The template game's 50 tour stills into target/slice/tour, headless.
[doc("The template game's 50 tour stills into target/slice/tour, headless.")]
slice-tour *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --tour target/slice/tour {{args}}

# The tour in each look, plain, soft and heavy, into target/slice/looks:
# `<still>@<look>.png` and the three side by side in `<still>.compare.png`.
# `just slice-looks --shots stone-kitchen,green` takes only those.
[doc("The template game's tour in each look, with side-by-side stills, into target/slice/looks.")]
slice-looks *args:
    cargo run --release -p integration-game -- --tour target/slice/looks --looks plain,soft,heavy {{args}}

# The six air stills in each look into target/slice/air: the sun's beam and
# the motes in it, a hearth and a candle by night, and the chimneys by day
# and in a storm. Each is taken after six settled seconds of particles, so a
# still with no tree in its window is the same on every run.
[doc("The template game's air stills, beam, motes, fires and smoke, in each look, into target/slice/air.")]
slice-air *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --tour target/slice/air --shots beam,motes,hearth-fire,candle,chimney,chimney-storm --looks plain,soft,heavy {{args}}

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

# What the air costs: 300 frames of four shots with the haze and every
# emitter taken away, then with them, into target/slice/air-cost/time.jsonl,
# one line a shot and run with the median and 95th-percentile frame and each
# GPU span. `just air-cost --size 2560x1600` draws them larger, for when the
# frame is bound by the CPU.
[doc('Time four shots with the air off and on into target/slice/air-cost/time.jsonl.')]
air-cost *args:
    cargo run --release -p integration-content
    rm -f target/slice/air-cost/time.jsonl
    cargo run --release -p integration-game -- --time target/slice/air-cost --shots beam,hearth-fire,chimney,green --air off {{args}}
    cargo run --release -p integration-game -- --time target/slice/air-cost --shots beam,hearth-fire,chimney,green --air on {{args}}

# The lens's stills and the ones that show it, in each look, into
# target/slice/lens, with `<still>.compare.png` side by side: the table up
# close and the street through a window for depth of field, a bright window
# and a dark doorway for the metering, a half storm, three lit rooms by night,
# the sunlit room, a lamp by night, the far view's corners for the fringe,
# and the fires and the night for the bloom.
[doc("The lens's stills in each look, side by side, into target/slice/lens.")]
slice-lens *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --tour target/slice/lens --shots focus-near,focus-far,exposure-window,exposure-doorway,overcast,rooms-together-night,beam,sun-patch,stone-kitchen-night,far-view,hearth-night,night,green,storm --looks plain,soft,heavy {{args}}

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

# What the lens costs: 300 frames of five shots with no lens, then with the
# parts named (all by default), into target/slice/lens-cost/time.jsonl, one
# line a shot and run with the lens it drew. A first argument that is not a
# flag names the parts: `just lens-cost temporal,shadows --size 2560x1600`
# times two parts at a larger size, `just lens-cost --size 2560x1600` all.
[doc('Time five shots with the lens off and on into target/slice/lens-cost/time.jsonl.')]
lens-cost *args:
    #!/usr/bin/env bash
    set -euo pipefail
    set -- {{args}}
    parts=all
    if [ $# -gt 0 ] && [[ "$1" != -* ]]; then parts="$1"; shift; fi
    cargo run --release -p integration-content
    rm -f target/slice/lens-cost/time.jsonl
    cargo run --release -p integration-game -- --time target/slice/lens-cost --shots beam,hearth-fire,chimney,green,stone-kitchen-night --lens none "$@"
    cargo run --release -p integration-game -- --time target/slice/lens-cost --shots beam,hearth-fire,chimney,green,stone-kitchen-night --lens "$parts" "$@"

# The template game for the browser: the content step with its
# block-compressed copy, then trunk into target/slice/dist with the assets
# beside the module. Needs `trunk` and the wasm32-unknown-unknown target.
[doc('The template game built for the browser into target/slice/dist.')]
slice-web:
    cargo run --release -p integration-content --features bc
    cd examples/integration-game && CFLAGS="" CXXFLAGS="" BINARYEN_CORES="${CARGO_BUILD_JOBS:-4}" trunk build --release

# Serve target/slice/dist; open http://localhost:8081/ in a browser with
# WebGPU. WebGPU needs a secure context, so a LAN address needs HTTPS.
[doc('Serve the browser build of the template game on port 8081.')]
slice-serve port="8081":
    python3 -m http.server --directory target/slice/dist {{port}}

# The template's tests that cook the settlement, in release: the content
# step's own written world, and the walker over the cooked files from the
# spawn to the keep gate, over the bridge, through the doors and up the stair.
[doc("The template's ignored content and walk tests, in release.")]
slice-check:
    cargo test --release -p integration-content -- --ignored --test-threads 1
    cargo test --release -p ashlar-web-probe --test slice_walk -- --ignored --test-threads 1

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

# The project site into target/site: the web demo (examples/web) with its
# content step's files, the manual from mdBook and the API docs. Needs `trunk`,
# `mdbook` and the wasm32-unknown-unknown target. Everything it writes is under
# target/; the GitHub Pages workflow runs this same recipe.
[doc('Build the project site into target/site: web demo, manual and API docs.')]
site:
    examples/web/site/build.sh

# Serve target/site locally, as GitHub Pages would: the demo is at /demo/.
[doc('Serve target/site locally; the demo is at /demo/.')]
site-serve port="8080":
    python3 -m http.server --directory target/site {{port}}

# The web demo's content step alone, into target/web/assets where `just web`
# reads it: every scene, its maps raw and block-compressed, and the gallery.
# The cache under target/web/content-cache belongs to one build of the step,
# so a rerun with no code change takes seconds and any code change starts
# over, since a cache key holds inputs and not code. `just web-content --threads 2`.
[doc("The web demo's content step into target/web/assets, cached.")]
web-content *args:
    cargo run -j 4 --release -p ashlar-web --features content --example content -- target/web/assets {{args}}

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
