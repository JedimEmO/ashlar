# Ashlar roadmap

This document holds the rules every change to the `ashlar` workspace keeps,
what the workspace can do today, and the stages planned next.
Read it alongside [`README.md`](README.md), [`docs/guide/architecture.md`](docs/guide/architecture.md)
and the agent references in [`.agents/skills/`](.agents/skills).

---

## Invariants

Every stage keeps four rules.

**The content step and the game stay apart.**

- `ashlar`, `ashlar-surface`, `ashlar-organic`, `ashlar-terrain` and `ashlar-world`
  link no Bevy, do no file IO, and link no solid kernel.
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

**One compact vertex layout for cooked meshes.**
Every cooked building, prop, rock and tree mesh uploads as
`POSITION` `Float32x3`, `UV_0` `Float32x2`, `ATTRIBUTE_ASHLAR_FRAME` `Snorm16x4`
and `ATTRIBUTE_ASHLAR_SURFACE` `Unorm8x4`, 32 bytes a vertex.
A terrain top adds `ATTRIBUTE_ASHLAR_SPLAT` `Unorm8x4`, so it is 36 bytes and a layout of its own.
One layout lets Bevy's mesh allocator share slabs between cooked meshes,
but it does not make them one batch.
Each material asset is its own bind group, so on native and WebGPU
multi-draw joins different meshes only within one material instance,
and WebGL2 has no multi-draw at all: there a piece is one draw unless its mesh and material match another's.
Meshes under 65 536 vertices cook `u16` indices and larger ones `u32`,
which we infer splits slabs too; it was not measured.

**The web texture budget.**
WebGL2 and baseline WebGPU let a fragment stage sample 16 textures,
summed over every bind group of the pipeline, not per group.
A wall, floor or prop is drawn as `AshlarSurfaceMaterial` (`AntiTilingExtension`)
and a splatted terrain as `TerrainSplatMaterial` (`TerrainSplatExtension`).
Each adds 4 textures to the 6 `StandardMaterial` declares, 10 in the material group.
`crates/ashlar-bevy/tests/web_limits.rs` counts what the shader declares per variant
and asserts that the sum with Bevy's view textures stays within 16 for four cameras:
no environment map (13), an environment map with HDR (15),
an environment map tonemapped in the shader (16),
and an environment map with HDR and a depth prepass (16).
Its GPU half, `#[ignore]`d, creates the real pipeline layouts on a device held to WebGL2 limits,
and `every_ashlar_pipeline_compiles_to_webgl2_glsl` writes every pipeline the plugin builds,
through five cameras, with the shader defs only a `wasm32` WebGL2 build sets,
as GLSL ES 3.00 through naga's GLSL writer, the translation a browser's WebGL2 runs.
`just draw` runs both, plain and with `strands`.
Two of those cameras are at the limit to the texture.
One more view texture, such as screen-space ambient occlusion beside a depth prepass,
is refused on a device that offers only the baseline.

**Determinism and validation.**

- Recipes validate with path-addressed errors before any backend runs.
- The generators (`ashlar-organic`, `ashlar-terrain`, `ashlar-world`, `ashlar-material`)
  give the same output for the same seed and spec on one machine.
  Each of the first three has a test that generates twice and compares the cooked bytes.
  Across machines it is not promised:
  `powf`, `sin_cos`, `atan` and `acos` come from the platform's maths library.
  A material graph's `Sin` and `Cos` are the exception;
  they are `ashlar_material::trig`, plain adds and multiplies that the GPU bake computes bit for bit.

---

## What is built today

The workspace splits into work that is built and has tests that check what it does,
and draft work that runs and draws but is either thinly tested or known to be approximate.
The list of known gaps closes the section.

### Built and tested

**Recipes and meshing (`ashlar`, `ashlar-manifold`).**
Parts, elements, instances, sockets, slots, rooms and portals, merged groups,
levels of detail and the cooked `.ashlar` file,
meshed through the Manifold kernel with face provenance.
On top of the boxes, cylinders, extrusions, revolves and hulls:

- `Profile2D` cross-sections (rectangles, rounded rectangles, circles, ellipses,
  regular polygons, stars, fluted circles, round, pointed and ogee arches,
  polygons with per-corner chamfers and fillets, and Bézier and arc paths),
  with `offset_by` and `hollow`, which refuse an offset that turns a contour inside out.
- `Spine3D` paths: `Polyline`, `Arc3Pt`, `Catenary`, `QuadBezier`, `CubicBezier` and `Helix`.
- Sweeps (`Geometry::sweep`, `sweep_closed`, `sweep_tapered`, `sweep_curve`, `sweep_curve_closed`)
  framed by discrete parallel transport, with a correction that closes a non-planar loop.
  Validation refuses turns of more than about 133 degrees,
  a sweep that folds through a neighbouring station's plane,
  a twisted mid-section that is not simple,
  and a closed sweep that tapers or twists by less than whole turns.
- Lofts (`Geometry::loft`, `loft_closed`) over `LoftStation`s.
  Stations of different vertex counts keep every station's corners;
  a loft that folds or tangles, or whose merged ring passes 1024 vertices, is refused.
- `Shape::Intersection` (`Geometry::intersect`), on Manifold's floating-point boolean:
  the result is guaranteed manifold, not exact.
- `Shape::Deform` (`tapered`, `twisted`, `bent`, `sculpt_wobble`, or `deform` with any `Deformer`):
  the kernel splits edges to a uniform length (`max_edge`, where `0.0` means no refinement),
  then warps the solid.
  A refinement whose lower-bound triangle count is over the mesher's budget is refused before it runs.
- `CapBevel` chamfers and fillets on cylinders and extrusions.
- `Geometry::chain_along`, `UvTransform`, and the `Intrinsic` and `TrimBand` UV modes,
  with one UV parameterisation for a sweep or loft whether it is meshed alone, cut or merged.
- `Floorplan`, `Stair`, `Railing` and `Roof` builders, validated by path,
  for axis-aligned rectangular rooms.
- Coplanar retriangulation (deterministic flip order) and `cull_coplanar_abutments`.

Levels of detail drop what is thin for the level, keep what is `far`,
and keep an element authored with `Element::lod_size(metres)` whole until a level's feature size passes that size.
A `Floorplan`'s exterior wall pieces and slab aprons are far, so its walls stay closed at every level,
and an opening in a far or sized element closes at the level that drops its fill.
Occlusion is baked per level: a mesh a nearer level cooked keeps that record,
and a mesh new at a level is baked against what that level draws.
Props follow the level: `BakedBuilding::with_props` gives each level the prop level drawn where it starts,
and `MeshedBuilding::with_props_seen_from` gives each prop the level of its own distance from an eye.
A `collated` part cooks each placement as one piece per material slot, cut, side and zone,
with each member's occlusion baked as it would be alone.
`crates/ashlar/tests/lod_ladder.rs` and `crates/ashlar/tests/collated.rs` hold these rules.

**Materials (`ashlar-surface`, `ashlar-material`).**
The graph engine, the bake, the KTX2 export and the default `library:*` surfaces,
including the reference reproductions (`brick`, `soi-cobblestone`, `grass`, `moss-carpet`),
natural surfaces (`basalt`, `red-sandstone`, `bedrock`, `snow`, `tree-bark`, `birch-bark`)
and the hero surfaces (`varnished-oak`, `brushed-steel`, `forged-iron`, `glazed-ceramic`,
`stained-glass`, `woven-banner`, `roof-scales`).
The nodes `Splatter`, `CellUv`, `CellTilt`, `CellEdge`, `WoodGrain`, `AnisotropicStreak`
and `HammeredMetal` run on the CPU interpreter and the WGSL emitter,
and a GPU conformance case holds each against the CPU.
Per-cell randomness depends on the cell ID and seed only, so it is the same at every resolution.

A GPU bake (`GpuBaker`) draws the same cells as the CPU bake,
and its maps match to within one 8-bit code.
Its kernels pin every add, multiply and division against the driver's rewrites
and compute the interpreter's own sine,
so the per-cell hashes the library draws with land the same way on both.
`the_gpu_bake_is_the_cpu_bake_within_the_conformance_budget` holds every shipped graph to that on a GPU,
and `the_sine_and_cosine_are_bit_exact` holds the sine;
both run under `just conformance` and were last run on one GPU, an RTX 4090.
A GPU bake plans with `bake::device_plan`, which reads float and colour parameters from the kernels' uniform block,
and `GpuBaker` keeps the pipelines it compiled, so a repeated bake, or one with a parameter moved, compiles nothing.
`a_bake_with_a_parameter_moved_compiles_nothing_and_draws_the_cpu_bake` holds both halves of that on four library graphs.

The masonry graphs are laid at real size, and `unit_materials_are_laid_at_real_size`
in `examples/showcase/tests/materials.rs` holds each one's unit to its range.
`library:ashlar-blocks` lays 0.175 to 0.325 m courses of 0.35 to 0.65 m blocks on a 2 m repeat,
with every head joint lapped by at least 0.1 m;
`library:brick` lays 87.5 mm courses on a 1.4 m repeat (`stdlib::BRICK_TILE_METRES`),
and `library:roof-scales` 0.2 m slates on a 1.6 m one.

**The game half (`ashlar-bevy`).**
`AshlarPlugin` loads cooked buildings and props, bands their levels of detail,
and carries collision proxies, rooms and portals.
It also adds:

- `PortalCullingPlugin`, which hides the pieces of rooms no camera can see through `InheritedVisibility`
  and never writes `Visibility`, so a game's own storey cut survives it.
  `NoPortalCulling` turns it off on a camera or a building.
  `crates/ashlar-bevy/tests/portals.rs` drives it with spawned pieces.
- `WorldStreamingPlugin`, which streams the chunks of an `AshlarWorld`
  by distance to the nearest point of each chunk's square,
  at most `WorldStreamingBudget::chunks_per_frame` new chunks a frame, nearest first.
  The unit tests in `crates/ashlar-bevy/src/world.rs` and the headless test in
  `crates/ashlar-bevy/tests/cooked.rs` hold this rule.
- `AshlarLevelHold`, opt-in on a root, which takes levels no camera can reach out of play.

`SurfaceQuality` compiles the stochastic lattice and parallax out of every surface and terrain pipeline in the app.
`the_handheld_quality_draws_a_surface_without_its_lattice_and_parallax` in `crates/ashlar-bevy/tests/draw.rs`
holds that `HANDHELD` draws what a material asking for neither draws.
A streamed world keeps its prop files loaded for its life, and a structure's while a chunk placing it is near
(`WorldAssetRetention`, `AshlarWorldAssets`), starting at most `WorldStreamingBudget::held_loads_per_frame` held loads a frame.

**The content step (`ashlar-content`).**
`Content` cooks buildings `jobs` at a time and bakes CPU material sets `jobs` at a time,
sharing a `threads` budget that also caps `jobs`, and writes the same bytes whatever the count;
`tests/pipeline.rs` compares one job with three, and `tests/thread_budget.rs` counts the process's threads.
A cache keeps every bake and cook, keyed by its inputs and a format number.
`write_materials_as` writes one bake in several copies, raw and block-compressed (BC7, BC5, BC6H with the `bc` feature),
each with its own library, and a map whose bytes equal an earlier one in the same slot is written once.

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
`WaterProfile` is an alpha-blended tint over the bed.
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
Seeded rocks, cliffs, trees, shrubs and deadwood,
the broadleaf, birch, olive and shrub grown as a skeleton of limbs, branches and twigs,
with large mass cards in the crown that keep its body once the leaf cards drop out at a distance;
terrain chunks graded around building pads, with carved rivers and roads,
whose levels of detail keep a full-resolution border so neighbours at any two levels meet;
and `WorldSpec` worlds cooked by `Content::write_world` and streamed by `AshlarWorld`.
The streaming rule is held by the unit tests in `crates/ashlar-bevy/src/world.rs`
and by one headless test in `crates/ashlar-bevy/tests/cooked.rs`.
The preview's `river-kingdom` scene composes the whole world into one mesh.
`world-frames` in `tools/web-probe` streams it as an `AshlarWorld`, to measure it; no example does.

**Showcase and web demo.**
`examples/showcase` builds the scenes, including `hero-gallery`, `stone-keep`, `timber-cottage`,
`stone-bridge`, `metropolis` and `river-kingdom`.
The keep, the cottage, the villa and the bridge are dressed at real dimensions,
and their tests (`examples/showcase/tests/keep.rs`, `cottage.rs`, `villa.rs`,
and the unit tests in `src/hamlet.rs`) hold closed solids, walkable gates and doors,
what each level of detail keeps, and a triangle budget.
`examples/web` offers twelve of them in the browser, with live material re-baking on one thread.
It loads the block-compressed maps where the adapter samples BC and falls back to the raw copy when they fail to load;
`maps=raw` or `maps=bc` in the query string loads one copy and never the other.
Its handheld quality draws with `SurfaceQuality::HANDHELD`.
No terrain, organic or world scene is in the web demo or the integration template.

### Known gaps

What the reviews of 2026-11-12 and 2026-11-13 found that is still open.

Geometry:

- Sweeps are checked for local folds and tangles only.
  Two distant parts of one sweep, such as overlapping helix turns, can still meet.
- A `Shape::Deform` over a sweep or revolve keeps the UV field of the undeformed solid.
- `Intrinsic` UVs are metres along U and a normalised 0 to 1 along V,
  so texel density across a profile depends on its perimeter.
- Triangles of a cut or merged sweep that touch a cutter face can differ in UV from the sweep alone,
  and sweep and loft faces get no coplanar sliver cleanup.
- A level of detail can coarsen a valid sweep into one validation refuses.
- `Floorplan` takes axis-aligned rectangular rooms only.
  Baseboards stop short of corners and do not mitre;
  a hip roof turns into a pyramid when its sides are within 0.2 m;
  roof decks are thick vertically, not across the slope;
  L and U stairs have no railing on the landing.
- `Deformer::Bend` folds past its radius, and the `SculptWobble` amplitude bound is not a proof that it cannot fold.
- `MeshedBuilding::pick_ray` tests every triangle.
  `CachedMesher` has no size bound and is used only by tests.
- `Roof` slopes take `UvMode::Box`, projected from above,
  so tile and slate courses are stretched by the slope's pitch,
  run down the slope on hip ends, and lap the wrong way on the back slope.
- A revolve's U is each vertex's angle times its own radius,
  so on a sloped face (a cone, a corbel table) the pattern shears.

Levels of detail:

- An element can be kept longer than its size (`far`, `lod_size`) but not added late:
  nothing exists only from level N, so a far level cannot swap a wall's pieces for one box.
  A `Floorplan` wall still costs about four boxes per opening at level 2,
  and a 40-storey tower about 300 pieces, seven a storey.
- A `Floorplan` door, and a window with no pane, close by their own size with nothing filling them,
  so from level 1 a door stands open onto the interior that level dropped.
  The villa's front door is one, its leaf being an interior element.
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
  so the gilded lamp under the `hero-gallery` vault reads pale and the boat hull's flanks wash to sky grey.
- Tree crowns read dull: the leaf graphs' colours were tuned against a glow the shader no longer adds.
- The sky's environment cubemap is a different function from the dome,
  and on a camera without HDR the dome is not tonemapped.
- A change to `AshlarWetness` or `AshlarWind` rewrites every surface material asset,
  which re-prepares each one's bind group.
- The surface shader is one file of about 2,600 lines, with most features as runtime branches.
  naga writes every pipeline the plugin builds as WebGL2 GLSL, which a test holds,
  but no browser has been run on it since, so whether a driver compiles it, and how long that takes, is unmeasured.
- `SurfaceQuality` is one setting for the whole app, not per camera,
  and changing it recompiles every surface pipeline.
- Terrain is authored as `AntiTilingMaterial` and drawn through a `TerrainSplatMaterial` twin.
- Height maps are `R16Unorm`, which WebGL2 has only as an extension.
- There is no texture set for phones. Maps ship raw or as BC, and a phone has no BC,
  so it loads the raw copy at four bytes a texel.
  The one encoder in the dependency tree, `ctt-intel-texture-compressor`, has ETC1 but no ETC2 alpha, no EAC and no ASTC.
  ETC1 measured close to BC1 on base colour (37.7 dB mean over ten sets) and poorly on packed ORM (28.8 dB mean, 21 dB worst),
  whose independent channels it smears; normals want EAC RG11, which nothing here encodes.
  ASTC would cover all three and needs a C++ encoder (`astcenc`), which has not been measured.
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
- Nothing is drawn past a world's unload distance: no merged far chunks, no impostors for world props.
- A chunk's terrain is one file per chunk and is never held, so ground can arrive a frame or two after what stands on it.
  Under the default retention a structure taken again past its release distance uploads in one 21-30 ms frame,
  and an asset's first spawn creates its materials and maps in the frame it spawns
  (17 ms of `prepare_assets` in one frame of the river kingdom).
- Splat layer arrays are stacked on the main thread.
  A layer whose image is in the main world without its pixels is loaded once more,
  and one that waits five seconds logs a warning; no test drives that path.
- River water level steps on the inside of a bend, roads step on tight bends,
  and the water ribbon is resampled differently at each level of detail.
- `GeneratedWorld::compose_scene` merges parts of different structures that share an id.
- Scatter stops short of chunk borders, and cooked neighbours can differ by under one quantisation step in height.
- Where storage buffers are missing (WebGL2), a level's band has no hysteresis.

Performance and measurement:

- Shadows by day cost what they did. The pass did not cut casters,
  so level 0 in the near cascades is what a day frame pays for natively.
  Taking every caster first drawn at level 1 or 2 out of the shadow saved about half a millisecond at street level
  and nothing from above, and lit distant streets that should be in shadow, so no shadow proxy was built.
- `metropolis-large` is 13-14 ms a frame natively, most of it per-entity visibility work.
- No browser number was taken after this pass: WebGPU, the WebGL2 frame with the GLSL fix,
  the handheld quality and real phones are all unmeasured, and the phone gains are inferred.
- A cold content step for the web demo is dominated by material bakes,
  and running several cooks and bakes at once raises its peak memory by 29-42 % over a serial run.
- Override variants bake a set per distinct colour; a masked tint that would let eight hull colours share two sets is designed, not built.

Showcase:

- The library has no beam timber and no joint-free dressed stone,
  so timber frames read as floorboards, mouldings and quoins show block joints,
  and the bridge's dressed stone, bound to `library:bedrock`, shows a crack pattern.
- The cottage's closed doors and the keep's open gate leaves have no collider.

---

## Staged roadmap

Names in backticks below that the code does not have yet
(`JointSpec`, `CookedJoint`, `AshlarJoint` and the joint variants) are proposals.

### Stage 1 — Interactive Viewport Editor ("Ashlar Studio")

**Deferred.** The editor is set aside for now; the stages after it do not depend on it.

**Goal:** Turn `tools/ashlar-preview` (or a sibling `tools/ashlar-studio` crate)
into a direct-manipulation 3D authoring studio backed by `BuildingRecipe` RON
files, using the provenance and incremental meshing hooks already in `ashlar`
and `ashlar-manifold`.

- **Viewport picking & selection highlight:**
  - Wire cursor rays into `MeshedBuilding::pick_ray` + `resolve_face` to select
    an `Instance`, `Part`, `Element`, cutter opening, or `Socket`, with outline
    or tint feedback in the viewport.
- **3D manipulation gizmos & socket snapping:**
  - Translate / rotate gizmos on `Instance` poses, live drag-and-snap onto
    compatible `Socket` frames (`attach` / `attach_aligned`), and interactive
    handles for `Profile2D` dimensions, `Spine3D` control points, cutter bounds,
    and `Deformer` parameters.
- **Live material slot & parameter inspector:**
  - Click any face to inspect its resolved `(slot, Binding)` and rebind
    `library:*` materials or tweak per-instance `Binding` overrides live through
    `BakeCache` + `CachedMesher`.
- **Undo/redo & lossless `.ron` round-trip:**
  - Command stack over `BuildingRecipe` edits with `Ctrl+Z` / `Ctrl+Y`,
    validation error callouts mapped from `ValidationError` paths, and clean
    save/reload of `.recipe.ron` + `.materials.ron`.
- **Acceptance criteria:**
  - Editing a single part or moving an instance in a multi-part building
    re-meshes only dirty parts via `CachedMesher` (`< 16 ms` for typical kit
    parts), round-trips cleanly through `BuildingRecipe` RON, and adds zero
    dependencies to `ashlar-bevy` default features.

---

### Stage 2 — Articulated Assemblies, Physics Joints & Destructible Assets

**Goal:** Support interactive moving parts (doors, chests, drawbridges, levers,
waterwheels, windmills, swaying chains/lanterns) and deterministic fracture
states without linking a CSG kernel in the shipping game.

- **Declarative `JointSpec` in `ashlar`:**
  - Attach `JointSpec` (`Hinge { axis, limits_rad }`, `Slider { axis, range_m }`,
    `Rotor { axis, rad_per_sec }`, `Swing { max_angle_rad }`) to an `Instance`
    or `Socket` attachment.
  - Preserve articulated sub-trees as distinct child sub-entities in
    `CookedBuilding` (`CookedJoint` / sub-root hierarchy) with their own local
    pivots and `ElementCollider`s rather than flattening them into static merge
    groups.
- **Runtime joint & motion drivers in `ashlar-bevy`:**
  - Spawn `AshlarJoint` components on articulated child entities so downstream
    games can either drive angles directly (open/close door, turn waterwheel) or
    bridge 1-to-1 into Avian / Rapier revolute & prismatic joints.
  - Extend vertex wind animation (`ATTRIBUTE_ASHLAR_SURFACE` wind weight) with a
    pendulum/banner mode anchored at socket/pivot height so hanging tavern
    signs, chains, lanterns, and woven banners sway in `AshlarWind`
    without CPU bone updates.
- **Offline Voronoi / cell-clipped CSG destruction states:**
  - Author a content-step fracture generator (in `ashlar-manifold` /
    `ashlar-content`) that clips an intact `Part` or `MergedGroup` against
    seeded 3D Voronoi cells via `Shape::Intersection`, tagging interior fracture
    planes with `cut_material` (splintered wood, rubble core, broken stone) and
    emitting cooked intact + fractured piece sets with convex-hull colliders.
- **Acceptance criteria:**
  - Showcase scene with an opening keep portcullis/door, spinning waterwheel or
    windmill, wind-swaying banners/lanterns, and a pre-fractured destructible
    crate/wall swapping cleanly from intact to physics-ready shards with zero
    runtime CSG.

---

### Stage 3 — Parametric Architecture & Interior Layout Solver

**Goal:** Scale from hand-assembled bay loops to constraint-driven buildings on
arbitrary lot polygons with automatically partitioned interiors.

- **Polygon footprints & straight-skeleton roofs (`ashlar`):**
  - Generalize `floorplan` beyond axis-aligned rectangles to arbitrary simple
    polygons (chamfered street corners, L/T/U wings, wedges) and compute clean
    hip, gable, mansard, and courtyard rooflines from the polygon's straight
    skeleton.
- **Bay-rhythm facade grammars:**
  - Declarative horizontal (`corner | bay* | entrance | bay* | corner`) and
    vertical (`plinth -> piano_nobile -> body* -> cornice`) rules that stretch
    or snap bay modules to arbitrary wall edge lengths without gaps or seams.
- **Room-connectivity & stairwell solver:**
  - Given a footprint, storey count, and room program graph (e.g.
    `entry -> hall -> {kitchen, study, stair} -> upper_landing`), partition
    floors into `Room` volumes, place interior walls with matched `portal`
    doorways, cut stairwell openings, and route stairs automatically.
- **Rule-based interior furnishing scatter:**
  - Declarative wall-aligned, corner, room-centre, and surface-top mount rules
    with clearance boxes so rooms populate deterministically without blocking
    portal paths.
- **Acceptance criteria:**
  - Every generated building validates with zero `coplanar_overlaps` and clean
    portal connectivity from exterior entrance to every room across storeys.

---

### Stage 4 — Surface-Growing Organics & Sculpted SDF Solids (`ashlar-organic` 2.0)

**Goal:** Bridge the boundary between crisp B-rep architecture and organic
growth or sculpted stonework.

- **Surface-crawling ivy, roots, moss cushions & barnacles:**
  - Seeded growth solver over any `TriangleMesh` / `MeshedBuilding` BVH that
    climbs walls, wraps columns, avoids openings (`portal`s), branches toward
    high sky visibility, and outputs a cooked `Prop` with woody stems, leaf
    cards, wind weights, and host-occluded Dual-AO.
- **Smooth-union SDF / metaball solid meshing:**
  - Pure-Rust (or `ashlar-manifold` content-side) isosurface mesher with
    smooth-min/max blending and 3D noise displacement that converts into closed
    `Manifold` solids so sculpted statues, gargoyles, sea caves, and gnarled
    roots can participate in CSG booleans and LOD ladders.
- **Acceptance criteria:**
  - Watertight manifold output for sculpted solids; ivy/root props conform
    without z-fighting to arbitrary showcase masonry kits.

---

### Stage 5 — Flagship Vertical Slice (`examples/integration-game`) & CI Budgets

**Goal:** Prove the entire stack in a playable, self-contained game template and
lock down performance budgets in CI.

- **Playable `integration-game` vertical slice:**
  - Upgrade `examples/integration-content` + `examples/integration-game` into a
    streamed multi-chunk settlement (`WorldManifest`) featuring a grounded
    walk/run controller over cooked building + `HeightField` colliders, portal
    interior culling (`PortalCullingPlugin`), interactive jointed doors,
    live day/night & rainstorm transitions, and distant octahedral impostors.
- **Automated performance & size regression gates:**
  - Headless benchmark harness checking cooked `.ashlar` byte sizes, unique
    triangle counts per LOD band, KTX2 VRAM footprint, and chunk-spawn frame
    spikes.

---

## Before ending a sprint

Run the verification gate in order.
`--test-threads=1` keeps GPU tests and the heavy native and bake builds from contending.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
just configs
just doc
cargo deny check
cargo check --target wasm32-unknown-unknown -p ashlar-web
cargo test --workspace -- --test-threads=1
```
