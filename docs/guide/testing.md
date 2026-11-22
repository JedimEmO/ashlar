# Testing and CI

This page says what checks the workspace, where each check runs, and what to do when one fails.
It is for anyone changing ashlar itself; a game that depends on the crates needs none of it.

Most of the suite runs anywhere.
Some of it needs a GPU, and the browser build needs a browser,
and those two are where breakage has gone unnoticed longest:
a shader that would not compile for the browser once sat in the tree until someone opened the demo by hand.
So the browser build has checks of its own, and the one CI runs needs no GPU.

## What runs where

| Command | What it holds | Where it runs |
| --- | --- | --- |
| `just ci` | formatting, clippy, the test suite, the browser floor, each configuration a game compiles, rustdoc, `cargo deny` | the `CI` workflow, on every push and pull request |
| `just gate [name] [--since REV]` | all of `ci`, clippy with every feature, the two wasm32 checks, the GPU draw and conformance tests and the budgets, each step logged and timed under `target/gate/<name>/`, every step run even after one fails; `--since` skips the steps whose inputs did not change, and a change to the documentation alone still gets formatting, rustdoc and the check for the retired GL path's name | a machine with a GPU, before a sprint ends |
| `just webgpu` | every layout and pipeline the plugin builds held to the browser floor, every ashlar shader stage written as WGSL, and no trace of the retired GL path left in the tree | the `CI` workflow, on wgpu's noop device |
| `just browser-check` | every ashlar shader stage compiled by Chrome itself, then the slice with its haze and particles and three demo scenes drawn in headless Chrome | a machine with a GPU, by hand |
| `just budgets` | what the web demo and the world scenes ship, and what one chunk of the template's settlement spawns, against `tools/web-probe/budgets.ron` | the `Web` workflow |
| `just slice-check` | the template's content step and its walker, run over the cooked settlement | the `Web` workflow, in release |
| `just spikes` | the frame-time spikes of walking the settlement, against the `native` section of `budgets.ron` | a machine with a GPU, never CI |
| `just web-smoke` | the built demo, loaded in headless Chrome: the phone scene draws and the full tier is refused | the `Web` workflow, on SwiftShader's WebGPU |
| `just draw` | fixed studios drawn offscreen, with assertions on the pixels, three of them on the real adapter held to the browser floor, the particle simulation read back against its CPU mirror, and the lens's cases under TAA | a machine with a GPU |
| `just slice-flicker` | the sun's shadow flicker in the slice's sunlit room over consecutive frames, under a ceiling of changed pixels and none where no sun can land | a machine with a GPU, by hand |
| `just lens-ghost`, `just lens-repeat` | what the temporal resolve smears behind a door, a turn and the motes, and whether stills repeat under it, within a ceiling of a few hundred pixels | a machine with a GPU, by hand |
| `just conformance` | the WGSL bake against the CPU bake, texel for texel | a machine with a GPU |

The tests behind `just draw` and `just conformance` are `#[ignore]`d,
so `cargo test` skips them and they run only when asked for.
Run them after a change to a shader, the emitter, the bake or the plugin's materials.

## The browser floor

The browser builds are WebGPU, and a browser's adapter can offer fewer textures per shader stage than a desktop's.
A pipeline whose bindings add up to more than the adapter allows is refused in the browser only, and Bevy then quits the app.
So is a stage naga cannot write as WGSL, since wgpu's WebGPU backend unwraps that write in the page.

`crates/ashlar-bevy/tests/webgpu_limits.rs` catches both natively.
It opens Bevy's renderer on wgpu's noop device asked for `ashlar_bevy::browser::BROWSER_LIMITS`,
WebGPU's guaranteed limits with 24 sampled and 8 storage textures per stage,
and for the features each camera's tier needs and no others.
It spawns the surfaces and cameras the slice, the web demo and a game draw,
creates every layout and pipeline, and writes each ashlar shader stage through naga's WGSL writer as wgpu's WebGPU backend does:
1,585 stages without `strands`, among them the particle compute and draw stages and Bevy's volumetric shader as the slice's hazed camera composes it.
The handheld cameras run on a second device held to WebGPU's guaranteed limits unchanged, `HANDHELD_LIMITS`.
Each device has its tier's features, `FLOOR_FEATURES` or `HANDHELD_FEATURES`, and nothing more, so a feature the page forgot to demand fails here and not in a browser.

```sh
just webgpu
```

The noop device validates every bind group layout, shader module and pipeline as a real device would and executes nothing.
wgpu-core holds a device to the limits it was asked for, not to what the adapter has,
so a pipeline over the floor is refused here exactly as a browser at the floor would refuse it, and no GPU is needed.
Both feature sets take about a minute each in a debug build.
`the_browser_floor_raises_only_what_it_names` holds the floor to WebGPU's defaults but for the two raised limits,
and `the_page_check_demands_the_floor` holds the numbers in `crates/ashlar-bevy/web/webgpu-check.mjs` to it,
so raising the floor in one place alone fails; the same test holds its `FEATURES` line to the two feature constants.
`the_frame_needs_every_floor_feature` takes each feature from its tier in turn and expects the refusal Bevy gives, so neither constant is longer than it has to be.
Bevy turns the SSAO and the environment-map filter off with a log line and not an error, so the WGSL test also checks, per camera, that the view carries an environment map and an SSAO pipeline that compiled, and that the filter's compute pipelines exist on the floor device and not on the handheld one.
The recipe ends by failing on any mention of the retired GL path outside the changelog, the roadmap's stage records and the decision records.

Raising the floor is a decision with its own record (see ADR 0015), never a way to make a test pass.

## The browser's own compiler

naga validates what it writes, but the browser compiles the text again with its own compiler, Tint in Chrome.
WGSL makes a derivative in non-uniform control flow an error, and Tint may be stricter about it than naga.
`just browser-check` hands every stage to Chrome before it draws anything:

```sh
cd tools/web-probe && npm install && cd ../..
just slice-web
just site
just browser-check
```

Its first two lines dump the stages, `ASHLAR_WGSL_DUMP=target/webgpu/wgsl`, and run `tools/web-probe/shaders.mjs` over them,
which compiles each in headless Chrome on this machine's GPU and fails on any compilation error.
Warnings are printed and pass.
Then `smoke.mjs` draws the slice (`--app slice`), whose camera has haze and whose village smokes,
and the demo's `stone-bridge`, `interior` as a phone and `timber-cottage` on both tiers, on the GPU (`--angle vulkan`).
Among the stages are Bevy's volumetric shader as the slice's camera composes it and the particle compute and draw shaders,
so Chrome's compiler sees the air before a frame draws it.
It needs the GPU and both Trunk builds, so neither CI nor the gate runs it.

## Budgets

The performance work on the web demo and the world scenes is only worth something if it stays done.
`tools/web-probe/budgets.ron` holds a ceiling for every figure that work moved,
and `just budgets` fails when a change passes one.

```sh
just budgets
```

The recipe runs the web demo's content step cold into `target/budgets/assets`, timing it,
cooks the world scenes the demo does not carry into `target/budgets/showcase` with `scene-stats`:
the villa, `metropolis-large`, `river-hamlet`, `river-kingdom`, `grove` and `alpine`,
and counts what the template's settlement spawns into `target/budgets/slice` with `slice-stats`.
Then it reads what they wrote.
For each scene it counts, per level of detail,
the pieces, the distinct pairs of mesh and binding (the draws left if Bevy batched perfectly),
the distinct bindings, the distinct meshes and the triangles of every piece,
and it measures the cooked file raw and gzipped.
For the demo's scenes it also measures the maps the scene's pieces bind in each copy,
raw, BC and ASTC, on disk and on the GPU.
The material gallery's maps, which no scene binds, have ceilings of their own,
and so does the size of everything the content step wrote.
`--wasm target/web/dist` adds the module trunk built, raw and gzipped.

When everything is within its ceiling, it prints each scene's tightest figure and its headroom;
`--all` prints every figure.
When something is over, it prints only what is over:

```text
2 of 252 quantities are over budget, missing or unbudgeted:

scene       quantity           measured  ceiling  status
----------  -----------------  --------  -------  --------------
metropolis  level 0 pieces       31,816   17,499  OVER by 81.8%
stone-keep  cooked gzip bytes   706,898  622,070  OVER by 13.6%
```

A figure with no ceiling fails too, and so does a ceiling whose scene, level or map copy went missing.
A figure that measures nothing against a ceiling above nothing fails as well,
because that is what a content step that stopped writing a compressed copy looks like.

### Changing a ceiling

The counts and bytes are deterministic, so their ceilings sit 10 % above what the scene measured.
Passing one means the scene grew, by design or by accident.
The content step's time is not deterministic, and its ceiling is twice the measurement for that reason.

When a change is meant to cost more, rewrite the file from a fresh run and commit it with the change,
saying in the commit why the scene grew:

```sh
just budgets-propose
```

It rewrites `tools/web-probe/budgets.ron` in place and lists every ceiling that moved.
A ceiling the run passed becomes the measurement plus the margin,
and so does one that sits more than the margin above its measurement, so a scene that got cheaper holds the gain.
Every other ceiling is kept.
That way a scene that crept up within its ceiling does not get a fresh margin on top.
What the run did not measure, such as the module without `--wasm`, keeps its old ceiling.
`--rebase` writes every ceiling from the measurement, and `--margin` and `--time-margin` change the margins.

### On CI

The `Web` workflow runs the same check on a hosted runner, with the module included and the chunk figures.
It prints the content step's time against its ceiling but does not fail on it (`--time-advisory`),
because the ceiling was measured on a workstation and a runner's cores are slower by an amount nobody has measured yet.

## The template settlement

The template game streams a settlement of fifteen chunks, and three checks hold it.
Two are in CI. The third needs a GPU, and says so.

### What one chunk spawns

A hitch while walking is a chunk spawn: its roots, its pieces and the materials they create.
Milliseconds of that vary with the machine, but the work does not, so CI counts the work.

```sh
cargo build --release -p ashlar-web-probe --bin slice-stats
target/release/slice-stats target/budgets/slice
```

`slice-stats` cooks the settlement with `integration_content::cook` into `target/budgets/slice/assets`,
with the tree impostors and no material copies, caching bakes under `target/budgets/slice-cache`.
Then it opens a headless app with `AshlarPlugin` over a library that wears every bound key as a plain colour,
and spawns every file the manifest names twice.
One root is near.
The other carries `AshlarSpawnBeyond` at the load distance less the far ring's overhang, 80 m, as a far chunk's roots do.
It counts the pieces, impostor quads included, and the joints under each root.
A chunk's figures are the sum over its roots, the distinct materials its files bind, splat layers included,
and the bytes of its terrain file and of each distinct structure and prop file it places.
`target/budgets/slice/chunks.ron` holds the worst of each figure over the chunks, near and far.
A cold cook takes about 13 seconds and a warm one about 3, on the workstation that wrote the budgets.

`budgets check --chunks target/budgets/slice/chunks.ron` holds them to `chunk_spawns` in `budgets.ron`,
and `just budgets` passes the flag.
The figures are deterministic, so their ceilings sit 10 % above the measurement, like the cooked bytes,
and a figure that measures nothing against a ceiling above nothing fails.
`--only chunk_spawns` checks or proposes that section alone and needs no asset root.
`propose --only` splices that block into the file and leaves every other line as it was.

### The walker over the cooked files

`tools/web-probe/tests/slice_walk.rs` builds the collision world from the cooked settlement as the game builds it
and steps a `Walker` at a sixtieth of a second, steered at a point of its route two metres ahead.
Its tests walk from the spawn to the keep gate, across the bridge, through the cottage's door shut and open, up the cottage's stair,
and through the keep's gate shut and open.
A shut door must stop the walker outside it, and an open one must let it in.
Another test holds the game's `landmarks.rs` equal to the content's `settlement.rs`, since the game reads no file the content step does not write.
The walks are `#[ignore]`d and meant for a release build:

```sh
just slice-check
```

The recipe also runs the content step's own ignored test, which cooks the world and reads the library back.
The `Web` workflow runs the walks after the budgets, even when the budgets fail, because they read other files.

`tools/web-probe/tests/slice_jump.rs` holds the jump against the same files.
A walker reaches 0.95 m by jumping and 0.40 m more by one step-up, so every roof's lowest point must be farther than 1.35 m, and a margin, from anything a walker can stand on within a metre of it.
When it fails, the message names the roof and the top, which means the content has put a crate, a wall or a porch rail under an eave.
What a walker can stand on is checked: a roof is not a top, a top needs the walker's height clear above it and no roof over it within a jump,
and it needs a way on, terrain or another top within a jump below it.
That last rule looks one level down, so a floor reached only by a long stair counts only near the stair.
A top with a ceiling lower than the walker's height above it is not a place to jump from,
so a washstand upstairs is not read as a way onto the roof beside the house.
It is `#[ignore]`d with the walks and runs in `just slice-check`; alone, it is:

```sh
cargo test --release -p ashlar-web-probe --test slice_jump -- --ignored --test-threads 1
```

`examples/integration-game` has tests of its own: `src/walk.rs` for each rule of the walker, the jump, the ground's acceleration, the air's steering and the ray,
`src/view.rs` for the eye's glide and its clamp under the crown, `src/sky.rs`,
and `tests/slice.rs` for the browser profile, the door key and the colliders following their roots.
`tests/play.rs` runs the play layer headless under `MinimalPlugins`, with no cooked files and roots named by `Name`:
what the crosshair picks, a shut door hiding the chest behind it, searching, fatigue, the day count across midnight, the lock, a break and its shards' rest at any frame rate, and the panel's freeze.
`tests/hud.rs` holds what the label, the clock and the play tour's staging say.
`the_template_game_links_no_kernel_no_graph_engine_and_no_physics_engine` in `crates/ashlar-bevy/tests/boundary.rs` reads
`cargo tree -e normal -p integration-game` and refuses the kernel, the graph engine, the content step, the showcase and the physics crates.

### Frame-time spikes, natively

```sh
just spikes
```

`world-frames --scene integration-settlement --segments walk` cooks the settlement, streams it as the game does,
with every file held and a far ring to 300 m, and walks the camera along the route from the spawn over the bridge to the keep gate at 5 m/s.
The recipe does it three times into `target/budgets/native.jsonl`, the first with `--recook`.
Then `budgets check --only native --native target/budgets/native.jsonl --all` takes the median over the three runs of the worst hitch and of the 95th-percentile frame,
and holds them to the `native` section of `budgets.ron`.
A walk that opened no hitch window counts as passing.

This is milliseconds on one workstation, so CI never runs it.
`budgets check` without `--native` prints "native spikes: not measured in this run" and checks nothing in that section.
The ceilings are the measurement plus 100 %, and the hitch ceiling is at least 33.3 ms.
Rewrite them from a fresh run with `target/release/budgets propose --only native --native target/budgets/native.jsonl --write`.

On the workstation that wrote them, an RTX 4090 over Vulkan drawing 1280 by 800 offscreen,
each walk ran 2,965 frames and the median frame was about 4 ms.
The worst hitch of the three walks was 5.2, 5.1 and 5.7 ms, and the 95th-percentile frame 4.8, 4.7 and 4.9 ms.
That is the view `world-frames` draws, with its own sun and sky, and not the game's;
the walk runs neither the game's day cycle nor its storm.

### Looking at it

`just slice-tour` runs the content step and writes the tour's 69 1280 by 800 stills into `target/slice/tour`, headless, in the default look, `soft`,
and `integration-game --shot NAME --screenshot PATH` takes one.
`just slice-tour` runs without the play layer, and takes about a minute and a half once the content is cooked.

A preset as its first argument takes another set into `target/slice/<preset>`.
`just slice-tour looks` takes the tour in `plain`, `soft` and `heavy`:
`<still>@<look>.png` for each, and `<still>.compare.png`, the three side by side left to right, 3840 by 800.
`air` and `lens` take their own stills in each look, as the next section says.
`--shots a,b` narrows any of them to the stills named, and wins over the preset's own list.
`--look NAME` takes the plain tour in one look.
A still turns on its look before it is placed and waits for the pipelines the new tonemapper needs.
A still settles the particles for six seconds of `AshlarClock` once its pipelines are ready and holds the clock there,
so its particles, its grain and its fires' flicker are the same on every run however long it waited.
Trees still sway by Bevy's own time, so a still with a tree in it can differ between runs.
`cargo run --release -p integration-game -- --play-tour DIR` writes the play layer's eight, with the HUD drawn.
They are for a person or an agent looking at the settlement, and no test reads their pixels.

### Iterating on looks

Green tests say a room is walkable and within its budget.
They do not say it reads as lived in, and a whole tour takes long enough that a bare room is found late.
Three tools put that in front of you in seconds.

`just populated` measures how full every room, yard, the common and each street is, with nothing rendered:
floor area, things on the floor per square metre, the share of wall that carries something below 2 m,
the longest empty run of wall, the furniture surfaces that hold something, loose and merged things, and triangles and bytes.
The figures come from the houses the content step itself builds, so they cannot drift from what is cooked.
`--only house-stone` measures one house in about two seconds, `--json` prints rows for a script, and `--no-cook` leaves out the two costs.
`examples/integration-content/tests/populated.rs` holds a floor under each household's rooms of each kind, set at what they measured less a small margin, so a room that gets barer fails `cargo test`.

`just look stone-kitchen,hearth` is the loop for one room.
It builds the content step and the game, cooks again only the houses the shots stand in, takes the shots into `target/slice/look`,
and writes `<shot>.before-after.png` beside each, the accepted still on the left.
`--look heavy` and the other game flags pass through.
With nothing to compile and the house in the content cache it takes about five seconds for one indoor shot.
A change to the house's dressing costs its compile and its cook on top, about 25 seconds for the stone house,
since a house's bake runs on one thread.
A shot outdoors runs the whole content step, about 8 seconds warm.
`integration-content --only house-stone` is the cook it uses, and writes the same bytes for that house as the whole step.
It leaves every other file as the last whole step left it, the house's yard included, so `just slice-tour` before accepting anything.

`just stills-accept` copies the tour in `target/slice/tour` to `target/slice/accepted`, which `just look` and `just stills-diff` compare against.
It lives under `target/` and never in git.
`just stills-diff` takes the whole tour again and compares each still with the accepted one by `capture::repeat`, the measure `just lens-repeat` holds two runs to.
It lists the stills past `capture::REPEAT_CEILING`, the missing and the new ones,
and writes `target/slice/tour.diff.png` with the most changed, accepted beside new at half size; `--top N` takes more.
A tour taken again moves cloud, smoke and the resolve's noise, so about forty stills pass the ceiling's 400 pixels with nothing changed.
No pixel in those moves more than the ceiling's summed 24, and the list puts them after the stills where one does.
A moved or missing thing moves its pixels by far more, and leads.
It is a report and not a gate: it fails only when a still fails to render.

### The air and the lens

The haze, the fires, the smoke, the dust and the camera's lens have checks of their own, all on this machine's GPU and none in CI.

`just slice-flicker` counts the sun's shadow flicker in the sunlit room, on consecutive frames as the eye sees it.
For `sun-patch` and `beam` it settles the shot, pauses `Time<Virtual>` and holds `AshlarClock`, so sway and every other clock stop but the day.
The day then moves one frame of the slice's day each frame, `capture::FLICKER_WARM` (64) frames to let the temporal resolve settle,
and five consecutive frames are taken while it keeps moving.
Two held stills would not do under a temporal filter: the filter's history is what the eye sees, and only frames drawn one after another carry it.
A pixel whose summed change over red, green and blue is over 30 counts, windows included,
and the shot's count is the most any of the four neighbouring pairs changed.
The run starts in `plain`, which `Options::start_look` gives a `--flicker` run unless `--look` says otherwise,
because the ceilings were measured there: haze lays light over the dots and lowers the count.

Three things fail it.
A shot over its ceiling in `capture::FLICKER_CEILINGS`, 110 pixels on `sun-patch` and 123 on `beam`, and 123 on any other; `--flicker-ceiling N` sets one for all.
Any changed pixel in `capture::SHADE_BOXES`, the rectangles of each shot where no sun can land, reported as a shade fault of its own:
the far wall left of the window and the floor before it, where the seam along the top of the window wall once threw three blobs ([ADR 0018](../adr/0018-a-lens.md)).
And a pair over `capture::FLICKER_STEP`, 5,000 pixels, reported as a step of the whole frame and never dropped;
such a step was bloom missing for a frame while the film pass was not ordered after it ([ADR 0016](../adr/0016-air.md)).
So the recipe counts a second time in `soft`, into `target/slice/flicker-soft`, under the same ceilings.
It writes `<shot>.flicker.png`, the difference times six, and `flicker.txt` into `target/slice/flicker`.

Under the lens it measured 54 to 88 on `sun-patch` and 46 to 98 on `beam` in `plain` over nine runs, and at most 28 on each in `soft`, with no shade fault and no step.
`--lens none` counts the frame without the lens: 406 to 464 and 162 to 313.
The worst `beam` counts are a blob in a tree canopy through the window, since the trees sway by Bevy's own time until the check stops the clock.

`just lens-ghost` counts what the temporal resolve smears, into `target/slice/ghost`.
`ghost-door` swings the cottage door open on its drive and takes the frame as it passes half open, `ghost-turn` turns past the green at 90° a second for a quarter of a second, and `ghost-motes` lets the motes drift in `soft`.
Each then stops every clock, resets the history a frame later, and takes the same state held after `RESOLVE_FRAMES` (64).
A pixel whose summed change is over `GHOST_THRESHOLD`, 60, counts, and `GHOST_CEILINGS` are 1,425, 2,865 and 260, the first measurements plus a quarter.
What it measures is mostly the softness of an edge in motion against a settled one; a trail behind the leaf would add to it. It has not been shown to catch a trail, and the swaying trees were most of `ghost-door`'s count before the clock was held.

`just lens-repeat` takes five indoor stills twice in `soft` and compares them with `--compare`.
It fails on a still only one run wrote, or on one that differs past `capture::REPEAT_CEILING`: more than 400 changed pixels, or any pixel whose summed change is over 24.
On the frame a shot is ready the capture moves the virtual clock to the next whole turn of its wrap, so the trees stand the same.
On the frame after it moves Bevy's `FrameCount` forward to the next whole 1024 and resets the history, then waits 64 frames before a temporal still,
so the jitter, the haze's dither, the shadow rotation and SSAO's noise run the same sequence every run.
The count goes forward and never back to 0: Bevy's mesh preprocessing reads a piece's previous transform only on the frame whose count it was written at, and a count that comes round again hands the resolve stray motion vectors.
Two runs still differ by a few hundred pixels at most, nearly all by one level, 297 pixels and a summed 14 on one edge pixel at worst over sixteen pairs; without the lens a still repeats exactly ([ADR 0018](../adr/0018-a-lens.md)).

`just slice-cost lens` times `beam`, `hearth-fire`, `chimney`, `green` and `stone-kitchen-night` for 300 frames with `--lens none` and then with the parts named, `all` by default,
into `target/slice/lens-cost/time.jsonl`, each line with the lens it drew. `just slice-cost lens temporal,shadows --size 2560x1600` times two parts at a larger size.
`just slice-tour lens` takes the lens's stills in all three looks into `target/slice/lens`.

`just slice-tour air` takes the six air stills, `beam`, `motes`, `hearth-fire`, `candle`, `chimney` and `chimney-storm`, in each look into `target/slice/air`.
Each settles the particles for six seconds first, so `beam` and `motes`, which have no tree in their windows, come out byte for byte the same on every run;
`hearth-fire` and `candle` look through a window at a swaying tree and do not.
They are for the eye: a beam in `soft` and `heavy` and none in `plain`, with the view through its window clear, dust in the beam, a fire with sparks, a candle, and two plumes upright by day and leaning in the storm.

`just slice-cost air` times four shots, `beam`, `hearth-fire`, `chimney` and `green`, for 300 frames each with the air off and then on,
into `target/slice/air-cost/time.jsonl`: the median and 95th-percentile frame and each GPU span's median.
Bevy's volumetric pass records no span, so the haze's cost is the difference between the two runs.
At 1280 by 800 the frame is bound by the CPU on a desktop GPU; `just slice-cost air --size 2560x1600` draws it larger.

`just draw` ends with `crates/ashlar-bevy/tests/air.rs`, six studios each with a dark box room, a window and a sun.
`the_gpu_simulation_is_the_cpu_mirror` runs four effects 240 steps and reads the pool back against `particles::sim::step`: the same slots alive, positions within a millimetre, ages within 1e-5 s.
`no_sun_scatters_where_a_wall_has_no_opening` in `examples/integration-game/tests/air.rs` is ignored too, and runs the game itself:
`cargo test --release -p integration-game --test air -- --ignored` takes two views of a wall with no window at 13:00 in `heavy`, with the air on and off, and fails if the haze brightens more than 3,000 pixels.
It needs the cooked slice. It is the check for the sun coming through solid geometry, which it did while rooms the portal culler hid cast no shadow.

The others hold dust brighter in the beam than in the shade, a beam in haze with the shaded wall unchanged within 2 %,
no lamp's haze through a wall, no hard line where smoke meets a wall, and particles drawn on an adapter held to the browser floor.
Two of them run again under TAA: a window's beam in haze, and no lamp's haze through a wall, leaving out the pixels on a hard edge, which the jitter moves by up to 24 codes between two captures.
`ASHLAR_AIR_DUMP=<dir>` writes each capture as a PNG.

`just draw` then runs `crates/ashlar-bevy/tests/temporal.rs`, the lens's GPU cases.
`a_door_swinging_under_taa_leaves_no_trail` turns a box on a hinge at 1.5 rad/s and holds the moving frame against the same angle held with the history reset, under a ceiling of 1,325 changed pixels; with a cooked piece's previous position taken as its current one it fails.
`a_mote_drawn_after_the_resolve_keeps_its_light` holds the dust's added light under TAA to at least 0.8 of the same frame without; drawn in the transparent phase it keeps a third.
`the_sun_penumbra_widens_with_distance_and_not_at_a_cascade_bound` reads a wall's shadow 1 m and 8 m from its foot and either side of the first cascade's bound, on a sun ten times wider than the real one, and fails on Bevy's own sun call.
`a_closed_room_takes_no_sun_through_its_seams` lights no pixel inside a room of separate pieces with a one-faced lining, which Bevy's culled pieces let 32,188 pixels of sun into.
Two cases of the same file run on the noop device in every `cargo test`: the particles of a temporal view are filed after the resolve, and each shadow patch finds its line once in Bevy's own shader text.

## The station

The template's second place, [the station](integration.md#a-second-place-the-station), has checks of its own, because a place with no ground and no sun fails differently.
`integration-content` holds the content and `tools/web-probe` and `integration-game` hold what reads it.

- **Sealed rays.** A room is sealed if rays cast from it hit something solid in every direction but through a viewport.
  `tests/station.rs` casts 1,024 from each of the hab's seven rooms, and `tests/station_ends.rs` and `station_works.rs` do it again from the dock's, the bridge's and the works' rooms with every built section and the hull meshed together.
  A gap at a junction or a hull cover that stops short shows up here.
- **No way out.** `no_ceiling_and_no_viewport_lets_a_walker_out` holds that every room's hub and the corners of its ring have a proxy at roof height, that every outer viewport's reveal is solid, and that the gap a plan's window cut leaves round the liner is closed.
- **Junctions.** `no_seal_is_left_between_two_built_sections` holds that a seal stands only where the neighbour is not built, and `the_airlocks_two_doors_close_two_different_portals` holds that the interlock has two portals to work with.
- **Full rooms.** `STATION_FLOORS` in `tests/populated.rs` holds the 14 rooms to 85 % of what `just populated --place station` measured, in the houses' terms: things a square metre, the share of the wall that carries something, the surfaces dressed and the longest empty run.
  The dock's collar and the works' corridor hold nothing by design, and are listed so a room cannot go unmeasured.
- **The walk.** `tools/web-probe/tests/station_walk.rs` has four tests.
  The first is in the normal suite and holds the game's landmarks and the airlock panel's and bulkhead's positions equal to the content's.
  The ignored ones walk the collar to the bridge through every room with the airlock's interlock kept, hold every doorway shut against the walker and open for it, and hold the jump:
  no top a walker can reach by any chain of jumps from the deck is above 1.25 m, nor above the step height outside every room.
  `just slice-check` runs them after the settlement's.
- **Cooks.** The release test in `tests/station.rs` cooks the station at one job and again at three, compares the bytes and holds the budgets.
- **Shimmer.** `just station-flicker` counts the changed pixels in `station-corridor` and `station-viewport` in `plain`, and both are held at 150.
  `just station-ghost` takes the hab bulkhead sliding open, and `just station-repeat` takes three stills twice and fails if they differ past the repeat ceiling.
- **Budgets.** `just budgets` and `just budgets-propose` take both worlds' chunk files, and `just spikes` walks the station three times.
  The station's chunk ceilings are the measurement plus a tenth, not the design's; [ADR 0020](../adr/0020-a-station.md) has the figures.

The fixes after the first review show what these catch.
A roof and a viewport's liner had no collider, so `station_jump` found a head above the ceiling; the same test found a 4 cm slot beside the liner that a capsule cannot use but a proxy should not leave open.

## Generated buildings

The acceptance test of `ashlar::layout::generate` meshes each generated building and holds three things.
No two faces fight for depth anywhere in it, with `coplanar_overlaps()` unfiltered.
The room graph read from the meshed portals and the declared rooms reaches every room from the one street door, across storeys.
And straight up from the middle of each stair's first flight, nothing of the floor above or the ceiling below is in the way.
It reads the building the mesher produced, so a door the plan dropped or a stair that lands in the wrong room fails it.

```sh
cargo test -p ashlar-manifold --test generated_buildings -- --test-threads=1
cargo test --release -p ashlar-manifold --test generated_buildings -- --ignored --test-threads=1
```

The first runs 48 seeds and took about 22 seconds in a debug build.
The second is the ignored sweep of 300 seeds and took about 42 seconds in release.
One building meshes at a time, which is why both pin the test to one thread.
The solver may refuse up to a twentieth of the lots it is given and the sweeps allow that; both runs built every seed.

The rest of the stage's tests need no kernel except where they say so.
`crates/ashlar-manifold/tests/footprint_roof.rs` meshes twenty roofs and the seeds that once fought, and requires each closed with no coplanar pair.
`crates/ashlar-manifold/tests/floorplan_polygons.rs` meshes five polygon plans and shoots rays through their walls to catch a missing mitre,
and `examples/showcase/tests/villa_plan.rs` meshes the villa's plan with no pair filtered out.
`examples/showcase/tests/parametric.rs` holds the street scene, and `corporate_grammar.rs` holds the tower's recipe bit for bit against the hand-written ring.

## Glazing and houses

A pane, a leaf and a furnished room are tested at four depths: the data, the shader's pipeline, the mesh and the walk.
`crates/ashlar-surface/tests/glazing.rs` refuses each glazing field by path, refuses the profiles a pane cannot be drawn with, and holds that a library with no glazing serialises as it did.
`crates/ashlar-bevy/tests/glazing.rs` holds a glazed definition premultiplied and unmasked, the reflectance conversion, no shadow, one glazing branch and no new binding in the WGSL, and that the pane's smudge reads the albedo map and nothing else.
That last one reads the shader's text, since a draw test would see a difference of about 0.03, inside its lighting spread.
`crates/ashlar-bevy/tests/webgpu_limits.rs` adds a glazed surface and asks for `BLEND_PREMULTIPLIED_ALPHA`, so `just webgpu` holds the pane's pipeline to the browser floor and writes it as WGSL.
`crates/ashlar-bevy/tests/portals.rs` holds the culler on L rooms: a camera in the notch is outside, and a room seen through a window stays drawn.

Two GPU cases are in `crates/ashlar-bevy/tests/draw.rs` and are ignored, like every draw test, and `just draw` runs them.
`a_glazed_pane_shows_what_is_behind_it_from_both_sides` puts a red box and a green box behind a pane and holds what comes through, and `a_glazed_pane_lets_the_sun_onto_the_floor` holds the pane's missing shadow:
the floor is 79 times as bright as under a roof.
Both go through the cooked spawn path, since Bevy draws a premultiplied material into the shadow map and only the plugin's `NotShadowCaster` lets the sun through.

`crates/ashlar/tests/floorplan_dress.rs` holds the leaf on its hinge, the limit a wall refuses, the far pane and the bars, and that a plan with no dress builds the recipe it built before, by a hash of the RON.
`crates/ashlar/tests/{furnish_vocabulary,furnish,houses}.rs` hold the vocabulary, the placer and the houses:
no footprint crosses a wall, a swing, a corridor or a window's stool and curtains, every approach point is free floor, required items go in when the room is big enough, a rug lies under its table, a window slides within its bay and no further,
every bay has a window or a blind, and a leaf swings away from the root.
The furnishing tests build the keep-outs themselves from the report and do not trust the placer's own.
`crates/ashlar-manifold/tests/floorplan_dress.rs` meshes a fully dressed plan, and `dressed_houses_mesh_clean_and_reach_every_room` in `generated_buildings.rs` meshes twelve seeds of each size, dressed and furnished, with `coplanar_overlaps()` unfiltered.
`examples/showcase/tests/{household,windows}.rs` hold the catalogue's parts, the four houses and the cottage's and keep's panes.

```sh
cargo test --release -p ashlar-manifold --test generated_buildings -- --test-threads=1
cargo test --release -p integration-content -- --include-ignored --test-threads=4
cargo test --release -p ashlar-web-probe --test slice_walk -- --include-ignored --test-threads=1
```

The slice's own tests are in `examples/integration-content/tests/houses.rs` and `examples/integration-game/tests/slice.rs`.
`each_house_costs_what_the_design_allows` cooks the four houses and holds each to 313 near pieces, 115 far, 8 joints, 60,000 triangles and 1.23 MB, a tenth over the worst house; it is `#[ignore]`d and wants a release build.
`every_ceiling_proxy_stays_inside_its_house`, `no_near_pane_is_interior_mapped` and `the_ivy_conforms_to_its_houses` mesh the houses and are not ignored.
`examples/integration-game/tests/lights.rs` holds the lights: the budget (`room_lights_keep_to_their_budget`), the exposure, a pendant at its bulb with a shade that casts nothing, the stair's light under its pendant,
hidden rooms dark inside a house and from outside it, no unshadowed light reaching the camera's room through a wall, the nearest rooms seen from the street casting shadows,
a window's light stopping at its room's far wall, and the spot and the point swapping when a look changes.
`tests/slice.rs` holds the looks: `F4` steps and wraps, `soft` is the default, `plain` keeps the old tone, every look blooms by night, there is no fill light, a storm dims the sun and drops its shadow,
windows glow by night only, haze thickens with the look, and the tour takes each still in each look.
`tools/web-probe/tests/lights.rs` reads the cooked houses and holds that every room has a pendant and a light, each bulb hangs `LAMP_DROP` under its ceiling, and the fire and flame offsets match the catalogue; it reads the shared cook under `target/budgets/slice/assets` and cooks its own when that has no houses.
`crates/ashlar/tests/halls.rs` holds that 85 per cent of the halls of the generated houses, seeds 0 to 47 of every size, are rooms, 2.4 m across with an aspect of at most 2.2 (125 of 144 today), and that the slice's three two-storey houses are,
`the_slice_palette_is_muted` in `settlement.rs` holds every tuned colour darker than the showcase's, and the plaster at smoothness 0.55 with damp, and `the_green_s_lamp_post_glows_warm` holds the post's glow to the lamps' bound.
The renderer's GPU cases, `#[ignore]`d and run by `just draw`, hold the bounce on a shut-in wall and not on an open one, `window_glow` and `mapped_room_light` at zero, and the film's corners and centre.
`the_view_asks_for_the_desktop_frame` holds the camera the browser draws too: `Hdr`, SSAO, the prepasses, the generated environment map, bloom by day in `soft`, and three cascades to 150 m;
`the_room_lights_are_the_desktop_budget` holds 28 room lights and three shadow units.
`the_walker_enters_every_room_of_every_house` in `slice_walk.rs` walks the cooked houses, grounded on every step, through every room, with the library's doorstep; the shut front doors stop the walker.
It is `#[ignore]`d with the other walks and runs in `just slice-check`, as `tools/web-probe/tests/slice_jump.rs` does.

Nobody has run the GPU cases in a browser, and the pictures were looked at once each: the cooked houses' stills in `--tour`, the cottage's in the preview.

## Sculpted solids and ivy

A sculpt is tested in the domain, in the kernel and in the showcase, and ivy in its crate and over the showcase's buildings.
`crates/ashlar/tests/sdf.rs` needs no kernel: it checks the sign and the zero set of every primitive,
that a smooth union is never above the hard union, that the field's bounds hold at sampled points inside, and metres outside for thin ellipsoids under a wide blend and a displacement,
the validation paths, the RON round trip and the ladder.
`crates/ashlar-manifold/tests/sdf.rs` meshes sculpts and holds them closed by welding positions at 1e-5 m and requiring every directed edge once and its reverse once,
then a cut, a cutter, a merge group, the ladder and determinism;
`a_sculpt_meshed_alone_meshes_at_every_edge` meshes the showcase beast at every 2 mm from 0.024 to 0.072 m.
`examples/showcase/tests/carving.rs` holds the gargoyle closed and bored, fused into the parapet and baked down the ladder.

`crates/ashlar-organic/tests/ivy.rs` grows ivy over hand-built hosts: a wall with a window, an overhang, a column, a corner box, a wall with a ledged plinth and a string course, and a slot.
`examples/showcase/tests/ivy.rs` grows it over the stone keep, the timber cottage, the villa and the stone bridge, with one test each so they can run apart.
Every stem and leaf vertex of every level is checked against the host by lattice rays, and "inside" is a vote of back faces among axis rays.

```sh
cargo test -p ashlar --test sdf
cargo test -p ashlar-manifold --test sdf
cargo test -p ashlar-organic --test ivy
cargo test -p ashlar-showcase --test carving --test ivy
```

The showcase tests mesh a building with the kernel, so they are heavy; run them with `--test-threads=4` or fewer.
They run in no gate beyond `cargo test --workspace`.

## Things

Things are tested at every layer they pass through: the grid in the domain and the kernel, the cloth in its crate, placement with no kernel at all,
the families in the showcase, the runtime headlessly and on the GPU, and the dressed houses in the template.

- `crates/ashlar/tests/grid.rs` refuses every bad grid by its path, closes a 4 by 4 sheet and a shell outward with every edge used twice, checks the rest UVs and subsampling, and coarsens a grid down a building's ladder.
- `crates/ashlar-cloth/tests/drape.rs` drapes a 0.6 m sheet at 5 cm for 60 steps: the same bytes twice, nothing deeper than a quarter of the thickness in a box, a field or a capsule, no edge past 1.15,
  a pinned edge where it was pinned, a gathered edge in pleats with the sheet's area kept, two fold layers apart, a thickened sheet that does not cross itself, and every refusal by path.
  `the_solver_loop_calls_nothing_that_rounds_differently_elsewhere` reads the solver's own source for `mul_add`, trigonometry, `powf`, `exp` and hash maps.
  `the_reference_blanket_drapes_in_under_0_8_s` is `#[ignore]`d and timed in release.
- `crates/ashlar-cloth/tests/cushion.rs` holds a cushion closed and not crossing itself, its seam path on its seam, its middle as thick as asked, a tuft and a dent as deep as asked, and the pillow and mattress under their triangle figures.
- `crates/ashlar-manifold/tests/grid.rs` meshes a drape and a cushion as closed solids, cuts and unions them with the rest UVs kept, refuses a sheet that crosses itself, and rounds every edge of a `rounded_box`.
- `crates/ashlar/tests/things.rs` validates thing references and socket surfaces by path, holds a recipe with neither to the bytes it wrote before, and round-trips version 5 and refuses version 4.
- `crates/ashlar/tests/filleted.rs` holds a filleted spine tangent at its arcs and refuses a corner that needs more than half a leg.
- `crates/ashlar-cloth/tests/hang.rs` holds each `Hold`, the retry ladder (a later rung answering where the first fails) and every refusal under `hang`.
- `crates/ashlar-things/tests/{arrange,dress,apply}.rs` use box families and no kernel.
  `ids_stay_put_under_unrelated_changes` dresses twelve houses, then again with a rule for another host added first and a hand placement in another room, and compares 2,206 placements' ids, requests and poses.
  `check_refuses_a_thing_on_a_door_approach_a_swing_and_a_band` tries every keep-out quad of those houses.
  `an_instanced_thing_is_drawn_at_the_size_it_was_arranged_with` holds every rule-placed thing's drawn bounds to the footprint of its request within 1e-9, and fails if the fold to variants moves after the arrangement.
  `a_centrepiece_slides_along_the_middle_past_what_is_in_its_way` holds the table's jug and bowl.
- `crates/ashlar-things/tests/{pile,floor,clearance,household,run,lot}.rs` hold the placement machinery of [Populating a place](props.md#populating-a-place), with box families and no kernel.
  No piled thing overhangs what is under it, a lean touches its wall, `walkable` refuses a room that a thing cuts in two, a wall thing keeps off windows and stops under the ceiling,
  an id nested in another draws from its own stream, a run rakes to its grade and steps past it, and a yard thing stands on its ground.
  Each is checked by breaking the code once: the support rule, a lean 1 cm off its wall, `walkable` blind to obstacles, `ThingId::prefix` back at the first `#`.
  `apply.rs` also holds that an indoor and an open placement make two files, that an exposure's class is cooked into the file's ladder, that a twin is written at its suffix path, and that a merged thing on a loose host is refused.
- `crates/ashlar-content/tests/things.rs` writes each thing file once with its metadata, its levels' shadows and its collision file, and replays it from the cache.
- `crates/ashlar-material/tests/things.rs` holds what each of the eleven graphs must show on its 512 bake, and bakes each twice to the same bytes.
- `crates/ashlar-material/tests/populate.rs` does the same for the eight graphs of the places things stand in: each bakes the same twice and tiles across its seam in every selector setting, and compiles as a shader within eight images; withies read as rounds, straw runs along U, rope strands follow the lay, drystone voids are darker than its stones and the two atlases have eight distinct cells with a margin of their own.
- `crates/ashlar-bevy/tests/things.rs` spawns, shares, despawns, respawns, skips, scales, culls and tags loose things headlessly, and refuses a version 4 thing file.
- `examples/showcase/tests/things.rs` makes every family at twelve seeds and every state twice to the same part, meshes each closed at every level of its class under the class's ceilings,
  holds its footprint to its drawn bounds and its sockets on it, tells twelve books apart, holds a bed's cloth within the solver's limits, and, in `a_beds_cloth_as_made_keeps_out_of_the_mattress_the_rails_and_the_sheet`, the tessellated cloth of a made and a slept-in bed at five seeds out of the mattress, the rails and the sheet, and dresses the four village houses with no coplanar overlap and nothing on a floor.
- `examples/showcase/tests/things_{household,outdoor,keep_scifi}.rs` hold each family file's own behaviour.
  `things_outdoor.rs` runs every fence style over level, raked and stepped ground and holds that a bay stops a walker between its posts, that a gate leaf keeps its foot between 0 and 0.1 m over the ground it swings across, and that a picket keeps its pitch.
  `populated.rs` meshes the four gallery scenes closed within budgets and holds that the hand-dressed cottage, keep and keep yard keep clear of doors and furniture.
  `parametric.rs` holds every village room walkable after dressing, no two things past 2 mm into each other or past 5 mm into a wall, a household's occupation showing in its rooms, and the same placements twice.
  `household.rs` holds `the_furnisher_places_what_it_placed_before` against a record of 191 pieces in `tests/data/furnished.txt`, which `RECORD_FURNISHED=1` rewrites.
- `examples/showcase/tests/household.rs` holds that the table and the bookcase wear `furniture` and not `timber_frame`, and `tests/materials.rs` that the earthenware glaze crazes in cells under a centimetre.
- `crates/ashlar-world`'s `a_composed_world_keeps_each_buildings_loose_things_under_its_prefix` holds that composition keeps loose things.
- `examples/integration-content/tests/things.rs` holds the template's dispositions, rooms and chests, that every stacked thing rests on the one below within 2 mm with the largest at the bottom, that a laid table has its jug and bowl, and its `#[ignore]`d release test, which `just slice-check` runs, each room's cost and two cooks to the same bytes.
- `examples/integration-content/tests/yards.rs` holds each yard the same twice, each lot fenced with a gate on its spur, no fence or thing on a road, a spur or a tree, every yard thing on its ground, and each yard dressed as its household; the terrain and scatter unchanged by the yards; and, `#[ignore]`d for release, each yard's cost.
  `tools/web-probe/tests/slice_walk.rs` walks the settlement with every structure's loose things in its world, and reaches each gate and opens it.
- `examples/integration-game/tests/play.rs` takes a loose book, respawns its building and finds it still gone, reads the journal, and opens a chest's lid with its panel.

```sh
cargo test -p ashlar --test grid --test things
cargo test -p ashlar-cloth
cargo test --release -p ashlar-cloth --test drape -- --ignored
cargo test -p ashlar-manifold --test grid
cargo test -p ashlar-things -p ashlar-content
cargo test -p ashlar-bevy --test things
cargo test -p ashlar-showcase --test things
```

The showcase's test meshes 86 families at many seeds and levels, so run it with `--test-threads=4` or fewer.
Each test's family loop runs on at most four threads of its own, or `THINGS_TEST_THREADS`, so the harness's threads times that is what the machine carries.

`crates/ashlar-bevy/tests/instancing.rs` is the GPU case, `#[ignore]`d like `just draw`'s:
200 roots of one thing file drawn offscreen, with the opaque phase's bins counted, plain, with an override on every root, and with every other root on a second library.

```sh
cargo test -p ashlar-bevy --test instancing -- --ignored --test-threads 1
```

It last measured two bins of 200, two bins of 200, and four of 100.
A bin that splits per entity would mean the instanced dispositions cost a draw a thing, and the slice's tableware should be merged instead.

`just things-gallery` renders every family close, its turns, a raking still, twelve seeds, its states and its levels in wireframe, into `target/things-gallery`,
with `manifest.tsv` holding each family's triangles at each level for its default and its worst seed.
Nothing reads the pictures; it is for a person checking a family against the design's fidelity checklist.
`tools/web-probe/budgets.ron` holds a chunk's `things` and `thing_bytes` and the scenes `things-village` and `things-scifi`, and `just budgets` checks them.

## The browser smoke test

`tools/web-probe/smoke.mjs` opens a browser build in headless Chrome on WebGPU,
and fails a scene that logs `Quitting the application`, panics, raises a WebGPU validation error,
loses its device, finds no adapter, fails a download, or does not know the scene it was asked for.
A scene also has to fetch its cooked file and at least one map, draw, go quiet on the network,
and then keep drawing and submitting work for 20 frames, which get a deadline of their own.
Each scene's screenshot is kept, but headless Chrome puts no WebGPU canvas into a screenshot,
so the check that fails a frame one colour covers more than 90 % of is off unless `--flat-check on`;
the queue's submits after loading are what says the app is still drawing.
It measures nothing; `probe.mjs` does that, on a real GPU.

```sh
cd tools/web-probe && npm install && cd ../..
just site
just web-smoke
```

`just site` builds both halves the test serves: trunk's output in `target/web/dist`
and the content step's files in `target/web/assets`.
`just web-smoke` runs on SwiftShader's WebGPU, Chrome's CPU adapter, as CI does,
and SwiftShader is below the browser floor: it lets a shader read 16 textures and write 4.
So it opens `interior` as a phone at a device pixel ratio of one, asking for the handheld tier, which must draw,
and `stone-bridge` asked for as refused (`stone-bridge:refused`).
A refused scene passes when the page check's message shows within 30 seconds and names the adapter's two numbers,
the app never starts, and no module download starts after the refusal.
Trunk's preload starts one before the check runs; the result notes it and does not fail on it.
`--scenes` names others from the demo's catalog, with `:phone` for the phone and `:refused` for the refusal,
`--angle vulkan` runs on this machine's GPU instead, and `--app slice --dist target/slice/dist` opens the template game.
A screenshot and the console of each scene go to `target/web-probe/smoke/`.
