# Using ashlar in a game

This guide takes a game from nothing to walking a streamed world of its own buildings,
with levels of detail, collision proxies, rooms and doors, from files it ships.
It is the path the two crates under `examples/integration-content` and
`examples/integration-game` walk, so every step here has code you can run.
Those crates are a settlement of fifteen chunks: a river valley, a hamlet, a bridge and a keep,
with a first-person walker, a day and a storm.
[The template's README](https://github.com/JedimEmO/ashlar/blob/main/examples/integration-game/README.md) has the commands and the controls.

## The shape of it

A game at play should not bake anything.
A material bake costs a fraction of a second, and meshing a building
means linking a C++ geometry kernel into the game.
Neither belongs in front of a frame, and neither belongs in a shipped binary.

So we split the work in two, the way a game already splits art from code:

- **A content step** runs on your machine or a build server.
  It links the geometry kernel and the material graph engine,
  and writes files into your game's asset directory.
- **The game** loads those files.
  It links `ashlar-bevy` with its default features, which are none,
  and pulls neither `ashlar-manifold` nor `ashlar-material`.

This may look like extra ceremony for something that could just run at startup.
But it is the same split a game makes for textures and models,
and it is what keeps the solid kernel and its `cmake` build out of your game.
The game still needs a C++ compiler, because `ashlar` uses `meshopt`, which compiles a small C++ library;
a `wasm32` build needs a clang that targets it.

The content itself is Rust in both halves.
Buildings are recipes written with `ashlar`, and materials are graphs from
`ashlar-material`, starting from its default library of fifty-three surfaces.
Nothing baked is ever the source; the files are regenerated whenever the Rust changes.

## Dependencies

Nothing is on crates.io yet, so both crates depend on the repository through git.
The content crate is a tool:

```toml
[dependencies]
ashlar = { git = "https://github.com/JedimEmO/ashlar" }
ashlar-content = { git = "https://github.com/JedimEmO/ashlar" }
ashlar-material = { git = "https://github.com/JedimEmO/ashlar" }
```

The game is not:

```toml
[dependencies]
ashlar-bevy = { git = "https://github.com/JedimEmO/ashlar" }
bevy = "0.20"
```

`ashlar-bevy` pairs with one Bevy release at a time, and this one is Bevy 0.20.
It re-exports `ashlar`, so the game needs no second dependency to name a `Room` or a `Portal`.

The content crate needs what `ashlar-manifold` needs:
`cmake`, a C++ compiler and Git, because its first build clones and compiles
upstream [Manifold](https://github.com/elalish/manifold).
The game needs whatever Bevy needs on your platform, and nothing more.

## The content step

The content binary is ordinary Rust.
It builds your buildings, picks your materials, and hands both to `ashlar_content::Content`:

```rust
use ashlar::LodPolicy;
use ashlar_content::Content;
use ashlar_material::stdlib;

let graphs = stdlib::graphs();
let definitions = stdlib::materials();

let content = Content::new("../my-game/assets");
let shipped = content.ship(
    &graphs,
    &definitions,
    "materials",
    &[("buildings/outpost.ashlar".to_owned(), outpost()?)],
    &LodPolicy::ladder(),
)?;
```

`ship` does three things, in this order.
It resolves per-instance material overrides into materials of their own (more on that below),
bakes every material the library names into KTX2 maps,
and meshes each building at every level of detail.
`Content::write_materials` and `Content::write_building` do the two halves separately,
when a game wants to bake materials once and buildings many times.
`Content::write_building_with_props` bakes a building with props on every level,
each at the prop level drawn where that building level starts.
The template's content step spells the steps out as `flatten_overrides`, `write_world` and `write_materials_as`,
because it cooks a world, bakes only the materials the cooked files bind,
and can write BC and ASTC copies of the maps beside the raw one, where `ship` writes one copy.
[A world's content step](#a-worlds-content-step) walks it.

What lands in the asset directory:

| Path | What it is |
| --- | --- |
| `materials/<namespace>/<name>/base.ktx2`, `normal.ktx2`, `orm.ktx2`, `height.ktx2` | One material's maps, each with its full mip chain, zstd-supercompressed |
| `materials/<namespace>/<name>/set.strands` | The strand set of a material that grows grass or moss |
| `materials/library.materials.ron` | The material library naming those files, one definition per key |
| `materials/graphs.ron` | The graphs they were baked from, for tools; the game never reads it |
| `buildings/<name>.ashlar` | A building at every level of detail, with its colliders, portals and rooms |

Every write goes through a temporary file and a rename,
so a game that is running while the step runs never reads half a file.

`Content::resolution` bakes every material at one size instead of each definition's own.
A lower one is the right call while iterating, and the definition's own for a release.

### Threads, jobs and the cache

A content step for a city spends minutes in two places: cooking the largest building and baking materials.
`Content::jobs` says how many units of work run at once, two by default:
`write_buildings` (and `ship`) cooks that many buildings side by side on a thread each,
and `write_materials` bakes that many CPU material sets at once, sharing the budget `Content::threads` sets.
`threads` also caps `jobs`, so a step given four threads never runs more.
The files are the same bytes whatever the count, which `tests/pipeline.rs` holds.
Several cooks at once cost memory: the web demo's step peaks 29-42 % higher than one cook at a time.

`Content::cache` keeps every bake and cook in a directory, keyed by its inputs and a format number,
so a rerun with nothing changed writes the same files in about a second.
The key holds inputs, not code: a cache kept across a change to the cook or the bake must be cleared,
or kept one directory per build of the step, which is what the web demo's step does.

### Copies for different devices

A desktop GPU samples block-compressed maps at a quarter of the memory of raw ones, and a phone does not sample them at all.
A phone samples ASTC instead, which most desktop GPUs do not.
So a game that runs on both ships more than one copy of its maps.
`Content::write_materials_as` bakes each set once and writes it in as many copies as you name,
each a `MaterialOutput` with its own directory and `TextureEncoding`, and each with its own library.

| `TextureEncoding` | Feature | Colour and ORM | Normal | Emissive | Height |
| --- | --- | --- | --- | --- | --- |
| `Raw` | none | RGBA8 | RGBA8 | RGBA16F | R16 |
| `BlockCompressed` | `bc` | BC7 | BC5 | BC6H | not written |
| `Astc` | `astc` | ASTC 4x4 | ASTC 4x4, x in red, y in alpha | raw RGBA16F | not written |

Within one call, a map whose bytes equal an earlier one in the same slot is written once, and both libraries name that file.
Two outputs in one directory are refused with `ContentError::SharedOutput`.
`Content::encoding` writes a single copy in any of the three, for a game that ships to one kind of device.

The `astc` feature compiles ARM's astcenc, which is C++,
with the compiler the `cc` crate finds: `CXX`, or `c++` on the `PATH`.
Keep it on the content step and off the game, as the template does.
Every ASTC map is 4x4 blocks, one byte a texel like BC7.
A larger block would be smaller, but wgpu refuses a compressed texture whose size is not a multiple of its block,
and a bake is a power of two, so 8x8 is the only other candidate;
it measured 10 to 12 dB worse on the web demo's maps, where 4x4 is within half a decibel of BC7 and BC5.
Emissive stays raw because ASTC's HDR profile is a GPU feature of its own, which many phones lack.
The encoder writes the same bytes on every run and at every thread count,
but it picks SSE2, SSE4.1 or AVX2 code when it starts,
so a machine without AVX2 can write different, equally valid blocks.

The game picks a library by what the adapter can sample, with `MapCopy::best`:

```rust
use ashlar_bevy::prelude::MapCopy;
use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;

fn library(support: Option<Res<CompressedImageFormatSupport>>) -> &'static str {
    let shipped = [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc];
    match MapCopy::best(support.as_deref(), &shipped) {
        MapCopy::BlockCompressed => "materials-bc/library.materials.ron",
        MapCopy::Astc => "materials-astc/library.materials.ron",
        _ => "materials/library.materials.ron",
    }
}
```

It answers BC where the adapter samples BC, ASTC where it samples ASTC and not BC, and raw otherwise.
List only the copies you shipped; a copy that is not in `shipped` is never answered.
`AshlarPlugin` logs which compressed copies the adapter samples, and warns when it samples neither.
An ASTC normal map keeps y in alpha, and the surface shader reads it from there
whenever the bound image is ASTC, so there is nothing to set.

The web demo writes `materials/`, `materials-bc/` and `materials-astc/`,
loads the one `MapCopy::best` names, and loads the raw copy when that one fails to load.
`maps=raw`, `maps=bc` and `maps=astc` force a copy;
a forced copy the adapter cannot sample loads the raw copy instead, with a warning.
The template does the same: its content step writes `materials-bc/` and `materials-astc/` when built with
`--features bc,astc`, and its game loads the best copy that is there.
The ASTC copy has been checked by decoding it, not by drawing it: no GPU it has run on samples ASTC.

`Content::collision_files(false)` leaves the `.collision` file out of every building written, for a client that never collides.

A `.collision` file (`ashlar::collision_file::CollisionFile`, version 2) holds the static proxies in `colliders`
and then, in `joints`, every joint that carries a proxy:
its placement and id, its frame in building space, its `JointKind` with the limits, its `initial` position,
and its proxies at position zero, where a door is shut.
`CollisionJoint::colliders_at(position)` puts them where the joint stands,
so a server knows a shut door blocks its doorway.
A server that reads `colliders` alone sees every door open.

## A world's content step

A building is one file. A world is a manifest, a terrain file for each chunk,
and a file for each building and prop the chunks place.
`Content::write_world` cooks all of them, and `integration_content::cook` is the template's whole step around it, as a function.
The content binary, `world-frames`, `slice-stats` and the tests all call it,
so they all cook the same settlement the game reads.

```rust
use std::num::NonZeroUsize;

use ashlar_content::{Content, MaterialOutput, TextureEncoding};
use integration_content::{ASSETS, CookOptions, cook};

let content = Content::new(ASSETS)
    .resolution(Some(512))
    .threads(NonZeroUsize::new(3))
    .cache(Some("target/integration-content/cache"));
let outputs = [MaterialOutput { directory: "materials", encoding: TextureEncoding::Raw }];
let cooked = cook(&content, &CookOptions { outputs: &outputs, impostors: true })?;
println!("{} chunks, {} bound materials", cooked.world.chunks_written, cooked.bound.len());
```

`cook` does these things in this order:

1. It generates the world from `settlement::spec()`, a `WorldSpec`: a seeded river valley with a river, roads, pads that grade the ground under each structure, scatter rules for trees, boulders and logs, and three strata: the grass, an understory of shrubs and ferns, and the reeds in the river's shallows. The trees' rule is planted as a fourth stratum, `trees`. The river's banks wander and stones stand in it. It falls 2.4 m in its narrows as a sheet between rocks the world stands round it, with mist at the foot, and runs a rapid below. A pond lies in the meadow east of it with a log afloat, fed by a brook from above the fall and drained by another to the world's east edge. Each chunk the water crosses gets a flow field, `chunks/water_<cx>_<cz>.ashwater`, and the game draws the water with `ashlar-bevy`'s `water` feature and `WaterPlugin` unless it is run with `--no-water`; [the worlds guide](worlds.md#water) says how water is declared, drawn and floated on.
2. `shape_props` says how far each prop is drawn. The oak's and the birch's last mesh level ends at 150 m, shrubs, ferns and reeds at 70 m, boulders and logs at 200 m. The bluff and the terrain are drawn at every distance.
3. `add_impostors` bakes an impostor for each tree under `world/impostors/<key>/` and appends it as the prop's last level, so a far tree is one quad. The atlas is 8 by 8 frames of 64 texels over the upper hemisphere, written raw so every adapter can sample it.
4. `flatten_overrides` resolves the per-instance colours of the four structures into materials of their own, as `ship` does.
5. `Content::write_world("world", &world, &structures, &LodPolicy::ladder())` cooks every chunk and structure, and writes each chunk's scatter file.
6. It reads every cooked file for the materials it binds, the props of the strata's species among them, plus the layers of each terrain splat, and fails when a bound key is missing from the library. Then it bakes only that subset into each copy in `options.outputs`. A material the kit holds and the world never wears costs nothing.

What lands under the asset root:

| Path | What it is |
| --- | --- |
| `world/manifest.world.ron` | The chunks, what each places, and the load and unload distances |
| `world/chunks/terrain_<x>_<z>.ashlar` | One terrain chunk, with its `HeightField` collider |
| `world/chunks/scatter_<x>_<z>.scatter` | The chunk's grass and understory: a point a plant, by species |
| `world/structures/<key>.ashlar`, `.collision` | A building at every level of detail, and its collision file |
| `world/props/<key>.ashlar` | A prop at every level, the impostor last where it has one; a grass tuft and a fern are props too, placed by the scatter file |
| `world/impostors/<key>/albedo.ktx2`, `normal-depth.ktx2` | A tree's impostor atlas |
| `world/things/<family>/<digest>.ashlar`, `.collision` | A loose thing, shared by every house that places that variant |
| `materials/` and, with the features, `materials-bc/`, `materials-astc/` | The maps and a library for each copy |

The boulders and the logs are props, an entity each.
The 150 oaks and birches are a stratum the canopy rule plants: instances with no entity, each within 6.3 cm of where the rule puts a prop.
The walker still collides with one and the play layer can fell one; [the worlds guide](worlds.md#trees-as-scatter-and-plants-a-game-can-touch) says how.
The grass and the understory are strata too: up to 21,000 tufts on a chunk of open turf and 275,000 in all, drawn as instances.
The showcase's library does not hold the grass blades' two materials, so `integration_content::materials()` inserts
`ashlar_material::foliage::grass_blade()` and `grass_materials()` beside it.
[The worlds guide](worlds.md#grass-and-understory) says how a stratum is declared and what it keeps off.

Two things in `settlement.rs` are worth copying as habits.
The settlement's structures come from two sources, as a game's would:
the adobe green is the game's own, authored in `kit.rs`,
and the keep yard, the timber cottage and the stone bridge come from `ashlar-showcase`, which stands in for a kit crate.
A game that copies the template swaps that dependency for its own kit.

And a number that depends on the generated ground is a constant with a test that fails when the ground moves.
The bridge deck stands 3.37 m, which is the water at the bridge plus 1.75 m,
and the keep's pad is 4.55 m, the natural ground there plus 2.0 m.
`the_bridge_stands_its_drop_above_the_river_and_meets_the_road_at_both_ends` and
`the_keep_stands_two_metres_above_its_natural_ground` in `examples/integration-content/tests/settlement.rs` hold them.
A doorstep is the same kind of number: `every_door_opens_onto_the_road_at_its_pad_height` holds the three doors' steps to paved ground.

## Dressing a house with things

A furnished house has beds, shelves and tables, and nothing on them.
The content step puts the books, cups and blankets there, and it decides how each is drawn:
merged into its room, where it costs nothing new and never moves,
or loose, an entity of its own that the game can take, move or hide.
That choice is the game's, so the library asks for it per placement.
[Things](props.md#things) describes the pieces; here we follow the template's houses through them.

`examples/integration-content/src/houses.rs` builds each house in these steps, shown here without the error context:

```rust
let generated = generate(spec)?;
let rooms = rooms_of(&generated);
let mut furnished = furnish_rooms(&rooms, &Household, &format!("{}:furniture:", spec.id), spec.seed)?;
fix_candle_chests(&mut furnished)?;
let building = with_furniture(generated.building.clone(), &furnished)?;

let household = household_of(&site, spec);
let kit = rules::household_kit(Style::Village, &household);
let mut placements = parametric::populate(&rooms, &furnished, &household)?;
placements.extend(foot_chests(&spec.id, &furnished));
rules::merged_detail(&mut placements, &kit, &|placement, kind| !is_loose(placement, kind));
check(&placements, &kit, &building, &furnished.rooms)?;
held_clear(&rooms, &furnished, &placements, &kit)?;

let applied = apply_with(
    building, &placements, &kit, &rooms,
    &ApplyOptions { dir: THINGS_DIR, exposure: &exposure, twins: &lit_twins },
    &slice_disposition,
)?;
```

The first four lines are the furnishing, unchanged: dressing never moves a piece of furniture, so every view, light and walk that reads where the furniture stands still holds.
`household_of` gives the house its occupation, wealth and tidiness, and `populate` runs the showcase's four steps: the surfaces of the furniture, then the free floor, the free wall and what stands in and on the things they placed.
The rules and the kit follow the household, so the baker's house and the smallholder's cottage are dressed differently from one function.
[Populating a place](props.md#populating-a-place) has the steps.
`foot_chests` is the game's own hand placement, a hinged chest at the foot of the stone house's first bed through `by_hand`.
A floor thing that stands where it goes, or within `VIEW_CLEAR` of a point the tour stands at, makes way for it, with whatever stood on it.

`check` holds the list to the rules, and `held_clear` is the template's own gate on top: every room walkable by the game's walker, no two things more than 2 mm into each other and none more than 5 mm into a wall.
A house that fails any of them does not cook, and the error names the room or the two ids.

`slice_disposition` is the decision, and it is the part a game rewrites.
Its work is `is_loose`, which looks at what the thing is and where it stands:

```rust
pub fn slice_disposition(placement: &Placement, meta: &ThingMeta) -> Disposition {
    let state = placement.request.state.get("state").map(String::as_str);
    match (meta.kind.as_str(), state) {
        ("book", Some("open")) => Disposition::Unique,
        (kind, _) if is_loose(placement, kind) => Disposition::Instanced,
        _ => Disposition::Merged,
    }
}
```

Observe that it decides by what the thing is and where it stands, not by a flag the library keeps.
The open journal on a study desk is unique, so the play layer can read it.
Books off a shelf, cups, bowls, plates, jugs, tankards, buckets, lanterns and candlesticks are instanced, and so are loaves, cheeses, bottles and crocks on a table, a desk or a worktable; a kettle is too, unless it stands on a range.
Everything else is set dressing nobody acts on, and is merged into its room: shelf books, a shelf of crocks, sacks, pictures, tools on a rack.
A full bookcase, about eighty books, is a batch a material in its room and not eighty entities.
Every house that places the same variant of a cup names the same file, and Bevy draws them as one batch.
Merged things are asked for `detail = merged` by `rules::merged_detail`, which is the lighter drawing of the same footprint.

Two adjustments in the template are worth knowing about, because a game will meet both.
Every household chest in the four houses has a candle on its lid, so `fix_candle_chests` swaps each for the chest family's fixed lid,
which has a `lid-top` surface the `chest-top` rule stacks books on; a lid that opens would throw what stands on it.
And a shelf book is asked for the book family's `row` detail with no raised bands, about 164 triangles a book, by `shelved_in_rows`.

`cook` collects every house's `ThingFile`s, flattens their material overrides with the houses' so they share definitions,
and writes them with `Content::write_things` before the world.
Many houses name one file, and a path given twice is cooked once.
The yards, the common and the streets, which are built after the world, add theirs through `Structures::thing_files`, and a bucket in a yard is a file of its own under its exposure.
A thing file is always cooked, whatever `cooked_buildings` says, because a thing's metadata lives only in the cooked file,
and it is cached by its recipe, ladder, shadows and metadata as a building is.

`examples/integration-content/tests/things.rs` holds what the step decided:
every loose thing stands in the room it names and every id is unique,
shelf books are merged at row detail, the journal is unique and the cups instanced,
and every chest with a candle is fixed while the foot chest opens.
Its release test, run by `just slice-check`, holds each room to 40 loose things, 16 distinct loose files, 24 merged batches and 48,000 level-0 triangles, and counts a room's loose files as distinct (file, mesh, material) triples at level 0;
the same test file holds that a stack rests on the one below within 2 mm,
and cooks the four houses twice to the same bytes.

### Exposure and twins

A loose file is cooked alone, so what sky it sees is a choice made when it is written.
The template's closure gives a placement in a room `Exposure::indoors(INDOOR_SKY)`, 4 % of the sky, and a placement in no room `Exposure { sky: 1.0, class: Some(ThingClass::outdoor()) }`.
The exposure is in the file's digest, so a bucket in a kitchen and the same bucket in a yard are two files, and the yard's is cooked over the outdoor class, which casts at level 0.
A placement under `Exposure::OPEN` keeps the digest it always had.

`twins` is the other closure.
`lit_twins` answers one `Twin` for a lantern, suffix `lit` with the state `lit = 1`, so the content step writes `{digest}.ashlar` and `{digest}@lit.ashlar` side by side.
The game lights a lantern by swapping the root for one on the other file, and the next section shows it.
A game that lets a player drop a thing outside would ask for a twin the same way, with `exposure: Some(Exposure::OPEN)`, and swap to it when the thing leaves the room.
The slice has no drop action, so it writes none.

### Devices from a thing file

A thing's joints are the ones the play layer already knows, which is why a yard's gates, a cupboard's doors and a crate's lid needed no new rule.
A hinge that opens is a door, a hinge named `lid` is searched like a chest, and the template's `play/things.rs` gives a `gate-*` hinge the label "Gate", a cupboard's `door-left` and `door-right` "Cupboard" and a `lid` "Crate".
The well's crank is a hinge named `crank`, and `play/devices.rs` lets it run back and fill a carried bucket once it has been wound a full turn.

A lit lantern is the worked example of a game spawning a thing file the content step wrote.
`light_lanterns` in `play/devices.rs` takes a lantern root on `{digest}.ashlar`, and on `E` replaces it with a root on `{digest}@lit.ashlar` at the same transform with the same `AshlarThing` and the same look.
It hangs a `LanternLight` point light at the flame, `FLAME` in the lantern's frame, 4 m of range at 2,500 lm, and `Lit` remembers which lanterns are lit by the key `Taken` uses, so a lantern that streams out lit comes back lit.
`twin_path` is the path arithmetic, and `relight_lanterns` is the system that puts a streamed-back lantern on its lit file.
Nothing in `ashlar-bevy` knows a lantern from a book; the game chooses the file.

A yard gate wider than one leaf hangs two, `gate-{id}-a` and `-b`, and closes no portal, so nothing pairs them by the portal they close.
`pair_leaves` swings the other leaf with the one used.

Street lights are the fixtures' business.
A lamp post's lantern and every brazier in the open become a `FixtureKind::Street` light with no room, `street_lights(instances)` in `fixtures.rs`, and `light_streets` hangs the six nearest within 70 m, by night.

## The game

The game adds one plugin and spawns one entity per building:

```rust
use ashlar_bevy::prelude::{AshlarBuilding, AshlarPlugin};
use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, AshlarPlugin::default()))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, server: Res<AssetServer>) {
    commands.spawn((
        AshlarBuilding {
            building: server.load("buildings/outpost.ashlar"),
            materials: server.load("materials/library.materials.ron"),
        },
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
}
```

That is the whole integration.
When both files have loaded, the plugin spawns every piece of every level as a child
of that entity, with its `Mesh3d`, its `MeshMaterial3d<StandardMaterial>`,
its `Transform` and a `VisibilityRange` for its distance band.
The entity's own `Transform` places the building in the world.

Meshes are shared per building by their contents, and materials per library and binding.
So a hundred copies of one building upload its meshes once,
and Bevy batches every instance of a piece into one draw.
A piece a coarser level did not change is one entity whose band runs on through that level,
rather than two copies crossfading into each other.
A merged group, and each cell of a concatenated level, is drawn about the centre of its bounds
at the first level it appears in,
so it switches level by its own distance from the camera and not by the building origin's.

The library loader opens every map and strand set it names while it loads.
A missing map is then a load error naming the key,
rather than a black wall three rooms later.
`AshlarPlugin { preflight: false, .. }` skips that, for a game that trusts its content step.

## What a spawned building gives you

Three things arrive beside the meshes, all in the building's own frame.

**Collision proxies.** Each is a child entity with an `AshlarCollider`:
the instance and element it came from, and the vertices of a convex solid.
A physics crate builds a convex hull collider from those points.
They are tight and convex by construction, one per straight run of wall,
so a doorway is the gap between two proxies and a room is never filled by one.
They are level zero's at every distance, because physics does not coarsen with the camera.

**Doors, gates and breakables.** A door's proxy is not among the static ones.
Each joint of each placement is an entity under the root with an `AshlarJoint` on it,
listed by `"<instance>/<joint>"` in the root's `AshlarJoints`,
and its proxies are on it as `AshlarJointColliders`, in its own frame,
so a collider built from them on that entity moves with the door.
A breakable element keeps its static proxy until the game drops it on `AshlarBroken`,
and each shard arrives as an `AshlarShard` entity with its convex `hull` and its `volume`.
The [Bevy adapter guide](bevy-adapter.md#joints-and-breakables) has the whole runtime.

**Rooms and portals.** The root entity gets an `AshlarSpaces`,
with every declared `Room` and every `Portal`: the opening a door or window cutter publishes,
placed once per instance of the part.
That is what AI navigation, audio occlusion and "which room is the player in" read.

**Events.** `AshlarBuildingSpawned { entity }` is sent once the children exist,
and the root gets an `AshlarSpawned` marker.
A failure puts `AshlarFailed(reason)` on the root instead, and never panics.
Removing `AshlarFailed` retries.
With Bevy's file watcher on, a rewritten file respawns the building,
and a file that finishes loading after a failure clears the failure,
so a game started before its content step ran picks the buildings up once the files arrive.
The plugin's `AshlarCache` lets go of a building's meshes when nothing holds the building any more.

## Levels of detail

A coarser level is not a decimated mesh.
The recipe is procedural, so a simpler building is a simpler recipe,
and every level is still a closed, correctly shaded and mapped solid.
`ashlar::LodPolicy` says what goes at each distance:

| Field | What it does |
| --- | --- |
| `until` | Metres from the camera where the level stops drawing; `None` on the last level |
| `min_feature` | Elements, union members and openings thinner than this are left out |
| `segment_scale` | Cylinders and revolves keep this share of their segments, never fewer than eight |
| `drop_interior` | Interior elements go: liners, floors seen from inside, furniture |
| `cell` | `None` by default. `Some(LodCell::Side(metres))` or `Some(LodCell::Whole)` bakes the level concatenated, joined into a few batches per cell (see below) |

Thin is judged by the middle of a solid's three extents: how wide it looks from where it looks widest.
That may seem strange for a sill three metres long, but twenty centimetres deep is what it is from across a street.
A dropped opening is not a hole in the wall at a distance;
the facade texture carries the window from there.
Something thin that still reads from afar because it glows, a neon line or a crown of light,
is authored `Element::far()` and stays at every level,
and something that should last longer than its size, such as a line of quoins,
takes `Element::lod_size(metres)` and is judged as that size.
A `Floorplan`'s exterior walls are far, and an opening in them closes at the level that drops its window,
so a wall is never a hole at a distance.
Occlusion is baked per level, and props follow the level of the building they are added to;
[the recipes guide](recipes.md#levels-of-detail) has both rules.

`LodPolicy::ladder()` is the default: as authored to 60 metres,
then no interiors, nothing thinner than 35 cm and half the segments to 250 metres,
then nothing thinner than 1.5 metres and a quarter of the segments beyond.
It is a starting point, and the right numbers depend on your camera and your art.
Measured on the showcase (triangles drawn, every instance counted):

| Scene | Level 0 | Level 1 | Level 2 |
| --- | --- | --- | --- |
| Metropolis, 4 x 4 blocks | 3,928,156 | 1,161,406 | 760,902 |
| City block | 402,248 | 119,424 | 80,654 |
| Sci-fi colony | 119,182 | 48,130 | 19,292 |
| Corporate block | 41,132 | 33,696 | 14,116 |

Level zero is where the triangles are, and it is only ever drawn within sixty metres of the camera.
Past a few thousand pieces in view, it is the pieces that cost the frame.
A part authored `collated` cooks each placement as one piece per material slot and side,
which cooks the metropolis to 31,816 pieces at level 0 against 70,593, and every placement still shares its meshes;
[the recipes guide](recipes.md#collated-parts) shows it.

### Concatenated levels

Simplifying a level cuts its triangles and leaves its pieces almost alone,
because the walls, slabs and frames a kit is made of are exactly what survives.
A city's far level can be thousands of entities per building,
and past a few thousand in band it is the entities, not the triangles, that cost the frame.

A policy with a `cell` bakes its level *concatenated*.
The level is simplified and meshed as usual,
then every placed piece is copied into building space and joined,
per square cell of the building's plan and per material binding,
into one batch.
The level then costs entities by the area it covers, not by what stands in it:

```rust
use ashlar::{LodCell, LodPolicy};

let mut ladder = LodPolicy::ladder();
// The far level as one batch per binding for every 80 m of the building.
ladder[2].cell = Some(LodCell::Side(80.0));
// Or the whole building as one cell, a skyline:
// ladder[2].cell = Some(LodCell::Whole);
```

In RON, `cell: Some(Side(80.0))` or `cell: Some(Whole)`;
a ladder written without the field is read as `None` and draws placed pieces as it always did.
A side that is zero, negative, NaN or infinite is refused by `bake` before it meshes anything.

A piece is never split: it belongs to the cell its centre falls in.
Each cell is drawn about the centre of its bounds, so its band is measured to the cell,
and two levels concatenated at the same cell size draw each cell about the same point.
A cell has no storey, so a storey cut does not reach into a concatenated level.

**The handoff overlaps.** A placed piece's band is measured to its instance and its cell's to the cell's centre,
so on their own the two would leave a piece on the far side of its cell drawn by neither for a few metres.
`AshlarPlugin` therefore keeps each piece drawn until its cell is sure to be:
the piece's band runs on by its distance to the cell's centre, plus one crossfade margin.
Two batches drawn about two points cannot dither into each other,
so the margin lets the cell finish fading in before the piece starts fading out.
Across that extra stretch both draw, the same surface twice, never nothing.
Keep the cell small against the distance its level starts at:
a half-diagonal under a tenth of that distance (a side of about 35 m for a level from 250 m)
overlaps no more than the crossfade already does.
A skyline, one cell for a whole building, is best drawn on its own rather than handed over to from the pieces.

**A skyline still carries its colliders.** `bake` puts level zero's collision proxies and portals in every file,
and `AshlarPlugin` spawns an `AshlarCollider` entity per proxy per instance whatever the levels are.
For a file meant to be a few entities, clear them before writing it:

```rust
let whole = LodPolicy { cell: Some(LodCell::Whole), ..LodPolicy::default() };
let mut skyline = ashlar_manifold::bake(&city, &[whole], &mesher)?;
skyline.part_colliders.clear();
skyline.part_portals.clear();
let bytes = skyline.write()?;
```

**What it costs is instancing.** A placed piece shares its part's mesh with every other copy of the part;
a concatenated batch is unique geometry.
So in a concatenated level every triangle drawn is a triangle stored:
in the file, in the upload, and in GPU memory, at about 48 bytes a vertex.
A far level of a few hundred thousand triangles across a city is tens of megabytes where the placed level shared most of it.
That is the right trade for a far level, where the triangles are few and the entities are what costs,
and the wrong one for a near level of a repeated kit.
`LodPolicy::ladder()` sets no cell: where to spend the memory is yours to decide.
ADR 0006's amendment of 2026-09-28 has the design.

`AshlarPlugin::crossfade` is the fraction of a boundary's distance two levels blend over,
a tenth by default.

### Stand-ins and their shadows

A recipe's `StandIn` draws one element or placement past a feature size in place of several
([the recipes guide](recipes.md#stand-ins) has the rules).
The showcase's city towers each place one stand-in at level 2 for their storeys, roofs, lobby, crown and topper,
which takes the metropolis from 9,997 pieces at level 2 to 1,611, and a building's stand-in to three to six pieces.
The plugin hands over to a stand-in the way it hands over to a cell:
each piece it replaces runs on by its distance to the farthest stand-in piece, plus one crossfade margin,
so the replaced storeys fade only once the shell is whole.

Shadows need one more step.
The sun's shadow maps draw every caster in reach of the camera,
so without help a city's towers cast storey by storey far past where their storeys are drawn.
A stand-in marked `casting_shadow` in its recipe is a closed shell that casts nearly the same shadow in a few pieces.
Give the plugin a render layer for those shadows, and give the sun that layer as well as its own:

```rust
use ashlar_bevy::prelude::AshlarPlugin;
use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;

const STAND_IN_SHADOWS: usize = 7;

fn plugin() -> AshlarPlugin {
    AshlarPlugin { stand_in_shadows: Some(STAND_IN_SHADOWS), ..AshlarPlugin::default() }
}

fn sun(mut commands: Commands) {
    commands.spawn((
        DirectionalLight { shadow_maps_enabled: true, ..default() },
        RenderLayers::from_layers(&[0, STAND_IN_SHADOWS]),
    ));
}
```

Each casting stand-in's pieces at the first level that draws it are spawned once more as an `AshlarShadowCaster`,
on that layer only, with no band, and nothing it replaces casts at any level.
No camera may render the layer, or the copies are seen.
A stand-in drawn only inside a merged group or a cell has no piece of its own to copy, so its placements cast as drawn.
The cost is what the shell leaves out: fins and reveals no longer shade their own facade,
and a room behind a window is inside the shell and in its shadow.
Measured natively on the metropolis by day (RTX 4090), the sun's cascades drew 5,208 casters instead of 20,818 in the overview,
and a day frame cost what a night frame does.

## Streaming a world

A world is one entity.
Spawn an `AshlarWorld` with the manifest and a material library, and mark what the world streams around:

```rust
use ashlar_bevy::prelude::{
    AshlarWorld, WorldAssetRetention, WorldFarRing, WorldManifestAsset, WorldStreamOrigin,
};
use bevy::prelude::*;

fn spawn_world(mut commands: Commands, server: Res<AssetServer>) {
    let manifest: Handle<WorldManifestAsset> = server.load("world/manifest.world.ron");
    commands.spawn((
        Name::new("settlement"),
        AshlarWorld::new(manifest, server.load("materials/library.materials.ron"))
            .with_retention(WorldAssetRetention::Everything)
            .with_far_ring(WorldFarRing::new(300.0)),
    ));
    commands.spawn((WorldStreamOrigin, Transform::default())); // the player
}
```

A world whose content step placed strata needs one more plugin to draw them, behind a cargo feature:

```toml
ashlar-bevy = { git = "https://github.com/JedimEmO/ashlar", features = ["scatter"] }
```

```rust
use ashlar_bevy::scatter::{ScatterLayerSettings, ScatterPlugin, ScatterSettings};

let mut settings = ScatterSettings::default();
settings.strata.insert("ground-cover".into(), ScatterLayerSettings::ground_cover());
app.add_plugins(ScatterPlugin).insert_resource(settings);
```

`AshlarPlugin` adds none of it, so a game without the feature links no scatter code and loads no scatter file.
The template's settings are `integration_game::scatter::settings(handheld)`:

| | Desktop | `--handheld` |
| --- | --- | --- |
| Grass, every tuft within | 8 m | 5 m |
| Grass, a quarter of the tufts from | 40 m | 22 m |
| Grass ends between | 45 and 75 m | 24 and 40 m |
| Understory and reeds | every plant to 70 m | two fifths of them from 40 m |
| Trees | every tree, its impostor from 150 m | the same |
| Shadows | shrubs cast; grass, ferns and reeds do not | none |

A tile of scatter is one draw a piece in a shadow map, every plant at one level, where a camera's pass draws each plant at its own.
The template sets `settings.handover.dissolve` to 0.04. A plant between two levels is dithered in a fixed screen pattern,
which the temporal resolve does not blend away, so the stretch it dissolves across is short: 1.6 m at 40 m.

`--no-scatter`, or `?scatter=0` on a page, leaves the plugin out.
The station and the metropolis have no strata, and the plugin draws nothing there.

The template waits until the library has loaded before it spawns the world, and loads the raw maps when the compressed copy fails.
[The worlds guide](worlds.md#streaming-it-in-the-game) says how chunks stream, and what the retention and the far ring do.
Two behaviours matter to a game:

- A chunk is spawned hidden and shown on the frame its terrain has spawned, so nothing on it stands in the air.
  A chunk carries `AshlarChunkReady` from then on.
- A far chunk's roots carry `AshlarSpawnBeyond`. They still answer `AshlarColliders` and `AshlarJoints`,
  so a game that builds physics from them must skip those roots, as the template's `colliders.rs` does.

### Holding the screen until it is in

An asset's first spawn creates its materials and starts its maps' loads, which costs a frame of its own.
The template moves every one of those out of play by waiting.
`WorldAssetRetention::Everything` holds every structure and prop file from the start,
and the far ring covers the whole settlement from anywhere in it,
so every template is resolved once before the player moves.

The wait is `hud::Loading`, a resource the template writes every frame. It is ready when all of these hold:

- every file the world holds, and every root's file, has loaded or failed;
- every chunk within the far ring of the player is in the map it is wanted in, near or far, and has `AshlarChunkReady`;
- every root has `AshlarSpawned` or `AshlarFailed`;
- every chunk's scatter has `ScatterChunkBuilt`, where the scatter plugin is on;
- every map of every surface, terrain, impostor and standard material the plugin made has loaded, failed or was never asked for.

A loading screen sits over the view until then, and the headless captures wait on the same test.

The screen waits for one thing more: the render world has no pipeline left to create (`capture::watch_pipelines`).
A piece is not drawn before its pipeline exists, and in a window Bevy creates pipelines in the background.
The settlement asks for several dozen at once, and scatter adds about thirteen.
The screen lifts on the frame the last one is created.

The wait matters when the graphics driver's shader cache is cold.
With a warm cache the settlement's screen lifts between two and three seconds after the game starts;
after a shader changes, the next run compiles it again and takes several seconds longer.
A browser compiles every shader on a first visit, and that has not been measured.
Without the wait the player would walk for those seconds before the grass came in,
so the screen says `Loading the settlement: its shaders` and stays.

A headless still pays more, because a capture compiles each pipeline before the frame that needs it, one after another.
[ADR 0037](../adr/0037-a-landscape.md) has the figures as they were measured.

## Walking on it without a physics engine

The plugin gives a game every collider it needs and no engine to run them.
Every static proxy of a building is an `AshlarCollider` in `AshlarColliders::parts`, in the root's frame.
A prop's or a terrain chunk's own colliders are `AshlarColliders::root`.
A door's proxies are `AshlarJointColliders`, on the joint entity, in the joint's frame.
A game with an engine builds its colliders from those and is done.

A game without one needs a ground to stand on, and `ashlar` answers that:
`PropCollider::height_at(x, z)` and `normal_at(x, z)` read a terrain chunk's `HeightField` on the triangle level 0 draws,
in prop-space metres.
So the answer is the surface the chunk draws, and not a blend of the four corners of a cell.

The template's answer to the rest is `examples/integration-game/src/walk.rs`,
a kinematic capsule with no `App` in it, so a test can drive it over cooked files.
`CollisionWorld` holds shapes in the world frame, `CollisionWorld::add_cooked` files a cooked building's proxies,
and `Walker::step(&mut self, world, input, dt, settings)` moves a capsule through them.
`colliders.rs` is the adapter that feeds it from the ECS:
a root that has spawned adds its proxies once, a root of a far chunk adds nothing,
the proxies of every joint within 8 m of the walker are placed again each frame,
and an element's proxy leaves when `AshlarBroken` says it has.

The defaults, in `WalkerSettings`:

| Setting | Default |
| --- | --- |
| Radius, height, eye | 0.30 m, 1.80 m, 1.65 m above the feet |
| Walk, run | 2 m/s, 5 m/s |
| Step height | 0.40 m |
| Gravity, jump height | 13 m/s², 0.95 m |
| Coyote time, jump buffer | 0.12 s, 0.10 s |
| Ground acceleration, friction | 30 m/s², 40 m/s² |
| Air acceleration, airborne step-ups | 3 m/s², 1 |
| Steepest ground | 50° |
| Snap down | 0.25 m |
| A sphere that does not block | under 0.75 m |

The rules are few, and each is an approximation:

- Ground is the terrain under the capsule's centre, or a hull face within 50° of up. A steeper convex face is a wall.
  On a 30° bank the downhill rim of the capsule dips about 0.17 m into the slope.
- A wall pushes the capsule out straight across, so a walker slides along it and never climbs it, however fast it runs.
- A riser up to the step height is stepped onto, met square or at an angle, and a walker that was on the ground follows a stair down.
- A cliff is the convex hull of its mesh, so its overhangs are filled.
- A shrub or a fern, a sphere under 0.75 m, does not block; a trunk does.
  The settlement's trees, shrubs, ferns, reeds and grass are scattered instances with no entity.
  `collect_scatter`, in `examples/integration-game/src/colliders.rs`, puts the solid of each plant within 96 m of the walker in the collision world, from `ScatterIndex::near`, and takes a felled tree's out. Grass and reeds have none.
- A river is terrain, and a walker wades it.
- A walker with no ground under it waits where it is, so a chunk still streaming in never drops it through the world.
  A fence set from the manifest keeps it from leaving the chunks, where a jump would hang in the air.
- A walker jumps 0.95 m and may step up one riser before it lands, once per airborne spell, so its reach is 1.35 m.
  It may jump for 0.12 s after leaving an edge, and a press up to 0.10 s before landing is kept.
  Its speed carries from step to step, so it starts and stops over a few frames, and in the air it steers but cannot turn round.
- `CollisionWorld::cast_ray(from, direction, max)` returns the first shape or terrain a ray meets as a `RayHit`: its distance, point, normal, owner, `(instance, element)` and whether it was static, moving or terrain.

`Walker::events` says what the last step did: how far it lifted, the speed it landed at, and whether it jumped.
`view.rs` reads the lift to glide the eye up a stair, and a game reads the rest for its own feel.

There is no crouching and no swimming.
`walk.rs` has tests for each rule, and `tools/web-probe/tests/slice_walk.rs` runs the walker over the cooked settlement:
from the spawn to the keep gate, across the bridge, through both doors and up the cottage's stair.

## Doors

A door is any joint that can shut, a hinge or a slider.
A rotor, the windmill's sails, and a swing, a banner, are never one, because they have nothing to open.
With the play layer, `E` acts on the door the crosshair is on, and a gate's two leaves swing together (see "Playing it" below).
Without it, `doors.rs` is the fallback: `E` toggles the nearest door within 2.5 m of the camera, with `AshlarJoint::toggle`, and the HUD names it.

The driver in `ashlar-bevy` moves the joint to its target, and the door's proxies are moving shapes in the collision world,
so the doorway is passable the moment the leaf has moved out of it.
A shut door shuts its portals, so the culler hides the rooms behind it.
Joints start where `Joint::initial` puts them: the timber cottage's doors shut and the keep's gate leaves open.

A door in a `Floorplan`, and every door a generated house's `HouseDress` gives a leaf, is a hinge with the door's id, a leaf and its iron on it, and a collider that moves with it.
The hinge closes the doorway's portal while the leaf is shut, and the leaf swings into the room the plan names and stops short of the wall at the end of the run.
The village's inner leaves spawn open at 1.45 rad, which is `HouseDress::inner_open`, and the street door and a bath's door spawn shut.
The leaf is level 0 only; from level 1 an exterior door's shut stand-in takes the doorway, and a plan's `door_slot` gives it the leaf's paint.

## Windows and glass

A window you can see through is a material with a `glazing` profile.
Bind `library:window-glass`, or a definition of your own that sets `glazing`, to the slot a pane wears,
and the pane is drawn blended over whatever is behind it, from both sides, with a little reflection of its own and no shadow.
It copies nothing of the frame and needs no `Hdr`, so it draws on any camera, where stained glass needs `Hdr` and a copy of the frame per window.

The profile has five fields.
`tint` is the colour the pane passes, `opacity` the share of the view behind that the pane's own lit colour covers (above 0 and at most 0.6),
`reflectance` the Fresnel reflectance at normal incidence, 0.04 for glass, and `glow` and `glow_from` a radiance the pane adds past that many metres.
The pane's own colour matters as much as its opacity: a near-white base at 12 per cent read as frosted glass in full sun,
so `library:window-glass` carries a base colour of 0.3 under its smudges (`ashlar_material::stdlib::WINDOW_GLASS_COLOUR`).
A glazed definition cannot also be stained glass, water, interior mapped, window lit, a splat, strands, a mask or transmissive,
and the validation error names `glazing` when it is.

Level 1 drops a building's interior, and a clear pane there would look into an empty shell.
So a glazed window needs a far twin.
Call `Floorplan::far_glass_slot` and every glazed window of the plan gets a pane in that slot that stands in from level 1 until the opening closes;
a generated lot asks for it with `HouseDress::far_glass`.
Bind the slot to an interior-mapped definition, as the template binds `glass_far` to `showcase:house-glass-far`.
The glow starts at `glow_from`, which is 40 m for the library's pane, so a window lit by a real lamp hands over to a glowing one before the far pane takes it at 60 m.

Choose by who can reach the window.
A pane a player can stand at is glazing, because the room behind it is a real room.
A pane on a tower 200 m away has no room behind it and wants the interior mapping, which paints one.

Three limits follow from it being a blended draw.
Panes sort by their piece's origin, so two panes seen one through the other can come out in the wrong order by a small share of a pixel.
There is no refraction and no blur, and a pane casts no shadow, so the sun reaches the floor through it.
And a game that adds a material with `add_material` and no `AntiTilingPlugin` gets the standard material and an opaque pane;
`AshlarPlugin` adds the plugin, so cooked buildings are fine.

The room behind a pane has to be drawn.
A window cutter publishes a portal, and the culler walks from the outdoors through it into the room, so a room seen through a window stays drawn.
It tests a room with an outline as a prism and not as its box, so a camera standing in the notch of an L-shaped room is outside it.

## Light indoors

The sun's shadow and the sky's light stop at a building's walls, so a room you stand in is lit by its own fixtures, or by nothing.
Left like that it reads as an office: one lamp, no soft light in a corner, no crease where a wall meets the floor.
Two things fix it, and they live in different places.

`ashlar-bevy` has the bounce.
`AshlarInteriorLight` is a resource whose `bounce` is a linear colour in cd/m² that the surface shader adds wherever the sky is shut out,
in proportion to how shut out it is, times the surface's albedo and its occlusion.
A wall in the open takes none of it, and `AshlarInteriorLight::default()` adds nothing, so a game that never inserts the resource draws as before.
The same resource has `window_glow`, which multiplies every glazing's far glow and every interior-mapped pane's emission, and `mapped_room_light`,
which multiplies the light a virtual room takes from the scene.
Write it as the day goes round and in coarse steps, because a new value re-prepares every surface material.

The game has the lamps.
`ashlar-bevy` has no lights, because what a lamp looks like and how many a frame can afford are a game's choices.
The template's are in `examples/integration-game/src/lights.rs` and `fixtures.rs`; copy or replace them, since nothing else in the slice depends on them.

`fixtures(instances, spaces)` reads a building's cooked furniture ids and its rooms and says where each light goes.
A pendant is lit at its bulb, the origin of the part, so a stair room's light is under its pendant and not at the hub.
A hearth, a range and a candle are lit at the fire or the flame, a fixed offset in the part's frame.
A room with no pendant gets a lamp under its ceiling, and a window, a portal with a room on one side and the outside on the other, gets a cone of daylight into its room.
`lights.rs` hangs one light per fixture, and `LampLook` says how each kind shines: spot or point, colour, lumens by day and by night, and flicker.
In `soft` and `heavy` a pendant is a downward spot with its shadow's near plane at 0.30 m, inside the shade, so the shade casts no disc on the ceiling.
A spot does not light the ceiling it hangs from, and the bounce does.

Each frame the lights are ranked by the camera's distance to their room's box, and the nearest within `RoomLights::reach` (40 m) are drawn, under a cap for each kind.
`RoomLights::default()` gives 28 (12 pendants and lamps, 3 fires, 3 candles, 10 windows), in the browser as natively.
There are three shadow units, a spot costing one and a point light three.

A light with no shadow lights through walls and floors, and a range cut to the partition is no answer, since a bulb hangs 2.15 m over its floor and 1.2 to 1.8 m from the next room.
So `rank_lights` keeps a light in its room by rules:

- A pendant's range ends 1.4 times the way to its room's far corner and 0.5 m past it, kept to 3 to 7 m, and short of the floor of a room under it.
- The fixtures of a room the portals do not let the camera see are off, from inside a house and from the street.
- Inside a house, the lamps of its other storeys are off, but for the stair's.
- The pendants of the camera's room, then of the rooms it sees, nearest first, cast shadows, from outside too.
- Every light without a shadow outside the camera's room stops 0.05 m short of every room the camera sees but its own, the camera's room among them, and goes off if that leaves it under half a metre.
  The lights of the camera's own room are never cut, so turning in a room changes none of them. A cut eases with `lights::CUT_SECONDS` (0.25 s), and a room that leaves the view keeps cutting for `lights::CUT_HOLD` (1 s).

So two rooms seen at once do not light each other through their wall, except that a candle by a partition lights a little of the room seen through the door beside it, and a seen room's far corner can be darker than its lamp's own pool would make it.
An unshadowed pendant upstairs still lights the walls of the room below through its ceiling, because a range short of that ceiling would leave its own floor out of range.
On a temporal lens a shadowed spot is soft: `lights::SoftLamps` holds the look's lamp radius, and `rank_lights` puts `AshlarSoftShadow::lamp` on a spot while it casts.

A sunlit facade takes thousands of lux and a room under its lamp a few hundred, so the exposure eases too.
While the camera is in a room (a prism test with 0.1 m of hysteresis) `Exposure` eases down by the look's `LampLook::open_ev`, 2.0 EV by day and 1.6 by night in `soft`, and back up on stepping out.
`lights::ADAPT_SECONDS` gives the time constants, 0.35 s stepping out into the light and 0.9 s stepping into a room.
Those figures were tuned against stills; they are not a photometric model.

Natively one spot shadow cost about 0.8 to 1.0 ms and two about 1.7 ms, in the harness at 1280 by 800; three at once were not measured,
and neither was any of it in a browser.

## Looks

A look is everything the camera and the lamps do to the picture, and the template carries three in `look.rs`.
`F4` steps through `plain`, `soft` and `heavy`, and `--look NAME` starts in one; `soft` is the default.

`plain` is the old tone with the faults fixed, and it is what to judge the others against.
`soft` is `TonyMcMapface` with a slight warm grade, a halo round what is bright, a trace of grain, a vignette, haze that takes the far end of the village,
and warm lamps in pools with a bounce of 4000 K by day and 2700 K by night.
`heavy` is the same pushed further, on `AgX`: darker rooms, a thicker haze by night and in a storm, more grain and a fringe you can see at the corners.
By day outdoors it keeps the street's colour and contrast, with a day mist thinner than `soft`'s.
Its grade has one saturation for shadows, midtones and highlights, because Bevy draws the edge between sections that differ as a hard oval round a lamp's haze.
A `Look` holds the tonemapper, the grade, the bloom for day and night, the `AshlarFilm`, the haze gains, `ibl_gain`, the ambient, the bounce, `mapped_room_light` and the `LampLook`.
A game with its own look copies `look.rs`, writes its own `Look`s and keeps the systems that dress the camera and write `AshlarInteriorLight`.

The grain and the vignette are `AshlarFilm`, a component on a camera that `AshlarPlugin` draws.
`AshlarFilm::new(grain, grain_size, vignette, vignette_from)` takes the grain as a share of each pixel's value, the size of a grain in pixels, and the vignette's darkening and the radius where it starts.
`AshlarFilm::OFF` does nothing, and leaving it on the camera costs one pass and keeps the render graph the same when a look changes.
`with_fringe(f)` parts red and blue toward the corners; the pass runs after the tonemapper, so the numbers act on the picture as it is shown.

### The lens in each look

`Look::lens` is a `LensLook`: the camera's `AshlarLens`, the sun's softness as a multiple of `SUN_PENUMBRA`, a shadowed spot's radius and the bloom's sideways stretch.

| | `plain` | `soft` | `heavy` | handheld |
| --- | --- | --- | --- | --- |
| temporal resolve | on | on | on | off, FXAA |
| sun penumbra (× `SUN_PENUMBRA`) | 1.0 | 1.6 | 2.2 | hard |
| shadowed spot radius | hard (it hangs point lights) | 0.06 m | 0.09 m | hard |
| `AshlarDepthOfField` | `OFF` | `new(0.0025, 0.006)` | `new(0.005, 0.012)` | `OFF` |
| film fringe | 0 | 0.0016 | 0.004 | the look's |
| bloom stretch | 1.0 | 1.0 | 1.25 | the look's |

`dress_camera` inserts the lens, takes `Fxaa` off while the lens is temporal and puts it on otherwise, so the look and not `spawn_view_in` decides the antialiasing.
`look::lens_for(look, parts, handheld)` is the lens a camera gets: the look's, less the parts the run leaves out, and on the handheld tier `AshlarLens::OFF` with hard shadows.
`light_sky` puts `AshlarSoftShadow::sun` on the sun while the lens is temporal and the sun casts, widened in a storm by `storm_softness(level)`, `1 + 5 × smoothstep(0.15, 0.8, level)`, so six times at 0.8, where the shadow goes.
A soft shadow is noise without the resolve, which is why it goes with `temporal`.

Focus is the crosshair's.
`view::aim_focus` casts the crosshair's ray against `Collisions`, shapes and terrain, to `FOCUS_REACH` (80 m), and writes `AshlarFocus::distance`, or 80 m on a miss.
It puts `AshlarLensSettle` on the camera while no player is controlled or one is flying, so a still or a cut focuses at once.
The play layer's `aim` writes `AshlarFocus::hold` with the distance to what the crosshair targets, so what you use is the sharpest thing in view; delete `src/play/` and the focus stays on the crosshair.

`--lens` picks what a run draws: `all` (the default), `none` (the frame without any of it), or a list of `temporal`, `shadows`, `focus` and `film`.
`--lens none` is the A/B: `just slice-cost lens` times five shots with it and without it.
`just slice-tour lens` takes the lens's own stills and the ones that show it in all three looks into `target/slice/lens`, with a `<still>.compare.png` for each:
`focus-near` and `focus-far` for depth of field, `exposure-window` and `exposure-doorway` for the exposure, `overcast` for a half storm, and `rooms-together-night` for the lamp rule.

One thing to know about the pictures:
`soft` lifts the night outdoors above `plain`, because `TonyMcMapface` keeps the darks that ACES Fitted crushes; it reads as moonlit, and `ambient` or the shadow lift is the knob if you want it black.

`just slice-tour looks` takes the tour in all three, `<still>@<look>.png` and a `<still>.compare.png` with the three side by side, into `target/slice/looks`.
`just slice-tour looks --shots stone-kitchen,green` takes only those.

## Fire, smoke, dust and haze

The library draws haze and simulates particles; the game decides where they are and what they look like.
[The adapter guide](bevy-adapter.md#the-clock-haze-and-particles) has what each type does, and the template's `src/air.rs` is the worked example.

An effect placed by hand is one entity:

```rust
commands.spawn((
    AshlarEmitter::new(smoke(), 0x6b65_6570).with_distances(300.0, 320.0),
    Transform::from_translation(Vec3::from_array(landmarks::KEEP_CHIMNEY)),
));
```

`smoke()` here is the game's own `AshlarEffect`.
The library ships no presets, because what a fire looks like is the game's art, and an effect is plain data a game keeps beside its looks.
The template keeps six in `air::preset`: a hearth's flames and its sparks, a range's flames, a candle, chimney smoke and dust.
The seed decides every random number, so give each emitter a seed from its name and not from the order things spawned in; the template hashes the placement's id.

Most effects come from cooked data, the way the room lights do.
`air::effects(instances, spaces)` is a pure function of a building's placements and rooms:
a flame and sparks at each hearth, a flame at each range and candle, smoke at each `:chimney-` placement and 0.5 m over each `chimney_pot`, and dust filling each room with a window.
It finds them by the ids the furnisher and the recipes already write, so the content step adds nothing for it,
and the four generated houses carry a chimney stack over each hearth and range for the smoke to leave from.
`air::emitter` turns an effect into an `AshlarEmitter` in a look, by night and in a storm.

Where an emitter hangs decides when it goes.
Fires and candles hang under near roots only, as the lights do; smoke hangs under every root, near and far, since a plume is seen from across the village.
A chunk that leaves takes its emitters, and their slots, with it.
A fire in a room the portals hide is hidden by the rule its light uses, and a candle burns by night only.
Dust goes in the camera's room and the nearest room it sees in the same house, two at most, and none outdoors, so the pool goes where the camera is.

Haze and dust are the look's: `Look::air` is an `AirLook`, and `plain` has neither, so it stays the baseline.
`soft` hazes a house's rooms at 0.035 a metre by day, and the street not at all.
The haze is in an `AshlarHazeBox` fitted to the rooms of the house the camera is in, or of the nearest house within 40 m while it is outdoors (`air::house_box`).
A box round the camera would not do: sunlit air scatters along the whole of a ray, so it turned a window white from indoors and laid a veil over the village outdoors.
Only shadowed lights scatter, so by day the haze shows the sun's beams through windows and doorways,
and by night the cones of the shadowed pendants; a fire glows by its flames and bloom and not in the haze, and the template never marks one.
A storm turns `AshlarParticleWind` from 1.2 m/s to 6 m/s along the trees' wind, so smoke leans and tears, and from storm level 0.8 the sun has no shadow and no beams.

Flames, sparks and smoke are the same in every look, because they are the world.
The flames are unlit and glow by `emissive`; smoke is lit by the sun and the lamps with the sky's fill by day, and dust by the sun and the lamps alone, so it shows in a beam and not in the shade.

`just slice-tour air` takes the air's six stills in all three looks into `target/slice/air`,
and `just slice-cost air` times four shots with the air off and on.
`--air off` takes the haze and every emitter away, for an A/B in a window too.

## Playing it

The slice has a game on top of its walk, and it is separate: `src/play/`, one plugin, `PlayPlugin`.
You look at a thing and a small label names it, press `E` to use it, and read, search, strike and rest.
The controls are in the template's README.

### Reading main.rs

`main.rs` is the whole of the host, and it fits a page.
`options()` reads the command line on a desktop build, and ignores an argument it does not know with a warning.
`Options::headless()` says whether the run renders into an image and exits.
It inserts `SurfaceQuality::HANDHELD` first when asked, because the surface shader is compiled from the first frame.
`add_host_plugins` adds Bevy's plugins: a window and the asset root, or a headless render target for stills.
Then it adds `AshlarPlugin::default()` and `SlicePlugin { headless }`,
which is the world, the walker, the view, the sky, the doors and the debug line.
That is a bare slice.

Between `// play: begin` and `// play: end` the game goes on top.
`PlayPlugin { hud: true }` is added in a window, and in a headless run only for `--play-tour`, so the slice's own stills draw what they always drew.
`--play-tour DIR` adds `play::stills::plugin` and takes its captures from `play::stills::captures(DIR)` in place of the slice's.
After the block, `capture::plugin` is added when there is anything to capture, and a headless run with nothing to capture logs an error and exits.

The block is the whole of the deletion.
Delete `src/play/`, `pub mod play;` in `lib.rs`, the block in `main.rs`, and `tests/play.rs` and `tests/hud.rs`, which drive the layer,
and what is left builds and walks, with `E` on the nearest door.
`the_play_layer_is_named_only_in_its_block` in `tests/play.rs` reads the sources and fails if anything outside the block names the layer, so the deletion stays true.

### What the layer does

The walker knows nothing of it.
It talks to the walker through `WalkerGate` (freeze it, refuse a jump), `MouseLook` (whether the cursor is captured, and the mouse's speed) and `Walker::events`.
Each frame, after the walker has stepped and the view has moved, four sets run in order: `PlaySet::Aim`, `Act`, `Tick` and `Show`.

- `aim` casts a ray from the camera to 2.6 m against the collision world and resolves what it hits into a `Thing`.
  It uses the collision proxies and not the render meshes, because pieces are merged per material slot and a mesh does not map to an element.
  A shut door is a moving shape, so it hides what is behind it.
- `E` does what the `Thing` says: open or close a door, unlock it with the key, open a container's panel, read a text, take a loose thing.
  The two leaves of a gate swing together, because they share a portal.
  A chest whose lid is on a joint opens its lid with its panel, and `shut_lid` shuts it when the panel closes.
- A left click strikes a breakable within 2 m.
  A crate takes two strikes and the loose wall five, and the last one writes `AshlarBreak`.
  The shards fly, bounce once and come to rest on what a ray down from their centre meets; they do not collide with each other.
- Jumps spend fatigue, and `Z` held rests: the day runs an hour a second and fatigue fills.
- `Tab` opens what you carry, and any panel frees the mouse and freezes the walker without pausing the world.

### How a thing gets its name

A cooked file carries a structure's asset path, instance ids, element ids and joint ids.
That is all the layer reads.
A structure is named by its asset's file stem, so `timber-cottage`, and a thing by `(instance, element)` or `(instance, joint)`.
`TABLE` in `play/things.rs` names the slice's own, such as the cottage's hall chest and the keep gate, and gives each its use and its contents.
Rules name the rest: any hinge or slider is a door, but a joint called `lid` is the chest under it, any `chest_body` is a chest, and any element the plugin reports as breakable can be struck.
So a door or a chest from your own recipes works with no row, and a row is only for a name, a lock, a book or fixed contents.

A loose thing is named by its root, not by an element.
A hit whose owner root carries `AshlarThing` is named by its kind;
if the kind is in `TAKE` in `play/taking.rs` (a book, a cup, a bowl, a plate, a jug, a tankard) it can be taken, and one tagged `readable`, the open journal, is read instead.
`E` despawns the thing's root, puts the item in the inventory and writes `"<structure>@<x>,<z>/<thing id>"` into `Taken`.
When the house streams out and back, every thing is spawned again, and `forget_taken`, which runs after `AshlarSystems::Spawn`, despawns each one `Taken` holds before its pieces exist.
That is the whole of "takeable": a table of kinds in the game, and the library's stable ids.

State is keyed by placement, `"<structure>@<x>,<z>/<instance>"`, where the position is the root's, rounded to the metre.
One structure placed twice keeps two chests.
If you place one asset twice within a metre, the key cannot tell the two apart; that is the case for an `AshlarPlacement` in the library, which does not exist yet.
What a game would save lives in seven resources: `Inventory`, `Containers`, `Locks`, `Broken`, `Fatigue`, `DayCycle` and `Taken`.
Nothing saves them.

The keep starts locked.
The key is in the cottage's chamber chest, and a book on the cottage's landing shelf says so.

### Why there is no sound

`view::Footfall` and `play::Say` are written on every footfall and every use, for an audio module to hang a sound on.
The template has none.
Bevy's audio is available without a new dependency, but a footstep or a creak made from noise has to be tuned by ear, and a toy sound feels worse than silence.
A browser also starts audio only after a gesture.

## Sky and weather

`DayCycle` runs a day in 24 minutes from 10:00, and rewrites `AshlarAtmosphere` from the clock every frame.
`T` pauses it, `[` and `]` move it an hour, and `N` jumps between noon and 23:00.
The moon is the sun's mirror, and a lamp's own mesh is emissive; the lights in the rooms are under "Light indoors" above.
The slice spawns no fill light. The sky's light indoors is the sky gate's business, and outdoors it is the environment map,
whose intensity the look sets from `AshlarAtmosphere::environment_illuminance` times its `ibl_gain`; the sun is `key_illuminance` times a storm gain.

`R` brings a storm in over twenty seconds, and out again.
The storm is the sky clouding over, the fog thickening, the wind rising and every surface wetting through `AshlarWetness`.
The grass leans in the same wind as the trees: scatter's vertex stage calls the surface shader's wind.
A wet surface that lies level is glossier seen at a grazing angle, so a wet road streaks a lamp toward the eye.
Rain is the template's own: one particle emitter of streaks kept ahead of the camera, in `air.rs`.

Clouds and fog follow the storm's level continuously, since they are one material and one camera.
Wetness and wind are written in sixteenths of the storm and at most four times a second.
A change to either rewrites every surface material asset, which re-prepares each one's bind group,
so a storm that moved them every frame would hitch every frame.
A whole storm rewrites them sixteen times.
The indoor light follows the same rule, in 32nds of the night and of the storm.
The sun casts no shadow from storm level 0.8, where its key is about a twentieth of a clear sun.

## A second place: the station

The template walks three places, and this section is about the second.
The settlement is a river valley under a day and a storm; the station is a deck of pressure sections under a sky of stars, with no ground and no weather.
Its fifth section, the arboretum, holds a garden under a glazed dome, and that garden is a small world of its own set down in the hull's chunk; [Worlds](worlds.md#a-garden-inside-a-hull) says how.
A place is a content module and a switch, not a crate, so a game with two worlds copies the pattern and not a framework.

```sh
just station
```

That cooks the station with `integration-content -- --place station`, which writes under `assets/station/` and leaves the settlement alone, then opens the game with `--place station`.
The tree is the settlement's, one level down: `station/world/manifest.world.ron`, `station/world/structures/<key>.ashlar`, `station/world/things/` for the loose files, and `station/materials`, `station/materials-bc` and `station/materials-astc` for the maps.
`just station-tour` takes the station's 30 stills, and `just station-look station-cabin` retakes a few beside their accepted ones; the other recipes are in the justfile.
A browser has no command line, so a browser build takes its place when it is compiled, from `ASHLAR_PLACE=station`; `cargo check --target wasm32-unknown-unknown -p integration-game` builds with it, and nobody has run that page.

What differs between the places is small.
`Place` in `src/place.rs` says where the manifest and the maps are, where the player starts and which stills the tour takes.
The walker, the looks, the capture and the play layer are the same code, and every station path in them is behind `Place::Station`, so the settlement's stills do not change.

### What the station needs from a world

A manifest needs a `terrain_asset` for each chunk, and any cooked file will do.
The station's is `station-hull`, a building of roof and belly plates that seals the sections and is the chunk's ground.
The walker lands through a height field, and a hull has none, so `landing` puts the feet down on a deck once a static shape stands in the column from 0.5 m under it to 5 cm over it.
`Place::spawn` gives the deck's height with the spawn, which is what asks for that landing.
A hull also needs colliders of its own: a `Floorplan` gives a room a 2 cm ceiling with no proxy, so the hull's roof elements carry a `Collision::Bounds`, and so does a viewport's liner.
Without them a chain of jumps from a counter puts the head above the ceiling, and `station_jump` in `tools/web-probe` is the test that finds it.

### Lights from ids

The station has no ambient light and no sun in its rooms, so everything a room shows is a fixture, read from instance ids as a house's lamps are.
The sun does come through the arboretum's glazing, which casts no shadow:

| Id starts | Fixture |
| --- | --- |
| `light-strip-` | A strip in a ceiling chamfer, tipped towards the room's centre line |
| `light-panel-` | A ceiling panel pointing down |
| `light-glow-` | A screen's or a console's glow |
| `light-glow-hydro-` | A grow light over a rack |
| `light-canopy-` | A grow lamp hung under a garden's dome, pointing down |
| `light-guide-` | A floor guide |
| `light-lamp-` | A cabin's reading lamp |

A viewport is a window, and gives planetshine.
The ship's clock is the day: from 22:00 to 06:00 the strips fall to a fifth and turn amber, and the guides come on.
A strip's range ends just past where its cone leaves its room, so it does not light the room next door, and Bevy fades a light to nothing at its range.
In the station the camera's clusters have a fixed far plane of 48 m, because with Bevy's default a room whose only drawn light reaches under 5 m is not lit by it.

### Devices

A device is a joint or an id the play layer already reads, and `play/station.rs` adds three rules.
`E` on the airlock's panel cycles it: it shuts the open door, holds both shut for four seconds with a pulsing beacon and a puff from each vent, then opens the other door, and no frame has both open.
A breaker on engineering's wall is a hinge whose position is `StationPower`, and with it thrown the strips, panels, grow lights and lamps go dark and the guides burn red.
The bridge bulkhead is locked to `keycard-bridge`, and a console named `console-{room}-{n}` opens a text.
A sliding door needs nothing of the library: a kit part with slider joints whose `closes` names the doorway's portal, stood in a plain doorway.

## In the browser

A game built for the browser runs on WebGPU, and it draws the frame it draws natively.
Name bevy's `webgpu` feature and leave out the GL backend's, which Bevy's `default` features bring through `default_platform`,
so a browser build writes its feature list out; `examples/integration-game/Cargo.toml` has one.
With both, WebGPU wins at run time and the GL backend is compiled into the module for nothing.

What a browser can offer is smaller than a desktop.
WebGPU guarantees 16 sampled and 4 storage textures per shader stage, and ashlar's full frame needs more:
a wall beside an environment map, SSAO and a depth and normal prepass samples 18 textures,
and Bevy's SSAO and environment-map filter want 5 and 6 storage textures.
`ashlar_bevy::browser::BROWSER_LIMITS` is the floor: WebGPU's guaranteed limits with 24 sampled and 8 storage textures per stage.
Every pipeline the plugin builds fits it, and `just webgpu` holds that on wgpu's noop device.
A camera without SSAO, with no normal prepass and no multisampling, such as the web demo's handheld tier, fits `HANDHELD_LIMITS`, the guaranteed limits unchanged.
The haze and the particles are held there too: Bevy's volumetric pipeline on a hazed camera, the particle compute pipeline and every particle draw variant fit the floor,
and the particle pipelines fit `HANDHELD_LIMITS`.
A phone tier inserts `AshlarParticleBudget::HANDHELD`, an eighth of the pool, and draws no haze, since it has no sun shadow map for the haze to scatter.

Limits are half of it. Bevy's bloom draws into an `Rg11b10Ufloat` texture and its SSAO filters a 32-bit float depth,
so the full frame also needs the optional features `rg11b10ufloat-renderable` and `float32-filterable` (`FLOOR_FEATURES`), and the handheld one the first (`HANDHELD_FEATURES`).
Without one, a texture is refused in the browser and Bevy quits.
Bevy's compute filter for an environment map wants 6 storage textures, so a camera held to `HANDHELD_LIMITS` cannot use `GeneratedEnvironmentMapLight`;
`ashlar_bevy::browser::prefiltered_environment_light(&mut images, &cubemap, intensity)` filters a six-layer `Rgba16Float` cubemap on the CPU into the `EnvironmentMapLight` that pass would make.
It is a few million sums, once, and the demo calls it for its two skies on the handheld tier.

A browser below the floor should see a page that says so, and not a panic.
`crates/ashlar-bevy/web/webgpu-check.mjs` is that check, as a Trunk initializer on the rust link:

```html
<meta name="ashlar-webgpu" content="full" />
<link data-trunk rel="rust" data-bin="integration-game" data-cargo-profile="release" data-wasm-opt="z"
      data-initializer="../../crates/ashlar-bevy/web/webgpu-check.mjs" />
```

Trunk's loader imports the initializer before it fetches the module, and the check runs during that import.
It asks for a secure context, `navigator.gpu`, an adapter and the limits and features of the floor the meta names,
and when one fails it writes `<div id="ashlar-webgpu-message">` over the canvas and throws, so Bevy never starts.
Style that element in the page; the template's `index.html` and the web demo's show it centred on the page's background.
`content="full handheld"` adds the phone floor: the web demo's page applies it for `?quality=handheld`, or on a touch screen with no quality asked,
and offers that link, your address with `quality=handheld` set, when the full floor fails and the handheld one would pass.
Copy the script with the page, and keep its `FLOOR` and `FEATURES` lines equal to the Rust constants; `the_page_check_demands_the_floor` holds the library's copy to them.

WebGPU runs only in a secure context: a page over HTTPS, or from `localhost`.
`just serve slice` serves `target/slice/dist` on port 8081, and `http://localhost:8081/` works; a LAN address over plain HTTP does not.
Chrome on Linux under X11 with an NVIDIA GPU offers no WebGPU adapter without `chrome://flags/#enable-unsafe-webgpu`, or a Wayland session.

`ashlar_bevy::browser::held_to_browser(BROWSER_LIMITS)` holds a native adapter to the floor and to the features a browser can report,
for a game that wants to catch natively what a browser refuses:

```rust
use ashlar_bevy::browser::{BROWSER_LIMITS, held_to_browser};
use bevy::{prelude::*, render::RenderPlugin};

App::new().add_plugins(DefaultPlugins.set(RenderPlugin {
    render_creation: held_to_browser(BROWSER_LIMITS).into(),
    ..default()
}));
```

It keeps one feature a browser never grants, `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`,
because Bevy picks SSAO's storage format from what the adapter says and a device without the feature then refuses it.
So it does not catch a format a browser cannot store or filter; the noop test does.

The template game has a browser build: `index.html` and `Trunk.toml` sit beside it, and
`just slice-web` runs the content step for the settlement and the station with their block-compressed copies and then `trunk build --release` into `target/slice/dist`.
It is the build the project site serves as its demo.
These are the things in the game that differ for the browser:

- The asset root is `assets` beside the page on `wasm32`, and the crate's own `assets` directory natively.
  A browser has no manifest directory, and a `.meta` file would be a request and a 404 for every asset,
  so the asset plugin never checks for one.
- There is no command line, so `options()` reads the page's query string: `?place=station&look=paint` (`src/page.rs`).
- The `paint` look's filter reads its kernel along its sectors' strips, `AshlarPaintTaps::Spokes`, for a fifth of the pass's time.
  It is the one thing the browser's `Tier` draws cheaper (`src/tier.rs`), and `--tier browser` draws it natively.
- The compressed maps load when the adapter samples them, and a copy that fails to load falls back to the raw maps.
  The raw copy stores height as `R16Unorm`, which wgpu's WebGPU backend cannot name;
  on a device without `TEXTURE_FORMAT_16BIT_NORM` the plugin narrows such an image to `R16Float` as it arrives.
  The block-compressed copies carry no height map.
- The module is single-threaded, and the adapter's limits are the floor's or more, which the page check makes sure of.

The slice's module was 63,169,447 bytes raw and 14,327,152 gzipped from `just slice-web` on 2026-11-29,
with the feature list in its `Cargo.toml` and wasm-opt at `-O1`.
On four cores `-O1` took 107 s, `-Os` 440 s and `-Oz` 727 s; `-Oz` left 50,430,362 bytes raw and 14,859,316 gzipped, no smaller on the wire,
and the frame was no shorter with any of them, so the template takes the quick one.
The web demo's module is held under a ceiling in `tools/web-probe/budgets.ron`, with Bevy's features cut down further and its own size-optimised profile;
a game that ships the template to the browser has that choice to make.

`just browser-check` compiles every ashlar shader stage in headless Chrome's own compiler on this machine's GPU,
then draws the slice, with its haze and particles, and three of the web demo's scenes there and reads the console; `docs/guide/testing.md` says how.
It runs by hand, after `just slice-web` and `just site`.

## Doors under a physics engine

`ashlar-bevy` drives its joints itself and depends on no physics crate.
A door opened with `AshlarJoint::open` swings at its speed and stops at its limit, and nothing pushes it.
A game that wants a door a body can push sets `driven = false` on the joint,
puts a dynamic body and a collider built from `AshlarJointColliders` on the joint entity,
and builds the engine's joint between the building's static body and that entity.
From then on the engine writes the joint entity's `Transform`,
and the driver reads `position` back from it, so `is_shut`, the portal culler and `AshlarJointChanged` keep working.

`AshlarJoint::physics()` returns an `AshlarJointPhysics`:
its `kind`, the pivot `anchor` and unit `axis` in the building's frame, the `limits` and a rotor's `motor_speed`.
The joint entity's origin is the pivot while the joint stands at zero.

| `AshlarJointPhysics` | Avian (`avian3d` 0.7) | Rapier (`bevy_rapier3d`) |
| --- | --- | --- |
| `kind: Revolute` (a hinge) | `RevoluteJoint::new(building, door)` | `RevoluteJointBuilder::new(axis)` in an `ImpulseJoint` on the door |
| `kind: Prismatic` (a slider) | `PrismaticJoint::new(building, gate)` | `PrismaticJointBuilder::new(axis)` |
| `kind: Motor` (a rotor) | `RevoluteJoint` `.with_motor(AngularMotor::new(..).with_target_velocity(speed))` | `RevoluteJointBuilder` `.motor_velocity(speed, factor)` |
| `kind: None` (a swing) | nothing; the shader sways it | nothing |
| `anchor` | `.with_local_anchor1(anchor)`, `.with_local_anchor2(Vec3::ZERO)` | `.local_anchor1(anchor)`, `.local_anchor2(Vec3::ZERO)` |
| `axis` | `.with_hinge_axis(..)` / `.with_slider_axis(..)` | the builder's `axis` |
| `limits` | `.with_angle_limits(min, max)` / `.with_limits(min, max)` | `.limits([min, max])` |

The Avian names are checked against `avian3d` 0.7.0's source, and the Rapier builders against `rapier3d` 0.36.1's documentation.
Neither has been run against `physics()` here: the axis each engine expects is in the joint's own frame on the door's side,
which for a turned door is not the building-frame `axis`, and the sign of an engine's angle may not be the joint's.
Treat the table as the field mapping and check one door by hand before trusting it.

## Per-instance overrides

A building may bind a slot with graph parameters of its own:
a hull colour per faction, a wall colour per cottage.

```rust
Instance::new("cottage-0", "village:cottage").binding(
    "wall",
    Binding::new("library:adobe").param("color", ParamValue::Color([0.62, 0.52, 0.40])),
)
```

A file cannot take a parameter at runtime, so the content step resolves each distinct
override into a material of its own before anything bakes.
`ashlar_content::flatten_overrides` keys it by a hash of the parameters,
so the same colour from a hundred buildings is one material and one bake,
and rewrites the buildings to bind it plainly.
`ship` does this for you; a game calling `materials` and `building` separately calls it first.

An override naming a parameter the graph does not have is refused by the export,
with the graph and parameter in the message.

## Iterating

Shipping files is the wrong loop for tuning a material or a facade.
`tools/ashlar-preview` is the authoring tool: it bakes materials from their graphs at registration,
gives every parameter a slider, and reloads a graph library when you save it.
It is a library with a thin binary, so a game registers its own scenes;
[the recipes guide](recipes.md#previewing-your-own-content) shows how,
and the `ashlar-materials` and `ashlar-geometry` skills under `.agents/skills/` are the workflows.

When something looks right in the preview, copy the numbers into the Rust builder,
because that is what the content step bakes.

## Troubleshooting

Every failure lands in `AshlarFailed` on the building's root entity, with the reason.

- **"the building failed to load"** or **"the material library failed to load"**,
  followed by the asset server's reason:
  the content step has not run, wrote somewhere else than the game's asset root,
  or wrote a file this version cannot read. The reader names what it refused.
  A preflight failure names the material and the map or strand set it could not open.
- **"the material library does not dress this building"**, followed by an instance and slot:
  the building binds a key the library does not hold.
  Bake the materials and the buildings from the same definitions, which `ship` does.
- **"binds no graph parameters, so an instance cannot override"**:
  a building with per-instance overrides was baked without `flatten_overrides`.
- **"`world/manifest.world.ron` did not load; run `cargo run --release -p integration-content` first"**,
  and the game exits: the content step has not written the world.
  The same message for `materials/library.materials.ron` means the raw maps are missing.
- **A chunk with buildings and no ground**, and a warning that its terrain failed:
  the terrain file did not load or spawn. The chunk is shown anyway, so its buildings are not hidden with it.
- **Old files beside the new ones**: the content step never deletes a directory it did not write this run.
  After the template stopped writing `buildings/village.ashlar`, a checkout that had run it still held the file.
  `rm -rf examples/integration-game/assets` before the next run gives a clean tree.
- **"names a material graph"**:
  a library with `Surface::Graph` or `Surface::Shader` definitions reached the game.
  The game path draws files; run the definitions through the content step.
- **Black specks in a stained-glass window**, and a log line about a stained pane and a camera without `Hdr`:
  a pane is drawn with Bevy's specular transmission,
  and on a camera that tonemaps in the mesh shader Bevy 0.19 draws it black wherever the frame behind it is black.
  Give the camera `Hdr`.
- **A stained-glass window with nothing seen through it**, and a log line about a camera without `ScreenSpaceTransmission`:
  a camera asks Bevy for the frame behind a pane.
  Give the camera `bevy::pbr::ScreenSpaceTransmission`.

## What it costs

The showcase's content step writes 59 material sets and a file per scene.
The 8 x 8 metropolis meshes at three levels in about a quarter of a second, to a 13 MB file;
much of that is the recipe, which the manifest carries whole.
Materials are the slow half, a few seconds per set at 2048 texels,
which is why `Content::resolution` exists.
`just content` runs it, and `cargo run --example baked -p ashlar-bevy -- metropolis` draws the result.

The template's settlement costs this, measured on the workstation that wrote the budgets:

| | |
| --- | --- |
| Content step, cold, with `--features bc` on three threads | 76.3 s, peak 704 MB |
| The same, replaying the cache | 3.3 s |
| What it writes | 15 terrain chunks, 4 structures and 9 props: about 10.6 MB under `world/`; 46 bound materials; 79.0 MB of maps and impostor atlases across the raw and BC copies |
| One chunk's spawn, the ceilings the budgets hold | near 688 pieces from 43 roots, far 227 pieces; 50 materials; 3.8 MB of files |
| Walking the 246 m route from the spawn to the keep gate | 48.8 s at a run |
| Worst frame hitch along that walk, natively (RTX 4090, Vulkan, 1280 by 800 offscreen) | 5.2 ms, with a 95th-percentile frame of 4.8 ms |

The four houses roughly doubled the worst chunk: its ceilings were 396 near and 152 far pieces before them.
A house is 118 to 284 near pieces and 41 to 104 far as cooked, and 0.56 to 1.12 MB.
The first three rows were measured before the houses; a content step run after them wrote 32 files, 11.9 MB and 66 bound materials, in 72.8 s cold and 13.3 s warm.

Dressing the houses with things grew them again.
The worst near chunk spawns 803 pieces, 40 loose things and 267,152 bytes of thing files, and its ceilings are 884 pieces, 44 things and 293,868 bytes.
A house is up to 127,354 level-0 triangles and 0.86 to 2.52 MB, the stone house the largest and 15 % over the 2.2 MB the design asked for, most of it beds with draped cloth and merged shelves of books.
The step writes 15 loose thing files, 0.3 MB in all, and with `--features bc` ran in 233.9 s with the houses cold and 77 bound materials.
The template's game times its rooms with `--time`; on the four room shots the frame was no slower than before the things, and that comparison cannot resolve less than a millisecond.

The chunk figures are what `slice-stats` counts, headless, and CI holds them.
The hitch is one machine's, which is why `just spikes` is local.
[Testing and CI](testing.md#the-template-settlement) says how each is measured.

The design behind all of this is [ADR 0006](../adr/0006-baked-buildings-and-lod.md)
for buildings and [ADR 0003](../adr/0003-procedural-materials.md) for materials.
