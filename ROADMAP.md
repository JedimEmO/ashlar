# Ashlar roadmap

This document holds the rules every change to the `ashlar` workspace keeps,
what the workspace can do today, and the stages planned next.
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

**One compact vertex layout for cooked meshes.**
Every cooked building, prop, rock and tree mesh uploads as
`POSITION` `Float32x3`, `UV_0` `Float32x2`, `ATTRIBUTE_ASHLAR_FRAME` `Snorm16x4`
and `ATTRIBUTE_ASHLAR_SURFACE` `Unorm8x4`, 32 bytes a vertex.
A terrain top adds `ATTRIBUTE_ASHLAR_SPLAT` `Unorm8x4`, so it is 36 bytes and a layout of its own.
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
- `Floorplan`, `Stair`, `Railing` and `Roof` builders, validated by path.
  A `Floorplan` takes simple-polygon rooms, and `Roof` takes a `[w, d]` rectangle;
  parametric buildings, below, says what sits on top of them.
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
- The far ring and the reveal ([ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md)).
  A `WorldFarRing` on an `AshlarWorld` spawns the chunks past the load distance far:
  each root carries `AshlarSpawnBeyond`, so only the pieces drawn past `load - overhang` spawn.
  A chunk changing between near and far keeps the self it is leaving until the other has `AshlarChunkReady`,
  and a streamed chunk is hidden until its terrain root has spawned or failed.
  `crates/ashlar-bevy/tests/far_ring.rs` holds a far root's pieces, the reveal over a 600-frame walk of a streamed world,
  and the ring drawing past the unload distance; the unit tests in `world.rs` hold the hand-overs, the ring's budget and its release.
- `PropCollider::height_at` and `normal_at`, the ground a `HeightField` draws,
  read off the checkerboard triangle under the point.
  Four unit tests in `crates/ashlar/src/prop.rs` hold the split,
  and `crates/ashlar-terrain/tests/height_at.rs` compares 400 seeded points with level 0's own mesh, at most 1.8e-7 m apart.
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
The cooked file is version 5 (version 3 added the joint frames, 4 the room outlines of ADR 0010, and 5 the loose things of [ADR 0017](docs/adr/0017-things.md)):
a jointed element's meshes are in its joint's frame,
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

**The flagship slice ([ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md)).**
`examples/integration-content` cooks a settlement of fifteen 64 m chunks (`integration_content::cook`):
a river valley with a river, a cobbled road, a hamlet, a stone bridge and a keep on the east rise,
trees, shrubs, reeds and rocks scattered, and two tree species that end in impostors.
Its structures are the game's own adobe green, four generated houses, and the showcase's keep yard, timber cottage and stone bridge,
and it bakes only the materials the cooked files bind.
`examples/integration-game` streams it with one `AshlarWorld` held whole and a far ring to 300 m, behind a loading screen,
and walks it: a kinematic capsule (`walk.rs`, with no `App` in it) over the colliders the plugin spawns,
terrain height fields through `height_at`, bridge deck, floors and stairs, stopped by walls, trunks and shut doors,
with `E` opening hinged doors and sliding gates, portal culling on every building, a day that runs in 24 minutes,
and a storm that wets every surface in sixteenths.
It links `ashlar-bevy` and `bevy` and no kernel, graph engine or physics engine.
The walker is not library code: a game with an engine builds colliders from `AshlarColliders` and `AshlarJointColliders` and needs none of it.
Tests: `examples/integration-content/tests/settlement.rs` (the doorsteps, the bridge deck over the water, the keep's pad,
the walk on paved ground, the trees ending in impostors, the terrain's level 0 ending before a far chunk begins, and a release test that cooks and reads the world back),
`examples/integration-game/src/walk.rs` and `tests/slice.rs`,
`tools/web-probe/tests/slice_walk.rs` (the walker over the cooked settlement from the spawn to the keep gate, over the bridge, through both doors and up the stair),
and `the_template_game_links_no_kernel_no_graph_engine_and_no_physics_engine` in `crates/ashlar-bevy/tests/boundary.rs`.
The game builds for `wasm32` (`cargo check --target wasm32-unknown-unknown -p integration-game`, and a trunk build)
and draws under `--webgl2-profile`.
It has not been opened in a browser, and nothing reads the pixels of the 44 stills `--tour` writes.
Since [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md): the browser build is WebGPU and draws the desktop frame, and `--webgl2-profile` is gone.

**The slice plays ([ADR 0012](docs/adr/0012-a-play-layer-that-names-things-by-cooked-ids.md)).**
The walker runs by default and jumps 0.95 m under a gravity of 13 m/s², with coyote time, a press buffer, ground acceleration, air steering that cannot turn round
and one airborne step-up, so its reach is 1.35 m, and a fence from the manifest keeps it on the ground.
`view.rs` glides the eye up a step, dips it on a landing, bobs it and kicks it when a strike lands, and the eye stays under the capsule's crown.
`CollisionWorld::cast_ray` finds what the crosshair is on against the collision proxies, doors included.
`examples/integration-game/src/play/` is the game on top, one plugin and one block in `main.rs`, deletable whole:
a label that names the thing and its key, `E` on what is looked at, chests and crates searched into an inventory, three readable books,
a keep that starts locked with its key in the cottage's chamber chest, crates and a wall that break with shards that fall and settle,
fatigue that jumps spend and `Z` rest restores while the day runs on, a day count, message lines and panels that free the mouse.
Things are named from the ids the cooked file carries, through a table and rules, with state keyed by placement.
Tests: `examples/integration-game/src/walk.rs` (the jump, the ground, the air, the step events, the fence, the ray) and `src/view.rs`,
`tests/play.rs` (the crosshair, a shut door hiding what is behind it, searching, fatigue and rest, the lock, a break and its shards at any frame rate, the panel's freeze, and that nothing outside the play block names the layer),
`tests/hud.rs` (the label, the clock and the play tour's staging), and `tools/web-probe/tests/slice_jump.rs` (no roof within a jump of anything a walker can stand on, `#[ignore]`d with the walks).
`--play-tour DIR` writes eight stills of the HUD's states, each looked at once, and the HUD draws under `--webgl2-profile`.
Nobody has played it in a window: the jump's feel, the eye on the cottage's stair, and a click on a panel row are judged by tests and stills alone.
Since [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md): there is no WebGL2 profile; the HUD draws in the one frame.

**Parametric buildings ([ADR 0010](docs/adr/0010-parametric-buildings-are-generators-over-the-recipe.md)).**
A lot polygon, a storey count and a list of rooms become an ordinary validated `Building`, with nothing new in the recipe.
`Footprint` (`ashlar::footprint`) is a validated simple polygon with holes, offset per edge, chamfered, split by a line.
`straight_skeleton` (`ashlar::skeleton`) is a brute-force kinetic wavefront over footprints of up to 256 vertices,
and `FootprintRoof` (`ashlar::roof`) builds hips, gable ends on triangular hip ends, mansards with a curb and courtyard roofs from it,
with each deck thick across the slope and a cap over every convex fold.
`UvMode::Slope` lays tile courses level on every face, the same way up on front, back and hip-end slopes.
`Floorplan` takes simple-polygon rooms: exterior walls meet at any corner from 60 to 300 degrees, mitred unless the corner is square,
partitions meet at right angles, and a room that is not a rectangle has a `Room::outline`, so it is a prism and not its box.
`FacadeGrammar` (`ashlar::facade`) fits named modules to an edge by length and places nothing itself,
and the corporate tower's bays are placed through it with the recipe unchanged bit for bit.
`ashlar::layout::generate` turns a `LotSpec` into a building: one stair core stacked through every storey, rooms cut from each storey,
doors on a spanning tree from the street door, windows where the grammar puts bays, a plinth, string courses and a roof,
with a `LayoutReport` of what it decided.
The acceptance test meshes every generated building and requires no coplanar overlap, unfiltered,
and a walk from the street door to every room across storeys through the portals the mesher found,
with each stair's well open through the floor above and the ceiling below.
It runs 48 seeds by default, and all 300 seeded lots of its ignored sweep built and passed in release;
roofs alone were meshed for seeds 0 to 9,999 with none fighting.
Tests: `crates/ashlar/tests/{footprint,skeleton,roof,facade,floorplan_polygons,layout,room_outline,uv_slope}.rs`,
`crates/ashlar-manifold/tests/{footprint_roof,floorplan_polygons,generated_buildings,slope_uvs}.rs`,
and `examples/showcase/tests/{parametric,villa_plan,corporate_grammar}.rs`.
`the_villa_plan_fights_nothing_for_depth` is the first test to mesh a `Floorplan` with no pair filtered out,
and it found 49 pairs in the untouched plan, which are fixed.
The showcase's `parametric-street` scene holds eight generated buildings on six kinds of lot and a hand-written courtyard block under a roof with a hole.

**Sculpted solids ([ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md)).**
`Shape::Sdf` (`Geometry::sdf(field, edge)`) is a solid described as a signed distance field, negative inside and in metres.
`ashlar::sdf::Sdf` has five primitives (sphere, ellipsoid, capsule, round cone, rounded box),
smooth union, subtraction and intersection, a rigid pose, a mirror fold and value-noise displacement.
It evaluates in pure Rust, so it validates by path with no kernel, and `ashlar-manifold` meshes its zero set with the kernel's level set,
`Manifold::from_sdf_seq`, sequentially, so the same field gives the same triangles on one machine.
A sculpt is a closed two-manifold solid like any primitive: it can be cut, used as a cutter, joined into a merge group and coarsened by the ladder.
The ladder doubles and quadruples its edge and drops its fine displacement and thin members, and `lod_size` keeps a sculpt of small members whole.
A sculpt comes out at about `5.3 * area / edge²` triangles, measured on a 1.15 m² gargoyle.
`OccluderBvh::closest_hit_normal` answers the nearest hit with its face's normal.
Tests: `crates/ashlar/tests/{sdf,occluder_hits}.rs`, `crates/ashlar-manifold/tests/sdf.rs` and `examples/showcase/tests/carving.rs`.
They hold the sign and the zero set of every primitive, the field's bounds over thin ellipsoids under a wide blend and a displacement sampled metres past the box,
a sphere's volume, a cut block's volume to 0.5 %, a cut, a cutter and a merge group, the ladder, determinism, the refusal of a field with no inside,
and the showcase beast meshing alone and closed at every 2 mm from 0.024 to 0.072 m.
The showcase keep carries two gargoyles fused into its parapet through the roof's merge group,
and the carved keep bakes down the ladder with every level closed, the gargoyle whole at level 1 and gone at level 2.
The bounds are held by sampling and not proved.

**Glazing and houses you can walk into ([ADR 0013](docs/adr/0013-glazing-and-houses-you-can-enter.md)).**
`GlazingProfile` (`ashlar-surface`, on `MaterialDefinition::glazing`) makes a window pane a premultiplied, one-sided blended surface
that shows what is behind it from both sides, adds its own reflection and a glow past `glow_from`, and casts no shadow.
`anti_tiling.wgsl` takes one runtime branch on it, with no shader def and no new binding, so a pane needs no `Hdr` and copies no frame.
A definition refuses glazing together with stained glass, water, interior mapping, window lights, a splat, strands, transmission or a mask,
and an opacity that is not above 0 and at most 0.6, each at its own path.
`library:window-glass` is the library's pane, and the cooked file stays at version 4.
From level 1 a glazed window's clear pane gives way to an opaque interior-mapped far twin in the far slot, so a house never looks into its dropped interior;
`Floorplan` windows, the timber cottage and the keep take the same pattern.
The portal culler tests an outlined room as a prism, so a camera in an L room's notch is outside it and a room seen through its window stays drawn.
A `Floorplan` hangs a `DoorLeaf` on a hinge that closes the doorway's portal, boarded or panelled, with its iron,
and dresses a window with glazing bars, an interior stool, curtains and shutters.
It has a slot for each, a trim slot per room, refuses by path what would not fit, and a plan that asks for none builds the recipe it built before.
`ashlar::furnish` is the vocabulary (`RoomKind`, `FurnitureItem` and its `Mount`s, the `Catalogue` trait, `hub` and `lamp_point`),
and `layout::{rooms_of, furnish_rooms, with_furniture}` place a catalogue in a generated building's rooms by seed,
keeping door swings, door approaches, the bands between doors and window stools and curtains clear, with a pendant over every hub.
A `LotSpec` with a `HouseDress` hangs leaves on its doors, dresses its windows, adds a doorstep and picks a wall, floor, ceiling and trim per room by kind and seed;
a window that missed its bay slides within it, a bay that takes none gets closed shutters, and `seeded_house` draws four sizes of village house.
Over 192 such houses (four sizes, seeds 0 to 47), 86.1 % of the bays have a window and every other one is blind,
and the dressed, furnished houses mesh with no coplanar overlap, unfiltered.
The slice's four houses (`examples/integration-content/src/houses.rs`) are the showcase's `parametric::VILLAGE`, furnished from its household catalogue, with ivy on two,
and the green keeps one hand-authored adobe cottage as the worked example of a building written to be entered.
`examples/integration-game/src/lights.rs` first hung a `PointLight` in every room near the camera, ranked them by distance to the camera
(16 drawn on a desktop with the camera's room shadowed, 8 under WebGL2 with no shadows), and eased the exposure while the camera is in a room;
the look pass (below) replaced the lights with a fixture for each pendant, fire, candle and window.
Measured on the workstation that wrote the budgets: the worst near chunk spawns 688 pieces and the worst far chunk 227;
a house is 118 to 284 near pieces and 41 to 104 far, as cooked; under the WebGL2 profile eight shadowless room lights cost under 0.1 ms of a frame of about 2 ms,
and on a desktop the one shadowed room light costs about 2.3 ms (RTX 4090, natively, one run each).
Tests: `crates/ashlar-surface/tests/glazing.rs`, `crates/ashlar-bevy/tests/{glazing,portals,web_limits}.rs`,
two GPU cases in `crates/ashlar-bevy/tests/draw.rs`, `crates/ashlar/tests/{floorplan_dress,furnish_vocabulary,furnish,houses}.rs`,
`crates/ashlar-manifold/tests/{floorplan_dress,generated_buildings}.rs`, `examples/showcase/tests/{household,windows}.rs`,
`examples/integration-content/tests/houses.rs`, `examples/integration-game/tests/slice.rs` and `tools/web-probe/tests/slice_walk.rs`.
They hold the pane's pipeline state and its refusals, a red box seen through a pane at 0.485 of what it shows bare (0.474) and the sun reaching the floor through a pane 79 times as bright as under a roof,
the leaf on its hinge and what the hinge may not meet, no furniture through a wall, a swing, a corridor or a window's stool and curtains, a rug under its table,
the houses meshing clean with a walk to every room through the mesher's portals, each house's cost, the ceilings' proxies inside their houses,
the lights' budget and the exposure's shift, and a walker entering every room of every house on its feet, with the shut front doors stopping it.
The GPU cases are `#[ignore]`d and run by `just draw`; the walks and the cost test are `#[ignore]`d and run in release.
Since [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md): the browser draws the desktop's room lights and shadows, `web_limits.rs` is `webgpu_limits.rs`, and the WebGL2 counts above describe a build that no longer exists.

**A look you can step through ([ADR 0014](docs/adr/0014-a-look-you-can-step-through.md)).**
The slice has three looks in `examples/integration-game/src/look.rs`, stepped by `F4` and chosen by `--look`: `plain`, the old tone with the faults fixed, `soft`, the default, and `heavy`.
`soft` is `TonyMcMapface`, a slight warm grade, a halo by day on a desktop, grain, a vignette and haze that takes the far end of the village, with warm lamps in pools.
`heavy` is that on `AgX`, further. WebGL2 has the same looks without bloom.
The slice spawns no fill light: the sun is `AshlarAtmosphere::key_illuminance` times a storm gain, its shadow goes off from storm level 0.8, and the sky's light is `environment_illuminance` times the look's `ibl_gain`.
`ashlar-bevy` has `AshlarInteriorLight`, a bounce added where the sky is shut out, with `window_glow` and `mapped_room_light` that let a far pane glow by night and not by day;
it adds two rows to `AntiTilingUniform`, 688 bytes in all, no binding and no texture, and a game that does not insert it draws as before.
An interior piece of a room takes its damp and gradient from that room's floor.
`AshlarFilm` is one fullscreen pass for grain and a vignette, before the tonemapper, and `just webgl2` wrote it and both lookup-table tonemappers as GLSL ES 3.00 (the recipe went with the GL path).
`fixtures.rs` reads the cooked furniture ids and the rooms: a pendant at its bulb, a hearth, a range, a candle and a cone of daylight at each window.
`lights.rs` hangs them, up to 28 on a desktop with three shadow units and 8 under WebGL2 with none.
In `soft` and `heavy` a pendant is a downward spot with its near plane inside the shade, so the ceiling's disc is gone.
The rooms the camera cannot see are dark from inside a house and from the street, the nearest rooms seen cast shadows on a desktop, and every unshadowed light stops short of the camera's room.
`integration-content`'s `palette::tune` warms and darkens the plaster, paints, cloths, boards and tiles, the household has clutter and a shade slot of its own, the keep has seven ivy roots,
the generator gives a house a hall that is a room (125 of 144 over seeds 0 to 47), and each house stands 2 cm over its pad.
The tour is 44 stills, `just slice-tour looks` takes it in each look, and `<still>.compare.png` puts the three side by side.
The worst near chunk is 632 pieces against a ceiling of 688, and `budgets.ron` did not move.
Tests: `examples/integration-game/tests/{lights,slice}.rs`, `tools/web-probe/tests/lights.rs`, `crates/ashlar/tests/halls.rs`, `crates/ashlar-bevy/tests/{draw,web_limits}.rs`, `examples/integration-content/tests/{houses,settlement}.rs` and the showcase's `household.rs` and `ivy.rs`.
They hold the looks' keys and defaults, no look asking WebGL2 for what it lacks, no fill light, a storm that dims the sun, windows that glow by night only,
the lights' budget, hidden rooms dark, no unshadowed light reaching the camera's room through a wall, a bounce on a shut-in wall and none on an open one, the film's corners, and the halls.
The GPU cases are `#[ignore]`d and run by `just draw`.
The look was tuned in five rounds of stills and the lights in three.
Since [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md): every look blooms in the browser too, the browser draws 28 room lights with three shadow units, and `just webgpu` writes the film pass and the tonemappers as WGSL.
Since [ADR 0018](docs/adr/0018-a-lens.md): the film runs after the tonemapper, every look draws through TAA, and every unshadowed light outside the camera's room stops short of every room the camera sees but its own, eased and held.

**The browser is WebGPU ([ADR 0015](docs/adr/0015-the-browser-is-webgpu.md)).**
WebGL2 is gone from the workspace, and the slice and the web demo draw the desktop frame in a browser: `Hdr`, SSAO, the environment light, three cascades, shadowed room lights, bloom and the film pass.
`Profile`, `--webgl2-profile`, `Bands::Auto` and every `WEBGL2` branch are deleted, both apps name bevy's `webgpu` feature, and the shader asks each map for its level count with `textureNumLevels`.
`ashlar_bevy::browser` holds the floor: `BROWSER_LIMITS` (24 sampled and 8 storage textures), `HANDHELD_LIMITS` (WebGPU's guaranteed 16 and 4),
`FLOOR_FEATURES` and `HANDHELD_FEATURES` (`rg11b10ufloat-renderable` for bloom, and on the full tier `float32-filterable` for SSAO), `browser_features()`, `held_to_browser` and `prefiltered_environment_light`.
The last filters a sky on the CPU into an `EnvironmentMapLight`, which is how the demo's handheld tier gets its light, since Bevy's own filter needs 6 storage textures.
On a device without `TEXTURE_FORMAT_16BIT_NORM` the plugin narrows an arriving `R16Unorm` height map to `R16Float`, and a splat height stack that meets both formats narrows the rest.
`crates/ashlar-bevy/web/webgpu-check.mjs` is a Trunk initializer that refuses a browser below the floor's limits or features, or without a secure context, WebGPU or an adapter, with a message on the page and before the module starts.
Its handheld link keeps the visitor's query.
`tests/webgpu_limits.rs` runs on wgpu's noop device with each tier's limits and features and no more:
it validates every layout and pipeline, writes every ashlar stage as WGSL (1,560 without `strands`),
holds the script's `FLOOR` and `FEATURES` lines to the Rust constants, takes each feature away in turn and expects the refusal,
and checks that each camera's view has an environment map and an SSAO pipeline that compiled, with the filter's compute pipelines on the floor device and not the handheld one.
`just webgpu` runs it with and without `strands` and then fails on any mention of the retired GL path outside the changelog, the roadmap's stage records and the decision records; CI runs it.
`just browser-check` compiles every stage in Chrome's own compiler (`tools/web-probe/shaders.mjs`) and draws the slice and two demo scenes in headless Chrome on this machine's GPU, by hand.
In headless Chrome 157 on the RTX 4090 the slice loaded on WebGPU with the BC maps, drew 121 frames and 242 submits after loading with no validation error and no lost device,
and 1,687 stages compiled with no error and no warning (counted before the review's fixes).
On SwiftShader's WebGPU, 16 and 4, the slice's page showed the refusal and the app never started.
The slice's module is 42,920,330 bytes raw and 13,125,565 gzipped, with wasm-opt at `-Oz`.
Tests: `crates/ashlar-bevy/tests/{webgpu_limits,draw,baked}.rs` and the lib tests of `browser` and `anti_tiling`, `examples/integration-game/tests/{lights,slice}.rs`, `examples/web`'s lib tests, and `node --test tools/web-probe/smoke.test.mjs` (12, over recorded consoles).
The web demo's full tier, its handheld light and the smoke test's SwiftShader scenes have not run in a browser since the change.

**Air ([ADR 0016](docs/adr/0016-air.md)).**
`ashlar-bevy` has `AshlarClock`, fixed steps of 1/60 s from `Time<Virtual>` that a still settles and holds, so particles, grain and a game's flicker repeat.
`AshlarHaze` on a camera is Bevy's volumetric fog in one box round it, with the ambient term off, Bevy's whole-box attenuation divided back out and no jitter;
only lights that cast shadows and carry `VolumetricLight` scatter, and the key light carries it while any camera has haze.
`AshlarEmitter` and `AshlarEffect` are particles simulated in one compute pass with no readback, a ring of slots per emitter in one pool,
drawn as one transparent item per emitter on `Hdr` cameras, culled and sorted by a sphere leaned along its drift, lit at the centre by the key light's cascades and the clustered lamps' shadows, and faded into what stands behind them through the depth prepass.
The film's grain follows the clock.
The slice's first shadow cascade ends at 6 m, chosen by a flicker experiment over ten candidates, which halved the flicker the owner saw (a mean of 1,744 changed pixels a frame of day to 926).
`examples/integration-game/src/air.rs` reads a building's cooked placements and rooms for its effects:
flames and sparks at each hearth, the showcase fireplaces included, a flame at each range and candle, smoke at each chimney, the keep's by hand, and dust in the rooms the camera is in.
Haze and dust are the look's, and `plain` has neither. The four generated houses have a chimney stack over each fire, and the web demo's timber cottage smokes from its two pots.
The tour is 50 stills, six of them the air's.
Measured on an RTX 4090 natively (`just air-cost`, now `just slice-cost air`, 1280 by 800, `soft`, 300 frames, one run): the air adds 0.2 to 0.35 ms to a median frame of 6.6 to 7.8 ms, on a frame bound by the CPU.
The haze and the simulation have no GPU time of their own; nothing was measured on a weaker GPU or in a browser.
`just slice-flicker` counts in `plain` and measured 960 and 680 changed pixels on `sun-patch` and `beam` against ceilings of 1,200 and 850, where the old cascades measure 2,079 and 1,013; a pair that changes over 5,000 pixels fails it as a step of the whole frame.
Tests: `crates/ashlar-bevy/tests/{air,webgpu_limits}.rs` and the lib tests of `clock`, `haze`, `particles` and `particles::sim`, `examples/integration-game/tests/{air,lights,slice}.rs`,
`examples/integration-content/tests/{houses,settlement}.rs`, `examples/web`'s `the_timber_cottage_smokes_from_both_pots` and `tools/web-probe/tests/slice_walk.rs`.
They hold the clock's steps and its settle, the haze's mapping to Bevy and its box following the camera, the ring never overwriting a living particle, births that do not depend on how frames split the steps,
the allocator and the budget, the GPU's pool against its CPU mirror within 1e-3 m, dust bright in a beam and dark in the shade, a beam in haze with the shaded wall unchanged within 2 %,
no lamp's haze through a wall, soft particles against a wall, the effects found in cooked placements, only shadowed lamps scattering, a stack over every fire through every roof, and the flicker under its ceiling.
The GPU cases are `#[ignore]`d and run by `just draw`; the flicker check is `just slice-flicker`.
Since [ADR 0018](docs/adr/0018-a-lens.md): on a temporal camera the haze's dither moves and its steps are halved, particles are drawn after the resolve, and the flicker check counts consecutive frames under ceilings of 110 and 123.

**Things ([ADR 0017](docs/adr/0017-things.md)).**
A thing is a prop with a family, a stable id and a place.
`Shape::Grid` (`ashlar::grid`) is a closed solid from a grid of points, a sheet thickened along its normals or a shell closed by a second grid on the same border,
with rest-space UVs that survive a cut or a union and a ladder that keeps every second or fourth row and column; `Geometry::rounded_box` fillets every edge of a box.
`ashlar-cloth` writes grids: `drape` is position-based dynamics in `f64` over round boxes, capsules, planes and fields, with pins, folds, layer contact, a crease floor and tethers,
and `cushion` is a closed-form shell with a crown, ears, dents, button tufts and the seam path for piping.
`ashlar-things` is the `Family` trait, `Kit`, `ThingClass` (`furniture`, `small`, `tiny`), path ids seeded per socket,
arrangements (row, stack, settings, single, scatter), `dress` by rule over a furnishing, `on_surface`, `by_hand`, `Overrides`, `check` against door keep-outs and socket surfaces,
and `apply`, which adds each placement merged into its room's group, instanced loose on a file shared by its variant, or unique loose, as the game's closure says.
A socket can carry a `SocketSurface`, the cooked file is version 5 with `things`, `sockets` and `thing`, `Content::write_things` cooks thing files over their class's ladder, and the cache's `FORMAT` is 13.
`ashlar-bevy` spawns each `ThingRef` as a child root of its own on the shared file, with `AshlarThing`, `AshlarThings`, `AshlarThingSockets`, `AshlarThingSpawned` in `AshlarSystems::Spawn` and `AshlarPlugin::thing_reach`,
culls a thing with its room, tags it from its room's floor and skips it in the far ring past its reach.
Eleven library graphs carry what is texture: linen, wool twill, ticking, leather, ripstop, a page block, a sixteen-cover book-cloth atlas, joinery oak with end grain, moulded polymer, anodised metal and a status strip.
The showcase's first eighteen reference families (`examples/showcase/src/things/`; the populate pass below makes them 84) were village books, chests, beds, plates, bowls, cups, tankards, jugs, knives, spoons and forks,
and sci-fi slates, cartridges, cargo cases, bunks, trays, mugs and sporks; it also has rules, two kits, the household catalogue rebuilt on them, the scenes `things-village` and `things-scifi`, and `ashlar-preview --things`.
A request is folded to the family's variants before it is arranged, so a stack is packed at the size it is drawn, and `Placement::look` keeps the unfolded draw for the instanced look; `ashlar-world`'s composition carries a building's loose things under its prefix.
The slice's four houses are dressed: shelf books and cutlery merged, books and tableware instanced loose, the study's open journal unique; the play layer takes a loose thing, reads the journal, opens a hinged chest's lid with its panel, and remembers what was taken across streaming in `Taken`.
Measured on the workstation that wrote the budgets: a 1.6 by 2.2 m blanket drapes in 0.35 to 0.42 s in release, 200 roots of one thing file draw as one bin a mesh of 200 instances with or without per-root overrides,
the worst room is 39,675 level-0 triangles (the brick house's living room, after merged requests were folded to variants) and the worst near chunk, measured before that fold, 803 pieces, 40 loose things and 267,152 bytes of thing files.
Tests: `crates/ashlar/tests/{grid,things}.rs`, `crates/ashlar-cloth/tests/{drape,cushion}.rs`, `crates/ashlar-manifold/tests/grid.rs`, `crates/ashlar-things/tests/{arrange,dress,apply}.rs`,
`crates/ashlar-content/tests/things.rs`, `crates/ashlar-material/tests/things.rs`, `crates/ashlar-bevy/tests/{things,instancing}.rs`, `examples/showcase/tests/things.rs`,
`examples/integration-content/tests/things.rs` and `examples/integration-game/tests/play.rs`.
They hold every refusal by path, closed and outward grids, drapes that neither go into a collider nor stretch past 1.15 nor cross themselves, a cushion as thick as asked,
ids that stay put under unrelated changes, nothing on a floor or a door's approach, each family deterministic, closed at every level and under its class's ceilings,
loose things spawned, shared, culled, tagged and skipped, a taken book that stays taken when its building spawns again, and each room's cost.
The GPU case in `instancing.rs` and the room cost test are `#[ignore]`d, run by hand and by `just slice-check`.

**A lens ([ADR 0018](docs/adr/0018-a-lens.md)).**
`AshlarLens` on a camera is Bevy's TAA with `MipBias(0.0)`, `Msaa::Off` and the temporal shadow filter, Bevy's Gaussian depth of field sized as a share of the frame by `AshlarDepthOfField`, and Bevy's auto exposure bounded by `AshlarMetering`;
the plugin remembers what the camera had and puts it back when the lens lets go.
`AshlarFocus` is written by the game, followed in 0.25 s and its `hold` in 0.08 s, and `AshlarLensSettle` makes focus and metering jump.
The history is reset when the resolve comes on and not on a change to depth of field or metering.
Every cooked piece, both strand prepasses and the sky dome write true motion vectors; a cooked piece's previous position is swayed or winded at the previous time.
On a temporal camera particles are drawn after the resolve with the unjittered projection, and the haze's dither moves with the frame while its steps are halved.
Cooked pieces cast with both faces into shadow maps, which closed the seam along the top of the slice's window wall: the held check went from 813 to 365 on `sun-patch` and 691 to 166 on `beam`, the far wall from 448 and 527 to 0 and 2.
`AshlarSoftShadow` on the sun is a penumbra of `size` metres a metre from its caster, the same across cascades, and on a spot Bevy's own PCSS made to work by a blocker search through `textureLoad`;
four patches of Bevy's shadow shaders apply together or not at all, and take no sampler.
`AshlarFilm` runs after the tonemapper, FXAA, SMAA and sharpening, and gains `fringe`, zero in the middle half of the frame; its grain is value noise with no square cells.
The slice's three looks are all temporal; `soft` and `heavy` have depth of field, soft lamps, a wider sun and a fringe (1.2 and 3 px at the corners at 1280 by 800), `heavy` a bloom stretched 1.25 sideways, and no look meters, because no reference met the tuning's targets.
`heavy` keeps its colour outdoors by day, with one saturation for every section of its grade and a thinner day mist than `soft`'s.
The handheld tier keeps FXAA and none of it, and the web demo is unchanged.
The flicker check counts consecutive frames with the day running, with boxes where no sun may land: 54 to 88 changed pixels on `sun-patch` and 46 to 98 on `beam` in `plain`, under ceilings of 110 and 123.
The capture moves the clock to a whole turn of its wrap when a shot is ready, and on the frame after moves `FrameCount` forward to a whole 1024 and resets the history;
the count never goes back to 0, because Bevy's mesh preprocessing reads a piece's previous transform only on the frame whose count it was written at.
`just lens-repeat` holds two runs of five stills within 400 changed pixels and a summed 24 for any one pixel; they measured 297 pixels and a summed 14 at worst over sixteen pairs of runs.
Measured on an RTX 4090 natively (`just lens-cost`, now `just slice-cost lens`, five shots, 300 frames): the lens adds at most 0.21 ms to a median at 1280 by 800 and 0.26 ms at 2560 by 1600, TAA 0.10 to 0.13 ms of GPU time at the larger size, on a frame bound by the CPU.
Tests: `crates/ashlar-bevy/tests/{lens,temporal,air,webgpu_limits}.rs` and the lib tests of `film`, `anti_tiling`, `wind`, `environment`, `soft_shadows` and `haze`, and `examples/integration-game/tests/{lens,slice,lights,air}.rs`.
They hold what the lens inserts and puts back, the film after every pass that touches the colour, the blur at any field of view, the focus and the hold, the metering's bounds,
both faces in a shadow view and not in a camera's prepass, motion vectors by the previous transform and time, the dome writing motion and no depth, the patches found once in Bevy's text,
a door under TAA with no trail, a mote that keeps its light, the penumbra across a cascade bound, a closed room with no sun, the looks' lenses, the lamp rule with its easing, its hold and the camera's room left whole, the shade boxes, the ghost count, the repeat ceiling and the capture's move to a whole phase.
The GPU cases are `#[ignore]`d and run by `just draw`; `just slice-flicker`, `lens-ghost`, `lens-repeat`, `slice-cost lens` and `slice-tour lens` run the game.

**Populate ([ADR 0019](docs/adr/0019-populate.md)).**
Floors, walls and what stands in containers are dressed after the furnisher, which keeps its draws, ids and footprints (a record of 191 pieces holds it).
`ashlar-things` gains `dress_floors`, `dress_walls` and `dress_contents` over `FloorRule`, `WallRule` and `ContentRule`, with `floor_plan`, `walkable` (a flood with the game's walker), `overlaps` and `outside_rooms` to hold a room afterwards,
the arrangements `Pile`, `Lean`, `Hang` and `Fill`, `Family::hook` and `Family::surfaces`, `Kit::role_params`, and `ThingId::prefix` at the last `#`.
A `Household` (an occupation, a wealth and a tidiness) selects the rows by a `When`, and the showcase has seven occupations.
`Lot`, `dress_lot` and `YardRule` stand a yard's things on graded ground, 2 cm under the lowest corner, and `RunSpec`, `lay_run`, `build_run` and `RunStyle` lay a fence, drystone wall or railing that rakes up a slope to its style's grade and steps past it, with gates that are hinges hung from their own post's ground.
`Exposure`, `Twin`, `ApplyOptions` and `apply_with` bake a loose file under a sky and a class and write its twins, which took over what the template's `houses::indoors` did.
`ashlar_cloth::hang` makes every cloak, banner, wall hanging, washing line and awning, with the bed's retry ladder, and `Spine3D::filleted` rounds a polyline's corners.
The cooked file stays version 5 and the cache's `FORMAT` 13.
Eight library graphs, `wicker`, `straw`, `weathered-wood`, `rope`, `drystone`, `produce`, `screen` and `painted-canvas`, are baked maps with no blend, cut-out or binding, and the showcase has 35 definitions and three atlases over them.
The showcase has 84 families, 66 of them new, five run styles, rules by household and room, four gallery scenes (`things-kitchen`, `things-yard`, `things-keep`, `things-hab`), and the timber cottage, the keep, its yard and the hab pod dressed on families.
The slice's four houses are dressed by their households, five lots are fenced, gated and dressed as structures with no pad, and the green has a `common` and the road its `street-{cx}-{cz}` lamp posts and signposts.
The play layer opens a yard's gate, a cupboard and a crate's lid, draws a bucket of water from the well's crank, lights a lantern by swapping it for its `@lit` twin, reads notices and takes eight more kinds; street lights, torches and braziers light by night.
The tour is 69 stills, and the walk and jump tests have the loose things in their world.
Measured in release: the stone house is 154,623 level-0 triangles and 3,258,286 bytes (it was 125,804 and 2,554,783 before, and 199,451 and 3,932,448 before the catalogue's pieces were asked for `detail = merged`), the worst room 44,223 triangles and 24 merged batches,
a yard up to 1,049,584 bytes, the cottage 104,728 unique level-0 triangles and the keep 95,910; the cook writes 42 loose thing files in 1.1 MB and binds 107 materials, 102.2 MB of maps and impostors, and takes 207 s cold and 7 s from the cache.
`just spikes` measured a walk p95 of 7.0 ms against 9.7 and a worst hitch of 7.6 against 33.3, and `just slice-flicker` 75 on `sun-patch` and 60 on `beam` in `plain`, under 110 and 123.
Tests: `crates/ashlar/tests/filleted.rs`, `crates/ashlar-cloth/tests/hang.rs`, `crates/ashlar-things/tests/{pile,floor,clearance,household,run,lot}.rs` and more cases in `apply`, `arrange` and `dress`, `crates/ashlar-material/tests/populate.rs`,
`examples/showcase/tests/{things_household,things_outdoor,things_keep_scifi,populated,parametric,household,cottage,keep,library}.rs`, `examples/integration-content/tests/{yards,houses,things,settlement}.rs`,
`tools/web-probe/tests/{slice_walk,slice_jump}.rs` and `examples/integration-game/tests/{play,slice}.rs`.
They hold no piled thing overhanging, a lean touching its wall, every room walkable with its things, no two things or a wall past 2 mm and 5 mm, a household's trade showing in its rooms, ids that do not move, every fence style stopping a walker between its posts and every gate leaf keeping its foot over the ground it swings across,
a yard thing on its ground, yards that change no terrain, each indoor and open file written apart, a lantern's twin, the hand-dressed places clear of their doors and furniture, and each family twice the same, closed at every level and under its class's ceilings.
Each important test was checked by breaking the code it holds once.
The GPU conformance of the eight graphs, `just conformance`, agreed with the interpreter within 1e-4 and the bake within one eight-bit code.

**Budgets and CI.**
`just budgets` runs the web content step cold, `scene-stats` for six world scenes and `slice-stats` for the template's settlement,
and holds what they write to `tools/web-probe/budgets.ron`:
pieces, batches, materials, meshes and triangles per scene and level, cooked bytes, the maps each scene's pieces bind,
the gallery's maps, the whole asset root and the step's time,
and the roots, pieces, joints, materials and bytes that the worst near chunk and the worst far chunk of the settlement spawn,
358 quantities in all.
A missing copy, or a zero where a ceiling expects bytes, fails it.
`just spikes` walks the settlement natively three times and holds the median worst hitch and 95th-percentile frame to a `native` section;
it is local, because it is milliseconds on one workstation, and CI holds the counts instead.
The browser-floor tests in `crates/ashlar-bevy/tests/webgpu_limits.rs` open wgpu's noop device held to `BROWSER_LIMITS`,
which validates every layout, shader module and pipeline and runs nothing,
so `just webgpu` holds every pipeline the plugin builds to the floor and writes it as WGSL with no GPU, and CI's WebGPU limits step runs it.
`.github/workflows/web.yml` checks the template game for `wasm32`, builds the demo with trunk,
checks the budgets with the time advisory, walks the template's walker over the cooked settlement,
and runs `tools/web-probe/smoke.mjs`, which opens scenes in headless Chrome on SwiftShader's WebGPU,
expects the phone scene to draw and the full-tier scene to be refused by the page check,
and fails on a quit, a panic, a WebGPU validation error, a lost device, a failed download or a frame of one colour;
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
  It was not run after the last change to the ray, and `just slice-check` does not run it.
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

- No look meters. The metering was tuned and could not darken a bright window from a dark room by 0.3 stop without taking over 15 % of the green's grey, and it darkened the street toward a dark doorway; `AshlarMetering` is built, tested and unused.
- The thing in hand is reached with a 0.08 s time constant, so it is fully sharp about 0.2 s after the hold appears, not at once.
- TAA has no reactive mask, so a pane, water or a far pane could trail; `ghost-turn` showed none, and no strafe past a window was taken. The sky's prepass was not held against SSAO and water pixel for pixel.
- No GPU case draws a soft spot shadow or reads a strand's motion vector back. The sun's penumbra is tested on a sun ten times the real one's width.
- A game that adds Bevy's `AutoExposurePlugin` after `AshlarPlugin` panics on Bevy's duplicate check; add it before or not at all. Leaving the plugin to the game, with a metering lens warning once and staying unmetered without it, would change the template and the guides.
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
- `scifi:cargo-rack` and `scifi:hydro-tray` stand only in `things-hab`, because they do not fit the pod's cabin. `scenes.rs` is declared from `lib.rs` with `#[path]`, not from `things/mod.rs`. No place exercises the `stall-goods` rule.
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
- `tools/web-probe/tests/slice_jump.rs` fails on `house-brick`: its `top_below` reads a washstand upstairs as a place to jump at the roof beside the house, 1.31 m over it.
  A false positive; the test is `#[ignore]`d and `just slice-check` does not run it, and the fix is to cap the jump by what is over the top.
- The showcase's `village-houses` scene draws the corner house hipped, and the slice gives it a mansard so the four houses differ.
- A `Floorplan`'s clear pane and its far twin are the same box in two slots, so `examples/showcase/tests/coincident.rs` skips a pair of which one is level 0's alone and the other a stand-in.
- The ivy on the two houses is sparse: 24 stem metres over a wall reads as young ivy.

---

## Staged roadmap

Names in backticks below that the code does not have are proposals.
Stage 2 is built, and its `JointSpec` became `Joint` with `JointKind`;
`CookedJoint` and `AshlarJoint` exist as ADR 0008 describes.
Stage 3's first pass is built as ADR 0010 describes, and parts of its second pass as ADR 0013 describes (`ashlar::furnish` exists); the other names its second pass uses are proposals.
Stage 4 is built as ADR 0011 describes.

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

**First pass built, 2026-11-18**, and held by tests ([ADR 0010](docs/adr/0010-parametric-buildings-are-generators-over-the-recipe.md);
"Built and tested" above has what each piece does).
The acceptance criterion is met as the roadmap worded it: every generated building has zero `coplanar_overlaps`
and portal connectivity from the exterior entrance to every room across storeys,
checked on 48 seeded lots by default and 300 in an ignored sweep, read from the meshed building and not from the solver's intent.
The acceptance scene is `just preview --scene parametric-street`.

What was built:

- Polygon footprints, a straight skeleton and roofs over them: hip, gable-ended, mansard and courtyard,
  with decks thick across the slope and `UvMode::Slope` courses.
- Polygon rooms in `Floorplan`, with exterior walls at any corner from 60 to 300 degrees and a plan outline on each `Room`;
  the cooked file is version 4 for it.
- A facade grammar that fits modules to an edge, and the corporate tower's ring rewritten on it.
- A solver, `ashlar::layout::generate`, with one stair core stacked through every storey, rooms cut per storey,
  doors on a spanning tree, windows from the grammar and a roof, and `seeded_spec` to draw lots of six kinds.

What was cut, and why:

- Rule-based furnishing. Four packages were full without it, and a room that is connected and clear of depth faults was the criterion.
  The houses pass built it (see below).
- A hard "room program graph". Adjacencies are soft: kept where two rooms share a wall long enough for a door, and reported otherwise.
  A hard adjacency solver is a search problem, and the spanning tree already guarantees connectivity.
- Stair routing. One U-switchback core is placed by the solver; L, straight and multiple cores are not.
- Courtyard footprints in the solver. `FootprintRoof` and `Floorplan` take holes, and the street's courtyard block is written by hand.
- Stretching a part-backed module. A `Pose` has no scale and a kit part is fixed geometry, so only stretch modules, such as a pier or a corner, take slack.
- Partitions at arbitrary angles. They stay axis-aligned in the building's principal frame; exterior walls take any angle.
- Shed and flat roofs on footprints, and rebasing the old `Roof`, which keeps its four gaps.
- Rewriting the city and sci-fi kits on the grammar. Only the corporate ring is.
- Polygon rooms in the portal culler, which keeps using each room's box.
  The houses pass changed containment (see below).

What a second pass would hold:

1. **Furnishing rules** (`ashlar::furnish`): mount rules (along a wall, in a corner, at the room's centre, on a surface) with clearance boxes, placed by seed;
   a 0.9 m corridor kept clear between every pair of a room's doors, measured along the shortest path over the room outline;
   kit furniture from `showcase::furnishings`.
   Acceptance: no clearance box crosses a corridor or a wall, and every room of the street is furnished.
   Built in part, 2026-11-19 (below); the street scene's buildings are not furnished by it.
2. **Courtyards and setbacks in the solver**: holed footprints, and a footprint per storey with roofs over the terraces.
3. **More stairs**: straight and L cores, a corridor spine for deep plans, a second core past about 600 m² a storey,
   and landing railings for L and U stairs, an open known gap.
4. **Hard adjacency**: a small search over cut orders that satisfies the program's adjacencies and stacks wet rooms.
5. **Rebase `Roof` on `FootprintRoof`** for rectangles, closing the old builder's gaps, and move the villa's hand roof to it.
6. **Port the city storey loops** (`examples/showcase/src/city/storey.rs`) to the grammar.
7. **Polygon rooms in the portal culler** (`crates/ashlar-bevy/src/portals.rs`): test the outline and not the box.
   Built in part, 2026-11-19 (below): containment and portal sides use the outline; portals are not clipped against it.
8. **Better layouts**: fewer merged rooms and fewer bays without a window, and a test that reads how a layout looks.
   "Known gaps" lists what the first pass leaves rough.
   Built in part, 2026-11-19 (below): fewer bays without a window, and fewer slender rooms.

**Second pass, in part: furnishing and dressing, built 2026-11-19** and held by tests
([ADR 0013](docs/adr/0013-glazing-and-houses-you-can-enter.md); "Built and tested" above has what each piece does).
It had no stage of its own: it came out of the owner walking the slice and finding the small houses closed and the windows not see-through.
It completes parts of items 1, 7 and 8 above, and builds a good deal that the list did not name.

What was built of the list:

- Item 1: `ashlar::furnish` and `layout::furnish_rooms`, with wall, corner, centre, on-top and ceiling mounts, clearance boxes,
  keep-outs for door swings, door approaches and corridors between doors, and a pendant in every room.
  The kit furniture is the showcase's `Household` catalogue: the five pieces it had and thirteen new ones.
  The acceptance test is `no_footprint_crosses_a_wall_a_swing_or_a_corridor` over the four sizes of house.
  The street scene is not furnished by it.
- Item 7: the culler's containment and portal sides read the room's outline.
- Item 8: windows slide within their bay and a bay with none gets closed shutters, the core and the cuts are ranked to leave fewer small pieces,
  `seeded_specs_lose_fewer_windows_than_at_head` and `slender_rooms_are_fewer_than_at_head` hold it,
  and `every_bay_has_a_window_or_a_blind` holds the houses to 85 %.
  A test that reads how a layout looks is not built.

What was built beside it: glazing and far panes, `Floorplan` door leaves and window dress, room kinds, a finish palette per room, `HouseDress` and `seeded_house`,
four generated houses and a hand-authored adobe cottage in the slice, room lights and an indoor exposure.

What was cut, and why:

- Refraction, blur and coloured shadows through a pane.
  Blended glazing has none, and the stained-glass transmission path stays for stained glass.
- Chimneys on generated roofs. A hearth or a range stands against a wall with its breast to the ceiling and no flue; a chimney through a merged roof is a roof change of its own.
- Shadows from room lights other than the camera's room.
- Closing curtains and dimming lamps by the hour.
- Room lights in `ashlar-bevy`. They live in the template, as the walker does.
- The design's levers on piece counts (curtains and stools upstairs, one house's shutters), because merging the trim took out more than all of them,
  and they would have taken away part of what the owner asked for.
- Clipping portals against room outlines, and any stair, courtyard or setback work: items 2 to 6 are untouched.

What a further pass would hold:

- Merged far chunks (HLOD), if the worst near chunk's 688 pieces ever costs a frame; the stair's 20 standalone pieces and the mansard's caps and slabs are the next two levers on a house.
- The desktop's shadowed room light at 2.3 ms: a smaller shadow map, shadows only from a room with a window toward the sun, or none.
- The ceiling's dark disc under the pendant (a shade that casts no shadow needs a per-element shadow switch, which a recipe has not got, or a weak second fill light), the pale blue plaster indoors on a desktop, and dark rooms seen from outside by day.
- The stair room's light and its pendant in one place.
- A `Floorplan` ceiling that carries its own proxy when it has no holes, so a game need not add one.
- A look at the rest: a game played in a window, a browser run of the glazed pipeline, a picture of a pane in the storm, and a measured sorting fault.

---

### Stage 4 — Surface-Growing Organics & Sculpted SDF Solids

**Built, 2026-11-18**, and held by tests ([ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md);
"Built and tested" and "Draft" above have what each piece does), with the ivy's look still unjudged.
The acceptance scene is `just preview --scene ivy-keep`: the stone keep with a gargoyle on each of its front and back parapets and ivy grown over it.
The stage's title said `ashlar-organic` 2.0, which was wrong twice.
The crate is 0.1.0, and half the stage could not live in it: `ashlar-organic` links no kernel, so sculpted solids are described in `ashlar` and meshed in `ashlar-manifold`.

The criteria are met as the roadmap worded them, and what each means in the tests is narrower than the words.
Sculpted solids are closed two-manifold solids that take part in booleans, as solid and as cutter, in merge groups and in the ladder.
Ivy conforms to the stone keep, the timber cottage, the villa and the stone bridge:
no stem vertex within 4 mm of the host, no leaf vertex within 1.9 cm, and nothing in a portal's or a room's keep-out, measured by rays.
"Without z-fighting" is that gap and not a pixel: no test reads a frame.

What was built:

- `Shape::Sdf` and `ashlar::sdf::Sdf`, meshed by the kernel's level set, coarsened by the ladder, validated by path.
- `ashlar_organic::ivy`: `IvySpec`, `IvyHost`, `KeepOut`, `grow_ivy`, and `grow_stems` with the node types.
- `OccluderBvh::closest_hit_normal`, which the walker steers by.
- The showcase's gargoyle, a carved keep with two of them fused into the parapet, the keep's ivy and a darker evergreen leaf, and the `ivy-keep` scene.

What was cut, and why:

- Roots, moss cushions and barnacles. Ivy alone meets the criteria, moss already ships as strands, and the other two are a generator each with a look to find.
- A pure-Rust isosurface mesher for solids. The rock mesher's levels can pinch after `meshopt` into edges four triangles share, which the kernel refuses,
  and unsimplified marching tetrahedra make several times the triangles. The kernel's level set is manifold by construction and already linked where buildings are meshed.
- Named presets for sea caves, statues and gnarled roots. The vocabulary can author them; only the gargoyle is authored.
- The rocks. The cheap fix for their four-triangle edges is the kernel, which `ashlar-organic` may not link, and the crag's softness is a triangle budget.
  The known gaps about the crag and the scree stand as written.
- A web demo scene and a content-step file for the carved keep, which would move `tools/web-probe/budgets.ron`.
- A lobed ivy leaf. The ivy wears the broadleaf sprig, recoloured.
- A kernel-unioned tail block and a mouth round the gargoyle's spout. Both left slivers or a non-manifold edge at a 3 cm lattice.

Where the build departed from the plan, and why:

- A sculpt costs `5.3 * area / edge²` triangles, not the `1.15` the plan assumed, so the gargoyle is meshed at 0.028 m and not 0.018 m.
- The plan's union bounds, its displacement bounds and its ellipsoid were too tight.
  Review found the ellipsoid letting a blend of thin sheets go negative a metre past its box, and it was fixed with a test.
- The level set left zero-area triangles at some edges, which a solid meshed alone refuses, so every sculpt is simplified at zero tolerance.
- Review found the ivy failing its own criterion: the walker sank stems into the host at every inner corner, in the stone keep and the cottage, the villa and the bridge.
  It was repaired, and each repair has a test in the crate.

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

---

### Stage 5 — Flagship Vertical Slice (`examples/integration-game`) & CI Budgets

**Built, 2026-11-18**, and held by tests ([ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md);
"Built and tested" above has what each piece does), except one run in a browser, which has not been done.
The acceptance scene is `just slice`: a streamed settlement of fifteen chunks
that a first-person walker crosses from the spawn, over the bridge and through the keep's gate,
with doors that open, a day and a storm, and the ground under everything that stands on it.

What was built:

- A far ring in `ashlar-bevy` (`WorldFarRing`, `AshlarSpawnBeyond`), and chunks that are hidden until their terrain has spawned.
- `PropCollider::height_at` and `normal_at` in `ashlar`.
- The template as a streamed settlement: `integration-content` cooks it (`cook`, `settlement::spec`),
  and `integration-game` streams it, walks it and draws its day and storm.
  The walker is a kinematic capsule in the template, with a loading screen, a HUD, nine headless stills and a browser build.
- A chunk-spawn gate: `slice-stats` counts the roots, pieces, joints, materials and bytes of the worst near and far chunk,
  `budgets check --chunks` holds them in CI, and `just spikes` holds the frame spikes of a walk locally.
- `tools/web-probe/tests/slice_walk.rs`, the walker over the cooked settlement, in the Web workflow,
  and `cargo check --target wasm32-unknown-unknown -p integration-game` in it and in the sprint gate.

What was cut, and why:

- A physics engine.
  `avian3d` 0.7.0 builds against Bevy 0.19, but ships no character controller, so a capsule would still be written on top of it,
  and it would put a second physics tree into `cargo test --workspace`.
  Every game with an engine builds its own colliders from `AshlarColliders`, so the walker stays in the template.
- Merged far chunks (HLOD).
  The far ring respawns the files a near chunk reads, and the far keep is 80 pieces against 192 near.
- Distant impostors for buildings.
  An impostor is a level of a prop, and a building cannot carry one;
  the settlement's two tree species end in impostors, which is where the plan's "distant octahedral impostors" ended up.
  They cover the upper hemisphere only.
- Breaking things, falling rain, swimming, jumping and a phone tier in the slice.
  The crates and the wall stay breakable, the storm is the sky and the surfaces, a walker wades, and `--handheld` still sets `SurfaceQuality::HANDHELD`.
- Frame times in CI.
  A hosted runner has no GPU and shared cores vary by more than the regressions worth catching,
  so CI counts the work of a chunk spawn and a workstation measures the milliseconds.
- A browser run in the gate.
  `wasm32` compilation and `just webgpu` stand in for it there, and `just browser-check` runs the browser builds headless by hand.

What a second pass would hold:

- One run in a browser, recorded with the browser, the adapter and the console, and the decision on the 54 MB module.
- Merged far chunks, or a per-frame piece budget in `spawn_buildings`, if a measured spike ever asks for either.
  The worst hitch of the walk was 5.2 ms natively, so neither is needed now.
- A `--storm-at` option on the walk, so the sixteen weather steps and the sky's re-bake are measured, and native ceilings from more than one machine.
- A walker that jumps, swims, stands under the rim of its feet and climbs a stair a tread at a time,
  and a rain material.
- A physics engine's joints run against `AshlarJoint::physics()`, which is still unrun.

**The look pass, built 2026-11-19** and held by tests ([ADR 0014](docs/adr/0014-a-look-you-can-step-through.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner walked the slice after the houses and found it sterile, "like a fake doctor's office", indoors most of all, and asked for something fuzzier.
We took that as a mood: hazy air, muted earthy colour, dim rooms with pools of warm lamplight.

What was built:

- The cause, found in the code and not in a missing effect: the sky gate shut Bevy's ambient and its occlusion out of every room, and a fill light of blue sky lit every wall that faced away from the sun.
  The slice spawns no fill light, and `AshlarInteriorLight` puts a soft bounce back where the sky is shut out.
- Three looks, `plain`, `soft` and `heavy`, that `F4` steps through, with `--look`, `--looks` and `--shots`, and `just slice-looks` (now `just slice-tour looks`) for the whole tour in each with the three side by side.
- `AshlarFilm`, the far glow and the virtual room's light that follow the hour, the damp measured from each room's floor, and two accessors on `AshlarAtmosphere`.
- Room lights from the cooked ids, shaped by the look, and kept in their rooms by rules.
- The eight faults the stills showed: the ceiling disc, rooms near black from outside by day, pale blue plaster, light through partitions in part, halls that were strips,
  a far pane that glowed by day, a stair light off its pendant, a storm with hard shadows, and boards that fought the grass at the stair's foot.
- A palette that is warmer and darker, clutter on the household's pieces, a shade slot, earthenware and seven ivy roots on the keep.

What was cut, and why:

- PCSS, which is experimental and noisy without TAA, and TAA, which fights blended panes and the sway shader's motion vectors.
- Volumetric fog and light shafts (1.5 to 3 ms on a desktop and WebGPU in a browser), contact shadows (a ray march per light), light cookies and area lights (bindings over the web budget), decals and auto exposure.
- The gargoyle's sculpt, which is art direction on the signed distance field and not the look.
- A cap on a pendant's range to its nearest partition, which cannot be built: a bulb hangs 2.15 m over its floor and 1.2 to 1.8 m from the next room.
- New wall-mounted catalogue items, and moving the rug off the hub.

What a second pass would hold:

- The owner's verdict on `soft`: the grade, the bounce, the haze and the night exposure are numbers tuned by eye, and `heavy` is a guess at "further".
- The leak that is left: a shadow for every seen room on a desktop, and a way to keep an unshadowed pendant upstairs off the walls below.
- A per-still clock, so a capture repeats its grain and its flicker.
- A browser run of the lookup-table tonemappers, the film pass and the lights, a `just spikes` walk with the indoor light moving, and the module's growth against the commit before.
- A bounce that takes each room's own colour, and a sky through the window and not a cone.
- Gating the damp base behind the resource, or a still of the keep's upper room and a web-demo interior before and after.
- The walks over the new plans: the reviewer ran the three house walks in `slice_walk.rs` against a cook whose freshness was not checked, and the rest of `slice_walk`, `slice_jump` and the two ignored content tests (`each_house_costs_what_the_design_allows`, the settlement cook) have not run on them.
- The gargoyle.

**The WebGPU pass, built 2026-11-19** and held by tests ([ADR 0015](docs/adr/0015-the-browser-is-webgpu.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner asked to cut WebGL2 completely, for feature parity and a simpler setup, so that volumetric light, compute particles and camera effects have one path to land on.

What was built:

- One render path. `Profile`, `--webgl2-profile`, `Bands::Auto` and the GL branches are gone, and the browser draws the desktop frame.
- `ashlar_bevy::browser`: the floor's limits and features, `held_to_browser`, and a CPU filter for the sky on a device that cannot run Bevy's compute pass.
- A page check that refuses a browser below the floor before the module runs, a limits test on wgpu's noop device that holds each tier to exactly what it asks, and `just webgpu` with a gate against the old name.
- `just browser-check` and a smoke test on WebGPU, with recorded consoles for a healthy run, a validation error and a refusal.
- The review's four major findings, fixed: a missing feature let a browser through to a quit, nothing held the environment-map filter, the handheld tier had no image-based light, and a mixed `R16Float` and `R16Unorm` height stack lost a layer.

What was cut, and why:

- A WebGL2 fallback, which is keeping the subset.
- Holding the browser to WebGPU's guaranteed 16 and 4, which means no SSAO and no generated environment map in a browser.
- Making bloom conditional on the feature, which would let one tier draw differently on different adapters.
- Dropping the module preload, a size pass on the module, and a browser step in the gate, which needs both Trunk builds and the GPU.

What a second pass would hold:

- The demo half: `just site`, the SwiftShader smoke line, `just browser-check`'s two demo scenes and `just budgets-propose --wasm`, which tightens `budgets.ron`.
- A smoke test that can tell a drawn frame from a black one.
- Frame times for the full tier and the handheld tier, and the CPU filter's time, in a real browser and on a phone.
- Who sees the refusal: what Safari, Firefox and Android GPUs report.
- A narrower grep gate, a normal vertex attribute or no normal prepass on cooked meshes, and the installed plugin skills.

**The air pass, built 2026-11-19** and held by tests ([ADR 0016](docs/adr/0016-air.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner asked for "particle effects (fire, smoke) as well as those kind of floaty dust particles that add nice cinematic feeling",
said "we really should support volumetric light" and "I'd also really want computational particles", and had seen "some flickering light particles" in sunlit rooms in Chrome.

What was built:

- The flicker found first: shadow-map texels popping as the sun turns, which Bevy's filter made into round blobs. A flicker check, and a first cascade to 6 m chosen by it, halved it.
  The review found the check blind in `soft` and failing at random; it now counts in `plain`, with a ceiling a shot, and reports a whole-frame step.
  It also fixed a leaning plume culled by a sphere at its stack, an eviction order that followed hash order, `--handheld` keeping the haze, and the plugin taking a game's own `VolumetricLight` off its key light.
- `AshlarClock`, `AshlarHaze` on Bevy's volumetric pass, and our own particles: one compute pass, no readback, a CPU mirror the GPU is tested against, lit and soft in the transparent phase.
- The slice's fires, candles, smoke and dust from its cooked placements, haze by look, hour, storm and indoors, the shadowed pendants scattering by night, the showcase fireplaces lit, and six stills.
- A chimney stack over each fire of the four generated houses, the keep's chimney top as a landmark, and the web demo's cottage smoking on both tiers.
- The limits test over Bevy's volumetric pipeline and the particle pipelines on both floors, `just slice-air`, `just slice-flicker`, `just air-cost` (now `just slice-tour air` and `just slice-cost air`), and the air's GPU cases in `just draw`.

What was cut, and why:

- A froxel pass of our own, density textures and fog volumes per room: Bevy's pass draws now and fits the floor.
- A particle crate: none is vendored and the machine has no network; adding one is the owner's call.
- Haze from unshadowed lights, which would carry a lamp through its wall; a fire glows by its flames and bloom.
- Rain, collision, particle shadows and lights, ribbons, textured sprites, per-particle sorting and order-independent transparency.
- A flue through the houses' upper storeys, which is a change to the layout solver with its own tests.
- The haze's jitter, which flickers until a temporal filter resolves it.

What a second pass would hold:

- The owner's eye on the beam, the dust, a hearth by night and the village's smoke in a storm, in a window and in Chrome, and the frame rate in a browser.
- The flicker under 250: a finer shadow anchor, the gap the sun leaks through into the shade, and the source of the day bloom's whole-frame step in `soft`.
- A GPU time for the haze and the simulation, on a GPU weaker than an RTX 4090 and in a browser, and the particle dispatches moved into the render graph so their span reaches `DiagnosticsStore`.
- With a temporal filter: the haze's jitter on and its steps halved, `ShadowFilteringMethod::Temporal`, and particles with a velocity and a depth of their own.
- Dust that glitters in a beam rather than specks lit by a pendant, and a stone house whose stacks stand nearer its ridge.

**The things pass, built 2026-11-20** and held by tests ([ADR 0017](docs/adr/0017-things.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner asked for "books, cutlery, chests, beds, cloths etc. - I want procedural libraries of these with high quality to make the world feel populated",
with performance and "placement control from the game side", said "our props currently do not have the fidelity we need",
and that whether a thing can be taken is the game's to decide and not the library's.

What was built:

- `Shape::Grid` and `Geometry::rounded_box` in `ashlar`, the cloth solver and the cushion shell in `ashlar-cloth`, and the solver's cost measured first: 0.35 to 0.42 s for a blanket in release.
- `ashlar-things`: families, kits, classes, path ids, arrangements, rules, surface and hand placements, overrides, the keep-out check and the three dispositions.
- Version 5 of the cooked file, `FORMAT` 13 and `Content::write_things`; loose things in `ashlar-bevy`, with the batching measured on the GPU.
- Eleven library graphs for cloth, leather, paper, oak, polymer, metal and status lights.
- Eighteen reference families in two styles, the household catalogue on them, two gallery scenes and `--things`.
- The slice's houses dressed, taking and reading in the play layer, a hinged chest at a bed's foot, three new stills, and the budgets moved with reasons.

What was cut, and why:

- The cottage's and the keep's furniture on the families: it broke four triangle budgets, and raising them is a decision of its own.
- The hab pod on `scifi:bunk`: cut for time.
- Rugs, curtains, tablecloths and throws through the solver: the floorplan's curtains and the catalogue's rug would change shape and footprint.
- Strand nap on wool and rugs, lettering on covers, impostors for things, physics between things and a save format.

What a second pass would hold:

- The owner's eye on the gallery and the three new stills, and the checklist's short items: blankets that fall in folds, a tucked sheet, a slept-in heap, books with a joint and a headband, tableware glaze at its own scale, now built and not looked at.
- Wardrobes, chairs, stools, lamps, food, tools, sacks, barrels and crates on families, and rugs, curtains and tablecloths through the solver.
- The cottage, the keep and the hab pod on the families, with their budgets moved on purpose; household chests that open; a sci-fi slice.
- A per-key bake resolution in `Content`, things placed on floors by rule with the walk test extended to them, and a save over `Taken` and the rest.
- The stone house under its 2.2 MB cap or the cap moved on purpose, a `--time` run of the same binary with and without the dressing, thing files loaded lazily for far roots, and the three fidelity fixes of the review (the earthenware's glaze, the furniture oak, the rounder shelf book) looked at in a render.

**The lens pass, built 2026-11-21** and held by tests ([ADR 0018](docs/adr/0018-a-lens.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner asked for depth of field, soft shadows and lens effects, had said of the slice's look "sterile ... I want it a bit... fuzzier",
and had seen "flickering light particles ... in sunlight beams" in Chrome.

What was built:

- The seam found first: three blobs on the far wall of the sunlit room were 75 % of `beam`'s flicker and 55 % of `sun-patch`'s, a line of shadow-map texels along the top of the window wall. Cooked pieces cast with both faces, and the blobs went.
- `AshlarLens`: Bevy's TAA with the temporal shadow filter, true motion vectors for cooked pieces, strands and the sky, particles drawn after the resolve, and the haze's dither moving with its steps halved. The prepass bug it found, a world position written under a shader def Bevy never sets, is fixed.
- Soft shadows by four patches of Bevy's shadow shaders: a sun penumbra in metres that is the same across cascades, and Bevy's own spot PCSS working without its feature's two samplers.
- Depth of field sized as a share of the frame and focused on the crosshair's ray, with the play layer's hold; the film after the tonemapper with a fringe; `AshlarMetering`; the lamp rule over every seen room.
- The template's `LensLook` per look, `--lens`, the moving flicker check with shade boxes, `just slice-lens`, `lens-ghost`, `lens-repeat` and `lens-cost` (now `just slice-tour lens` and `just slice-cost lens`), the capture's rewind, and the lens's GPU cases in `just draw`.

What was cut, and why:

- Metering from every look: no reference met the targets, and it corrected a window and a doorway the wrong way.
- Bokeh, motion blur, lens dirt, star glints, halation, Bevy's effect stack and sharpening: not asked for, or each a pass or a texture that reads as a filter.
- Bevy's `experimental_pbr_pcss`, PCSS on point lights, particles with motion vectors, a temporal filter on the handheld tier, anything for the web demo, and upscaling.
- The retune of the grain and vignette after the move: measured, they draw as before.

What a second pass would hold:

- The owner's eye natively on `soft` and `heavy`, the refocus from a book to the street, and in Chrome on the motes in the beam, the frame rate and any flicker left.
- Metering that reads the scripted exposure and not only the frame, or none.
- A second focus distance for the thing in hand, and the owner's eye on the fringe and on `heavy` outdoors.
- A strafe past a window for pane trails, the sky's prepass held against water and SSAO, a GPU case for a soft spot and for a strand's motion, and the sun's penumbra at its real width.
- The few pixels a frame that still differ between runs under the resolve; the ghost check broken once for a trail and run again; the cost of the second shadow face measured; and the PCSS patch applied only for a light with `AshlarSoftShadow`.
- A finer shadow anchor for the flicker that is left, and frame times in a browser and on a weaker GPU.

**The populate pass, built 2026-11-21** and held by tests ([ADR 0019](docs/adr/0019-populate.md); "Built and tested" above has what each piece does).
It had no stage of its own: the owner asked to "expand on our collection of things and geometry so that we can make our game a believable experience. i.e. feel naturally populated with things, clutter, devices, fences etc... you name it", and to skip phone devices.

What was built:

- The empty settlement found first: stills of the street, the yards, the keep and the rooms showed furniture and nothing else, and the machinery could not stand a thing on a floor, hang one on a wall or fill a basket.
- Floors, walls and contents dressed after the furnisher by household rules, with piles, leans, hangs and fills, a walkable check and overlap checks, and cloth that hangs through one helper.
- Runs and lots: five fence styles that rake or step over graded ground, gates that are hinges, and yards, a common and a street built as structures with no pad after the world.
- Exposure and twins in place of the template's indoor constant, and a lit lantern as a swap of files.
- 66 families, 84 in all, and eight library graphs with 35 definitions; the household catalogue, the timber cottage, the keep, its yard and the hab pod on families.
- The slice's four houses dressed by household, five yards, the common and the streets, the play layer's gate, well, lantern, notice and take rows, street lights, ten more tour shots, and the budgets moved with reasons.
- A review of the finished code, which found five failing tests, a clippy failure, fences a walker passed through, gates that floated on a slope, yard things floating up to 7 cm, and hand-dressed places checked against nothing; all are fixed.

What was cut, and why:

- Chairs, which a stool and a bench stand in for; curtains and tablecloths, which would move the place settings' surfaces every laid-table test reads; the loom, which the spinning wheel stands in for.
- The armour stand, the stook, the kennel, grave markers and shrines, the sci-fi tool cart, antenna and dish, and the portcullis winch: one room each, or nothing in the slice to use them.
- A terminal's text in the slice, since it has no sci-fi place; lettering, animals, bees, physics, a drop action and a save format.
- A new web picker scene, handheld work, a shader bit for the sky, a new crate and a change to the cooked format.

What a second pass would hold:

- The owner's eye on the 84 families, the ten new tour shots, the yards and the night streets, in a window and in Chrome.
- The budgets agreed or moved on purpose: the near chunk's bytes, the room's batches, a yard's bytes and the stone house's 2.2 MB, with `just budgets` and a frame-time run of one binary with and without the dressing, after the merged-detail lever.
- Instanced merged clutter as parts of a file, and a level 1 that keeps the silhouette of the yard families.
- A way from every door to a gate, a shared post at a style change, a leg of the release walk test aimed at a fence, and a flood over a yard.
- A lantern's flame in the air, a test of `light_streets`, the cargo rack and the hydro tray in a pod that has room, and chairs, curtains and tablecloths.
- A second look at the sack, the cloak, the crock's sides, the lettuces and the crust, which were short of the bar at arm's length.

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
