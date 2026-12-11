# Terrain, worlds and culling

This page covers what stands around a building:
rocks and trees from `ashlar-organic`, terrain chunks from `ashlar-terrain`,
worlds of many chunks from `ashlar-world`, and the two runtime systems that keep a big scene cheap to draw,
portal culling and `AshlarLevelHold`.
It assumes the split from [Shipping to a game](integration.md): a content step that writes files, and a game that loads them.

All of this is newer than the building path and less proven.
Streaming a world is held by unit tests and headless tests,
and the integration template streams one: a settlement of fifteen chunks that a walker crosses.
The web demo streams none.
[The roadmap](../roadmap.md) lists what is known to be missing.

## A rock, a tree, a chunk of ground

Each generator is a pure function from a spec to an `ashlar::prop::Prop`,
so the content step writes its output exactly as it writes any [prop](props.md):

```rust
use ashlar_organic::{RockSpec, TreeSpec, generate_rock, generate_tree};
use ashlar_terrain::{BuildingPad, TerrainSpec, generate_terrain};

let boulder = generate_rock(&RockSpec::boulder("env:boulder", 42))?;
let oak = generate_tree(&TreeSpec::broadleaf("env:oak", 7))?;
let ground = generate_terrain(
    &TerrainSpec::alpine("terrain:home", 3)
        .with_pad(BuildingPad::new([0.0, 0.0], [7.0, 6.0], 2.5, 5.0)),
)?;

content.write_prop("props/boulder.ashlar", &boulder)?;
content.write_prop("props/oak.ashlar", &oak)?;
content.write_prop("terrain/home.ashlar", &ground)?;
```

The specs start from presets (`RockSpec::cliff`, `TreeSpec::pine`, `TerrainSpec::canyon` and so on)
whose fields are public, so we change what the preset got wrong rather than write one from nothing.
The same seed and spec give the same bytes on one machine; across machines it is not promised,
because the trigonometry comes from the platform's maths library.

Every prop names its materials by key, and the library the game loads must define each one.
The rock and tree presets name `library:*` surfaces and `foliage:*` atlases,
and the terrain presets name the showcase's `showcase:*` materials,
so set your own keys (`with_material`, `with_materials`, `with_splat_material`) or define those.

The terrain's pad is what makes a building sit on it:
the ground is graded flat under the pad and blended back into the hills across its margin.
`TerrainSpec::terrain_patch` hands the result to `ashlar::fit_ground` when a building needs a foundation fitted to it.

A terrain chunk has three levels of detail, and the coarse two keep the border at full resolution,
so neighbouring chunks drawn at different levels still meet.
That is why `grid_resolution` must be `4k + 1` on each axis; `generate_terrain` refuses anything else.

## A world

A world is several chunks that agree at their borders, the rivers and roads that cross them,
the buildings on them and the props over them.
`WorldSpec` declares all of it in world coordinates:

```rust
use ashlar_organic::TreeSpec;
use ashlar_world::{
    BiomeScatterRule, StructurePad, WorldBiome, WorldPropArchetype, WorldSpec, WorldStructure,
    generate_world,
};

let spec = WorldSpec::new("game:valley", 1234, 52.0, WorldBiome::RiverValley)
    .with_rect_chunks(0..=1, 0..=1)
    .with_structure(
        WorldStructure::new("farm", "cottage", [12.0, 8.0], 0.4)
            .with_pad(StructurePad::auto([5.0, 4.0], 4.0)),
    )
    .with_archetype(WorldPropArchetype::tree("oak", TreeSpec::broadleaf("game:oak", 11)))
    .with_scatter(BiomeScatterRule::new("woods", vec!["oak".into()], 9.0, 16));

let world = generate_world(&spec)?;
```

Notice that the structure names a key, `"cottage"`, and not a building.
The world only places it and grades a pad for it;
the building itself comes from the content step's own recipes when the world is cooked.
A scatter rule's last argument is a cap per chunk, and a capped rule is thinned evenly over the chunk.

`generate_world` builds each chunk's terrain from the same world-space height, pads, roads and rivers,
so neighbours agree in height, normal and splat weights along their shared border,
and only the outer edge of the world gets skirts.
It answers a `GeneratedWorld`: the terrain per chunk, one prop per archetype, and a `WorldManifest`.

The content step cooks it, given the buildings by key and a level-of-detail ladder for them:

```rust
let mut structures = BTreeMap::new();
structures.insert("cottage".to_owned(), cottage::building()?);
let written = content.write_world("worlds/valley", &world, &structures, &LodPolicy::ladder())?;
```

That writes `chunks/terrain_<x>_<z>.ashlar` per chunk, one `props/<key>.ashlar` per archetype,
one `structures/<key>.ashlar` per building, and `manifest.world.ron`,
whose path comes back as `written.manifest_path`.

## Grass and understory

A scatter rule makes a placement a plant, and the game spawns an entity for each.
That suits a few dozen trees a chunk, which a walker collides with.
It does not suit grass: a 64 m chunk of the template's settlement holds up to 21,000 tufts, and the settlement 275,000.

A `ScatterStratum` is for those. It is a lattice of candidate points over the whole world,
and each of its layers claims a share of them by a density.
The points go to a file of their own, a chunk at a time, and the game draws them as instances with no entity a plant.

```rust
use ashlar_organic::GrassSpec;
use ashlar_world::{ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum, WorldPropArchetype};

let turf = ScatterDensity::new(0.66)
    .with_splat([1.0, 0.0, 0.0, 0.0])
    .with_slope([28.0, 40.0])
    .with_patch(ScatterPatch::new(7.0, 0.4));
let spec = spec
    .with_archetype(WorldPropArchetype::grass("meadow-tuft", GrassSpec::meadow("game:meadow-tuft", 21)))
    .with_stratum(
        ScatterStratum::new("ground-cover", 0.35)
            .with_pad_weight(0.999)
            .with_layer(ScatterLayer::new("meadow", "meadow-tuft", turf).with_scale_range([0.8, 1.3])),
    );
```

A layer's species is an archetype's key, so the tuft is cooked once as a prop, with its levels.
The density is a product of terms, each between 0 and 1:
the weights of the ground's splat layers, a slope band, a height band, a band along a river's bank (`with_shore`),
and patches of noise that gather a layer into stands.
Layers of one stratum never share a point, and two strata may overlap, which is how ferns stand in grass.

Notice `with_pad_weight`. A stratum keeps off a building pad, and by default off most of the pad's graded apron too, which is right for a tree.
Grass grows on an apron, so a ground cover takes a weight just under 1 and stops where the flat begins.

### What a stratum keeps off

A stratum drops every candidate on a pad or in a road's corridor, and every one within 0.75 m of a river's water.
A layer that wades is the exception: `ScatterDensity::with_wade(reach)` lets it grow on that wet margin and in the water, out to `reach` metres from the water's edge.
A plant in the water stands on the bed, so its foot is under the surface.
The other layers of the same stratum keep their 0.75 m.

The template's reeds wade 0.7 m, with `with_shore([0.4, 1.6])` to end them 1.6 m up the bank.
They are a stratum of their own on a 0.55 m lattice, where the shrubs and ferns have 1.2 m, so a bed is four plants deep,
and their patches have full strength, so there are gaps between the beds.

Three more things clear ground, and the seeded scatter rules read only the first:

- `WorldStructure::with_scatter_exclusion`, a box round a structure, as the template's bridge has.
- `WorldSpec::with_scatter_clearing(ScatterClearing)`, a box anywhere in the world, turned about `Y`, with a margin.
  Inside the box nothing grows, and across the margin the density rises to its own, so a field thins toward a fence and does not stop at a line.
  `ScatterClearing::round(centre, radius)` is a disc, and `with_bare` keeps the ground bare for a way past a box's sides.
- `WorldPropArchetype::with_ground_clearing(radius, margin)`, the same round the foot of every placement of that archetype.
  The template's oaks thin the grass over 1.3 m, and nothing grows under a boulder.
  The margin's edge wanders by half the margin, in lobes about 0.7 m across, so the patch at a trunk's foot is not a circle; the bare ground stays bare.
  `ScatterClearing::with_ragged` does the same for a clearing of your own.

The template's yards have no pad, so each declares its lot as a clearing: `yards::clearings()` and `streets::clearings()` in `integration-content`,
which `settlement::spec()` adds. The well, the stall, the stepping stones and the field are in the second list.

A rule's placements are hashed from its place among the world's rules, so removing a rule moves what every later rule places.
`BiomeScatterRule::with_stream(n)` pins a rule to a stream. The settlement's boulders and logs keep stream 3,
which was theirs before its shrubs and reeds became strata.

### What is written and what draws it

`write_world` writes `chunks/scatter_<x>_<z>.scatter` beside each terrain file, Zstandard-compressed, 16 bytes a point before compression,
and the manifest names it on the chunk and names each species' prop file once.
A world without strata writes no such file and a manifest that does not mention scatter.

`AshlarPlugin` does not draw them. `ScatterPlugin`, behind `ashlar-bevy`'s `scatter` feature, does:

```rust
use ashlar_bevy::scatter::{ScatterLayerSettings, ScatterPlugin, ScatterSettings};

let mut settings = ScatterSettings::default();
settings.strata.insert("ground-cover".into(), ScatterLayerSettings::ground_cover());
app.add_plugins((AshlarPlugin::default(), ScatterPlugin)).insert_resource(settings);
```

A stratum or a species with no entry is drawn as a tree is: every plant, with shadows, to the end of its prop's levels.
`ScatterLayerSettings::ground_cover()` is for grass: no shadows, every tuft within 8 m, a quarter of them at twice the width from 40 m, and none past 75 m.
`follow_slope` leans a plant to the ground's normal, which grass and ferns want and a trunk does not.

The wind moves a vertex of weight one the same distance whatever the plant's height, about 17 cm in a gust of the default wind.
That suits a twig and is little for two metres of reed, so a layer has two settings for it.
`sway` is how far the layer's plants go for the wind they are given, 1 by default; the template's reeds have 1.7.
`heavy_wood` makes the pieces that pass no light answer a gust up to a third of a second after the leaves, slower and less far.
Use it for a plant whose stalks stand free of its leaves, as a cattail's do. Leave it at 0 for a tree, whose twigs must move with the leaves they carry.

A wood of one species is one colour, which reads as a carpet from a hill.
`tint_spread` gives each plant a colour of its own from its seed: at 1 it is up to three tenths lighter or darker and a shade warmer or cooler, and its impostor is tinted alike, so a tree keeps its colour as it goes far.
It is 0 by default, which draws every plant in its material's colour as before.
Each plant thins, changes level and ends by its own distance from the camera, so no tile shows its outline.

A chunk's scatter is loaded when the chunk is near or far, and both selves share it.
A scattered plant has no entity. It wears the material a prop of its species wears and sways in the same wind.
That wind is one gust field over the place: a plant leans down the wind as a gust crosses it and swings a little about the lean at a pace of its own,
so a bank of reeds, the grass behind it and the trees over it go over together and come back apart.
A binding a game answers with a material of its own (`AshlarPieceMaterials`) is not drawn.
Scatter has not been run in a browser.

### Trees as scatter, and plants a game can touch

A rule places trees well, by spacing, slope and clearance, and a stratum draws them cheaply.
`BiomeScatterRule::as_stratum(id, footprint)` gives a rule's placements to the scatter files: a stratum called `id`, a layer for each of the rule's archetypes, and no prop.

```rust
let spec = spec.with_scatter(
    BiomeScatterRule::new("canopy", vec!["oak".into(), "birch".into()], 9.5, 10)
        .as_stratum("trees", 0.5),
);
```

A tree stands where the rule put it as a prop, turned and scaled the same.
A plant is named by its cell and has to stand in the middle 80 % of it, so one in the outer tenth is moved in: 5 cm an axis at most on a 0.5 m footprint.
`GeneratedWorld::plantings` says how many were moved. In the template 43 of 150 trees were, the furthest by 6.3 cm.
A plant's normal is its prop's own up, so a layer with `follow_slope` 1 stands it as the prop stood.

A scattered tree has no entity, and a game still wants to walk into it and cut it down.
The plugin keeps the drawing and the name apart.

The collider is the species' own: the cylinder, capsule or sphere among its prop's colliders, which the cooked prop already holds.
No file format moved for it. `ashlar::scatter::ScatterCollider::of_prop` reads it, and it scales and turns with each plant.
Grass has none.

The questions are asked of `ScatterIndex`, which holds the plants of the loaded chunks that have a collider:

| Question | Answers |
| --- | --- |
| `near(point, radius, &hidden)` | the plants whose solid is within `radius`, measured level, nearest first |
| `ray(origin, direction, reach, &hidden)` | the first plant the ray enters, with the distance, the point and the normal |
| `sweep(from, to, radius, height, &hidden)` | the first plant an upright capsule meets on its way |
| `get(id)` | one plant by its id |

Each answer is a `ScatterPlant`: its `ScatterId`, species, stratum, position, turn, scale and collider, and `solid()` is the collider where the plant stands.
Positions are in the frame of the world's root. A plant in `ScatterHidden` is never an answer.
The arithmetic is `ashlar::scatter::ScatterField`, which has no Bevy in it, so a server asks the same questions of the same files.
The plants are filed in 8 m squares, so a question costs about the same among 256 trees and among 10,816.
On one desktop core a walker's step swept and the plants within 2 m are each a fraction of a microsecond, and a 40 m ray is about one.
Every plant within 96 m is tens of microseconds, so ask for those when the walker has moved and not each frame;
`ScatterIndex::revision()` counts the times a chunk's plants came or went.

Promotion stands an ordinary prop where a plant stood:

```rust
let follow = settings.layer_of(&plant.species, &plant.stratum).follow_slope;
if let Some(promotion) = index.promotion(id, follow) {
    hidden.0.insert(id);
    commands.spawn((promotion.building, promotion.transform, ChildOf(world_root)));
}
```

The instance is gone at every distance, impostor included, and the prop is the species' own file at the same place, turn and scale.
From there it is an entity like any other. To put the plant back, despawn the prop and take the id out of `ScatterHidden`.
An id is a stratum and a cell, so it is the same on every run and after a recook that changes densities, and a save stores the set.

The template does all three, in `examples/integration-game/src`. `colliders::collect_scatter` keeps the solid of every plant within 96 m of the walker in its collision world,
so the walker and the people are stopped by a scattered trunk as they were by a prop.
`play/felling.rs` fells the tree under the crosshair with `X` and grows the last one back with `V`.

## Water

A material with a `WaterProfile` is water, and it is drawn one of two ways.

Without anything added, the surface material draws it, as it draws every piece: a rippled, tinted sheet whose detail is worked out in the shader.
A world with no river and no lake cooks and draws as before.

With `ashlar-bevy`'s `water` feature and its `WaterPlugin`, every water piece is drawn in a material of its own.
The bed shows through the surface and bends with its ripples, and the colour deepens along the path through the water.
The detail and the foam run with a cooked flow.
The sky and the far bank are mirrored by Fresnel's share.

```rust
App::new()
    .add_plugins((DefaultPlugins, AshlarPlugin::default(), WaterPlugin))
    .insert_resource(WaterSettings { scene_reflections: 12, ..default() })
    .run();
```

`AshlarPlugin` does not add the plugin, so a game that wants the plain sheet names nothing.

### What the water material asks of a camera

The bed is read from the camera's copy of the frame, so the camera carries Bevy's `ScreenSpaceTransmission`, as it does for a glazed pane.
The depth of the water at a pixel is read from the depth prepass.
A camera without the copy gets the water blended over the frame with nothing refracted, and one without the prepass gets the depth the cooked vertices carry, which is coarse.
The camera should be `Hdr`: one that tonemaps in the shader reads a frame that was tonemapped already.

`WaterSettings::scene_reflections` is how many strides a mirrored ray is walked through the frame to find the far bank, a reed or a hull.
Zero mirrors the sky alone, dimmed toward the horizon. Twelve reaches about forty metres and reads the depth prepass once a stride.

The material binds two textures and two samplers of its own.
On the template's camera a water fragment samples 11 textures through 6 samplers, of the 24 and 16 a browser allows a stage.

### What a profile says

`deep_color` is the colour of water too deep to see through, and `clarity` is how far light gets.
`WaterProfile::absorption()` turns the two into what the water takes out of each colour a metre: the colour the deep has least of goes first.
At the shore the bed is seen as it is. By about twice the clarity it is a tenth as bright, and the water's own colour has taken over.

`refraction` is how far the ripples bend the view of the bed, `wave_amplitude` how steep they are, and `foam_strength` scales every kind of foam.

### A river that runs

A `RiverSpline` carves its channel and draws a ribbon of water over it.

```rust
let river = RiverSpline::new(points, 7.6, 1.5, 4.4, [2.05, 1.25], "game:riverbed", "game:river-water")
    .with_narrows(0.36, 0.10, 4.4)
    .with_flow_speed(0.9)
    .with_banks(0.46, 17.0, 0.7, 97)
    .with_steady_banks(0.535, 0.055)
    .with_rocks(53, 46, [0.24, 0.83], [0.32, 1.15]);
```

`with_narrows(at, span, width)` narrows or widens the channel over a stretch, both given as shares of the river's length.
The same water passes every section, so it runs faster as the channel narrows.
Without `with_flow_speed` the speed is worked out from the fall and the depth.

A river falls evenly from one elevation to the other unless you say where it drops.
`with_fall(at, span, drop, ground)` drops it `drop` metres over a stretch: long and low for a rapid, short and high for a waterfall.

```rust
let river = river
    .with_fall(0.375, 0.009, 2.4, 18.0)   // a waterfall, 2.4 m in under 3 m
    .with_fall(0.4415, 0.045, 0.5, 0.0);  // a rapid, half a metre in 14 m
```

The water below a fall stays where `water_elevation` puts it and everything above stands the drop higher, so a fall added above a bridge leaves the bridge alone.
`ground` is how far either side of the channel the land upstream is raised with the water; a rapid between banks that are high enough takes zero.
`level_at(along)` answers the level, and the carve, `water_height` and the ribbon follow it.
A fall that is not sheer is a chute.
The water runs faster down it by the square root of how much steeper it is, up to three and a half times,
and is white in tongues with green water between them.
Where the white water is fast, the renderer stands it in waves.

A fall steeper than one in two and a metre high or more is sheer (`RiverFall::sheer`), and is a waterfall.
A terrain is a height field with a sample a metre, so it cannot overhang;
the bed under a sheer fall is a step, with a sill above it and a pool below.
The ribbon stops at the brink and starts again in the pool, and a sheet hangs between them.
The sheet is cooked from the fall alone.
It leaves the lip level, falls by the speed of the reach above, and stones in the lip part it into tongues.
The water goes over the brink smooth, is churned white where the sheet lands, and thins on down the pool.
Keep the banks steady at a waterfall (`with_steady_banks`), so the sheet is as wide as the rock.

A sheer fall brings its rock with it.
`RiverSpline::fall_rocks()` says where rock belongs: stones in the lip, the bedded face behind the sheet,
a shoulder at each end of the lip, crags and scree down both sides of the pool, and blocks at the foot.
`generate_world` makes five archetypes for it (`fall-ledge`, `fall-crag`, `fall-outcrop`, `fall-block`, `fall-scree`)
in the material `with_fall_rock(key)` names, or else in the bed's.
It places every rock, and those in the water and the sheet are placed wet (`PlacedWorldAsset::wet`).
`with_fall_stone(key)` names a second material for the loose stone: the lip's stones, the blocks and the scree.
A cliff and what fell from it in one material have the same cracks everywhere.
Each rock is also placed with a tint and a wear of its own (`PlacedWorldAsset::tint`, `wear`), darker and greener low by the water.
A loose rock is lowered until its underside is in what it lies on, and a stone in the lip until the sill's water closes round it, so none hangs.
Register an archetype of your own under one of the keys and it stands there in place of the library's.
A stone of your own in a river wants the same: `WorldPropArchetype::settled()` seats a hero placement by its own mesh,
raised or lowered until the water closes round it, where plain seating goes by the bed and leaves the water running under its rim.
`without_fall_rocks()` leaves the falls bare, with a whole sheet and nothing placed.

A channel with two ruled banks reads as a canal. `with_banks(wander, reach, thalweg, seed)` takes it off the ruled line.
Each bank moves in and out by `wander` of half the width, a bay every `reach` metres, and each on its own, so one holds while the other gives.
The deepest line swings toward one bank and then the other by `thalweg` of half the width, and the bank it swings away from has a shelf of gravel under a hand or two of water.
On a bend the deep water keeps to the outside and the inside shoals.
The centreline does not move, and `with_steady_banks(at, span)` keeps the ruled line over a stretch, under a bridge or past a quay.

`with_rock` stands a rock in the channel and `with_rocks` scatters a number of them from a seed, most toward a bank.
The bed rises in a mound under each, so it stands out of the water however deep the channel.
The terrain places no prop for a rock: `rock_sites()` answers where each stands, and the content step places a boulder there as a hero prop, which gives it a collider as any prop has.

The carve, `water_height`, the strata's shore and the splat's wet bed all follow the edge the banks wander to.
`TerrainSpec::shore_distance(x, z)` is the distance to that edge, negative over the water.
Ground within a metre of the water and a hand above it is cooked darker, as wet ground is: it is carried in the vertex occlusion, so every renderer draws it.

### The flow field

`TerrainSpec::water_flow(x, z)` answers the water at a point: which way it runs and how fast, how much white water it makes, and how far its edge is.
A river runs along its centreline, fastest over its deepest line and still at its banks, and it follows a bank that moves out.
Round a rock it parts as an ideal fluid does round a cylinder; behind the rock it is slack, turns back on itself a little and is white.
Fast water over a shallow bed is white too. A lake stands still.

The content step samples it on a grid for each chunk a river or a lake crosses, `TerrainSpec::water_field(cell)`, and writes the grid beside the chunk's terrain as `chunks/water_<cx>_<cz>.ashwater`.
The chunk's entry in the manifest names it in `water_asset`. A chunk with no water has no file, and a world with no water writes none.
`WorldSpec::with_water_cell` sets the spacing, half a metre unless you say otherwise; the samples lie on the world's lattice, so two chunks hold the same samples along their border.
The settlement's files are under 20 kB together.

`WaterPlugin` loads the file and binds it as a texture.
It reads the water's detail twice, each at a place the flow has carried it from, half a period apart.
Blending the two runs the detail with the water and hides the moment a read starts over.
Foam gathers where the field says the water is white and in a broken line against a bank or a rock.
A game reads the same grid on the CPU to drift a thing in the current or to know it stands in water: `ashlar::water::WaterField::sample`, or `ashlar_bevy::water::water_at` over every field that is loaded.
The grid says where water lies and not how high it stands.
`ashlar_bevy::water::water_surface_at` answers the height, at rest and without the swell, from the spawned water pieces' own meshes:
a river's ribbon where it runs, a lake's level, and under a sheer fall's sheet the pool's.
The plugin reads each piece's finest mesh once more from its file on the IO pool, since the render world holds the drawn one,
so a piece has its surface a frame or two after it is dressed, and a chunk of the far ring has none.
Feet are in the water where `water_at` finds water and they are below the surface; on a bridge over the river they are above it.
A lake's water turns slowly about its middle, so a thing afloat on it drifts too.

### Rings, wakes and rain

`WaterRings` is a resource the plugin adds. `drop_in(at, seconds, strength)` starts a ring where something entered the water.
`wake(at, velocity, seconds, strength)` starts a stride of a wake behind something that moves through it:
a bow wave spreads from each side of the line the thing travels over the next `WaterRings::WAKE_STRIDE` seconds, half a second.
Call it once a stride for as long as the thing moves and the strides join into a V that bends where it turned.
Give it the speed the thing did move at, measured from where it was, so the strides meet end to end; under 0.05 m/s it drops a ring.

Every water material draws the eight most recent rings and strides, each for under four seconds.
Eight strides are four seconds of one wader, so two things wading at once have shorter wakes.
Nothing is read back: the water does not know what made a ring, so the game says.
The template's walker leaves a wake while it wades and a ring where it stands, and its log a wake where the current carries it; see `examples/integration-game/src/afloat.rs`.

### Water under a temporal resolve

Water is drawn after the opaque scene, so on its own it has no motion vectors, and Bevy's TAA draws moving foam out into streaks.
The plugin gives each water piece a child in `WaterMotionMaterial` that writes them in the prepass and draws nothing else.
You do nothing for it. The children are hidden while no camera has a `MotionVectorPrepass`,
and Bevy warns once that their mesh has no vertex normals, which they do not need.

Rain (`AshlarWetness::rain_intensity`) covers open water near the camera with rings of its own.
The wind (`AshlarWind::strength`) raises the ripples and dulls the mirror, so a storm's water is rough and dark.
The ripples rise and lie down with the same gusts that bend the plants, so a gust is seen crossing a pond before it reaches the reeds on the far bank.
On the water a gust's front is broken into catspaws, patches that wander and come apart, so a lake does not show the gust field's straight bands.
`WaterUniform::with_broken_fronts(0.0)` gives the straight fronts back.

Ripples too small to draw do not vanish; they turn into roughness, so far water is duller than near water.
How dull it gets is the water's to say: `WaterUniform::with_far_roughness(r)` caps it at `r`, and a calm lake wants a low cap and a mirror to the far shore.
Without it the old rule holds, up to 0.6, which is a sheet of milk at a kilometre.

Where water meets something that stands steeply out of it, a stone or a pier, a thin line of broken water stands against it.
The line is brighter the faster the water passes,
and the bed in the first hand of depth is darker there, as wet rock in the water's shade is.
A shelving bank gets the darker margin and no line.

A ribbon's texture coordinates are the river's own, metres across from the centreline and metres along from the source.
The material draws its long ripples and its flecks of foam in them, which is what says which way the water goes in a still frame.

Water with no field runs the way its vertices lean. A ribbon's vertex normal has nothing to say about shape, so it leans along the flow by `speed / 8 m/s` (`ashlar_terrain::flow_normal`, and `normal_flow` reads it back).
The surface shader reads the same lean, so a river runs without the plugin as well.
Water that is not a ribbon, a trough or a fountain's basin, has a level normal and no flow, and its ripples drift along its material's `flow_direction`.

### A lake

A `Lake` is a body the ground is carved for and filled to a level.

```rust
let spec = spec.with_lake(
    Lake::pond([184.0, 118.0], 11.0, 0.22, 41, 1.45, 1.4, "game:pond-water").with_shore(3.5, 3.0),
);
```

Its outline is the water's edge, a closed polygon; `Lake::pond` makes a rounded one that is not a circle.
Inside, the bed falls from the level at the shore to the depth over the shelf. Outside, the bank rises to the ground as a river's does.
Give it a level a little under the ground it lies in, or the bank is a dyke.
`water_height` answers its level, every chunk it reaches draws its share of the surface on one world grid, and no rule places a prop within its `river_clearance` of it.
A rule's cap a chunk is counted after that, so a chunk that loses trees to a lake may gain others.
Strata treat its shore as a river's: `with_shore` is measured from it, and only a layer with `with_wade` grows within 0.75 m of it or in it.

### A brook in and a brook out

A world takes as many rivers as you give it, and a brook is a narrow one.
The settlement feeds its pond with one and drains it with another:

```rust
let spec = spec
    .with_river(river)
    .with_river(brook())      // from the river's bank above the fall to the pond's shore
    .with_river(overflow())   // from the pond's far shore to the world's edge
    .with_lake(pond());
```

Start a brook at the bank of the river it leaves and not in its channel, since each river carves its own bed where it runs and the later one wins.
End it a metre inside the lake's shore; the lake is carved after the rivers and takes the bed back.
Water runs downhill only by the levels you give.
The brook's `water_elevation` starts at the river's level there and ends at the lake's.
An overflow has to go where the ground is lower than the lake, which may not be back to the river.

A layer that wades grows in from both banks, and 0.7 m from each is all of a brook 1.5 m wide.
Luckily a scatter clearing is a box that can be turned, so we lay one along each piece of the brook's centreline and the reeds stand beside the water:

```rust
let line = ashlar_terrain::spline_centreline(&brook.points);
for pair in line.windows(2) {
    let along = pair[1] - pair[0];
    spec = spec.with_scatter_clearing(
        ScatterClearing::new((pair[0] + 0.5 * along).to_array(), [0.5 * along.length() + 0.1, 0.55])
            .with_yaw(-along.y.atan2(along.x))
            .with_margin(0.9),
    );
}
```

Each chunk a brook crosses gets its flow in the chunk's water field with the rest, so a thing afloat drifts down it.

### Waves

`WaterProfile::swell` is a `WaterWaves`: four travelling waves, each a direction, a length and an amplitude.
`WaterWaves::pond(wind)` is a small lake's. A profile is still by default, and then nothing is written for it.

Either shader lifts the water's vertices by the sum and leans its normal by the sum's slope.
The same description answers on the CPU, so a game floats a thing on the surface that is drawn, with nothing read back:

```rust
let seconds = time.elapsed_secs_wrapped();          // the shader's clock
let wind = wind.strength;                            // `AshlarWind`, which sways the trees
let lift = waves.height([x, z], seconds, wind);
let up = Vec3::from(waves.normal([x, z], seconds, wind));
```

A wave moves a point up and down only, so the height at a place is exact.
`AshlarWind::strength` raises every amplitude by `1 + wind_gain * strength²`, in the shader and in `height` alike, so a storm that bends the trees roughens the lake.
The shader damps the waves to nothing at the shore, where they would lift the water over its bank, and takes all of them from a third of the full depth; over shallower water the CPU's answer is the larger.
A lake's surface has a vertex every 1.5 m at its finest level, which carries waves from about 3 m long as shape; shorter ones show in the shading.

The template's pond has `WaterWaves::pond` on its own material, and `afloat.rs` sets a log on it from `height` and `normal` each frame.

## Yards and streets

A building with a pad is built before the world, since the world grades the ground to it.
A fence, a woodpile or a lamp post needs the opposite: it should stand on the ground the world made.
So a structure may have no pad, and be built after `generate_world`, over `GeneratedWorld::sample_height`.

### A structure with no pad

Leave `with_pad` off a `WorldStructure` and the world only places it.
It changes no terrain and moves no scattered prop, and the template holds that: `the_terrain_and_scatter_are_unchanged_by_the_yards` compares the world with and without the yards.
Grass would grow through it, since a stratum knows a pad and not a fence, so the settlement gives each yard a clearing; see [what a stratum keeps off](#what-a-stratum-keeps-off).
The order of the content step is then: generate the world, place the structures, build the pad-less ones against the world, and cook them with the rest.
`integration_content::structures_of(&houses, &world)` is that step in the template, and returns a `Structures` with every building and the yards and streets as they were dressed.
`cook` calls it after `generate_world`.

The structure's building is in its own frame, so ask the world where it was placed and sample through the pose:

```rust
let pose = yards::placed(&world, "house-baker-yard")?;
let ground = yards::ground_of(&world, pose); // plan (x, z) -> height over the structure's origin
```

`ground_of` is a closure over `world.sample_height(wx, wz)` and the pose's translation.
Hand it to `lay_run` for a fence and to `dress_lot` through `Ground { height, slack }` for the things in a yard.

### What stands on a slope

A lot can span a lot of height; the stone house's falls 2.46 m across it.
A run follows the ground in one of two ways, by its style.
A bay rakes, its rails and panels following the slope, up to the style's `max_grade`, and a bay steeper than that steps at the next post or inside the bay.
The post-and-rail style rakes at every grade, because a rail is one straight member between two posts.
A gate's two posts may stand at different heights, and each leaf hangs from its own post's ground, so a leaf neither floats nor digs in as it swings.

A thing in a yard stands 2 cm under the lowest of its footprint's four corners, so no corner floats.
A spot whose corners differ by more than the `slack` is skipped, and the slice's slack is 12 cm, which puts the high corner of a thing on the steepest spot 14 cm into the ground.
Eight centimetres found no spot behind the baker's or the stone house, where the ground falls 10 to 15 cm a metre and is bumpy across.

### Lots

`yards::LOTS` has five `LotPlan`s: how far each parcel reaches past its house on each side, which style of fence runs along each side, and who keeps the yard.
A lot is the house's bounds grown by its reach, each side then drawn in by quarter metres until it keeps `FENCE_TRUNK`, 0.8 m, from every scattered trunk, rock and log.
Its clearing is the lot before any side is drawn in, with 0.3 m of thinning round it, so it needs no generated world.
Its keep-outs are the ground under every ground-floor window, every road and spur at its width and a metre, and every trunk within 2 m.
Its gate is where the spur crosses the fence, 2.8 m wide, two leaves named `gate-{lot}-{n}-a` and `-b`.

The yard rules come from the house's household, then fallbacks try again against the house wall, beside it, along the back fence and in any open ground.
The smallholder's cottage holds fewer things than the others: its walls are mostly windows.

### The common and the streets

`common` is a structure on the green: a well with a bucket, a market stall with goods, two benches, a notice board and stepping stones from the green's spur to the well.
Each chunk the road crosses gets `street-{cx}-{cz}`: lamp posts every 24 m on alternate sides, slid up to 8 m along the road until they keep off spurs, yards and trunks, and signposts at the spurs.
Both are merged buildings with no level 1, so their things vanish past 60 m; a lamp post's light, by night, is the game's street light and does not vanish with it.

## A world whose ground is a hull

A world needs a `terrain_asset` for each chunk, and the manifest does not care what it is.
Any cooked file spawns as the chunk's terrain root, and a building will do.
The template's station is a world of one chunk whose terrain is `station-hull`, the roof and belly plates over four pressure sections, and every section stands at the identity beside it.
There is no height field, so there is nothing for `ground_at` to read.

The walker's landing is the part that notices.
`colliders::landing(world, feet, drop, deck)` takes the deck's height from the place, and where no terrain is loaded it puts the feet on the deck once a static shape stands in the column from 0.5 m under it to 5 cm over it.
Until one does, a walker waits where it is, as it does for a chunk still streaming in.
`Player::on_deck` spawns a player on a deck in the same way.

Two things follow from the ground being kit.
`Prop::check` refuses a level that draws neither pieces nor an impostor, so the hull must draw pieces, and its roof must carry a collider, since a `Floorplan` ceiling has none and a walker that jumps from furniture would go through it.
[Shipping to a game](integration.md#a-second-place-the-station) has the rest.

### A garden inside a hull

A hull has no height field, and grass, reeds and a pool want one:
a stratum places by the ground's splat, slope and shore, and water is carved into the ground it lies in.
So generate the garden as a world of its own and set it down in the hull's chunk.

The template's station does this for its arboretum in `station::garden`.
The garden is a `WorldSpec` of one chunk centred on its own origin, the dome's axis,
and the cook moves what it wrote by one offset:

```rust
let world = generate_world(&garden::spec())?;
let ground = &world.terrain_chunks[&[0, 0]];            // a prop placed at the offset
let file = world.scatter_file([0, 0])?.expect("plants");
let moved = file.rebased([0, 0], 128.0, OFFSET)?;      // into the station's chunk
let mut field = world.water[&[0, 0]].clone();
field.origin = [field.origin[0] + OFFSET[0], field.origin[1] + OFFSET[2]];
```

Notice the offset. `ScatterFile::rebased` refuses one whose `X` or `Z` is not a whole number of every stratum's footprint,
since a plant is named by its cell and a part-cell shift would put two plants in one.
The template's footprints are 0.3, 0.6 and 1.2 m, and its offset is 2.4 m by 26.4 m.

The ground and every placed prop go into the hull's chunk as props, moved by the offset;
the chunk names the moved scatter file and the moved water field.
The game needs nothing more: the ground's `HeightField` collider is ground to the walker,
the water pieces bind the field of the chunk they stand in, and `ScatterPlugin` draws the points.
Points a stratum would not place, plants in a planter on a walkway, can be written into the same file as a stratum of their own.

Give the garden's terrain a shallow `WorldTerrainConfig::skirt_depth`, so its skirts stay inside what holds it.
Without one the skirts reach 3 m under the lowest ground.

Stand the garden's props in the room of the building round them, so the portal culler hides them with it:

```rust
let placed = placed.in_room("station-arboretum", "garden"); // `PlacedWorldAsset::room`
```

The spawner hangs such a prop under that structure and marks it `AshlarRoomOf`.
From a room of another building, where the garden cannot be seen, it is not drawn;
from out of doors it is, since a dome's glass is a window no portal stands for.

## Streaming it in the game

`AshlarPlugin` adds `WorldStreamingPlugin`, so the game spawns an `AshlarWorld` and nothing else:

```rust
commands.spawn(AshlarWorld::new(
    server.load("worlds/valley/manifest.world.ron"),
    server.load("materials/library.materials.ron"),
));
commands.spawn((WorldStreamOrigin, Transform::default())); // the player, say
```

Streaming measures from the entity marked `WorldStreamOrigin`, or from the first 3D camera when nothing is marked.
A chunk loads when that point comes within the load distance of the nearest point of the chunk's square,
and unloads past the unload distance, which is at least 1.12 times the load distance so a player on the line does not thrash it.
The distances come from the manifest (`WorldSpec::with_stream_distances`), or from `AshlarWorld`'s two overrides.

A loaded chunk is an `AshlarWorldChunk` child of the world, holding one `AshlarBuilding` for its terrain,
one per structure and one per scattered prop, each spawned as any cooked file is.
The points of a stratum are not among them; `ScatterPlugin` draws those from the chunk's scatter file.
`AshlarLoadedChunks` on the world says which are in.
At most `WorldStreamingBudget::chunks_per_frame` chunks start in one frame, nearest first, one by default,
because starting every chunk that came into range at once is a hitch.

A world also keeps files loaded beyond the chunks that place them, as `AshlarWorld::retention` says.
Without that, the last chunk to place a file frees it, its meshes and its spawn template with it,
and the next chunk to place it reads, decodes and uploads it again on the frames it arrives.
The default, `WorldAssetRetention::Props`, holds every prop for the world's life,
because props repeat and are few,
and holds a structure from when a chunk placing it comes within 1.5 times the unload distance
until none is within twice it, because structures are mostly one per place and can be many.
`Everything` holds every structure as well, and `Nothing` holds nothing.
Held files start loading a few per frame, nearest first (`WorldStreamingBudget::held_loads_per_frame`, four by default),
and `AshlarWorldAssets` on the world says which are held.

So a chunk that streams in reads no structure or prop file, as long as its files were held in time.
It still reads its terrain, which is one file per chunk and never held,
so the ground spawns a frame or two after what stands on it.
Nothing on the chunk shows before it does: a streamed chunk is spawned `Visibility::Hidden`,
and `reveal_chunks` shows it on the frame its terrain root has `AshlarSpawned` or `AshlarFailed`, putting `AshlarChunkReady` on it.
A terrain that failed reveals the chunk too, with a warning, so one broken file does not hide a chunk's buildings for good.
A material's maps load the first time something wearing it spawns, and stay loaded after.

### The far ring

Past the unload distance a world draws nothing, unless it is given a far ring:

```rust
let world = AshlarWorld::new(manifest, library)
    .with_far_ring(WorldFarRing::new(300.0));
```

A chunk that is not near, and whose square comes within the ring's `distance`, is spawned *far*.
It is the same files, but every root carries `AshlarSpawnBeyond(load − overhang)`,
and a root with that component spawns only the pieces whose bands reach past it.
So a far chunk draws coarse terrain, a structure's far levels, and a tree's coarse levels and its impostor,
and leaves out the levels and the small props that the near chunk will draw instead.
`WorldFarRing::overhang` is how far nearer than its chunk's square a piece may stand, 20 m by default;
the filter sits at `load − overhang`, 80 m for a 100 m load distance.

The ring has its own budget, `WorldFarRing::chunks_per_frame`, one a frame by default, nearest first.
A chunk moving between near and far keeps the self it is leaving until the self it is going to has `AshlarChunkReady`,
so it is drawn both ways for a frame or a few and never missing.
A far chunk is let go past `FAR_UNLOAD_FACTOR` times (1.12) its distance.
`AshlarLoadedChunks::far` says which chunks are far, and `AshlarFarChunk` marks the chunk entity.

Three limits are worth knowing.
The filter is by distance band and not by visibility,
so a structure standing more than the overhang outside its chunk's square could lose a near piece for a frame or two at the handover.
A far root still answers `AshlarColliders` and `AshlarJoints`, so a game that builds physics from them skips roots carrying `AshlarSpawnBeyond`.
And a far chunk draws each structure's own far levels, since there are no merged far chunks.
What a far chunk costs to spawn is held by `slice-stats` in CI; [Testing and CI](testing.md#the-template-settlement) has the figures.

## Portal culling

`AshlarPlugin` also adds `PortalCullingPlugin`.
It works on any building that declares rooms and portals, streamed or not,
and hides the pieces of rooms that no camera can see through a chain of portals.

It hides through `InheritedVisibility`, between Bevy's visibility propagation and its per-view checks,
and it never writes `Visibility`.
So a piece the game hides stays hidden, and a game that wants to know what the culler hid reads `InheritedVisibility`.

A hidden room still casts shadows.
The storey above and the room next door stand between the sun and the room the camera is in, and without them the sun falls through the ceiling.
So the culler hides a room for the cameras' check only: it gives the pieces their propagated visibility back before Bevy's lights check what they see, and hides them again after.
At the end of a frame a hidden piece reads hidden in `InheritedVisibility`, and its `ViewVisibility` is set where a shadow map needs it, so `ViewVisibility` no longer says what a camera drew.

The culler takes walls and floors to be solid.
A view that opens a building up, such as a storey cut or a hidden exterior, shows rooms the culler would hide,
so put `NoPortalCulling` on the camera while that view is on, or on the building to leave it alone for good.
The web demo does the first while its cutaway is active.

Culling is meant to err toward drawing:
a room no wall portal reaches is always drawn, and so is every room of a building with no portals.
Two limits are worth knowing.
A room more than five portals deep down a chain of open doors is culled even when it is in view.
And any two rooms stacked across a slab of 0.40 m or less are joined as if the whole overlap were a stairwell,
so in a multi-storey building the floors above and below are rarely culled.

## Holding only the levels in reach

Every level of a building is spawned at once, each piece in its own distance band,
so a level 300 m away is still checked and extracted every frame to draw nothing.
`AshlarLevelHold` on an `AshlarBuilding` root takes the pieces of levels no camera can reach out of play with `Disabled`,
and brings them back a margin ahead of their band, `early` and `late` metres either side of it:

```rust
commands.spawn((
    AshlarBuilding { building, materials },
    AshlarLevelHold::default(), // 8 m early, 16 m late
));
```

It is opt-in, because a game that streams pieces finer than a building takes its own pieces out of play,
and two systems writing `Disabled` on the same pieces undo each other.
Streamed worlds do not add it to the roots they spawn.
It works with portal culling: a piece the hold brings back is hidden again in the same frame if its room is out of view.
