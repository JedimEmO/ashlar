# ADR 0015: The browser is WebGPU

Status: accepted, 2026-11-19.

Status note, 2026-11-19, [ADR 0016](0016-air.md): the haze and the particles it left room for are built, and the limits test holds Bevy's volumetric pass and the particle pipelines to both tiers.
Status note, 2026-11-21, [ADR 0018](0018-a-lens.md): the slice's camera has a motion-vector prepass, so a cooked surface samples 19 of 24 textures.
Samplers stay at 14 of 16, because ashlar's soft shadows read the shadow map with `textureLoad` and take no sampler.
The limits test's soft-shadow row is now "headroom: Bevy's experimental PCSS samplers, which ashlar does not use".

## Context

Until this record the browser builds ran on WebGL2, and the workspace kept two render paths to do it.
The template had a `Profile` enum, `Desktop` or `WebGl2`, which every plugin read:
one cascade instead of three, no `Hdr`, no screen-space occlusion, no environment map, no bloom,
8 shadowless room lights instead of 28 with shadows, and buildings that cut between levels instead of crossfading.
The web demo had a `WEBGL2` constant with seven readers, a brighter ambient for the fill light it could not have,
and interiors that cast no shadow.
The library carried the level counts of every bound map in its uniform, because GLSL ES 3.00 has no `textureNumLevels`,
and an `#ifndef WEBGL2` around water reading the prepass depth.

The test that held this, `just webgl2`, wrote every pipeline as GLSL ES 3.00 and held it to WebGL2's sixteen textures.
The desktop frame had already outgrown that budget.
A wall beside an environment map, SSAO and a depth and normal prepass samples 18 textures in its fragment stage,
so the browser could only ever draw a subset, and every new effect needed a second answer for it.
The effects the owner wants next are volumetric light, compute-shader particles and camera effects.
None of them has a WebGL2 answer worth building.

The owner's call was short: "cut webgl2 completely then, focus on feature parity and a simpler setup. then we get the features we want."

## Decision

The browser builds are WebGPU, and they draw what the desktop draws.
There is one render path; WebGL2 is not a fallback.

### One frame

`Profile`, `--webgl2-profile` and every `WEBGL2` constant and branch are deleted, with no shim.
The slice and the web demo in a browser have `Hdr`, SSAO, an environment map, three cascades, shadowed room lights, bloom and the film pass.
Both apps name bevy's `webgpu` feature and not `webgl2`, so the GL backend is not compiled into the module at all.
`Bands::Auto` and `Bands::abrupt_on` are removed and `Bands::Crossfade` is the default:
WebGPU guarantees the 8 storage buffers per stage a crossfade needs.
The shader asks each map for its level count with `textureNumLevels`, and the uniform's `flags.y` and `flags.z` are unused.

The web demo keeps its handheld tier, because it is a phone tier and not a WebGL2 one:
no surface lattice or parallax, no multisampling, no shadow map, 16 lamps.
It fits WebGPU's guaranteed limits exactly, and needs one optional feature beside them, so an adapter that has it draws it.
Bevy's compute filter for the environment map wants 6 storage textures, which the guaranteed 4 do not give,
so on this tier the sky is filtered once on the CPU at startup (`browser::prefiltered_environment_light`) and the camera gets an ordinary `EnvironmentMapLight`.

### The browser floor

WebGPU guarantees 16 sampled and 4 storage textures per shader stage.
The full frame needs 18 sampled textures in the surface's fragment stage, 5 storage textures for Bevy's SSAO and 6 for its environment-map filter.
So the floor is WebGPU's guaranteed limits with two raised:

```rust
pub const BROWSER_LIMITS: WgpuLimits = WgpuLimits {
    max_sampled_textures_per_shader_stage: 24,
    max_storage_textures_per_shader_stage: 8,
    ..WgpuLimits::defaults()
};
pub const HANDHELD_LIMITS: WgpuLimits = WgpuLimits::defaults();
```

Both live in `ashlar_bevy::browser`, with `browser_features()`, the 16 optional features wgpu 29's WebGPU backend can ever report.
Limits are not all a tier needs. Bevy draws bloom into an `Rg11b10Ufloat` texture, and the slice and the demo both bloom by night,
and its SSAO samples an `R32Float` depth through a filtering binding. So each tier names its features too:

```rust
pub const FLOOR_FEATURES: WgpuFeatures = RG11B10UFLOAT_RENDERABLE | FLOAT32_FILTERABLE;
pub const HANDHELD_FEATURES: WgpuFeatures = RG11B10UFLOAT_RENDERABLE;
```

The handheld tier has no SSAO, so it does without `float32-filterable`.
Making bloom conditional on the feature instead would let one tier draw differently on different adapters, which is the subset this record removes.
24 leaves room for five more prepass textures; motion vectors for TAA would make 19.
8 is what Chrome 157 gave the RTX 4090 here, and no more is needed.
Samplers stay at WebGPU's 16, which no Chrome tier raises; the slice's surface uses 14, and Bevy's PCSS feature would have taken the last two (amended 2026-11-21: ashlar's soft shadows take none, see ADR 0018).

`crates/ashlar-bevy/tests/webgpu_limits.rs` holds every layout and pipeline the plugin builds to this floor,
on wgpu's noop device asked for exactly the floor and the browser's features.
wgpu-core validates a pipeline against the limits it was asked for, so a pipeline over the floor fails there and not in a browser.
The test also writes every ashlar shader stage through naga's WGSL writer with the call wgpu's WebGPU backend makes,
whose `.unwrap()` would panic in the page.
`just webgpu` runs it with and without `strands`, and CI runs `just webgpu`.
The test goes further than validation, because Bevy turns two of its passes off with a log line and wgpu refuses nothing.
On each tier's device, asked for that tier's features and no more, every camera the demo and the slice spawn must have an environment map in its own view,
and on the floor an SSAO pipeline that compiled and the five compute pipelines of the environment-map filter.
On WebGPU's guaranteed limits the filter must be absent, so a Bevy upgrade that lets it run there tells us the CPU-filtered light can go.
`the_frame_needs_every_floor_feature` takes each feature away in turn and expects the refusal, so neither constant is longer than it must be.
Raising the floor is a decision with its own record, never a test fix.

`held_to_browser(limits)` gives a game renderer settings that hold a native adapter to a browser's limits.
It keeps `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES` enabled, which a browser never grants:
Bevy 0.19 picks SSAO's `R16Float` storage texture from what the adapter says, and a device without the feature then refuses the pipeline.
So `held_to_browser` does not catch a format a browser cannot store or filter; the noop test does.

### The page checks before the module runs

`crates/ashlar-bevy/web/webgpu-check.mjs` is a Trunk initializer with a top-level `await`.
It checks for a secure context, `navigator.gpu`, an adapter (asked twice, because a fresh headless Chrome answers the first request with `null`),
and each limit and each feature of the floor the page asks for.
When one fails, it writes a message over the canvas and throws, so the loader never calls `init` and Bevy never panics for want of an adapter.
The page names its floors in `<meta name="ashlar-webgpu">`: the slice `full`, the web demo `full handheld`.
Below the full floor the demo offers a link to its phone quality, built from the visitor's own address with `quality=handheld` set,
so the scene and the hour they asked for survive. It is offered only when the adapter passes the handheld floor on limits and on features.
`the_page_check_demands_the_floor` fails when the numbers in the script and `BROWSER_LIMITS` disagree,
and when its `FEATURES` line is not the two Rust constants.

### One format a browser cannot name

wgpu's WebGPU backend has no mapping for `R16Unorm`, and the raw copy of the maps stores height in it.
On a device without `TEXTURE_FORMAT_16BIT_NORM` the plugin rewrites such an image as `R16Float` as it arrives,
before its first upload. A half float resolves 2^-11 near one, far finer than a parallax step.
The block-compressed copies carry no height map, so a desktop browser on the BC copy never meets it;
a browser with neither BC nor ASTC loads the raw copy, and so does the slice on a phone.

### What stays a browser difference

These are real browser differences, and the code calls them that:
the asset root and loading (`ASSETS`, `AssetMetaCheck::Never`), no command line, canvas sizing,
the map copy chosen at run time from the adapter's compression features (`MapCopy`), no threads,
and adapter limits lower than a desktop's, which the floor and the page check handle.

## Alternatives we did not take

- **Keep WebGL2 beside WebGPU.** Bevy 0.19 compiles with both features, and WebGPU wins at run time,
  but a browser without WebGPU then gets no adapter and Bevy panics. Keeping a real fallback is keeping the subset.
- **Hold the browser to WebGPU's guaranteed 16 and 4.** That means no SSAO and no generated environment map in a browser:
  a browser subset again, under a new name.
- **A `--webgpu-profile` flag in the slice in place of `--webgl2-profile`.** `held_to_browser` is there for a game that wants one;
  the template ships none, because the browser frame and the native frame are the same.
- **Keep `Bands::Auto` as an alias of `Crossfade`.** It would name a decision that no longer exists.
- **Never ship the raw copy's height to a browser.** It would split the content step by target for one format.

## What it costs

- **Some browsers see the refusal page.** 24 and 8 sit above WebGPU's 16 and 4.
  Chrome 157 gave this machine's RTX 4090 48 and 8 through Dawn's Vulkan backend, and SwiftShader 16 and 4.
  What Safari, Firefox and Android GPUs report is unknown, and it decides who can open the slice.
  The demo offers its handheld tier to them; the slice refuses.
- **Browser support is narrower than WebGL2's.**
  Chrome and Edge ship WebGPU on Windows, macOS, ChromeOS and Android 12 or later, Safari 26 on Apple platforms, and Firefox 141 or later on Windows and on Apple-silicon Macs.
  On Linux, Chrome has it on Intel and on NVIDIA under Wayland; the owner's Chrome on X11 with NVIDIA needs `chrome://flags/#enable-unsafe-webgpu`.
- **The module may still be fetched on a refused page.** Trunk's `<link rel="preload">` starts the download before the check runs.
  The cure is to drop the preload, which this record does not do.
- **A browser must also have two optional features**, `rg11b10ufloat-renderable` and, on the full tier, `float32-filterable`.
  Chrome and SwiftShader have both. A browser without one is refused with the feature named, and not left to load 40 MB and quit.
- **The handheld tier's light is filtered on the CPU**, about four million lobe weights for each of the two skies, once, on the main thread.
  Nobody has timed it in a phone's browser.
- **The full tier's frame time in a browser is unmeasured**, now with three cascades, night shadows, shadow-casting interiors and SSAO.
- **No pipeline cache on WebGPU**, so each material and camera combination compiles on first sight.
- `held_to_browser` keeps one native feature a browser lacks, as said above.

## What this does not do

- Volumetric light, compute-shader particles and camera effects. Nothing here stands in their way:
  a post pass costs the surface nothing, and each prepass texture is one more against the 24.
- A size pass on the module. The slice still carries most of bevy's `default`;
  its module is 42,920,330 bytes raw and 13,125,565 gzipped, built without the GL backend and with wasm-opt at `-Oz`,
  against 51,169,131 raw for the build with both backends and no wasm-opt level named.
  The two changes were not measured apart.
- A browser step in the gate. `just browser-check` runs headless Chrome on this machine's GPU, by hand.
- GPU occlusion culling, multi-draw-indirect-count, bindless textures, 16-bit normalised textures and threads, which wgpu's WebGPU backend cannot offer.

## Consequences

- `ashlar-bevy` gains `browser` (`BROWSER_LIMITS`, `HANDHELD_LIMITS`, `FLOOR_FEATURES`, `HANDHELD_FEATURES`, `browser_features`, `held_to_browser`, `prefiltered_environment_light`) and its `web/webgpu-check.mjs`.
  The four constants are in the prelude.
- `Bands::Auto` and `Bands::abrupt_on` are gone; a caller compares with `Bands::Abrupt`.
- The template loses `Profile`, `Options::profile_webgl2` and `--webgl2-profile`.
  `spawn_view`, `spawn_view_in` and `Look::{plain, soft, heavy}` take no profile, and `Looks` and `RoomLights` are `Default`.
- `just webgl2` is `just webgpu`, which ends by failing on any mention of WebGL outside the changelog, the roadmap's stage records and these records.
  `just browser-check` compiles every ashlar shader stage in Chrome's own compiler and draws both builds headless.
- `tests/web_limits.rs` is `tests/webgpu_limits.rs`, and `just draw` opens no adapter in a mode of its own.
- The smoke test runs on SwiftShader's WebGPU in CI: the phone scene must draw, and the full-tier scene must show the refusal with SwiftShader's numbers.
  Headless Chrome puts no WebGPU canvas into a screenshot, so its one-colour check is off by default and the queue's submits say the app draws.

## What was seen

On 2026-11-19, in Chrome 157 headless on this machine:

- Chrome's own compiler took all 1,687 ashlar shader stages the limits test wrote with `strands`, on the RTX 4090 through Dawn's Vulkan backend, with no error and no warning.
  That was before the review's fixes, which gave two cameras bloom and so changed the count; the stages were not compiled again.
- The slice loaded on WebGPU (`backend: BrowserWebGpu`, 48 sampled and 8 storage textures, the BC copy of the maps) and drew 121 frames after loading, with no validation error and no lost device.
  SSAO, the environment-map filter and GPU preprocessing all loaded.
- On SwiftShader's WebGPU, 16 and 4, the slice's page showed the refusal, the app never started, and the only module download was Trunk's preload.
- The web demo was not run in a browser after the change, and neither was the handheld tier's CPU-filtered light.
- The headless browser draws no WebGPU canvas into a screenshot, so a frame of one colour is not caught: a run is judged on its console and on the queue submitting work after loading.
- Bevy warns once per mesh layout that the default normal prepass expects vertex normals, which cooked meshes do not carry.
  Whether SSAO reads a useful normal there was not checked.
