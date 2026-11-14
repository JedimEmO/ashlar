# Testing and CI

This page says what checks the workspace, where each check runs, and what to do when one fails.
It is for anyone changing ashlar itself; a game that depends on the crates needs none of it.

Most of the suite runs anywhere.
Some of it needs a GPU, and the web build needs a browser,
and those two are where breakage has gone unnoticed longest:
a WebGL2 shader that would not compile sat in the tree until someone opened the demo in a browser by hand.
So the web build has checks of its own, and they run without a GPU.

## What runs where

| Command | What it holds | Where it runs |
| --- | --- | --- |
| `just ci` | formatting, clippy, the test suite, the WebGL2 checks, each configuration a game compiles, rustdoc, `cargo deny` | the `CI` workflow, on every push and pull request |
| `just webgl2` | every pipeline the plugin builds, written as WebGL2 GLSL; the real bind group layouts against WebGL2's limits | the `CI` workflow, on wgpu's noop device |
| `just budgets` | what the web demo and the world scenes ship, against `tools/web-probe/budgets.ron` | the `Web` workflow |
| `just web-smoke` | the built demo, loaded in headless Chrome | the `Web` workflow, on SwiftShader |
| `just draw` | fixed studios drawn offscreen, with assertions on the pixels; then the WebGL2 checks on the real adapter | a machine with a GPU |
| `just conformance` | the WGSL bake against the CPU bake, texel for texel | a machine with a GPU |

The tests behind `just draw` and `just conformance` are `#[ignore]`d,
so `cargo test` skips them and they run only when asked for.
Run them after a change to a shader, the emitter, the bake or the plugin's materials.

## The WebGL2 checks

A browser's WebGL2 compiles GLSL ES 3.00, which naga writes from our WGSL.
A shader that is valid WGSL can still be one naga cannot write that way,
or one whose bindings add up to more textures than WebGL2 allows in a stage.
Either fails in the browser only, and Bevy then quits the app.

`crates/ashlar-bevy/tests/web_limits.rs` catches both natively.
It opens Bevy's renderer at WebGL2's limits, spawns the surfaces and cameras a web build draws,
and writes every resulting pipeline through naga's GLSL ES 3.00 backend:
1,024 shader stages, or 1,082 with the strand wind shaders.

```sh
just webgl2
```

The renderer runs on wgpu's noop device,
which validates every bind group layout, shader module and pipeline as a real device would and executes nothing.
So the checks need no GPU, and both feature sets take about 40 seconds each in a debug build.
A layout over WebGL2's sixteen textures is still refused, because the refusal comes from wgpu's validation and not from a driver.
`ASHLAR_WEB_LIMITS_ADAPTER=1` opens this machine's adapter instead, which is what `just draw` does.

## Budgets

The performance work on the web demo and the world scenes is only worth something if it stays done.
`tools/web-probe/budgets.ron` holds a ceiling for every figure that work moved,
and `just budgets` fails when a change passes one.

```sh
just budgets
```

The recipe runs the web demo's content step cold into `target/budgets/assets`, timing it,
and cooks the world scenes the demo does not carry into `target/budgets/showcase` with `scene-stats`:
the villa, `metropolis-large`, `river-hamlet`, `river-kingdom`, `grove` and `alpine`.
Then it reads what both wrote.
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

The `Web` workflow runs the same check on a hosted runner, with the module included.
It prints the content step's time against its ceiling but does not fail on it (`--time-advisory`),
because the ceiling was measured on a workstation and a runner's cores are slower by an amount nobody has measured yet.

## The browser smoke test

`tools/web-probe/smoke.mjs` opens the built demo in headless Chrome on SwiftShader, Chrome's CPU renderer,
and fails a scene that logs `Quitting the application`, panics, loses its WebGL context,
fails a download, or does not know the scene it was asked for.
A scene also has to fetch its cooked file and at least one map, draw, go quiet on the network,
and then keep drawing for 20 frames, which get a deadline of their own.
Its screenshot fails when one colour covers more than 90 % of it,
which is what a frame with nothing on it but the clear colour and the panel looks like.
It measures nothing; `probe.mjs` does that, on a real GPU.

```sh
cd tools/web-probe && npm install && cd ../..
just site
just web-smoke
```

`just site` builds both halves the test serves: trunk's output in `target/web/dist`
and the content step's files in `target/web/assets`.
By default it opens `stone-bridge`, and `interior` as a phone at a device pixel ratio of one,
asking for the handheld tier so that tier's shaders compile.
`--scenes` names others from the demo's catalog, with `:phone` for the phone.
A screenshot and the console of each scene go to `target/web-probe/smoke/`.
