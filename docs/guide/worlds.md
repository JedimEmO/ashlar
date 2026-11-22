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

## Yards and streets

A building with a pad is built before the world, since the world grades the ground to it.
A fence, a woodpile or a lamp post needs the opposite: it should stand on the ground the world made.
So a structure may have no pad, and be built after `generate_world`, over `GeneratedWorld::sample_height`.

### A structure with no pad

Leave `with_pad` off a `WorldStructure` and the world only places it.
It changes no terrain and no scatter, and the template holds that: `the_terrain_and_scatter_are_unchanged_by_the_yards` compares the world with and without the yards.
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
