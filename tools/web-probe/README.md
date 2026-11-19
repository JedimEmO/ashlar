# web-probe

Measurement for the web demo and the showcase scenes:
a headless Chrome probe for the browser build,
and native binaries that count what a scene draws, time its frames and time its material bakes.
It is a tool for planning performance work, not part of anything a game ships.

Every number it writes lands under `target/web-probe/`, never in the repository.

## Before you start

The probe needs Node 20 or later, `/usr/bin/google-chrome`,
`trunk`, `wasm-opt` and `rsync` on the path, and `npm install` run once in this directory.
On this machine every build is bounded from outside,
because the CPU faults under full load:

```sh
cd tools/web-probe && npm install && cd ../..
CARGO_BUILD_JOBS=6 BINARYEN_CORES=6 taskset -c 0-5 tools/web-probe/build.sh names
```

`build.sh <name>` builds the demo into `target/web-probe/www/<name>`.
The first build also runs the demo's content step into `target/web-probe/assets`,
timed and cold (`--no-cache`), and every build links that as its `assets`.
A root without `formats.ron` was written before the maps came in a raw and a block-compressed copy,
so the step runs again over it.
`content.txt` beside it holds the step's time and bytes,
and `sizes.txt` in each build holds the module's raw and gzipped sizes.

| Option | What it does |
| --- | --- |
| *(none)* | wasm-opt at `-Oz` with the name section kept, so a CPU profile names Rust functions |
| `--stock` | exactly the site's build, names stripped: the one to measure download size with |
| `--patch FILE` | builds from a copy of the tree under `target/web-probe/tree/<name>` with `FILE` applied; the page keeps the page check as its initializer |
| `--content` | runs the content step again |

## Measuring a page

`probe.mjs` serves a build on a free local port, opens it in headless Chrome,
waits for the scene to load, records frames for a fixed window and takes a screenshot.
One JSON file and one PNG per run go to `target/web-probe/results/`.

```sh
node tools/web-probe/probe.mjs --build fixed --scene metropolis --uncapped
node tools/web-probe/probe.mjs --build fixed --scene keep-yard --uncapped --profile
node tools/web-probe/probe.mjs --build fixed --scene city-alley --phone --uncapped
```

A page counts as loaded when the app has started, has drawn,
and the network has been quiet for `--quiet` milliseconds (two seconds by default).
After that the probe waits `--settle` seconds and records `--window` seconds.
`load.loaded` is the later of the network going quiet and the end of the last frame over 50 ms,
because a frame that long after the downloads is still decoding maps or compiling pipelines.

The frame numbers come from wrapping `requestAnimationFrame`, which is where winit runs Bevy's frame in a browser.
`intervalMs` is the time between frames, which is what a visitor sees.
`callbackMs` is the time spent inside the frame's callback,
the main thread's share: the ECS, visibility, extraction, batching and the WebGPU calls.
Without `--uncapped` the interval sits on the display's refresh and says little.

| Option | What it does |
| --- | --- |
| `--build` | the directory under `target/web-probe/www` to serve |
| `--scene`, `--material`, `--query` | what the page opens on; the query takes the demo's own keys (`night`, `walk`, `lod`, `quality`, `storey`, `interior`) |
| `--angle vulkan` | the default; Dawn's Vulkan backend on the real GPU, with `--enable-unsafe-webgpu` |
| `--angle swiftshader` | Chrome's CPU WebGPU adapter, which is below the browser floor (16 sampled and 4 storage textures per stage) |
| `--uncapped` | no vsync and no frame-rate limit |
| `--phone` | 412 by 915 CSS pixels at a pixel ratio of 2.625, touch, a mobile user agent |
| `--dpr`, `--size` | the pixel ratio and the viewport, alone or with `--phone` |
| `--profile` | a V8 CPU profile over the window, summarised as self and inclusive time per function |
| `--draws` | counts draw calls per frame; it wraps `GPURenderPassEncoder`'s draw entry points, which costs little but is not nothing |

`baseline.sh <build>` runs the whole browser matrix of the baseline,
and `node summarise.mjs <results-dir>` turns a results directory into Markdown tables,
including each profile's share of the frame by part (extraction, culling, batching, the submit).

## What headless Chrome gets wrong

Some artefacts look like demo bugs and are not.

- **Screenshots do not show a WebGPU canvas.**
  Headless Chrome 157 here composites no WebGPU canvas into `page.screenshot()`:
  on Vulkan the shot shows the page's background where the canvas is, and on SwiftShader a white box.
  A canvas drawn into a 2D canvas with `drawImage` reads back empty too, inside the frame's task or after.
  So a screenshot cannot tell a drawn frame from a blank one, and `smoke.mjs` counts queue submits instead;
  its one-colour check is off unless `--flat-check on`.
- **The first adapter request answers `null`.**
  In a fresh headless profile the first `requestAdapter` on Vulkan finds nothing and the second finds the GPU.
  The page check asks twice, which also warms Chrome up for Bevy's own request.
- **The device stays.**
  The WebGPU device on Dawn's Vulkan backend was not lost in a 12-second run of the template game,
  so `vulkan` is the default and draws on the real GPU.
- **Phone emulation draws at a pixel ratio of one.**
  The canvas is 412 by 915 however high the ratio, and egui looks three times too large.
  A phone's real fill cost cannot be measured here,
  and neither can its GPU, its thermal limit or its slower thread.
  What phone emulation does measure is the handheld tier's work on this machine's CPU and GPU:
  `(pointer: coarse)` matches, so the demo picks the handheld tier itself.
- **No WebGPU adapter without the flag.**
  Without `--enable-unsafe-webgpu`, Chrome on this X11 desktop offers only a compatibility-mode adapter,
  which wgpu does not take, and Bevy panics with "Unable to find a GPU".
  `--angle vulkan` and `--angle swiftshader` both pass the flag.

## Budgets and the smoke test

Two tools here guard the web demo rather than measure it,
and CI runs both in the `Web` workflow; `docs/guide/testing.md` covers them in full.

`budgets` holds what the demo's content step wrote to the ceilings in `budgets.ron`:
per scene and level of detail the pieces, batches, materials, meshes and triangles,
the cooked file raw and gzipped, and the maps each scene's pieces bind in both copies;
the gallery's maps and the whole asset root.
With `--showcase` it reads the world scenes `scene-stats` cooked as well,
with `--content` it runs the content step first and holds its time too,
with `--wasm` the module trunk built,
and with `--chunks` what the worst near and far chunk of the template's settlement spawn, from `slice-stats`.
`just budgets` runs it over a fresh content step, fresh world scenes and a fresh settlement count,
and `just budgets-propose` rewrites the file from them.
`--only chunk_spawns` or `--only native` checks or proposes that one section, with no asset root.

```sh
CARGO_BUILD_JOBS=3 taskset -c 9-11 just budgets --threads 3
```

`smoke.mjs` opens a browser build in headless Chrome on WebGPU and fails a scene that quits,
panics, raises a WebGPU validation error, loses its device, fails a download, never fetches its scene or stops drawing.
A `:refused` scene must show the page check's refusal instead, with the adapter's numbers in it.
`node --test smoke.test.mjs` checks its verdicts against recorded consoles in `fixtures/`
(a healthy run, a validation error and a refusal), its PNG reading, its server,
and that both pages name the page check, without a browser.

```sh
node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets --angle swiftshader --scenes interior:phone,stone-bridge:refused
node tools/web-probe/smoke.mjs --app slice --dist target/slice/dist --angle vulkan
```

`shaders.mjs` compiles every ashlar shader stage the WebGPU limits test dumped in Chrome's own compiler,
and fails on any compilation error; `just browser-check` runs it before the two builds.

```sh
ASHLAR_WGSL_DUMP=target/webgpu/wgsl cargo test -p ashlar-bevy --features strands --test webgpu_limits
node tools/web-probe/shaders.mjs target/webgpu/wgsl
```

## The template's settlement

`integration-content`'s settlement is a world scene of its own, and three tools here know it.

`slice-stats <dir>` cooks it and counts, headless, what each file spawns near and far:
pieces, joints, roots, distinct materials and bytes, and the worst chunk of each.
It writes `<dir>/chunks.ron`, which `budgets --chunks` holds to the `chunk_spawns` section.
CI runs it, because the counts are the same on every machine.

`world-frames --scene integration-settlement` cooks it into `target/web-probe/world/integration-settlement/`,
sharing the template's own cache, and streams it as the game does, with every file held and a far ring to 300 m.
Its `walk` segment starts at the spawn, waits as a held view does, and then walks the route to the keep gate at 5 m/s,
looking along it.
`just spikes` runs that three times into `target/budgets/native.jsonl` and holds the median worst hitch and 95th-percentile frame to the `native` section.
Those are milliseconds on one machine, and CI never runs them.

`tests/slice_walk.rs` steps the game's `Walker` over the cooked files with no renderer:
the route, the bridge, both doors, the stair and the keep's gate.
Its walks are ignored by default; `just slice-check` runs them in release.

## Native numbers

Three binaries count and time the same scenes without a browser,
and a fourth times the scenes the web demo does not carry.
`native.sh` runs the first two over the baseline's scenes.

```sh
CARGO_BUILD_JOBS=6 taskset -c 0-5 cargo build --release -p ashlar-web-probe
taskset -c 0-5 target/release/scene-stats target/web-probe/native
taskset -c 0-5 target/release/scene-frames --scene metropolis --night
__GL_SHADER_DISK_CACHE=0 taskset -c 0-5 target/release/bake-cost 512
```

`scene-stats` cooks each scene the way its content step does
and reads the cooked file back: per level of detail, the pieces, the interior pieces,
the distinct meshes, the merged groups, the triangles once per mesh and once per placed piece,
and the materials, with how many of them switch on the surface extension, the stochastic lattice, parallax and terrain splatting.
Texture bytes are read from the web build's KTX2 headers where the material was exported for the web,
and estimated from its bake resolution where it was not; a column says which.
With no scene named it does the web demo's twelve, the villa and the four world scenes and `metropolis-large`.

`scene-frames` runs the web demo's own app natively and headless,
at 1280 by 800 with no window and no UI,
and starts timing once the demo's own screenshot capture says everything has loaded.
It appends one JSON line per run to `target/web-probe/native/frames.jsonl`:
the frame time, the entities and pieces spawned and streamed out, what this view draws by level,
the distinct meshes and materials it draws, the texture memory,
and Bevy's per-pass render diagnostics, which include the GPU's own triangle count for each pass.
It only knows the web demo's twelve scenes, because those are the ones with a cooked file and exported maps.
`--maps raw` or `--maps bc` loads that copy of the maps and never the other,
so the two can be measured on one root; `auto`, the default, is what the demo picks for the adapter.
Natively the demo draws with the full rig (three cascades, SSAO, FXAA, a fill light),
so its numbers are not the browser's.

The `trace` feature adds `bevy/trace_chrome`, which writes a Chrome trace of every system to the working directory;
`python3 -I trace-split.py <trace.json>` turns it into milliseconds per frame by schedule and by system.
It recompiles Bevy and costs about a tenth of the frame, so it is off by default.

`bake-cost` bakes a handful of library graphs on the CPU and on the GPU,
and compiles the GPU's kernels on their own with each arithmetic,
so a GPU bake's time splits into compiling and running.
The GPU bake runs twice on one baker: the baker keeps the pipelines it compiled,
so the second compiles nothing and is the run alone.
The compile columns plan the kernels as a GPU bake does (`bake::device_plan`),
with float and colour parameters read from the uniform block rather than folded into the text.
Set `__GL_SHADER_DISK_CACHE=0` on NVIDIA, or the driver's own cache hides the cold compile.

## World scenes

`scene-frames` only knows the web demo's twelve scenes.
The world scenes (`grove`, `alpine`, `canyon`, `timberline`, `river-hamlet`, `river-kingdom`),
the `villa` and `metropolis-large` have no cooked file and no exported maps in the demo,
so `world-frames` cooks them itself and runs them the way a game would.

```sh
CARGO_BUILD_JOBS=6 taskset -c 0-5 cargo build --release -p ashlar-web-probe --bin world-frames
taskset -c 0-5 target/release/world-frames --scene river-kingdom --label before
CPUS=0-5 tools/web-probe/world.sh before
python3 -I tools/web-probe/world-table.py target/web-probe/native/world-frames.jsonl before
```

The first run of a scene cooks it under `target/web-probe/world/<scene>/`:
structures with the standard level ladder, every distinct prop with all its levels,
the river kingdom as a streamed world, and only the materials those files bind.
Bakes are cached under `target/web-probe/world/cache`, and later runs reuse the cooked scene;
pass `--recook` after changing the scene or the cook.

The run spawns what was cooked through `AshlarPlugin`,
each prop as its own `AshlarBuilding` and the kingdom as an `AshlarWorld` streamed around the camera,
and renders offscreen with one shadowed sun, the sky dome and the atmosphere's fog.
It does not grow strands; a game draws grass from baked strand sets on its own.

The camera walks a fixed path, and each segment is one JSON line:

| Segment | Camera |
| --- | --- |
| `near`, `mid`, `far` | held 15, 70 and 280 m from a point 1.5 m above the ground at the scene's middle |
| `across` | 4 m above the ground, 60 % of the way to the edge, looking across the middle (not in the default path) |
| `fly` | 25 m up, from 320 m beyond the scene on one side to as far on the other, without waiting for anything |

A held segment waits until nothing is loading, spawning or compiling
and every terrain's splat layers are assembled,
saves a picture to `--shots`, and then times `--frames` frames.
A terrain whose layers stay unassembled once everything else has arrived fails the run,
because it draws white and its timings would describe a scene nobody sees.
The fly-through crosses every level boundary and, in the kingdom, every chunk's streaming distance,
so what streams in is timed on the frame it lands.

The kingdom streams, and it unloads a chunk 155 m from its square.
Its `far` view stands 280 m out, so it measures the sky dome and nothing else;
what the far views say about trees on mass cards comes from the dioramas.

Each line has the frame time, split into the main world and the render world,
the GPU time summed over the passes Bevy's `RenderDiagnosticsPlugin` times,
the entities and the pieces drawn per level, the GPU's triangle count,
the chunks and assets spawned, the segment's max frame, and the worst hitch.
A hitch window opens on a frame that spawns a chunk or an asset,
or on which a file the world holds finishes loading,
and closes on the second frame after nothing is arriving any more:
no asset or held file loading or landing, no new image, no pipeline compiling, no splat layer waiting.
What an arrival starts can land many frames later, so the frame after it is not enough.
For a fly, quote the max frame; the hitch says how much of it streaming explains.
Bevy 0.19 does not time its shadow passes, so the GPU sum leaves them out.
`--frames-log` writes every frame as a tab-separated line, the settling before each held view included,
which is what finds a hitch and what loading cost;
`trace-split.py <trace> <frames> <match>` then lists the systems behind it in a traced build.

`--only-terrain` spawns the terrain alone, for timing the terrain shader;
`world.sh` runs it at 2560 by 1440 from the near, across and far views.
`--still` stops the wind, `--chunks-per-frame` changes the streaming budget,
and `--retention nothing|props|everything` sets which files the kingdom keeps loaded beyond its chunks.
Every line also carries `p95_ms`, the segment's 95th-percentile frame, and `max_ms`.

Terrain GPU time moves by up to 0.08 ms between runs of the same build on a shared GPU,
so take three runs before and three after a shader change, and read a difference smaller than that as none.
