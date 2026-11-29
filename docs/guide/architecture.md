# Architecture

ashlar is twenty-six crates, thirteen for buildings, worlds and materials and thirteen for people,
and the first thing to know about them is which half each belongs to.
The *content* half runs when content changes and writes files.
The *game* half loads those files and draws them, and never links the content half.

## The crates

### Core, buildings, worlds and materials

| Crate | What it is | Half |
| --- | --- | --- |
| `ashlar` | The domain: parts, curves, sweeps, lofts, deformers, signed distance fields, grid solids, instances, sockets and their surfaces, slots, rooms, polygon footprints, skeleton roofs, facade grammars, a lot solver, terrain fitting, levels of detail, `WorldManifest`, thing references and metadata, and the `.ashlar` file | both |
| `ashlar-surface` | The material vocabulary both halves share: `MaterialDefinition`, `Surface`, `Binding`, multi-lobe PBR, terrain splat, water and weathering profiles | both |
| `ashlar-strands` | Strand sets: placing, meshing and reading baked grass, fur and moss | game |
| `ashlar-bevy` | The Bevy adapter: `AshlarPlugin`, unified 32-byte PBR surface shader, atmosphere, weather and world streaming for the game; tool features for authoring | game |
| `ashlar-manifold` | The mesher and `CachedMesher`, over the native Manifold kernel, with its level set for sculpted solids | content |
| `ashlar-material` | Material graphs, the default library of graphs, the cloth, leather, metal and trim graphs people wear, the bake and the KTX2 export | content |
| `ashlar-organic` | Deterministic rocks, cliffs, boulders, broadleaf trees, conifers, shrubs, deadwood, and ivy grown over a meshed building | content |
| `ashlar-cloth` | Cloth draped or hung once at cook time and cushions in closed form, both written as grid solids | content |
| `ashlar-things` | Things: the `Family` trait, kits, classes, stable ids, arrangements, dressing of furniture, floors, walls, contents and yards by rule and household, fences laid over the ground, placement by hand, and merged or loose dispositions baked under an exposure | content |
| `ashlar-terrain` | Heightfield terrain chunks with pad grading, rivers, roads, cliff skirts and splat weights | content |
| `ashlar-world` | Multi-chunk world authoring, cross-chunk stitching, biome scatter and `WorldManifest` generation | content |
| `ashlar-content` | The content step as a library: bake a game's buildings, props, materials and multi-chunk worlds to files | content |
| `ashlar-impostor` | Bakes a prop into a hemi-octahedral impostor atlas for drawing it far away | content |

### People

| Crate | What it is | Half |
| --- | --- | --- |
| `ashlar-people` | The domain: the `.bodypack` a character is packed into, with its regions, sliders, bone roles, sockets and materials; the evaluation that makes one person of it; and the cooked `.body`, `.head`, `.garment` and `.person` files | both |
| `ashlar-people-anim` | Motion: ARDY takes, BVH and glTF clips, retargeting, the rig, foot lock, two-bone reach for a hand, twist bones, gaze and `InertialBlend` | both |
| `ashlar-people-skin` | Skin, eyes, lashes, brows, hair and beard, synthesised; cloth, leather and metal through `MaterialSynthCatalog`, which bakes `ashlar-material` graphs | content |
| `ashlar-people-wardrobe` | Garments cut by pattern and fitted to a body: clothes, shoes, hats, gloves, cloaks, armour and what hangs from a socket | content |
| `ashlar-people-cast` | Casting: a person from a seed and a role in a `RoleTable` the game writes | content |
| `ashlar-people-gltf` | Writes a person as a glTF or GLB file | content |
| `ashlar-people-bake` | The cook: bodies, heads, garments and their maps to files, with no Bevy; one recipe the studio's preview shares | content |
| `ashlar-people-bevy` | The runtime: loads cooked people, draws them with six shaders of one uniform block each, plays what a driver tells it, holds feet on a game's `PeopleGround`; `preview` adds the skin and wardrobe crates for the studio | game |
| `ashlar-people-nav` | Ways: A\* over a graph with walls, `BuildingNav` derived from a cooked building's rooms, storeys, portals and collision proxies, and ORCA that keeps walkers off each other and the walls | both |
| `ashlar-people-life` | Daily life planned ahead: routines over an `ActivityTable` the game writes, places, spots and tools | both |
| `ashlar-people-life-bevy` | Drives people through their planned days: walking and steering, doors that open for whoever passes, tools taken up and carried | game |
| `ashlar-people-scene` | Staged scenes: scripts of beats and shots planned ahead, with walks on the nav crate's ways | both |
| `ashlar-people-scene-bevy` | Plays a scene: claims its actors, loads their close-up heads and moves the camera | game |

Each crate depends only on the ones listed before it here:

```text
ashlar-surface          nothing of ours
ashlar-strands          nothing of ours
ashlar                  ashlar-surface
ashlar-organic          ashlar
ashlar-cloth            ashlar
ashlar-things           ashlar
ashlar-terrain          ashlar
ashlar-world            ashlar, ashlar-organic, ashlar-terrain
ashlar-manifold         ashlar
ashlar-material         ashlar-surface, ashlar-strands
ashlar-impostor         ashlar, ashlar-material
ashlar-content          ashlar, ashlar-manifold, ashlar-material, ashlar-impostor, ashlar-world
ashlar-bevy             ashlar; ashlar-strands under `strands`; ashlar-material only under tool features

ashlar-people           ashlar-surface
ashlar-people-anim      ashlar-people
ashlar-people-skin      ashlar-people, ashlar-material
ashlar-people-wardrobe  ashlar-people
ashlar-people-cast      ashlar-people, ashlar-people-anim, ashlar-people-skin, ashlar-people-wardrobe
ashlar-people-gltf      ashlar-people, ashlar-people-skin, ashlar-people-wardrobe
ashlar-people-bake      ashlar-people, ashlar-people-anim, ashlar-people-skin, ashlar-people-wardrobe, ashlar-material
ashlar-people-bevy      ashlar-bevy, ashlar-people, ashlar-people-anim; the skin, wardrobe and bake crates only under `preview`
ashlar-people-nav       ashlar
ashlar-people-life      ashlar-people-nav
ashlar-people-life-bevy ashlar-bevy, ashlar-people-bevy, ashlar-people-life
ashlar-people-scene     ashlar-people-nav
ashlar-people-scene-bevy ashlar-people-bevy, ashlar-people-scene
```

`ashlar` knows nothing about Bevy, files or kernels, so a dedicated server can depend on it alone.
The ten people crates that are not named `-bevy` link no Bevy and no solid kernel either, so people can be cooked on a machine with no GPU.
`ashlar-bevy` with default features depends on neither `ashlar-manifold` nor `ashlar-material`,
so a game builds no solid kernel and no graph engine.
`ashlar-people-bevy` with default features links none of the bake, skin, wardrobe, cast, nav and life crates,
and a game with buildings and no people links no people crate at all.
`crates/ashlar-bevy/tests/boundary.rs` holds all of that with `cargo tree`, because a feature added in the wrong place would quietly undo it.
A game still needs a C++ compiler: `ashlar` uses `meshopt`, which compiles a small C++ library, and a `wasm32` build needs a clang that targets it.

## How content flows

A building starts as a `Building`, built in Rust and validated by `build()`.
`ashlar_manifold::bake` meshes it at every level of a `LodPolicy` ladder,
simplifying the *recipe* for each coarser level rather than decimating triangles,
joins a level into a few batches per cell where its policy asks (a concatenated level),
and writes a `BakedBuilding` into an `.ashlar` file.

A material starts as a `MaterialGraph`, a graph of tiled fields with a PBR output.
A `MaterialDefinition` names it through `Surface::Graph`,
and the content step bakes it to KTX2 maps with their mip chains
and rewrites the definition to name those files through `Surface::Files`.

`ashlar_content::Content::ship` does both in one call, and resolves per-instance parameter overrides into definitions of their own first,
because a file cannot take a parameter at runtime.
In the game, `AshlarPlugin` loads the `.ashlar` file and the `library.materials.ron` as assets
and spawns every level with its distance band, the collision proxies and the rooms.

Things take the same road with one step more.
A content step dresses a furnished building through `ashlar-things`, which makes each thing from its family as a part,
merges some into the building and lists the rest as references to thing files, and `Content::write_things` cooks those files.
`AshlarPlugin` loads a building's thing files with it and spawns each reference as a root of its own.
The cloth on a bed is solved by `ashlar-cloth` while the family makes the bed, and the recipe keeps only the points it ended at.

The tool path is the same pipeline without the files.
`ashlar-bevy`'s `runtime-bake` feature bakes a `Surface::Graph` into images when the material is registered,
and `shader` compiles a graph into a fragment shader for parameters that change per frame.
That is what the preview and the web demo use, and what a game should not.

## Where things live

`crates/` holds the thirteen crates, each with its own README and its own examples.
`examples/showcase` is the kits and their scenes, `examples/integration-content` and `examples/integration-game` are the split a game copies,
and `examples/web` is the gallery of single scenes and materials in a browser.
`tools/ashlar-preview` is the authoring tool.

`docs/guide` is this manual's chapters, `docs/adr` the decision records,
and `docs/material-references` the reference material the benchmark reproductions were matched against.
`.agents/skills` holds the two skills an AI agent working in this repository loads,
one for geometry and one for materials, which are also a compact reference for a person.

The `justfile` is the front door for commands: `just --list` shows them,
and `just ci` is what continuous integration runs.

## Words we use

**Part, element, instance.**
A *part* is a reusable solid made of named *elements*, each a `Geometry` expression with a material slot, a UV mode and a collision declaration.
A building places parts as *instances*, by pose or by *socket*.

**Slot, binding, key.**
An element names a *slot*, such as `wall`.
A building *binds* each slot to a material *key*, such as `library:brick`, and an instance may override a binding for itself, parameters included.
The part never learns what it wears.

**Graph, definition, library.**
A *graph* is a procedural material.
A *definition* says how a surface is drawn: its constants and its `Surface`.
A *library* is a map of keys to definitions, and a *graph library* a map of keys to graphs.

**Baked.**
Baked always means the content step's output, a file a game ships:
a *baked texture set* is a material's KTX2 maps, a *baked building* an `.ashlar` file,
and a *baked strand set* a `set.strands` file.

**Merged, collated, standalone, far.**
A *merged* building unions its elements by *merge group*, usually a storey, into one solid.
A *collated* part keeps its elements apart as solids but cooks each placement as one piece per material slot,
so a kit keeps its instancing and loses most of its pieces.
A *standalone* element stays its own mesh and its own piece anyway: glass, lights, doors.
An element on a joint, or one that can break, is always standalone,
so no merge group, collated piece or level-of-detail cell ever swallows it.
A *far* element stays at every level of detail, however thin: a neon line, a crown of lights.
An element with a *level-of-detail size* (`Element::lod_size`) is judged as that size, so it lasts as long as the size says.

**Room, portal.**
A *room* is a declared box or prism volume with a storey, and a *portal* an opening a door or window cutter publishes.
Neither is meshed; they are what AI navigation, audio and "which room is the player in" read.

**Footprint, skeleton, grammar.**
A *footprint* is a simple polygon in plan, with holes, that a roof, a facade and a plan are all read off.
Its *straight skeleton* is the tree the corners trace when every edge moves inward at one speed, and a roof is that tree lifted to a pitch.
A *facade grammar* is a length solver: rows of named modules that fit an edge, stacked in tiers, placing nothing itself.
`ashlar::layout::generate` turns a footprint, a storey count and a room program into an ordinary building,
and nothing it makes is a node the recipe does not already have.

**Joint.**
A *joint* is a frame on a part that some of its elements move with: a hinge, a slider, a rotor or a swing.
Every placement of the part gets its own.
Position zero is the geometry as authored, which for a door is shut,
and a hinge or slider standing there may *close* a portal.
A game drives hinges, sliders and rotors; a swing is drawn swaying by the vertex shader and nothing else moves it.

**Fracture.**
A *fracturable* element is cut into *shards* by the content step,
each the element less the outside of one Voronoi cell and each with a convex hull,
so the faces a break exposes wear a slot of their own.
At run time a break swaps the intact pieces for the shards, and no geometry is computed.

**Thing, family, disposition.**
A *thing* is a prop with a family, a stable id and a place: a book on a shelf, a cup on a table, a blanket on a bed.
A *family* makes one kind of thing in one style from a seed and parameters, as a part of one building; a *kit* maps the roles rules name (`book`) to families (`village:book`).
A thing's *disposition* is how the game's content step draws it:
*merged* into its room's merge group, or *loose*, an entity of its own on a cooked file that is shared by every placement of its variant (*instanced*) or its alone (*unique*).
A loose thing is a `ThingRef` in its building's cooked file, so the game reads it with `ashlar` and no thing crate.
Whether a thing can be taken is never the library's word.
