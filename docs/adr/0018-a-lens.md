# ADR 0018: A lens

Status: accepted, 2026-11-21.

## Context

The owner asked for three things by name: depth of field, soft shadows and lens effects.
Of the slice's look he had said "sterile ... I want it a bit... fuzzier",
and in Chrome he had seen "flickering light particles ... in sunlight beams".
[ADR 0014](0014-a-look-you-can-step-through.md) gave the slice its looks and cut a temporal filter, because the browser was WebGL2 then;
[ADR 0015](0015-the-browser-is-webgpu.md) made the browser WebGPU, and [ADR 0016](0016-air.md) gave it haze and particles.

The air pass halved the sun's flicker and left the rest.
`just slice-flicker` held two stills of the sunlit room one frame of the day apart, in `plain`,
and on the release binary of 2026-11-20 it counted 822 changed pixels on `sun-patch` and 708 on `beam`.
ADR 0016 named three levers left: a finer shadow anchor, the gap the sun leaks through, and a temporal filter.

We looked at the difference images before building anything.
Both shots showed the same three round blobs in a line down the wall opposite the window.
The sun comes in through the right-hand wall, and rays that leave that wall near the ceiling, above the window, land on the far wall a metre up.
A line of single shadow-map texels opening and shutting along the top of the window wall, filtered into round blobs, is exactly that picture.
Counted by region, the blobs were 529 of `beam`'s 708 pixels and 448 of `sun-patch`'s 822: 75 % and 55 % of what was left.
It is the seam ADR 0016 could not locate.

Bevy 0.19.1 ships most of what was asked, with three snags we read in its source.
Its depth of field and auto exposure run before the tonemapper through systems a crate outside Bevy cannot name,
so a pass before the tonemapper, as the film was, can only be ordered against them by luck.
That is the race that dropped bloom for a frame in the air pass.
Its soft shadows sit behind `experimental_pbr_pcss`, which binds two more samplers in every view, the last two of the sixteen WebGPU allows.
And its sun penumbra is measured in each cascade's own 0..1 depth, which is a different slice of the frustum per cascade,
so one caster casts a penumbra four to five times wider in the 6 m cascade than in the 30 m one.

## Decision

Every look of the slice's full tier draws through Bevy's TAA, with true motion vectors and the temporal shadow filter.
Cooked pieces cast with both faces, which closes the seam.
Soft shadows come from two patches of Bevy's shadow shaders that measure the sun's penumbra in metres.
Depth of field is Bevy's Gaussian mode, focused on the crosshair's ray; the film pass moves after the tonemapper and gains a colour fringe.
Metering was built and is cut from the looks, because no reference met its targets.
The handheld tier and the web demo are unchanged.

### The seam is closed by drawing both faces into shadow maps

`specialize_surface` sets `cull_mode = None` on a cooked surface's pipeline when the key is a shadow view's:
a depth prepass with none of the normal, motion-vector or deferred prepasses, and a projection in its view-projection bits.
A camera's own depth-only prepass carries no projection bits, so it keeps culling;
a single-sided piece seen from behind would otherwise write depth that its main pass leaves unpainted, a hole.
Water, glazing and anything blended keep their own modes.

The first experiment closed it, and the fallback of moving each caster along its normal was not needed.
On the held check, same tree, `sun-patch` went from 813 to 365 and `beam` from 691 to 166.
The far wall went from 448 and 527 changed pixels to 0 and 2, and every pixel outside it was unchanged, 365 and 164 both times.
`a_closed_room_takes_no_sun_through_its_seams` holds it on the GPU: a room of separate pieces with a one-faced lining takes 32,188 lit pixels with back faces culled, and none with both faces drawn.

### A temporal resolve in every look

`AshlarLens { temporal: true, .. }` on a camera inserts `TemporalAntiAliasing`, which brings the depth and motion-vector prepasses and the jitter,
then `MipBias(0.0)`, `Msaa::Off` and `ShadowFilteringMethod::Temporal`.
`MipBias(0.0)` and no sharpening are on purpose: TAA's own softness is part of "fuzzier".
`plain` gets it too, because shadow and haze flicker are faults and not a look.

What the lens changes it first remembers, in a private `LensTook`: the shadow filter, `Msaa`, `MipBias`, the jitter, the prepasses, a game's own depth of field and auto exposure, and `Hdr`.
When the lens lets go, or the component is removed, those come back.
The history is reset when the resolve comes on, and only then.
A change to depth of field or metering with the resolve left on keeps it, and so does writing the same value again, so a look that writes its lens every frame, or a game that eases its depth of field as the player aims, keeps its history.
The design had every change reset it; the review found that a frame of raw aliasing on each write was the wrong price.

Every cooked piece now writes a true motion vector.
Under `MOTION_VECTOR_PREPASS` the prepass vertex places the previous position through `get_previous_world_from_local`
and sways or winds it at `time - delta_time` by the same path the current position takes.
Both strand prepasses do the same.
On the way the door case found that the prepass wrote `out.world_position` only under a shader def Bevy never sets,
so every cooked piece's motion vector came from a zero position and was not a number; under TAA the door drew dark.
The line is unconditional now, and without that fix the whole slice would have broken under the lens.

The sky dome is in the prepass and writes the motion of its direction alone, with no depth, so SSAO and water still see an infinite sky.

### Particles are drawn after the resolve

TAA blends a still pixel's history at 1.5 % a frame, so it would erase a drifting mote and trail an ember.
On a camera with `TemporalJitter` an emitter is filed into a phase of ashlar's own, drawn after the resolve and before bloom and the tonemapper with the unjittered projection, under the span `ashlar_particles_resolved`.
The cost is the order: such a particle is laid over the haze and over a pane in front of it.
The phase is a sorted list per view and not Bevy's `SortedRenderPhasePlugin`, which would need the `indexmap` crate named and brings batching a particle does not use.

### The haze under a resolve

`FOG_SHADER_PATCH` gives the fog shader a second dither mode.
A jitter under −2 asks for a dither of `-(jitter + 2)` of a step that moves with `frame_count % 8`, in step with TAA's eight-point jitter.
`AshlarHazePlugin` gives a temporal camera `TEMPORAL_DITHER` and half the steps, 48 indoors in the slice where it was 96.
It halves them only once the patched shader has taken the dither; an unknown fog shader dithers nothing, and halving its steps would band it twice as hard.

### Soft shadows by patch

`AshlarSoftShadowPlugin`, which `AtmospherePlugin` adds, applies four `[find, replace]` pairs to Bevy's `shadow_sampling.wgsl` and `shadows.wgsl`, all of them or none.
`SHADOW_BLOCKER_PATCH` gives the blocker search a branch that reads the map with `textureLoad`, which needs no sampler.
That alone makes Bevy's own spot-light PCSS work without the feature.
`SUN_PCSS_FUNCTION_PATCH` adds `ashlar_sun_pcss`, and `SUN_PCSS_CALL_PATCH` and `SUN_PCSS_IMPORT_PATCH` put it in place of Bevy's directional call.
It is given the cascade's depth range in metres, `1 / length` of the third column of the cascade's `clip_from_world`,
so the gap between blocker and receiver is metres, and the penumbra is `AshlarSoftShadow::size` metres a metre whatever cascade a pixel falls in.

`AshlarSoftShadow` goes on a light: `sun(times)` is `SUN_PENUMBRA` (0.0093, the sun's 0.53°) times `times`, and `lamp(radius)` a spot's radius.
A render-world system writes the size into Bevy's extracted light before `prepare_lights`, and only while the patches have taken.
If Bevy's text ever differs, no shader is touched, one error is logged, and no size is written,
so the shadow is what the temporal filter makes it and never Bevy's sharper 0.5-texel fallback.
A point light carrying the component is warned about once and stays hard.

`the_sun_penumbra_widens_with_distance_and_not_at_a_cascade_bound` measured, on a sun ten times wider than the real one,
a 10-90 % width of 0.067 m at 1 m from the caster and 0.655 m at 8 m, 9.8 times for 8 times the distance,
and 0.100 m at 1.53 m in the first cascade against 0.299 m at 3.89 m in the second, 18 % over the distance ratio across the bound.
With Bevy's own call put back it measured 0.015, 0.024, 0.017 and 0.029 m: 1.57 times for 8 times, and 33 % short across the bound.

The slice puts `AshlarSoftShadow::sun` on its sun only while the lens is temporal, because without a resolve the eight rotated taps are noise.
`plain` has the real sun, `soft` 1.6 times it and `heavy` 2.2 times.
A storm widens it by `storm_softness(level) = 1 + 5 × smoothstep(0.15, 0.8, level)`, six times at 0.8, where the shadow goes.
A shadowed pendant is a soft spot of 0.06 m in `soft` and 0.09 m in `heavy`; `plain` hangs point lights and keeps them hard.

### Depth of field, focused by the crosshair

`AshlarDepthOfField { far_blur, most }` sizes Bevy's Gaussian blur as a share of the frame's height:
`far_blur` is the blur at an infinite distance while focused at 2 m, and `most` caps it.
`aperture_f_stops(fov, sensor)` turns that into Bevy's f-number for the camera's field of view, so it looks the same at any resolution and field of view.
`soft` is `new(0.0025, 0.006)` and `heavy` `new(0.005, 0.012)`; `plain` and the handheld tier have none.

`AshlarFocus` on the camera is written by the game: `distance` to what the middle of the view meets, and `hold`, what the player is using.
The focus follows `distance` with a time constant of 0.25 s and `hold` with 0.08 s, between 0.35 m and 400 m, and jumps under `AshlarLensSettle`.
The slice's `aim_focus` casts the crosshair's ray against its `Collisions` to 80 m, and its play layer writes `hold` from what it aims at,
so deleting the play layer leaves the focus on the crosshair.
`AshlarLensSettle` is on the camera while no player is controlled or one flies, which is what a still and a cut want.

### The film after the tonemapper

`AshlarFilm` runs in `Core3dSystems::PostProcess` after `tonemapping`, `fxaa`, `smaa` and `cas`.
After the tonemapper it is after Bevy's bloom, depth of field, effect stack and auto exposure too, whether or not any of them can be named.
`the_film_runs_after_the_tonemapper_bloom_and_the_antialiasing` flattens the render world's `Core3d` schedule and holds every other system of the set before the film,
but for Bevy's depth pyramid, which never reads the colour.
The colour it reads is display-referred, so the grain fades with `1 − smoothstep(0.55, 1.0, luma)`.

The slice's grain and vignette are not retuned.
Against the stills of 2026-11-20 the corners darken as they did, within 0.13 of the corner-to-centre ratio and mostly within 0.03,
and the grain's high frequencies are 10 to 20 % lower, which `plain`, with no grain, also loses: that is TAA's softness.

### The lens effects are small

`AshlarFilm::with_fringe(f)` parts red and blue by `f` of the half-diagonal at the corners, growing with the square of the radius, in the film's own pass.
Bevy's `FullscreenMaterial` sampler is nearest, so the fringe reads each channel bilinearly from four `textureLoad`s; a sub-pixel `textureSample` would snap a whole pixel at some radius and draw a ring.
`soft` has 0.0008 and `heavy` 0.0015, 0.6 and 1.1 px at the corners at 1280 by 800.
`heavy` stretches its bloom sideways by 1.25 (`Bloom::scale`).

### Metering, built and not used

`AshlarMetering` gives Bevy's `AutoExposure` a compensation curve: a frame as bright as `reference` is left alone,
and one brighter or darker is moved `share` of the way back, by at most `darker` or `brighter` stops, centre-weighted by one 32 by 32 mask.
`AshlarFilmPlugin` adds `AutoExposurePlugin` if nobody has.

The slice tuned it and could not meet its own targets: under 15 % change in mean grey on `green` and `cottage-inside`, and a bright window at least 0.3 stop darker.
In `soft`, metered against the same lens without metering:

| Day reference | `green` grey | `cottage-inside` grey | `exposure-window`, the window | `exposure-doorway`, the doorway |
| --- | --- | --- | --- | --- |
| −2.5 | −9.8 % | +15.7 % | +0.17 stop | −0.79 stop |
| −3.0 | −15.6 % | +15.7 % | +0.13 stop | −0.91 stop |
| −3.5 | −20.6 % | +13.1 % | +0.04 stop | −0.91 stop |
| −4.0 | −23.5 % | +4.8 % | −0.06 stop | −0.91 stop |

The scripted exposure already puts the street and a lit room near a mid grey, so a centre-weighted mean has little to correct,
and it corrects the wrong way: it brightens a room toward its window and darkens the street toward a dark doorway.
So no look meters. `AshlarLens::metering` stays in the library, and the template keeps what it built as `look::SOFT_METERING` and `HEAVY_METERING`, with this table in their docs.
The night reference did pass: at −5.0, `night` +8.0 % and `village-night` +4.9 %.

### Lamps of seen rooms are kept out of each other

Every room light that casts no shadow stops 0.05 m short of every room the camera sees but its own, and goes off if that leaves it under 0.5 m.
Before, it stopped short of the camera's room only.

What the camera sees changes as it turns, and the first version of the rule changed with it: a candle near a partition went off when a door brought the next room into view.
The review found it, and the rule is now steadier in three ways.
The lights of the camera's own room are never cut, so turning on the spot changes none of them; the price is that a candle by a partition lights a little of the room seen through the door beside it.
A room the camera stops seeing still cuts for `CUT_HOLD` (1 s).
And a cut light's reach follows its cut with a time constant of `CUT_SECONDS` (0.25 s), either way, and goes off when the eased reach is under `CUT_OFF` (0.5 m); it jumps for a light just turned on and while a still is placed.
`turning_toward_a_door_changes_no_light_of_the_camera_s_room` and `a_cut_eases_in_and_holds_after_the_room_leaves_view` hold it.
`room_lights_keep_to_their_budget` keeps its rooms 3 m apart, where they were 2.5 m: its rooms are separate houses 0.1 m apart, and at 2.5 m every candle and window light is within half a metre of a neighbouring room the camera sees, which is the leak the rule exists to stop.

On `rooms-together-night`, `stone-kitchen-night` and `cottage-living-night` the rule of the first version and the old one drew within 0.2 of a grey level of each other, and no seen room went black past its lamp, judged on the whole frame's mean grey.
The steadier rule was not drawn again against the old one.
`rooms-together-night` shows one lit room and a black doorway where the design asked for three lit rooms, and its camera stands about 30 px to one side from one run to the next; see below.

### Stills under a resolve do not yet repeat

The jitter, the haze's dither, the shadow rotation and SSAO's noise all follow Bevy's `FrameCount`.
So the template's capture, on the frame a shot is ready, sets `FrameCount(0)`, resets the TAA history and waits 64 frames, eight jitter cycles, before a temporal still.
It also moves `Time<Virtual>` forward to the next whole turn of its wrap period (`capture::to_next_wrap`), where the shaders' `globals.time` reads 0, so the trees sway the same on every run.
It is the template's, not the library's, because only a capture knows when a shot is ready.

`just lens-repeat` takes five stills twice and compares them with `--compare`, which counts any pixel that differs at all and reports a still only one run wrote.
It first said 0 changed pixels for all five, and the review found why: the check counted only pixels whose summed change was over 30, and two stills did differ, in windows onto swaying trees.
Counted exactly, with the clock held, it exits 1:
`brick-stair-night` 0, `cottage-living-night` 171, `focus-near` 1,046, `hearth-night` 8,726 and `stone-kitchen-night` 35,985 changed pixels; the two runs came from two builds, since a local was renamed while they ran.
On one binary, with no lens the stills repeat to within 15 pixels; with the resolve on they fall into two or three states, and two runs in the same state differ by tens to hundreds of pixels, along edges all over the frame.
The trees are held, since `focus-near` fell from 19,371 changed pixels to 29 in matched runs.
Depth of field is not the cause either.
The walker's feet are the same to full `f32` precision, and the shot is ready after the same frame count.
We do not know why.
The candidates, not checked, are something drawn or not drawn for a frame during the 64-frame settle, whose residue the resolve's 1.5 % blend keeps, and the render world's frame count or the history's parity not following the main world's rewind on the same frame.
The next step is to write each of the 64 settle frames of one shot on two runs and find the first that differs.
The design's fallback, a count measured and written down, was not taken: the counts swing from 0 to 50,000 between runs, and no ceiling would mean anything.

### The checks

The flicker check now counts consecutive frames with the day running, where it held two stills.
With a temporal filter only a moving check sees what the eye sees.
`capture::SHADE_BOXES` mark where no sun can land in `beam` and `sun-patch`, and any changed pixel there fails the run on its own.
The trees through the window sway by Bevy's own time until the check stops the clock, which is where the worst `beam` counts come from.
On the evidence of 2026-11-20 they count 525 and 448.

`just lens-ghost` swings the cottage's door, turns past the green at 90° a second and lets the motes drift, each against the same state held and settled, and counts pixels over 60 of summed change.
It has not been shown to catch a trail: its one broken case, the history thrown away, raises aliasing and not trailing, and in `ghost-door` the swaying trees were most of the 1,127 pixels, so the ceiling of 1,425 mostly measured them.
The clock is held for the trees now, and the check was not run again. The library's door case does hold trails, narrowly: 1,060 measured, a ceiling of 1,325, and 1,614 with the previous position taken as the current one.
`just lens-cost` times five shots without the lens and with the parts named.

## Alternatives we did not take

- **Bevy's `experimental_pbr_pcss`.** It takes samplers 15 and 16, and its sun's penumbra jumps at every cascade bound.
- **Particles with motion vectors.** A blended sprite writes no depth, so its motion vector would fight the one of what stands behind it; drawn after the resolve it needs neither.
- **Bokeh depth of field.** A second output and an auxiliary texture for a look nobody asked for.
- **Motion blur.** Not asked for, and it would smear what the resolve is there to keep.
- **Lens dirt, star glints and a halation pass.** Each needs bloom's bright pass apart from the frame, or a texture, and each reads as a filter.
- **Bevy's effect stack** (`ChromaticAberration`, `LensDistortion`, `Vignette`). A second full-screen pass for what the film does in a few taps.
- **Contrast-adaptive sharpening.** The opposite of "fuzzier".
- **PCSS on point lights' cube maps.** Only `plain` hangs point lights, and `plain` keeps hard lamps; it would need a third patch.
- **A temporal filter on the handheld tier.** It has no sun shadow map to flicker, and a motion-vector prepass is a second geometry pass a phone pays for.
- **A shadow for every seen room.** About 0.8 to 1.0 ms a spot (ADR 0014); the lamp rule instead.
- **Upscaling.** DLSS and FSR are not on WebGPU.
- **Anything for the web demo.** Its cameras keep FXAA, and the library changes nothing on a camera without a temporal filter.

## What it costs

Measured on this workstation, an RTX 4090 over Vulkan, natively, on 2026-11-21, from one release build, with other agents' builds on the machine at the same time.

- **Frame time.** `just lens-cost`: 300 frames a shot after it settles, the clock running, median in ms, without the lens and with all of it.

  | Shot | 1280 × 800 none | all | 2560 × 1600 none | all |
  | --- | --- | --- | --- | --- |
  | `beam` | 8.85 | 9.01 | 9.28 | 9.20 |
  | `hearth-fire` | 9.41 | 9.47 | 9.45 | 9.57 |
  | `chimney` | 10.18 | 10.03 | 10.34 | 10.19 |
  | `green` | 8.75 | 8.88 | 8.70 | 8.97 |
  | `stone-kitchen-night` | 9.15 | 9.36 | 9.13 | 9.29 |

  The worst growth is +0.21 ms at 1280 by 800 and +0.26 ms at 2560 by 1600, against budgets of 0.6 and 1.2; some shots came out faster, which is the noise of a frame bound by the CPU.
  Nothing was cut for cost.
- **GPU work.** The spans that reach `DiagnosticsStore` sum to 1.09 to 1.36 ms without the lens and 1.16 to 1.38 ms with it at 1280 by 800, and 1.83 to 2.45 against 2.15 to 2.69 ms at 2560 by 1600.
  At the larger size the lens adds 0.12 to 0.48 ms: `taa` 0.10 to 0.13 ms, the prepass with motion vectors 0.02 to 0.03 ms more, the rest in the main pass, less FXAA's 0.06 to 0.10 ms.
  Bevy's depth of field records no span, so its two passes are not in the sums. Metering was not timed, since no look meters.
- **The parts**, at 2560 by 1600, were timed one by one (`temporal`, then with `shadows`, then with `focus`); the steps between them are inside the run-to-run noise.
- **Memory.** Two `Rgba16Float` history textures: 16 MiB at 1280 by 800 and 66 MiB at 2560 by 1600, by arithmetic, not measured.
- **The browser floor.** A cooked surface on the slice's camera samples 19 of 24 textures in its fragment stage, one more than before, for the motion vectors. Samplers stay at 14 of 16, because the soft shadows load texels.
- **The browser module.** `just slice-web` built a slice module of 43,974,317 bytes raw and 13,454,032 gzipped at level 9. ADR 0016 recorded 43,369,068 and 13,279,165; the things pass lies between the two builds, so the lens's own share is not known.
- **The shadow passes** rasterise both faces of cooked pieces, depth only, for every camera, so the run with no lens draws them too. What the second face costs is unmeasured; it would take a build with the cull change on its own.

## What was cut

The design gave each effect a way out if it could not hold the browser floor or the frame budget.
One was taken; the rest of this list is what the builders left short of the design, each with its reason.

- **Metering, from every look**, by the design's own cut. `AshlarMetering` is built and tested and the slice passes `None`; the table above has why. Its cost was never timed.
- **The retune of the grain and the vignette after the move.** Measured against the stills before the move they darken and grain as they did, so the numbers are kept.
- **The ghost ceilings with metering.** They were set after the cut, from 1,099 to 1,139 on the door, 2,280 to 2,290 on the turn and 208 on the motes, plus a quarter: 1,425, 2,865 and 260.
- **Pixels on a hard edge in `haze_carries_no_lamp_through_a_wall_under_taa`.** Under TAA a window's or a sun patch's edge moves under a pixel with each frame's jitter and differs between two captures by up to 24 codes, so the case leaves those pixels out; off the edges the lamp moves no pixel.
- **The caster-offset fallback for the seam** was not built, because two-faced casters closed it.
- Nothing was cut for cost or for the browser floor: the sun's PCSS, depth of field in `soft` and the floor all held.

## What this does not do

- Keep the held thing sharp at once. `hold` is reached with a 0.08 s time constant, so a thing picked up is fully sharp about 0.2 s later; never blurring it would need a second focus distance in Bevy's shader.
- Show the fringe. At 0.6 and 1.1 px at the corners nobody can see it at 1280 by 800, which is why it does not read as a filter.
- Make `heavy` read as a lens outdoors. `green`, `far-view` and `chimney` in `heavy` are grey enough that a stranger could take them for a filter; that is its haze and grade, which measure the same with the lens off.
- Agree with the old check without a resolve. The design expected the moving check with `--lens none` to land within 5 % of the held one; it counted 406 to 464 on `sun-patch` and 162 to 313 on `beam` against 365 and 166, because the moving pairs start 65 s of the day later and vary with the texels the sun's step crosses.
- Keep a pane, water or the interior-mapped far panes from trailing. TAA has no reactive mask. `ghost-turn` shows the turn's softness at every edge and no pane trail, and no strafe past a window was taken.
- Hold the sky's prepass against SSAO and water pixel for pixel. The dome writes no depth, and the stills look right.
- Test a soft spot on the GPU. The spot's PCSS is Bevy's, made to work by the blocker patch; it is compiled and validated on the floor device and its sizes are unit-tested, and no GPU case draws it.
- Read strand or wind motion vectors back. They are held by the WGSL text tests and were looked at once on a swaying trunk.
- Look at the real sun's penumbra in a test. The GPU case uses a sun ten times wider and an 8 m wall, because the real sun's penumbra a metre from its caster is under a pixel and a 4 m pole's shadow ends before 8 m.
- Give a game's `AutoExposurePlugin` a place after `AshlarPlugin`. Bevy refuses a second one with a panic, so a game adds its own before ours or not at all.
  An app without an `AssetServer` gets no auto exposure, and a metering lens there logs once.
- Order Bevy's `auto_exposure` against its `bloom`; neither is ours and they have no order, so metering may see bloom on some frames.
- Anything for the browser that a browser has been seen to draw. Headless Chrome cannot read back a WebGPU canvas, and no browser frame time was taken.
- Repeat a still under the resolve; see above. `just lens-repeat` exits 1, and the claim that stills repeat to the pixel holds without the lens only.
- Keep a game's own soft shadows. `SUN_PCSS_CALL_PATCH` replaces Bevy's directional PCSS call for every app that has `AtmospherePlugin`, so a game that turns on `experimental_pbr_pcss` and sets `DirectionalLight::soft_shadow_size` has that value read as ashlar's penumbra per metre: a size of 1.0 is a penumbra of 1 m for each metre from the caster.
  The patch should apply only while a light carries `AshlarSoftShadow`, or be guarded by `#ifndef PCSS_SAMPLERS_AVAILABLE`; neither is done.
- Light three rooms at once on `rooms-together-night`. The still shows the kitchen and a black doorway, and it does not repeat across runs: the camera stands about 30 px to one side, probably a collider pushing the walker at the doors. Placing the shot where two doors show two lit rooms, and settling the walker first, is not done.
- Make the night exterior dark through a window at 22:30 (`stone-kitchen-night`); it is the same without the lens and predates this record.
- Anything on the handheld tier or the web demo.

## Consequences

- `ashlar-bevy` names Bevy's `bevy_anti_alias` feature, which pulls no kernel and no material crate; `tests/boundary.rs` passes unchanged.
- `ashlar-bevy` gains `film::{AshlarLens, AshlarDepthOfField, AshlarLensSettle, AshlarFocus, AshlarMetering}` with `FOCUS_SECONDS`, `HOLD_SECONDS`, `NEAREST_FOCUS` and `FARTHEST_FOCUS`;
  `environment::{AshlarSoftShadow, AshlarSoftShadowPlugin, SUN_PENUMBRA, SUN_SEARCH_METRES}` and the four patch constants;
  `haze::TEMPORAL_DITHER`, `particles::render::RESOLVED_LABEL`, and `AshlarFilm::fringe` with `with_fringe`.
  The lens types, `AshlarSoftShadow` and `SUN_PENUMBRA` are in the prelude.
- Every camera's film pass runs after the tonemapper, and every camera's cooked pieces cast with both faces. A camera with none of the new components draws as before otherwise.
- The cooked vertex layout, the cooked file's version 5 and the cache's `FORMAT` 13 do not move.
- The limits test holds the slice's camera as the lens makes it, a handheld slice camera with FXAA, TAA, both depth-of-field passes, both auto-exposure passes, the resolved particle draws, the sky's prepass and every surface prepass with motion vectors to the browser floor,
  and checks that Bevy's shadow shaders and fog shader hold the patched lines.
  Its row for Bevy's PCSS samplers is kept as headroom ashlar does not use.
- `tests/temporal.rs` holds the door with no trail, the mote that keeps its light after the resolve, the penumbra across a cascade bound and the closed room, and `just draw` runs it. `tests/lens.rs` holds the lens's components, the film's order, the blur at any field of view, the focus and the metering curve.
- The template's `Look` carries a `LensLook`, `--lens` picks the parts a run draws, the flicker check moves with the day, and `just slice-lens`, `lens-ghost`, `lens-repeat` and `lens-cost` are new.
  `FLICKER_CEILINGS` are 110 on `sun-patch` and 123 on `beam`, where they were 1,200 and 850.
- The flicker is about a tenth of what it was. The moving check in `plain` counted 54 to 88 on `sun-patch` and 46 to 98 on `beam` over nine runs, and 14 to 28 and 20 to 28 in `soft`, with no shade fault and no step, against the target of 205 and 177.
- The cascades stay three, the first to 6 m: under the lens `3,4` measured 61 and 88 to 89, `3,6` 58 to 86 and 46 to 98, and `3,8` 888 to 916 and 418 to 423.

## What was seen

On 2026-11-21, natively, by the agents that built it; the owner has not looked.

- `target/slice/lens/*.compare.png`, the lens stills in `plain`, `soft` and `heavy`.
  `plain` reads as the slice it was with its edges smoothed: crisp and a little cold, the window bars sharp at the sill and only a little soft across the patch.
  `soft` reads as a warm photograph on a hazy day: the lamps leave soft pools, the shadows of the leaves on the bed are softer, and what is behind the focus is a little soft.
  In `focus-near` the table is sharp and the window behind it softens; in `focus-far` the street is sharp and the curtains in front a little soft.
  `play/play-focus.png` has the hall chest at arm's length sharp and the wall behind it soft.
- The difference images of the seam before and after, the three blobs on the far wall gone.
- The ghost check's moving frames: no trail beside the swinging leaf, and the motes' only difference the beam's own edge in the haze.
- The air stills in every look: the beam with its motes, the hearth, the candle, the smoke by day and in a storm, the motes keeping their light under the resolve.
- `just browser-check`: Chrome's own compiler took all 1,859 stages the limits test wrote with `strands`, Bevy's TAA, depth-of-field and auto-exposure stages and the resolved particle draws among them, with 0 errors and 0 warnings.
  In headless Chrome on the RTX 4090 through Dawn's Vulkan backend, the slice loaded on WebGPU with the whole lens and drew 30 frames and 60 submits after loading, with no validation error and no lost device.
  Nobody has seen its pixels; headless Chrome puts no WebGPU canvas into a screenshot, so whether the motes still flicker in Chrome's sunbeams is the owner's walk to say.
