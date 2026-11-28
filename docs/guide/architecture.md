# Architecture

ashlar is twenty-six crates — thirteen for buildings, worlds and materials, and thirteen for metahumans, animation, navigation, daily life and staged scenes — and the first thing to know about them is which half each belongs to.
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
| `ashlar-material` | Material graphs, the default library of 92+ graphs (including people cloth, leather, metal and trim graphs), the bake and the KTX2 export | content |
| `ashlar-organic` | Deterministic rocks, cliffs, boulders, broadleaf trees, conifers, shrubs, deadwood, and ivy grown over a meshed building | content |
| `ashlar-cloth` | Cloth draped or hung once at cook time and cushions in closed form, both written as grid solids | content |
| `ashlar-things` | Things: the `Family` trait, kits, classes, stable ids, arrangements, dressing of furniture, floors, walls, contents and yards by rule and household, fences laid over the ground, placement by hand, and merged or loose dispositions baked under an exposure | content |
| `ashlar-terrain` | Heightfield terrain chunks with pad grading, rivers, roads, cliff skirts and splat weights | content |
| `ashlar-world` | Multi-chunk world authoring, cross-chunk stitching, biome scatter and `WorldManifest` generation | content |
| `ashlar-content` | The content step as a library: bake a game's buildings, props, materials and multi-chunk worlds to files | content |
| `ashlar-impostor` | Bakes a prop into a hemi-octahedral impostor atlas for drawing it far away | content |

### Metahumans, animation, navigation, daily life and scenes

| Crate | What it is | Half |
| --- | --- | --- |
| `ashlar-people` | Pure domain: open-schema `.bodypack` v3 (with v2 auto-upgrade), `HeroRig`, split-seam UVs, semantic `BoneRole`s, landmarks, sockets, character evaluation, and cooked `.body`/`.head`/`.garment`/`.motion`/`.person` binary formats (zero Bevy, zero kernel) | both |
| `ashlar-people-anim` | Pure animation: SMPL/NPZ, BVH and glTF clip importers, shared quantized `MotionBank` (48-bit quats), `PoseStack` / `BoneMask` / `InertialBlend`, terrain-aware foot IK, 2-bone arm IK, twist bones, eye gaze & eyelids (zero Bevy) | both |
| `ashlar-people-skin` | Procedural skin, iris, sclera, lash/brow/hair/beard synthesis, plus `MaterialSynthCatalog` delegating fabric/leather/metal directly to `ashlar-material` | content |
| `ashlar-people-wardrobe` | Parametric garments, shoes, hats, gloves (`HandStyle`), cloaks, armour, rigid socket attachments, and unified `OutfitSpec` | content |
| `ashlar-people-cast` | Data-driven population casting from RON/JSON `RoleTable`s with stable string-keyed FNV-1a determinism | content |
| `ashlar-people-gltf` | Compact glTF 2.0 / GLB character exporter with embedded PBR textures, morph targets, and deduplicated materials | content |
| `ashlar-people-bake` | Pure Bevy-free offline cooker: bakes bodies, heads, garments, shared `.motion` banks, and deduplicated KTX2/BC7/ASTC maps via `ashlar-material` and `CookCache` | content |
| `ashlar-people-bevy` | Bevy runtime for metahumans: 6 WebGPU-validated WESL shaders (1 UBO), unified `AshlarInteriorLight` indoor bounce, shared `Arc<MotionBank>`, focal-length LOD, TAA-safe crowd posing, `DrivePeople::{Claim, Write, Apply}`; opt-in `preview` feature for studio tools | game |
| `ashlar-people-nav` | Pure 3D navigation: sparse A\* + $O(1)$ connectivity, wall LOS protection, `BuildingNav` auto-derived from `ashlar::Room` + portals, 2D ORCA crowd avoidance, and `WorldStage` | both |
| `ashlar-people-life` | Pure daily life planner: open-schema `ActivityId` + `ActivityTable`, pre-indexed `DayIndex`, composable `DetourStack`, and 3D `Spot`/`Moment` | both |
| `ashlar-people-life-bevy` | Bevy driver bridging `ashlar-people-life` and `PersonDrive` with ORCA crowd steering, `DoorLocked`-aware doors, and generic socket/IK tool carry | game |
| `ashlar-people-scene` | Pure staged scenes: reusable `Walk` paths, 3D elevation, smooth shot blends, camera occlusion raycasts, walk-and-talk + audio/viseme cues, `Interact`/`Choice` beats | both |
| `ashlar-people-scene-bevy` | Bevy scene player: claim acquisition in `DrivePeople::Claim`, playback in `PlayScenes`, close-up head preloading, and priority-arbitrated `SceneView` | game |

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

ashlar-people           ashlar-surface (zero Bevy, zero manifold)
ashlar-people-anim      ashlar-people
ashlar-people-skin      ashlar-people, ashlar-material
ashlar-people-wardrobe  ashlar-people, ashlar-people-skin
ashlar-people-cast      ashlar-people, ashlar-people-anim, ashlar-people-skin, ashlar-people-wardrobe
ashlar-people-gltf      ashlar-people, ashlar-people-skin, ashlar-people-wardrobe
ashlar-people-bake      ashlar-people, ashlar-people-anim, ashlar-people-skin, ashlar-people-wardrobe, ashlar-material (zero Bevy, zero manifold)
ashlar-people-bevy      ashlar-bevy, ashlar-people, ashlar-people-anim (default: zero content crates; `preview` adds skin/wardrobe)
ashlar-people-nav       ashlar
ashlar-people-life      ashlar-people-nav
ashlar-people-life-bevy ashlar-bevy, ashlar-people-bevy, ashlar-people-life
ashlar-people-scene     ashlar-people-nav
ashlar-people-scene-bevy ashlar-people-bevy, ashlar-people-scene
```

`ashlar` and all ten pure/offline people crates know nothing about Bevy or the native Manifold kernel, so a dedicated server or headless build farm can depend on them without compiling a renderer or C++ solid kernel.
`ashlar-bevy` and `ashlar-people-bevy` with default features depend on none of the content crates (`ashlar-manifold`, `ashlar-material`, `ashlar-people-bake`, `ashlar-people-skin`, `ashlar-people-wardrobe`, `ashlar-people-cast`), and building-only games linking `ashlar-bevy` pay zero people dependency tax.
`crates/ashlar-bevy/tests/boundary.rs` and `crates/ashlar-people/tests/boundary.rs` enforce these dependency boundaries with `cargo tree`, because a feature added in the wrong place would quietly undo them.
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
and `examples/web` is the browser demo.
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
