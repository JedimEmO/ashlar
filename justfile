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

# What CI runs.
ci: fmt-check lint test webgl2 configs doc deny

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
# test needs no GPU and runs in normal CI.
#
# Then the WebGL2 checks of `just webgl2`, on this machine's adapter rather
# than wgpu's noop device.
[doc('GPU: render fixed studios offscreen and assert on the pixels.')]
draw *args:
    cargo test -p ashlar-bevy --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features shader --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands --test draw -- --ignored --nocapture --test-threads 1 {{args}}
    ASHLAR_WEB_LIMITS_ADAPTER=1 cargo test -p ashlar-bevy --test web_limits -- --include-ignored --nocapture --test-threads 1 {{args}}
    ASHLAR_WEB_LIMITS_ADAPTER=1 cargo test -p ashlar-bevy --features strands --test web_limits -- --include-ignored --nocapture --test-threads 1 {{args}}

# The WebGL2 checks: every pipeline the plugin builds, written through naga as
# GLSL ES 3.00 the way a browser's WebGL2 gets it, plain and with the strand
# wind shaders; the real bind group layouts against WebGL2's limits; and the
# level counts the uniform carries in place of `textureNumLevels`. They open
# Bevy's renderer on wgpu's noop device, which validates every layout, module
# and pipeline and runs nothing, so they need no GPU and CI runs them.
# `ASHLAR_WEB_LIMITS_ADAPTER=1` opens this machine's adapter instead, which is
# what `just draw` does.
[doc('Every ashlar pipeline written as WebGL2 GLSL, on a noop device: no GPU needed.')]
webgl2 *args:
    cargo test -p ashlar-bevy --test web_limits -- --include-ignored --test-threads 1 {{args}}
    cargo test -p ashlar-bevy --features strands --test web_limits -- --include-ignored --test-threads 1 {{args}}

# The scenes the web demo does not carry whose budgets `just budgets` also
# holds: the villa and the world scenes. budgets.rs lists the same six.
budget_world := "villa metropolis-large river-hamlet river-kingdom grove alpine"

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

# The template game in a window over a fresh content step: the settlement,
# streamed, walked on foot. `just slice --webgl2-profile` takes the browser's
# render choices under WebGL2's device limits; `just slice --handheld` the
# phone quality. The first run cooks cold, about a minute and a half on three
# threads; later runs read the cache.
[doc('The content step, then the template game in a window: `just slice --webgl2-profile`.')]
slice *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- {{args}}

# The template game's 44 tour stills into target/slice/tour, headless.
[doc("The template game's 44 tour stills into target/slice/tour, headless.")]
slice-tour *args:
    cargo run --release -p integration-content
    cargo run --release -p integration-game -- --tour target/slice/tour {{args}}

# The tour in each look, plain, soft and heavy, into target/slice/looks:
# `<still>@<look>.png` and the three side by side in `<still>.compare.png`.
# `just slice-looks --shots stone-kitchen,green` takes only those.
[doc("The template game's tour in each look, with side-by-side stills, into target/slice/looks.")]
slice-looks *args:
    cargo run --release -p integration-game -- --tour target/slice/looks --looks plain,soft,heavy {{args}}

# The template game for the browser: the content step with its
# block-compressed copy, then trunk into target/slice/dist with the assets
# beside the module. Needs `trunk` and the wasm32-unknown-unknown target.
[doc('The template game built for the browser into target/slice/dist.')]
slice-web:
    cargo run --release -p integration-content --features bc
    cd examples/integration-game && CFLAGS="" CXXFLAGS="" BINARYEN_CORES="${CARGO_BUILD_JOBS:-4}" trunk build --release

# Serve target/slice/dist; open http://localhost:8081/ in Chrome or Firefox.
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

# The built demo in headless Chrome on SwiftShader, no GPU needed: each scene
# must load and keep drawing, and a "Quitting the application", a panic, a lost
# context or a failed download fails it. Needs `npm install` in
# tools/web-probe once, trunk's output in target/web/dist and the content
# step's in target/web/assets (`just site` writes both).
[doc('Headless Chrome on SwiftShader: the built demo must load and keep drawing.')]
web-smoke *args:
    node --test tools/web-probe/smoke.test.mjs
    node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets {{args}}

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
    find deps examples -maxdepth 1 -type f -perm -u+x ! -name '*.so' ! -name '*.rlib' ! -name '*.rmeta' ! -name '*.d' -size +20M -mmin +"$minutes" -delete 2>/dev/null || true
    after=$(du -sm . | cut -f1)
    echo "target/debug: ${before} MB -> ${after} MB"
