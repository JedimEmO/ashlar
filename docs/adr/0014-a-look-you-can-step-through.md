# ADR 0014: A look you can step through

Status: accepted, 2026-11-19.

Status note, 2026-11-19, [ADR 0015](0015-the-browser-is-webgpu.md): the browser build is WebGPU, and the WebGL2 profile this record held itself to is gone.
TAA's "not on WebGL2" no longer applies, and volumetric light needs no separate browser path.
The room-light counts, the looks without bloom and the harness frame times under WebGL2 describe a build that no longer exists;
every look blooms by night in the browser too.
Status note, 2026-11-19, [ADR 0016](0016-air.md): the volumetric light this record cut is built on Bevy's own pass, the film's grain and the fires' flicker follow `AshlarClock`, and the slice's first cascade ends at 6 m.
Status note, 2026-11-21, [ADR 0018](0018-a-lens.md): TAA is no longer cut; every look of the slice's full tier draws through it, with soft sun and spot shadows and, in `soft` and `heavy`, depth of field.
The film pass runs after the tonemapper, not before it, and gains a colour fringe.
The rule for an unshadowed light now stops it short of every room the camera sees but its own, not only the camera's room.
The record below is kept as it was written.

## Context

The owner walked the slice after the houses and said it looked sterile, like a doctor's office, indoors most of all.
He could not say what it was, and guessed at atmosphere; "a bit fuzzier", and something nearer the mood of an old hand-made game.
We took that as a mood and nothing more: hazy air, muted earthy colour, dim rooms with pools of warm lamplight.

The cause was not a missing effect.
Two lines did most of it.
The surface shader multiplies the diffuse occlusion by `mix(0.03, 1.0, sky_gate)`, which shuts the sky out of a room, as it should,
and shuts out Bevy's ambient light and everything screen-space occlusion darkens with it, because Bevy applies both through the same term.
A room was one point light and nothing else: no gathering in a corner, no crease, no bounce.
And the slice spawned a directional fill light of 2,500 lux of blue sky that no wall stops.
A direct light is not touched by the sky gate, so on every wall facing away from the sun the fill was about eight times the lamp.
That is the pale blue plaster.

Eight faults rode along with it, each seen in a still:
a dark disc on the ceiling under every pendant, rooms near black from outside by day,
light leaking through partitions, halls that were strips across the front, a far pane that glowed by day,
a stair light that was not under its pendant, a storm that kept hard shadows,
and a stair core where the boards and the grass lay in one plane and fought for the depth.

The question was whether the slice could look warm, dim, hazy and a little soft,
and whether the owner could step between that and the old look to judge it,
inside the slice's gates: the WebGL2 profile, the cooked file at version 4, no new vertex attribute, no new texture in the surface shader.

## Decision

### A look is data the template owns, and F4 steps through it

`examples/integration-game/src/look.rs` has `Look`: the tonemapper, the colour grade, the bloom by day and by night,
the film's grain and vignette, the haze gain, the sky's share of light, the ambient, the indoor bounce and the room lights' `LampLook`.
`Looks` holds three, and `F4` steps through them:

- `plain` is the slice's old tone and lamp colours with the faults fixed. It is the baseline to judge the others against.
- `soft` is the default: `TonyMcMapface`, a slight warm grade, a halo by day on a desktop, grain, a vignette, haze that takes the far end of the village, and warm lamps in pools.
- `heavy` is `soft` pushed further, on `AgX`: a faded print outdoors and darker rooms.

`--look NAME` starts in one, `--looks a,b,c` takes each still in each of them, and `--shots a,b` takes only those stills of the tour.
`just slice-looks` writes the whole tour in all three, and a side-by-side `<still>.compare.png` for each.

Every look draws the same world.
What a surface is lives in content; a look changes how the camera sees it and how the lamps shine.
A look is written into the camera only when it changes or night falls, and the indoor light only in 32nds of the night and of the storm, at most four times a second,
because a new value re-prepares every surface material's bind group.
`Look` is not `PartialEq`, as Bevy's `ColorGrading` and `Bloom` are not.

### The slice spawns no fill light

The sky's share that the fill carried outdoors goes to the image-based light, as `AshlarAtmosphere::environment_illuminance(wetness)` times the look's `ibl_gain`.
The sun is `AshlarAtmosphere::key_illuminance(wetness)` times `look::storm_key`, which falls to 0.12 in a full storm,
and its shadow map goes off from storm level 0.8, where the drop in the key hides the shadows going.
Both accessors are on `AshlarAtmosphere` and give what `AtmospherePlugin` would have given the key light and the camera with no `fixed_*` value set.
`sky.rs` no longer writes the ambient; the look does.

### The indoor bounce belongs to `ashlar-bevy`

A room lit by one lamp needs a soft term where the sky is shut out, and only there.
`AshlarInteriorLight` is a resource with three fields.
`bounce` is a linear colour in cd/m² added to every cooked surface in proportion to how shut off from the sky it is, times its albedo and its occlusion;
the shader divides the gate's own factor back out of the occlusion, so the bounce sees the bake's AO, the map's AO and SSAO where the camera has it.
`window_glow` multiplies every glazing's far glow and every interior-mapped pane's emission.
`mapped_room_light` multiplies the light a virtual room takes from the scene.
The default adds nothing, and with no resource every term is a branch not taken or a multiply by one,
so every other scene draws as it did; the preview's `village-houses` and `interior` stills came out the same pixel for pixel.

The cost is two more `vec4` rows in `AntiTilingUniform`, 41 to 43, 656 to 688 bytes. No binding and no texture was added.
The bounce skips water, glazing, stained glass, a terrain splat and unlit materials.

An interior piece of a room whose `AshlarSpaces` the root holds now measures its rising damp and height gradient from that room's floor.
Measured from the building's foot, a room on the first floor stood three metres above any damp.
This acts with no resource set, so it moves the keep's and the web demo's interiors too; neither was compared in a still.

### A film pass, for the grain and the corners

Bevy 0.19 has a vignette and no grain, and a camera that wants both should pay for one pass.
`AshlarFilm` is a component on a camera: `grain`, `grain_size`, `vignette` and `vignette_from`, with `AshlarFilm::OFF` and a `const fn new`.
`AshlarPlugin` adds `AshlarFilmPlugin`, which draws a fullscreen pass before the tonemapper on an HDR camera and on the tonemapped colour on one without.
The grain is a hash of the pixel's cell and the frame, so there is no noise texture, and it is a share of each pixel's value, weaker in the highlights.
With zero grain and zero vignette the texel passes through unchanged, so `plain` keeps the component and switching looks never adds or removes a render node.

### Fixtures come from the cooked ids

`examples/integration-game/src/fixtures.rs` reads a building's cooked furniture ids and its `AshlarSpaces`
and answers where each light goes: `fixtures(instances, spaces) -> Vec<Fixture>`, a pure function.
A pendant is lit at its bulb, the part's origin, so the stair's light stands under its pendant and not at the hub.
A hearth, a range and a candle are lit at their fire or flame, an offset in the part's frame.
A room with no pendant gets a lamp, and each window gets a cone of daylight into its room.
`lights.rs` hangs one light per fixture, and `LampLook` says how each kind shines in a look.

In `soft` and `heavy` a pendant is a downward spot with its near plane at 0.30 m, inside which the shade stands,
so the shade casts nothing and the disc on the ceiling goes.
A spot never lights the ceiling it hangs from; the bounce does.
`plain` keeps a point light there. A spot's shadow costs one unit of the budget and a point light's cube three.
Fires and candles flicker, candles burn only at night, windows give light only by day, and a storm takes more than half of a window's.

The budget is 28 lights on a desktop (12 pendants and lamps, 3 fires, 3 candles, 10 windows) with three shadow units,
and 8 under WebGL2 (5, 1, 1, 3) with none.

### Light stays in its room by rules, not by range

A bulb hangs 2.15 m over its floor, rooms are 2.7 m tall and storeys 2.9 m apart, and a partition is 1.2 to 1.8 m from the bulb.
A range cut to the nearest partition would leave its own floor out of range, so we could not cap range to stop a leak, as the design first wanted.
Bevy's window `(1 - (d/r)^4)^2` is zero at the range, so more lumens do not help either.
A light can stay out of the next room only if it is shadowed, off, or cut where the next room does not matter.
Bevy 0.19 cannot limit a light to certain meshes; `RenderLayers` on a light only filters views.

So five rules hold in `rank_lights`:

- A pendant's range is 1.4 times the way to its farthest floor corner and 0.5 m, kept to 3..7 m, and short of the floor of any room under it.
- Fixtures of a room the portals do not let the camera see are off, from inside a house and from the street through the doors and windows of the others.
  The test is `visible_rooms_with_shut`, cached until the camera moves 0.25 m or turns 3 degrees.
- While the camera is inside a house, the lamps of its other storeys are off but for the stair's.
- On a desktop the pendants of the camera's room and then of the rooms it sees, nearest first, cast shadows, from outside too.
- While the camera is in a room, every light of its house that casts no shadow stops 0.05 m short of that room's box, and goes off under 0.5 m. This holds for every kind and under WebGL2.

### Content takes the colour

`integration-content/src/palette.rs`, with `tune` called last in `materials()`, darkens and warms the slice's surfaces:
interior plaster at smoothness 0.55 with a damp band and a smart profile, four washes cloned from it, five paints, lime-wash, render, linen and rugs, boards and paving, a terracotta tile,
and a warm glow on the three glazed panes and a matching tint on the far panes.
The showcase's own plaster stays smooth; the tuned plaster and the four washes cloned from it are the settlement's own bake, and every other material keeps the showcase's.
Three changes are in the shared showcase, so the household catalogue wears them everywhere.
The pendant's shade has a slot of its own, `shade`, bound to `showcase:lamp-shade`, a warm parchment that glows;
`showcase:lamp-glow` is warmer, `[8.0, 3.3, 0.85]`; and the household's blue pots and bowls are `showcase:earthenware`.
The household's parts carry clutter, the keep's ivy has seven roots and 90 stem metres,
and the generator gives a house a hall that is a room: 125 of 144 over seeds 0 to 47 of every size, from 18.
Each house stands 2 cm over its pad, because the grade had put the boards and the grass in one plane.

## Alternatives we did not take

- **Temperature alone.** Bevy's `temperature` moves only the white point's x, which warms red and leaves a blue sky lilac.
  The grade needs a tint that moves y with it, along the line from daylight to lamplight. Without a grade the street was clean, so the lilac was the grade, not the bloom or the haze.
- **A short pendant range to stop leaks.** At 1.05 times the way to the corner the walls kept a third of their light and `soft` read black.
- **A bounce of one colour per room.** One colour per hour does for every room, and it costs no per-room data in a vertex.
- **PCSS, TAA, volumetric fog and light shafts, contact shadows, light cookies, area lights, decals, auto exposure.**
  PCSS is experimental and noisy without TAA, and TAA fights blended panes and the sway shader's motion vectors and is not on WebGL2.
  Volumetrics cost 1.5 to 3 ms on a desktop and need WebGPU in a browser, contact shadows a ray march per light, cookies binding arrays, area lights bindings over the web budget, and auto exposure a compute pass.
- **Room lights in `ashlar-bevy`.** They stay in the template, as ADR 0013 said. Only the three mechanisms that any game could use moved: the bounce, the film and the two accessors.

## What it costs

- A desktop room light that casts a shadow is a spot: about 0.8 to 1.0 ms each in the harness, two about 1.7 ms. Three at once were never measured; no slice view had more than two in sight.
- Under WebGL2 the harness frame was 2.7 to 3.9 ms against 2.6 ms before, with or without the room lights. We did not chase it.
- `AntiTilingUniform` grows 32 bytes.
- The worst near chunk is 632 pieces against a ceiling of 688, so `budgets.ron` did not move. The cooked file is still version 4 and `FORMAT` 12.
- The release wasm module is 119,411,978 bytes. The growth from this pass was not measured against a build of the commit before it.
- `soft` makes the night outdoors lighter than `plain`: `TonyMcMapface` keeps the darks that ACES Fitted crushes, and it reads as moonlit.

## What this does not do

- Two rooms seen at once, both lit and neither shadowed, light each other a little. That is every seen room past the third shadow on a desktop, and every seen room from the street under WebGL2.
  An unshadowed pendant upstairs still lights the walls of the room below through the ceiling; the floor-below cap keeps it off the lower floor only.
- One bounce colour for every room, one cone of daylight for each window, and a noise band for damp and not a stain.
- No browser has drawn the new tonemappers or the film pass; `just webgl2` writes them as GLSL ES 3.00 and the profile test asks nothing of WebGL2 that it lacks.
- Grain and flicker repeat only if a capture waited the same number of frames.
- The gargoyle's sculpt is untouched. That is art direction on the SDF and has nothing to do with the look.

## Consequences

- `ashlar-bevy` has `AshlarInteriorLight`, `AshlarFilm` and `AshlarFilmPlugin` in its prelude and two methods on `AshlarAtmosphere`. Its default features and dependencies are unchanged, so `tests/boundary.rs` holds.
- `AntiTilingUniform` has two more rows, `interior_light` and `interior_windows`; a struct literal must give them, and `..Default::default()` does.
- `web_limits.rs` has a `TonyMcMapface` camera carrying `AshlarFilm` and an `AgX` camera, so `just webgl2` compiles both lookup-table tonemappers and the film pass.
- `SlicePlugin` has no fill light and draws in `soft` unless `--look` says otherwise. `lights::INDOOR_DAY_EV` and `INDOOR_NIGHT_EV` are gone; a look's `LampLook::open_ev` says it.
- The tour is 44 stills and has `Shot::look`; `Options` has fields `look`, `looks` and `shots`.
- The slice's four houses have different plans, because a hall now takes the floor the stair's core used to leave, and their furnishing changed with them.
