# Ashlar roadmap

This document holds the rules every change to the `ashlar` workspace keeps,
where what is built is described, what is still draft or open, and the stages planned next.
Read it alongside [`README.md`](README.md), [`docs/guide/architecture.md`](docs/guide/architecture.md)
and the agent references in [`.agents/skills/`](.agents/skills).

---

## Invariants

Every stage keeps four rules.

**The content step and the game stay apart.**

- `ashlar`, `ashlar-surface`, `ashlar-organic`, `ashlar-terrain`, `ashlar-world`,
  `ashlar-cloth` and `ashlar-things`
  link no Bevy, do no file IO, and link no solid kernel.
  `ashlar-bevy` depends on neither of the last two: a game reads its loose things through `ashlar`'s `ThingRef`, `ThingMeta` and `CookedSocket`,
  and links no family, rule or cloth solver.
  They are not free of C++, though:
  `ashlar` depends on `meshopt`, whose build script compiles its C++ sources,
  so every crate above `ashlar`, a shipped game included, needs a C++ compiler,
  and a `wasm32` build needs a clang that targets it.
- `ashlar-material` links no Bevy and does no image-codec IO beyond its own KTX2 writer.
- `ashlar-manifold` (the Manifold kernel), `ashlar-impostor` and `ashlar-content`
  belong to the offline content step and the authoring tools.
- `ashlar-bevy` with its default features is the shipping game path.
  Its `default` feature set is empty, so that build is the same as `--no-default-features`.
  It pulls neither `ashlar-manifold` nor `ashlar-material`,
  and `crates/ashlar-bevy/tests/boundary.rs` holds that with `cargo tree`,
  with and without `strands`.
  Authoring stays behind the tool features (`runtime-bake`, `gpu-bake`, `shader`, `strand-scatter`)
  or inside `tools/`.

**One vertex layout for cooked meshes in an app.**
By default every cooked building, prop, rock and tree mesh uploads as
`POSITION` `Float32x3`, `UV_0` `Float32x2`, `ATTRIBUTE_ASHLAR_FRAME` `Snorm16x4`
and `ATTRIBUTE_ASHLAR_SURFACE` `Unorm8x4`, 32 bytes a vertex.
A terrain top adds `ATTRIBUTE_ASHLAR_SPLAT` `Unorm8x4`, so it is 36 bytes and a layout of its own.
A game that draws pieces in its own material sets `AshlarPlugin::vertex` to `CookedVertex::Standard`, and every mesh then carries Bevy's own normal and tangent, 52 bytes a vertex (ADR 0035).
One layout lets Bevy's mesh allocator share slabs between cooked meshes,
but it does not make them one batch.
Each material asset is its own bind group, so multi-draw joins different meshes only within one material instance.
In a browser, WebGPU has no multi-draw-count and wgpu issues a multi-draw as one indirect draw per batch,
so there a batch is a draw call.
Meshes under 65 536 vertices cook `u16` indices and larger ones `u32`,
which we infer splits slabs too; it was not measured.

**The browser floor.**
The browser builds are WebGPU, and every pipeline the plugin and the two builds make fits `ashlar_bevy::browser::BROWSER_LIMITS`.
That is WebGPU's guaranteed limits (`wgpu::Limits::defaults()`) with two raised:
24 sampled textures and 8 storage textures per shader stage, against 16 and 4.
The full frame needs them: a wall or terrain beside an environment map, SSAO and a depth, normal and motion-vector prepass
samples 19 textures in its fragment stage, Bevy's SSAO wants 5 storage textures and its environment-map filter 6.
The sum runs over every bind group of a pipeline:
Bevy's view, the 6 textures `StandardMaterial` always declares, and the 4 an ashlar extension adds.
Samplers stay at WebGPU's 16, which no browser raises.
The slice's surface uses 14. Ashlar's soft shadows read the shadow map with `textureLoad` and take no sampler,
which is why they are a patch of Bevy's shaders and not Bevy's `experimental_pbr_pcss`, whose two samplers would be the last two.
Limits are not all it needs: Bevy's bloom wants the optional feature `rg11b10ufloat-renderable` and its SSAO `float32-filterable`, named by `FLOOR_FEATURES`.
The handheld cameras fit `HANDHELD_LIMITS`, WebGPU's guaranteed limits unchanged, and `HANDHELD_FEATURES`, bloom's feature alone, so a WebGPU adapter that has it draws them.
`crates/ashlar-bevy/tests/webgpu_limits.rs` holds this on wgpu's noop device,
held to those limits and to the features of the tier under test and no more.
It checks every layout and pipeline the plugin builds for the slice's, the web demo's and a game's cameras,
Bevy's volumetric pipeline on the slice's hazed camera, the particle compute pipeline and every particle draw variant among them,
and the slice camera's lens: TAA, both depth-of-field passes, both auto-exposure passes and the particles drawn after the resolve.
It writes every ashlar shader stage, and Bevy's volumetric, TAA, depth-of-field and auto-exposure shaders, as the WGSL a browser receives.
The particle pipelines also fit the handheld floor; the handheld tier draws no haze, since it has no sun shadow map.
`just webgpu` runs it with and without `strands`, and CI runs `just webgpu`.
A browser whose adapter offers less is shown a page that says so (`crates/ashlar-bevy/web/webgpu-check.mjs`),
and the module is never started.
What each scene downloads and binds, cooked bytes and map bytes on disk and on the GPU,
is held by `just budgets` against `tools/web-probe/budgets.ron`.
Raising the floor is a decision with an ADR, never a test fix.

**Determinism and validation.**

- Recipes validate with path-addressed errors before any backend runs.
- The generators (`ashlar-organic`, `ashlar-terrain`, `ashlar-world`, `ashlar-material`, `ashlar-cloth`, `ashlar-things`)
  give the same output for the same seed and spec on one machine.
  Each of them but `ashlar-material` has a test that generates twice and compares the bytes.
  The cloth solver's loop is `+ - * / sqrt` in `f64` in one fixed order with no threads, and a test reads its source to keep it so.
  Across machines it is not promised:
  `powf`, `sin_cos`, `atan` and `acos` come from the platform's maths library.
  A material graph's `Sin` and `Cos` are the exception;
  they are `ashlar_material::trig`, plain adds and multiplies that the GPU bake computes bit for bit.

---

## What is built today

What each crate does, and how a game uses it, is in the crate READMEs and the guides;
why it is built that way is in the [decision records](docs/adr/README.md),
and the [changelog](CHANGELOG.md) has what each pass added and measured.
This section points at them, then lists the work that is still draft and the gaps the reviews left open.

### Where each part is described

| Part | Described in |
| --- | --- |
| Recipes, meshing and levels of detail (`ashlar`, `ashlar-manifold`) | [Recipes](docs/guide/recipes.md), [`ashlar`](crates/ashlar/README.md), [`ashlar-manifold`](crates/ashlar-manifold/README.md), ADRs [0001](docs/adr/0001-recipe-domain-and-backends.md), [0005](docs/adr/0005-merged-geometry-and-damage.md) and [0006](docs/adr/0006-baked-buildings-and-lod.md) |
| Materials (`ashlar-surface`, `ashlar-material`) | [Materials](docs/guide/materials.md), [`ashlar-material`](crates/ashlar-material/README.md), [ADR 0003](docs/adr/0003-procedural-materials.md) |
| Rocks, trees, terrain and worlds | [Worlds](docs/guide/worlds.md), [`ashlar-organic`](crates/ashlar-organic/README.md), [`ashlar-terrain`](crates/ashlar-terrain/README.md), [`ashlar-world`](crates/ashlar-world/README.md) |
| The game half (`ashlar-bevy`) | [The Bevy adapter](docs/guide/bevy-adapter.md), [`ashlar-bevy`](crates/ashlar-bevy/README.md) |
| The content step (`ashlar-content`) | [Integration](docs/guide/integration.md#the-content-step), [`ashlar-content`](crates/ashlar-content/README.md) |
| Joints, sway and fracture | [ADR 0008](docs/adr/0008-joints-sway-and-fracture.md), [Joints and breakables](docs/guide/bevy-adapter.md#joints-and-breakables) |
| The streamed slice and its walker | [ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md), [`integration-game`](examples/integration-game/README.md), [Walking on it](docs/guide/integration.md#walking-on-it-without-a-physics-engine) |
| The play layer | [ADR 0012](docs/adr/0012-a-play-layer-that-names-things-by-cooked-ids.md), [Playing it](docs/guide/integration.md#playing-it) |
| Parametric buildings | [ADR 0010](docs/adr/0010-parametric-buildings-are-generators-over-the-recipe.md), [Generated buildings](docs/guide/testing.md#generated-buildings) |
| Sculpted solids and ivy | [ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md), [Grown over a building](docs/guide/props.md#grown-over-a-building) |
| Glazing and houses you can enter | [ADR 0013](docs/adr/0013-glazing-and-houses-you-can-enter.md), [Windows and glass](docs/guide/integration.md#windows-and-glass), [Glazing and houses](docs/guide/testing.md#glazing-and-houses) |
| The looks | [ADR 0014](docs/adr/0014-a-look-you-can-step-through.md), [Looks](docs/guide/integration.md#looks) |
| The browser is WebGPU | [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md), [The browser floor](docs/guide/testing.md#the-browser-floor) |
| Air | [ADR 0016](docs/adr/0016-air.md), [The clock, haze and particles](docs/guide/bevy-adapter.md#the-clock-haze-and-particles) |
| Things | [ADR 0017](docs/adr/0017-things.md), [Things](docs/guide/props.md#things), [`ashlar-things`](crates/ashlar-things/README.md), [`ashlar-cloth`](crates/ashlar-cloth/README.md) |
| The lens | [ADR 0018](docs/adr/0018-a-lens.md), [The lens and soft shadows](docs/guide/bevy-adapter.md#the-lens-and-soft-shadows) |
| Populate | [ADR 0019](docs/adr/0019-populate.md), [Populating a place](docs/guide/props.md#populating-a-place) |
| The station | [ADR 0020](docs/adr/0020-a-station.md), [A second place: the station](docs/guide/integration.md#a-second-place-the-station), [A world whose ground is a hull](docs/guide/worlds.md#a-world-whose-ground-is-a-hull), [The station kit](docs/guide/kits.md#the-station-kit), [The station's tests](docs/guide/testing.md#the-station) |
| Scatter, water and wind | [ADR 0037](docs/adr/0037-a-landscape.md), [Grass and understory](docs/guide/worlds.md#grass-and-understory), [Water](docs/guide/worlds.md#water), [Scatter and water](docs/guide/bevy-adapter.md#scatter-and-water) |
| Budgets and CI | [Testing and CI](docs/guide/testing.md) |

### Draft

These run, and the showcase uses them, but each is thinly tested or approximate,
and the names promise more than the code does.

**Surface shading (`AshlarSurfaceMaterial`, `anti_tiling.wgsl`).**
Stochastic lattice anti-tiling, steep parallax near the camera,
`SmartProfile` weathering, `InteriorMapping`, wetness and puddles from `AshlarWetness`,
and wind from `AshlarWind`.
`ClearcoatProfile` and `AnisotropyProfile` are Bevy's clearcoat and anisotropy.
`StainedGlassProfile` is Bevy's specular transmission, with its haze as diffuse transmission.
`SheenProfile` is a Charlie lobe drawn after Bevy's lighting
for directional, point and spot lights and the environment.
`SubsurfaceProfile` is a wrap scatter for directional lights, not light transport,
and is not drawn on leaves.
A surface piece whose material transmits diffusely, such as a leaf, gets a `TransmittedShadowReceiver`,
so the light through it is shadowed.
`WaterProfile` drawn by the surface shader is an alpha-blended tint over the bed, with ripples, flow and foam worked out in the fragment stage.
With the `water` feature and `WaterPlugin` it is a material of its own, which refracts the bed, absorbs with depth and runs with a cooked flow field (ADR 0037).
Neither was run in a browser or on the handheld tier.
The tests that run this shader are GPU draw tests.
Most check that a frame arrives and a few patches are lit the right way round;
the lobe cases in `crates/ashlar-bevy/tests/draw.rs` measure one patch against another.

**Terrain splat (`TerrainSplat`).**
Four height-blended layers.
Only layer 1, the rock, is projected triplanar on slopes; the other three stretch.

**Dual ambient occlusion.**
A ray-traced bake against a SAH BVH for buildings and rocks, one value a vertex.
A vertex whose hemisphere is mostly buried in other geometry,
under a sill or behind a quoin or a stud, is sampled again part way into each of its faces,
so it no longer shades a whole triangle of open wall as if indoors.
For terrain it is an eight-direction horizon sweep, and for trees a formula of where each vertex sits in the crown.

**Sky (`AtmospherePlugin`, `AshlarAtmosphere`).**
A palette gradient between a zenith and a horizon colour, two Henyey-Greenstein lobes, a sun disc and FBM clouds,
scaled by the camera's exposure.
It is not a Hosek-Wilkie or any other physical sky model.
Aerial perspective is Bevy's `DistanceFog`.

**Natural props, terrain and worlds (`ashlar-organic`, `ashlar-terrain`, `ashlar-world`).**
Seeded trees, shrubs and deadwood,
the broadleaf, birch, olive and shrub grown as a skeleton of limbs, branches and twigs,
with large mass cards in the crown that keep its body once the leaf cards drop out at a distance;
terrain chunks graded around building pads, with carved rivers and roads,
whose levels of detail keep a full-resolution border so neighbours at any two levels meet;
and `WorldSpec` worlds cooked by `Content::write_world` and streamed by `AshlarWorld`.
The streaming rule is held by the unit tests in `crates/ashlar-bevy/src/world.rs`
and by one headless test in `crates/ashlar-bevy/tests/cooked.rs`.
The preview's `river-kingdom` scene composes the whole world into one mesh.
`world-frames` in `tools/web-probe` streams it as an `AshlarWorld`, to measure it, and so does the template game.

**Ivy over a building (`ashlar_organic::ivy`, [ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md)).**
`grow_ivy(&IvySpec, &IvyHost)` walks seeded stems over a meshed building and cooks a `Prop` in the building's frame,
with woody stems, leaf cards, wind weights, three levels and `ashlar:ao_sky` ray traced against the host.
`IvyHost::from_meshed` keeps it out of a box round every portal and room.
The walker is a ray-reprojection walker and not botany: it steps along the surface, finds the surface again by ray and turns corners by ray, and it does not hang or trail.
The leaf is the broadleaf sprig card, darker and with no autumn in it, and no ivy leaf was drawn.
The tests hold every stem vertex at least 4 mm and every leaf vertex at least 1.9 cm clear of the host, by lattice rays, with no vertex inside the host or a keep-out,
on a wall, an overhang, a column, a corner, a ledged wall with a plinth and a string course, a slot, and the stone keep, the timber cottage, the villa and the stone bridge.
`crates/ashlar-organic/tests/ivy.rs` and `examples/showcase/tests/ivy.rs` hold it.
It is Draft because nobody has looked at the repaired ivy: the renders under `target/roadmap-stages/stage-4/renders/` show the first walker, sunk into the plinth course,
and the second walker's look, its coverage of the keep and its shade on the wall behind it are unjudged.

**Showcase and web demo.**
`examples/showcase` builds the scenes, including `hero-gallery`, `stone-keep`, `timber-cottage`,
`stone-bridge`, `metropolis` and `river-kingdom`.
The keep, the cottage, the villa and the bridge are dressed at real dimensions,
and their tests (`examples/showcase/tests/keep.rs`, `cottage.rs`, `villa.rs`,
and the unit tests in `src/hamlet.rs`) hold closed solids, walkable gates and doors,
what each level of detail keeps, and a triangle budget.
`examples/web` offers twelve of them in the browser, with live material re-baking on one thread.
It loads the block-compressed maps where the adapter samples BC, the ASTC maps where it samples ASTC and not BC,
and falls back to the raw copy when the chosen copy fails to load;
`maps=raw`, `maps=bc` or `maps=astc` in the query string loads one copy,
or the raw one, with a warning, when the adapter cannot sample the copy named.
Its handheld quality draws with `SurfaceQuality::HANDHELD`.
No terrain, organic or world scene is in the web demo; the integration template streams one.

**Generated room layouts (`ashlar::layout`).**
Every generated building is connected and fights for depth nowhere, and the layout inside it is approximate.
Rooms follow their weights roughly: a cut snaps to 5 cm and keeps clear of corners, the street door and the stair core,
and 243 of the 4,628 rooms over 300 seeds hold more than one request because no cut was acceptable.
A window that misses its bay's run slides within it and a bay that still takes none is blind, so a dressed house shows a window or a shutter in every bay;
the plain `seeded_spec` lots still lose 14.3 % of their bays to a wall without a window (250 of 1,749 over seeds 0 to 47, from 22.2 %).
Adjacencies are wishes, there is one kind of stair core, and every storey shares the footprint.
The acceptance test holds connectivity and depth, and nothing holds how a layout looks.
The furnishing and the finishes are Draft in the same way: tests hold that nothing stands through a wall, a swing or a corridor and that the rooms are connected,
and the look of a room, its lamps and its palette were judged on stills.
30 of 1,382 rooms over 192 houses lack a required piece, every one a bed.

**The air's look (`examples/integration-game/src/air.rs`, [ADR 0016](docs/adr/0016-air.md)).**
The tests hold where each effect stands, which lights scatter, that the GPU agrees with the CPU mirror and that no light crosses a wall in the haze.
Nothing holds how it looks. The presets, the haze's densities and gains, the dust's count and brightness and the smoke's colour were tuned by an agent on stills, in a few rounds,
and the owner has not seen them in a window or a browser.
The dust shows more as specks lit by the day's pendant than as dust in the beam, the night's lamp cones band in `heavy`, and the sun's shaft shows the march's steps as fine striations.

**The space sky (`AshlarSpaceSkyMaterial`, [ADR 0020](docs/adr/0020-a-station.md)).**
Five tests hold the uniform, the planet's checks and the environment light's energy, and one GPU case draws the dome and holds a lit limb against a dark one, the stars isolated and two draws equal; the browser floor holds it in both tiers on a noop device.
Nobody has seen it in a browser.
The planet is analytic: continents, mountains, clouds and night lights are noise in the shader, not a model of a world, and its colours were tuned by an agent on stills.
The environment light is 64 texels a face on the CPU and leaves the stars out, and one planet in one fixed sun is all the station tried.

### Known gaps

What the reviews of 2026-11-12 and 2026-11-13, and the gap-closing pass after them, left open.

Geometry:

- Sweeps are checked for local folds and tangles only.
  Two distant parts of one sweep, such as overlapping helix turns, can still meet.
- A `Shape::Deform` over a sweep or revolve keeps the UV field of the undeformed solid.
- `Intrinsic` UVs are metres along U and a normalised 0 to 1 along V,
  so texel density across a profile depends on its perimeter.
- Triangles of a cut or merged sweep that touch a cutter face can differ in UV from the sweep alone,
  and sweep and loft faces get no coplanar sliver cleanup.
- A level of detail can coarsen a valid sweep into one validation refuses.
- Baseboards stop short of every corner and do not mitre,
  and L and U stairs have no railing on the landing.
- The old `Roof`, a `[w, d]` rectangle, is unchanged:
  a hip roof turns into a pyramid when its sides are within 0.2 m,
  and its decks are thick vertically, not across the slope.
  `FootprintRoof` has neither gap.
- `Deformer::Bend` folds past its radius, and the `SculptWobble` amplitude bound is not a proof that it cannot fold.
- `MeshedBuilding::pick_ray` tests every triangle.
  `CachedMesher` has no size bound and is used only by tests.
- The old `Roof`'s slopes take `UvMode::Box`, projected from above,
  so tile and slate courses are stretched by the slope's pitch,
  run down the slope on hip ends, and lap the wrong way on the back slope.
  `FootprintRoof`'s slabs take `UvMode::Slope`.
- A revolve's U is each vertex's angle times its own radius,
  so on a sloped face (a cone, a corbel table) the pattern shears.

Levels of detail:

- The city's stand-ins draw their windows with `library:far-facade` and `WindowLights`,
  and cost the metropolis +2.7 % cooked bytes over no stand-ins (4.77 to 4.90 MB)
  but `metropolis-large` +10.5 % (9.61 to 10.61 MB), over the +5 % they were meant to.
  What is left is the shell's faces, about ninety a building, each with four vertices of its own;
  a stand-in is unique to its building because its UVs carry the building's rows of the lit pattern.
  Drawing no crown and no topper at level 2 at all still leaves `metropolis-large` at +7.4 % (measured),
  so keeping them as shared placements, at two to four more pieces a building, would not reach +5 % either.
- A banded tower's three tiers are three far facade bakes, so 3 of the 235 buildings of the two metropolises are six pieces at level 2.
- A far facade bake is four maps at 256 texels, and the emissive one is an RGBA half-float image in the raw and ASTC copies
  although it is grey: about 0.7 MB on a phone's GPU a family, eight families (inferred from the format).
- Seen at an angle a far window hides the strip its reveal, fin or blade would, by a second read of the emissive map;
  a face read at 250 m and 30 degrees still glows within about 15 % of level 1's,
  more on a frame tower's top tier, whose windows are a little taller than its family's.
- The far facade's glass is the office window's in quarter-bay cells, but its slab edges, reveals and head shadows are baked,
  so by day they do not follow the sun as level 1's do, and an oblique face reads up to a quarter lighter than level 1's.
- A corner's light line at level 2 is a box's front and sides from the tier's foot to its roof;
  level 1's sits in a channel, so seen nearly edge on the two levels show it over lengths that differ by a few storeys.
  A roofline band ten centimetres tall is under a pixel from 600 m at either level, and which level's band catches a pixel is luck.
- A stand-in's shadow is the shell's, so fins and reveals no longer shade their own facade,
  and a room behind a window is inside the shell and in its shadow.
  A stand-in drawn only inside a merged group or a cell has no piece to copy, so its placements cast as drawn.
- A `Floorplan` wall still costs about four boxes per opening at level 2; no stand-in replaces it.
- The `Floorplan` shut leaf wears the plan's door slot, which defaults to its trim slot,
  and the villa binds none, so at level 1 its front door still reads as a deep shadow rather than a painted door.
  The leaf starts by feature size, which matches the default ladder; a custom ladder has to match it.
- A mesh two levels share keeps the nearer level's occlusion,
  so a far tower carries the contact shadow of what its near level drew.
- Collating parts cut the visible pieces of the metropolis's opening view 2.1 times (22,119 to 10,696), not five.
  No per-storey, per-material grain reaches five, because a storey wears a dozen materials;
  `LodPolicy::cell` reaches it at level 2 for 3.5 times the cooked bytes.
- The keep, cottage, villa and hamlet are not collated.
- The showcase's swept trim (the villa's hoods and sills, the cottage's gutters) drops at level 1 by the thin rule;
  `lod_size` would keep it longer, and the showcase has not chosen.
- `Content::write_building_with_props` bakes a scene with its props per level, and nothing in the repository calls it yet.

Shading:

- The wrap scatter sees directional lights only; the sheen does not see rect lights.
  A stained pane needs an HDR camera:
  without `Hdr`, Bevy 0.19 draws a pane black where the frame behind it is black,
  and the plugin logs a warning when it sees that.
- A stained pane casts an opaque shadow and no coloured light,
  and a pane, water or blended glass behind a pane is not seen through it.
- Strand and card materials transmit light but get no `TransmittedShadowReceiver`,
  so the sun lights them from behind inside a building's shadow.
- Nothing gives an environment reflection a local occluder.
  Where the bake sees a fifth of the sky or more, metal and coated surfaces mirror all of it,
  so the gilded lamp under the `hero-gallery` vault reads pale.
- Leaf albedos are reflectance plus transmittance at the published values, which brightens the autumn crowns
  but not the green ones: the remaining gap to the old picture is the glow the shader no longer adds.
  The pines are left dark, at the top of the published needle range;
  livelier conifers would be a deliberate tint on a `showcase:` definition, an art-direction call not yet made.
- The sky's environment cubemap is a different function from the dome,
  and on a camera without HDR the dome is not tonemapped.
- A change to `AshlarWetness` or `AshlarWind` rewrites every surface material asset,
  which re-prepares each one's bind group.
- The surface shader is one file of about 2,860 lines, with most features as runtime branches.
  naga writes every pipeline the plugin builds as the WGSL a browser receives, which `just webgpu` holds on the noop device,
  and `just browser-check` compiles every stage in Chrome's own compiler on this machine.
  WebGPU has no pipeline cache, so a browser compiles each material and camera combination on first sight,
  and how long that stalls a phone is unmeasured.
- `SurfaceQuality` is one setting for the whole app, not per camera,
  and changing it recompiles every surface pipeline.
- Terrain is authored as `AntiTilingMaterial` and drawn through a `TerrainSplatMaterial` twin.
- Height maps are `R16Unorm`, which a browser's WebGPU cannot name.
  On a device without 16-bit normalised textures the plugin narrows each to `R16Float` as it arrives,
  which no phone has run: a desktop browser loads the BC copy, which carries no height map.
- The ASTC copy has never been drawn on a real phone, or on any GPU:
  neither this workstation's Vulkan adapter nor headless Chrome samples ASTC.
  It is checked by decoding every file with astcenc and an independent decoder against the raw bake,
  and the demo's fallback to raw on an adapter without ASTC is checked natively;
  the shader's read of an ASTC normal map's y from alpha has run on no device.
- A phone without ASTC (older Android GPUs with ETC2 only) still loads the raw copy at four bytes a texel.
- On a phone, emissive maps stay raw half-float, because ASTC's HDR profile is a separate GPU feature,
  and impostor atlases are raw: `Content` writes them in BC or raw only.
- Moving and wind-blown geometry writes no motion vectors,
  and a mirrored instance gets an inverted bitangent on the compact vertex path.
- A GPU bake's pinned arithmetic roughly doubles the driver's compile time;
  `GpuBaker::with_arithmetic(Arithmetic::Plain)` trades it back for per-cell differences from the CPU bake.
  The pins hold against one driver by measurement and against others by reasoning.
- At a moved `warping`, the cobblestone's GPU bake and CPU bake disagree on height by 6.4e-3
  against a conformance budget of 1.2e-4, a texel tie at a moved cell boundary.
  Its defaults agree; the disagreement was not chased.
- A shader-delivered material draws with the GPU's own `sin` and unpinned arithmetic,
  so a graph that hashes cells with a sine can draw a cell differently live than in its bake.
- `library:brick` repeats every 1.4 m with no anti-tiling, which would cut its courses,
  and the millimetres its parameters name are 0.7 of a millimetre on a wall.
- The cell flood fill can merge touching cells with near-equal IDs;
  `Splatter`'s `rotation_steps` does not quantise as documented;
  trim sheets tile along U only, with no gutters between bands.

Worlds and runtime:

- Portal culling stops at five portals deep, so the far end of a long enfilade can be culled while in view,
  and it treats any thin slab between stacked rooms as open floor.
- A far chunk is a respawn of the files a near chunk reads, with the near levels left out, and not a merged mesh:
  there are no merged far chunks, and a building cannot carry an impostor, since an impostor is a level of a prop.
  The filter is by distance band and not by visibility,
  so a structure standing more than the ring's overhang (20 m) outside its chunk's square could lose a near piece for a frame or two at the handover.
  No structure in the settlement does.
- A chunk's terrain is one file per chunk and is never held, so it spawns a frame or two after what stands on it;
  the chunk is hidden until it has.
  Under the default retention a structure taken again past its release distance uploads in one 21-30 ms frame,
  and an asset's first spawn creates its materials and starts its maps' loads in the frame it spawns
  (17 ms of `prepare_assets` in one frame of the river kingdom).
  The template avoids both by holding every file and waiting behind a loading screen; the library's behaviour is unchanged.
- Splat layer arrays are stacked on the main thread.
  A layer whose image is in the main world without its pixels is loaded once more,
  and one that waits five seconds logs a warning; no test drives that path.
- River water level steps on the inside of a bend, roads step on tight bends,
  and the water ribbon is resampled differently at each level of detail.
- `GeneratedWorld::compose_scene` merges parts of different structures that share an id.
- Scatter stops short of chunk borders, and cooked neighbours can differ by under one quantisation step in height.

Performance and measurement:

- Stand-in shadows cut the sun's casters natively (20,818 to 5,208 in the metropolis overview),
  but their effect in the browser, which draws three cascades, is unmeasured.
- `metropolis-large`'s near and mid views are 16-17 ms a frame natively on a shared machine,
  most of it per-entity visibility work on level-0 pieces, which stand-ins do not touch.
- No browser frame time was taken on WebGPU: the full tier with three cascades, night shadows, shadow-casting interiors and SSAO,
  the handheld quality and real phones are all unmeasured, and the phone gains are inferred.
- Who sees the page check's refusal is unknown. The browser floor is 24 sampled and 8 storage textures per stage;
  Chrome gave this machine's RTX 4090 48 and 8 and SwiftShader 16 and 4,
  and what Safari, Firefox and Android GPUs report has not been read.
- The handheld tier's sky is filtered on the CPU at startup, some four million lobe weights for each of two skies, and nobody has timed that in a phone's browser.
- The page check's refusals for a missing feature, and its handheld link, were run against fake adapters in Node and never in a browser that lacks a feature.
- Bevy warns once per mesh layout that the default normal prepass expects vertex normals, which cooked meshes do not carry, in the browser as natively;
  whether SSAO reads a meaningful normal on a cooked mesh was not checked.
- `held_to_browser` keeps `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`, because Bevy picks SSAO's storage format from the adapter, so it does not catch a format a browser cannot store or filter; the noop test does.
- Trunk's preload fetches the module before the page check runs, so a refused visitor may still download it.
- The browser smoke test has run on the slice on Vulkan and on the slice's refusal on SwiftShader, and on four demo scenes on Vulkan (`just browser-check`, 2026-11-19).
  Its SwiftShader demo half (`interior:phone` and `stone-bridge:refused`) and the Web workflow (`.github/workflows/web.yml`) have never run end to end,
  here or on GitHub, and actionlint has not checked the workflows.
  Whether SwiftShader's WebGPU loads the phone scene within the test's 300 s on a hosted runner,
  and how long the content step takes on its four cores, are unknown.
  Headless Chrome 157 puts no WebGPU canvas into a screenshot, so the one-colour check is off by default and a run passes when its console is clean and the queue submits after loading:
  a build that draws every surface black passes. Reading the frame back through a `COPY_SRC` canvas texture would close it, and is not built.
- `budgets.ron`'s `wasm` ceiling was set from the GL build (38,714,635 bytes raw, 12,622,663 gzipped).
  The WebGPU demo's module with the particles, 35,481,022 bytes raw from `just site` on 2026-11-19, is 8.4 % under it, inside the 10 % margin,
  so `just budgets-propose --wasm target/web/dist` kept it.
- `just webgpu`'s grep gate exempts all of `ROADMAP.md` and every ADR, so a new ADR or a non-history section of the roadmap that points a reader at the GL path is not caught.
  Narrowing it needs a marker on the dated stage records.
- The installed `ashlar` plugin skills outside this repository, which `ashlar:ashlar-game-setup` and `ashlar:ashlar-runtime` come from, still teach WebGL2 builds.
- CI holds what a chunk spawn creates and never milliseconds; `just spikes` holds the frame spikes of walking the settlement,
  on one workstation (an RTX 4090 over Vulkan), and its `native` ceilings are that machine's.
  The walk is `world-frames`' view, with its own sun and sky, and runs neither the game's day cycle nor its storm,
  so whether each of the storm's sixteen weather steps costs a visible frame,
  and whether the sky's re-bake about twice a second shows as a spike on a desktop GPU, are unmeasured.
- The content step's scene map report counts every material a recipe declares, not what its pieces bind,
  so it overstates some scenes (city-landmark 57.7 MB against the 27.6 MB its pieces bind); the budgets use the drawn figure.
- A cold content step for the web demo is dominated by material bakes,
  and running several cooks and bakes at once raises its peak memory by 29-42 % over a serial run.
- Override variants bake a set per distinct colour; a masked tint that would let eight hull colours share two sets is designed, not built.

Showcase:

- `library:dressed-stone` at 2 m is still mostly an even beige, its figure faint and its quoins alike;
  in the keep's sun it is near white, which is the binding's pale colour;
  its `perpends` fall evenly, two to the metre; and `weathering` darkens it by under 3 %.
  The cottage's porch cope, sills and gable copes are still one piece each.
- `library:beam-oak`'s 0.5 m repeat across the grain shows four times on a flat 2 m patch, the same knot stacked;
  it is for members, whose sections are under a metre round.
  The cottage's arched braces all start their grain at one place (a curved sweep takes no offset),
  V is scaled by an element's mean section perimeter, up to about 40 % off a single stud's,
  and the sills, a redder board, read as a second timber beside the frame.
- `library:pantiles` reads newer and more uniform than the tiles it replaced, the S more shading than relief;
  the villa's hip slopes stretch their tiles, which is the merged group's planar UVs.
- The cottage's `timber_frame` slot no longer holds the frame, which is `frame_oak`;
  its furniture, stair and the keep bind by that name, so it was not renamed.
- The rocks' crag does not pass at 2-10 m: its faces are soft and its bed lines faint,
  because a 12,000-triangle near level on a 9.5 m crag has 20-25 cm triangles and a 10 cm groove does not survive.
  Scree is still too regular, prisms rather than broken slabs, and hoodoo caps are smooth ovals.
  The crag's vertices are about a third over the old rocks' per triangle,
  and up to five edges a level (13 on an 80 m crag) are shared by four triangles where two walls were collapsed together.
  The rock materials' polygonal crackle reads as masonry at every distance.
  The alpine and timberline crags were judged only at gallery distance.
- The keep's and villa's string courses bind dressed stone with `perpends`, which changes all four maps.
  The keep's map budget rose with it: its raw maps' ceiling on disk went from 7.9 to 9.3 MB (+18 %) and on the GPU by 12 %.
  Whether the course joints are worth that on the web is not decided.

Parametric buildings:

- The portal culler sees a polygon room as its bounding box, so it draws more than a room's own volume and never less.
- A roof's collision is a hull per slab, so a face beside a reflex corner collides above the drawn roof over the valley.
- Gables stand only on triangular hip ends, and a mansard takes none.
  A gable end whose neighbouring edges are not square to it has slab rake faces that do not lie flush on the barge board,
  and at a gable corner a small triangle of slab underside shows under the rake's overhang.
- On a fold of more than about 58 degrees between face normals the cap's top meets the slab top inside the groove's opening,
  which reads as a small step beside the cap.
- The fascia and curb sweeps refuse a corner sharper than about 47 degrees and a notch too narrow for two boards,
  with the sweep's own message under `parts[{id}].elements[fascia_n].geometry.path` and not a `FootprintRoof` path.
  A check ahead of the sweep would name it. Generated lots never meet it.
- A collapsed skeleton loop of three or more vertices with no area is not retired specially.
  It never occurred in 360,000 random footprints, and it would come back as an `internal:` skeleton error and not a wrong roof.
  The skeleton's tests hold node distances to `1e-6` of the footprint's diagonal and not `1e-9`,
  because a node stands for every event within its cluster radius.
- Polygon floor slabs are `Geometry::extrude`, which goes through the kernel's `CrossSection`, and mitred and non-convex pieces are hulls.
  If a generated building ever shows open edges along a slab, that is the first place to look.
  The plan test's open-edge count nets directed edges, so two solids that meet only along an edge count as closed; its outside probes catch a missing mitre.
- A slanted partition's burial check looks only at the exterior walls that end at the junction vertex.
  A room so small and sharp that its face ring folds is refused by the part builder at `parts[...].elements[ceiling]` and not at the room's path.
- A cutout needs a rectangular room above and below.
- The solver refuses holes, builds one U-switchback core, and keeps one footprint and one eave height for every storey.
  Its guard rail stands on the top storey only and covers the first flight, so the 0.1 m well between the flights is open there.
- The street door is in the middle of the street edge with an entrance module round it only when the default grammar's `street` row fits.
- Whole generated buildings were swept for 300 seeds after the last solver change, and roofs alone for 10,000.
  Seeds 300 to 1,000 were probed once before the roof fix, 699 of 700 clean, and have not been run since.
- `reported_windows_lie_inside_one_exterior_run_of_their_room` holds the layout report against the building's walls,
  and `Floorplan` already refuses a window across a partition, so the test cannot fail alone.
  Reading the positions from the built window portals was left undone.
- `UvMode::Slope`'s lap direction was judged by eye on one close render, where each course's dark lower edge sat at its foot,
  and the pantile's roll side could not be judged at that distance. No test reads the pixels.
- The `parametric-street` scene is not in the web demo's catalogue or the budgets, and `just content` has not baked it.
  Its level-0 triangles are held to a ceiling of 104,300, the 83,426 measured plus a quarter.
- `BakedError::Version` prints the full file's version in its message, so a refused cooked file says "this reader reads version 1".
- The rectangular plans the stage changed (the villa, the timber cottage, the stone keep) have new cooked bytes.
  `just budgets` passed at the end of the stage, with the villa's level 2 materials and the city landmark's level 2 batches at 0.0 % headroom.

Sculpted solids and ivy:

- The kernel's level set can keep two vertices at one position where two thin sheets of a field touch.
  The showcase beast shows it at 0.024, 0.030 and 0.072 m and not at 0.018 m.
  Extraction welds them, so every edge is still used once each way and the solid re-imports, but its Euler characteristic is odd and a shading normal there averages two fans.
  A fix belongs in extraction, welding only within one kernel vertex's fan, which every shape shares, or in the field.
  A sheet thinner than the lattice comes out in slivers that the weld collapses.
- A field's bounds are held by sampling and not proved.
  A displaced field is not a distance bound, an ellipsoid and a blend answer under the distance, and the bounds grow to cover them.
  A thin ellipsoid under a wide blend broke them once, which is fixed and tested, and a shape no test samples could do the same.
- A sculpt costs about `5.3 * area / edge²` triangles and the author picks the edge by hand.
  The carved keep draws 50,991 at level 0 against about 39,300 for the plain keep.
  It is not in the web demo or in `tools/web-probe/budgets.ron`, and `just budgets` was not run, since the plain keep's recipe is unchanged bit for bit.
- A sculpt has no UVs of its own.
  `UvMode::Triplanar` shows a seam where the dominant axis changes, and its shading normals are the mesh's and not the field's gradient.
- The gargoyle is approximate.
  Its wings read as large fins and its head as a dog's more than a demon's, a dark shading notch sits on one wing,
  triangles of the wall behind it show the per-vertex occlusion darkened in a patch, and its jaws are shut: a mouth round the spout was too thin to stay manifold at a 3 cm lattice.
  Its tail is a rounded box blended into the field, because a kernel union of a block left slivers under the weld.
  The showcase's two-manifold check does not re-import into the kernel, since the showcase does not link it.
- Ivy keeps nodes wherever the surface normal moves at all, so a host with many turns coarsens less.
  The repaired ivy on the stone keep is 0.41 and 0.11 of level 0 at levels 1 and 2, and the chord guard that keeps a coarse level from cutting a corner has no test of its own.
- `IvyHost::clearance` reads along 26 lattice directions, up to about 8 % over the true distance on a face at an angle to them,
  and the conformance tests use the same function, so they agree with the walker and not with an independent measure.
- Ivy cards are opaque to the building's own occlusion bake, so a patch of leaves darkens the wall behind it more than a card that is about 40 % covered should.
  How much was not measured.
  The fix is one line in `level_occluders`, which skips element meshes carrying `ashlar:ao_sky` as the prop cook does,
  but it changes the cooked bytes of every scene with props and moves the budgets, so it is the owner's call.
- A portal's keep-out reaches 60 cm either way through the wall, and the keep's walls are 60 cm thick.
  No vertex entered a keep-out on any of the four hosts, and the gate's reveal was not judged by eye.
- Ivy was grown over four hosts, each from three roots, and the time to grow and cook the keep's was not measured after the walker was repaired.
  Before the repair it was 15.2 s, most of it zig-zag.
- The `ashlar` plugin's building-authoring skill, which does not live in this tree, does not know `Geometry::sdf` or `ashlar_organic::ivy`.
- The rocks are as they were.
  The crag's gap above, the scree's prisms, the hoodoo caps and the four-triangle edges stand: this stage did not touch the rock mesher.

Joints, sway and fracture:

- A swing is drawn, not simulated: its angle is a function of wind, time and the pivot's position,
  a flexing banner bends by an angle that grows with depth and is not cloth,
  and a swinging piece has no collider because the CPU never knows where it is drawn.
- Occlusion is baked at position zero against the static building only,
  so an opened door keeps the contact shadow its jambs gave it shut; shards carry no baked occlusion.
- Beyond level 0 a `Floorplan` door reads shut, because the plan's shut-leaf stand-in takes over from level 1.
  The cottage's leaves take `lod_size(0.0)`; the keep's gate and postern leaves do not yet,
  so where the thin rule keeps them, an open leaf and the shut stand-in can draw together.
- A shard's collider is the convex hull of its surface, so a shell piece of a hollow crate collides as if filled.
- The preview draws joints at position zero and does not sway; moving and swaying pieces write no motion vectors.
- The level holds file a joint's pieces at the joint's translation when they file,
  so a long slider keeps its old band centre, and `CookedBuilding::bounds` is fitted at position zero.
- A reload of a changed file respawns the building with every element intact and every joint at `initial`.
- The physics mapping in `docs/guide/integration.md` has not been run against Avian or Rapier.
- Shards are cut from level zero only, so a coarser level that simplifies a fracturable element still breaks into level zero's shards,
  and `BakedBuilding::level(i)` carries no fractures; the cooked and full files do.
  The content step meshes each fracturable element a second time for its bounds,
  which a `CachedMesher` answers from its cache and a plain `ManifoldMesher` pays about a millisecond for.
- Every spawn of a cooked building clones its shard handles and piece labels, though a break reads them from the cache.
- A joint's pieces carry `Transform::IDENTITY` under their joint entity,
  so `examples/web/src/streaming.rs`, which bins pieces by their own `Transform`, puts them in the root's cell.
  That is harmless while only the metropolis streams, and wrong for a jointed building it streams later.
- `the_keep_gate_leaves_block_the_gate_shut_and_clear_it_open` walks the gate along the seam between the two shut leaves,
  where "blocked" rests on a point within a micrometre of a box face; lines either side of the seam are not tested.
- `keep-yard` turns the whole keep half round in `yard::keep_pose()`, because the web demo's camera frames every scene from the south-east (+X and +Z)
  and the keep's gate faces -Z; a per-scene yaw in `DemoScene` would let the keep stand as authored.
- The demo's shards fall straight to the ground with no collision between them,
  so a heap interpenetrates and a crate stacked on a broken one floats until it breaks too.
  The frame time at a break was not measured, `timber-cottage` was not captured with its jointed doors,
  and sway and the turning sails were checked only by the GPU draw test, not by eye.
- `break_elements` warns and does nothing when a break arrives during a respawn after a file changed, while the template is gone.

The slice:

- It has been built with trunk and run in headless Chrome on WebGPU, which drew it and read its console clean, and nobody has walked it to the bridge in Chrome or Firefox.
  Its module is 42,920,330 bytes raw and 13,125,565 gzipped, over the 40 MB raw mark set for it: the feature list is a cut-down `default`, the GL backend is out and wasm-opt runs at `-Oz`, and the size pass is not done.
  The web demo's module is held under 39.8 MB raw; whether the game takes the same is an owner decision that is open.
- The walker is approximate, and says so in `walk.rs`.
  Ground is the terrain under the capsule's centre, so on a 30 degree bank the downhill rim dips about 0.17 m into the slope.
  A cliff collides as the convex hull of its mesh, so its overhangs are filled.
  A shrub or a fern, a sphere under 0.75 m, does not block, and the cottage's stair is one ramp hull and not a hull a tread.
  A walker wades the river and cannot crouch or swim.
- The play layer has no sound, no saving and no health.
  `view::Footfall` and `play::Say` are the seams for sound, the state a save would keep is seven resources with no format behind them,
  and `StepEvents::landed` carries the impact speed for fall damage.
  The houses' loose books and tableware can be taken; nothing else in the settlement can be picked up from the world, and there are no signposts.
- Nobody has played the slice in a window.
  The jump's feel, the eye on the cottage's stair, `F3`, the look hint and a click on a panel row were not seen, and 13 px text was judged only on native 1280 by 800 stills, not in a browser at a device pixel ratio of 1.
  The HUD's panels read dark over a sunlit wall.
- A shard rests on the support under its centre and does not touch another shard, so shards balanced on corners or lying over an intact neighbour are possible.
  The respawn's re-break and the lock's shutter are tested on hand-spawned roots and joints, not on a streamed near and far swap.
- The play layer's state key is the root's position rounded to the metre, so one asset placed twice within a metre is one chest.
  `AshlarPlacement` in `ashlar-bevy` would fix that and does not exist.
- The fence is the chunks' bounding box and not their union, so a world with a missing or L-shaped chunk layout has fenced ground with no terrain, where a jump hangs.
  The settlement's five by three grid is full.
- Running downhill, the eye sits up to about 0.1 m high until the flat, because a terrain lift is not reported as a step.
- `slice_jump` looks one level down for what a walker can stand on, so a roof reachable from a high floor far from its stair is not seen.
  `just slice-check` runs it.
  The ray's cost, 10,000 casts in under 5 ms, was not measured.
- The HUD's text is ASCII, because Bevy's default font has nothing else, and it sits on plates because bare text read badly over bright walls and a dusk sky.
- The browser's pointer lock after a panel closes has not been tried.
- The storm has no falling rain, because no rain material exists.
  Under a full overcast the sun's key light still casts hard dark shadows, which is `AtmospherePlugin`'s light and not the slice's.
- The far keep is 80 pieces, near 192, and a far chunk draws each structure's own far levels.
  Merged far chunks (HLOD) are the lever if the far ring ever costs more than that.
- The content step never deletes a directory it did not write, so a checkout that ran the template before it streamed a world keeps `buildings/village.ashlar`
  and about 3.5 MB of old material sets until `examples/integration-game/assets` is removed.

Air ([ADR 0016](docs/adr/0016-air.md)):

- The sun's shadow still flickers a little as the day turns, under the temporal resolve: `just slice-flicker` counts 54 to 88 changed pixels on `sun-patch` and 46 to 98 on `beam` in `plain` over consecutive frames ([ADR 0018](docs/adr/0018-a-lens.md)).
  The worst `beam` counts are a blob in a tree canopy through the window, which sways by Bevy's own time until the check stops the clock. A finer shadow anchor than 16 m is the lever left.
- In `soft`, in 6 of 8 flicker runs, one pair of stills differs over most of the frame by about 3 %, 19,000 to 41,000 changed pixels, with every clock stopped, the air on or off and the film on or off.
  It is bloom's: `plain` with the day bloom steps too, `soft` without it never did. Something above white in the frame changes between frames and the main world's inputs do not; the source is not found.
  The check counts in `plain` to avoid it, so the step may show in play as a pulse of the whole picture by day in `soft` and `heavy`.
- The environment map steps every 2.5 to 4 s as the quantised sun moves, a small change in reflections, and walking across a 16 m shadow anchor shifts the grid by under a texel in one frame. Neither was changed.
- On a camera without a temporal filter the haze has a still dither and no jitter, so the shaft shows the march's steps and the night's lamp cones band in `heavy`; indoors it marches 96 steps. The slice's full tier is temporal and marches 48 with a moving dither.
- Only shadowed lights scatter, so fires glow by their flames and bloom and not in the haze; a shadow unit on the camera's room's hearth by night would give it a glow, at about 1 ms.
- The haze is laid over glazing and over particles unattenuated, since Bevy draws it after the transparent phase; with thin haze it does not show in the stills.
- Particles draw on `Hdr` cameras only, are not sorted one by one, write no depth and no motion vectors, do not collide and cast no shadow.
  On a temporal camera they are drawn after the resolve, so they lie over the haze and over a pane in front of them, and depth of field blurs them by what stands behind them.
- A generated house's stack stands on its roof with no flue through the rooms above its fire, and the stone house's two stacks stand low on its hip near the eave.
  The rule that two fires within 1.2 m share a stack is built and no house of the four exercises it.
- No rain: particles do not collide, so rain would fall through roofs.
- The houses' cost ceilings in `each_house_costs_what_the_design_allows` rose by two pieces a stack a level, which the per-level check allows, and the measured cost is 6 near and 4 far a house, so the total ceiling has margin the measurement does not need; a tighter figure needs the ignored release cook.
- The haze and the particle simulation record no GPU time on their own: Bevy's volumetric pass has no span, and the particle span `ashlar_particles_simulate` is recorded before `RenderGraphSystems::Begin` clears the frame's spans, so it never reaches `DiagnosticsStore`.
  The cure is to run the dispatches inside the render graph after `Begin`; the review found it and it is not done.
  At 1280 by 800 the frame is bound by the CPU on an RTX 4090, so the A/B shows the cost only as noise; a weaker GPU and every browser are unmeasured.
- Two stills of the tour with a tree in their window, `hearth-fire` and `candle`, differ between runs, because trees sway by Bevy's own time and not by `AshlarClock`.

Things ([ADR 0017](docs/adr/0017-things.md)):

- Nobody but the agents that built them has looked at the families. They were judged on 800 by 600 stills against the fidelity checklist in the design, and several items are short.
- A village bed's cloth is laid on the mattress in seeded wrinkles, not solved: the solver hung a stiff blanket as a flat plate. Its folds are up to 34 mm deep in the 58 mm between the mattress and the footprint's side, which is shallow and regular beside a real blanket's.
  Nothing bunches at the foot or tucks under the mattress, and the stripped mattress reads as a slab.
  A laid cloth is measured against the mattress, the rails and the footprint and refused if it fails, and its ridges stop short of the mattress's edge, where they would stretch it.
- A slept-in bed is told by its blanket thrown back askew over a rucked sheet, not by a heap.
- The solver still drapes the bunk's slept-in blanket and its curtain, trying calmer settings in order until one passes its limits. Cloth is level 0's alone, and level 1 draws a slab.
- One rule of the grid, that a thickened sheet's back takes its front's diagonal, has no test that fails without it.
- Books have no headband, a thin book's spine band wraps onto its boards, open pages are smooth, and a shelf's `row` books have no joint groove. At the slice's 512 bake a cover's texel is two millimetres, so its weave is coarse and its gilt thin.
- The household's furniture is chamfered boards with a sawn trestle and panelled doors: no mouldings, no turned legs, no visible joints.
  A `row` book with raised bands costs about 110 triangles a band, so the slice's shelf books have none.
- `showcase:earthenware` is laid at a 0.12 m tile with finer crazing, which a test holds and nobody has looked at in a render; `showcase:pewter` has the old fault on the forged-iron graph.
  Tableware varies in size and instanced tint only.
- A lying shelf book's spine round is a third of what it was, and the dresser's plates are turned plates now; neither was looked at in a render.
- `scifi:bunk`'s blanket is a flat plate, `scifi:slate`'s screen reads as static, and the desk stack's covers are the book atlas's pastels.
- Leather's burnished edges are by patch, because the smart profile's edge wear lightens a dielectric's arris; `showcase:book-leather` differs from `book-cloth` in gloss and grain, not colour.
  The anodised metal's brushed highlight and the cloths' sheen were not judged in the engine at close range.
- `wool-twill`'s stripes repeat every 0.5 m, so a blanket is banded, not striped at its ends; the linen's hem and the ticking's tuft buttons are not drawn.
- The chest (6,624 triangles) and the cargo case (3,860) are over the design's figures, under their class's ceiling. The cargo case has no draft taper.
- Every household chest has a candle on its lid in the four slice houses, so none opens; the slice places one hinged chest by hand.
- The stone house is 154,623 level-0 triangles and 3,258,286 bytes, 48 % over the things design's 2.2 MB, under a ceiling in `houses.rs` of 3.3 MB and 175,000 triangles. The owner moves the 2.2 MB cap or the house loses triangles.
- A far root still loads every file its things name, because they are dependencies of its building; the files are shared, so the cost is small today.
- The frame-time comparison is between two builds hours apart, so it shows the things cost under 1 ms and not how much under. No browser frame time was taken with things in the houses.
- An `AshlarLevelHold` on a building does not reach its loose things, a thing inside a loose thing is never culled by room, `AshlarThings` keeps an entity a game despawned, and changing `AshlarThingReach` does not rescale things already spawned.

A lens ([ADR 0018](docs/adr/0018-a-lens.md)):

- The lens does not meter. Bevy's auto exposure bounded round the scripted exposure was tuned and could not darken a bright window from a dark room by 0.3 stop without taking over 15 % of the green's grey, and it darkened the street toward a dark doorway, so it was removed.
- The thing in hand is reached with a 0.08 s time constant, so it is fully sharp about 0.2 s after the hold appears, not at once.
- TAA has no reactive mask, so a pane, water or a far pane could trail; `ghost-turn` showed none, and no strafe past a window was taken. The sky's prepass was not held against SSAO and water pixel for pixel.
- No GPU case draws a soft spot shadow or reads a strand's motion vector back. The sun's penumbra is tested on a sun ten times the real one's width.
- Stills under the resolve repeat within a ceiling, not to the pixel: two to seven pixels differ between runs on every frame of the settle, and the resolve keeps a little of each, up to 297 pixels, nearly all by one level a channel. Without the lens they repeat exactly. The source is not found; it is not the history, indirect drawing, SSAO, the wind or the air.
  The clouds drift by the frames the day ran, which no move holds, so an outdoor still differs if its loading took another number of frames.
- The pendant in `rooms-together-night` had an oval ring in `heavy`; `stone-kitchen-night` shows the same pendant without one since the grade's sections share a saturation, and `rooms-together-night` was not drawn again.
- `SUN_PCSS_CALL_PATCH` replaces Bevy's directional PCSS call in every app with `AtmospherePlugin`: a game that sets `DirectionalLight::soft_shadow_size` with `experimental_pbr_pcss` has it read as ashlar's penumbra per metre. Patching only while a light carries `AshlarSoftShadow` is the fix.
- `lens-ghost` has not been shown to catch a trail: its one broken case raised aliasing, and the trees were most of `ghost-door`'s count before the clock was held. It was not run again after.
- The cost of drawing both faces into shadow maps is unmeasured; the `--lens none` run has them too.
- `rooms-together-night` shows one lit room and a black doorway, not three lit rooms, and its camera stands about 30 px to one side from run to run, probably a collider pushing the walker.
- A candle by a partition lights a little of the room seen through the door beside it, since the lights of the camera's own room are never cut.
- Two `Rgba16Float` histories cost 16 MiB at 1280 by 800 and 66 MiB at 2560 by 1600, by arithmetic. Depth of field records no GPU span, and nothing was timed in a browser or on a weaker GPU.
- The installed `ashlar-runtime` and `ashlar-game-setup` plugin skills do not know `AshlarLens` or `AshlarSoftShadow` yet.

Populate ([ADR 0019](docs/adr/0019-populate.md)):

- Budgets stand over the design's, and some are not settled.
  The near chunk's `file_bytes` in `budgets.ron` is 10,534,812, which `just budgets-propose` wrote, against the design's 9,500,000, and it measured 9,577,101 before the catalogue's pieces were asked for `detail = merged`; `just budgets` was not run after, so nobody knows how far the lever lowered it.
  After the tuning a room may draw 31 merged batches where the design held 18, a yard is held to 1.3 MB where it allowed 1.0 MB, and a house to 4,125,000 bytes and 180,000 triangles, a quarter over 3.3 MB, the most the tuning was allowed. The owner's call on all of them.
- `just spikes` holds the walk's p95 at 7.0 ms against 9.7 after the tuning, 6.9 before it; the per-room timings below were not run again.
- Frame time was measured before the merged-detail lever and not after: the stone bedroom, brick study and cottage living room were 1.12, 1.46 and 1.59 ms slower than before, against 1.0 allowed, with the GPU's opaque pass unchanged, so the cost is the CPU's.
  The before run was on c2e5ee7's binary over content cooked on 2026-11-19, not a387a29's. Nothing was timed in a browser, and nothing was tuned or captured on the handheld tier.
- Merged set dressing is a piece for each thing in a room; the lever that would take the houses well under their old ceilings is instancing repeated merged clutter as parts of a file, and it is not built.
- A yard has one way, the street spur, and each ground-floor door gets only its 1.2 m apron, so a woodpile, a handcart and a garden bed can close the ground between a back door and the gate, and no test floods a yard.
- Where a lot's fence changes style at a corner the second run starts 0.25 m along its side, which leaves about 0.15 m of air between two posts. The stone house's lot changes three times.
- The release walk test, `the_walker_reaches_every_gate_and_opens_it`, steers at the leaf and has no leg aimed at the fence beside it; `every_style_stops_a_walker_between_its_posts` holds the colliders in the normal suite, over level, raked and stepped ground.
  It uses the yards' two-leaf gates only, and the timber cottage's yard has none, its front being open.
- On a slope a gate's hinge axis is the ground's normal, so an open leaf leans with it, by 9.5 degrees at 1:6; the post-clearance test runs on level ground only.
- A yard thing's high corner is buried by up to 14 cm at the slice's 12 cm slack. Eight centimetres found no spot behind the baker's or the stone house.
- The hand-dressed places are held against their doors and the catalogue pieces, and not against everything: the keep yard's post mill stands on trestle feet with no collider, so a thing under its body is not seen, the yard is not flooded by `walkable`, and a crate on the foot of a stair is caught as standing in the stair and not as blocking its approach.
- The catalogue's fit test allows the rebuilt worktable, washstands and barrels to fall short of their declared height by up to 0.11 m plus 2 cm, and the barrels 3 cm in plan; the clutter floor is 2 where it was 3.
- A lit lantern has no flame in the air, because the air reads cooked instances and not loose roots; torches and braziers have theirs. `light_streets` has no test of its own and the street lights' pools are in no still.
- The common and the streets are merged buildings with no level 1, so their things vanish past 60 m, and a lamp post far down the road is gone by day while its light by night is not.
- `scifi:cargo-rack` and `scifi:hydro-tray` stand in `things-hab` and in the station, and not in the hab pod, whose cabin they do not fit. `scenes.rs` is declared from `lib.rs` with `#[path]`, not from `things/mod.rs`. No place exercises the `stall-goods` rule.
- The tuning dressed rooms on their floors, walls and sills and filled the yards, but the stone house holds the house's byte ceiling, 4,125,000, at its household's own density, so its rooms read only a little fuller than before; instancing repeated merged clutter is what would let it be dressed as the others are. The keep's guard room gained three things and the timber cottage none. The baker's woodpile is 2.4 m, not 3 m.
- Most outdoor families' level 1 is a few boxes, 12 to 700 triangles against the class's 3,500, so a well, a stall or a scarecrow at 15 to 40 m is a few boxes. Only the handcart's wheels last through it, and `just spikes`'s walk may show the change.
- Short of the bar at arm's length, by the builders' own stills: the sack reads as a large bottle at a metre, standing or lying; the cloak is a cloth hung by its shoulders with no hood, since `HangSpec` has no fold; a crock's 16 sides and a hat's brim show on the silhouette;
  the hydro tray's lettuces read as round heads; the washing is flat sheets with little drape; the garden bed's cabbages are capped by the bed's width; the wattle gate's infill wears grid UVs with its withies upright; the trough has no tooling in its geometry; and `showcase:crust`'s splits read as scratches.
- A rod gathered hard, `gather` 0.6 on a 30 cm sheet, is refused for stretch on every rung of `hang`'s ladder; families keep it at 0.85 or more, and a pleat needs a pre-pleated start that `hang` does not make.
- The `shuttle` symbol's ends are blunt. `village:cupboard` asked `doors = open` is drawn shut in the preview's stills, which was not looked into.
- The scenes and materials were judged by the agents that built them on stills; the owner's eye is on none of the 84 families, the ten new tour shots, the night streets or the yards in a window or in Chrome.
- The four new gallery scenes are not in the web picker, and the eight graphs have a gallery line each.
- The family tests take about 30 s more in a debug build for the drapes that solve at first use, and a cold content cook takes 207 s.
- The review's findings of the finished code were fixed except these gaps; `target/roadmap-stages/gate.sh populate` and `just webgpu` were not run after the fixes.

The station ([ADR 0020](docs/adr/0020-a-station.md)):

- The station's near chunk is over the design's, and the ceilings in `budgets.ron` are the measurement plus a tenth: 3,179 pieces against 1,300, 92 joints against 40, 275 loose things against 80, 2,843,850 thing bytes against 1,000,000.
  The frame holds, with `--time` at 0.70 ms over `stone-kitchen` in engineering against 1.0 allowed, and the walk's p95 at 7.2 ms against 9.7.
  Whether to keep it so, or to fold the loose things to two looks and merge the crates and cases nothing acts on, is the owner's call, and `LOOSE` in `tests/station.rs` follows the budget until it is made.
- `just gate station --since 44a1615` and `just sweep` were not run: other agents shared the target directory, and the gate would have rewritten `budgets.ron` under them. `just stills-diff` over the settlement ran after the first wave only: 39 of 69 stills past the repeat ceiling against 40 before it, four newly past, which were read as noise and other work and not shown to be. It has not run since; every new path is behind `Place::Station`.
- A failing strip's light stutters and its lens does not, because a lens is one material shared by every strip.
  The power is handled per piece: with it off, a section's lens pieces wear a dark twin of the material (`space::power_lenses`); the stutter could take the same swap and does not yet.
- The cooked-station light tests, three of them ignored, read whatever cook is on disk and check only that four files exist, so after a content change with no re-cook they pass on the old files.
- A load would put the breaker's lever and the power back on, since joint positions are not in the save list, and a save taken in the collar with the outer door open restores `Airlock::ready` with both doors shut and the player outside. No save exists, so nobody meets it.
- The cycle panel, the bulkhead and the hatch have `panel` elements with no collision proxy, so `aim_panel` finds the button by its placement and a door's frame at hand height stands in for its panel. A proxy on those elements would remove both stand-ins.
- Sci-fi lettering was cut again: wayfinding is a colour band for each section, hazard chevrons and pictograms, and a console's text is the reading panel. There is no medbay, no module grammar, no auto-opening door, no red alert and no status lamp that changes colour.
- Instanced merged clutter is still the lever for the station's pieces, as it is for the houses.
- The shuttle is seen from no viewport: the rooms look only north and east, and it lies off the collar's west wall. The cabin's viewport sees only the corner of a solar wing, and the radiators the bridge sees are their unlit faces.
- The galley seen through the pass is dark on its floor in every look, and in `heavy` a fifth of its frame is under 0.02 in luma. The head measures 39 % wall and 3.67 m of empty wall.
- Floor-line grime reads as metal skirting more than dirt: the panel's rising damp couples its height to its strength, and at a strength that reads it darkens most of the wall.
- The corridor's stains are the graph's dots under a macro tone, and the corridor's middle bay in the works has no rib for 7.3 m.
- The spawn's first view is a shut, dark door at 1.6 m, and `world-frames` draws the station without its fixtures and haze, so the spikes leave their cost out.
- `scifi-outpost`'s 24 more batches are the rebuilt bunk's, traced by reading and not measured.
- The stills were judged by the agents that built each part and the reviewer; the owner's eye is on none of the 26, and the browser has not drawn the station.

Glazing and houses:

- A pane is blended and sorted by its own origin, so two panes seen one through the other can come out in the wrong order.
  The design put the error under 2 % of a pixel at 12 to 18 % opacity; it was seen once, in the timber cottage with no fault, and not measured by moving the camera.
  A pane has no refraction, blur or coloured shadow, and it casts no shadow at all.
- A pane in a storm has the fog correction built and held by the WGSL write in `just webgpu`, and no picture of it was taken.
  No browser has drawn a pane by hand; `just webgpu` holds the premultiplied pipeline to the browser floor on a noop device.
- A glazed definition added without `AntiTilingPlugin` (a game using `add_material` with no anti-tiled store) falls back to the standard material and draws opaque.
  `AshlarPlugin` always adds the plugin.
- Nothing holds the pane's smudge from the albedo map on a GPU: the text test holds the shader line, and the difference a draw test would see, about 0.03, is inside that test's lighting spread.
- Shadowless room lights still leak a little, after the look pass's rules ([ADR 0014](docs/adr/0014-a-look-you-can-step-through.md)).
  Every unshadowed light stops 0.05 m short of every room the camera sees but its own ([ADR 0018](docs/adr/0018-a-lens.md)), so two rooms seen at once do not light each other through a wall; a seen room's far corner can be darker than its lamp's pool would make it.
  An unshadowed pendant upstairs lights the walls of the room below through its ceiling, because a range short of the lower ceiling would leave the bulb's own floor out of range.
  Bevy 0.19 cannot limit a light to certain meshes; `RenderLayers` on a light only filters views.
- The browser draws the desktop's 28 room lights with three shadow units, and what they cost there is unmeasured.
- The look was tuned against stills, by eye, in a few rounds.
  The pendant's disc, the pale blue plaster and the dark rooms seen from outside by day are gone from `plain` as well as `soft`.
  The numbers (the grade, the bounce, each lamp's lumens and cone, the night exposure) are starting values the owner may want moved, not a photometric model.
  `soft` lifts the night outdoors above `plain`, because `TonyMcMapface` keeps darks that ACES Fitted crushes; `ambient` or the grade's shadow lift darkens it.
  A brighter bounce flattened the rooms back into the office in the first rounds, so the bounce is the lever between a room with a shape and a room without one.
  The bounce is one colour for every room at one hour, and a window's light is a cone and not a sky through the opening.
- Three spot shadows were never measured together: no slice view has three shadowed pendants in sight, and the most was two, 1.7 ms over none in `brick-stair`.
  A spot shadow cost 0.8 to 1.0 ms in the harness. The desktop's 28 lights were not measured along a walk.
- Grain and the fires' flicker follow `AshlarClock`, which a still settles and holds ([ADR 0016](docs/adr/0016-air.md)), so they repeat; a tree in a still's view still sways by Bevy's own time.
- The per-room damp base acts with no resource set, so it moved the rising damp of the keep's, the timber cottage's and the web demo's interiors too.
  Only the `village-houses` and `interior` previews were compared, and they came out the same pixel for pixel; the others were not.
  Gating it behind `AshlarInteriorLight` would mean re-measuring a root when the resource appears.
- The wasm module's growth from the look was not measured against a build of the commit before it; the release module is 119,411,978 bytes.
  The material rewrites from the indoor light were not measured with `just spikes`, only held to 32nds at most four times a second.
  The two lookup-table tonemappers and the film pass have not been drawn in a browser.
- The pane's glow starts at 40 m and the far pane at 60 m.
  The look pass judged the handover by day and by night (`handover-58`, `handover-62` and their `-day` stills) in each look, but only on the corner house's back, not the farmhouse.
  The far pane's virtual rooms are cells of one size, and by day the real room behind a clear pane at 58 m and the far pane at 62 m are two different dim rooms.
- A near chunk spawned 688 pieces at its worst when the houses came in, more than twice the 396 it was, and spawns 632 now that the plans changed; the ceiling is still 688.
  The stone and corner houses stay over the 220 near pieces aimed at per house (284 and 274): the stair's 20 standalone pieces, the glass, the leaves on joints and the mansard's caps and slabs.
  Merged far chunks (HLOD) are the lever, and the frame time of a chunk of houses was measured in one room, not along a walk.
- Furnishing approximates.
  A door's swing is kept clear as a square of the leaf's width, not a quarter disc, and a corridor is the straight band between two doors' approach points, not the shortest path over the outline.
  A window's keep-out is 0.14 m a side whether or not it is curtained, so a curtainless window loses 8 cm of wall each side.
  The placer may stand a wall piece 0.15 m off a window wall when it finds no other place.
- 33 rooms over 192 houses (1,428 rooms, from 30 of 1,382) cannot take a required piece and report it in `missing`.
  The halls took the floor: the brick house's kitchen is 2.34 by 2.97 m and the study over it as small, and the baker's kitchen is 5.3 m².
  125 of 144 halls are rooms; the four Corner seeds and `LHouse` 11, 20 and 46 that are not are printed by `two_storey_halls_are_rooms`, which holds 85 per cent.
  A hall may take up to twice its share and 28 m², and `s0-hall` is pinned at 0.65 to 1.75 of its target, where the largest of the sweep is 1.67.
  The L house's ground storey still merges a request into another room in 16 of 48 seeds.
- The shutter and curtain neighbour checks look along one wall run only.
  A shutter beside a window across a partition junction, on the next run of the same facade, is not checked against it.
  `hub`'s thin-ring fallback is not exercised by a test.
- No eye-level interior render exists: the preview's orbit camera inside a room lands against a wall, and the preview draws every joint shut, so a leaf standing open is seen only in the slice's stills.
- A generated house's ceiling has no collider of its own.
  The slice's `slice_colliders` gives each ceiling but the stair's a hull; a game that lets its walker jump onto furniture upstairs must do the same, or a jump goes through the ceiling into the roof.
  A `Floorplan`'s ceiling with no holes could carry the proxy itself, and does not.
- The doorstep has no collider, because a proxy 2 cm proud and sunk 2 cm into the wall held the walker on the threshold.
- The showcase's `village-houses` scene draws the corner house hipped, and the slice gives it a mansard so the four houses differ.
- A `Floorplan`'s clear pane and its far twin are the same box in two slots, so `examples/showcase/tests/coincident.rs` skips a pair of which one is level 0's alone and the other a stand-in.
- The ivy on the two houses is sparse: 24 stem metres over a wall reads as young ivy.

---

## Staged roadmap

Stages 2 to 5 are built, each with a decision record that says what was built, what it costs and what it does not do.
What is left of each is its next pass, planned and not started, beside what "Known gaps" holds.
Names in backticks below that the code does not have are proposals.
Stage 1, an editor that edits recipe files in the viewport, is deferred, and nothing after it depends on it.

### Stage 2 — Articulated Assemblies, Physics Joints & Destructible Assets

Built 2026-11-18 ([ADR 0008](docs/adr/0008-joints-sway-and-fracture.md)), with the web demo's `keep-yard` as its acceptance scene.
Its open items are under "Joints, sway and fracture" in "Known gaps".

### Stage 3 — Parametric Architecture & Interior Layout Solver

The first pass was built 2026-11-18 ([ADR 0010](docs/adr/0010-parametric-buildings-are-generators-over-the-recipe.md)),
with `just preview --scene parametric-street` as its acceptance scene,
and furnishing and dressing from its second pass 2026-11-19 ([ADR 0013](docs/adr/0013-glazing-and-houses-you-can-enter.md)).

What the second pass holds:

1. **Furnishing rules** (`ashlar::furnish`), built for the generated houses; the street scene's buildings are not furnished by it.
2. **Courtyards and setbacks in the solver**: holed footprints, and a footprint per storey with roofs over the terraces.
3. **More stairs**: straight and L cores, a corridor spine for deep plans, a second core past about 600 m² a storey,
   and landing railings for L and U stairs.
4. **Hard adjacency**: a small search over cut orders that satisfies the program's adjacencies and stacks wet rooms.
5. **Rebase `Roof` on `FootprintRoof`** for rectangles, closing the old builder's gaps, and move the villa's hand roof to it.
6. **Port the city storey loops** (`examples/showcase/src/city/storey.rs`) to the grammar.
7. **Polygon rooms in the portal culler** (`crates/ashlar-bevy/src/portals.rs`): containment and portal sides use the outline; portals are not clipped against it.
8. **Better layouts**: fewer merged rooms, and a test that reads how a layout looks.

What a pass after the houses would hold:

- Merged far chunks (HLOD), if the worst near chunk's pieces ever cost a frame; the stair's 20 standalone pieces and the mansard's caps and slabs are the next two levers on a house.
- The desktop's shadowed room light at 2.3 ms: a smaller shadow map, shadows only from a room with a window toward the sun, or none.
- The ceiling's dark disc under the pendant (a shade that casts no shadow needs a per-element shadow switch, which a recipe has not got, or a weak second fill light), the pale blue plaster indoors on a desktop, and dark rooms seen from outside by day.
- The stair room's light and its pendant in one place.
- A `Floorplan` ceiling that carries its own proxy when it has no holes, so a game need not add one.
- A look at the rest: a game played in a window, a browser run of the glazed pipeline, a picture of a pane in the storm, and a measured sorting fault.

### Stage 4 — Surface-Growing Organics & Sculpted SDF Solids

Built 2026-11-18 ([ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md)), with `just preview --scene ivy-keep` as its acceptance scene and the ivy's look still unjudged.

What a second pass would hold:

1. **Look at the ivy.** Render `ivy-keep` again, judge the keep's coverage, the bare band round the gate and the windows, the ragged top, and the shade on the wall behind,
   and decide whether the wall's darkening by leaf cards (`level_occluders`) needs the one-line change, which moves every scene with props.
2. **An ivy leaf.** A lobed leaf material graph, so it reads as *Hedera* and not as broadleaf creeper.
3. **The pinch.** Weld in extraction only within one kernel vertex's fan, or thicken what the field makes too thin, and hold an Euler characteristic on a sculpt.
4. **The gargoyle.** Wings that fold, a head that is not a dog's, a mouth a wider lattice can keep, and a look at the occlusion patches on the wall behind it.
5. **Roots, moss cushions and barnacles**, as generators over the same host, and presets for the solids the vocabulary can already author.
6. **A coarse level for ivy** that keeps a node by how far skipping it would move the chord and not by whether the normal moved, with a test of the chord guard.
7. **The carved keep in the web demo**, with its budgets, once its triangles are a decision.
8. **Rock meshing in the content step** through the level set, which is a stage of its own and would close the crag's four-triangle edges.

### Stage 5 — Flagship Vertical Slice (`examples/integration-game`) & CI Budgets

Built 2026-11-18 ([ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md)), with `just slice` as its acceptance scene.
Six passes followed on the slice, each with no stage of its own, and each list below is what its next pass would hold.

The slice:

- One run in a browser, recorded with the browser, the adapter and the console, and the decision on the module's size.
- Merged far chunks, or a per-frame piece budget in `spawn_buildings`, if a measured spike ever asks for either.
- A `--storm-at` option on the walk, so the sixteen weather steps and the sky's re-bake are measured, and native ceilings from more than one machine.
- A walker that swims, stands under the rim of its feet and climbs a stair a tread at a time, and a rain material.
- A physics engine's joints run against `AshlarJoint::physics()`, which is still unrun.

The look pass ([ADR 0014](docs/adr/0014-a-look-you-can-step-through.md)):

- The owner's verdict on `soft`: the grade, the bounce, the haze and the night exposure are numbers tuned by eye, and `heavy` is a guess at "further".
- The leak that is left: a shadow for every seen room on a desktop, and a way to keep an unshadowed pendant upstairs off the walls below.
- A browser run of the lookup-table tonemappers, the film pass and the lights, a `just spikes` walk with the indoor light moving, and the module's growth against the commit before.
- A bounce that takes each room's own colour, and a sky through the window and not a cone.
- Gating the damp base behind the resource, or a still of the keep's upper room and a web-demo interior before and after.

The WebGPU pass ([ADR 0015](docs/adr/0015-the-browser-is-webgpu.md)):

- The demo half: `just site`, the SwiftShader smoke line, `just browser-check`'s two demo scenes and `just budgets-propose --wasm`, which tightens `budgets.ron`.
- A smoke test that can tell a drawn frame from a black one.
- Frame times for the full tier and the handheld tier, and the CPU filter's time, in a real browser and on a phone.
- Who sees the refusal: what Safari, Firefox and Android GPUs report.
- A narrower grep gate, a normal vertex attribute or no normal prepass on cooked meshes, and the installed plugin skills.

The air pass ([ADR 0016](docs/adr/0016-air.md)):

- The owner's eye on the beam, the dust, a hearth by night and the village's smoke in a storm, in a window and in Chrome, and the frame rate in a browser.
- The flicker under 250: a finer shadow anchor, the gap the sun leaks through into the shade, and the source of the day bloom's whole-frame step in `soft`.
- A GPU time for the haze and the simulation, on a GPU weaker than an RTX 4090 and in a browser, and the particle dispatches moved into the render graph so their span reaches `DiagnosticsStore`.
- Particles with a velocity and a depth of their own, for the temporal resolve.
- Dust that glitters in a beam rather than specks lit by a pendant, and a stone house whose stacks stand nearer its ridge.

The things pass ([ADR 0017](docs/adr/0017-things.md)):

- The owner's eye on the gallery and the three stills of the pass, and the checklist's short items: blankets that fall in folds, a tucked sheet, a slept-in heap, books with a joint and a headband, tableware glaze at its own scale, built and not looked at.
- Wardrobes and chairs on families, and rugs, curtains and tablecloths through the solver.
- Household chests that open.
- A per-key bake resolution in `Content`, and a save over `Taken` and the rest.
- A `--time` run of the same binary with and without the dressing, thing files loaded lazily for far roots, and the three fidelity fixes of the review (the earthenware's glaze, the furniture oak, the rounder shelf book) looked at in a render.

The lens pass ([ADR 0018](docs/adr/0018-a-lens.md)):

- The owner's eye natively on `soft` and `heavy`, the refocus from a book to the street, and in Chrome on the motes in the beam, the frame rate and any flicker left.
- A second focus distance for the thing in hand, and the owner's eye on the fringe and on `heavy` outdoors.
- A strafe past a window for pane trails, the sky's prepass held against water and SSAO, a GPU case for a soft spot and for a strand's motion, and the sun's penumbra at its real width.
- The few pixels a frame that still differ between runs under the resolve; the ghost check broken once for a trail and run again; the cost of the second shadow face measured; and the PCSS patch applied only for a light with `AshlarSoftShadow`.
- A finer shadow anchor for the flicker that is left, and frame times in a browser and on a weaker GPU.

The populate pass ([ADR 0019](docs/adr/0019-populate.md)):

- The owner's eye on the 84 families, the ten tour shots of the pass, the yards and the night streets, in a window and in Chrome.
- The budgets agreed or moved on purpose: the near chunk's bytes, the room's batches, a yard's bytes and the stone house's 2.2 MB, with `just budgets` and a frame-time run of one binary with and without the dressing, after the merged-detail lever.
- Instanced merged clutter as parts of a file, and a level 1 that keeps the silhouette of the yard families.
- A way from every door to a gate, a shared post at a style change, a leg of the release walk test aimed at a fence, and a flood over a yard.
- A lantern's flame in the air, a test of `light_streets`, the cargo rack and the hydro tray in a pod that has room, and chairs, curtains and tablecloths.
- A second look at the sack, the cloak, the crock's sides, the lettuces and the crust, which were short of the bar at arm's length.

The station pass ([ADR 0020](docs/adr/0020-a-station.md)):

Built 2026-11-22: a second place in the template, `--place station`, with four sections of 14 rooms, a hull that is the chunk's ground and an exterior the viewports see; the space sky; four graphs; the sci-fi kit's lit rooms, and the families `scifi:seat`, `scifi:tool` and a rebuilt `scifi:bunk`; fixtures, a night shift, a breaker and a failing strip; the airlock, a card lock, lockers and consoles; 26 stills in three looks; and the walk, jump, sealed-room and floor tests.
Cut, and each a sentence in the ADR: the medbay, a module grammar, zero-g, EVA, auto-opening doors, a red alert, lettering and crew, instanced merged clutter, and a station scene in the web demo.
A second pass would hold:

- The owner's eye on the 26 stills in a window and in Chrome, and a decision on the station's budgets: keep them at the measurement, or fold the loose things to two looks and merge the crates and cases nothing acts on.
- The gate over the station: `just gate station --since 44a1615`, `just sweep`, `just stills-diff` over the settlement, and a browser run of the station with `ASHLAR_PLACE=station`.
- A collision proxy on the door and cycle panels.
- The cooked-station light tests cooking into their own directory, and a way to hold an airlock across a load.
- A window to the west for the shuttle, a medbay of its own families, and a module grammar if a second station is wanted.
- Instanced merged clutter, which would let the station and the houses both come under their ceilings.

The landscape ([ADR 0037](docs/adr/0037-a-landscape.md), and the arboretum in [ADR 0020](docs/adr/0020-a-station.md)):

Built from 2026-11-30 to 2026-12-02: instanced scatter behind `ashlar-bevy`'s `scatter` feature, with grass, an understory, reeds and trees a game can query, hide and fell;
water in a material of its own behind `water`, with a cooked flow field, sheer falls with their rock, rapids, lakes, brooks, waves, rings and wakes;
one gust for every plant and the water; and the station's arboretum, a garden generated as a world and set down in the hull's chunk.
Not built: the far tier of merged chunks, since the settlement's far ring costs about what two runs differ by.
A next pass would hold:

- A run of scatter and water in a browser and on the handheld tier. Nothing of either was run in one; the template thins scatter and takes no scene reflections there, and neither was measured.
- The far tier, with a piece per material, when a place measures a need: the metropolis's far chunks are five times heavier than the settlement's, and only the settlement's far ring was measured.
- The fall's sheet: each tongue has strands to its foot and is still close to one white, and the pool's foam softens for a few frames each time one read of the flow hands over to the other.
- A stronger wake. It is two crests to an arm, fades in about three metres and is faint from above, and a wader has no splash.
- The surface shader's water, which is dark teal and not a river's green-brown, for a game without the `water` feature.
- A wet band on rock above the water, more than one family of rock at a fall, and a reed clump that is not one model repeated.
- Scatter's size and density: 3.95 MB for the settlement's fifteen chunks of grass, turf showing between tufts from above, and a larger world not sized.
- A game's own material on the instance path. It keeps its fragment code and loses a vertex stage of its own, and no game outside the workspace has tried it.
- The arboretum: its dome does not glow from near outside by day or by night, the crew have no ways into the garden or along its walkway, its scatter is not culled with its room, and no plants grow on the cliff.
- Two questions about timing: why the walk's 95th percentile measures up to a millisecond higher after the near and mid views than alone, and whether the timing recipes should carry a shader cache of their own.

---

## Before ending a sprint

Run the gate:

```sh
just gate <sprint>
```

It runs formatting, clippy with and without every feature, the test suite and its feature runs, each configuration a game compiles, rustdoc, `cargo deny`,
the two wasm32 checks, the word check for the retired GL path, the browser floor, the GPU draw and conformance tests, and the budgets, in that order.
Each step's log and the summary of exit codes and seconds go to `target/gate/<sprint>/`.
Every step runs even after one fails, and the gate fails if any did.
`just gate <sprint> --since <rev>` skips the steps a change since `<rev>` cannot reach; the recipe's comment gives the rule.
