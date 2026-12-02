# ADR 0037: A landscape

Status: accepted, 2026-12-02. Proposed 2026-11-30.
Instanced scatter and water are built, and the template's settlement and station draw both.
The far tier is not built: the first measurement found no place that needs it.
The decision below is as it was proposed, with a note where the build went another way;
the dated sections under "What was measured" say what was built and what it cost.

## Context

The owner said, after the people work was done:
"we should now focus a bit on world geometry/foliage/water",
and asked first how modern engines do it at scale, Nanite and Nanite Foliage among them.

ashlar's outdoors is small.
The largest streamed terrain is 320 m by 192 m with a far ring of 300 m.
A 64 m chunk of the settlement holds at most about 42 scattered plants and rocks,
and each of them is a root entity with its levels as children.
No shipped scene grows grass on the ground.
Water is a ribbon over a carved river, which the roadmap calls "an alpha-blended tint over the bed".

Three things stand in the way of a larger and denser outdoors, and none of them is triangles.

- *Entities.* ADR 0006 measured about half a millisecond per thousand entities on the render thread.
  A plant an entity cannot become ten thousand plants.
- *Draws.* In a browser a batch is a draw call.
  A far chunk of the metropolis is up to 1,310 pieces, because a far chunk is the near chunk's files respawned with fewer pieces.
- *Nothing far is its own thing.* A building cannot carry an impostor, there are no merged far chunks,
  and the roadmap has named that as the next lever since ADR 0009.

We read how the shipped engines do it.
The report is [`docs/design/world-geometry-foliage-water.md`](../design/world-geometry-foliage-water.md).
The research notes it cites were not kept.
What it found, in short:

- Nanite's runtime rasterises small triangles in compute with 64-bit atomics, which browser WebGPU does not have.
  Bevy's meshlet renderer needs the same and runs on Vulkan and Metal only.
- Nanite Foliage is still marked experimental. Two of its ideas need no Nanite:
  a tree as instanced parts, and wind as a small hierarchy of bones.
- Everything else the large worlds rely on is a cook step first.
  Distant cells are prebuilt merged proxies, far terrain is baked, plants are placed from density maps and drawn as instances,
  and water is a periodic wave function plus baked local data.

ashlar is a cook step with a renderer attached, so the fit is good.
What needs deciding is how these arrive without a game that wants none of them paying for them.

## Decision

We add three things, a far tier, instanced scatter and water bodies, and each is built in the same three layers.
We do not build virtualized geometry, and we do not replace the terrain.

### Three layers, and a game stops at any of them

The first layer is a library with no Bevy in it.
It is what a content step calls: a function from a chunk to its far mesh, from a density to points, from a river to its flow.
It has no opinion on how the result is drawn.

The second layer is the runtime in `ashlar-bevy`, each feature behind a cargo feature and a plugin of its own.
`ashlar-bevy`'s default features stay empty, and `AshlarPlugin` adds none of the three.
A game that does not name the feature links no code for it and runs no system for it.

The third layer is content: a stock set of species, placement rules and water profiles,
as the default material library is a stock set of materials.
A game uses it, varies it or ignores it.

So a game may take ashlar's placement and draw the points itself,
or bring its own points to ashlar's instance path,
or take the far tier and no plants at all.
The cooked files are the seam between the layers, and each is readable without the layer that wrote it.

### A far tier of merged chunks

Not built. The settlement's far ring costs about what two runs differ by, so the tier waits for a place that measures a need for it.
What follows is the proposal.

A world's content step may ask for a far tier.
For each chunk it writes one more file, which holds the chunk's terrain and structures at their last level,
joined into one mesh per binding by the kernel-free join `LodPolicy::cell` already uses.
Scattered plants stay out of it, and so does any prop a rule marks as one the game may remove.
A tree a game felled would otherwise stand again at a distance.
The chunk's entry in `manifest.world.ron` names the file.

At run time `WorldFarRing` spawns that file for a far chunk when the manifest names one,
and respawns the near files as it does today when it does not.
A world cooked without the tier behaves exactly as before.

A far chunk is then one piece per material where it was up to 1,310,
and the handoff to the near chunk is the crossfade the far ring already does.

Two things follow the first measurement and are not decided here.

- *An atlas.* Baking the chunk's materials into one atlas would make a far chunk one draw.
  It needs unique texture coordinates for geometry that tiles today, which is work of its own.
  Open: whether a piece per material is already cheap enough, measured on the metropolis and the settlement.
- *An outer tier.* The metropolis's skyline is one structure cooked at its last level and always loaded.
  The same could be a second, coarser tier any world asks for, with its own range.
  Open: whether one tier reaches far enough for the views a game wants.

`spawn_buildings` gains a budget of pieces per frame, which the roadmap already asks for.
It is a resource with a default that changes nothing.

### Scatter that is not an entity a plant

Placement is a pure function in `ashlar-terrain`, beside `sample_scatter`.
A layer has a species, a footprint and a density,
and the density is a rule over what the terrain already answers at a point:
splat weights, slope, height and `water_height`.
Points come from a fixed pattern with a threshold per point, tested against the density.
Raising the density adds points and moves none, and layers that share a threshold range never overlap.
This is the scheme Guerrilla described for Horizon Zero Dawn, run on the CPU at cook time.

The content step writes the points of a chunk to a file of its own:
position, turn, scale and a seed for each, grouped by species and sorted by rank.
A prefix of the list is a thinner stand of the same plants, which is the rule strand layers already follow.

The runtime, behind a `scatter` feature, draws one entity for each species in each tile.
It uploads the tile's instances once and draws the species' cooked mesh that many times,
through a pipeline, a draw command and a vertex stage of ashlar's own.
Bevy's `Material` cannot draw one entity many times, as the second measurement below found,
so the pipeline takes a material's bind group and its fragment code and leaves its vertex stage.

The owner chose this over a plain entity a plant, which is far less work and reaches 100,000 trees natively,
because ground cover is essential and grass cannot be entities.
One runtime then serves trees and grass, and the prop path as it stands serves what a game touches.
Level of detail is chosen per tile by distance: a mesh level, a shorter prefix with wider survivors for small plants,
and past the last mesh level one quad per instance from the species' impostor.
Culling is per tile on the CPU.

A scatter rule chooses, per layer, whether its points are instances or ordinary props.

### Plants a game can touch

An instanced plant has no entity, and some games want to walk into a tree or cut it down.
We keep the drawing and the identity apart.

Every point has an id: its chunk, its layer and its place in the list.
Placement is deterministic, so the id is the same on every run and in every save.

A species carries a collider, a capsule for a trunk, in the scatter file.
The runtime answers which instances are near a point or along a ray, from the tiles alone.
A game makes colliders in its own physics for the tiles near its player and for no others.
Built otherwise: the collider is read from the species' cooked prop, and the queries answer by place and not by tile.
"Trees a game can touch" below has both.

A game hides an instance by its id, and the instance path skips it at every level, the impostor included.
To fell a tree, a game hides the instance and spawns the same species as an ordinary prop where it stood.
From there it is an entity like any other, with the joints and shards a prop may carry.
The set of hidden ids belongs to the game: a save stores it, and a tree grows back when its id leaves it.

Hiding rewrites one tile's instances, which is small and seldom.
A game whose forests are scenery uses none of this.

Ground cover is the same path fed by strand sets:
a set bound to a terrain tile in place of a material's repeat.
It comes after trees and shrubs, because it needs the instance path to exist.

A tree of instanced parts and a finer wind are refinements of the generator and the vertex stage.
They are not needed for density and are left for a later record.

### Water bodies

Built otherwise in three places, and the sections from "Water in the settlement" on say how.
Flow is not a map cooked from the spline alone: a ribbon's normals lean along the flow, and a field a chunk is cooked as `.ashwater`.
Water did leave the surface shader, for a material of its own behind the feature `water`.
Scene reflections march the frame the camera already has and are a count of strides in `WaterSettings`.

A river keeps its ribbon and gains a flow map, cooked from its spline:
direction from the tangent, speed from the slope and the width.
The shader reads the water's detail twice along the flow, half a phase apart, which is Valve's method and costs two more reads.

A lake is a body the terrain carves and fills to a level, as a river is carved today.
`water_height` answers for both.

Waves are one description in Rust, a short sum of travelling waves,
held beside `WaterProfile` and given to the shader as uniforms.
The same description answers the height of the surface at a point and a time on the CPU,
so a game floats or swims a thing with no readback.

Reflections of the scene in the water need a depth and a deferred prepass on the camera.
That is the game's camera and the game's cost, so it is a setting a game turns on,
and water has to read as water without it.

Open: whether water leaves the surface shader for a material of its own.
The surface samples 19 of the browser floor's 24 textures, and a flow map is one more.
The water function in `anti_tiling.wesl` has not been read with this in mind.

### What a game chooses

Density, the far ranges, the atlas's resolution and the wave count are parameters with no hidden defaults,
because a browser game and a desktop game will choose differently.
Each feature gets its row in `tools/web-probe/budgets.ron` before its first file is cooked.

A game's own material, ADR 0035, has to keep working.
The far tier draws through the same provider as any piece.
A painted game takes `FarLevels::LastMeshLevel` in place of impostors today, and scatter honours the same setting.
Open: how an instanced draw is given a game's `Material`. See the first measurement below.

### The order of work

Two measurements come before any design is fixed, and both are cheap.

1. The far ring's share of a frame, in the metropolis and the settlement, from `world-frames`.
   The roadmap makes the far tier conditional on a measured spike, and this is the measurement.
2. One species drawn through an instance buffer, at rising counts, in a browser through the probe.
   It answers what a tile of ten thousand plants costs, and whether the draw can go through Bevy's `Material`.

Then we build in this order, each as the smallest thing that can be seen and measured in the template:
scatter for trees and shrubs with impostors, ground cover, rivers with flow, and lakes with waves.
The far tier with a piece per material was first in this list until the first measurement, below, came back small.
It is built when a place measures a need for it.

## What was measured

### The far ring in the settlement, 2026-11-30

`world-frames --scene integration-settlement --segments near,mid,walk`, twice with the far ring and twice with `--no-far-ring`,
at 1280 by 800 on an RTX 4090, natively.

| View | With the ring | Without it |
| --- | --- | --- |
| Near, median frame | 5.1 to 5.4 ms | 4.7 to 5.1 ms |
| Mid, median frame | 4.8 to 5.1 ms | 4.6 to 4.7 ms |
| Walk, median frame | 5.5 to 6.0 ms | 5.5 to 5.8 ms |
| Walk, 95th percentile | 8.0 to 9.0 ms | 7.4 to 7.7 ms |

The ring adds about a thousand entities on the walk, 3,437 against 2,456.
Two runs of one configuration differ by 0.3 to 0.5 ms, which is as much as the ring costs.

So the settlement does not ask for a far tier.
It has 15 chunks and a ring of 300 m, and says nothing of a longer view or of the metropolis,
whose far chunks are five times heavier and which `world-frames` does not run.
Scatter is built first, and the far tier waits for a place that measures a need for it.

### A hundred thousand trees three ways, 2026-11-30

`scatter-spike` in `tools/web-probe` draws one oak, scaled to a sapling at one plant per 4 m²,
at 1280 by 800 on an RTX 4090, natively, with no shadows. An empty scene is 2.0 ms a frame.
The view is from the edge of the stand, looking across it.

| Plants | An `AshlarBuilding` a plant | A plain entity a plant | An entity a tile of 64 m |
| --- | --- | --- | --- |
| 1,000 | 2.3 ms | 2.0 ms | 2.0 ms |
| 10,000 | 4.6 ms | 2.4 ms | 2.1 ms |
| 100,000 | 35.6 ms | 5.9 ms | 8.2 ms at level 1, 2.6 ms at level 2 |

As ashlar spawns a prop, a plant is seven entities, and 100,000 of them are 700,378 entities,
28 ms of main world and 2.7 GB resident; the cost is paid for plants out of view as well.
A plain entity a plant is 2.3 ms of main world at 100,000, and 4.4 ms with the sun's shadows.
A tile's instances cost the main world 0.06 ms at any count.

The tiles drew every plant at one level, 131 million triangles at level 1, and the GPU was the limit there.
A tile needs a level of detail and a reach of its own before the path is worth having.

The entity cost here is far under the half millisecond a thousand that ADR 0006 measured for the render thread.
A browser has one thread, and none of this was run in one.

An instanced draw cannot go through `impl Material`.
`DrawMaterial` is a fixed tuple ending in `DrawMesh`, which binds one vertex buffer and reads nothing of the entity,
and Bevy's vertex stage finds everything by the instance index.
It can keep a material's bind group, its `specialize` and its fragment code,
under a pipeline, a draw command and a vertex stage of our own for the main pass, the prepass and the shadow pass.
The spike's own shader is not that; it is one texture read and a `dot`.

The spike also found that a tile needs `NoAutomaticBatching` and `NoAutoAabb`,
that a prop level is two pieces in two materials and wants joining by the cook to be one draw,
and that `ashlar-bevy` has no call that gives one level of a cooked file as a mesh and a material.

### A forest through the scatter runtime, 2026-11-30

`scatter-spike --mode world` cooks a valley of nine 64 m chunks with two strata, 10,118 points of oak, birch, shrub and fern,
and draws it through `ScatterPlugin` or, with `--baseline`, as an `AshlarBuilding` a point.
Same machine and size as above, with the sun's shadows and a depth and motion-vector prepass, the wind stopped.

| View | Props | Scatter, 8 m tiles | Scatter, 32 m tiles |
| --- | --- | --- | --- |
| From the edge | 6.5 ms | 8.2 ms | 3.8 ms |
| From above | 6.2 ms | 5.9 ms | 4.0 ms |

Scatter is 1,525 entities against 71,167, and 0.45 ms of main world against 2.7 ms.
The understory's 8 m tiles hold about nine plants each, so a frame is 1,644 draws a pass, and the render world loses what the main world won.
At 32 m it is 240 draws. A tile takes the level of its nearest point, so scatter draws about twice the props' triangles.

The two pictures from the edge differ in about one pixel in a hundred.
A scattered plant wears the `AntiTilingMaterial` a prop wears and is shaded by the same fragment code;
the vertex stage is `scatter.wesl`, which calls the surface shader's own wind.
A draw binds one mesh uniform of the tile's own and writes instance index zero, so the camera needs nothing of the game.

Not built at this point: an impostor past the last mesh level, a crossfade between levels, a game's own material,
queries near a point, a collider in the file, and a tile's previous transform for motion vectors. Nothing was run in a browser.
The impostor and the crossfade are in "Impostors, levels a plant and slopes" below, and the queries and the collider in "Trees a game can touch".

### Grass through the scatter runtime, 2026-11-30

The tile floor's default is 32 m since the table above; `ScatterSettings::min_tile_side` holds it.

Grass is a species like any other: a tuft from `ashlar_organic::generate_grass`, of real blades and no cut-out,
at 160, 48 and 8 triangles a level.
The same valley gets a third stratum on a 0.35 m lattice, a meadow tuft and a tall dry one on turf, off slopes over 40 degrees.
That is 183,592 points, about 20,400 a chunk, and 258 KB of scatter file a chunk.

A ground-cover layer is drawn by `ScatterLayerSettings::ground_cover()`:
no shadows, tiles of 16 m, every tuft within 8 m, a quarter of them at twice the width from 40 m, and none past 75 m.
Thinning and reach are worked out a plant in the vertex stage, from the plant's own distance and its place in rank order,
so the field thins evenly and shows no tile's outline.

Same machine, size and passes as the table above, the wind stopped.

| View | Without grass | With grass |
| --- | --- | --- |
| From the edge | 3.7 ms | 3.8 ms |
| From above | 3.9 ms | 4.2 ms |
| 1.7 m up, across open turf | 3.6 ms | 3.9 ms |
| 0.5 m up, through the grass | 3.6 ms | 3.7 ms |

Across the turf the grass is 8,500 tufts drawn of 12,400 handed to the GPU, 0.84 million triangles in each of two passes, in 24 more draws.

Not built for grass at this point, and built in the next section: a tuft does not tilt with the slope, since a point's 20 bytes hold no normal, and its roots start 5 cm under the surface instead.
The mesh level is still a tile's, so a field changes level along a tile's edge.

### Impostors, levels a plant and slopes, 2026-11-30

This section builds the impostor, the crossfade and the tilt the two before it list as not built.

Past its last mesh level a plant is a quad of its species' impostor, shaded by `ImpostorMaterial`'s own fragment code.
A plant is given to one level in the vertex stage from its own distance and its seed,
and dissolves into the next through the dither props already use, so a level's edge is a band of plants and not a tile.
On a walk of ten seconds through the valley, between two stills 23 cm apart, one tree in 130 changed on average and 91 tufts in 17,102.
A point carries the ground's normal, the file is version 2 at 16 bytes a point, and a layer says how far it follows the slope:
grass and ferns wholly, trees not at all.

Levels a plant cost draws. A tile across a level's edge queues both levels in the main pass, the prepass and each shadow cascade,
so the main pass has 36 to 110 % more scatter draws and a frame is 0.3 to 0.8 ms slower than the day's earlier figures:
4.3 to 4.7 ms with grass, against 6.0 to 6.5 ms for the same valley as props without it.
The shadow pass holds most of the draws and is the lever not yet pulled.

Seen in the stills and not put right: an impostor is paler than the mesh it stands for, as it is on a prop,
and the dither shows as a screen door at 1280 by 800.

### Grass in the settlement, 2026-11-30

The template's settlement has a ground cover stratum and an understory stratum, and the game draws them behind the `scatter` feature.
Fifteen chunks hold 272,699 tufts and 1,857 shrubs, ferns and reeds, in 614 tile entities, with about 5,000 tufts shown at once.
Oaks, birches, boulders and logs stay props, since the walker collides with them and scatter has no colliders.

A stratum needed more than a density to sit in a village.
`ScatterClearing` is a box or a disc where nothing grows, with a margin over which density returns;
a stratum has a pad weight, a density has a road band, and a prop archetype clears the ground round its foot.
With these the grass keeps off roads, the river, pads, the bridge, every yard and the field.

A scatter file is 14.4 bytes a point compressed, 209 to 303 KB a chunk at a lattice of 0.35 m, and 3.95 MB for the place.
With two tuft props and the blade maps the site ships 5.19 MB more.

On the probe's walk the median frame is 6.9 to 7.1 ms with scatter and 5.5 to 5.6 ms without, and its 95th percentile 9.0 to 9.1 ms against 7.7 to 7.9 ms.
The ceiling is 9.7 ms.
In the game's own frame, with prepasses, ambient occlusion and the lens, scatter costs 0.7 to 2.1 ms of about 12.6 ms; other work on the machine moved it that much between batches.
"Without" here is barer than the settlement was before, since the shrubs, ferns and reeds it drew as props are gone too.
Scatter adds about thirteen pipelines. With a warm shader cache the loading screen lifts a third of a second later, and 4.7 s later the first time after a shader changes.

`budgets check` fails on the four scatter quantities of the settlement, which have no ceiling yet: 21,228 points and 302,809 bytes in the worst chunk.
No ceiling that existed is exceeded.

Seen in the stills and not put right: within 4 m the grass is tufts on turf, since a full stand covers about 63 % of the ground,
and a lattice of 0.28 m would cover 79 % for 6.2 MB.
The nearest blades are flat ribbons.
Reeds stand in a row on the dry bank, because a stratum places nothing within 0.75 m of water.
Ferns and shrubs are a lighter green than the grass and the oaks.

Not measured: a browser, the handheld settings, and what a first visit's shader compilation costs.

Some of this was then put right.
A density has a `wade` term, a reach into the water measured from its edge, and reeds are a stratum of their own on a lattice of 0.55 m:
888 of them in beds four to five clumps deep, more than a quarter standing in the water.
The sward's clump is wider, its blades 36 mm and cambered across their width by `GrassSpec::camber`, at the same lattice and triangle count,
and from eye height it reads as one sward.
The fern's albedo was the lighter green; the settlement's library tints fern, shrub and reeds toward the turf.
A tile is one draw a piece in a shadow map, at the coarsest level it casts that frame,
and the walk's 95th percentile is 8.4 to 8.5 ms with scatter against 7.5 ms without.
The settlement's scatter ceilings are 23,351 points and 333,107 bytes a chunk.

Still wrong after it: from straight above single tufts can be picked out and turf shows between them,
a reed clump is one model repeated, and far shrubs are paler than near ones.
The dither stays. Bevy's is a fixed pattern on the pixel grid with no frame term, so the temporal resolve cannot hide it;
the dissolve band is narrower, 0.04 of the boundary's distance.

### Trees a game can touch, 2026-12-01

The settlement's 150 oaks and birches are scatter, and the walker is stopped by them and the play layer fells them.
Four things were built otherwise than the decision above says.

A plant's id is not its chunk, its layer and its place in the list.
`ScatterId` is the hash of its stratum's id and its cell on that stratum's lattice in the world,
since a stratum has one candidate a cell.
A place in a list moves when a density is tuned, and a chunk and a layer's index move when a world is cut or its strata are reordered;
a save that named plants by those would fell the wrong trees after the next cook.

A plant's collider is not in the scatter file. A species' cooked prop already holds its colliders and the runtime already loads it to draw the species,
so `ScatterCollider::of_prop` reads it from there, and no format moved.
The queries answer by place and not by tile: `ScatterField`, in `ashlar::scatter` with no Bevy, answers which plants are near a point,
which a ray hits first and which a swept upright cylinder hits, and `ScatterIndex` asks it with `ScatterHidden` left out.
And the trees are not placed by a density. `BiomeScatterRule::as_stratum` plants a rule's own placements as a stratum,
so the trees stand where they stood; 43 of 150 moved, the furthest by 6.3 cm.
A planted tree stays in its own chunk, and a cell that two chunks share holds one tree, so an id still names one plant.
The rule's scale range has to be in order for it, and a query's reach may be endless: `ScatterField` reads the squares it holds and no others.

One core answers the plants within 2 m in 0.1 to 0.2 µs and a 40 m ray in about 1 µs, among 256 trees or 10,816.
The game keeps the solids within 96 m of the walker in its collision world, and asks again when the walker has moved 8 m or a plant is hidden.
`ScatterIndex::promotion(id, follow_slope)` gives the prop and the transform to stand in a plant's place; the game hides the id and spawns it, and despawning and unhiding puts the plant back.

Trees one or two to a 32 m tile were 93 tiles and up to 220 shadow draws, so the template gives them 64 m tiles.
With that the walk's 95th percentile is 8.4 to 8.9 ms against 8.4 to 8.5 ms with the trees as props, and the walk has about a thousand fewer entities.
`budgets check` passes, with the scatter ceilings at 23,339 points and 332,919 bytes.

Not built: a stump, a collider for a tree that lies, and landing on top of a trunk, which the sweep does not answer.
A tree's shadow can now come from its second mesh level, and trees between levels show the dither a plant at a time.

### Water in the settlement, 2026-12-01

The open question under "Water bodies" has its answer: water stays in the surface shader.
Its ripples, foam and caustics are worked out in the fragment stage and read no texture, and its depth is the camera's prepass.
The layout water draws through holds 18 textures and 13 samplers against the floor's 24 and 16, as it did before.
So there is no `water` feature and no plugin. A game with no river and no lake cooks and draws as before.

Flow is not a map. A water ribbon is level, so its vertex normal leans along the flow by the speed over 8 m/s,
and the shader lights water within 45 degrees of level as level and reads the lean as flow.
`RiverSpline::speed_at` is the base speed times the squeeze of the channel, a quarter of it at the banks, and `with_narrows` narrows a reach.
The detail is read twice, half of 3.2 s apart, with the reset offset by a noise of the place.
A spline falls evenly, so only width changes the speed along it.

`ashlar_terrain::Lake` is a body the terrain carves and fills to a level, with a shelf and a bank, and `water_height` answers for it and for a river.
Strata treat its shore as a river's. The settlement has a pond 22 m across in the east meadow, and no building, road or yard moved.

`ashlar_surface::WaterWaves` is four travelling waves in `WaterProfile::swell`, still by default.
`height` and `normal` answer on the CPU the sum the shader lifts and leans the surface by, and a test holds the two to the same arithmetic.
Wind raises them by its square, so the storm's waves are 1.77 times a dry day's.
A log floats on the pond by `height` and `normal`, in `integration_game::afloat`.

The surface uniform is 80 bytes longer for every surface.
The walk's 95th percentile was 9.1 to 9.4 ms against 8.4 to 8.9 ms the day's earlier batch, under a ceiling of 9.7 ms;
a view with no water in it rose as much, the batches ran hours apart, and a paired run was not made.
The river bank's frame in the game is what it was before flow.

Seen in the stills and not put right: reeds ring the pond almost without a gap, the pond's east bank is a low dyke,
nothing feeds or drains it, the narrows does not read as narrower from the bank, ripples stretch to streaks at a grazing angle,
and the log rides and leans and does not drift.
Nobody has watched the river run or the log bob in a window.

### Water of its own, 2026-12-01

The owner looked at that water and said it "needs work", and asked for water closer to Crimson Desert's: ripples, flow, waterfalls.
The stills were a pale painted surface with stripes. So the answer above was taken back the same day:
water is a material of its own in `ashlar-bevy` behind the feature `water`, with a `WaterPlugin` that `AshlarPlugin` does not add.
A game without it draws water through the surface shader as before.

Two reasons beyond the textures it wanted: Bevy's transmission lobe cannot say a bed absorbed with depth and a scatter colour over it, and it fogs the bed twice.
The material reads the frame behind it bent by the ripples, absorbs by colour with depth, mirrors the sky by Fresnel
and, as `WaterSettings::scene_reflections`, marches a mirrored ray across the screen; the template takes 12 strides on the desktop and none on the handheld tier.
It holds 11 textures and 6 samplers on the slice's camera, of 24 and 16. One detail texture is generated in Rust.

A river's banks wander, its deepest line swings and leaves gravel shelves, and rocks stand in it as props: `RiverSpline::with_banks`, `with_rock`, `with_fall`.
The flow is cooked a chunk as `.ashwater`, potential flow round the rocks with slack water behind them; the settlement's four files are 17,482 bytes.
`with_fall` gives a river a drop. The settlement has a waterfall of 2.4 m with the land raised either side, and a rapid of 0.5 m above the bridge,
with a sheet, a plunge pool's foam and mist from the air's particles. No building, road, bridge or yard moved.
`WaterRings`, a slower walker in the water and a log that drifts are in the game.

Paired in one session, the walk's 95th percentile is 9.4 to 9.7 ms with water and 9.3 to 9.5 ms without, under a ceiling of 9.7 ms,
and the probe's camera draws the plain blended path. In the game's own frame water costs 0.1 to 0.2 ms of 6 to 8 ms.
`budgets check` passes; the settlement's worst terrain chunk is at 2.0 % of headroom.
A wall on the game's camera is 19 textures and 14 samplers, one more than the limits test printed, since its camera lacked the transmission copy.

Seen and not put right: the sheet is a flat ramp between ruled edges with no curved lip, since the terrain is a height field,
and from above it is a white slab with a grey corner showing.
The rapid has no standing waves. Rings and a wake were built and are in no still.
The pond has no inlet or outlet, since the river lies above it, and its reflection still breathes with the swell, half as much as it did.
The plain path's water is pale beside the material's.

### A fall and a rapid, 2026-12-01

The settlement's waterfall was a white ramp between two smooth grey walls, and its rapid a flat sheet of white.
Both came from one fact: a river's fall was a slope of the height field, and the water lay on it.

A fall steeper than one in two and a metre high is now sheer.
The bed under it is a step with a sill above and a pool below, the ribbon stops at the brink,
and a sheet cooked from the fall alone hangs between brink and pool.
It leaves the lip level, falls by the speed of the reach above, and is parted into tongues by stones in the lip.
The flow field takes the water over the brink smooth, churns it white where the sheet lands,
and lets it well gently outward from there.

A sheer fall brings its rock with it.
`RiverSpline::fall_rocks` says where rock belongs, and `generate_world` makes five archetypes from the library's crag,
boulder and talus and places them: 23 rocks at the settlement's fall, those in the spray placed wet.
`with_fall_rock` names the material and `without_fall_rocks` leaves a fall bare.

A rapid is white in tongues with green water between them.
Where the field says the water is white and fast, the renderer stands it in waves:
three trains in the river's own coordinates, raised by up to 11 cm in the vertex stage.

The settlement's pond has a brook in from above the fall and an overflow east to the world's edge.
The river stands above the pond for 120 m south of the fall, so the overflow cannot return to it.
The pond's mirror holds: the brightness of a window of it moves by 0.9 of 255 over three seconds, where it moved by ten.

Rings had never been drawn.
`WaterPlugin` dropped each chunk's `.ashwater` handle once its texture was bound,
the asset was freed, and `water_at` answered `None` everywhere.
The handle is held now, and a ring is a train of fine ripples and not one band.

What it costs, measured in the settlement:

| | With water | `--no-water` |
| --- | ---: | ---: |
| Walk p95 after the near and mid views, three runs, ms | 9.45, 9.57, 9.37 | 9.78, 8.94, 9.40 |
| The same with the brooks in | 8.72, 9.76, 9.49 | |
| Walk p95 alone with the brooks in, eight runs, ms | 8.31 to 8.79, median 8.41 | 8.35 to 8.61, median 8.40 |
| The game's frame at the fall, median ms | 6.89, 7.02 | 6.85, 7.12 |
| At the rapid | 8.95, 9.16 | 8.78, 9.36 |
| At the pond | 5.99, 6.15 | 5.93, 6.19 |

The walk had seemed half a millisecond slower than before water, with water off as well as on.
It was the way we timed it and not the water.
Those runs took the near and the mid views before the walk in one process, and the walk measures higher after them:
alternated four times a side, its p95 is 8.61, 9.31, 9.64 and 9.39 ms after the views and 8.49, 8.52, 8.49 and 8.40 ms alone.
The ceiling of 9.7 ms is checked by `just spikes`, which walks alone, and alone every one of twenty runs is under 8.8 ms.
Eight runs with water and eight without, alternated, have the same median to a hundredth of a millisecond.
Why the walk is slower after the views was not looked into. Without scatter the walk's p95 after the views is 7.3 to 7.5 ms.

The ribbon's triangles now share their corners, which took the fall's chunk from 294,786 bytes to 279,077
and made every river's terrain smaller. With the brooks the settlement's largest chunk is 295,530 of 300,722,
and its roots are 41 of 43. No ceiling moved. The station and the metropolis cook to the same bytes.

What is still short:

- Each tongue of the sheet is close to one white below its top third.
- The rocks are the library's boulders under one texture at one scale.
- Foam in the plunge pool smears toward the eye from head height. We take it for temporal anti-aliasing on blended water; that is unproven.
- A wading walker leaves a row of rings and no V-shaped wake.
- Without the `water` feature the sheet is strands of soft white and the pool is still milk: Bevy's transmission lobe lights the same base colour it tints the bed by.
- Nothing of this was run in a browser or on the handheld tier.

### Motion for the water, a wake and drier rock, 2026-12-01

This section takes up four of those. Each of the list above that is not repeated below is as it was.

The smear was the temporal resolve, and we know it now.
The same still with the resolve off has round clumps of foam; with it on they are streaks down the current.
Bevy's TAA trusts its history most where nothing moves: a pixel whose motion vector is zero keeps 98.5 % of the last frame.
Water is drawn after the opaque scene and wrote no motion vector, so its pixels had the bed's, which is zero under a still camera.
Foam that crosses four pixels a frame was averaged over every place it had been.

`WaterPlugin` now hangs a child under each water piece in `WaterMotionMaterial`.
It draws the same mesh in the prepass, after everything opaque, and writes the motion alone: no depth, no normal, no colour.
The vector is where the pattern at that fragment was a frame ago, by the flow field on level water and by the fall on a sheet.
The flow's detail starts over at a moment that differs from place to place, which draws the pattern closer or wider along the current,
so the vector is the flow corrected by how that moment changes along it; without the correction the sides of the pool still smeared.
The children are hidden while no camera has a motion vector prepass.

One thing is left of it. Under the fall the field wells outward, and the two reads the foam is blended from move at different speeds there.
One vector cannot follow both, so for a few frames in each 1.2 s, as one read hands over to the other, the pool's foam softens.

A wake is laid a stride at a time. `WaterRings::wake(at, velocity, seconds, strength)` starts half a second of it:
a wave leaves each point of the line the thing travels, to both sides, from the moment it passes.
The strides join into a V that bends where the thing turned.
A stride takes a ring's place among the eight; its heading, speed and strength are one number in the place a ring keeps its strength,
so the uniform is the size it was.
The template's walker and its log leave wakes, by how far they did move and not by how fast they meant to.

A steep crest used to mirror the environment's ground, which is not there under a pond, and it bent the view to the far bank.
It mirrors the horizon now, and no ripple bends the view further than a twentieth of the frame.

A tongue of the fall has strands to its foot: thicker pulses of water go down it, the shade deepens as the strands come apart,
and with motion vectors the resolve no longer averages them into one white.

The rock is varied without a root or a material more.
A placement carries a tint and a wear (`PlacedWorldAsset::tint` and `wear`, not written when plain),
and each rock of a fall is given its own by where it stands, darker and greener low by the water.
`RiverSpline::with_fall_stone` names a second material for the loose stone, and the settlement names the river's mossy rock, which it had already.
Most of what made the rocks one grey was that nearly all were placed wet, and a wet rock is a sheen whatever it is of.
Only what stands in the water or the sheet is fully wet now.

The surface shader's water lit a near-white base colour wherever it let the bed through, which is the milk.
The two are kept apart: where the base is pale all of the light comes through and none is left to light it,
and how much comes through goes by the depth alone and no longer by the profile's `refraction`.

What it measured:

| | |
| --- | --- |
| Walk p95 alone, three runs, ms | 8.45, 8.53, 8.39 |
| The same with `--no-water` | 8.61, 8.63, 8.57 |
| Load, seconds, and frames to settle | 2.3 to 2.4, 175 to 193 |
| Settlement's largest terrain chunk, roots, materials | 295,530 of 300,722, 41 of 43, 84 of 85, all as before |
| Browser floor, `webgpu_limits` with the motion shader's stages written as WGSL | 8 of 8 |

These are with the graphics driver's shader cache working.
The first runs of this work read 9.25 to 9.6 ms and loaded in 10 to 17 s, with water and without, and nothing in the code was the cause:
NVIDIA's shader cache on the machine had reached its 1 GiB cap, so a binary with a changed shader compiled every pipeline again on every run,
and a run that has just compiled its pipelines also draws its frames slower.
Given an empty cache of its own (`__GL_SHADER_DISK_CACHE_PATH`), the same binary loads in 2.4 s from its second run and walks as above.
The earlier figure of 8.3 to 8.8 ms was also of the settlement before its brooks; with them and without them the walk is the same, 8.5 to 8.6 ms.
The station and the metropolis cook to the same bytes.

What is still short:

- The pool's foam softens for a few frames each time one read of the flow hands over to the other, under the fall.
- The wake is two crests to an arm and fades in about three metres; from above it is faint. A wader has no splash and no foam worth the name.
- The rocks are still one family of cracks at one scale: the cliff's rock and the mossy rock are both the library's, and close up they differ less than their names.
- The surface shader's pool is no longer milk and is not a green-brown river either: dark teal water with pale patches where the bed or the sky shows, and a soft white sheet.
- Whether writing a moving surface's vector blurs the bed seen through a clear brook was not looked at.
- Bevy warns once that the motion pipeline's mesh has no vertex normals for the normal prepass. It writes no normal.
- Nothing of this was run in a browser or on the handheld tier.

### Rocks seated by their own mesh, reeds rooted, 2026-12-02

The two stones in the fall's lip floated: their lowest points were 0.26 and 0.34 m above the sill, with up to 0.8 m of air under them.
A lip stone was scaled to reach the sill and the scale was capped, and a slab 0.8 m high did not reach.
The river's stones were in the bed but seated by the bed alone, which is up to a metre under the surface, so the water ran under their rims.

A rock is now measured by its own mesh.
`falls::hang` takes the lowest face over each cell of a placed prop's footprint and says how far it stands over a surface.
A fall's loose rock is lowered until its underside is in what it lies on, out to six tenths of its footprint.
A stone that stands in water, in the lip or in the river, is raised or lowered until the water closes round it out to 85 %.
`WorldPropArchetype::settled()` asks for it on a hero placement, and the settlement's river stone does.
A test holds that none of the 67 rocks in or by the river hangs.

The reeds' blades slid at the foot.
A reed's blades were built as a tree's leaf cards are, and a card's wind weight starts at 0.58: right for a leaf on a bough, wrong for a blade in the ground.
The stalks beside them had none at the ground, so the cattails stood while the leaves round them shuffled.
A blade's weight now goes by its height as a stalk's does.
Over a three second film the brightness at the clumps' feet varies by 2.9 of 255 in the default wind where it varied by 6.3, and by 2.6 where it varied by 4.4 in the storm.

The walk's p95 is 8.49, 8.52 and 8.42 ms. No ceiling moved, and the station and the metropolis cook to the same bytes.

What is still short:

- The lip's stones stand lower than they did, a hand or two out of the water. The slab they are made from is too flat to do better seated.
- Two of the fall's blocks are wholly under the pool and one scree heap wholly under the ground. They were before, and nothing sees them.
- A rock has no waterline of its own: no wet band above the water and no darkening below.
- The reeds were not filmed in calm, since the template has no calm. Their heads do not lag their stems, and the sway was not compared with the grass's and the trees'.

### One gust for reeds, grass, trees and water, 2026-12-02

The reeds still looked wrong in the wind after their feet were rooted, and a picture of one pixel row of a film stacked in time showed why.
Every clump drew a clean sine at 0.85 Hz, the same size all through, each in a phase of its own: a bank of metronomes.
The gust front was in the shader and was a fifth of the motion. The heads moved exactly as the leaves did.
The grass beside the reeds and the trees behind them hardly moved, and the storm was the same sine faster.

`ashlar_vertex_wind` is rewritten, and it is the one function trees, shrubs, grass, reeds and ivy sway by.
A plant now leans down the wind by how hard the wind blows over it, and swings about that lean by a third as much, at a pace and a stiffness of its own.
How hard it blows is `ashlar_gust`: two waves that travel down the wind at about 2.4 m/s in the default wind, 10 and 17 m long, their fronts bowed across it.
A vertex higher on the plant answers up to a seventh of a second later, which is a blade's follow-through.
A vertex keeps its distance from the plant's foot, so what it moves along the ground it gives up in height and a blade bends without stretching.
A banner reads the same gust, and so do the water's ripples: `water_gust` in the water's shader is the same lines, held to them by a test, and raises the ripples under a gust and lets them lie in a lull.

Two settings of a scatter layer follow from it.
`ScatterLayerSettings::heavy_wood` makes a layer's wood answer a third of a second late, slower, less far and without flutter; the template's reeds have it, so a cattail's head nods after its leaves.
It is a layer's choice and not the rule, because a tree's twig that moved apart from its leaves would leave them in the air.
`ScatterLayerSettings::sway` is how far a layer goes for its wind. A vertex of weight one moves the same 17 cm on a twig and on two metres of reed, so the reeds have 1.7.
The settlement's sward sways at 0.42 where it had 0.30 and its seed heads at 0.60 where they had 0.45, since they stood still beside the reeds; only those two props cook to other bytes.
The game has `--wind S` for a share of the weather's wind, and `--wind 0.15` is the calm the films were missing.

The two stones in the fall's lip are seated a second time: after the water closes round one it goes down by up to 18 cm until the middle of its underside is in the sill's bed,
and a slab that is then all but drowned is grown by eighths, to half as large again at most, until 24 cm of it stands out.
They are chunkier and their faces reach down the cliff's.

The water draws a waterline. Against what stands steeply out of it, a thin line of broken water in the first few centimetres of depth, brighter the faster the water passes;
and under it the bed in the first 12 cm comes through at two thirds, as wet rock in the water's shade.
It reads the depth it had and no texture more: `webgpu_limits` is 8 of 8.

The walk's p95 is 8.67, 8.38 and 8.45 ms against a ceiling of 9.7. No ceiling moved: roots 41 of 43, materials 84 of 85, the largest terrain chunk 295,530 of 300,722 bytes.
The station and the metropolis cook to the same bytes.

What is still short:

- The sway was judged from the stacked rows and from frames, not by eye from the films.
- The storm is quiet for a storm: a reed's tip goes about 30 cm, 9 degrees. The storm's wind is 0.25 against 0.168, and raising it raises the water's swell with it.
- The grass moves more than it did and still little: a 22 cm blade goes 5 cm at most.
- Whether a head lags its leaves by the third of a second was not measured, only set.
- Reeds cast no shadow, since their layer has shadows off, and the water mirrors the sky and the frame's far bank and not the reeds at its own edge.
- The right-hand lip stone still shows a dark hollow under its nose from the pool.
- No wet band on the rock above the water. The water's shader draws only where the water is; the band belongs in the surface shader, by the height the placement's tag already carries for a gradient.
- The waterline's bright line is faint in the brook, which is slow, and a reed's blade foot still gets a fleck of it.
- Nothing of this was run in a browser or on the handheld tier.

## What we did not choose

- *Bevy's meshlet renderer, or a renderer like it of our own.* It cannot run in a browser, and triangles are not what binds.
- *A cluster hierarchy in the cook, selected on the CPU.* Our levels are the recipe simplified, and nothing measured asks for more.
  Its output does not depend on the runtime, so leaving it costs nothing later.
- *More entities and a higher cap.* The per-entity cost is reached long before a forest is.
- *Blades of grass generated in compute.* Possible on the full tier and not on the handheld one's terms.
  It would be a faster way to fill the same instance buffer, so it can come after, if the probe asks.
- *A terrain of clipmaps or a quadtree.* It replaces working code, and no place is larger than a few hundred metres.
- *A virtual texture for terrain.* It answers a memory problem that 512 texel tiling maps do not have.
- *An ocean from a Fourier transform.* No place has a sea. The wave description is the seam where one would go.
- *Planar reflections.* A river slopes, and a plane cannot.
- *A far manifest of its own.* ADR 0009 rejected it, and a field on the chunk's entry is enough.

## What it costs

- A merged chunk shares nothing with its neighbour.
  ADR 0006 measured 3.5 times the cooked bytes for a fifth of the pieces, and the site is at 816 MB of 1 GB.
- The far tier is a second kind of chunk file with seams of its own, against the near chunk and against its neighbours.
- The instance path is a second way to draw a cooked mesh.
  Wind, wetness, shadows, the prepass and motion vectors each have to be written for it and kept working.
- It copies what Bevy keeps private in its material pipeline, so a Bevy release can break it.
- An instanced plant has no entity. A game reaches it by id through the scatter queries, and not through the ECS.
- Scatter and far files lengthen the content step, which is 2 to 3 minutes cold for the metropolis already.
- Two more cargo features in `ashlar-bevy`, `scatter` and `water`, are more combinations the gate has to build. The far tier would be a third.

## What this does not do

- Kilometres of view. A far tier takes the ring past 300 m; a terrain that reaches the horizon is another record.
- Canopies that keep their leaves at a distance. Far trees are impostors.
- Plants that bend round a walker. Felling and burning are the game's, on the prop it spawns.
- A sea, or breaking waves on a shore. A waterfall and rings and wakes were left out of the proposal and built all the same.
- A far tier. It is decided above and not built.
- Erosion, or terrain from an imported height map.
- A tree of instanced parts, or wind by a hierarchy of weights.

## Open questions

- Is a piece per material cheap enough for a far chunk, or is the atlas needed?
- What does the instance path cost in a browser? Nothing of it was run in one.
- A game's material keeps its fragment code on the instance path and loses a vertex stage of its own. Is that enough for ADR 0035's games?
- Can one motion vector serve the two reads of a flow-mapped surface where the flow changes fast, or does the pool under a fall need a pattern that is read once?
- Does the water's motion vector blur the bed seen through clear, running water?
- What would make the surface shader's water a river's colour? It has lost its milk and not found its green.
- Why does the walk's p95 measure up to a millisecond higher after the near and mid views than alone?
- Should the timing recipes carry a shader cache of their own? A full driver cache reads as a millisecond and eight seconds of regression.
- How does a scatter file stay small? The settlement's is 3.95 MB for fifteen chunks of grass; a larger world has not been sized.
- Does the handheld tier draw scatter at a lower density, or to a shorter range, or both? The template does both and neither was measured.
- How dense is the near field? Closing the turf between tufts costs download.
- Where do the settlement's scatter ceilings sit, and does the walk's 9.7 ms stay?

## Consequences

What landed, by crate:

- `ashlar-terrain`: `ScatterStratum`, `ScatterLayer`, `ScatterDensity` and `ScatterClearing` with the thresholded placement in `place_scatter`;
  `Lake`; a river's banks, narrows, rocks and falls on `RiverSpline`; `water_flow` and `water_field`.
- `ashlar-surface`: `WaterWaves` in `WaterProfile::swell`, with `height` and `normal` on the CPU.
- `ashlar`: `ashlar::scatter`, the `.scatter` file and `ScatterField`'s queries with no Bevy; `ashlar::water::WaterField`, the `.ashwater` file;
  `scatter_asset`, `scatter_species` and `water_asset` in the manifest, none written for a world that has none.
- `ashlar-organic`: `generate_grass` and `GrassSpec`.
- `ashlar-world`: strata on `WorldSpec`, `BiomeScatterRule::as_stratum`, a fall's rocks placed and seated, `WorldPropArchetype::settled`.
- `ashlar-content`: `write_world` writes a chunk's scatter file and its water field.
- `ashlar-bevy`: features `scatter` and `water`, with `ScatterPlugin` and `WaterPlugin`, neither added by `AshlarPlugin`;
  `ashlar_vertex_wind` rewritten for every plant.
- `tools/web-probe`: scatter points and bytes a chunk in `budgets.ron`, and the settlement's walk draws its scatter and its water.
- The template's settlement is where each is first seen, and the station's arboretum (ADR 0020) is the second place.
- Two cooked formats are added, `.scatter` and `.ashwater`. None changes.

Not built: the far tier on `WorldSpec`, a far file on a chunk's manifest entry read by `WorldFarRing`, and a budget of pieces a frame on `spawn_buildings`.
`consumers/painterly`, the game outside the workspace from ADR 0035, names neither feature and must still build.
