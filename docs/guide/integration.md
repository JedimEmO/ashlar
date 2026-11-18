# Using ashlar in a game

This guide takes a game from nothing to drawing its own buildings,
with levels of detail, collision proxies and rooms, from files it ships.
It is the path the two crates under `examples/integration-content` and
`examples/integration-game` walk, so every step here has code you can run.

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
bevy = "0.19"
```

`ashlar-bevy` pairs with one Bevy release at a time, and this one is Bevy 0.19.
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
    &[("buildings/village.ashlar".to_owned(), village()?)],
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
The template's content step spells the three steps out as `flatten_overrides`,
`write_materials_as` and `write_buildings`,
because it can write BC and ASTC copies of the maps beside the raw one, and `ship` writes one copy.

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
            building: server.load("buildings/village.ashlar"),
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

### In the browser

A game built for the web runs on WebGL2, where Bevy 0.19.1 cannot crossfade a `VisibilityRange`.
On a device with fewer than six storage buffers per shader stage,
the visibility ranges go in a uniform buffer that the shader declares as `array<vec4<f32>, 64>`, 1024 bytes,
while the bind group layout gives it a `min_binding_size` of `Vec4::min_size()`, 16 bytes.
The shader reads that binding only to dither a crossfade,
so the first mesh with a crossfading range fails pipeline validation and the app quits.

`AshlarPlugin::bands` is `Bands::Auto` by default, and it decides from the render device when a building spawns.
Where the device cannot crossfade, every piece gets an *abrupt* range instead,
cut at the middle of each crossfade margin.
Bevy still culls each piece to its band; a visitor loses the dithered fade, not the levels.
Nothing else changes: a game that hides pieces itself, a storey cut for instance, sets their `Visibility` as it would natively.
`Bands::Crossfade` and `Bands::Abrupt` force one or the other.
[The web demo](https://github.com/JedimEmO/ashlar/tree/main/examples/web) runs on exactly this.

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
- **"names a material graph"**:
  a library with `Surface::Graph` or `Surface::Shader` definitions reached the game.
  The game path draws files; run the definitions through the content step.
- **Black specks in a stained-glass window**, and a log line about a stained pane and a camera without `Hdr`:
  a pane is drawn with Bevy's specular transmission,
  and on a camera that tonemaps in the mesh shader Bevy 0.19 draws it black wherever the frame behind it is black.
  Give the camera `Hdr`.

## What it costs

The showcase's content step writes 59 material sets and a file per scene.
The 8 x 8 metropolis meshes at three levels in about a quarter of a second, to a 13 MB file;
much of that is the recipe, which the manifest carries whole.
Materials are the slow half, a few seconds per set at 2048 texels,
which is why `Content::resolution` exists.
`just content` runs it, and `cargo run --example baked -p ashlar-bevy -- metropolis` draws the result.

The design behind all of this is [ADR 0006](../adr/0006-baked-buildings-and-lod.md)
for buildings and [ADR 0003](../adr/0003-procedural-materials.md) for materials.
