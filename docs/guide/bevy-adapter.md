# The Bevy adapter, in depth

The long form of `crates/ashlar-bevy/README.md`: how the adapter joins meshes
and materials without the plugin, what its preflight checks, how the tool
features bake and compile material graphs, and how the two bake backends are
held to one answer. The README is the page a game reads; this is the page a
contributor reads.

Some timings below were measured on the retired study kit, whose graphs have
since become the default library's. They are kept because they are what the
decisions were made on.

## Joining meshes and materials

`drawables` is the join done once. It walks `dressed_pieces`, uploads each distinct
mesh with `mesh` and creates each distinct material with `create_material`, and the two
are deduplicated by two different keys on purpose: geometry by
`Piece::mesh_key()` (part, element and resolved slot), because a part is
evaluated once however many times it is placed, and materials by the whole `Binding` rather than by the material
key, because an instance may write its own parameter values over the definition
a key names and two values of one parameter are two materials. Keying materials
by the key is the bug this function exists to stop a caller writing. A batch
with no triangles is dropped from the list, and its binding is still resolved,
so an emptied element that names a missing definition is still an error.

A drawable's material is a `MaterialHandle`: a `StandardMaterial`, or, for a
definition that sets `anti_tiling`, an `AntiTilingMaterial` from the
`anti_tiling` module, which reads the same maps through a random lattice so
their repeat does not show. `add_material` is the one place that decides, and
`MaterialHandle::insert` puts the matching `MeshMaterial3d` on an entity. The
anti-tiled store is `UploadContext::anti_tiled`; a caller that passes `None`
draws those definitions as plain `StandardMaterial`s, and one that passes a
store adds `AntiTilingPlugin` to its app (`AshlarPlugin` does both itself).

`read_library` is the startup check: it parses a material library, validates it against
the building that uses it, refuses a texture key that leaves the asset root or
that is used as both sRGB colour and linear data, and opens every map it names.
A missing or miscoloured map is then a startup error naming the key rather than
a black surface. It says nothing about material graphs — a `Files` surface
carries its `baked_from` as provenance and loads the files beside it, and a
featureless build has nothing to lower a graph with. `read_library_with_graphs`, under
`runtime-bake`, is `read_library` plus the graph half: every `Graph` surface lowered,
every `Shader` one partitioned, every strand layer checked against the graph
that declares it and every repeat compared.

A library does not have to come from a file.
The default library is Rust, `ashlar_material::stdlib::materials()`, and a game
that merges its own definitions into it holds the result as a value.
`check_library` and `check_library_with_graphs` are `read_library` and `read_library_with_graphs` for exactly that:
the same preflight over a `MaterialLibrary` already in memory, with an origin
string standing in for the path in errors.

A map is a PNG or a KTX2. A PNG is decoded through the `image` crate, as before;
a KTX2 is checked rather than decoded, and how deeply depends on the build. Under
`runtime-bake` it goes through `ashlar-material`'s own reader, which walks the
header *and* the level index and says whether the file's claims fit inside the
file — that is the crate that writes the container, so the check costs no second
parser. With default features there is no KTX2 reader in the tree, and pulling one in for a
startup check would undo the point of the split, so the header alone is read by
hand: the identifier, which tells a KTX2 from a PNG somebody renamed, and the
supercompression scheme. What a game gives up is exactly *truncated after the
header*, which becomes an error from Bevy's loader instead of one from preflight.
KTX2 is what a baked material should ship as, because it carries
the whole mip chain and a PNG carries level 0 alone — Bevy builds no chain for an
image it loaded, so a set of PNGs is a set the hardware point samples as soon as
the wall is far away. Bevy is built here with its `ktx2` feature and with
`zstd_rust`, which is `ruzstd`: pure Rust, decode only, and what reads the
zstd-supercompressed levels `ashlar-material`'s writer produces — the retired
study's maps were 24 MB that way rather than 94. The encoder is the other side of the
file and is not linked here. A file under any *other* supercompression scheme is
refused by number at preflight rather than failing at load.

A definition's `surface` says where its varying detail comes from: `Plain` for
constants, `Files` for files on disk, and `Graph` or `Shader` for a material
graph. `read_library_with_graphs` takes a `MaterialGraphLibrary` beside the material
library — `read_graphs` reads one from RON and validates it — and preflights both
graph surfaces, so a broken graph is a startup error the way a missing file
already is. A `Graph` one is validated and lowered; a `Shader` one is validated,
lowered, partitioned and printed as WGSL for both stages, under the `shader`
feature that holds the partitioner. What is checked always follows what is
compiled, and in the safe direction: a build that cannot check a surface cannot
create it either. The one thing preflight cannot do is *validate* that WGSL:
`naga` is a dev-dependency of `ashlar-material` on purpose, so even a tool
linking this crate does not link a shader front end it will never call, and the
generated text is validated in that crate's tests and compiled for real by the
first frame that draws the material. The graph side of the path is
[the material guide](materials.md).

`read_library_with_graphs` also *advises* on the one number both halves carry. A graph
may declare the repeat it was authored against — `MaterialGraph::tile_metres`,
which no bake or key reads — and a definition's own `tile_metres` is the repeat
it lays that graph over. `tiling` compares them, is pure and is available in
every build, and the read logs the answer per definition:
nothing when the graph declares none, when the two agree, or when the whole
material is scaled by exactly the factor the definition's `tile_scale`
declares (a specimen sheet does that deliberately to fake distance); a
warning for any other uniform scale, naming the `tile_scale` that would
silence it; and a warning whatever `tile_scale` says when the repeat is a
different *shape*, or is scaled under a definition that grows strands — a
strand's length is absolute metres and does not scale with the repeat. It is never an error: a definition is allowed to lay
a graph at whatever size a wall needs.

A `Graph` surface is baked into `Image` assets when the material is created.
That is `runtime_bake::create_graph_material`, which takes the graph library, a
`runtime_bake::BakeCache` and `Assets<Image>` beside what `create_material` takes and
handles every variant, so a library that can hold a graph surface never matches
on the variant itself; `create_material` stays the one-borrow, cannot-fail call a game
shipping texture files makes, and hands a graph surface back as its constants.
The images carry the same bytes, formats and mip chain the KTX2 of the same
`Bake` would have carried — the same four formats, untranscoded, with repeat
addressing and trilinear filtering — and live in the render world only. The
cache is keyed by the whole bake, so two definitions naming one `Bake` share one
texture set and a per-building seed is a distinct set with no distinct file.

No material this crate makes reads a height map. The bake writes one,
preflight opens a `Files` one and a runtime bake keeps one on `GraphImages`,
but it reaches no `StandardMaterial` slot, and a compiled surface's `height`
port reaches none either. Bevy's relief slot, `depth_map`, wants black-is-top
depth and a parallax scale in the mesh's own units, and a `0..=1` height field
carries neither, so the inversion and the scale are a game's to decide. What
the height buys here is the normal, which the bake derives from it.

An *instance* may put its own values on the graph parameters of the surface a
slot binds — that is `ashlar::Binding`, which is a material key in RON where it
overrides nothing and `(material: "...", params: {...})` where it does —
and `ashlar_bevy::definition` is where the two meet: it answers the definition a
binding names with those values written into it, so nothing below it learns that
an override happened. `read_library_with_graphs` preflights every binding as well as every
definition, by lowering the overridden surface, so a parameter the graph does not
declare is a startup error naming the instance, the slot and the parameter. What
it costs is what the value reaches: an override of a `Graph` surface is a
distinct bake and so a distinct texture set, shared between every instance that
asked for the same one; an override of a *live* parameter of a `Shader` surface
is the same pipeline and the same bound textures with a different uniform block,
and of a folded one is a second compiled graph. An override reaches the graph's
parameters and never the definition's own constants, which stay the library's.

A `Shader` surface is compiled instead of baked, by `shader::create_shader_material`, and
what comes back is not a `StandardMaterial` at all: it is a
`shader::ProceduralMaterial`, which is `ExtendedMaterial<StandardMaterial,
GraphExtension>` — the same constants, the same `uv_transform`, the same
lighting, with a generated fragment over them. The graph is *partitioned*:
everything that does not move is baked into the same `BakeCache` and everything
that does is emitted as WGSL and evaluated per fragment.

The static half is cached **by the plane behind each bound image** rather than
by the graph that asked for it. A `ShaderKey` — the graph, the resolution, which
parameters stayed live and the value of every parameter that did not — still
names one compiled graph's list of images, but the images themselves are keyed
by `runtime_bake::PlaneImageKey`: the format, and the identity of the plane in
each of its lanes, which is `ashlar_material::planes::PlaneKey` — the canonical
encoding of that plane's whole closure after folding, each plan written once
with its filter chain, its resolution and its value type. So two compiled graphs
that instance
one wall through `Subgraph` share its planes instead of each rasterising them:
`showcase:concrete-wet` and `showcase:concrete-cut-aware` are two shaders and
two fragment halves over one `library:formed-concrete`. Measured on the study
concrete they instanced before it, the second of them cost about 0.18 seconds
where it used to cost 1.3. A graph whose every bound image is
already there rasterises nothing at all, and one that shares some of them
rasterises only its own — `planes::rasterise_wanted` and `GpuBaker::planes_wanted`
take the planes a caller is missing and the planes those read, and skip the rest
on either backend. The key is exact rather than a digest, for the reason
`BakeKey` gives: a collision would be one building wearing another's texels. It
is the only key in that cache whose size is worth thinking about — a plane key
is the sum of its closure's sub-expressions, five kilobytes for one of the
retired study concrete's planes and a hundred for one of its painted metal's, and
`PlaneKey`'s own documentation has the measured table.

`MaterialExtension::fragment_shader` is a static function and cannot vary per
graph, so `GraphExtension` does not use it. It carries a `GraphKey` as its
`bind_group_data`, which Bevy makes part of the pipeline cache key and hands to
`specialize`, and `specialize` swaps the descriptor's fragment shader — the main
pass one or the prepass one, told apart by the `PREPASS_PIPELINE` shader-def —
for a weak `Handle<Shader>` whose UUID is derived from that key. `create_shader_material`
is what put a shader under that id. Two definitions over one graph with one live
set and one set of folded values therefore share a pipeline and differ only in a
uniform; two that fold a parameter differently do not, because folding one
changes the generated text. `shader::ProceduralMaterialPlugin` registers the
material, its pipeline and its prepass; without it a compiled surface has no
asset type to be.

The bind group is fixed by the type and not by the graph: a 256-byte uniform
block at binding 100 and eight texture-and-sampler pairs from 101, of which a
graph fills the front. Eight is the number the partition refuses above. Each
image is encoded the way the bake encodes the map it *is* — the same dither, the
same transfer, the same chain — except where several planes were packed four to
one image, which have to share one format and so share half floats.

A *live* parameter is that uniform block and nothing else, which is the whole
point of having partitioned. `shader::block` fills one from a name-to-value map
against the layout the emitter answered, and writing it over a material's old
one is the entire update: no plane is re-rasterised, no WGSL re-emitted, no
pipeline rebuilt, because none of them ever saw the value. That is what lets
`ashlar-preview`'s parameter panel move a compiled wall on every step of a drag
while a baked one waits for the pointer to let go. A parameter the partition
*folded* is the other case and costs the lot — it went into the bound textures
and sometimes into the generated text — which is why `GraphKey` covers the
folded values as well as the live set.

The bake is CPU work and it blocks: about 0.16 seconds and 19 MiB of images for
the retired study concrete at 1024 across this machine's cores, chain included. Calling
`create_graph_material` on the main thread is right for a preview, a content step and a
test, and wrong for a game at play; `runtime_bake::bake_images` is the same work
as a pure function of a bake and a graph library, so it runs in an
`AsyncComputeTaskPool` task and only `BakeCache::insert` — moving the finished
images into `Assets<Image>` — has to happen on the main thread. Its documentation
carries that pattern in full.

Or it does not have to be CPU work. `gpu::GpuBaker` bakes the same graph through
the same emitter on the render device — a compute dispatch per plane, one for
the outputs, and the normal, the chain and the encoding still on the CPU over
the read-back `f32` planes — and `Baker::{Cpu, Gpu}` on `BakeContext` and
`ShaderContext` is how a caller says which. `gpu::GpuBakePlugin` puts a baker in
the world wherever the app has a device, and every caller asks with an `Option`,
because a headless test and a build server have none and the CPU bake is the
reference anyway. A graph the device cannot split goes to the CPU as well:
a plane pass binds the planes it reads as textures, at most eight of them, and
the grass's canopy reads eleven. `gpu::dispatchable` is that question, asked
before the dispatch, because it is a limit of the device and not a fault to report.
What it is worth: at 1024 in a debug build, the retired study's
painted metal goes from 3.1 s to 1.1 s and its plaster from 2.3 s to 1.0 s,
while its cast concrete does not move and its plain metal gets slower — a
dispatch costs a round trip whatever it evaluates, and a small graph's
expression was never the expensive part. Those timings are of plain kernels.
By default the GPU bake pins every add, multiply and division against the
driver's rewrites and computes the interpreter's own sine
(`ashlar_material::trig`), so a graph that hashes cells with a sine draws the
same cells on both. That roughly doubles the driver's compile time: 115 s
against 52 s over the library at 512 in a debug build.
`GpuBaker::with_arithmetic(Arithmetic::Plain)` gives the plain kernels and
their per-cell differences back. The bytes agree
with the CPU bake to within one eight-bit code, which `just conformance`
checks map by map and level by level.

Compiling is most of what a GPU bake costs, so the baker keeps what it
compiled. `GpuBaker` holds every compute pipeline and bind group layout under
the kernel's text (its length and two hashes of it), shared by its clones,
at most `gpu::KEPT_KERNELS` of them, dropping the one used longest ago.
That only pays if a moved slider leaves the text alone, so a GPU bake plans
with `ashlar_material::bake::device_plan` rather than `bake::plan`: every float
and colour parameter stays an `Op::Param`, its value goes in `Plan::params`,
and `GpuBaker::rasterise` writes the values into the uniform block every kernel
already binds. Integers and switches are still folded, because they change the
expression's shape. Measured on an RTX 4090 at 512, a brick bake takes 4.5 s
cold and 0.1 s repeated, and a cobblestone bake with one parameter moved takes
1.1 to 1.3 s with no kernel compiled, where folding the parameter cost 8.6 to
14.7 s.
`GpuBaker::compiles` counts real compiles, `kept_pipelines` what is held, and
`forget_pipelines` lets go of all of it, which a game that bakes once at load
wants afterwards. The CPU bake still plans with `bake::plan`, so nothing the
content step writes moves.

A plane goes to the next dispatch as sixteen bytes a texel, and it is packed and
written **once per bake**: the dispatch for each plane and the one for the
material's outputs share a single cache of uploaded textures, so the outputs
never re-write what the planes just put on the device. That is not tidiness but
the larger half of the cost — an upload is about 37 ms at 1024 squared in a
debug build against about 60 ms for the dispatch reading it, which was 110 ms of
the retired study painted metal's 1.08 s. `GpuBaker::uploads` counts what reached the
device, and `just conformance` holds every shipped graph to one upload per bound
image. It stops at the bake: keeping the textures alive across bakes would hold
16 MB of device memory a plane on a resource with nothing to evict with, and
would still pay for the dispatch that recomputed the plane, because nothing on
this side caches planes.

`mesh` uploads one attribute the geometry layer does not name: a surface with
any cut face in it carries `ATTRIBUTE_ASHLAR_CUT`, one flag per vertex, so a
compiled material can read `CutFlag` and treat the faces a cutter made
differently from the ones it did not. That attribute *is* Bevy's second UV set,
and deliberately: a `MaterialExtension` draws through Bevy's own vertex stage
into Bevy's own `VertexOutput`, which has no free location, and the alternative
to repurposing a slot is emitting a vertex shader that reimplements `mesh.wesl`
and `prepass.wesl` to carry one float. Vertex colour was the other free slot and
is worse, because `pbr_fragment` assigns it over the material's base colour
rather than multiplying. A mesh with no cut face carries no attribute and costs
no vertex bytes; the generated fragment reads zero where `VERTEX_UVS_B` is
undefined, which is the same answer. The per-triangle flag becomes one
unambiguous per-vertex value because `TriangleMesh::weld` treats the edge of a
cut as a seam.

`ground_mesh` draws the exact convex corners `fit_ground` produced, so what is
rendered and what is collided with are one set of vertices.

This crate carries no solid kernel: it consumes meshes, whoever evaluated them.
It does need a C++ compiler, through `ashlar`'s `meshopt`.

## Spawning only what is drawn far away

`AshlarSpawnBeyond(metres)` on an `AshlarBuilding` root spawns only the pieces that can be drawn at least that far away.
A piece is left out when its `VisibilityRange`'s `end_margin.end` is at most the distance, before `Bands::Abrupt` cuts it.
A piece with no band, an impostor quad whose band reaches past the distance and a stand-in's shadow copy spawn as usual,
and so do the joints, colliders, rooms and breakables, so a far root still answers `AshlarJoints` and `AshlarColliders`.
The spawn reads the component once, so adding it to a root that has spawned changes nothing until it spawns again.

A streamed world puts it on every root of a far chunk, at its load distance less the far ring's overhang
([the worlds guide](worlds.md#the-far-ring)).
The spawn reads the cached template by reference and clones only what it spawns, so a far root, which spawns less, clones less.

## Scatter and water

Two game features draw what a world's content step cooked beside its chunks, and each is a plugin of its own.
`AshlarPlugin` adds neither, so a game that names a feature and not its plugin runs none of it, and a game that names neither links no code for it.
Neither feature pulls a crate.

```toml
ashlar-bevy = { git = "https://github.com/JedimEmO/ashlar", features = ["scatter", "water"] }
```

```rust
use ashlar_bevy::{scatter::ScatterPlugin, water::WaterPlugin};

app.add_plugins((AshlarPlugin::default(), ScatterPlugin, WaterPlugin));
```

`scatter` turns on the module `ashlar_bevy::scatter`.
`ScatterPlugin` loads the `.scatter` file each chunk of an `AshlarWorld` names and draws its points as instances:
one entity for a species in a tile, in the material a prop of that species wears, with a vertex stage of ashlar's own.
`ScatterSettings` says how each stratum and species thins, ends and casts shadows.
`ScatterIndex` answers which plants are near a point, along a ray or in the way of a sweep,
each world's apart from another's,
and `ScatterHidden` takes a plant out by its `ScatterId`.
[Grass and understory](worlds.md#grass-and-understory) has the settings and the questions.

`water` turns on the module `ashlar_bevy::water`.
`WaterPlugin` draws every piece whose material has a `WaterProfile` in `WaterMaterial`,
binds the `.ashwater` flow field of the chunk the piece stands in, and writes the water's motion vectors in the prepass.
`WaterSettings::scene_reflections` is how far a mirrored ray is marched, `WaterRings` takes rings and wakes from the game,
and `water_at` reads the loaded fields on the CPU and `water_surface_at` the height of the water.
Without the plugin the surface material draws water, with the same ripples and flow and no refraction of the frame behind it.
[Water](worlds.md#water) says what the material asks of a camera.

A building's props can also be hidden with a room.
A world prop placed with `PlacedWorldAsset::in_room` spawns under its structure with `AshlarRoomOf`,
and the portal culler hides it when that room is not seen from inside the same building.
That needs no feature.

## Loose things

A content step can leave a book, a cup or a chest out of a building's merged pieces and list it in the cooked file as an `ashlar::ThingRef`:
an id, the thing's own cooked file, a pose, a room, a look, and the kind, class and tags copied from that file.
The game decides what may be taken, moved or hidden; the adapter's job is to put each such thing in the world as an entity of its own, cheaply.
[ADR 0017](../adr/0017-things.md) has the reasoning, and the module doc of `ashlar_bevy::things` is the contract in one page.

**Loading.** `BakedBuildingAsset` holds a handle to every distinct file its `things` name, as a `#[dependency]`,
qualified in the building's own asset source as glTF mounts are.
So a building is `LoadedWithDependencies` only with its things, the world's retention keeps them while it keeps the building,
and a file that six houses name is one asset.
A thing file that fails to load fails only that thing's root, with `AshlarFailed`; the building spawns.

**Spawning.** `spawn_buildings` runs in `AshlarSystems::Spawn`, in `Update`.
For each reference it adds a child of the building's root carrying:

- `AshlarBuilding` on the thing's file and the building's own library, so the child spawns its pieces, levels, joints and colliders the next time the system runs, from the template every placement of that file shares;
- `Transform` from the pose, `Name` from the id, and `AshlarThing { id, kind, class, tags, room }`;
- `AshlarInstanceOverrides` from the look: its tint, its wear, no wetness and the low three bits of its seed, packed into the pieces' `MeshTag`.

The root gains `AshlarThings`, a map from id to entity, only when its file places things, and the system writes one `AshlarThingSpawned { building, thing }` per thing after `AshlarBuildingSpawned`.
A thing's own root, once its file has spawned, carries `AshlarThingSockets`: the sockets with surfaces its file cooked, in the thing's frame, for a game that puts something on a chest's lid at run time.
A building's own merged furniture keeps its sockets in `CookedBuilding::sockets`, which no component carries.

**Batching.** Every placement of one variant names one file, so all of them draw from one mesh and one material.
Bevy 0.19 bins an opaque item by its mesh asset, within a batch set of pipeline and material, and `MeshTag` is per instance, so the look does not split a bin.
`tests/instancing.rs` holds it on the GPU with 200 roots of one two-element file: two bins of 200 with no overrides, the same two bins with an override on every root,
and four bins of 100 when every other root binds a second library.
It is `#[ignore]`d; run it with `cargo test -p ashlar-bevy --test instancing -- --ignored --test-threads 1`.
It reads the bins through a camera with `NoIndirectDrawing`, which bins as a browser does, because Bevy's multi-draw bins have no public accessor.

**Reach.** A thing's file carries the bands of its class, so a book changes level at 3 m and is gone at 20 m.
`AshlarPlugin::thing_reach` multiplies every loose thing's bands; it is the resource `AshlarThingReach`, read when a thing spawns, so changing it does not rescale things already spawned.
The template sets 0.6 under `--handheld`.
A far-ring root (`AshlarSpawnBeyond`) skips every reference whose reach, so scaled, ends at or before its distance, and hands its distance on to the things it does spawn.

**Culling and weathering.** The portal culler files every piece and joint node under a thing's root in its `AshlarThing::room` of the parent building,
whatever zone the thing's own file gave them, and hides them and lends them to the lights exactly as it does the room's own pieces.
It files the building again when a thing's children or its `AshlarThing` change, which is how pieces that arrive a frame after their root are picked up.
A thing with no room, or a room the building does not declare, is never culled.
`tag_bases` measures a thing's pieces from its room's floor, so a loose cup and a merged plate on one table weather alike; outdoors, a thing is measured from its own pieces.

**Taking, moving and streaming.** A game takes a thing by despawning its root and moves one by changing its `Transform`, and its `AshlarThing::room` when it crosses into another room.
Its colliders are on its own root, `AshlarColliders`, placed by its `GlobalTransform`, so they leave and move with it.
A chunk that streams out despawns its buildings and their things, and when it streams back every thing is spawned again and `AshlarThingSpawned` sent again.
A game remembers what it took by the thing's id and applies it in a system ordered after the set:

```rust
fn forget_taken(
    mut commands: Commands,
    mut spawned: MessageReader<AshlarThingSpawned>,
    things: Query<&AshlarThing>,
    taken: Res<Taken>,
) {
    for message in spawned.read() {
        if things.get(message.thing).is_ok_and(|thing| taken.0.contains(&thing.id)) {
            commands.entity(message.thing).despawn();
        }
    }
}

app.add_systems(Update, forget_taken.after(AshlarSystems::Spawn));
```

A thing despawned there never gets pieces, because its own file spawns the next time `spawn_buildings` runs.
The template's `play::taking` is the same system keyed by the building's placement as well, since one house file stands in several places.
To add a thing the content step did not cook, spawn an `AshlarBuilding` on a thing file yourself; nothing wraps it.

What this does not cover: `AshlarLevelHold` on a building does not reach its things, which are roots of their own;
a thing inside a loose thing, a book in a loose chest, spawns and is never culled by room;
and `AshlarThings` keeps an entity a game despawned, so check it before use.
`tests/things.rs` holds the rest headlessly: three references over two files, two buildings sharing a file's asset and uploads,
a despawn in the message's frame, a respawn after a change, the far ring, `thing_reach`, the culler, the floor tag and a version 4 file refused.
`cargo run -p ashlar-bevy --example things` cooks a shed with three loose books in code and logs each `AshlarThingSpawned`.

## Glazed panes

A surface whose definition has a `glazing` profile is built by `ashlar_surface_with_height` as a pane: `AlphaMode::Premultiplied`, `double_sided = false` with the default back-face cull even when the definition asks for two sides, `metallic = 0`,
`reflectance = sqrt(F0 / 0.16)` (Bevy takes F0 as 0.16 times reflectance squared, so glass's 0.04 is a reflectance of 0.5), no puddles, and two more rows in `AntiTilingUniform`, `glazing` (the tint and opacity) and `glazing_glow` (the glow and `glow_from`), zero when there is no glazing.
A glazed piece gets `NotShadowCaster`, as water and stained glass do, because Bevy draws a premultiplied material into the shadow map and nothing else lets the sun through.
`anti_tiling.wesl` takes one runtime branch on `glazing.w > 0`, with no shader def and no new binding.
Its alpha is `clamp(opacity * (1 + 0.6 * (1 - luma)), 0, 0.85)`, where the luma is the albedo map's alone;
the glow is added to the lit colour after Bevy's lighting and not through `emissive`, which Bevy multiplies by the pane's alpha;
and under `DISTANCE_FOG` the shader fogs the pane itself before `main_pass_post_lighting_processing`, with the material's fog bit cleared for that call, so a camera that tonemaps in the shader fogs a linear colour.
`tests/webgpu_limits.rs` asks for `BLEND_PREMULTIPLIED_ALPHA`, so `just webgpu` holds the pane's pipeline to the browser floor and writes it as WGSL.
Without `AntiTilingPlugin` a glazed definition falls back to the standard material and draws opaque, and `AshlarPlugin` always adds the plugin.

The portal culler holds the room behind a pane.
`LocalRoom` keeps a room's outline, so containment is the prism, and the portal side of an outlined room is found by probing along the portal's normal in 5 cm steps to 1.5 m,
because the box's centre of an L-shaped room can lie across its own notch window.

## Indoor light, the film and the room base

The surface shader shuts the sky out of a room by the cook's per-vertex sky visibility.
It does that by multiplying the diffuse occlusion by `mix(0.03, 1.0, sky_gate)`, and Bevy's `GlobalAmbientLight` and its screen-space occlusion act through the same term,
so a room lit by one lamp had nothing soft in it.
`AshlarInteriorLight` puts a term back where the sky is shut out, and only there.

`AntiTilingPlugin` writes the resource into every surface material's uniform when it changes, and into a material that arrives later, in `drive_surface_interior_light`.
It touches only the materials whose rows differ, so an unchanged value costs no upload; a new one re-prepares every material once.
The uniform has two rows for it, `interior_light` (`bounce` in `xyz`, `window_glow` in `w`) and `interior_windows` (`mapped_room_light` in `x`), the default `(0, 0, 0, 1)` and `(1, 0, 0, 0)`.
`AntiTilingUniform` is 43 `vec4` rows, 688 bytes, with no new binding.

The shader keeps the gate's factor as `sky_through` and, after Bevy's lighting, adds `base * (1 - metallic) * bounce * (diffuse_occlusion / sky_through) * ((1 - sky_gate) * exposure)`.
Dividing it back out of the final occlusion means the bounce sees the bake's AO, the map's AO, the parallax cavity and SSAO, all of which are multiplied in after the gate.
It is skipped on water, glazing, stained glass, a terrain splat and unlit materials, where `sky_gate` is 1, and where the bounce is zero.
A mesh without the cooked vertex layout has no sky visibility, so it takes none.
The same rows scale the glazing's far glow and the interior-mapped pane's emission by `window_glow` and its virtual room's light by `mapped_room_light`.

`tag_bases` measures a root's base height for the height gradient and the rising damp.
An interior piece of a room whose room the root's `AshlarSpaces` holds takes `global.transform_point(room.pose.translation).y` as its base, and every other piece takes the building's lowest point as before.
A room on the first floor therefore has its damp at its own floor.
The root is measured again when its spaces change. This acts with no `AshlarInteriorLight` set, on every scene whose roots carry spaces.

`AshlarFilm` is a component on a camera: `grain`, `grain_size`, `vignette`, `vignette_from` and `fringe`, 32 bytes of uniform.
`film.rs` draws it as Bevy's `FullscreenMaterial` in the post-process set, after `tonemapping`, `fxaa`, `smaa` and `cas`.
Bevy's bloom, depth of field and auto exposure all run before the tonemapper, two of them through systems no other crate can name,
so only a pass after the tonemapper is ordered after every one of them; a pass that races bloom loses the halo on some frames.
The colour it reads is display-referred, 0 to 1, on an `Hdr` camera and on one without.
The grain is `c * (1 + grain * (n - 0.5) * 2 * w)`, with `w = 1 - smoothstep(0.55, 1.0, luma)` and `n` value noise:
hashes of the frame and a lattice `grain_size` pixels apart, blended by a smoothstep and spread back out by dividing by 0.743, so no grain has a square edge;
the vignette is `c * (1 - vignette * smoothstep(from, 1, r))`, with `r` the distance from the middle in pixels over the half-diagonal.
`with_fringe(f)` parts red and blue by `f` of the half-diagonal at the corners, red outward and blue inward; green stays put.
Inside half the half-diagonal, which holds the middle half of the frame, nothing parts, and past it the parting grows with the square of the distance.
0.004 is 3 px at the corners at 1280 by 800, which shows along a window bar against the sky; 0.0016 is faint.
Bevy's sampler for a `FullscreenMaterial` is nearest, so the fringe reads each channel bilinearly from four `textureLoad`s, only when `fringe > 0`.
Zero grain, zero vignette and zero fringe return the texel unchanged.
The frame number is stamped in the render world, so the `AshlarFilm` a game wrote is the one it reads back.
It is `AshlarClock::steps() % 1024` where the render world has the clock, which `AshlarPlugin` gives it, and Bevy's `FrameCount` where it has none,
so a held still shows the same grain on every run.
It binds one texture and one uniform, well within the browser floor, and its 32-byte uniform is a multiple of 16, as std140 lays a uniform block out.

`AshlarAtmosphere::key_illuminance(wetness)` and `environment_illuminance(wetness)` return what `AtmospherePlugin` gives an `AtmosphereKeyLight` and an `AtmosphereCamera` with no `fixed_*` value.
A game that wants a storm to take more of the sun sets `fixed_illuminance` from the first times its own factor, and the key keeps following the hour.

The clouds drift with the wind unless you say otherwise.
That suits a scene where the wind is weather, and not one where the wind is turned up to move the grass: the clouds then race.
`AshlarCloudDrift` is a resource that parts them.

```rust
app.insert_resource(AshlarCloudDrift::steady(Vec2::new(1.0, 0.35), 12.0));
```

`Steady` moves the clouds one way at a speed in metres a second at the cloud deck, which stands `CLOUD_DECK_METRES` up.
`Wind`, the default and what a game with no resource gets, is the old rule, and `STILL` holds them.

As the sun sets the glow round it goes from white through gold to orange.
It went through a dusky pink before, and the horizon toward a sun two hands up was mauve.

## The clock, haze and particles

`AshlarPlugin` adds three plugins for what moves in the air: `AshlarClockPlugin`, `AshlarHazePlugin` and `AshlarParticlesPlugin`.
Each is harmless to add twice, and a game with no `AshlarHaze` and no `AshlarEmitter` pays for none of them.
[ADR 0016](../adr/0016-air.md) has the reasons.

### The clock

`AshlarClock` is a resource that counts fixed steps of `STEP_SECONDS`, 1/60 s, taken from `Time<Virtual>` in `First`.
A frame takes the whole steps its virtual time holds and carries the rest; a long frame takes at most `MAX_STEPS_PER_FRAME`, four, and drops the remainder,
so a hitch slows the particles for a moment and never runs the next frame longer.
A paused `Time<Virtual>` holds the clock, and `hold` and `run` stop and start it outright.
`steps()` and `seconds()` read it; `seconds()` is `steps / 60` in `f64`, so a game's own flicker can follow it.

`settle(n)` is how a still is taken.
On the first frame the particle simulation can run, which is once its compute pipeline has compiled,
the clock restarts at zero, every emitter is cleared, `n` steps run at once, and the clock holds.
`is_settling()` says it is still waiting, and `settled_this_frame()` that it ran.
Two runs that settle the same number of steps draw the same particles and the same grain, however long each took to load.

### Haze

`AshlarHaze` on a camera is Bevy's volumetric fog kept to one box round that camera:

```rust
commands.entity(camera).insert(
    AshlarHaze::new(0.035, 0.9, 0.25, 5.5) // density a metre, scattering share, asymmetry, light gain
        .with_steps(96)
        .with_reach(24.0),
);
```

`AshlarHazeBox(transform)` on the same camera puts the haze in a box of your choosing instead: a unit cube placed, turned and scaled by the transform, in the world.
Use it indoors. Sunlit air scatters along the whole of a ray, so a box round a camera in a room lays the street's light over the view through every window,
and outdoors it is a veil over everything. A box fitted to the house keeps the haze, and the march's steps, in its rooms.
The slice fits it to the rooms of the house the camera is in or nearest, and has no haze in the street.

`AshlarHazePlugin` keeps the camera's `VolumetricFog` and one `AshlarHazeVolume` entity with a `FogVolume` of twice the reach, moved to the camera, or to its `AshlarHazeBox`, in `PostUpdate` after transform propagation.
`AshlarHaze::OFF`, a density of 0, or removing the component takes both away, so Bevy's pass and its per-frame bind group cost nothing.
While any camera has haze on, every `AtmosphereKeyLight` carries `VolumetricLight`.
The plugin marks the key lights it added, and takes the light away from those only, so a key light a game marked for its own fog keeps it.

`to_bevy` is the mapping, public so a test can hold it.
The volume's `scattering` is `density × scattering` and its `absorption` the rest of the density.
`ambient_intensity` and `jitter` are 0, and `light_intensity` is `light × exp(density × reach × √3)`,
which undoes Bevy's multiplying the scattered light by the box's whole extinction (`light_attenuation` in `volumetric_fog.wesl`).
`to_bevy_in(radius)` is the same for a box whose half-diagonal is `radius`, as an `AshlarHazeBox`'s is.

The plugin then sets the jitter to `-DITHER`, which is not Bevy's jitter.
It replaces one line of Bevy's fog shader when the shader has loaded (`haze::FOG_SHADER_PATCH`),
so that a negative jitter offsets each pixel's ray by that share of one of its own steps, by a pattern of the pixel alone that is the same every frame.
A beam's edge is otherwise counted in whole steps and shows as rings of bands; with the dither it is a fine grain that holds still.
The edit is to the shader every `VolumetricFog` in the app uses, and a positive jitter there still does what Bevy's does.
A second line is replaced with it (`haze::FOG_SHADER_ERODE`): with the dither on, a step of a directional light's march is lit only where three taps of the shadow map, a texel and a half out, are all lit.
Pieces that meet without sharing an edge leave single texels of a shadow map open along the seam, and each is a hair of beam through a solid wall; a lit patch under about three texels across now scatters nothing.
A third (`haze::FOG_SHADER_LOCAL`) lights a step of a lamp's march by the lamp's light over the whole step, and never nearer than the light's `radius`.
Bevy reads it at the step's point alone, so a step that lands a hand from a lamp reads a hundred times the light of one a metre off, and the steps move with the dither.
If any of Bevy's lines is not the one the edit expects, the shader is left alone, an error is logged, and the haze is drawn with no jitter.

On a camera with a temporal filter (Bevy's `TemporalJitter`, which an `AshlarLens` with `temporal` brings) the plugin sets the jitter to `TEMPORAL_DITHER` instead.
A jitter under −2 asks the edited line for a dither of `-(jitter + 2)` of a step that moves with `frame_count % 8`, in step with TAA's eight-point jitter,
so the resolve averages the grain away. Such a camera also marches half its `steps`, rounded up.
Both happen only once the edit has taken; an unknown fog shader gives no dither, and halving its steps would band it twice as hard.

Light scatters only from a light that casts shadows and carries `VolumetricLight`; Bevy ignores every other.
So a lamp in a shut room never glows through its wall, and an unshadowed fire never glows in the haze at all.
A game marks its own shadowed lamps with `bevy::light::VolumetricLight`; the slice marks a pendant or a room lamp while it has a shadow and it is night.
A shadowed fire may be marked too. Give its light the radius of its flames: the haze round it is as bright as a body of that size makes it, a glow over the hearth and not a white ball.

The pass draws after the transparent phase and before bloom, the tonemapper and the film.
Haze is laid over glazing and over particles, unattenuated by either, and a bright beam blooms.
`DistanceFog` is applied in the surface shaders before it, and the two add, so keep the box small and let distance fog carry the far mist.
The ray runs in `steps` equal steps whatever its length, and the dither trades the bands of a long ray in few steps for grain;
the slice asks for 96 steps in a house's box, which its temporal camera marches as 48.
Bevy's pass ignores which camera a volume belongs to, so keep one hazed camera at a time; two each draw both boxes.
It needs an `Hdr` camera and a sun with a shadow map, which is why the web demo's handheld tier has no haze.

### Particles

An emitter is an entity:

```rust
commands.spawn((
    AshlarEmitter::new(smoke, seed).with_distances(300.0, 320.0),
    Transform::from_translation(chimney_top),
));
```

`AshlarEffect` is plain data: a rate, a lifetime range, a spawn shape, a direction and spread, speeds, an acceleration, drag toward `wind × AshlarParticleWind`,
turbulence, sizes and colours from birth to death, an emissive glow, fades, a sprite, a blend, a `ParticleLight`, a soft edge and bounds, the metres round the emitter its particles stay within in still air.
`validate` refuses a ring over `MAX_EMITTER_CAPACITY` (4,096), a lifetime out of order, a NaN or a negative size, rate, soft edge or bounds, with the reason.
A game keeps its presets as constants or functions; the library ships none.

The emitter's `GlobalTransform` places the spawn shape, and its `InheritedVisibility` and `draw_distance` decide whether it is drawn, fading out over the last fifth.
Within `sim_distance` of a camera it owns a ring of slots in the pool and is simulated whether or not it is drawn, so a plume looks right when it comes back into view.
Past it, the emitter gives its slots back and prewarms when it returns.
`rate` multiplies the effect's rate, and 0 stops births and lets the living run out.
The ring is sized for the effect's own rate, so fold a lasting increase into `effect.rate`; above 1 a full ring overwrites its oldest particle.
Changing anything but the ring's size takes effect on the next step; a new ring size gives the slots back and prewarms again.

`AshlarParticleBudget` sets the pool, the emitters simulated at once, the births a step and the prewarm steps a frame.
Insert it before the first frame, as `SurfaceQuality`; the pool is allocated once.
`FULL` is 32,768 particles (1.5 MiB) and 256 emitters, and `HANDHELD` 4,096 and 64.
Over budget the farthest emitters give back their slots, ties broken by seed and then by entity, so the choice does not depend on the order chunks streamed in.
`AshlarEmitterSlots` on an emitter says where its ring is, how many it has born and how many steps it has run, a frame after it was admitted.

Nothing is read back from the GPU.
The main world counts each step's births from the rate and keeps the ring's cursor, and a birth only ever lands on a slot that is dead or about to die.
Every random number is an integer hash of the seed and the birth number, so `particles::sim::step` on the CPU is a mirror of the compute shader, and a GPU test holds the two together.
The pass runs once a frame in the `Render` schedule, one dispatch a step, under the diagnostic span `ashlar_particles_simulate`.

Each emitter is one item in Bevy's transparent phase, sorted with the panes and the water.
It is culled and sorted by `AshlarEffect::reach(position, rotation, wind)`, a sphere centred half way along the drift (`mean_velocity` over the longest life) with `bounds` plus half the drift as its radius, so a plume a gale lays downwind is drawn while its stack is out of view.
`ParticleBlend::Add` adds light and needs no order; `Alpha` draws premultiplied, its ring oldest first or newest first by which side of its mean velocity the camera stands, not particle by particle.
`ParticleSprite` is drawn in the shader with no texture: `Soft` a Gaussian disc, `Puff` a disc broken by noise, `Flame` a teardrop and `Streak` a thin streak, the last two stretched along the velocity.
A quad under 1.5 px on screen is held at 1.5 px with its alpha cut by the square of the shortfall, so a far mote is a dim pixel and not a sparkle.
`ParticleLight` lights a particle at its centre in the fragment stage: `sun` times the first directional light through its cascades, `lamps` times the clustered point and spot lights through their shadows, plus a constant `ambient`.
`ParticleLight::UNLIT` and `emissive` make a flame glow by itself.
`soft` fades a particle over that many metres into whatever stands behind it, through the depth prepass.

Particles draw on `Hdr` cameras only; a camera without it gets none and one warning, since it tonemaps in the surface shader and an untonemapped particle beside it would glare.
They do not collide, cast no shadow, and write no depth and no motion vectors.

On a camera with `TemporalJitter` the emitters leave the transparent phase for a phase of ashlar's own,
drawn after Bevy's temporal resolve and before bloom and the tonemapper, with the unjittered projection, under the span `particles::render::RESOLVED_LABEL`.
TAA blends a still pixel's history at 1.5 % a frame, so in the transparent phase it would erase a drifting mote and leave a trail behind an ember.
The price is the order: such a particle is laid over the haze and over a pane in front of it, and depth of field blurs it by what stands behind it.

## The lens and soft shadows

A clean render flickers where a shadow-map texel opens and shuts, and is sharper everywhere than a camera would make it.
`AshlarLens` on a camera turns on what Bevy has for both, and `AshlarSoftShadow` on a light gives it a penumbra.
`AshlarFilmPlugin` registers the lens and `AtmospherePlugin` the soft shadows, and `AshlarPlugin` adds both.
[ADR 0018](../adr/0018-a-lens.md) has the reasons.

```rust
commands.entity(camera).insert((
    AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006)),
    AshlarFilm::new(0.022, 1.5, 0.18, 0.55).with_fringe(0.0016),
));
commands.entity(sun).insert(AshlarSoftShadow::sun(1.6));
```

### The temporal resolve

With `temporal` the plugin inserts Bevy's `TemporalAntiAliasing`, which brings the depth and motion-vector prepasses and `TemporalJitter`,
then `MipBias(0.0)`, `Msaa::Off` and `ShadowFilteringMethod::Temporal`.
Take `Fxaa` or `Smaa` off the camera yourself; the lens warns once if it finds one and leaves it, since it is your component.
What the lens changes it first remembers, and `AshlarLens::OFF` or removing the component puts it back:
the shadow filter, `Msaa`, `MipBias`, the jitter, the prepasses and your own `DepthOfField`.
The history is reset when the resolve comes on. A change to depth of field with the resolve left on keeps it, and writing the value the lens already has does nothing, so a look may write its lens every frame.

Everything ashlar draws gives the resolve a true motion vector.
A cooked piece's prepass places its previous position through Bevy's previous transform and sways or winds it at `time - delta_time`,
both strand prepasses bend it by the previous clock, and the sky dome writes the motion of its direction alone, with no depth.
A temporal camera changes the haze's dither and the particles' pass, as the two sections above say.
A capture that wants stills to repeat moves Bevy's `FrameCount` to a whole multiple of 64 and resets the history when its shot is ready,
because the jitter, the haze's dither, the shadow rotation and SSAO's noise all follow the frame count; the template's `capture.rs` does.
Move it forward, never back: Bevy's mesh preprocessing reads a piece's previous transform only on the frame whose count the piece was written at,
so a count set back meets those counts again and gives the resolve stray motion vectors.

TAA has no reactive mask, so something blended that moves on its own, a pane's reflection or water, can trail.
The handheld tier should not have it: its sun casts no shadow map to flicker, and the motion-vector prepass is a second geometry pass a phone pays for.
On the browser floor the motion vectors are one more sampled texture, 19 of 24 on a cooked surface.

### Depth of field and focus

`AshlarDepthOfField::new(far_blur, most)` is Bevy's Gaussian depth of field sized as a share of the frame's height:
`far_blur` is the blur at an infinite distance while focused at 2 m, and `most` the largest blur.
`aperture_f_stops(fov, sensor_height)` turns that into Bevy's f-number for the camera's field of view, so the blur looks the same at any resolution and lens.
`AshlarDepthOfField::OFF` inserts none.

`AshlarLens` requires `AshlarFocus`, which the game writes each frame.
`distance` is the metres to what the middle of the view meets, and the focus follows it with a time constant of `FOCUS_SECONDS`, 0.25 s.
`hold` is the metres to what the player is using; it wins, and is followed with `HOLD_SECONDS`, 0.08 s, so the thing in hand is fully sharp about 0.2 s after it is picked up.
The focus stays within `NEAREST_FOCUS` (0.35 m) and `FARTHEST_FOCUS` (400 m), which is also Bevy's `max_depth`.
With `AshlarLensSettle` on the camera the focus jumps to its target each frame: put it there for a still, a cut or a teleport.
Bevy's depth of field records no GPU span.

### Exposure

The lens leaves the exposure alone.
A game that wants Bevy's `AutoExposure` adds `AutoExposurePlugin` and the component itself.
The slice scripts its exposure by where the camera stands instead,
because a frame mean had little to correct there, and what it corrected went the wrong way:
a room toward a bright window came out brighter, and the street toward a dark doorway darker.

### Soft shadows

`AshlarSoftShadow { size }` goes on a light that casts a shadow.
On a `DirectionalLight` `size` is the penumbra per metre between caster and receiver: `AshlarSoftShadow::SUN` is the real sun, `SUN_PENUMBRA` (0.0093, its 0.53°), and `sun(times)` widens it.
On a `SpotLight` it is the radius the light leaves its shade by, `lamp(radius)`. A `PointLight` carrying it is warned about once and stays hard.

Bevy has soft shadows behind `experimental_pbr_pcss`, and we do not use it.
The feature binds two more samplers in every view, the last two of the sixteen a browser's fragment stage has,
and its sun measures the gap between blocker and receiver in each cascade's own 0..1 depth, so one caster's penumbra jumps four or five times at a cascade bound.
`AshlarSoftShadowPlugin` instead edits Bevy's `shadow_sampling.wesl` and `shadows.wesl` once they load, as the haze edits the fog shader.
`SHADOW_BLOCKER_PATCH` gives the blocker search a branch that reads the map with `textureLoad`, which needs no sampler, and that alone makes Bevy's spot PCSS work.
`SUN_PCSS_FUNCTION_PATCH`, `SUN_PCSS_IMPORT_PATCH` and `SUN_PCSS_CALL_PATCH` replace the sun's call with `ashlar_sun_pcss`, which measures the gap in metres through the cascade's depth range,
searching `size × SUN_SEARCH_METRES` (8 m) round the receiver, so the penumbra is the same across cascades.
All four apply or none does.
The call patch replaces Bevy's directional PCSS call for every app with `AtmospherePlugin`, so `DirectionalLight::soft_shadow_size` is read as ashlar's penumbra per metre there, whether or not a light carries `AshlarSoftShadow`; leave Bevy's PCSS feature off. If Bevy's text is not what they expect, no shader is touched, one error is logged, and no size is written, so the shadow is what the camera's filter makes it.

Both searches read eight taps turned by a pattern that changes every frame, which is noise without a temporal filter to average it.
A soft shadow belongs to the light, so every camera sees it: put the component on only while the camera's lens is temporal, as the template does.

## Joints and breakables

Most of a spawned building's pieces hang straight under its root. Doors,
gates, sails, banners and shards hang one level down, under entities of their
own marked `AshlarNode`, so a game has one entity per door to hold, move or
put a physics body on.

The cooked file lists one `CookedJoint` per placement and part joint, and the
plugin spawns one entity for each under the root. It carries `AshlarJoint`
(`id` as `"<instance>/<joint>"`, the kind, the `rest` transform, `position`,
`target`, `speed`, `driven` and the portals it `closes`), and the joint's
pieces at every level are its children with identity transforms. Their meshes
are cooked in the joint's frame, with the pivot at the mesh origin, so the
joint entity's `Transform`, `rest ∘ motion(position)`, is all that moves them.
The root carries `AshlarJoints`, every joint entity by id:

```rust
fn use_door(
    keys: Res<ButtonInput<KeyCode>>,
    buildings: Query<&AshlarJoints>,
    mut joints: Query<&mut AshlarJoint>,
) {
    if keys.just_pressed(KeyCode::KeyE) {
        for index in &buildings {
            if let Some(mut door) = index.get("doors/front-door").and_then(|e| joints.get_mut(e).ok()) {
                door.toggle();
            }
        }
    }
}
```

`open`, `close`, `toggle` and `set_target` set the target, and `drive_joints`
moves `position` toward it in `PostUpdate`, before transform propagation, at
`HINGE_SPEED` (1.5 rad/s) or `SLIDER_SPEED` (0.5 m/s) unless the game changes
`speed`. A rotor spins at its cooked speed and wraps to `[0, 2π)`. With
`driven = false` the driver writes nothing and reads `position` back from the
`Transform` something else wrote, by swing-twist about the rest axis for a
hinge or the offset along it for a slider. That is the hook a physics engine
uses; `AshlarJoint::physics()` gives the anchor, axis, limits and motor speed
in the building frame, and [the integration guide](integration.md) maps them
onto Avian and Rapier.

A hinge or slider within `SHUT_ANGLE` (0.02 rad) or `SHUT_OFFSET` (1 cm) of
zero is shut. `shut_portals` writes the root's `AshlarShutPortals`, a portal
being shut while every joint that names it is shut, and sends
`AshlarJointChanged` when a joint becomes shut or stops being shut. The
portal culler does not look through a shut portal, and it never hides the
pieces of a joint that closes one, since a shut door is what fills its
doorway from the far side.

A swing is never moved on the CPU. Its pieces carry `AshlarSway`, a
`MeshTag` whose height code is `SWAY_TAG_CODE` (`0xffe`), and an `Aabb` grown
by 0.7 of their largest extent so frustum culling does not lose them mid-sway.
The surface shader's compact vertex stage reads the tag and turns each vertex
about the mesh origin and the mesh's +X, by an angle `AshlarWind` drives and
the vertex's 6-bit wind weight scales. The weight is written by the cook:
`max_angle / SWAY_MAX_ANGLE` on a rigid swing, growing from zero at the rod on
a flexing one. No vertex attribute, uniform or texture is added, and the
shadow and depth prepasses sway too. Swaying pieces write no motion vectors.

Collision changes with the hierarchy. `AshlarColliders::parts` holds the
static proxies only. A jointed element's proxy is on its joint entity, as
`AshlarJointColliders`, in the joint's own frame, so a collider built from it
on that entity moves with the door. A fracturable element keeps its static
proxy in `AshlarColliders` until and after it breaks; `AshlarBroken` is the
cue to remove the collider the game built from it.

Breaking is a message. `AshlarBreak { building, element: "<instance>/<element>" }`
makes `break_elements` despawn every piece of that element at every level and
spawn its shards from the cached template, which resolved their meshes and
materials when the building first spawned, so a break creates no `Mesh` and no
material. Each shard is an `AshlarShard` entity under the root with its origin
at its centroid, its `volume` in cubic metres and its convex `hull` about the
centroid, ready for a convex collider; its batches are its children, labelled
`"<instance>/<element>#<index>"`. The root's `AshlarBreakables` moves the id
from `intact` to `broken`, and `AshlarBroken` lists the shard entities. An
unknown or already broken id logs a warning and changes nothing. Shards have
no baked occlusion and no `VisibilityRange`.

A system that walks a root's children itself has to walk the children of its
`AshlarNode` children too, as the portal culler, the level holds, the tagger
and the reloader do. A reload of a changed file respawns the root whole: every
element intact, every joint at its `initial` position, and the shard entities
gone.

## Testing and conformance

Everything in `tests/` runs headless on `MinimalPlugins` and needs no adapter,
with one deliberate exception.


`tests/conformance.rs` is **the contract between the two backends**, and it
**needs a GPU**. Every test in it that dispatches one is `#[ignore]`d, and
`just conformance` is what runs them:

```sh
just conformance
```

It opens a headless `wgpu` device through Bevy's own
`render::renderer::initialize_renderer` — no window, no `App`, no render world,
and no new dependency, because this crate already links the `wgpu` Bevy pins —
then, for every case, dispatches the compute kernel `ashlar_material::wgsl`
emits from a partition and compares the result with `ashlar_material::interp`
over that same partition, texel for texel at 256 squared:

- **one partition per primitive IR op**, each a static field cut into a bound
  texture with a live parameter over it, which is as close to a one-op
  partition as a graph can be written. A coverage test — the one test in the
  file that is *not* `#[ignore]`d, because it only partitions — asserts the
  cases between them reach every arm of `Op` the node vocabulary can produce,
  so a new op with no case fails in `just ci`, on the branch that added the op
  and on a machine with no GPU in it.
- **every graph of the default library with every parameter live**, at 512,
  which is the same claim over thousands of instructions and up to eight bound
  textures rather than over three. The grass is the one it skips: all live, its
  eleven strand reliefs do not fit, and it ships baked.
- **the lattice hash**, against the emitted helper itself. This one is not a
  tolerance: `hash2` and `hash3` must agree bit for bit, because every noise
  and every scatter in the crate rests on them and a single differing bit is a
  different wall.
- **the sine and cosine**, bit for bit: `trig::wgsl_f32` dispatched over every
  sixty-fourth of a turn in ±512 turns, 65,536 angles spread over ±10⁴ radians,
  and angles out to 10³⁰ radians, where the answer is only clamped into
  `[-1, 1]`. Five sine-hash cases then put a hash's sums, products, divisions
  and square roots on the device, where a unit in the last place is a
  different cell.
- **the fragment's arithmetic**: every op, node and cell-filter case again,
  dispatched as a plain kernel (`wgsl::Arithmetic::Plain`). The kernels above
  are pinned, as a bake's are, and call helpers a fragment never does; a
  material delivered as a shader draws with WGSL's own division, square root
  and sine, and this is the case that compares those with the interpreter.
- **the whole GPU bake against the whole CPU bake**, at 512 squared, for every
  graph of the default library. The other three cases compare numbers; this one compares the
  *encoded bytes* of every map at every mip level, so the four-tap normal, the
  chain, the Toksvig widening and the quantisation are under the contract
  beside the expression. Worst observed: one eight-bit code, on a texel a hair
  either side of a rounding boundary. It prints what each bake cost, which is
  the other reason it exists — a runtime bake is paid for in front of a frame.

Two more cases hold the pipeline cache:
`a_second_bake_of_a_graph_compiles_nothing_and_draws_the_same_bytes` bakes
every dispatchable library graph twice on one baker, and
`a_bake_with_a_parameter_moved_compiles_nothing_and_draws_the_cpu_bake` moves
float and colour parameters one at a time and holds one moved bake per graph
to the CPU bake at that value. The cobblestone's `warping` is not among them:
moved, its GPU and CPU heights differ by 6.4e-3 against a budget of 1.2e-4, a
texel tie at a cell boundary that the defaults do not hit, and it is open.

The bound textures of the first three cases are uploaded as `Rgba32Float`
holding the CPU planes' own numbers rather than as the eight-bit images a
shipped material binds, so what is under test is the runtime half alone; the
encoding is `tests/shaders.rs`'s, `ashlar-material`'s, and the bake case above's
to check.

The budgets, and what the two backends actually come to on the reference
machine — an RTX 4090 on Vulkan, driver 595.84:

| what | allowed | worst observed |
| --- | --- | --- |
| a colour channel (`base_color`, `emissive`) | 1/255 | 6.1e-7 |
| a normal lane | 2/255 | 1.2e-6 |
| a raw scalar plane (`roughness`, `metallic`, `occlusion`, `height`) | 1e-4 | 3.8e-6 |
| the lattice hash | zero | zero |

Three orders of magnitude of headroom, and all of what is left comes from the
two places the backends are allowed to differ: `sin` and `cos`, whose accuracy
WGSL states in ULP and each vendor meets differently, and the hardware's
bilinear weights, which the specification only requires to carry eight
fractional bits of subtexel precision where a CPU plane carries all of them.
A run that lands near a budget has found something; the fix belongs in the
emitter, not in the budget. Each case prints its own worst difference, which is
the number to read rather than the pass.

`tests/webgpu_limits.rs` holds the browser, and it needs no GPU.
Its first half counts the textures and samplers each surface variant declares
against each camera's floor, `BROWSER_LIMITS` or `HANDHELD_LIMITS`, from
tables of what Bevy's view and `StandardMaterial` add. The rest opens Bevy's
renderer on wgpu's noop device, asked for the browser floor and the features
the full frame needs (`FLOOR_FEATURES`), and a second device asked for
WebGPU's guaranteed limits and `HANDHELD_FEATURES` for the handheld cameras. It checks the tables
against the real bind group layouts, creates each camera's pipeline layout,
and draws every surface a browser build can draw through the slice's camera
as a temporal lens makes it (TAA, depth of field, soft shadows),
the slice's handheld camera with FXAA, the web demo's two tiers, a camera that tonemaps in the shader, one with
`DistanceFog`, one on `TonyMcMapface` carrying `AshlarFilm`, one on `AgX`,
and Bevy's multisampled default. wgpu-core validates each pipeline against the
limits the device was asked for, so a pipeline over the floor fails here. It
then composes every stage that runs an `ashlar/` shader with the pipeline's
own shader defs, validates it, and writes it with naga's WGSL writer, which is
the call wgpu's WebGPU backend makes before it hands the text to the browser.
With `--features strands` it adds the strand wind and instanced strand
materials. It asserts it saw the terrain, the compact vertex, the prepasses,
SSAO, MSAA, the handheld quality, the impostor, the sky and the film, so an
empty scene cannot pass, and that Bevy's fog and shadow shaders hold the lines
ashlar's haze and soft shadows edit into them. It needs naga's `wgsl-out`, a dev-dependency, and
`just webgpu` runs it with and without `strands`.

