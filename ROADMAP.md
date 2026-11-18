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
- Sweeps (`Geometry::sweep`, `sweep_closed`, `sweep_tapered`, `sweep_curve`, `sweep_curve_closed`,
  and `sweep_section` for an outline drawn in part space)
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

A `StandIn` on an element or an instance starts it at a feature size, in place of what it replaces,
so a far level can swap a tower's storeys for one shell.
The two ranges meet at one number, so every level draws exactly one of them,
and validation refuses a stand-in that could leave a level empty.
`Geometry::facets` gives the shell its panes as one-sided quads, two triangles each,
and `Element::occlusion` scales what the cooked writer bakes on them, so they bake as dark as recessed panes.
`StandIn::casting_shadow` marks a stand-in whose shadow is its storeys'.
A `Floorplan` door or bare window in an exterior wall is shut by a stand-in leaf from level 1 until the opening closes.
`crates/ashlar/tests/stand_in.rs` and `crates/ashlar-manifold/tests/stand_in.rs` hold the ranges, the validation,
the facets and the factors through a cook;
`a_door_and_a_bare_window_are_shut_from_level_one_until_they_close` in `lod_ladder.rs` holds the leaf,
and `the_tower_stands_in_with_few_pieces_the_same_outline_and_the_same_shade` in `examples/showcase/tests/city.rs`
holds a cooked city tower's level 2 to level 1's outline and shade.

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

Three surfaces cover the parts of a building that are not walling.
`library:dressed-stone` is freestone with no joints of its own, for quoins, mouldings and sills,
with a `perpends` parameter for long runs;
`library:beam-oak` is frame oak with its grain along U on a 4 m by 0.5 m repeat;
`library:pantiles` lays S-profile tiles in lapped courses.
Their tests in `crates/ashlar-material/tests/surfaces.rs` hold the relief, the grain direction, the joints and a 256 bake.
The showcase cottage sweeps each oak member along its own axis and maps it intrinsically,
and `the_oak_grain_runs_along_every_member` in `examples/showcase/tests/cottage.rs` checks about 3,900 triangles of it.
Leaf cards carry reflectance plus transmittance read off published leaf optics,
and `crates/ashlar-material/tests/foliage.rs` holds every card within four fifths and five quarters of its target.

**Rocks (`ashlar-organic`).**
Boulders, river boulders, erratics, talus, crags and hoodoos are signed distance fields
meshed on a lattice and simplified to a budget per level; columnar basalt is built from prisms.
Every level is closed and consistently wound, and every piece reaches the ground.
`generate_rock` refuses a spec with a number outside its documented range, NaN included.
`every_level_of_every_rock_is_closed_consistently_wound_and_grounded` runs 41 specs,
including the showcase's hamlet bluff and river boulders;
`many_seeds_of_every_preset_are_closed` runs 32 seeds of each in release, where it takes about two and a half minutes,
and `specs_out_of_range_are_refused` holds the validation.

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
- The hand-over to a stand-in, and to a cell, which keeps a replaced piece drawn by its distance to the farthest piece
  taking over plus one crossfade margin.
  `a_stand_in_takes_over_its_placements_with_no_hole_and_no_pop` and `a_stand_in_in_a_cell_takes_over_with_no_hole`
  in `crates/ashlar-bevy/tests/cooked.rs` sweep 1,600 eye positions through each.
- `AshlarPlugin::stand_in_shadows`, which casts each stand-in marked `casting_shadow` alone,
  at every distance, on a layer only the sun renders, as an `AshlarShadowCaster`.
  `a_casting_stand_in_casts_for_what_it_replaces_on_its_own_layer` covers it with, without and inside a cell.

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
`write_materials_as` writes one bake in several copies, raw, block-compressed (BC7, BC5, BC6H with the `bc` feature)
and ASTC 4x4 for phones (with the `astc` feature, emissive raw),
each with its own library, and a map whose bytes equal an earlier one in the same slot is written once.
`ashlar_bevy`'s `MapCopy::best` names the copy an adapter should load: BC, then ASTC, then raw.

**Joints, sway and fracture ([ADR 0008](docs/adr/0008-joints-sway-and-fracture.md)).**
A part declares `Joint`s (hinge, slider, rotor, swing) and an element moves with one through `Element::on_joint`;
position zero is the authored geometry, shut for a door, and `Joint::closes` names the portals it shuts there,
resolved by the cook to the nearest placed portal within 2 m of the pivot.
The cooked file is version 3: a jointed element's meshes are in its joint's frame,
its proxy leaves the static set, and the file lists one `CookedJoint` per placement and joint.
`ashlar-bevy` spawns an `AshlarJoint` entity per joint with its pieces under it and its colliders on it,
drives hinges, sliders and rotors directly, shuts portals while a door is shut,
and gives `AshlarJoint::physics()` for an Avian or Rapier joint with `driven = false`.
A swing is flagged by `MeshTag` height code `0xffe` and swayed by the surface shader's vertex stage, scaled by the wind weight.
`Element::fracture` cuts an element at bake time into seeded Voronoi shards,
each the element less the half-spaces outside its cell, so the broken faces wear the fracture slot,
cooked with a convex hull, a volume and a centroid; `AshlarBreak` swaps the intact pieces for them with no new mesh.
The `.collision` file, version 2, carries each joint with its proxies at position zero.
The `keep-yard` showcase scene holds it together: the keep's gate leaves and postern on hinges that block the gate shut,
two swaying banners, a windmill whose sails clear the ground and the buck at every angle,
a sliding yard gate, a lantern, three breakable crates and a breakable wall section;
the cottage's doors are jointed with colliders and its porch lantern swings.
Tests: `crates/ashlar/tests/{joints,fracture}.rs`, `crates/ashlar-manifold/tests/{joints,fracture}.rs`,
`crates/ashlar-bevy/tests/{joints,fracture}.rs`, `examples/showcase/tests/articulated.rs`,
and the GPU draw test `a_swinging_piece_turns_about_its_pivot_in_the_wind`.

**Budgets and CI.**
`just budgets` runs the web content step cold and `scene-stats` for six world scenes,
and holds what they write to `tools/web-probe/budgets.ron`:
pieces, batches, materials, meshes and triangles per scene and level, cooked bytes, the maps each scene's pieces bind,
the gallery's maps, the whole asset root and the step's time, 346 quantities in all.
A missing copy, or a zero where a ceiling expects bytes, fails it.
The WebGL2 shader tests in `crates/ashlar-bevy/tests/web_limits.rs` open wgpu's noop device,
which validates every layout, shader module and pipeline and runs nothing,
so `just webgl2` writes every pipeline the plugin builds as GLSL ES 3.00 with no GPU, and CI's Test step runs it.
`.github/workflows/web.yml` builds the demo with trunk, checks the budgets with the time advisory,
and runs `tools/web-probe/smoke.mjs`, which opens scenes in headless Chrome on SwiftShader
and fails on a quit, a panic, a lost context, a failed download or a frame of one colour;
its verdicts are unit tested against recorded consoles (`node --test tools/web-probe/smoke.test.mjs`).
`docs/guide/testing.md` describes each check.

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
Seeded trees, shrubs and deadwood,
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
It loads the block-compressed maps where the adapter samples BC, the ASTC maps where it samples ASTC and not BC,
and falls back to the raw copy when the chosen copy fails to load;
`maps=raw`, `maps=bc` or `maps=astc` in the query string loads one copy,
or the raw one, with a warning, when the adapter cannot sample the copy named.
Its handheld quality draws with `SurfaceQuality::HANDHELD`.
No terrain, organic or world scene is in the web demo or the integration template.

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
- The `Floorplan` shut leaf wears the plan's trim slot, because a plan has no door slot,
  so at level 1 the villa's front door reads as a deep shadow rather than a painted door.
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
  naga writes every pipeline the plugin builds as WebGL2 GLSL, which a test holds on the noop device,
  but no browser has been run on it since, so whether a driver compiles it, and how long that takes, is unmeasured.
- `SurfaceQuality` is one setting for the whole app, not per camera,
  and changing it recompiles every surface pipeline.
- Terrain is authored as `AntiTilingMaterial` and drawn through a `TerrainSplatMaterial` twin.
- Height maps are `R16Unorm`, which WebGL2 has only as an extension.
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

- Stand-in shadows cut the sun's casters natively (20,818 to 5,208 in the metropolis overview),
  but their effect in the browser, where WebGL2 has one cascade, is unmeasured.
- `metropolis-large`'s near and mid views are 16-17 ms a frame natively on a shared machine,
  most of it per-entity visibility work on level-0 pieces, which stand-ins do not touch.
- No browser number was taken after the performance pass or this one: WebGPU, the WebGL2 frame,
  the handheld quality and real phones are all unmeasured, and the phone gains are inferred.
- The browser smoke test (`just web-smoke`) and the Web workflow (`.github/workflows/web.yml`) have never run end to end,
  here or on GitHub, and actionlint has not checked the workflows.
  Whether SwiftShader's WebGL2 loads a scene within the test's 300 s on a hosted runner,
  and how long the content step takes on its four cores, are unknown.
  The smoke test's one-colour check catches a blank frame, not a faint broken one; the console catches those.
- The wasm module's budget is inferred from an earlier stock build, not measured:
  it needs `just budgets-propose --wasm target/web/dist` after a `just site`.
  The budgets do not hold chunk-spawn frame spikes.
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
- The integration template's village floats in fog with no ground, so it shows no contact shadow or scale,
  and the template has not been built for wasm.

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
- `tools/web-probe/budgets.ron` still budgets `stone-keep`, which the web demo replaced with `keep-yard`,
  so `just budgets` fails until `just budgets-propose` measures the new scene.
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

---

## Staged roadmap

Names in backticks below that the code does not have are proposals.
Stage 2 is built, and its `JointSpec` became `Joint` with `JointKind`;
`CookedJoint` and `AshlarJoint` exist as ADR 0008 describes.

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

**Built, 2026-11-18**, and held by tests ([ADR 0008](docs/adr/0008-joints-sway-and-fracture.md);
"Built and tested" above has what each piece does).
The acceptance scene is the web demo's `keep-yard`: an opening keep gate and postern, a turning windmill,
swaying banners and lanterns, and three crates and a wall section that break into shards
with no solid kernel in the game.

What was built:

- Joints on a part (`Joint::hinge`, `slider`, `rotor`, `swing`), moved by the elements that name them,
  cooked in the joint's frame as cooked file version 3, and spawned as an `AshlarJoint` entity per placement and joint.
- A driver in `ashlar-bevy` that opens and closes hinges and sliders, spins rotors,
  shuts the portals a joint names, and steps aside for a physics engine with `driven = false`.
- A swing mode in the vertex shader, flagged by `MeshTag` height code `0xffe` and scaled by the wind weight.
- Offline fracture per element, with a convex hull, a volume and a centroid on each shard,
  and `AshlarBreak` to swap the intact pieces for them.
- A `.collision` file, version 2, that carries each joint with its proxies.

What was cut, and why:

- Joints on an `Instance` or a `Socket` attachment, and joints on joints.
  Every moving thing in the showcase is an element of a part, and a part's joint serves every placement.
  Props and glTF mounts on a jointed part, and instances attached to a moving element, do not follow it.
- Fracture of a `Part` or a `MergedGroup`, and fracture through `Shape::Intersection`.
  An intersection gives every operand's faces the body origin, so no cut slot could be tagged;
  subtracting the outside of each cell's half-spaces can.
- A dependency on Avian or Rapier.
  `AshlarJoint::physics()` is plain data, and `docs/guide/integration.md` maps it, unrun, onto both.
- A portcullis.
  The keep's porch stands 0.44 m above the gate arch, so a portcullis has no room to rise;
  the gate leaves meet "portcullis/door", and a sliding yard gate shows the slider.
- Chains, multi-link pendulums and cloth.
  A swing is one rigid piece or one bending sheet, drawn and not simulated.
- A waterwheel. The windmill meets "waterwheel or windmill".

The plan said articulated sub-trees must be kept from being flattened into static merge groups.
Standalone elements were already outside every merge group;
what flattened them was a concatenated cell level, which now keeps jointed and fracturable elements as parts.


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
  - Partly built: `just budgets` holds cooked bytes, pieces and triangles per
    level, and map bytes on disk and on the GPU (see "Budgets and CI" above).
    Chunk-spawn frame spikes are not gated.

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
just webgl2
just budgets
```
